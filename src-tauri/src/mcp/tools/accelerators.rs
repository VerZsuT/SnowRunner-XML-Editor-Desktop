//! Ускорители MCP: сокеты, колёса и аддоны (план 14, §4.12, §7.3, §7.7).
//!
//! Инструменты не дублируют сценарии `sxmle-app`: открытие документа, резолв
//! имён, материализация унаследованных узлов и правка дерева живут в
//! [`sxmle_app::sockets`]. Здесь — разбор аргументов, `dryRun` на временном
//! реестре документов, сохранение через единый [`SaveSession`] и ответ агенту.

use std::path::Path;
use std::sync::Arc;

use serde_json::{Map, Value, json};
use tauri::{AppHandle, Manager};

use sxmle_app::documents::{DocumentError, DocumentInfo, DocumentKind, Documents};
use sxmle_app::game::{GameDirs, GameFiles, VehicleFile};
use sxmle_app::save::{SaveReason, SaveRequest, SaveSession};
use sxmle_app::sockets::{self, AvailableKind, SocketError, WheelEntry, WheelsRequest, localized};
use sxmle_app::texts::GameTexts;

use super::{ToolDef, ToolFuture, blocking, bool_arg, object_schema, optional_string, string_arg};
use crate::error::CommandError;
use crate::mcp::ai::WriteTicket;
use crate::mcp::error::{ToolError, codes};
use crate::save_progress::run_save;
use crate::state::AppState;

/// Описания ускорителей.
pub fn defs() -> Vec<ToolDef> {
	vec![
		ToolDef {
			name: "sxmle_set_socket",
			title: "Set vehicle socket",
			description: "Replace the Type of a truck socket: engine, gearbox, suspension or winch. The replacement file is checked in the game classes, and a socket inherited from _parent or a template is materialized in the real file first. Returns the old and new value, the archive name of the file and the revision. Idempotent.",
			schema: socket_schema,
			write: true,
			handler: handle_set_socket,
		},
		ToolDef {
			name: "sxmle_set_wheels",
			title: "Set vehicle wheels",
			description: "Change the wheels of a truck: DefaultWheelType (`default`), compatible wheel sets (`add`, `remove`) and a specific Wheel element (`wheelEntry`). Wheel class files are checked in classes/wheels; removing the current DefaultWheelType is rejected. Returns the current default and the compatible list. Idempotent.",
			schema: wheels_schema,
			write: true,
			handler: handle_set_wheels,
		},
		ToolDef {
			name: "sxmle_install_addon",
			title: "Install addon",
			description: "Install a truck addon: its InstallSocket.Type is appended to the Names of a truck addon socket. The socket is never invented: an existing socket that accepts the type is used, or the one given by `socket` (a ref from get_vehicle). Returns the type, the socket ref and the Names list. Idempotent.",
			schema: install_schema,
			write: true,
			handler: handle_install_addon,
		},
		ToolDef {
			name: "sxmle_uninstall_addon",
			title: "Uninstall addon",
			description: "Uninstall a truck addon: its InstallSocket.Type is removed from the Names of every truck socket, and from NamesBlock of other sockets. Returns the sockets it was removed from. Removing an addon that is not installed is a no-op with changed:false.",
			schema: uninstall_schema,
			write: true,
			handler: handle_uninstall_addon,
		},
	]
}

// ---------------------------------------------------------------------------
// Схемы аргументов.

/// Схема `sxmle_set_socket`.
fn socket_schema() -> Value {
	object_schema(
		json!({
			"vehicle": {
				"type": "string",
				"description": "Truck name or title from sxmle_search, for example `ank_mk38`.",
			},
			"socket": {
				"type": "string",
				"enum": ["engine", "gearbox", "suspension", "winch"],
				"description": "Socket ref to change.",
			},
			"value": {
				"type": "string",
				"description": "File name without extension from classes/engines, gearboxes, suspensions or winches.",
			},
			"mod": {
				"type": "string",
				"description": "Mod name to disambiguate the truck when the same file exists in the game and a mod.",
			},
			"locale": {
				"type": "string",
				"description": "Language for the resolved uiNameText: EN, RU, DE or CH. Default EN.",
			},
			"save": {
				"type": "boolean",
				"description": "Save the document and rebuild its archive immediately. Default false.",
			},
			"dryRun": {
				"type": "boolean",
				"description": "Apply to a temporary copy and return the result without changing the open document or the disk. Default false.",
			},
		}),
		&["vehicle", "socket", "value"],
	)
}

/// Схема `sxmle_set_wheels`.
fn wheels_schema() -> Value {
	object_schema(
		json!({
			"vehicle": {
				"type": "string",
				"description": "Truck name or title from sxmle_search, for example `ank_mk38`.",
			},
			"default": {
				"type": "string",
				"description": "Wheel set file name for Wheels@DefaultWheelType.",
			},
			"add": {
				"type": "array",
				"items": {"type": "string"},
				"description": "Wheel set file names to add to CompatibleWheels.",
			},
			"remove": {
				"type": "array",
				"items": {"type": "string"},
				"description": "Wheel set file names to remove from CompatibleWheels.",
			},
			"wheelEntry": {
				"type": "object",
				"description": "Add a <Wheel> element to the truck Wheels section.",
				"properties": {
					"type": {"type": "string", "description": "Wheel class file from classes/wheels."},
					"pos": {"type": "string", "description": "Position, for example `(0; 1; 0)`."},
					"rightSide": {"type": "boolean", "description": "Mirror the wheel to the right side."},
					"location": {"type": "string", "description": "front, middle or rear."},
					"torque": {"type": "string", "description": "Torque mode: default, full, none or connectable."},
					"steeringAngle": {"type": "number"},
					"steeringCastor": {"type": "number"},
					"suspensionMin": {"type": "number"},
					"suspensionHeight": {"type": "number"},
					"suspensionStrength": {"type": "number"},
					"mass": {"type": "number"},
					"radius": {"type": "number"},
					"width": {"type": "number"},
					"friction": {"type": "number"},
				},
				"required": ["type"],
			},
			"mod": {
				"type": "string",
				"description": "Mod name to disambiguate the truck when the same file exists in the game and a mod.",
			},
			"locale": {
				"type": "string",
				"description": "Language for the resolved uiNameText: EN, RU, DE or CH. Default EN.",
			},
			"save": {
				"type": "boolean",
				"description": "Save the document and rebuild its archive immediately. Default false.",
			},
			"dryRun": {
				"type": "boolean",
				"description": "Apply to a temporary copy and return the result without changing the open document or the disk. Default false.",
			},
		}),
		&["vehicle"],
	)
}

/// Схема `sxmle_install_addon`.
fn install_schema() -> Value {
	object_schema(
		json!({
			"vehicle": {
				"type": "string",
				"description": "Truck name or title from sxmle_search, for example `ank_mk38`.",
			},
			"addon": {
				"type": "string",
				"description": "Addon file name or title, for example `fuel_tank_extra`.",
			},
			"socket": {
				"type": "string",
				"description": "Addon socket ref from sxmle_get_vehicle, for example `addonSockets[0].sockets[1]`. Omit to use the first socket that accepts the addon type.",
			},
			"mod": {
				"type": "string",
				"description": "Mod name to disambiguate the truck or the addon when the same file exists in the game and a mod.",
			},
			"locale": {
				"type": "string",
				"description": "Language for the resolved uiNameText: EN, RU, DE or CH. Default EN.",
			},
			"save": {
				"type": "boolean",
				"description": "Save the document and rebuild its archive immediately. Default false.",
			},
			"dryRun": {
				"type": "boolean",
				"description": "Apply to a temporary copy and return the result without changing the open document or the disk. Default false.",
			},
		}),
		&["vehicle", "addon"],
	)
}

/// Схема `sxmle_uninstall_addon`.
fn uninstall_schema() -> Value {
	object_schema(
		json!({
			"vehicle": {
				"type": "string",
				"description": "Truck name or title from sxmle_search, for example `ank_mk38`.",
			},
			"addon": {
				"type": "string",
				"description": "Addon file name or title, for example `fuel_tank_extra`.",
			},
			"mod": {
				"type": "string",
				"description": "Mod name to disambiguate the truck or the addon when the same file exists in the game and a mod.",
			},
			"locale": {
				"type": "string",
				"description": "Language for the resolved uiNameText: EN, RU, DE or CH. Default EN.",
			},
			"save": {
				"type": "boolean",
				"description": "Save the document and rebuild its archive immediately. Default false.",
			},
			"dryRun": {
				"type": "boolean",
				"description": "Apply to a temporary copy and return the result without changing the open document or the disk. Default false.",
			},
		}),
		&["vehicle", "addon"],
	)
}

// ---------------------------------------------------------------------------
// Обработчики.

/// Обработчик `sxmle_set_socket`.
fn handle_set_socket(app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		let work_app = app.clone();
		let edited = blocking(move || prepare_set_socket(&work_app, &args)).await?;

		finish(app, edited).await
	})
}

/// Обработчик `sxmle_set_wheels`.
fn handle_set_wheels(app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		let work_app = app.clone();
		let edited = blocking(move || prepare_set_wheels(&work_app, &args)).await?;

		finish(app, edited).await
	})
}

/// Обработчик `sxmle_install_addon`.
fn handle_install_addon(app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		let work_app = app.clone();
		let edited = blocking(move || prepare_install_addon(&work_app, &args)).await?;

		finish(app, edited).await
	})
}

/// Обработчик `sxmle_uninstall_addon`.
fn handle_uninstall_addon(app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		let work_app = app.clone();
		let edited = blocking(move || prepare_uninstall_addon(&work_app, &args)).await?;

		finish(app, edited).await
	})
}

// ---------------------------------------------------------------------------
// Сценарии.

/// Готовит `sxmle_set_socket`: резолв трака, сценарий и ответ.
fn prepare_set_socket(app: &AppHandle, args: &Value) -> Result<Edited, ToolError> {
	let vehicle = string_arg(args, "vehicle")?;
	let socket = string_arg(args, "socket")?;
	let value = string_arg(args, "value")?;
	let mod_name = optional_string(args, "mod")?;
	let locale = language(args)?;
	let save = bool_arg(args, "save", false)?;
	let dry_run = bool_arg(args, "dryRun", false)?;
	let state = app.state::<AppState>();
	let ticket = state.ai().authorize_write()?;
	let base = game_files(&state, mod_name.clone());
	let texts = state.game_texts(&locale);
	let truck = sockets::resolve_vehicle(&base, &texts, &vehicle, mod_name.as_deref())
		.map_err(socket_error)?;
	let files = game_files(&state, truck.mod_name.clone().or(mod_name.clone()));
	let context = context_json(&texts, &truck);

	let mutate = |documents: &mut Documents| -> Result<(bool, Value, DocumentInfo), ToolError> {
		let info = documents
			.open_at(&files, DocumentKind::Truck, Path::new(&truck.path))
			.map_err(document_error)?;
		let view = documents
			.get(&info.doc_id)
			.map_err(document_error)?
			.view()
			.clone();
		let mut outcome = None;

		documents
			.edit(&info.doc_id, |tree| {
				let result = sockets::set_socket(tree, &view, &files, &socket, &value);
				let changed = matches!(&result, Ok(value) if value.changed);

				outcome = Some(result);

				u32::from(changed)
			})
			.map_err(document_error)?;

		let result = outcome.expect("сценарий выполнен").map_err(socket_error)?;
		let info = documents
			.get(&info.doc_id)
			.map_err(document_error)?
			.info()
			.clone();
		let mut response = context.clone();
		let object = response.as_object_mut().expect("контекст — объект");

		object.insert("file".to_owned(), json!(result.file));
		object.insert("changed".to_owned(), json!(result.changed));
		object.insert("from".to_owned(), json!(result.from));
		object.insert("to".to_owned(), json!(result.to));

		Ok((result.changed, response, info))
	};

	let (changed, response, info) = run_mutation(dry_run, &state, &ticket, mutate)?;

	Ok(Edited {
		response,
		info,
		changed,
		save,
		dry_run,
	})
}

/// Готовит `sxmle_set_wheels`.
fn prepare_set_wheels(app: &AppHandle, args: &Value) -> Result<Edited, ToolError> {
	let vehicle = string_arg(args, "vehicle")?;
	let request = wheels_request(args)?;
	let mod_name = optional_string(args, "mod")?;
	let locale = language(args)?;
	let save = bool_arg(args, "save", false)?;
	let dry_run = bool_arg(args, "dryRun", false)?;
	let state = app.state::<AppState>();
	let ticket = state.ai().authorize_write()?;
	let base = game_files(&state, mod_name.clone());
	let texts = state.game_texts(&locale);
	let truck = sockets::resolve_vehicle(&base, &texts, &vehicle, mod_name.as_deref())
		.map_err(socket_error)?;
	let files = game_files(&state, truck.mod_name.clone().or(mod_name.clone()));
	let context = context_json(&texts, &truck);

	let mutate = |documents: &mut Documents| -> Result<(bool, Value, DocumentInfo), ToolError> {
		let info = documents
			.open_at(&files, DocumentKind::Truck, Path::new(&truck.path))
			.map_err(document_error)?;
		let view = documents
			.get(&info.doc_id)
			.map_err(document_error)?
			.view()
			.clone();
		let mut outcome = None;

		documents
			.edit(&info.doc_id, |tree| {
				let result = sockets::set_wheels(tree, &view, &files, &request);
				let changed = matches!(&result, Ok(value) if value.changed);

				outcome = Some(result);

				u32::from(changed)
			})
			.map_err(document_error)?;

		let result = outcome.expect("сценарий выполнен").map_err(socket_error)?;
		let info = documents
			.get(&info.doc_id)
			.map_err(document_error)?
			.info()
			.clone();
		let mut response = context.clone();
		let object = response.as_object_mut().expect("контекст — объект");

		object.insert("changed".to_owned(), json!(result.changed));
		object.insert("default".to_owned(), json!(result.default));
		object.insert("compatible".to_owned(), json!(result.compatible));

		Ok((result.changed, response, info))
	};

	let (changed, response, info) = run_mutation(dry_run, &state, &ticket, mutate)?;

	Ok(Edited {
		response,
		info,
		changed,
		save,
		dry_run,
	})
}

/// Готовит `sxmle_install_addon`.
fn prepare_install_addon(app: &AppHandle, args: &Value) -> Result<Edited, ToolError> {
	let vehicle = string_arg(args, "vehicle")?;
	let addon = string_arg(args, "addon")?;
	let socket = optional_string(args, "socket")?;
	let mod_name = optional_string(args, "mod")?;
	let locale = language(args)?;
	let save = bool_arg(args, "save", false)?;
	let dry_run = bool_arg(args, "dryRun", false)?;
	let state = app.state::<AppState>();
	let ticket = state.ai().authorize_write()?;
	let base = game_files(&state, mod_name.clone());
	let texts = state.game_texts(&locale);
	let truck = sockets::resolve_vehicle(&base, &texts, &vehicle, mod_name.as_deref())
		.map_err(socket_error)?;
	let files = game_files(&state, truck.mod_name.clone().or(mod_name.clone()));
	let addon = sockets::resolve_addon(&files, &texts, &truck.name, &addon, mod_name.as_deref())
		.map_err(socket_error)?;
	let context = context_json(&texts, &truck);

	let mutate = |documents: &mut Documents| -> Result<(bool, Value, DocumentInfo), ToolError> {
		let info = documents
			.open_at(&files, DocumentKind::Truck, Path::new(&truck.path))
			.map_err(document_error)?;
		let view = documents
			.get(&info.doc_id)
			.map_err(document_error)?
			.view()
			.clone();
		let mut outcome = None;

		documents
			.edit(&info.doc_id, |tree| {
				let result = sockets::install_addon(tree, &view, &addon, socket.as_deref());
				let changed = matches!(&result, Ok(value) if value.changed);

				outcome = Some(result);

				u32::from(changed)
			})
			.map_err(document_error)?;

		let result = outcome.expect("сценарий выполнен").map_err(socket_error)?;
		let info = documents
			.get(&info.doc_id)
			.map_err(document_error)?
			.info()
			.clone();
		let mut response = context.clone();
		let object = response.as_object_mut().expect("контекст — объект");

		object.insert("changed".to_owned(), json!(result.changed));
		object.insert("type".to_owned(), json!(result.install_type));
		object.insert("socket".to_owned(), json!(result.reference));
		object.insert("names".to_owned(), json!(result.names));

		Ok((result.changed, response, info))
	};

	let (changed, response, info) = run_mutation(dry_run, &state, &ticket, mutate)?;

	Ok(Edited {
		response,
		info,
		changed,
		save,
		dry_run,
	})
}

/// Готовит `sxmle_uninstall_addon`.
fn prepare_uninstall_addon(app: &AppHandle, args: &Value) -> Result<Edited, ToolError> {
	let vehicle = string_arg(args, "vehicle")?;
	let addon = string_arg(args, "addon")?;
	let mod_name = optional_string(args, "mod")?;
	let locale = language(args)?;
	let save = bool_arg(args, "save", false)?;
	let dry_run = bool_arg(args, "dryRun", false)?;
	let state = app.state::<AppState>();
	let ticket = state.ai().authorize_write()?;
	let base = game_files(&state, mod_name.clone());
	let texts = state.game_texts(&locale);
	let truck = sockets::resolve_vehicle(&base, &texts, &vehicle, mod_name.as_deref())
		.map_err(socket_error)?;
	let files = game_files(&state, truck.mod_name.clone().or(mod_name.clone()));
	let addon = sockets::resolve_addon(&files, &texts, &truck.name, &addon, mod_name.as_deref())
		.map_err(socket_error)?;
	let context = context_json(&texts, &truck);

	let mutate = |documents: &mut Documents| -> Result<(bool, Value, DocumentInfo), ToolError> {
		let info = documents
			.open_at(&files, DocumentKind::Truck, Path::new(&truck.path))
			.map_err(document_error)?;
		let view = documents
			.get(&info.doc_id)
			.map_err(document_error)?
			.view()
			.clone();
		let mut outcome = None;

		documents
			.edit(&info.doc_id, |tree| {
				let result = sockets::uninstall_addon(tree, &view, &addon);
				let changed = matches!(&result, Ok(value) if value.changed);

				outcome = Some(result);

				u32::from(changed)
			})
			.map_err(document_error)?;

		let result = outcome.expect("сценарий выполнен").map_err(socket_error)?;
		let info = documents
			.get(&info.doc_id)
			.map_err(document_error)?
			.info()
			.clone();
		let mut response = context.clone();
		let object = response.as_object_mut().expect("контекст — объект");

		object.insert("changed".to_owned(), json!(result.changed));
		object.insert("type".to_owned(), json!(result.install_type));
		object.insert("removedFrom".to_owned(), json!(result.removed_from));

		Ok((result.changed, response, info))
	};

	let (changed, response, info) = run_mutation(dry_run, &state, &ticket, mutate)?;

	Ok(Edited {
		response,
		info,
		changed,
		save,
		dry_run,
	})
}

// ---------------------------------------------------------------------------
// Общая часть: реестр документа, сохранение, ответ.

/// Документ после правки вместе с ответом агенту.
struct Edited {
	/// Ответ инструмента без `revision`/`unsaved`.
	response: Value,

	/// Сведения о документе после правки.
	info: DocumentInfo,

	/// Документ изменился.
	changed: bool,

	/// Просили сохранить.
	save: bool,

	/// Правка применена к временной копии.
	dry_run: bool,
}

/// Выполняет сценарий в реестре приложения или во временном (`dryRun`).
///
/// Билет проверяется под тем же замком документов, где регистрируется и
/// правится документ: отзыв права записи, произошедший пока вызов ждал замок,
/// отменяет мутацию (план 16, §3.1).
fn run_mutation(
	dry_run: bool,
	state: &AppState,
	ticket: &WriteTicket,
	mutate: impl FnOnce(&mut Documents) -> Result<(bool, Value, DocumentInfo), ToolError>,
) -> Result<(bool, Value, DocumentInfo), ToolError> {
	if dry_run {
		let mut documents = Documents::new();

		return mutate(&mut documents);
	}

	let mut documents = state.documents();

	ticket.ensure_mode(state.ai())?;
	mutate(&mut documents)
}

/// Дописывает к ответу `revision`/`unsaved` и при `save:true` сохраняет документ.
async fn finish(app: AppHandle, edited: Edited) -> Result<Value, ToolError> {
	let Edited {
		mut response,
		mut info,
		changed,
		save,
		dry_run,
	} = edited;

	if !dry_run && save && changed {
		let state = app.state::<AppState>();
		// Билет берётся до операции, проверяется после её захвата: пока сессия
		// держит операцию, выход из режима не начнётся (план 16, §3.1).
		let ticket = state.ai().authorize_write()?;
		// `begin` отклоняет только занятую операцию: для агента это `operationBusy`.
		let session: Arc<SaveSession<AppState>> =
			Arc::new(SaveSession::<AppState>::begin(&state, SaveReason::Save)?);

		ticket.ensure_mode(state.ai())?;

		run_save(
			&app,
			&state,
			session,
			SaveRequest {
				documents: vec![info.clone()],
				force_rebuild: false,
			},
		)
		.await?;

		info = state
			.documents()
			.get(&info.doc_id)
			.map_err(document_error)?
			.info()
			.clone();
	}

	let object = response
		.as_object_mut()
		.ok_or_else(|| ToolError::internal("ответ инструмента не объект"))?;

	object.insert("revision".to_owned(), json!(info.revision));
	object.insert("unsaved".to_owned(), json!(!dry_run && info.dirty));

	if dry_run {
		object.insert("dryRun".to_owned(), json!(true));
	} else if info.dirty && !save {
		object.insert("next".to_owned(), json!("sxmle_save"));
	}

	Ok(response)
}

/// Контекст ответа: `resolved` и `document`.
fn context_json(texts: &GameTexts, truck: &VehicleFile) -> Value {
	let mut resolved = Map::new();

	resolved.insert("name".to_owned(), json!(truck.name));
	resolved.insert("kind".to_owned(), json!("truck"));
	insert_optional(
		&mut resolved,
		"uiNameText",
		localized(texts, truck.ui_name.as_deref(), truck.mod_name.as_deref()),
	);
	insert_optional(&mut resolved, "mod", truck.mod_name.clone());
	insert_optional(&mut resolved, "dlc", truck.dlc.clone());

	let mut document = Map::new();

	document.insert("kind".to_owned(), json!("truck"));
	document.insert("name".to_owned(), json!(truck.name));
	document.insert("archiveName".to_owned(), json!(truck.archive_name));
	insert_optional(&mut document, "mod", truck.mod_name.clone());
	insert_optional(&mut document, "dlc", truck.dlc.clone());

	json!({
		"resolved": Value::Object(resolved),
		"document": Value::Object(document),
	})
}

/// Кладёт необязательное поле, если оно есть.
fn insert_optional(object: &mut Map<String, Value>, key: &str, value: Option<String>) {
	if let Some(value) = value {
		object.insert(key.to_owned(), Value::String(value));
	}
}

/// Файлы игры по текущим путям программы.
fn game_files(state: &AppState, mod_name: Option<String>) -> GameFiles {
	GameFiles::new(GameDirs::from_paths(state.paths()), mod_name)
}

/// Язык ответа: `locale` или EN.
fn language(args: &Value) -> Result<String, ToolError> {
	Ok(optional_string(args, "locale")?.unwrap_or_else(|| "EN".to_owned()))
}

/// Ошибка документа в терминах инструмента.
fn document_error(error: DocumentError) -> ToolError {
	ToolError::from(CommandError::from(error))
}

/// Ошибка сценария сокетов в терминах инструмента.
fn socket_error(error: SocketError) -> ToolError {
	let valid = error.valid().map(|valid| json!(valid));
	let message = error.to_string();
	let tool = match &error {
		SocketError::VehicleNotFound { .. } | SocketError::AddonNotFound { .. } => {
			ToolError::not_found(message)
		}
		SocketError::VehicleAmbiguous { .. } | SocketError::AddonAmbiguous { .. } => {
			ToolError::new(codes::AMBIGUOUS, message)
				.with_hint("Ask the user which one, then call again with its exact name and `mod`.")
		}
		_ => ToolError::invalid_argument(message),
	};

	match valid {
		Some(valid) => tool.with_valid(valid),
		None => tool,
	}
}

// ---------------------------------------------------------------------------
// Разбор аргументов.

/// Разбирает запрос колёс; пустой запрос — ошибка.
fn wheels_request(args: &Value) -> Result<WheelsRequest, ToolError> {
	let request = WheelsRequest {
		default: optional_string(args, "default")?,
		add: string_array(args, "add")?,
		remove: string_array(args, "remove")?,
		entry: match args.get("wheelEntry") {
			None | Some(Value::Null) => None,
			Some(value) => Some(wheel_entry(value)?),
		},
	};

	if request.is_empty() {
		return Err(ToolError::invalid_argument(
			"No wheels changes: pass `default`, `add`, `remove` or `wheelEntry`.",
		)
		.with_valid(json!(["default", "add", "remove", "wheelEntry"])));
	}

	Ok(request)
}

/// Массив строк или пустой список.
fn string_array(args: &Value, key: &str) -> Result<Vec<String>, ToolError> {
	match args.get(key) {
		None | Some(Value::Null) => Ok(Vec::new()),
		Some(Value::Array(values)) => values
			.iter()
			.map(|value| {
				value.as_str().map(str::to_owned).ok_or_else(|| {
					ToolError::invalid_argument(format!(
						"Argument `{key}` must be an array of strings."
					))
				})
			})
			.collect(),
		Some(_) => Err(ToolError::invalid_argument(format!(
			"Argument `{key}` must be an array of strings."
		))),
	}
}

/// Разбирает `wheelEntry`.
fn wheel_entry(value: &Value) -> Result<WheelEntry, ToolError> {
	let object = value
		.as_object()
		.ok_or_else(|| ToolError::invalid_argument("Argument `wheelEntry` must be an object."))?;
	let r#type = entry_string(object, "type")?.ok_or_else(|| {
		ToolError::invalid_argument("Argument `wheelEntry.type` must be a string.")
	})?;

	Ok(WheelEntry {
		r#type,
		pos: entry_string(object, "pos")?,
		right_side: entry_bool(object, "rightSide")?,
		location: entry_string(object, "location")?,
		torque: entry_string(object, "torque")?,
		steering_angle: entry_number(object, "steeringAngle")?,
		steering_castor: entry_number(object, "steeringCastor")?,
		suspension_min: entry_number(object, "suspensionMin")?,
		suspension_height: entry_number(object, "suspensionHeight")?,
		suspension_strength: entry_number(object, "suspensionStrength")?,
		mass: entry_number(object, "mass")?,
		radius: entry_number(object, "radius")?,
		width: entry_number(object, "width")?,
		friction: entry_number(object, "friction")?,
	})
}

/// Строковое поле `wheelEntry`.
fn entry_string(object: &Map<String, Value>, key: &str) -> Result<Option<String>, ToolError> {
	match object.get(key) {
		None | Some(Value::Null) => Ok(None),
		Some(Value::String(value)) => Ok(Some(value.clone())),
		Some(_) => Err(ToolError::invalid_argument(format!(
			"Argument `wheelEntry.{key}` must be a string."
		))),
	}
}

/// Числовое поле `wheelEntry`.
fn entry_number(object: &Map<String, Value>, key: &str) -> Result<Option<f64>, ToolError> {
	match object.get(key) {
		None | Some(Value::Null) => Ok(None),
		Some(Value::Number(value)) => Ok(value.as_f64()),
		Some(_) => Err(ToolError::invalid_argument(format!(
			"Argument `wheelEntry.{key}` must be a number."
		))),
	}
}

/// Логическое поле `wheelEntry`.
fn entry_bool(object: &Map<String, Value>, key: &str) -> Result<Option<bool>, ToolError> {
	match object.get(key) {
		None | Some(Value::Null) => Ok(None),
		Some(Value::Bool(value)) => Ok(Some(*value)),
		Some(_) => Err(ToolError::invalid_argument(format!(
			"Argument `wheelEntry.{key}` must be a boolean."
		))),
	}
}

/// Каталог кандидатов через `sxmle_app::sockets::available` (для read-инструментов).
pub fn available_catalog(
	files: &GameFiles,
	texts: &GameTexts,
	kind: &str,
	vehicle: Option<&str>,
	query: Option<&str>,
) -> Result<Vec<Value>, ToolError> {
	let kind = AvailableKind::parse(kind).ok_or_else(|| {
		ToolError::invalid_argument(format!("Unknown catalog kind: {kind}.")).with_valid(json!([
			"engines",
			"gearboxes",
			"suspensions",
			"winches",
			"wheels",
			"addons"
		]))
	})?;

	sockets::available(files, texts, kind, vehicle, query)
		.into_iter()
		.map(|item| serde_json::to_value(item).map_err(ToolError::from))
		.collect()
}

#[cfg(test)]
mod tests {
	use serde_json::json;

	use super::*;

	#[test]
	fn таблица_ускорителей_полна_и_уникальна() {
		let tools = defs();

		assert_eq!(tools.len(), 4);

		for tool in &tools {
			assert!(tool.name.starts_with("sxmle_"));
			assert!(tool.title.len() > 2);
			assert!(!tool.description.is_empty());
			assert!(tool.description.len() <= 600, "{}", tool.name);
			assert!(tool.write);

			let schema = (tool.schema)();

			assert_eq!(schema["type"], "object");
			assert_eq!(schema["properties"]["vehicle"]["type"], "string");
		}

		let mut names: Vec<&str> = tools.iter().map(|tool| tool.name).collect();

		names.sort();
		names.dedup();
		assert_eq!(names.len(), tools.len());
	}

	#[test]
	fn разбирает_запрос_колёс() {
		let args = json!({
			"vehicle": "ank_mk38",
			"default": "wheels_b",
			"add": ["wheels_c"],
			"remove": ["wheels_a"],
			"wheelEntry": {
				"type": "wheel_rear",
				"pos": "(0; -1; 0)",
				"rightSide": true,
				"location": "rear",
				"suspensionHeight": 0.15
			}
		});
		let request = wheels_request(&args).expect("запрос");
		let entry = request.entry.expect("wheelEntry");

		assert_eq!(request.default.as_deref(), Some("wheels_b"));
		assert_eq!(request.add, ["wheels_c"]);
		assert_eq!(request.remove, ["wheels_a"]);
		assert_eq!(entry.r#type, "wheel_rear");
		assert_eq!(entry.pos.as_deref(), Some("(0; -1; 0)"));
		assert_eq!(entry.right_side, Some(true));
		assert_eq!(entry.location.as_deref(), Some("rear"));
		assert_eq!(entry.suspension_height, Some(0.15));
	}

	#[test]
	fn пустой_запрос_колёс_отвергается() {
		let error = wheels_request(&json!({ "vehicle": "ank_mk38" })).expect_err("пусто");

		assert_eq!(error.code, codes::INVALID_ARGUMENT);
		assert!(error.valid.is_some(), "перечислены допустимые аргументы");
	}
}
