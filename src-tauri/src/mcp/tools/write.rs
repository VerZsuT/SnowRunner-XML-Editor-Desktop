//! Инструменты записи MCP: полный XML, поля, действия, сохранение и отмена.
//!
//! Полный доступ к документу — база (план 14, §4.12): `sxmle_write_file` читает
//! реальное дерево через `sxmle_read_file` и заменяет его целиком, а известные
//! поля попадают в журнал при сохранении сами. Ускорители `set_fields` и
//! `set_action` — тонкий слой для частых задач. Правки живут в памяти до
//! `sxmle_save`; сохранение идёт единым сценарием [`SaveSession`]
//! (журнал полей, отпечаток архива, занятость, пересборка `.pak`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Map, Value, json};
use sxmle_app::action_baselines::ActionBaseline;
use sxmle_app::actions::{self as actions, ActionError, Crane, Trailer};
use sxmle_app::changes;
use sxmle_app::documents::{Document, DocumentInfo, DocumentKind, PendingEntry};
use sxmle_app::edit::{self, ReplaceError, ReplaceRequest};
use sxmle_app::editable;
use sxmle_app::entries as app_entries;
use sxmle_app::game::{GameDirs, GameFiles};
use sxmle_app::integrity::{self, ArchiveState};
use sxmle_app::save::{SaveReason, SaveRequest, SaveSession};
use sxmle_app::search::{ResolveError, ResolveTrust, Resolved, SearchKind};
use sxmle_domain::game::editable as field_rules;
use sxmle_domain::game::position::Position;
use sxmle_domain::game::value::{self as field_value, FieldValue};
use sxmle_domain::xml::{XmlDocument, XmlError, ensure_path, resolve, resolve_mut};
use tauri::{AppHandle, Manager};

use crate::mcp::ai::WriteTicket;
use crate::mcp::entries::invalidate_after_write;
use crate::mcp::error::{ToolError, codes};
use crate::save_progress::run_save;
use crate::state::AppState;

use super::{
	ToolDef, ToolFuture, bool_arg, name_index, object_schema, optional_string, string_arg,
};

/// Сколько изменённых известных полей перечислять в `warnings`.
const WARNING_LIMIT: usize = 50;

/// Название вида документа в аргументах и ответах MCP.
fn kind_name(kind: DocumentKind) -> &'static str {
	match kind {
		DocumentKind::Truck => "truck",
		DocumentKind::Trailer => "trailer",
		DocumentKind::Engines => "engines",
		DocumentKind::Gearboxes => "gearboxes",
		DocumentKind::Suspensions => "suspensions",
		DocumentKind::Winches => "winches",
		DocumentKind::Wheels => "wheels",
		DocumentKind::Wheel => "wheel",
		DocumentKind::Addon => "addon",
	}
}

/// Вид документа по названию из аргументов.
///
/// Принимаются имена DTO (`engines`, `gearboxes`, …) и единственное число
/// (`engine`, `gearbox`, …): агент берёт слова как из списков, так и из
/// документации, и не должен спотыкаться о форму.
fn parse_kind(name: &str) -> Result<DocumentKind, ToolError> {
	match name.trim().to_lowercase().as_str() {
		"truck" | "trucks" => Ok(DocumentKind::Truck),
		"trailer" | "trailers" => Ok(DocumentKind::Trailer),
		"engine" | "engines" => Ok(DocumentKind::Engines),
		"gearbox" | "gearboxes" => Ok(DocumentKind::Gearboxes),
		"suspension" | "suspensions" => Ok(DocumentKind::Suspensions),
		"winch" | "winches" => Ok(DocumentKind::Winches),
		"wheel" => Ok(DocumentKind::Wheel),
		"wheels" => Ok(DocumentKind::Wheels),
		"addon" | "addons" => Ok(DocumentKind::Addon),
		other => Err(
			ToolError::invalid_argument(format!("Unknown document kind: `{other}`.")).with_hint(
				"Use one of: truck, trailer, engines, gearboxes, suspensions, winches, wheels, addon.",
			),
		),
	}
}

/// Адрес документа из аргумента `document`: `{kind, name, mod?}` или `{kind, path}`.
struct DocumentAddress {
	/// Вид документа.
	kind: DocumentKind,

	/// Имя файла без расширения (для адресации по виду).
	name: Option<String>,

	/// Мод, файлы которого ищутся раньше основной игры.
	mod_name: Option<String>,

	/// Путь файла аддона из списка аддонов.
	path: Option<String>,
}

/// Строковое поле объекта-аргумента.
fn map_string(map: &Map<String, Value>, key: &str) -> Result<Option<String>, ToolError> {
	match map.get(key) {
		None | Some(Value::Null) => Ok(None),
		Some(Value::String(value)) => Ok(Some(value.clone())),
		Some(_) => Err(ToolError::invalid_argument(format!(
			"Argument `document.{key}` must be a string."
		))),
	}
}

/// Разбирает аргумент `document`.
fn document_address(args: &Value) -> Result<DocumentAddress, ToolError> {
	let document = args.get("document").ok_or_else(|| {
		ToolError::invalid_argument("Argument `document` is required.").with_hint(
			"Pass {kind, name, mod?} — the same address sxmle_read_file and sxmle_search return.",
		)
	})?;
	let map = document
		.as_object()
		.ok_or_else(|| ToolError::invalid_argument("Argument `document` must be an object."))?;
	let kind = map
		.get("kind")
		.and_then(Value::as_str)
		.ok_or_else(|| ToolError::invalid_argument("Argument `document.kind` must be a string."))
		.and_then(parse_kind)?;
	let name = map_string(map, "name")?;
	let path = map_string(map, "path")?;
	let mod_name = map_string(map, "mod")?;

	if name.is_none() && path.is_none() {
		return Err(ToolError::invalid_argument(
			"Document must have `name` (or `path` for an addon).",
		));
	}

	Ok(DocumentAddress {
		kind,
		name,
		mod_name,
		path,
	})
}

/// Выбранный документ: `docId` и, если имя разрешалось резолвером, эхо выбора.
struct Target {
	/// Идентификатор открытого документа.
	doc_id: String,

	/// Разрешённое имя (`resolved` в ответе, план 14, §7.8).
	resolved: Option<Resolved>,
}

/// Вид индекса имён для вида документа.
fn search_kind(kind: DocumentKind) -> SearchKind {
	match kind {
		DocumentKind::Truck => SearchKind::Truck,
		DocumentKind::Trailer => SearchKind::Trailer,
		DocumentKind::Engines => SearchKind::Engine,
		DocumentKind::Gearboxes => SearchKind::Gearbox,
		DocumentKind::Suspensions => SearchKind::Suspension,
		DocumentKind::Winches => SearchKind::Winch,
		DocumentKind::Wheels | DocumentKind::Wheel => SearchKind::Wheel,
		DocumentKind::Addon => SearchKind::Addon,
	}
}

/// Индекс имён из общего помощника MCP (ревизия + отпечаток источников).
///
/// Резолвер записи обязан замечать смену файлов игры и модов так же, как
/// чтение: раньше индекс строился здесь один раз и внешние изменения не видел.
/// Входные данные и индекс считает `super::name_index`.
fn resolve_name(
	state: &AppState,
	name: &str,
	kind: DocumentKind,
	mod_name: Option<&str>,
) -> Result<Resolved, ToolError> {
	let index = name_index(state);
	let kinds = [search_kind(kind)];

	match index.resolve(name, ResolveTrust::Reliable, &kinds, mod_name, "en") {
		Ok(resolved) => Ok(resolved),
		Err(ResolveError::Ambiguous { valid }) => Err(ToolError::new(
			codes::AMBIGUOUS,
			format!("Several documents match `{name}`; nothing was changed."),
		)
		.with_valid(serde_json::to_value(&valid).unwrap_or(Value::Null))
		.with_hint("Ask the user which one, then call again with its exact name from `valid`.")),
		Err(ResolveError::NotFound { valid }) => Err(ToolError::not_found(format!(
			"Document not found: `{name}`."
		))
		.with_valid(serde_json::to_value(&valid).unwrap_or(Value::Null))
		.with_hint(
			"Call sxmle_search with the user wording and use an exact name from its results.",
		)),
	}
}

/// Открывает документ по разрешённому имени.
///
/// Билет проверяется под тем же замком документов, где документ регистрируется:
/// запоздавший вызов после выхода из режима не должен оставить в реестре
/// `dirty`-документ (план 16, §3.1). `None` — открытие не мутирует (`sxmle_open`).
fn open_resolved(
	state: &AppState,
	resolved: &Resolved,
	kind: DocumentKind,
	ticket: Option<&WriteTicket>,
) -> Result<String, ToolError> {
	let mut documents = state.documents();

	if let Some(ticket) = ticket {
		ticket.ensure_mode(state.ai())?;
	}

	if resolved.path.is_empty() {
		let files = GameFiles::new(
			GameDirs::from_paths(state.paths()),
			resolved.mod_name.clone(),
		);

		return documents
			.open(&files, kind, &resolved.name)
			.map(|info| info.doc_id)
			.map_err(document_error);
	}

	let files = GameFiles::new(GameDirs::from_paths(state.paths()), None);

	documents
		.open_at(&files, kind, Path::new(&resolved.path))
		.map(|info| info.doc_id)
		.map_err(document_error)
}

/// Документ инструмента: `docId` продвинутого API или адрес `document`.
///
/// `ticket` — билет права записи из этапа 2; `None` только у `sxmle_open`,
/// который не мутирует и не требует режима.
fn resolve_target(
	state: &AppState,
	args: &Value,
	ticket: Option<&WriteTicket>,
) -> Result<Target, ToolError> {
	if let Some(doc_id) = optional_string(args, "docId")? {
		state.documents().get(&doc_id).map_err(document_error)?;

		return Ok(Target {
			doc_id,
			resolved: None,
		});
	}

	let address = document_address(args)?;

	if let Some(path) = &address.path {
		let files = GameFiles::new(
			GameDirs::from_paths(state.paths()),
			address.mod_name.clone(),
		);
		let requested = Path::new(path);

		if !requested.is_absolute() {
			return Err(ToolError::access_denied(
				"Path must be absolute: pass the `path` from sxmle_get_vehicle.",
			));
		}

		if !files.is_game_file(requested) {
			return Err(ToolError::access_denied(format!(
				"Path is outside the unpacked game data: {}",
				requested.display()
			))
			.with_hint("Pass the `path` from sxmle_get_vehicle addons list or `sxmle_search`."));
		}

		// `..`, `.` и ссылки не должны менять ни файл, ни имя записи: путь,
		// который откроется, обязан совпасть с канонической целью.
		let canonical_name = files.canonical_archive_name(requested).ok_or_else(|| {
			ToolError::access_denied(format!(
				"Path cannot be resolved inside the game data: {}",
				requested.display()
			))
		})?;
		let requested_name = files.archive_name(requested);

		if !requested_name.eq_ignore_ascii_case(&canonical_name) {
			return Err(ToolError::access_denied(format!(
				"Path `{}` resolves to another file (`{canonical_name}`): `..` and links are not allowed.",
				requested.display()
			))
			.with_hint(
				"Use the canonical path from sxmle_get_vehicle or address the document by `name`.",
			));
		}

		if !app_entries::is_editor_document_path(&canonical_name)
			&& !name_index(state).has_addon(&canonical_name)
		{
			return Err(ToolError::access_denied(format!(
				"Path `{}` addresses archive entry `{canonical_name}`: it is neither an editor document nor a listed addon.",
				requested.display()
			))
			.with_hint(
				"Address documents by `name` or `docId`; pass `path` only for an addon returned by sxmle_get_vehicle. Other archive entries need sxmle_request_archive_access.",
			));
		}

		// Открываем исходный путь: он уже доказанно не алиас, поэтому
		// `Documents::open_at` посчитает то же имя записи.
		let mut documents = state.documents();

		if let Some(ticket) = ticket {
			ticket.ensure_mode(state.ai())?;
		}

		let info = documents
			.open_at(&files, address.kind, requested)
			.map_err(document_error)?;

		return Ok(Target {
			doc_id: info.doc_id,
			resolved: None,
		});
	}

	let name = address
		.name
		.as_deref()
		.ok_or_else(|| ToolError::invalid_argument("Document `name` is required."))?;
	let stem = name.strip_suffix(".xml").unwrap_or(name);

	if stem.contains(['/', '\\', ':']) {
		return Err(ToolError::invalid_argument(format!(
			"Document `name` must be a file name, not a path: `{name}`."
		))
		.with_hint("For an addon opened by path pass `path` instead of `name`."));
	}

	let resolved = resolve_name(state, stem, address.kind, address.mod_name.as_deref())?;
	let doc_id = open_resolved(state, &resolved, address.kind, ticket)?;

	Ok(Target {
		doc_id,
		resolved: Some(resolved),
	})
}

/// Траковая машина по имени: трак, затем прицеп.
fn resolve_vehicle(
	state: &AppState,
	args: &Value,
	ticket: Option<&WriteTicket>,
) -> Result<Target, ToolError> {
	let vehicle = string_arg(args, "vehicle")?;
	let mod_name = optional_string(args, "mod")?;
	let stem = vehicle.strip_suffix(".xml").unwrap_or(&vehicle);

	match resolve_name(state, stem, DocumentKind::Truck, mod_name.as_deref()) {
		Ok(resolved) => {
			let doc_id = open_resolved(state, &resolved, DocumentKind::Truck, ticket)?;

			Ok(Target {
				doc_id,
				resolved: Some(resolved),
			})
		}
		Err(error) if error.code == codes::NOT_FOUND => {
			let resolved = resolve_name(state, stem, DocumentKind::Trailer, mod_name.as_deref())?;
			let doc_id = open_resolved(state, &resolved, DocumentKind::Trailer, ticket)?;

			Ok(Target {
				doc_id,
				resolved: Some(resolved),
			})
		}
		Err(error) => Err(error),
	}
}

/// Эхо разрешённого имени в ответе инструмента.
fn attach_resolved(mut value: Value, resolved: &Option<Resolved>) -> Value {
	let Some(resolved) = resolved else {
		return value;
	};
	let Ok(echo) = serde_json::to_value(resolved) else {
		return value;
	};

	if let Some(object) = value.as_object_mut() {
		object.insert("resolved".to_owned(), echo);
	}

	value
}

/// Эхо адреса документа в ответе инструмента (план 14, §7.8).
pub(crate) fn document_echo(info: &DocumentInfo) -> Value {
	json!({
		"kind": kind_name(info.kind),
		"name": info.name,
		"archiveName": info.archive_name,
		"mod": info.mod_name,
		"dlc": info.dlc,
	})
}

/// Ошибка реестра документов в формате инструмента.
fn document_error(error: sxmle_app::documents::DocumentError) -> ToolError {
	use sxmle_app::documents::DocumentError;
	use sxmle_app::game::GameError;

	let message = error.to_string();

	match &error {
		DocumentError::NotFound(_) => ToolError::not_found(message).with_hint(
			"Open the document with sxmle_read_file/sxmle_get_vehicle first or pass its address.",
		),
		DocumentError::Dirty(_) => ToolError::conflict(message)
			.with_hint("Pass `discard: true` to close the document and drop the edits."),
		DocumentError::StaleRevision { .. } => ToolError::conflict(message)
			.with_hint("Re-read the document and retry with the new revision."),
		DocumentError::Selector(sxmle_domain::xml::SelectorError::NotFound(_)) => {
			ToolError::not_found(message)
		}
		DocumentError::Xml(_) => invalid_xml(&error),
		DocumentError::Game(GameError::NotFound(_)) => ToolError::not_found(message).with_hint(
			"The name is not found; call sxmle_search and use the exact name from its results.",
		),
		DocumentError::Game(GameError::Xml { .. }) => ToolError::new(codes::INVALID_XML, message),
		_ => ToolError::internal(message),
	}
}

/// Ошибка `XmlError` в формате инструмента: с позицией из парсера.
fn xml_error(error: &XmlError) -> ToolError {
	let mut tool_error = ToolError::new(codes::INVALID_XML, error.to_string())
		.with_hint("Fix the XML and retry; the document tree was not changed.");

	match error {
		XmlError::Syntax { position, .. } | XmlError::InvalidUtf8 { position } => {
			tool_error = tool_error.with_extra("position", *position);
		}
		_ => {}
	}

	tool_error
}

/// Ошибка разбора документа как XML.
fn invalid_xml(error: &sxmle_app::documents::DocumentError) -> ToolError {
	match error {
		sxmle_app::documents::DocumentError::Xml(xml) => xml_error(xml),
		_ => ToolError::new(codes::INVALID_XML, error.to_string()),
	}
}

/// Ошибка замены дерева в формате инструмента.
fn replace_error(error: ReplaceError) -> ToolError {
	match error {
		ReplaceError::Document(error) => document_error(error),
		ReplaceError::Xml(xml) => xml_error(&xml),
		ReplaceError::TooLarge { size, limit } => ToolError::new(
			codes::FILE_TOO_LARGE,
			format!("XML is {size} bytes; the write limit is {limit} bytes."),
		)
		.with_hint("Edit known fields with sxmle_set_fields instead of replacing the whole file.")
		.with_extra("size", size)
		.with_extra("limit", limit),
		ReplaceError::RootChanged { expected, actual } => ToolError::invalid_argument(format!(
			"The root element changed: expected {expected}, got {actual}."
		))
		.with_hint("Keep the top-level elements of the document; edit inside them."),
		ReplaceError::StaleHash { current, expected } => {
			ToolError::conflict("File hash does not match `expectHash`; the file is unchanged.")
				.with_current_expected(current, expected)
				.with_hint("Read the file again with sxmle_read_file and retry with its new hash.")
		}
	}
}

/// Ошибка действия с аддонами в формате инструмента.
fn action_error(error: ActionError) -> ToolError {
	match error {
		ActionError::SocketNotFound(socket) => ToolError::not_found(error.to_string()).with_hint(
			format!("The truck has no `{socket}` socket: the action cannot be enabled without it."),
		),
		other => ToolError::invalid_argument(other.to_string()),
	}
}

/// Значение поля в JSON: `null` — атрибута нет.
fn value_json(value: Option<&str>) -> Value {
	match value {
		Some(value) => Value::String(value.to_owned()),
		None => Value::Null,
	}
}

/// Текущее значение известного поля: из реального дерева, иначе из вида.
fn current_field_value(
	document: &Document,
	selector: &str,
	attribute: &str,
) -> Result<Option<String>, ToolError> {
	match resolve(document.document(), selector) {
		Ok(element) => Ok(element.attr_value(attribute)),
		Err(sxmle_domain::xml::SelectorError::NotFound(_)) => {
			match resolve(document.view(), selector) {
				Ok(element) => Ok(element.attr_value(attribute)),
				Err(error) => Err(document_error(error.into())),
			}
		}
		Err(error) => Err(document_error(error.into())),
	}
}

/// Одно поле запроса `sxmle_set_fields`.
struct FieldEdit {
	/// Путь элемента.
	selector: String,

	/// Имя атрибута.
	attribute: String,

	/// Новое значение; `Null` удаляет атрибут.
	value: FieldValue,

	/// Ожидаемое текущее значение (compare-and-swap); Some(None) — атрибута нет.
	expect: Option<Option<String>>,
}

impl FieldEdit {
	/// Значение в виде текста атрибута; `None` — удалить атрибут.
	///
	/// Формат задан `sxmle_domain::game::value::format` — тот же, что у
	/// `set_field`, поэтому XML совпадает.
	fn formatted(&self) -> Option<String> {
		field_value::format(&self.value)
	}
}

/// Разбирает значение поля из JSON в типизированное [`FieldValue`].
///
/// Принимаются строка (сырой текст атрибута), число, `bool`, массив строк,
/// позиция `{x, y, z}` и `null` (удалить атрибут). Всё остальное — ошибка
/// аргумента: формат значения задан в одном месте, догадываться не нужно.
fn parse_field_value(map: &Map<String, Value>, attribute: &str) -> Result<FieldValue, ToolError> {
	let hint = "Use a string, number, boolean, array of strings, {x, y, z} position or null.";

	match map.get("value") {
		None | Some(Value::Null) => Ok(FieldValue::Null),
		Some(Value::String(value)) => Ok(FieldValue::String(value.clone())),
		Some(Value::Bool(value)) => Ok(FieldValue::Bool(*value)),
		Some(Value::Number(value)) => match value.as_f64() {
			Some(value) => Ok(FieldValue::Number(value)),
			None => Err(ToolError::invalid_argument(format!(
				"Value of `{attribute}` must be a finite number."
			))
			.with_hint(hint)),
		},
		Some(Value::Array(items)) => items
			.iter()
			.map(|item| match item {
				Value::String(item) => Ok(item.clone()),
				_ => Err(ToolError::invalid_argument(format!(
					"Value of `{attribute}` must be an array of strings."
				))
				.with_hint(hint)),
			})
			.collect::<Result<Vec<String>, ToolError>>()
			.map(FieldValue::List),
		Some(Value::Object(position)) => {
			parse_position(position, attribute).map(FieldValue::Position)
		}
	}
}

/// Разбирает позицию `{x, y, z}` в [`Position`].
fn parse_position(position: &Map<String, Value>, attribute: &str) -> Result<Position, ToolError> {
	for key in position.keys() {
		if !matches!(key.as_str(), "x" | "y" | "z") {
			return Err(ToolError::invalid_argument(format!(
				"Position `{attribute}` has unknown coordinate `{key}`."
			))
			.with_hint("Pass only numeric x, y, z; or the string form `(x; y; z)`."));
		}
	}

	let coordinate = |name: &str| -> Result<f64, ToolError> {
		match position.get(name) {
			Some(Value::Number(value)) => value.as_f64().ok_or_else(|| {
				ToolError::invalid_argument(format!(
					"Position `{attribute}` needs a finite numeric `{name}`."
				))
			}),
			_ => Err(ToolError::invalid_argument(format!(
				"Position `{attribute}` needs a numeric `{name}` coordinate."
			))
			.with_hint("Pass {x, y, z} numbers; or the string form `(x; y; z)`.")),
		}
	};

	Ok(Position::new(
		coordinate("x")?,
		coordinate("y")?,
		coordinate("z")?,
	))
}

/// Разбирает и проверяет поля запроса, включая правила редактора.
fn parse_fields(
	args: &Value,
	rules: &'static [field_rules::FieldRule],
) -> Result<Vec<FieldEdit>, ToolError> {
	let fields = args
		.get("fields")
		.and_then(Value::as_array)
		.ok_or_else(|| ToolError::invalid_argument("Argument `fields` must be an array."))?;

	if fields.is_empty() {
		return Err(ToolError::invalid_argument(
			"Argument `fields` must not be empty.",
		));
	}

	let mut edits = Vec::with_capacity(fields.len());

	for field in fields {
		let map = field.as_object().ok_or_else(|| {
			ToolError::invalid_argument("Each item of `fields` must be an object.")
		})?;
		let selector = map
			.get("selector")
			.and_then(Value::as_str)
			.ok_or_else(|| ToolError::invalid_argument("Each field needs a string `selector`."))?
			.to_owned();
		let attribute = map
			.get("attribute")
			.and_then(Value::as_str)
			.ok_or_else(|| ToolError::invalid_argument("Each field needs a string `attribute`."))?
			.to_owned();
		let value = parse_field_value(map, &attribute)?;
		let expect = if map.contains_key("expect") {
			match map.get("expect") {
				Some(Value::String(value)) => Some(Some(value.clone())),
				Some(Value::Null) | None => Some(None),
				Some(_) => {
					return Err(ToolError::invalid_argument(
						"Argument `expect` must be a string or null.",
					));
				}
			}
		} else {
			None
		};

		validate_field(rules, &selector, &attribute)?;
		edits.push(FieldEdit {
			selector,
			attribute,
			value,
			expect,
		});
	}

	Ok(edits)
}

/// Проверяет, что поле известно редактору; иначе — `invalidArgument` с `valid`.
fn validate_field(
	rules: &'static [field_rules::FieldRule],
	selector: &str,
	attribute: &str,
) -> Result<(), ToolError> {
	if field_rules::label(rules, selector, attribute).is_some() {
		return Ok(());
	}

	let valid: Vec<Value> = rules
		.iter()
		.filter(|rule| rule.path.matches(selector))
		.map(|rule| json!({ "attribute": rule.attribute, "label": rule.label }))
		.collect();

	if valid.is_empty() {
		let all: Vec<Value> = rules
			.iter()
			.map(|rule| json!({ "attribute": rule.attribute, "label": rule.label }))
			.collect();

		return Err(ToolError::invalid_argument(format!(
			"Unknown field `{attribute}` for `{selector}`."
		))
		.with_valid(json!(all))
		.with_hint(
			"The selector matches no editable element; edit the structure with sxmle_write_file.",
		));
	}

	Err(
		ToolError::invalid_argument(format!("Unknown field `{attribute}` for `{selector}`."))
			.with_valid(json!(valid))
			.with_hint("Use one of the listed attributes of this selector."),
	)
}

/// Ставит поле на копию дерева для `dryRun`: реальная ветка или материализация вида.
fn set_field_on_tree(
	tree: &mut XmlDocument,
	view: &XmlDocument,
	field: &FieldEdit,
) -> Result<(Option<String>, bool), ToolError> {
	let value = field.formatted();
	let before = match resolve(tree, &field.selector) {
		Ok(element) => element.attr_value(&field.attribute),
		Err(sxmle_domain::xml::SelectorError::NotFound(_)) => {
			// Поле унаследовано: предок или шаблон. Ветка создаётся в файле.
			match resolve(view, &field.selector) {
				Ok(element) => element.attr_value(&field.attribute),
				Err(error) => return Err(document_error(error.into())),
			}
		}
		Err(error) => return Err(document_error(error.into())),
	};

	if before == value {
		return Ok((before, false));
	}

	if resolve_mut(tree, &field.selector).is_err() {
		ensure_path(tree, &field.selector).map_err(|error| document_error(error.into()))?;
	}

	let element =
		resolve_mut(tree, &field.selector).map_err(|error| document_error(error.into()))?;

	match &value {
		Some(value) => element.set_attr_value(&field.attribute, value),
		None => {
			element.remove_attr_value(&field.attribute);
		}
	}

	Ok((before, true))
}

/// Изменённые известные поля документа — предупреждения `sxmle_write_file`.
///
/// Список нужен агенту: эти поля попадут в журнал при сохранении. Структурные
/// правки в журнал не входят и здесь не перечисляются.
fn known_field_changes(
	kind: DocumentKind,
	before: &XmlDocument,
	after: &XmlDocument,
) -> Vec<Value> {
	let before_fields = changes::collect_fields(kind, before);
	let after_fields = changes::collect_fields(kind, after);
	let mut keys: Vec<&(String, String)> = before_fields.keys().collect();

	for key in after_fields.keys() {
		if !before_fields.contains_key(key) {
			keys.push(key);
		}
	}

	keys.sort();
	keys.dedup();

	let mut warnings = Vec::new();

	for key in keys {
		let before = before_fields.get(key).cloned().flatten();
		let after = after_fields.get(key).cloned().flatten();

		if before == after || warnings.len() >= WARNING_LIMIT {
			continue;
		}

		let (selector, attribute) = key;

		warnings.push(json!({
			"selector": selector,
			"attribute": attribute,
			"before": value_json(before.as_deref()),
			"after": value_json(after.as_deref()),
			"journal": true,
		}));
	}

	warnings
}

/// Результат правки и признак «сохранить после неё».
#[derive(Debug)]
pub(crate) struct Applied {
	/// Ответ инструмента.
	pub(crate) value: Value,

	/// `save:true` — сохранить все несохранённые документы и записи.
	pub(crate) save: bool,
}

/// Сохраняет все dirty-документы и pending-записи; результат `sxmle_save`.
async fn save_all(app: &AppHandle) -> Result<Value, ToolError> {
	save_documents(app, None, None).await
}

/// Присоединяет результат сохранения к ответу правки (`save:true`).
fn with_save(mut value: Value, saved: &Value) -> Value {
	if let Some(object) = value.as_object_mut() {
		object.insert("unsaved".to_owned(), Value::Bool(false));
		object.remove("next");

		for key in ["saved", "entries", "archive"] {
			if let Some(item) = saved.get(key) {
				object.insert(key.to_owned(), item.clone());
			}
		}
	}

	value
}

/// `sxmle_write_file`: замена реального дерева документа присланным XML.
pub(crate) fn write_file_apply(state: &AppState, args: &Value) -> Result<Applied, ToolError> {
	let xml = string_arg(args, "xml")?;
	let expect_hash = optional_string(args, "expectHash")?;
	let save = bool_arg(args, "save", false)?;
	let dry_run = bool_arg(args, "dryRun", false)?;

	if save && dry_run {
		return Err(ToolError::invalid_argument(
			"`save` cannot be combined with `dryRun`.",
		));
	}

	// Предел размера проверяется до разрешения адреса: порядок ошибок прежний.
	edit::check_write_size(&xml).map_err(replace_error)?;

	// Билет берётся до замка документов: отзыв права записи, случившийся пока
	// вызов ждал, отменяет правку под замком (план 16, §3.1).
	let ticket = state.ai().authorize_write()?;
	let target = resolve_target(state, args, Some(&ticket))?;
	let doc_id = target.doc_id.clone();
	let outcome = {
		let mut documents = state.documents();

		ticket.ensure_mode(state.ai())?;

		edit::replace_tree(
			&mut documents,
			&ReplaceRequest {
				doc_id: &doc_id,
				xml: &xml,
				expect_hash: expect_hash.as_deref(),
				dry_run,
			},
		)
		.map_err(replace_error)?
	};
	let warnings = known_field_changes(outcome.info.kind, &outcome.before, &outcome.parsed);

	if dry_run {
		return Ok(Applied {
			value: attach_resolved(
				json!({
					"document": document_echo(&outcome.info),
					"changed": outcome.changed,
					"revision": outcome.info.revision,
					"hash": outcome.previous_hash,
					"dryRunHash": outcome.parsed_hash(),
					"unsaved": outcome.info.dirty,
					"dryRun": true,
					"saved": false,
					"warnings": warnings,
				}),
				&target.resolved,
			),
			save: false,
		});
	}

	let written = outcome
		.written
		.as_ref()
		.ok_or_else(|| ToolError::internal("replace_tree: нет результата записи без dryRun"))?;
	let mut value = json!({
		"document": document_echo(&outcome.info),
		"changed": written.changed,
		"revision": written.revision,
		"hash": written.hash,
		"unsaved": written.dirty,
		"warnings": warnings,
	});

	if written.dirty
		&& let Some(object) = value.as_object_mut()
	{
		object.insert("next".to_owned(), json!("sxmle_save"));
	}

	Ok(Applied {
		value: attach_resolved(value, &target.resolved),
		save,
	})
}

/// `sxmle_set_fields`: правка известных полей с проверкой `expect`.
pub(crate) fn set_fields_apply(state: &AppState, args: &Value) -> Result<Applied, ToolError> {
	let save = bool_arg(args, "save", false)?;
	let dry_run = bool_arg(args, "dryRun", false)?;

	if save && dry_run {
		return Err(ToolError::invalid_argument(
			"`save` cannot be combined with `dryRun`.",
		));
	}

	let ticket = state.ai().authorize_write()?;
	let target = resolve_target(state, args, Some(&ticket))?;
	let doc_id = target.doc_id.clone();
	let (info, rules) = {
		let documents = state.documents();
		let info = documents
			.get(&doc_id)
			.map_err(document_error)?
			.info()
			.clone();
		let rules = editable::rules(info.kind).ok_or_else(|| {
			ToolError::invalid_argument(format!(
				"Document kind `{}` has no editable fields.",
				kind_name(info.kind)
			))
			.with_hint("Edit it with sxmle_write_file instead.")
		})?;

		(info, rules)
	};
	let fields = parse_fields(args, rules)?;

	if dry_run {
		let (changes, revision, unsaved, hash) = {
			let documents = state.documents();
			let document = documents.get(&doc_id).map_err(document_error)?;

			for field in &fields {
				if let Some(expect) = &field.expect {
					let current = current_field_value(document, &field.selector, &field.attribute)?;

					if current.as_deref() != expect.as_deref() {
						return Err(expect_conflict(field, current.as_deref()));
					}
				}
			}

			let mut tree = document.document().clone();
			let mut changes = Vec::with_capacity(fields.len());

			for field in &fields {
				let (before, changed) = set_field_on_tree(&mut tree, document.view(), field)?;

				changes.push(json!({
					"selector": field.selector,
					"attribute": field.attribute,
					"before": value_json(before.as_deref()),
					"after": value_json(field.formatted().as_deref()),
					"changed": changed,
				}));
			}

			let info = document.info();

			(
				changes,
				info.revision,
				info.dirty,
				sxmle_app::documents::document_hash(&tree),
			)
		};

		return Ok(Applied {
			value: attach_resolved(
				json!({
					"document": document_echo(&info),
					"changes": changes,
					"revision": revision,
					"hash": hash,
					"unsaved": unsaved,
					"dryRun": true,
					"saved": false,
				}),
				&target.resolved,
			),
			save: false,
		});
	}

	// Проверка expect до первой мутации: при конфликте ничего не применяется.
	{
		let documents = state.documents();
		let document = documents.get(&doc_id).map_err(document_error)?;

		for field in &fields {
			if let Some(expect) = &field.expect {
				let current = current_field_value(document, &field.selector, &field.attribute)?;

				if current.as_deref() != expect.as_deref() {
					return Err(expect_conflict(field, current.as_deref()));
				}
			}
		}
	}

	let mut changes = Vec::with_capacity(fields.len());
	{
		let mut documents = state.documents();

		ticket.ensure_mode(state.ai())?;

		for field in &fields {
			let revision = documents
				.get(&doc_id)
				.map_err(document_error)?
				.info()
				.revision;
			let before = {
				let document = documents.get(&doc_id).map_err(document_error)?;

				current_field_value(document, &field.selector, &field.attribute)?
			};
			let value = field.formatted();

			documents
				.set_field(
					&doc_id,
					revision,
					&field.selector,
					&field.attribute,
					&field.value,
				)
				.map_err(document_error)?;

			changes.push(json!({
				"selector": field.selector,
				"attribute": field.attribute,
				"before": value_json(before.as_deref()),
				"after": value_json(value.as_deref()),
				"changed": before != value,
			}));
		}
	}

	let (info, hash) = {
		let documents = state.documents();

		(
			documents
				.get(&doc_id)
				.map_err(document_error)?
				.info()
				.clone(),
			documents.hash(&doc_id).map_err(document_error)?,
		)
	};
	let mut value = json!({
		"document": document_echo(&info),
		"changes": changes,
		"revision": info.revision,
		"hash": hash,
		"unsaved": info.dirty,
	});

	if info.dirty
		&& !save
		&& let Some(object) = value.as_object_mut()
	{
		object.insert("next".to_owned(), json!("sxmle_save"));
	}

	Ok(Applied {
		value: attach_resolved(value, &target.resolved),
		save,
	})
}

/// Конфликт `expect` у поля.
fn expect_conflict(field: &FieldEdit, current: Option<&str>) -> ToolError {
	let field_error = ToolError::conflict(format!(
		"Field `{}` at `{}` does not match `expect`; nothing was changed.",
		field.attribute, field.selector
	));

	match &field.expect {
		Some(expect) => field_error
			.with_current_expected(value_json(current), value_json(expect.as_deref()))
			.with_hint("Re-read the document with sxmle_read_fields and retry."),
		None => field_error.with_hint("Re-read the document and retry."),
	}
}

/// Действие `sxmle_set_action`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VehicleAction {
	/// Кран RU.
	CraneRu,

	/// Кран US.
	CraneUs,

	/// Прицеп скаута.
	TrailerScout,

	/// Обычный прицеп.
	TrailerTruck,

	/// «Банан бандита».
	Bandit,
}

impl VehicleAction {
	/// Действие по имени из аргументов.
	fn parse(name: &str) -> Result<Self, ToolError> {
		match name {
			"craneRu" => Ok(Self::CraneRu),
			"craneUs" => Ok(Self::CraneUs),
			"trailerScout" => Ok(Self::TrailerScout),
			"trailerTruck" => Ok(Self::TrailerTruck),
			"bandit" => Ok(Self::Bandit),
			other => Err(
				ToolError::invalid_argument(format!("Unknown action: `{other}`."))
					.with_hint("Use one of: craneRu, craneUs, trailerScout, trailerTruck, bandit."),
			),
		}
	}

	/// Применяет действие к изменяемому документу.
	fn apply_real(
		self,
		documents: &mut sxmle_app::documents::Documents,
		doc_id: &str,
		enabled: bool,
	) -> Result<bool, ToolError> {
		let revision = documents
			.get(doc_id)
			.map_err(document_error)?
			.info()
			.revision;
		let result = match self {
			Self::CraneRu => documents.set_crane(doc_id, revision, Crane::Ru, enabled),
			Self::CraneUs => documents.set_crane(doc_id, revision, Crane::Us, enabled),
			Self::TrailerScout => documents.set_trailer(doc_id, revision, Trailer::Scout, enabled),
			Self::TrailerTruck => documents.set_trailer(doc_id, revision, Trailer::Truck, enabled),
			Self::Bandit => documents.set_bandit_crane(doc_id, revision, enabled),
		}
		.map_err(document_error)?;

		Ok(result.revision != revision)
	}
}

/// Действия трака для ответа.
fn actions_json(baseline: &ActionBaseline) -> Value {
	json!({
		"craneRu": baseline.crane_ru,
		"craneUs": baseline.crane_us,
		"trailerScout": baseline.trailer_scout,
		"trailerTruck": baseline.trailer_truck,
		"bandit": baseline.bandit,
	})
}

/// `sxmle_set_action`: включение и выключение известных действий трака.
pub(crate) fn set_action_apply(state: &AppState, args: &Value) -> Result<Applied, ToolError> {
	let action = VehicleAction::parse(&string_arg(args, "action")?)?;
	let enabled = match args.get("enabled") {
		Some(Value::Bool(value)) => *value,
		_ => {
			return Err(ToolError::invalid_argument(
				"Argument `enabled` must be a boolean.",
			));
		}
	};
	let save = bool_arg(args, "save", false)?;
	let dry_run = bool_arg(args, "dryRun", false)?;

	if save && dry_run {
		return Err(ToolError::invalid_argument(
			"`save` cannot be combined with `dryRun`.",
		));
	}

	let ticket = state.ai().authorize_write()?;
	let target = resolve_vehicle(state, args, Some(&ticket))?;
	let doc_id = target.doc_id.clone();

	if dry_run {
		let (info, changed, baseline) = {
			let documents = state.documents();
			let document = documents.get(&doc_id).map_err(document_error)?;
			let mut tree = document.document().clone();
			let changed = action_apply_to_tree(action, &mut tree, enabled)?;
			let baseline = actions::baseline(&tree);

			(document.info().clone(), changed, baseline)
		};
		let hash = {
			let documents = state.documents();

			documents.hash(&doc_id).map_err(document_error)?
		};

		return Ok(Applied {
			value: attach_resolved(
				json!({
					"document": document_echo(&info),
					"changed": changed,
					"actions": actions_json(&baseline),
					"revision": info.revision,
					"hash": hash,
					"unsaved": info.dirty,
					"dryRun": true,
					"saved": false,
				}),
				&target.resolved,
			),
			save: false,
		});
	}

	let changed = {
		let mut documents = state.documents();

		ticket.ensure_mode(state.ai())?;
		action.apply_real(&mut documents, &doc_id, enabled)?
	};

	let (info, baseline, hash) = {
		let documents = state.documents();
		let document = documents.get(&doc_id).map_err(document_error)?;

		(
			document.info().clone(),
			actions::baseline(document.document()),
			document.hash(),
		)
	};
	let mut value = json!({
		"document": document_echo(&info),
		"changed": changed,
		"actions": actions_json(&baseline),
		"revision": info.revision,
		"hash": hash,
		"unsaved": info.dirty,
	});

	if info.dirty
		&& !save
		&& let Some(object) = value.as_object_mut()
	{
		object.insert("next".to_owned(), json!("sxmle_save"));
	}

	Ok(Applied {
		value: attach_resolved(value, &target.resolved),
		save,
	})
}

/// Применяет действие к копии дерева для `dryRun`.
fn action_apply_to_tree(
	action: VehicleAction,
	tree: &mut XmlDocument,
	enabled: bool,
) -> Result<bool, ToolError> {
	let changed = match action {
		VehicleAction::CraneRu => actions::set_crane(tree, Crane::Ru, enabled),
		VehicleAction::CraneUs => actions::set_crane(tree, Crane::Us, enabled),
		VehicleAction::TrailerScout => actions::set_trailer(tree, Trailer::Scout, enabled),
		VehicleAction::TrailerTruck => actions::set_trailer(tree, Trailer::Truck, enabled),
		VehicleAction::Bandit => actions::set_bandit_crane(tree, enabled),
	};

	changed.map_err(action_error)
}

/// Выбор документов и записей для сохранения.
#[derive(Debug)]
struct SaveSelection {
	/// Документы, которые нужно записать.
	documents: Vec<DocumentInfo>,

	/// Несохранённые записи архива, которые нужно включить в пересборку.
	entries: Vec<PendingEntry>,
}

/// Собирает выбор сохранения по аргументам `sxmle_save`.
///
/// Без `docIds` сохраняются все dirty-документы, без `entries` — все pending-записи.
/// Билет проверяется под тем же замком документов, где читается выбор:
/// запоздавший `sxmle_save` после выхода из режима отклоняется (план 16, §3.1).
fn save_selection(
	state: &AppState,
	args: &Value,
	ticket: &WriteTicket,
) -> Result<SaveSelection, ToolError> {
	let doc_ids = string_array(args, "docIds")?;
	let entry_names = string_array(args, "entries")?;
	let open = state.documents();

	ticket.ensure_mode(state.ai())?;

	let documents = match doc_ids {
		Some(doc_ids) => doc_ids
			.iter()
			.map(|doc_id| {
				open.get(doc_id)
					.map(|document| document.info().clone())
					.map_err(document_error)
			})
			.collect::<Result<Vec<_>, _>>()?,
		None => open.dirty(),
	};
	let entries = match entry_names {
		Some(names) => names
			.iter()
			.map(|name| {
				open.pending().get(name).cloned().ok_or_else(|| {
					ToolError::not_found(format!("No pending archive entry: {name}")).with_hint(
						"Read the entry with sxmle_read_entry and write it with sxmle_write_entry first.",
					)
				})
			})
			.collect::<Result<Vec<_>, _>>()?,
		None => open.pending().list(),
	};

	Ok(SaveSelection { documents, entries })
}

/// Состояние архива для ответа сохранения.
fn archive_status(state: &AppState) -> Value {
	let path = state.config().initial_path.map(PathBuf::from);
	let store = state.paths().archive_fingerprint();
	let status = integrity::check(path.as_deref(), &store);
	let state_name = match status.state {
		ArchiveState::Ok => "ok",
		ArchiveState::Changed => "changed",
		ArchiveState::Unknown => "unknown",
	};
	let writable = path
		.as_deref()
		.filter(|path| path.is_file())
		.is_some_and(sxmle_app::archive::writable);

	json!({
		"path": path.map(|path| path.to_string_lossy().into_owned()),
		"state": state_name,
		"writable": writable,
		"gameRunning": sxmle_app::game::running(),
	})
}

/// Сохранение через единый сценарий [`SaveSession`].
///
/// `SaveSession::run` добавляет `pending`-записи в пересборку архива и очищает
/// очередь только после успеха: сохранёнными считаются записи, которых после
/// вызова в `pending` уже нет. Занятая операция для агента — `operationBusy`.
async fn save_documents(
	app: &AppHandle,
	doc_ids: Option<&[String]>,
	entries: Option<&[String]>,
) -> Result<Value, ToolError> {
	let state = app.state::<AppState>();
	let ticket = state.ai().authorize_write()?;
	let selection = save_selection(
		&state,
		&json!({
			"docIds": doc_ids,
			"entries": entries,
		}),
		&ticket,
	)?;

	// `begin` отклоняет только занятую операцию: для агента это `operationBusy`.
	let session: Arc<SaveSession<AppState>> =
		Arc::new(SaveSession::<AppState>::begin(&state, SaveReason::Save)?);

	// Выход не мог начаться, пока сессия держит операцию; после `begin`
	// проверка эпохи гарантирует, что режим не выключили до захвата операции.
	ticket.ensure_mode(state.ai())?;

	if selection.documents.is_empty() && selection.entries.is_empty() {
		return Ok(json!({
			"saved": [],
			"entries": [],
			"archive": archive_status(&state),
		}));
	}

	let outcome = run_save(
		app,
		&state,
		session,
		SaveRequest {
			documents: selection.documents.clone(),
			force_rebuild: false,
		},
	)
	.await?;
	let saved = outcome.saved;

	let saved = {
		let documents = state.documents();
		let mut result = Vec::with_capacity(saved.len());

		for item in saved {
			let document = documents
				.get(&item.doc_id)
				.map(|document| document.info().clone())
				.map(|info| document_echo(&info))
				.unwrap_or(Value::Null);

			result.push(json!({
				"docId": item.doc_id,
				"document": document,
				"revision": item.revision,
				"bytes": item.bytes,
			}));
		}

		result
	};
	let entries = {
		let documents = state.documents();
		let saved_entries: Vec<Value> = selection
			.entries
			.iter()
			.filter(|entry| !documents.pending().contains(&entry.archive_name))
			.map(|entry| {
				json!({
					"archiveName": entry.archive_name,
					"bytes": entry.bytes.len(),
					"hash": entry.hash,
				})
			})
			.collect();

		saved_entries
	};
	let unsaved = {
		let documents = state.documents();

		!documents.dirty().is_empty() || !documents.pending().is_empty()
	};

	Ok(json!({
		"saved": saved,
		"entries": entries,
		"unsaved": unsaved,
		"archive": archive_status(&state),
	}))
}

/// `sxmle_discard`: отмена несохранённых правок документов и записей.
///
/// Записи архива возвращаются к содержимому архива: файл в `mainTemp` снова
/// равен архивному, поэтому чтение и полная пересборка отмену не видят.
/// Отмена сериализуется с сохранением: иначе снимок `pending` в
/// `SaveSession::run` разошёлся бы с восстановленным файлом (план 16, этап 3).
fn discard_apply(state: &AppState, args: &Value) -> Result<Value, ToolError> {
	let doc_ids = string_array(args, "docIds")?;
	let entry_names = string_array(args, "entries")?;
	let ticket = state.ai().authorize_write()?;
	// Охранник операции: отмена и сохранение взаимоисключающие.
	let _session = SaveSession::<AppState>::begin(state, SaveReason::Save)?;
	let main_temp = state.paths().main_temp();
	let main_temp = main_temp.is_dir().then_some(main_temp.as_path());
	let mut documents = state.documents();

	// Билет проверяется под замком документов: отзыв права записи, случившийся
	// пока вызов ждал, не должен очистить очередь новой сессии.
	ticket.ensure_mode(state.ai())?;

	let doc_ids = match doc_ids {
		Some(doc_ids) => {
			for doc_id in &doc_ids {
				documents.get(doc_id).map_err(document_error)?;
			}

			doc_ids
		}
		None => documents
			.list()
			.into_iter()
			.map(|info| info.doc_id)
			.collect(),
	};
	let mut discarded = 0_u32;

	for doc_id in doc_ids {
		let dirty = documents
			.get(&doc_id)
			.map(|document| document.info().dirty)
			.unwrap_or(false);

		documents.close(&doc_id, true).map_err(document_error)?;

		if dirty {
			discarded += 1;
		}
	}

	let report =
		app_entries::discard_pending(documents.pending_mut(), main_temp, entry_names.as_deref());
	let remaining = documents
		.list()
		.into_iter()
		.map(|info| document_echo(&info))
		.collect::<Vec<_>>();

	drop(documents);

	// Восстановленный файл снова архивный: кэши `.str`/`_templates` нужно
	// перестроить так же, как после записи, иначе поиск и переводы останутся
	// с отменённой правкой. `invalidate_after_write` берёт замок сам, поэтому
	// вызывается после `drop(documents)`.
	for name in &report.restored {
		invalidate_after_write(state, name);
	}

	Ok(json!({
		"discarded": discarded,
		"entriesDiscarded": report.discarded,
		"leftover": report.leftover,
		"documents": remaining,
	}))
}

/// `sxmle_open`: открытие документа продвинутого API.
fn open_apply(state: &AppState, args: &Value) -> Result<Value, ToolError> {
	// Открытие не мутирует реестр: билет не нужен, `None`.
	let target = resolve_target(state, args, None)?;
	let info = state
		.documents()
		.get(&target.doc_id)
		.map_err(document_error)?
		.info()
		.clone();
	let value =
		serde_json::to_value(&info).map_err(|error| ToolError::internal(error.to_string()))?;

	Ok(attach_resolved(value, &target.resolved))
}

/// `sxmle_close`: закрытие документа продвинутого API.
fn close_apply(state: &AppState, args: &Value) -> Result<Value, ToolError> {
	let doc_id = string_arg(args, "docId")?;
	let discard = bool_arg(args, "discard", false)?;
	let mut documents = state.documents();
	let dirty = documents.get(&doc_id).map_err(document_error)?.info().dirty;

	documents
		.close(&doc_id, discard)
		.map_err(|error| match error {
			sxmle_app::documents::DocumentError::Dirty(_) => ToolError::conflict(format!(
				"Document {doc_id} has unsaved edits; nothing was closed."
			))
			.with_hint("Pass `discard: true` to drop the edits, or call sxmle_save first."),
			other => document_error(other),
		})?;

	let remaining = documents
		.list()
		.into_iter()
		.map(|info| document_echo(&info))
		.collect::<Vec<_>>();

	Ok(json!({
		"closed": true,
		"discarded": dirty && discard,
		"documents": remaining,
	}))
}

/// Массив строк из аргумента; None — аргумент не передан или пуст.
fn string_array(args: &Value, key: &str) -> Result<Option<Vec<String>>, ToolError> {
	match args.get(key) {
		None | Some(Value::Null) => Ok(None),
		Some(Value::Array(items)) => {
			if items.is_empty() {
				return Ok(None);
			}

			let mut values = Vec::with_capacity(items.len());

			for item in items {
				let value = item.as_str().ok_or_else(|| {
					ToolError::invalid_argument(format!(
						"Argument `{key}` must be an array of strings."
					))
				})?;

				values.push(value.to_owned());
			}

			Ok(Some(values))
		}
		Some(_) => Err(ToolError::invalid_argument(format!(
			"Argument `{key}` must be an array of strings."
		))),
	}
}

/// Обработчик `sxmle_write_file`.
fn write_file_handler(app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		let task_app = app.clone();
		let applied = super::blocking(move || {
			let state = task_app.state::<AppState>();

			write_file_apply(&state, &args)
		})
		.await?;
		let mut value = applied.value;

		if applied.save {
			let saved = save_all(&app).await?;

			value = with_save(value, &saved);
		}

		Ok(value)
	})
}

/// Обработчик `sxmle_set_fields`.
fn set_fields_handler(app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		let task_app = app.clone();
		let applied = super::blocking(move || {
			let state = task_app.state::<AppState>();

			set_fields_apply(&state, &args)
		})
		.await?;
		let mut value = applied.value;

		if applied.save {
			let saved = save_all(&app).await?;

			value = with_save(value, &saved);
		}

		Ok(value)
	})
}

/// Обработчик `sxmle_set_action`.
fn set_action_handler(app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		let task_app = app.clone();
		let applied = super::blocking(move || {
			let state = task_app.state::<AppState>();

			set_action_apply(&state, &args)
		})
		.await?;
		let mut value = applied.value;

		if applied.save {
			let saved = save_all(&app).await?;

			value = with_save(value, &saved);
		}

		Ok(value)
	})
}

/// Обработчик `sxmle_save`.
fn save_handler(app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		let doc_ids = string_array(&args, "docIds")?;
		let entries = string_array(&args, "entries")?;

		save_documents(&app, doc_ids.as_deref(), entries.as_deref()).await
	})
}

/// Обработчик `sxmle_discard`.
fn discard_handler(app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		super::blocking(move || {
			let state = app.state::<AppState>();

			discard_apply(&state, &args)
		})
		.await
	})
}

/// Обработчик `sxmle_open`.
fn open_handler(app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		super::blocking(move || {
			let state = app.state::<AppState>();

			open_apply(&state, &args)
		})
		.await
	})
}

/// Обработчик `sxmle_close`.
fn close_handler(app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		super::blocking(move || {
			let state = app.state::<AppState>();

			close_apply(&state, &args)
		})
		.await
	})
}

/// Схема адреса документа.
fn document_schema() -> Value {
	json!({
		"type": "object",
		"description": "Document address: {kind, name, mod?}; an addon may be addressed by {kind:\"addon\", path}.",
		"properties": {
			"kind": { "type": "string", "description": "Document kind: truck, trailer, engines, gearboxes, suspensions, winches, wheels, addon." },
			"name": { "type": "string" },
			"mod": { "type": "string" },
			"path": { "type": "string", "description": "File path from the addons list; use it instead of `name` for addons outside trucks/addons." }
		},
		"required": ["kind"],
	})
}

/// Варианты значения поля: `null` удаляет атрибут.
///
/// Значение типизировано, как у команды `set_field`: строка остаётся сырым
/// текстом атрибута, число, `bool`, список и позиция форматируются в Rust.
pub(crate) fn value_variants() -> Value {
	json!([
		{ "type": "string" },
		{ "type": "number" },
		{ "type": "boolean" },
		{ "type": "array", "items": { "type": "string" } },
		{
			"type": "object",
			"properties": {
				"x": { "type": "number" },
				"y": { "type": "number" },
				"z": { "type": "number" }
			},
			"required": ["x", "y", "z"]
		},
		{ "type": "null" }
	])
}

/// Поле запроса `sxmle_set_fields`.
fn field_schema() -> Value {
	json!({
		"type": "object",
		"properties": {
			"selector": { "type": "string", "description": "Element path from sxmle_read_fields, for example /EngineVariants/Engine." },
			"attribute": { "type": "string", "description": "XML attribute name, for example Torque." },
			"value": {
				"description": "New value: string (raw attribute text), number, boolean, array of strings, {x, y, z} position or null (removes the attribute). The format lives in one place, the same as the set_field command.",
				"oneOf": value_variants()
			},
			"expect": { "type": ["string", "null"], "description": "Compare-and-swap: current value that must match, else conflict." }
		},
		"required": ["selector", "attribute"],
	})
}

/// Описания инструментов записи.
pub fn defs() -> Vec<ToolDef> {
	let mut tools = vec![
		ToolDef {
			name: "sxmle_write_file",
			title: "Write document XML",
			description: "Replace the whole real XML file of a document. The most flexible way to edit structure (sockets, addons, new elements): read the file with sxmle_read_file, change the XML, send it back with the same root element. Validates the 2 MiB limit, XML syntax, unchanged top-level elements and expectHash. The text is UTF-8; the original encoding, BOM and declaration are preserved on save. Does not echo the XML back. Edits stay in memory until sxmle_save unless save is true.",
			schema: || {
				object_schema(
					json!({
						"document": document_schema(),
						"xml": { "type": "string", "description": "Full UTF-8 XML of the real document tree." },
						"expectHash": { "type": "string", "description": "Hash from sxmle_read_file; conflict if the file changed." },
						"save": { "type": "boolean", "description": "Save all unsaved documents and entries right away. Default false." }
					}),
					&["document", "xml"],
				)
			},
			write: true,
			handler: write_file_handler,
		},
		ToolDef {
			name: "sxmle_set_fields",
			title: "Set document fields",
			description: "Set known editable fields by XML selector and attribute. Validates each field against the document editable fields: an unknown selector or attribute returns invalidArgument with the valid names. Values are typed: a string is raw attribute text; a number, boolean, array of strings or {x, y, z} position is formatted once in Rust (same as set_field); null removes the attribute. `expect` is compare-and-swap: a mismatch returns conflict and changes nothing. Repeating the current value returns changed:false. dryRun previews. Prefer it for one known field; edits stay in memory until sxmle_save.",
			schema: || {
				object_schema(
					json!({
						"document": document_schema(),
						"docId": { "type": "string", "description": "Advanced: id of an already open document." },
						"fields": { "type": "array", "items": field_schema() },
						"save": { "type": "boolean", "description": "Save all unsaved documents and entries right away. Default false." },
						"dryRun": { "type": "boolean", "description": "Preview only: return changes without changing memory or disk." }
					}),
					&["fields"],
				)
			},
			write: true,
			handler: set_fields_handler,
		},
		ToolDef {
			name: "sxmle_set_action",
			title: "Toggle vehicle action",
			description: "Enable or disable a known vehicle action: craneRu, craneUs, trailerScout, trailerTruck or bandit. It edits addon socket Names, NamesBlock and AddonsShift; adding reuses the opposite type's socket (craneRu needs craneUs, trailerScout needs trailerTruck). `dryRun` previews on a copy and changes nothing. See guide `api-actions`; edits stay in memory until sxmle_save.",
			schema: || {
				object_schema(
					json!({
						"vehicle": { "type": "string", "description": "Truck or trailer file name." },
						"mod": { "type": "string" },
						"action": { "type": "string", "enum": ["craneRu", "craneUs", "trailerScout", "trailerTruck", "bandit"] },
						"enabled": { "type": "boolean" },
						"save": { "type": "boolean", "description": "Save all unsaved documents and entries right away. Default false." },
						"dryRun": { "type": "boolean", "description": "Preview on a copy: return the resulting actions without changing memory or disk. Still needs AI mode." }
					}),
					&["vehicle", "action", "enabled"],
				)
			},
			write: true,
			handler: set_action_handler,
		},
		ToolDef {
			name: "sxmle_save",
			title: "Save documents",
			description: "Write unsaved document edits (or the listed docIds) to disk, update their .pak archives and refresh the archive fingerprint. Also includes pending archive entries. By default saves all dirty documents and all pending entries. Returns archiveLocked before writing any file when SnowRunner holds the archive, and archiveChanged when the archive was replaced. Call it once at the end of a task.",
			schema: || {
				object_schema(
					json!({
						"docIds": { "type": "array", "items": { "type": "string" }, "description": "Open documents to save; default all dirty." },
						"entries": { "type": "array", "items": { "type": "string" }, "description": "Pending archive entries to save; default all." }
					}),
					&[],
				)
			},
			write: true,
			handler: save_handler,
		},
		ToolDef {
			name: "sxmle_discard",
			title: "Discard unsaved edits",
			description: "Throw away unsaved edits: close documents and drop pending archive entries without writing to disk or archive. By default discards all open documents and all pending entries; docIds and entries select a subset. Cannot be undone. Use it when the user cancels an AI task.",
			schema: || {
				object_schema(
					json!({
						"docIds": { "type": "array", "items": { "type": "string" }, "description": "Open documents to close without saving; default all." },
						"entries": { "type": "array", "items": { "type": "string" }, "description": "Pending archive entries to drop; default all." }
					}),
					&[],
				)
			},
			write: true,
			handler: discard_handler,
		},
		ToolDef {
			name: "sxmle_open",
			title: "Open document (advanced)",
			description: "Advanced API: open a document by {kind, name, mod?} or an addon path and return its docId, revision and dirty state. Prefer sxmle_apply, accelerators and sxmle_write_file: they open documents by name themselves and do not need docId. Opening copies nothing and changes nothing; read_file does the same and closes the document.",
			schema: || object_schema(json!({ "document": document_schema() }), &["document"]),
			write: false,
			handler: open_handler,
		},
		ToolDef {
			name: "sxmle_close",
			title: "Close document (advanced)",
			description: "Advanced API: close an open document by docId. A document with unsaved edits is closed only with discard:true, which drops the edits. Prefer sxmle_discard to drop edits or sxmle_save to keep them. Closing does not write any file.",
			schema: || {
				object_schema(
					json!({
						"docId": { "type": "string" },
						"discard": { "type": "boolean", "description": "Close even with unsaved edits, dropping them." }
					}),
					&["docId"],
				)
			},
			write: true,
			handler: close_handler,
		},
	];

	// `sxmle_apply` живёт в `mcp::batch`: регистрируется здесь, чтобы таблица
	// инструментов (`tools/mod.rs`) не менялась параллельными агентами.
	// `tools::all()` всё равно сортирует инструменты по имени.
	tools.extend(crate::mcp::batch::defs());

	tools
}

#[cfg(test)]
mod tests {
	use std::fs;
	use std::path::{Path, PathBuf};

	use sxmle_app::documents::WRITE_TEXT_LIMIT;
	use sxmle_app::paths::{DataMode, Paths};
	use sxmle_domain::xml::resolve;

	use super::*;

	/// Трак с известным полем, структурой и сокетами.
	const TRUCK: &str = "<Truck>\r\n\t<TruckData FuelCapacity=\"200\">\r\n\t\t<Winch Length=\"14\" />\r\n\t</TruckData>\r\n\t<GameData Price=\"1\">\r\n\t\t<AddonSockets>\r\n\t\t\t<Socket Names=\"MinicraneRU\" />\r\n\t\t\t<Socket Names=\"Trailer\" />\r\n\t\t</AddonSockets>\r\n\t</GameData>\r\n</Truck>\r\n";

	/// Двигатели с известным полем `Torque`.
	const ENGINES: &str =
		"<EngineVariants>\r\n\t<Engine Torque=\"100\" Price=\"1\" />\r\n</EngineVariants>\r\n";

	/// Состояние приложения во временном каталоге.
	///
	/// Режим AI включён: прямые вызовы apply-функций берут билет права записи
	/// так же, как обработчики инструментов. Тесты отказа выключают режим явно.
	fn app_state(prefix: &str) -> (AppState, PathBuf) {
		let dir = test_dir(prefix);

		fs::create_dir_all(dir.join("mainTemp/[media]/classes/trucks")).unwrap();
		fs::create_dir_all(dir.join("mainTemp/[media]/_templates")).unwrap();
		fs::create_dir_all(dir.join("mainTemp/[media]/classes/engines")).unwrap();

		let state = AppState::new(Paths {
			root: dir.clone(),
			data_root: dir.clone(),
			mode: DataMode::Installed,
		});

		state.ai().enter(None);

		(state, dir)
	}

	/// Временный каталог теста.
	fn test_dir(prefix: &str) -> PathBuf {
		let dir =
			std::env::temp_dir().join(format!("sxmle-mcp-write-{prefix}-{}", std::process::id()));

		let _ = fs::remove_dir_all(&dir);
		fs::create_dir_all(&dir).unwrap();

		dir
	}

	/// Пишет файл трака и открывает его через инструмент `sxmle_open`.
	fn open_truck(state: &AppState, dir: &Path, name: &str, source: &str) -> String {
		fs::write(
			dir.join(format!("mainTemp/[media]/classes/trucks/{name}.xml")),
			source,
		)
		.unwrap();

		let value = open_apply(
			state,
			&json!({ "document": { "kind": "truck", "name": name } }),
		)
		.unwrap();

		value["docId"].as_str().unwrap().to_owned()
	}

	#[test]
	fn write_file_меняет_значение_и_структуру() {
		let (state, dir) = app_state("value-structure");
		let doc_id = open_truck(&state, &dir, "truck", TRUCK);
		let before = {
			let documents = state.documents();

			documents.hash(&doc_id).unwrap()
		};
		let xml = TRUCK
			.replace("FuelCapacity=\"200\"", "FuelCapacity=\"350\"")
			.replace(
				"<Winch Length=\"14\" />",
				"<Winch Length=\"20\" />\r\n\t\t<NewNode A=\"1\" />",
			);
		let applied = write_file_apply(
			&state,
			&json!({
				"document": { "kind": "truck", "name": "truck" },
				"xml": xml,
			}),
		)
		.unwrap();
		let value = &applied.value;

		assert_eq!(value["changed"], true);
		assert_eq!(value["revision"], 1);
		assert_eq!(value["unsaved"], true);
		assert_eq!(value["next"], "sxmle_save");
		assert_eq!(value["document"]["kind"], "truck");
		assert_eq!(
			value["document"]["archiveName"],
			"[media]\\classes\\trucks\\truck.xml"
		);
		assert_ne!(value["hash"], before, "хеш изменился");
		assert!(value.get("xml").is_none(), "XML не эхо-ится");

		let document = state.documents();

		assert!(document.get(&doc_id).unwrap().info().dirty);
		assert_eq!(
			resolve(
				document.get(&doc_id).unwrap().document(),
				"/Truck/TruckData/NewNode"
			)
			.unwrap()
			.attr_value("A")
			.as_deref(),
			Some("1"),
			"структура добавлена"
		);
		assert!(
			fs::read_to_string(dir.join("mainTemp/[media]/classes/trucks/truck.xml"))
				.unwrap()
				.contains("FuelCapacity=\"200\""),
			"файл на диске не тронут"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn write_file_предупреждает_о_полях_журнала() {
		let (state, dir) = app_state("warnings");
		fs::write(
			dir.join("mainTemp/[media]/classes/engines/e_ru.xml"),
			ENGINES,
		)
		.unwrap();

		// Структурная правка известных полей не добавляет.
		let applied = write_file_apply(
			&state,
			&json!({
				"document": { "kind": "engines", "name": "e_ru" },
				"xml": ENGINES.replace("<Engine ", "<Engine Extra=\"1\" "),
			}),
		)
		.unwrap();

		assert_eq!(applied.value["warnings"].as_array().map(Vec::len), Some(0));

		// Правка известного поля попадает в warnings с before/after.
		let applied = write_file_apply(
			&state,
			&json!({
				"document": { "kind": "engines", "name": "e_ru" },
				"xml": ENGINES.replace("Torque=\"100\"", "Torque=\"150000\""),
			}),
		)
		.unwrap();
		let warnings = applied.value["warnings"].as_array().unwrap();

		assert_eq!(warnings.len(), 1, "одно известное поле: {warnings:?}");
		assert_eq!(warnings[0]["selector"], "/EngineVariants/Engine");
		assert_eq!(warnings[0]["attribute"], "Torque");
		assert_eq!(warnings[0]["before"], "100");
		assert_eq!(warnings[0]["after"], "150000");
		assert_eq!(warnings[0]["journal"], true);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn write_file_отклоняет_конфликт_и_битый_xml() {
		let (state, dir) = app_state("conflict");
		let _doc_id = open_truck(&state, &dir, "truck", TRUCK);
		let args = |hash: &str| {
			json!({
				"document": { "kind": "truck", "name": "truck" },
				"xml": TRUCK.replace("200", "300"),
				"expectHash": hash,
			})
		};

		let error = write_file_apply(&state, &args("00000000")).unwrap_err();

		assert_eq!(error.code, codes::CONFLICT);
		assert!(error.current.is_some());
		assert_eq!(error.expected, Some(json!("00000000")));

		let real_hash = {
			let documents = state.documents();
			let doc_id = documents.list()[0].doc_id.clone();

			documents.hash(&doc_id).unwrap()
		};
		let applied = write_file_apply(&state, &args(&real_hash)).unwrap();

		assert_eq!(applied.value["changed"], true, "верный хеш принят");

		let error = write_file_apply(
			&state,
			&json!({
				"document": { "kind": "truck", "name": "truck" },
				"xml": "<Truck><TruckData></Truck>",
			}),
		)
		.unwrap_err();

		assert_eq!(error.code, codes::INVALID_XML);
		assert!(error.extra.contains_key("position"), "позиция ошибки");

		let error = write_file_apply(
			&state,
			&json!({
				"document": { "kind": "truck", "name": "truck" },
				"xml": "<Trailer />",
			}),
		)
		.unwrap_err();

		assert_eq!(error.code, codes::INVALID_ARGUMENT);
		assert!(error.message.contains("root element"));

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn write_file_проверяет_предел_и_идемпотентность() {
		let (state, dir) = app_state("limit-idempotent");
		open_truck(&state, &dir, "truck", TRUCK);

		let huge = format!("<Truck>{}`</Truck>", " ".repeat(WRITE_TEXT_LIMIT as usize));
		let error = write_file_apply(
			&state,
			&json!({
				"document": { "kind": "truck", "name": "truck" },
				"xml": huge,
			}),
		)
		.unwrap_err();

		assert_eq!(error.code, codes::FILE_TOO_LARGE);

		let applied = write_file_apply(
			&state,
			&json!({
				"document": { "kind": "truck", "name": "truck" },
				"xml": TRUCK,
			}),
		)
		.unwrap();

		assert_eq!(applied.value["changed"], false);
		assert_eq!(applied.value["revision"], 0);
		assert_eq!(applied.value["unsaved"], false);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn write_file_dry_run_не_меняет_состояние() {
		let (state, dir) = app_state("dry-run");
		open_truck(&state, &dir, "truck", TRUCK);

		let applied = write_file_apply(
			&state,
			&json!({
				"document": { "kind": "truck", "name": "truck" },
				"xml": TRUCK.replace("200", "300"),
				"dryRun": true,
			}),
		)
		.unwrap();
		let value = &applied.value;

		assert_eq!(value["dryRun"], true);
		assert_eq!(value["saved"], false);
		assert_eq!(value["changed"], true);
		assert!(value["dryRunHash"].is_string());
		assert!(!applied.save);

		let documents = state.documents();
		let document = &documents.list()[0];

		assert_eq!(document.revision, 0);
		assert!(!document.dirty);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn set_fields_даёт_before_after_и_идемпотентен() {
		let (state, dir) = app_state("set-fields");
		open_truck(&state, &dir, "truck", TRUCK);

		let args = json!({
			"document": { "kind": "truck", "name": "truck" },
			"fields": [
				{ "selector": "/Truck/TruckData", "attribute": "FuelCapacity", "value": "300" },
				{ "selector": "/Truck/GameData", "attribute": "Price", "value": "5" },
			],
		});
		let applied = set_fields_apply(&state, &args).unwrap();
		let value = &applied.value;
		let changes = value["changes"].as_array().unwrap();

		assert_eq!(changes.len(), 2);
		assert_eq!(changes[0]["before"], "200");
		assert_eq!(changes[0]["after"], "300");
		assert_eq!(changes[0]["changed"], true);
		assert_eq!(changes[1]["changed"], true);
		assert_eq!(value["revision"], 2, "две мутации — две версии");
		assert_eq!(value["unsaved"], true);
		assert_eq!(value["next"], "sxmle_save");
		assert!(value["hash"].is_string());

		let applied = set_fields_apply(&state, &args).unwrap();
		let changes = applied.value["changes"].as_array().unwrap();

		assert_eq!(changes[0]["changed"], false);
		assert_eq!(changes[1]["changed"], false);
		assert_eq!(applied.value["revision"], 2, "повтор не меняет версию");

		// Конфликт expect: правка не применяется.
		let error = set_fields_apply(
			&state,
			&json!({
				"document": { "kind": "truck", "name": "truck" },
				"fields": [{ "selector": "/Truck/TruckData", "attribute": "FuelCapacity", "value": "1", "expect": "200" }],
			}),
		)
		.unwrap_err();

		assert_eq!(error.code, codes::CONFLICT);
		assert_eq!(error.current, Some(json!("300")));
		assert_eq!(error.expected, Some(json!("200")));

		let documents = state.documents();
		let doc_id = documents.list()[0].doc_id.clone();
		let current = resolve(
			documents.get(&doc_id).unwrap().document(),
			"/Truck/TruckData",
		)
		.unwrap()
		.attr_value("FuelCapacity")
		.as_deref()
		.map(str::to_owned);

		drop(documents);
		assert_eq!(current.as_deref(), Some("300"), "значение не изменилось");

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn set_fields_отклоняет_неизвестное_поле_с_valid() {
		let (state, dir) = app_state("set-fields-invalid");
		open_truck(&state, &dir, "truck", TRUCK);

		let error = set_fields_apply(
			&state,
			&json!({
				"document": { "kind": "truck", "name": "truck" },
				"fields": [{ "selector": "/Truck/TruckData", "attribute": "NoSuchAttribute", "value": "1" }],
			}),
		)
		.unwrap_err();

		assert_eq!(error.code, codes::INVALID_ARGUMENT);
		let valid = error.valid.unwrap();

		assert!(
			valid
				.as_array()
				.unwrap()
				.iter()
				.any(|item| item["attribute"] == "FuelCapacity"),
			"valid перечисляет атрибуты селектора: {valid:?}"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn set_fields_dry_run_не_меняет_состояние() {
		let (state, dir) = app_state("set-fields-dry");
		open_truck(&state, &dir, "truck", TRUCK);

		let applied = set_fields_apply(
			&state,
			&json!({
				"document": { "kind": "truck", "name": "truck" },
				"fields": [{ "selector": "/Truck/TruckData", "attribute": "FuelCapacity", "value": "350" }],
				"dryRun": true,
			}),
		)
		.unwrap();
		let value = &applied.value;

		assert_eq!(value["dryRun"], true);
		assert_eq!(value["saved"], false);
		assert_eq!(value["changes"][0]["before"], "200");
		assert_eq!(value["changes"][0]["after"], "350");

		let documents = state.documents();
		let document = &documents.list()[0];

		assert_eq!(document.revision, 0);
		assert!(!document.dirty);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn set_fields_принимает_типизированные_значения() {
		let (state, dir) = app_state("set-fields-typed");
		open_truck(&state, &dir, "truck", TRUCK);

		let applied = set_fields_apply(
			&state,
			&json!({
				"document": { "kind": "truck", "name": "truck" },
				"fields": [
					{ "selector": "/Truck/TruckData", "attribute": "FuelCapacity", "value": 210 },
					{ "selector": "/Truck/GameData", "attribute": "Price", "value": ["RU", "US"] },
					{ "selector": "/Truck/TruckData/Winch", "attribute": "Length", "value": { "x": 1.5, "y": 2, "z": -3 } },
					{ "selector": "/Truck/GameData", "attribute": "UnlockByExploration", "value": true },
					{ "selector": "/Truck/GameData", "attribute": "UnlockByRank", "value": 3 },
				],
			}),
		)
		.unwrap();
		let changes = applied.value["changes"].as_array().unwrap();
		let after: Vec<&Value> = changes.iter().map(|change| &change["after"]).collect();

		assert_eq!(
			after,
			vec![
				&json!("210"),
				&json!("RU,US"),
				&json!("(1.5; 2; -3)"),
				&json!("true"),
				&json!("3"),
			],
			"тип значения и формат"
		);

		{
			let documents = state.documents();
			let tree = documents.get("doc-1").unwrap().document();
			let value = |selector: &str, attribute: &str| {
				resolve(tree, selector)
					.unwrap()
					.attr_value(attribute)
					.map(|value| value.to_owned())
			};

			assert_eq!(
				value("/Truck/TruckData", "FuelCapacity").as_deref(),
				Some("210")
			);
			assert_eq!(value("/Truck/GameData", "Price").as_deref(), Some("RU,US"));
			assert_eq!(
				value("/Truck/TruckData/Winch", "Length").as_deref(),
				Some("(1.5; 2; -3)")
			);
		}

		// Строковое значение по-прежнему принимается как сырой текст.
		let applied = set_fields_apply(
			&state,
			&json!({
				"document": { "kind": "truck", "name": "truck" },
				"fields": [{ "selector": "/Truck/TruckData", "attribute": "FuelCapacity", "value": "300" }],
			}),
		)
		.unwrap();

		assert_eq!(applied.value["changes"][0]["after"], "300");

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn set_fields_отклоняет_мусор_в_значении() {
		let (state, dir) = app_state("set-fields-garbage");
		open_truck(&state, &dir, "truck", TRUCK);

		for value in [
			json!([1, 2]),
			json!({ "x": 1, "y": 2 }),
			json!({ "x": 1, "y": 2, "z": 3, "w": 4 }),
			json!({ "x": "1", "y": 2, "z": 3 }),
		] {
			let error = set_fields_apply(
				&state,
				&json!({
					"document": { "kind": "truck", "name": "truck" },
					"fields": [{ "selector": "/Truck/TruckData", "attribute": "FuelCapacity", "value": value }],
				}),
			)
			.unwrap_err();

			assert_eq!(
				error.code,
				codes::INVALID_ARGUMENT,
				"значение {value}: {error:?}"
			);
			assert!(error.hint.is_some(), "подсказка о формате: {error:?}");
		}

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn mcp_set_fields_и_set_field_дают_один_xml() {
		// Один набор значений: MCP разбирает JSON и вызывает `set_field`, второй
		// реестр идёт тем же `set_field` напрямую — XML обязан совпасть.
		let fields: [(&str, &str, FieldValue); 5] = [
			(
				"/Truck/TruckData",
				"FuelCapacity",
				FieldValue::Number(210.0),
			),
			(
				"/Truck/TruckData/Winch",
				"Length",
				FieldValue::Position(Position::new(1.5, 2.0, -3.0)),
			),
			(
				"/Truck/GameData",
				"Price",
				FieldValue::List(vec!["RU".to_owned(), "US".to_owned()]),
			),
			(
				"/Truck/GameData",
				"UnlockByExploration",
				FieldValue::Bool(true),
			),
			(
				"/Truck/TruckData",
				"FuelCapacity",
				FieldValue::String("350".to_owned()),
			),
		];

		let (state, dir) = app_state("contract-mcp");
		open_truck(&state, &dir, "truck", TRUCK);
		let json_fields: Vec<Value> = fields
			.iter()
			.map(|(selector, attribute, value)| match value {
				FieldValue::Number(number) => {
					json!({ "selector": selector, "attribute": attribute, "value": number })
				}
				FieldValue::Position(position) => {
					json!({ "selector": selector, "attribute": attribute, "value": { "x": position.x, "y": position.y, "z": position.z } })
				}
				FieldValue::List(values) => {
					json!({ "selector": selector, "attribute": attribute, "value": values })
				}
				FieldValue::Bool(value) => {
					json!({ "selector": selector, "attribute": attribute, "value": value })
				}
				FieldValue::String(value) => {
					json!({ "selector": selector, "attribute": attribute, "value": value })
				}
				FieldValue::Null => {
					json!({ "selector": selector, "attribute": attribute, "value": null })
				}
			})
			.collect();
		set_fields_apply(
			&state,
			&json!({ "document": { "kind": "truck", "name": "truck" }, "fields": json_fields }),
		)
		.unwrap();
		let mcp_xml = {
			let documents = state.documents();

			documents.get("doc-1").unwrap().document().to_xml()
		};

		let (direct_state, direct_dir) = app_state("contract-direct");
		open_truck(&direct_state, &direct_dir, "truck", TRUCK);
		{
			let mut documents = direct_state.documents();

			for (selector, attribute, value) in &fields {
				let revision = documents.get("doc-1").unwrap().info().revision;

				documents
					.set_field("doc-1", revision, selector, attribute, value)
					.unwrap();
			}
		}
		let direct_xml = {
			let documents = direct_state.documents();

			documents.get("doc-1").unwrap().document().to_xml()
		};

		assert_eq!(mcp_xml, direct_xml, "MCP и set_field дают одинаковый XML");

		let _ = fs::remove_dir_all(&dir);
		let _ = fs::remove_dir_all(&direct_dir);
	}

	#[test]
	fn set_action_схема_объявляет_dry_run() {
		let tool = crate::mcp::tools::find("sxmle_set_action").expect("инструмент есть");
		let schema = (tool.schema)();

		assert!(
			schema["properties"]["dryRun"].is_object(),
			"dryRun реализован, но не объявлен в схеме"
		);
		assert!(tool.description.contains("api-actions"));
	}

	#[test]
	fn set_action_включает_кран_и_возвращает_действия() {
		let (state, dir) = app_state("set-action");
		let doc_id = open_truck(&state, &dir, "truck", TRUCK);
		let applied = set_action_apply(
			&state,
			&json!({ "vehicle": "truck", "action": "craneUs", "enabled": true }),
		)
		.unwrap();
		let value = &applied.value;

		assert_eq!(value["changed"], true);
		assert_eq!(value["actions"]["craneRu"], true);
		assert_eq!(value["actions"]["craneUs"], true);
		assert_eq!(value["actions"]["trailerScout"], false);
		assert_eq!(value["actions"]["trailerTruck"], true);
		assert_eq!(value["actions"]["bandit"], false);
		assert_eq!(value["unsaved"], true);
		assert_eq!(value["revision"], 1);

		{
			let documents = state.documents();

			assert!(actions::has_crane(
				documents.get(&doc_id).unwrap().document(),
				Crane::Us
			));
		}

		// Сухой прогон не меняет память.
		let applied = set_action_apply(
			&state,
			&json!({ "vehicle": "truck", "action": "craneUs", "enabled": false, "dryRun": true }),
		)
		.unwrap();

		assert_eq!(applied.value["changed"], true);
		assert_eq!(applied.value["dryRun"], true);
		{
			let documents = state.documents();

			assert!(actions::has_crane(
				documents.get(&doc_id).unwrap().document(),
				Crane::Us
			));
		}

		let error = set_action_apply(
			&state,
			&json!({ "vehicle": "truck", "action": "unknown", "enabled": true }),
		)
		.unwrap_err();

		assert_eq!(error.code, codes::INVALID_ARGUMENT);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn открытие_закрытие_и_отмена() {
		let (state, dir) = app_state("open-close");
		let doc_id = open_truck(&state, &dir, "truck", TRUCK);

		// Открытие того же документа возвращает тот же docId.
		let value = open_apply(
			&state,
			&json!({ "document": { "kind": "truck", "name": "truck.xml" } }),
		)
		.unwrap();

		assert_eq!(value["docId"], doc_id);
		assert_eq!(value["kind"], "truck");
		assert_eq!(value["revision"], 0);

		// Отмена закрывает документ и считает изменённые.
		set_fields_apply(
			&state,
			&json!({
				"document": { "kind": "truck", "name": "truck" },
				"fields": [{ "selector": "/Truck/TruckData", "attribute": "FuelCapacity", "value": "300" }],
			}),
		)
		.unwrap();

		let value = discard_apply(&state, &json!({})).unwrap();

		assert_eq!(value["discarded"], 1);
		assert_eq!(value["documents"].as_array().map(Vec::len), Some(0));

		// Закрытие изменённого документа без discard — конфликт.
		let doc_id = open_truck(&state, &dir, "truck", TRUCK);

		set_fields_apply(
			&state,
			&json!({
				"document": { "kind": "truck", "name": "truck" },
				"fields": [{ "selector": "/Truck/TruckData", "attribute": "FuelCapacity", "value": "300" }],
			}),
		)
		.unwrap();

		let error = close_apply(&state, &json!({ "docId": doc_id })).unwrap_err();

		assert_eq!(error.code, codes::CONFLICT);

		let value = close_apply(&state, &json!({ "docId": doc_id, "discard": true })).unwrap();

		assert_eq!(value["closed"], true);
		assert_eq!(value["discarded"], true);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn выбор_сохранения_берёт_dirty_и_pending() {
		let (state, dir) = app_state("save-selection");
		open_truck(&state, &dir, "truck", TRUCK);

		set_fields_apply(
			&state,
			&json!({
				"document": { "kind": "truck", "name": "truck" },
				"fields": [{ "selector": "/Truck/TruckData", "attribute": "FuelCapacity", "value": "300" }],
			}),
		)
		.unwrap();
		state.documents().pending_mut().add(PendingEntry::new(
			"[media]\\classes\\_templates\\trucks.xml",
			b"<_templates />".to_vec(),
			"utf-8",
		));

		let ticket = state.ai().authorize_write().expect("режим активен");
		let selection = save_selection(&state, &json!({}), &ticket).unwrap();

		assert_eq!(selection.documents.len(), 1, "dirty-документ выбран");
		assert_eq!(selection.entries.len(), 1, "pending-запись выбрана");

		let selection = save_selection(
			&state,
			&json!({ "docIds": [], "entries": ["[media]\\classes\\_templates\\trucks.xml"] }),
			&ticket,
		)
		.unwrap();

		assert_eq!(selection.documents.len(), 1, "пустой docIds — все dirty");
		assert_eq!(selection.entries.len(), 1);

		let error = save_selection(
			&state,
			&json!({ "entries": ["[media]\\missing.xml"] }),
			&ticket,
		)
		.unwrap_err();

		assert_eq!(error.code, codes::NOT_FOUND);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn известное_поле_попадает_в_журнал_а_структура_нет() {
		// Имитация снимка `SaveSession::run`: диск и сохранённое дерево.
		let kind = DocumentKind::Engines;
		let disk = sxmle_domain::xml::parse(ENGINES).unwrap();
		let tree = sxmle_domain::xml::parse(&ENGINES.replace("100", "150000")).unwrap();
		let current = changes::merge_saved(
			&DocumentInfo {
				doc_id: "doc-1".to_owned(),
				kind,
				name: "e_ru".to_owned(),
				path: String::new(),
				archive_name: "[media]\\classes\\engines\\e_ru.xml".to_owned(),
				dlc: None,
				mod_name: None,
				revision: 1,
				dirty: true,
			},
			&changes::collect_fields(kind, &disk),
			&changes::collect_fields(kind, &tree),
			None,
		);

		assert_eq!(current.fields.len(), 1);
		assert_eq!(current.fields[0].attribute, "Torque");
		assert_eq!(current.fields[0].base.as_deref(), Some("100"));
		assert_eq!(current.fields[0].value.as_deref(), Some("150000"));

		let structured = sxmle_domain::xml::parse(
			"<EngineVariants>\r\n\t<Engine Torque=\"100\" Price=\"1\" Extra=\"1\" />\r\n</EngineVariants>\r\n",
		)
		.unwrap();
		let merged = changes::merge_saved(
			&DocumentInfo {
				doc_id: "doc-1".to_owned(),
				kind,
				name: "e_ru".to_owned(),
				path: String::new(),
				archive_name: "[media]\\classes\\engines\\e_ru.xml".to_owned(),
				dlc: None,
				mod_name: None,
				revision: 1,
				dirty: true,
			},
			&changes::collect_fields(kind, &disk),
			&changes::collect_fields(kind, &structured),
			None,
		);

		assert!(merged.fields.is_empty(), "структура в журнал не входит");
	}

	#[test]
	fn виды_документов_разбираются_в_обоих_числах() {
		assert_eq!(parse_kind("truck").unwrap(), DocumentKind::Truck);
		assert_eq!(parse_kind("engines").unwrap(), DocumentKind::Engines);
		assert_eq!(parse_kind("engine").unwrap(), DocumentKind::Engines);
		assert_eq!(parse_kind("gearbox").unwrap(), DocumentKind::Gearboxes);
		assert_eq!(parse_kind("addon").unwrap(), DocumentKind::Addon);
		assert!(parse_kind("mod").is_err());
	}

	#[test]
	fn описания_и_флаги_инструментов_записи_в_бюджете() {
		let tools = defs();
		let names: Vec<&str> = tools.iter().map(|tool| tool.name).collect();
		let mut sorted = names.clone();

		sorted.sort();
		sorted.dedup();
		assert_eq!(names.len(), sorted.len(), "имена уникальны: {names:?}");

		for tool in &tools {
			assert!(
				tool.description.len() <= 600,
				"{}: описание {} байт",
				tool.name,
				tool.description.len()
			);
			assert!(!tool.title.is_empty(), "{}: нет заголовка", tool.name);
			let schema = (tool.schema)();

			assert_eq!(schema["type"], "object", "{}: схема-объект", tool.name);
		}

		assert_eq!(
			tools
				.iter()
				.find(|tool| tool.name == "sxmle_open")
				.map(|tool| tool.write),
			Some(false),
			"открытие — чтение, не запись"
		);

		for write in [
			"sxmle_write_file",
			"sxmle_set_fields",
			"sxmle_set_action",
			"sxmle_save",
			"sxmle_discard",
			"sxmle_close",
			"sxmle_apply",
		] {
			assert_eq!(
				tools
					.iter()
					.find(|tool| tool.name == write)
					.map(|tool| tool.write),
				Some(true),
				"{write}: нужен режим AI"
			);
		}

		// `edit_xml` и других «атомарных» правок структуры нет (§4.13).
		assert!(!names.contains(&"sxmle_edit_xml"));
	}

	#[test]
	fn name_index_видит_новое_имя_после_смены_файлов_и_ревизии() {
		let (state, dir) = app_state("name-index");
		open_truck(&state, &dir, "truck", TRUCK);

		let before = name_index(&state);

		assert!(
			before.find_stem(SearchKind::Truck, "truck", None).is_some(),
			"существующий файл попадает в индекс"
		);
		assert!(
			before
				.find_stem(SearchKind::Truck, "truck2", None)
				.is_none(),
			"нового файла в индексе ещё нет"
		);

		fs::write(
			dir.join("mainTemp/[media]/classes/trucks/truck2.xml"),
			TRUCK,
		)
		.unwrap();
		state.bump_game_revision();

		let after = name_index(&state);

		assert!(
			!Arc::ptr_eq(&before, &after),
			"новая ревизия перестроила индекс"
		);
		assert!(
			after.find_stem(SearchKind::Truck, "truck2", None).is_some(),
			"новое имя видно без перезапуска"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	/// Состояние с установленным модом: `mods.json` пишется до чтения состояния.
	fn mod_state(prefix: &str, mod_name: &str) -> (AppState, PathBuf) {
		let dir = test_dir(prefix);

		fs::create_dir_all(dir.join("jsons")).unwrap();
		fs::write(
			dir.join("jsons/mods.json"),
			format!(
				r#"[{{"fileName":"{mod_name}.pak","name":"{mod_name}","path":"D:/mods/{mod_name}.pak","size":0}}]"#
			),
		)
		.unwrap();

		let state = AppState::new(Paths {
			root: dir.clone(),
			data_root: dir.clone(),
			mode: DataMode::Installed,
		});

		state.ai().enter(None);

		(state, dir)
	}

	/// Путь записи архива, которую `write_entry` потребовал бы подтвердить.
	#[test]
	fn путь_вне_документов_и_аддонов_отклоняется() {
		let (state, dir) = app_state("path-outside");
		let path = dir.join("mainTemp/[media]/_dlc/dlc_1/GameData.xml");

		fs::create_dir_all(path.parent().unwrap()).unwrap();
		fs::write(&path, "<GameData />").unwrap();

		let error = write_file_apply(
			&state,
			&json!({
				"document": { "kind": "addon", "path": path.to_string_lossy().into_owned() },
				"xml": "<X/>",
			}),
		)
		.unwrap_err();

		assert_eq!(error.code, codes::ACCESS_DENIED, "{}", error.message);
		assert!(
			error.message.contains("neither an editor document"),
			"{}",
			error.message
		);

		let _ = fs::remove_dir_all(&dir);
	}

	/// `..` меняет файл, но не текстовый префикс: имя записи обязано совпасть.
	#[test]
	fn путь_с_переходами_отклоняется() {
		let (state, dir) = app_state("path-traversal");
		let inside = dir.join("mainTemp/[media]/classes/trucks/truck.xml");
		let target = dir.join("mainTemp/[media]/_dlc/dlc_1/GameData.xml");

		fs::write(&inside, TRUCK).unwrap();
		fs::create_dir_all(target.parent().unwrap()).unwrap();
		fs::write(&target, "<GameData />").unwrap();

		let tricky = dir.join("mainTemp/[media]/classes/trucks/../../_dlc/dlc_1/GameData.xml");

		let error = write_file_apply(
			&state,
			&json!({
				"document": { "kind": "addon", "path": tricky.to_string_lossy().into_owned() },
				"xml": "<X/>",
			}),
		)
		.unwrap_err();

		assert_eq!(error.code, codes::ACCESS_DENIED, "{}", error.message);
		assert!(
			error.message.contains("resolves to another file"),
			"отказ по несовпадению имён: {}",
			error.message
		);

		let _ = fs::remove_dir_all(&dir);
	}

	/// Путь документа редактора разрешён и без разрешения на запись.
	#[test]
	fn путь_документа_разрешается() {
		let (state, dir) = app_state("path-document");
		let path = dir.join("mainTemp/[media]/classes/trucks/truck.xml");

		fs::write(&path, TRUCK).unwrap();

		let applied = write_file_apply(
			&state,
			&json!({
				"document": { "kind": "truck", "path": path.to_string_lossy().into_owned() },
				"xml": TRUCK.replace("FuelCapacity=\"200\"", "FuelCapacity=\"350\""),
			}),
		)
		.unwrap();

		assert_eq!(applied.value["changed"], true);
		assert_eq!(
			applied.value["document"]["archiveName"],
			"[media]\\classes\\trucks\\truck.xml"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	/// Путь аддона из списка индекса разрешён: `classes\addons\…` — не документ.
	#[test]
	fn путь_модового_аддона_разрешается() {
		let (state, dir) = mod_state("path-mod-addon", "extra");
		let path = dir.join("modsTemp/extra/classes/addons/extra.xml");
		let source = r#"<TruckAddon><GameData><UiDesc UiName="X" /><InstallSocket Type="FuelTank" /></GameData></TruckAddon>"#;

		fs::create_dir_all(path.parent().unwrap()).unwrap();
		fs::write(&path, source).unwrap();

		assert!(
			name_index(&state).has_addon(r"classes\addons\extra.xml"),
			"индекс видит аддон мода"
		);

		let applied = write_file_apply(
			&state,
			&json!({
				"document": { "kind": "addon", "path": path.to_string_lossy().into_owned() },
				"xml": source.replace("UiName=\"X\"", "UiName=\"Y\""),
			}),
		)
		.unwrap();

		assert_eq!(applied.value["changed"], true, "{:?}", applied.value);
		assert_eq!(
			applied.value["document"]["archiveName"],
			"classes\\addons\\extra.xml"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn выбор_сохранения_после_выхода_отклоняется() {
		let (state, dir) = app_state("save-ticket-exit");
		open_truck(&state, &dir, "truck", TRUCK);

		let ticket = state.ai().authorize_write().expect("режим активен");
		state.ai().leave();

		let error = save_selection(&state, &json!({}), &ticket).expect_err("билет устарел");

		assert_eq!(error.code, codes::AI_MODE_REQUIRED);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn правка_документа_после_выхода_отклоняется() {
		let (state, dir) = app_state("write-ticket-exit");
		let doc_id = open_truck(&state, &dir, "truck", TRUCK);

		state.ai().leave();

		let error = write_file_apply(
			&state,
			&json!({
				"document": { "kind": "truck", "name": "truck" },
				"xml": TRUCK.replace("FuelCapacity=\"200\"", "FuelCapacity=\"350\""),
			}),
		)
		.expect_err("режим выключен");

		assert_eq!(error.code, codes::AI_MODE_REQUIRED);

		let documents = state.documents();

		// Регистрация документа не состоялась: правки и ревизии не появилось.
		assert!(documents.dirty().is_empty(), "dirty-документа нет");
		assert_eq!(documents.get(&doc_id).unwrap().info().revision, 0);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn отмена_возвращает_файл_к_архиву() {
		let (state, dir) = app_state("discard-file");
		let path = dir.join("mainTemp/[media]/_templates/trucks.xml");

		fs::create_dir_all(path.parent().unwrap()).unwrap();
		fs::write(&path, b"<_templates A=\"1\" />").unwrap();
		state
			.documents()
			.pending_mut()
			.add(PendingEntry::with_original(
				"[media]\\_templates\\trucks.xml",
				b"<_templates A=\"1\" />".to_vec(),
				"utf-8",
				b"<_templates />".to_vec(),
			));

		let value = discard_apply(&state, &json!({})).unwrap();

		assert_eq!(value["entriesDiscarded"], 1);
		assert_eq!(
			value["leftover"].as_array().map(Vec::len),
			Some(0),
			"восстановление удалось: {value:?}"
		);
		assert_eq!(
			fs::read(&path).unwrap(),
			b"<_templates />",
			"файл снова равен архивному"
		);
		assert!(state.documents().pending().is_empty());
		assert!(state.documents().list().is_empty(), "реестр очищен");

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn отмена_шаблона_обновляет_кэши() {
		let (state, dir) = app_state("discard-cache");
		let path = dir.join("mainTemp/[media]/_templates/trucks.xml");
		let before = state.game_texts("EN");
		let revision = state.game_revision();

		fs::write(&path, b"<_templates A=\"1\" />").unwrap();
		state
			.documents()
			.pending_mut()
			.add(PendingEntry::with_original(
				"[media]\\_templates\\trucks.xml",
				b"<_templates A=\"1\" />".to_vec(),
				"utf-8",
				b"<_templates />".to_vec(),
			));

		let value = discard_apply(&state, &json!({})).unwrap();

		assert_eq!(value["leftover"].as_array().map(Vec::len), Some(0));
		assert_eq!(fs::read(&path).unwrap(), b"<_templates />");
		assert!(
			state.game_revision() > revision,
			"отмена шаблона увеличивает ревизию файлов игры"
		);
		assert!(
			!Arc::ptr_eq(&before, &state.game_texts("EN")),
			"переводы перестроены по восстановленному файлу"
		);
		assert!(state.documents().pending().is_empty());

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn отмена_во_время_сохранения_отклоняется() {
		let (state, dir) = app_state("discard-busy");
		// Идущее сохранение держит операцию: снимок `pending` не должен
		// разойтись с восстановленным файлом.
		let session =
			SaveSession::<AppState>::begin(&state, SaveReason::Save).expect("операция свободна");

		let error = discard_apply(&state, &json!({})).expect_err("сохранение идёт");

		assert_eq!(error.code, codes::OPERATION_BUSY);

		drop(session);

		let value = discard_apply(&state, &json!({})).expect("после сохранения отмена проходит");

		assert_eq!(value["entriesDiscarded"], 0);

		let _ = fs::remove_dir_all(&dir);
	}
}
