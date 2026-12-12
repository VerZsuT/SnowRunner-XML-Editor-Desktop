//! Таблица инструментов MCP: имена, описания, схемы и обработчики.
//!
//! Таблица живёт в одном месте и отдаётся мостом в `tools/list` (план 14, §4.3,
//! §8.4). Обработчики исполняются в процессе приложения и вызывают сценарии
//! `sxmle-app`. Гейт режима AI проверяется до обработчика: инструмент записи
//! без активного режима возвращает `aiModeRequired`, не разбирая аргументы.

pub mod accelerators;
pub mod entries;
pub mod guide;
pub mod read;
pub mod system;
pub mod write;

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use serde_json::{Value, json};
use tauri::{AppHandle, Manager};

use crate::mcp::ai::CallRecord;
use crate::mcp::error::{ToolError, codes};
use crate::state::AppState;
use sxmle_app::game::{GameDirs, GameFiles};
use sxmle_app::search::{self, NameIndex};
use sxmle_app::texts::GameTexts;

/// Будущее обработчика: вызовы одного соединения исполняются конкурентно.
pub type ToolFuture = Pin<Box<dyn Future<Output = Result<Value, ToolError>> + Send>>;

/// Обработчик инструмента: приложение и аргументы → JSON-результат.
///
/// `AppHandle` нужен для доступа к `AppState` и событиям. Обработчик может
/// блокироваться (ожидание доступа, сохранение): сервер канала вызывает его
/// из отдельной задачи, а блокирующую работу уводит в пул через
/// [`blocking`].
pub type Handler = fn(AppHandle, Value) -> ToolFuture;

/// Описание инструмента MCP.
pub struct ToolDef {
	/// Имя: `^sxmle_[a-z_]+$`, не длиннее 64 символов.
	pub name: &'static str,

	/// Заголовок в 2–4 слова.
	pub title: &'static str,

	/// Описание: 1–3 предложения, не больше 600 символов.
	pub description: &'static str,

	/// JSON-схема аргументов (объект).
	pub schema: fn() -> Value,

	/// Инструмент изменяет состояние: нужен режим AI.
	pub write: bool,

	/// Обработчик.
	pub handler: Handler,
}

/// Все инструменты, в порядке выдачи агенту.
static TOOLS: OnceLock<Vec<ToolDef>> = OnceLock::new();

/// Все инструменты.
pub fn all() -> &'static [ToolDef] {
	TOOLS.get_or_init(|| {
		let mut tools = Vec::new();

		tools.extend(system::defs());
		tools.extend(read::defs());
		tools.extend(write::defs());
		tools.extend(accelerators::defs());
		tools.extend(entries::defs());
		tools.extend(guide::defs());
		tools.sort_by_key(|tool| tool.name);
		tools
	})
}

/// Инструмент по имени.
pub fn find(name: &str) -> Option<&'static ToolDef> {
	all().iter().find(|tool| tool.name == name)
}

/// `tools/list` в формате MCP: `{ "tools": [{name, title, description, inputSchema}] }`.
pub fn list_json() -> Value {
	let tools: Vec<Value> = all()
		.iter()
		.map(|tool| {
			json!({
				"name": tool.name,
				"title": tool.title,
				"description": tool.description,
				"inputSchema": (tool.schema)(),
			})
		})
		.collect();

	json!({ "tools": tools })
}

/// Проверяет гейт режима AI до вызова обработчика.
///
/// Возвращает `Ok`, если инструмент можно вызывать. Гейт не зависит от
/// аргументов: это защита от «тихой» записи без режима.
pub fn gate(state: &AppState, tool: &ToolDef) -> Result<(), ToolError> {
	if tool.write && !state.ai().write_access() {
		return Err(ToolError::ai_mode_required());
	}

	Ok(())
}

/// Вызывает инструмент по имени: гейт, обработчик, запись в журнал.
pub async fn call(app: &AppHandle, name: &str, args: Value) -> Result<Value, ToolError> {
	let tool = find(name).ok_or_else(|| {
		ToolError::invalid_argument(format!("Unknown tool: {name}"))
			.with_hint("Call tools/list to see the available tools.")
	})?;

	let state = app.state::<AppState>();
	gate(&state, tool)?;

	let started = Instant::now();
	let target = target_of(&args);
	let result = (tool.handler)(app.clone(), args).await;
	let ms = started.elapsed().as_millis() as u64;

	state.ai().record_call(CallRecord {
		at: chrono::Utc::now(),
		tool: tool.name.to_owned(),
		target,
		ok: result.is_ok(),
		ms,
		code: result.as_ref().err().map(|error| error.code.to_owned()),
	});

	result
}

/// Выполняет блокирующую работу в пуле блокирующих потоков.
///
/// Обработчик — асинхронный; чтение файлов, разбор XML и сохранение архива
/// остаются блокирующими и не должны занимать поток сервера канала.
pub async fn blocking<T>(
	work: impl FnOnce() -> Result<T, ToolError> + Send + 'static,
) -> Result<T, ToolError>
where
	T: Send + 'static,
{
	tauri::async_runtime::spawn_blocking(work)
		.await
		.map_err(|error| ToolError::internal(error.to_string()))?
}

/// Индекс имён файлов игры — общий для чтения и записи MCP.
///
/// Снимок берётся из `AppState`, только если он построен на текущей ревизии
/// файлов игры и отпечаток источников (`search::source_fingerprint`: каталоги
/// игры, архив, список модов) совпал. Ревизию увеличивают все места смены
/// файлов игры и модов, отпечаток ловит изменения в обход `AppState`; иначе
/// индекс строится заново и запоминается вместе с ревизией. Раньше `write.rs`
/// строил индекс один раз и не замечал внешних изменений — теперь путь общий.
pub(crate) fn name_index(state: &AppState) -> Arc<NameIndex> {
	let revision = state.game_revision();
	let files = GameFiles::new(GameDirs::from_paths(state.paths()), None);
	let mods: Vec<String> = state
		.mods()
		.entries()
		.iter()
		.map(|entry| entry.name.clone())
		.collect();
	let archive = state.config().initial_path.map(PathBuf::from);
	let fingerprint = search::source_fingerprint(&files.dirs, archive.as_deref(), &mods);

	if let Some(cached) = state.names().get(revision)
		&& cached.fingerprint() == fingerprint
	{
		return cached;
	}

	// Замок кэша имён не держится, пока берутся переводы: `names` — листовой.
	let texts: BTreeMap<String, Arc<GameTexts>> = search::LOCALES
		.iter()
		.map(|locale| ((*locale).to_owned(), state.game_texts(locale)))
		.collect();
	let index = NameIndex::build(&files, &texts, &mods, archive.as_deref());

	state.names().set(revision, index)
}

/// Цель вызова для журнала: имя документа, трака или записи архива.
fn target_of(args: &Value) -> Option<String> {
	let object = args.as_object()?;

	for key in ["name", "vehicle", "archiveName", "query", "id"] {
		if let Some(Value::String(value)) = object.get(key) {
			return Some(value.clone());
		}
	}

	object
		.get("document")
		.and_then(|document| document.get("name"))
		.and_then(Value::as_str)
		.map(str::to_owned)
}

/// Аргумент-строка или ошибка `invalidArgument`.
pub fn string_arg(args: &Value, key: &str) -> Result<String, ToolError> {
	args.get(key)
		.and_then(Value::as_str)
		.map(str::to_owned)
		.ok_or_else(|| ToolError::invalid_argument(format!("Argument `{key}` must be a string.")))
}

/// Необязательный аргумент-строка.
pub fn optional_string(args: &Value, key: &str) -> Result<Option<String>, ToolError> {
	match args.get(key) {
		None | Some(Value::Null) => Ok(None),
		Some(Value::String(value)) => Ok(Some(value.clone())),
		Some(_) => Err(ToolError::invalid_argument(format!(
			"Argument `{key}` must be a string."
		))),
	}
}

/// Аргумент-булево с умолчанием.
pub fn bool_arg(args: &Value, key: &str, default: bool) -> Result<bool, ToolError> {
	match args.get(key) {
		None | Some(Value::Null) => Ok(default),
		Some(Value::Bool(value)) => Ok(*value),
		Some(_) => Err(ToolError::invalid_argument(format!(
			"Argument `{key}` must be a boolean."
		))),
	}
}

/// Аргумент-целое неотрицательное с умолчанием.
pub fn number_arg(args: &Value, key: &str, default: u64) -> Result<u64, ToolError> {
	match args.get(key) {
		None | Some(Value::Null) => Ok(default),
		Some(Value::Number(value)) => value.as_u64().ok_or_else(|| {
			ToolError::invalid_argument(format!("Argument `{key}` must be a non-negative integer."))
		}),
		Some(_) => Err(ToolError::invalid_argument(format!(
			"Argument `{key}` must be a non-negative integer."
		))),
	}
}

/// Схема объекта: `properties` и обязательные поля.
pub fn object_schema(properties: Value, required: &[&str]) -> Value {
	let mut schema = json!({
		"type": "object",
		"properties": properties,
		"additionalProperties": true,
	});

	if !required.is_empty() {
		schema
			.as_object_mut()
			.expect("схема — объект")
			.insert("required".to_owned(), json!(required));
	}

	schema
}

/// Ошибка «MCP выключен» — общая для моста и исполнителя.
pub fn mcp_disabled() -> ToolError {
	ToolError::new(
		codes::MCP_DISABLED,
		"MCP server is disabled in SnowRunner XML Editor settings.",
	)
	.with_hint("Ask the user to enable `MCP server for AI agents` and restart the app.")
}
