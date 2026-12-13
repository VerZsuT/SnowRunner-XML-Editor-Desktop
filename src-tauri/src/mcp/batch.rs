//! Batch `sxmle_apply`: массив правок по нескольким документам и одно сохранение.
//!
//! Dispatch идёт через таблицу инструментов (`sxmle_set_fields`,
//! `sxmle_set_socket`, `sxmle_write_file`, …): batch не зависит от модулей
//! ускорителей и записей, а сами инструменты остаются единственным местом
//! валидации (план 14, §7.4). Сохранение — один вызов `sxmle_save` в конце;
//! при ошибке правки оно не выполняется, если не указан `savePartial`.

use std::future::Future;

use serde_json::{Map, Value, json};
use tauri::{AppHandle, Manager};

use crate::mcp::error::ToolError;
use crate::state::AppState;

use super::tools::{self, ToolDef, ToolFuture, bool_arg, object_schema, optional_string};

/// Операции batch в порядке документации.
const OPS: &[&str] = &[
	"set_field",
	"set_action",
	"set_socket",
	"set_wheels",
	"install_addon",
	"uninstall_addon",
	"write_file",
	"write_entry",
];

/// Инструмент, исполняющий операцию batch.
fn tool_name(op: &str) -> Result<&'static str, ToolError> {
	match op {
		"set_field" => Ok("sxmle_set_fields"),
		"set_action" => Ok("sxmle_set_action"),
		"set_socket" => Ok("sxmle_set_socket"),
		"set_wheels" => Ok("sxmle_set_wheels"),
		"install_addon" => Ok("sxmle_install_addon"),
		"uninstall_addon" => Ok("sxmle_uninstall_addon"),
		"write_file" => Ok("sxmle_write_file"),
		"write_entry" => Ok("sxmle_write_entry"),
		other => Err(
			ToolError::invalid_argument(format!("Unknown edit op: `{other}`."))
				.with_valid(json!(OPS))
				.with_hint("Use one of the listed ops; unknown args are ignored."),
		),
	}
}

/// Аргументы инструмента для одной правки: без полей batch, с одним полем для
/// `set_field` и с принудительным `dryRun`/`save:false`.
fn edit_request(edit: &Value, dry_run: bool) -> Result<(&'static str, Value), ToolError> {
	let map = edit
		.as_object()
		.ok_or_else(|| ToolError::invalid_argument("Each edit must be an object."))?;
	let op = map
		.get("op")
		.and_then(Value::as_str)
		.ok_or_else(|| ToolError::invalid_argument("Each edit needs a string `op`."))?;
	let name = tool_name(op)?;
	let mut args: Map<String, Value> = map.clone();

	// Полями сохранения и обработки ошибок управляет batch, а не правка.
	for key in ["op", "index", "save", "savePartial", "onError"] {
		args.remove(key);
	}

	args.insert("save".to_owned(), json!(false));

	if dry_run {
		args.insert("dryRun".to_owned(), json!(true));
	}

	if op == "set_field" && !args.contains_key("fields") {
		let selector = args
			.get("selector")
			.cloned()
			.ok_or_else(|| ToolError::invalid_argument("`set_field` edit needs `selector`."))?;
		let attribute = args
			.get("attribute")
			.cloned()
			.ok_or_else(|| ToolError::invalid_argument("`set_field` edit needs `attribute`."))?;
		let Some(value) = args.get("value").cloned() else {
			return Err(ToolError::invalid_argument(
				"`set_field` edit needs `value` (null removes the attribute).",
			));
		};
		let mut field = Map::new();

		field.insert("selector".to_owned(), selector);
		field.insert("attribute".to_owned(), attribute);
		field.insert("value".to_owned(), value);

		if let Some(expect) = args.remove("expect") {
			field.insert("expect".to_owned(), expect);
		}

		args.remove("selector");
		args.remove("attribute");
		args.remove("value");
		args.insert(
			"fields".to_owned(),
			Value::Array(vec![Value::Object(field)]),
		);
	}

	Ok((name, Value::Object(args)))
}

/// Политика ошибок batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OnError {
	/// Остановиться на первой ошибке.
	Stop,

	/// Продолжить остальные правки и вернуть ошибки по индексам.
	Continue,
}

impl OnError {
	/// Политика по аргументу `onError`.
	fn parse(value: Option<&str>) -> Result<Self, ToolError> {
		match value {
			None | Some("stop") => Ok(Self::Stop),
			Some("continue") => Ok(Self::Continue),
			Some(other) => Err(ToolError::invalid_argument(format!(
				"Argument `onError` must be `stop` or `continue`, got `{other}`."
			))),
		}
	}
}

/// Ответ по одной правке batch.
fn change_entry(index: usize, op: &str, result: &Value) -> Value {
	let mut change = json!({ "index": index, "op": op });
	let Some(object) = change.as_object_mut() else {
		return change;
	};
	let Some(result) = result.as_object() else {
		return change;
	};

	for key in [
		"document",
		"archiveName",
		"changed",
		"revision",
		"hash",
		"names",
		"default",
		"compatible",
	] {
		if let Some(value) = result.get(key) {
			object.insert(key.to_owned(), value.clone());
		}
	}

	// Одна правка — один элемент `changes`: before/after берутся из него.
	if let Some(first) = result
		.get("changes")
		.and_then(Value::as_array)
		.and_then(|changes| changes.first())
	{
		for key in ["before", "after"] {
			if let Some(value) = first.get(key) {
				object.insert(key.to_owned(), value.clone());
			}
		}

		if let Some(changed) = first.get("changed")
			&& !object.contains_key("changed")
		{
			object.insert("changed".to_owned(), changed.clone());
		}
	}

	if let Some(from) = result.get("from") {
		object.insert("before".to_owned(), from.clone());
	}

	if let Some(to) = result.get("to") {
		object.insert("after".to_owned(), to.clone());
	}

	if let Some(warnings) = result.get("warnings") {
		object.insert("warnings".to_owned(), warnings.clone());
	}

	// Правка без сохранения показывает, что именно изменилось бы.
	if let Some(after_hash) = result.get("dryRunHash") {
		let before_hash = result.get("hash").cloned().unwrap_or(Value::Null);

		object.insert(
			"diff".to_owned(),
			json!({ "beforeHash": before_hash, "afterHash": after_hash }),
		);
	}

	change
}

/// Выполняет правки через переданный dispatcher.
///
/// Dispatcher возвращает ответ инструмента; ошибка правки попадает в `changes`
/// с индексом. При `onError:"stop"` следующая правка не выполняется.
async fn run_edits<D, F>(
	edits: &[Value],
	on_error: OnError,
	dry_run: bool,
	mut dispatch: D,
) -> (Vec<Value>, usize)
where
	D: FnMut(&'static str, Value) -> F,
	F: Future<Output = Result<Value, ToolError>>,
{
	let mut changes = Vec::with_capacity(edits.len());
	let mut errors = 0_usize;

	for (index, edit) in edits.iter().enumerate() {
		let op = edit
			.get("op")
			.and_then(Value::as_str)
			.unwrap_or_default()
			.to_owned();
		let result = match edit_request(edit, dry_run) {
			Ok((name, args)) => dispatch(name, args).await,
			Err(error) => Err(error),
		};

		match result {
			Ok(result) => changes.push(change_entry(index, &op, &result)),
			Err(error) => {
				errors += 1;
				changes.push(json!({
					"index": index,
					"op": op,
					"error": error.to_json(),
				}));

				if on_error == OnError::Stop {
					break;
				}
			}
		}
	}

	(changes, errors)
}

/// Нужно ли сохранять после правок.
fn should_save(save: bool, dry_run: bool, errors: usize, save_partial: bool) -> bool {
	save && !dry_run && (errors == 0 || save_partial)
}

/// Открытые документы, затронутые правками.
fn affected_documents(app: &AppHandle, changes: &[Value]) -> Vec<Value> {
	let names: Vec<&str> = changes
		.iter()
		.filter_map(|change| {
			change
				.get("document")
				.and_then(|document| document.get("archiveName"))
				.and_then(Value::as_str)
		})
		.collect();
	let state = app.state::<AppState>();
	let documents = state.documents();

	documents
		.list()
		.into_iter()
		.filter(|info| {
			names
				.iter()
				.any(|name| name.eq_ignore_ascii_case(&info.archive_name))
		})
		.map(|info| serde_json::to_value(&info).unwrap_or(Value::Null))
		.collect()
}

/// Обработчик `sxmle_apply`.
fn apply_handler(app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		let edits = args
			.get("edits")
			.and_then(Value::as_array)
			.ok_or_else(|| ToolError::invalid_argument("Argument `edits` must be an array."))?
			.clone();

		if edits.is_empty() {
			return Err(ToolError::invalid_argument(
				"Argument `edits` must not be empty.",
			));
		}

		let save = bool_arg(&args, "save", false)?;
		let dry_run = bool_arg(&args, "dryRun", false)?;
		let save_partial = bool_arg(&args, "savePartial", false)?;
		let on_error = OnError::parse(optional_string(&args, "onError")?.as_deref())?;

		if save && dry_run {
			return Err(ToolError::invalid_argument(
				"`save` cannot be combined with `dryRun`.",
			));
		}

		let dispatch_app = app.clone();
		let (changes, errors) = run_edits(&edits, on_error, dry_run, move |name, args| {
			let app = dispatch_app.clone();

			async move { tools::call(&app, name, args).await }
		})
		.await;
		let documents = affected_documents(&app, &changes);
		let unsaved = {
			let state = app.state::<AppState>();
			let documents = state.documents();

			!documents.dirty().is_empty() || !documents.pending().is_empty()
		};
		let mut value = json!({
			"changes": changes,
			"documents": documents,
			"unsaved": unsaved,
		});

		if dry_run {
			if let Some(object) = value.as_object_mut() {
				object.insert("dryRun".to_owned(), json!(true));
				object.insert("saved".to_owned(), json!(false));
			}

			return Ok(value);
		}

		if !should_save(save, dry_run, errors, save_partial) {
			if save
				&& errors > 0
				&& let Some(object) = value.as_object_mut()
			{
				object.insert("saveSkipped".to_owned(), json!(true));
				object.insert("saved".to_owned(), json!(false));
			}

			return Ok(value);
		}

		let saved = tools::call(&app, "sxmle_save", json!({})).await?;

		if let Some(object) = value.as_object_mut() {
			for key in ["saved", "entries", "archive", "unsaved"] {
				if let Some(item) = saved.get(key) {
					object.insert(key.to_owned(), item.clone());
				}
			}
		}

		Ok(value)
	})
}

/// Описания batch-инструмента.
pub fn defs() -> Vec<ToolDef> {
	vec![ToolDef {
		name: "sxmle_apply",
		title: "Apply edit batch",
		description: "Apply several edits to several documents in one call and save once at the end. Each edit is an object with `op` — set_field, set_action, set_socket, set_wheels, install_addon, uninstall_addon, write_file or write_entry — plus that tool's arguments (document first). Use it instead of many round-trips. dryRun previews changes without touching memory or disk; onError stop (default) halts at the first error, continue reports errors by index. If any edit fails, save is skipped unless savePartial is true.",
		schema: || {
			object_schema(
				json!({
					"edits": {
						"type": "array",
						"items": {
							"type": "object",
							"properties": {
								"op": { "type": "string" },
								"document": { "type": "object" },
								"selector": { "type": "string", "description": "set_field: element path." },
								"attribute": { "type": "string", "description": "set_field: XML attribute." },
								"value": {
									"description": "set_field: string (raw attribute text), number, boolean, array of strings, {x, y, z} position or null (removes the attribute). set_socket: socket type name as a string.",
									"oneOf": tools::write::value_variants()
								},
								"expect": { "type": ["string", "null"], "description": "set_field: compare-and-swap." },
								"xml": { "type": "string", "description": "write_file: full XML." },
								"archiveName": { "type": "string", "description": "write_entry: archive entry name." }
							},
							"required": ["op"],
						}
					},
					"save": { "type": "boolean", "description": "Save all unsaved documents and entries after the edits. Default false." },
					"dryRun": { "type": "boolean", "description": "Preview only: no memory or disk changes." },
					"onError": { "type": "string", "enum": ["stop", "continue"] },
					"savePartial": { "type": "boolean", "description": "Save the successful edits even if some edits failed." }
				}),
				&["edits"],
			)
		},
		write: true,
		handler: apply_handler,
	}]
}

#[cfg(test)]
mod tests {
	use std::fs;
	use std::path::{Path, PathBuf};

	use sxmle_app::paths::{DataMode, Paths};

	use super::*;
	use crate::mcp::error::codes;
	use crate::mcp::tools::write;

	/// Траки для batch-тестов.
	const TRUCK_TWO_FIELDS: &str = "<Truck>\r\n\t<TruckData FuelCapacity=\"200\" />\r\n\t<GameData Price=\"1\" />\r\n</Truck>\r\n";
	const TRUCK_ONE_FIELD: &str = "<Truck>\r\n\t<TruckData FuelCapacity=\"50\" />\r\n\t<GameData Price=\"2\" />\r\n</Truck>\r\n";

	/// Состояние приложения во временном каталоге.
	fn app_state(prefix: &str) -> (AppState, PathBuf) {
		let dir =
			std::env::temp_dir().join(format!("sxmle-mcp-batch-{prefix}-{}", std::process::id()));

		let _ = fs::remove_dir_all(&dir);
		fs::create_dir_all(dir.join("mainTemp/[media]/classes/trucks")).unwrap();
		fs::create_dir_all(dir.join("mainTemp/[media]/_templates")).unwrap();

		let state = AppState::new(Paths {
			root: dir.clone(),
			data_root: dir.clone(),
			mode: DataMode::Installed,
		});

		// Прямые вызовы apply-функций берут билет права записи, как обработчики.
		state.ai().enter(None);

		(state, dir)
	}

	/// Пишет файл трака.
	fn write_truck(dir: &Path, name: &str, source: &str) {
		fs::write(
			dir.join(format!("mainTemp/[media]/classes/trucks/{name}.xml")),
			source,
		)
		.unwrap();
	}

	/// Документ адресом.
	fn truck(name: &str) -> Value {
		json!({ "kind": "truck", "name": name })
	}

	#[test]
	fn edit_request_переводит_ops_в_инструменты() {
		for (op, tool) in [
			("set_field", "sxmle_set_fields"),
			("set_action", "sxmle_set_action"),
			("set_socket", "sxmle_set_socket"),
			("set_wheels", "sxmle_set_wheels"),
			("install_addon", "sxmle_install_addon"),
			("uninstall_addon", "sxmle_uninstall_addon"),
			("write_file", "sxmle_write_file"),
			("write_entry", "sxmle_write_entry"),
		] {
			let edit = json!({
				"op": op,
				"document": truck("a"),
				"selector": "/Truck/TruckData",
				"attribute": "FuelCapacity",
				"value": "1",
			});
			let (name, args) = edit_request(&edit, false).unwrap();

			assert_eq!(name, tool);
			assert_eq!(args["save"], false, "save управляется batch");
			assert!(args.get("op").is_none());
		}

		let error = edit_request(&json!({ "op": "delete_file" }), false).unwrap_err();

		assert_eq!(error.code, codes::INVALID_ARGUMENT);

		let error = edit_request(&json!({ "document": truck("a") }), false).unwrap_err();

		assert_eq!(error.code, codes::INVALID_ARGUMENT);
	}

	#[test]
	fn edit_request_превращает_set_field_в_одно_поле() {
		let edit = json!({
			"op": "set_field",
			"document": truck("a"),
			"selector": "/Truck/TruckData",
			"attribute": "FuelCapacity",
			"value": "300",
			"expect": "200",
		});
		let (_, args) = edit_request(&edit, true).unwrap();
		let fields = args["fields"].as_array().unwrap();

		assert_eq!(fields.len(), 1);
		assert_eq!(fields[0]["selector"], "/Truck/TruckData");
		assert_eq!(fields[0]["attribute"], "FuelCapacity");
		assert_eq!(fields[0]["value"], "300");
		assert_eq!(fields[0]["expect"], "200");
		assert_eq!(args["dryRun"], true);
		assert!(args.get("selector").is_none());
	}

	#[test]
	fn run_edits_порядок_и_on_error() {
		let edits = vec![
			json!({ "op": "set_field", "document": truck("a"), "selector": "/Truck/TruckData", "attribute": "FuelCapacity", "value": "1" }),
			json!({ "op": "set_field", "document": truck("b"), "selector": "/Truck/TruckData", "attribute": "FuelCapacity", "value": "2" }),
			json!({ "op": "write_entry", "archiveName": "[media]\\x.xml" }),
		];

		let (changes, errors) = tauri::async_runtime::block_on(run_edits(
			&edits,
			OnError::Continue,
			false,
			|name, _args| {
				let name = name.to_owned();

				async move {
					if name == "sxmle_write_entry" {
						Err(ToolError::access_denied("no grant"))
					} else {
						Ok(json!({ "changed": true, "revision": 1 }))
					}
				}
			},
		));

		assert_eq!(errors, 1);
		assert_eq!(changes.len(), 3);
		assert_eq!(changes[0]["index"], 0);
		assert_eq!(changes[1]["index"], 1);
		assert_eq!(changes[2]["error"]["code"], codes::ACCESS_DENIED);

		// stop: третья правка не выполняется.
		let (changes, errors) = tauri::async_runtime::block_on(run_edits(
			&edits,
			OnError::Stop,
			false,
			|_name, _args| async move { Err(ToolError::invalid_argument("boom")) },
		));

		assert_eq!(errors, 1);
		assert_eq!(changes.len(), 1, "остановились на первой ошибке");
	}

	#[test]
	fn batch_применяет_три_правки_в_двух_документах() {
		let (state, dir) = app_state("three-edits");

		write_truck(&dir, "a", TRUCK_TWO_FIELDS);
		write_truck(&dir, "b", TRUCK_ONE_FIELD);

		let edits = vec![
			json!({
				"op": "set_field",
				"document": truck("a"),
				"selector": "/Truck/TruckData",
				"attribute": "FuelCapacity",
				"value": "300",
			}),
			json!({
				"op": "set_field",
				"document": truck("b"),
				"selector": "/Truck/TruckData",
				"attribute": "FuelCapacity",
				"value": "60",
			}),
			json!({
				"op": "set_field",
				"document": truck("a"),
				"selector": "/Truck/GameData",
				"attribute": "Price",
				"value": "10",
			}),
		];
		let (changes, errors) = tauri::async_runtime::block_on(run_edits(
			&edits,
			OnError::Stop,
			false,
			|name, args| {
				let state = &state;

				async move { dispatch(state, name, args) }
			},
		));

		assert_eq!(errors, 0);
		assert_eq!(changes.len(), 3);
		assert_eq!(changes[0]["document"]["name"], "a");
		assert_eq!(changes[0]["before"], "200");
		assert_eq!(changes[0]["after"], "300");
		assert_eq!(changes[1]["document"]["name"], "b");
		assert_eq!(changes[2]["document"]["name"], "a");

		let documents = state.documents();
		let dirty: Vec<String> = documents
			.dirty()
			.into_iter()
			.map(|info| info.name)
			.collect();

		assert_eq!(dirty, ["a", "b"], "правки в памяти, диск не тронут");
		assert!(
			fs::read_to_string(dir.join("mainTemp/[media]/classes/trucks/a.xml"))
				.unwrap()
				.contains("FuelCapacity=\"200\""),
			"файл не сохранён без save"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn batch_dry_run_не_меняет_память() {
		let (state, dir) = app_state("dry-run");

		write_truck(&dir, "a", TRUCK_TWO_FIELDS);

		let edits = vec![json!({
			"op": "set_field",
			"document": truck("a"),
			"selector": "/Truck/TruckData",
			"attribute": "FuelCapacity",
			"value": "300",
		})];
		let (changes, errors) =
			tauri::async_runtime::block_on(run_edits(&edits, OnError::Stop, true, |name, args| {
				let state = &state;

				async move { dispatch(state, name, args) }
			}));

		assert_eq!(errors, 0);
		assert_eq!(changes[0]["changed"], true);
		assert_eq!(changes[0]["before"], "200");
		assert_eq!(changes[0]["after"], "300");

		let documents = state.documents();

		assert!(documents.dirty().is_empty(), "память не изменена");
		assert_eq!(
			documents.list()[0].revision,
			0,
			"версия не выросла в dryRun"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn batch_expect_конфликт_не_применяет_правку() {
		let (state, dir) = app_state("expect");

		write_truck(&dir, "a", TRUCK_TWO_FIELDS);

		let edits = vec![json!({
			"op": "set_field",
			"document": truck("a"),
			"selector": "/Truck/TruckData",
			"attribute": "FuelCapacity",
			"value": "300",
			"expect": "999",
		})];
		let (changes, errors) = tauri::async_runtime::block_on(run_edits(
			&edits,
			OnError::Stop,
			false,
			|name, args| {
				let state = &state;

				async move { dispatch(state, name, args) }
			},
		));

		assert_eq!(errors, 1);
		assert_eq!(changes[0]["error"]["code"], codes::CONFLICT);
		assert_eq!(changes[0]["error"]["current"], "200");
		assert_eq!(changes[0]["error"]["expected"], "999");

		{
			let documents = state.documents();

			assert!(documents.dirty().is_empty(), "правка не применена");
		}
		assert_eq!(
			resolve_fuel_capacity(&state, "a").as_deref(),
			Some("200"),
			"значение не изменилось"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn сохранение_после_ошибок_только_с_save_partial() {
		assert!(should_save(true, false, 0, false));
		assert!(!should_save(false, false, 0, false));
		assert!(!should_save(true, true, 0, false), "dryRun не сохраняет");
		assert!(!should_save(true, false, 1, false), "ошибка отменяет save");
		assert!(should_save(true, false, 1, true), "savePartial сохраняет");
	}

	/// Dispatch тестов: инструменты записи без Tauri-обработчиков.
	fn dispatch(state: &AppState, name: &str, args: Value) -> Result<Value, ToolError> {
		match name {
			"sxmle_set_fields" => Ok(write::set_fields_apply(state, &args)?.value),
			"sxmle_write_file" => Ok(write::write_file_apply(state, &args)?.value),
			"sxmle_set_action" => Ok(write::set_action_apply(state, &args)?.value),
			other => Err(ToolError::invalid_argument(format!(
				"Инструмент {other} в тесте не поддержан."
			))),
		}
	}

	/// Текущее `FuelCapacity` открытого документа трака.
	fn resolve_fuel_capacity(state: &AppState, name: &str) -> Option<String> {
		let local_state = state;
		let documents = local_state.documents();
		let info = documents
			.list()
			.into_iter()
			.find(|info| info.name == name)?;
		let document = documents.get(&info.doc_id).ok()?;

		sxmle_domain::xml::resolve(document.document(), "/Truck/TruckData")
			.ok()?
			.attr_value("FuelCapacity")
	}
}
