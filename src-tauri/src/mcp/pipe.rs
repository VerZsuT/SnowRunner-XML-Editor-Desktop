//! Сервер именованного канала в процессе приложения (план 14, §4.2, §8.2).
//!
//! Приложение не читает stdio: MCP-клиент запускает мост `--mcp`, а мост
//! пересылает вызовы в этот сервер по именованному каналу. Канал создаётся только
//! при включённом MCP (см. `lib.rs::setup`): у выключенного MCP нет MCP-поверхности.
//! Имя канала включает хеш каталога данных, чтобы портативная и установленная
//! копии, а также два пользователя Windows не пересекались.
//!
//! Протокол канала — JSON-объект на строку, лимит строки 8 МиБ:
//!
//! ```text
//! {"v":1,"id":7,"method":"hello","client":"Claude Desktop","version":"0.7.30"}
//! {"v":1,"id":8,"method":"call","tool":"sxmle_apply","args":{"edits":[]}}
//! {"v":1,"id":8,"ok":true,"result":{"applied":[],"saved":[]}}
//! {"v":1,"id":9,"ok":false,"error":{"code":"aiModeRequired","message":"…"}}
//! ```
//!
//! `hello` регистрирует сессию клиента, `call` исполняет инструмент в отдельной
//! задаче; ответы сопоставляются по `id` и могут приходить в любом порядке.
//! Модуль [`wire`] общий для сервера и для клиента моста: формат сообщений,
//! ошибки и имя канала должны совпадать у обеих сторон.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::windows::named_pipe::ServerOptions;
use tokio::sync::mpsc;

use crate::mcp::tools::ToolFuture;
use crate::state::AppState;

/// Пауза перед повторной попыткой создать или подключить канал.
const RETRY_DELAY: Duration = Duration::from_secs(1);

/// Запускает сервер канала; вызывается из `setup`, когда MCP включён.
pub fn spawn(app: AppHandle) {
	let name = channel_name(&app.state::<AppState>().paths().data_root);

	tauri::async_runtime::spawn(async move {
		serve(app, name).await;
	});
}

/// Имя канала приложения: `\\.\pipe\sxmle-mcp-<fnv1a(data_root)>`.
///
/// Хешируется каталог данных в нижнем регистре: регистр букв в пути Windows не
/// различает, поэтому `C:\Data` и `c:\data` должны давать одно имя.
pub(crate) fn channel_name(data_root: &Path) -> String {
	let normalized = data_root.to_string_lossy().to_lowercase();

	format!("{}{:08x}", wire::PIPE_PREFIX, wire::fnv1a(&normalized))
}

/// Цикл сервера: новый экземпляр канала на каждое подключение.
///
/// Экземпляры создаются по одному: после `connect` текущий уже обслуживается,
/// а следующий ждёт нового клиента. Ошибки не завершают сервер: программа может
/// работать без MCP-клиента сколько угодно, а клиент переподключается сам.
async fn serve(app: AppHandle, name: String) {
	eprintln!("MCP: канал {name} ждёт подключения");

	// `first_pipe_instance` только для первого экземпляра: он гарантирует, что
	// второй сервер с тем же именем не поднимется. Для последующих экземпляров
	// флаг запрещён — подключённый экземпляр всё ещё существует.
	let mut first = true;

	loop {
		let mut options = ServerOptions::new();

		options.first_pipe_instance(first);

		let server = match options.create(&name) {
			Ok(server) => {
				first = false;
				server
			}
			Err(error) => {
				eprintln!("MCP: не удалось создать канал {name}: {error}");
				tokio::time::sleep(RETRY_DELAY).await;
				continue;
			}
		};

		if let Err(error) = server.connect().await {
			eprintln!("MCP: ошибка подключения к каналу {name}: {error}");
			tokio::time::sleep(RETRY_DELAY).await;
			continue;
		}

		let backend = Arc::new(AppBackend { app: app.clone() });

		tokio::spawn(async move {
			handle_connection(server, backend).await;
		});
	}
}

/// Исполнитель запросов канала.
///
/// В приложении — [`AppBackend`] поверх `AppHandle`; в тестах — подделка, чтобы
/// проверить протокол без Tauri.
trait Backend: Send + Sync + 'static {
	/// Регистрирует сессию клиента: номер сессии и ответ `hello`.
	fn hello(&self, client: &str, version: &str) -> (u64, Value);

	/// Удаляет сессию по концу соединения.
	fn goodbye(&self, session: u64);

	/// Исполняет инструмент.
	fn call(&self, tool: String, args: Value) -> ToolFuture;
}

/// Исполнитель в процессе приложения: те же сценарии, что у команд интерфейса.
struct AppBackend {
	/// Дескриптор приложения: доступ к `AppState` и сценариям.
	app: AppHandle,
}

impl Backend for AppBackend {
	fn hello(&self, client: &str, version: &str) -> (u64, Value) {
		let state = self.app.state::<AppState>();
		let session = state.ai().register_session(client, version);
		let payload = hello_payload(
			env!("CARGO_PKG_VERSION"),
			state.config().ai_mcp,
			state.ai().write_access(),
		);

		(session, payload)
	}

	fn goodbye(&self, session: u64) {
		self.app
			.state::<AppState>()
			.ai()
			.unregister_session(session);
	}

	fn call(&self, tool: String, args: Value) -> ToolFuture {
		let app = self.app.clone();

		Box::pin(async move { crate::mcp::tools::call(&app, &tool, args).await })
	}
}

/// Ответ на `hello`: версия программы, включён ли MCP и есть ли право записи.
fn hello_payload(app_version: &str, mcp_enabled: bool, write_access: bool) -> Value {
	json!({
		"appVersion": app_version,
		"mcpEnabled": mcp_enabled,
		"writeAccess": write_access,
	})
}

/// Обслуживает одно соединение канала.
///
/// Чтение запросов и запись ответов разведены: одна задача пишет сериализованные
/// ответы, а каждый `call` получает собственную задачу. Поэтому вызовы одного
/// клиента идут конкурентно, а строки ответов не перемешиваются.
async fn handle_connection<S, B>(stream: S, backend: Arc<B>)
where
	S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
	B: Backend,
{
	let (read_half, write_half) = tokio::io::split(stream);
	let mut reader = BufReader::new(read_half);
	let (sender, receiver) = mpsc::unbounded_channel::<Value>();

	tokio::spawn(write_responses(write_half, receiver));

	let mut session: Option<u64> = None;
	let mut line = Vec::new();

	loop {
		match wire::read_line(&mut reader, &mut line, wire::MAX_MESSAGE_BYTES).await {
			Ok(wire::Line::Eof) => break,
			Ok(wire::Line::TooLong) => {
				let error = wire::WireError::new(
					wire::CODE_INVALID_REQUEST,
					"Message is longer than 8 MiB; the connection is closed.",
				);

				let _ = sender.send(wire::error(-1, &error));
				eprintln!("MCP: сообщение в канале длиннее лимита, соединение закрыто");
				break;
			}
			Ok(wire::Line::Message) => {}
			Err(error) => {
				eprintln!("MCP: ошибка чтения канала: {error}");
				break;
			}
		}

		let message = line.trim_ascii();

		if message.is_empty() {
			let error = wire::WireError::new(wire::CODE_INVALID_REQUEST, "Empty channel message.");

			let _ = sender.send(wire::error(-1, &error));
			continue;
		}

		let mut request = match wire::parse_request(message) {
			Ok(request) => request,
			Err(error) => {
				let _ = sender.send(wire::error(error.id, &error.to_wire()));
				continue;
			}
		};

		let method = std::mem::take(&mut request.method);

		match method.as_str() {
			"hello" => {
				let client = request
					.client
					.as_deref()
					.filter(|client| !client.is_empty())
					.unwrap_or("unknown");
				let version = request.version.as_deref().unwrap_or("");

				if let Some(previous) = session.take() {
					backend.goodbye(previous);
				}

				let (id, result) = backend.hello(client, version);
				session = Some(id);

				let _ = sender.send(wire::ok(request.id, result));
			}
			"call" => {
				let id = request.id;
				let Some(tool) = request.tool.filter(|tool| !tool.is_empty()) else {
					let error = wire::WireError::new(
						wire::CODE_INVALID_REQUEST,
						"`call` needs a non-empty `tool`.",
					);

					let _ = sender.send(wire::error(id, &error));
					continue;
				};
				let args = request.args.unwrap_or_else(|| json!({}));

				if !args.is_object() {
					let error = wire::WireError::new(
						wire::CODE_INVALID_REQUEST,
						"`args` must be a JSON object.",
					);

					let _ = sender.send(wire::error(id, &error));
					continue;
				}

				let backend = Arc::clone(&backend);
				let sender = sender.clone();

				tokio::spawn(async move {
					let response = match backend.call(tool, args).await {
						Ok(result) => wire::ok(id, result),
						Err(error) => wire::error(id, &wire::WireError::from_tool(&error)),
					};

					let _ = sender.send(response);
				});
			}
			other => {
				let error = wire::WireError::new(
					wire::CODE_UNKNOWN_METHOD,
					format!("Unknown method: {other}"),
				)
				.with_hint("Supported methods: hello, call.");

				let _ = sender.send(wire::error(request.id, &error));
			}
		}
	}

	if let Some(session) = session {
		backend.goodbye(session);
	}
}

/// Записывает ответы канала по одному: строки не перемешиваются между задачами.
async fn write_responses<W>(mut writer: W, mut receiver: mpsc::UnboundedReceiver<Value>)
where
	W: AsyncWrite + Unpin,
{
	while let Some(response) = receiver.recv().await {
		let Ok(mut line) = serde_json::to_vec(&response) else {
			eprintln!("MCP: ответ канала не сериализован");
			continue;
		};

		line.push(b'\n');

		if let Err(error) = writer.write_all(&line).await {
			eprintln!("MCP: ошибка записи в канал: {error}");
			break;
		}

		if let Err(error) = writer.flush().await {
			eprintln!("MCP: ошибка сброса канала: {error}");
			break;
		}
	}

	let _ = writer.shutdown().await;
}

/// Формат сообщений канала: общий для сервера в приложении и клиента моста.
///
/// Здесь только данные и разбор строк: ни Tauri, ни инструментов — модуль
/// тестируется без процесса приложения.
pub(crate) mod wire {
	use std::io;

	use serde::Deserialize;
	use serde_json::{Map, Value, json};
	use tokio::io::{AsyncBufRead, AsyncBufReadExt};

	use crate::mcp::error::ToolError;
	use crate::mcp::tools;

	/// Версия протокола канала.
	pub(crate) const VERSION: u32 = 1;

	/// Предел длины строки канала: 8 МиБ.
	pub(crate) const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;

	/// Префикс имени канала.
	pub(crate) const PIPE_PREFIX: &str = r"\\.\pipe\sxmle-mcp-";

	/// Код ошибки: строка не разобрана или запрос некорректен.
	pub(crate) const CODE_INVALID_REQUEST: &str = "invalidRequest";

	/// Код ошибки: неизвестный метод канала.
	pub(crate) const CODE_UNKNOWN_METHOD: &str = "unknownMethod";

	/// Код ошибки: чужая версия протокола канала.
	pub(crate) const CODE_UNSUPPORTED_VERSION: &str = "unsupportedVersion";

	/// Результат чтения строки канала.
	#[derive(Debug, Clone, Copy, PartialEq, Eq)]
	pub(crate) enum Line {
		/// Строка прочитана; завершающий перевод строки отброшен.
		Message,

		/// Поток закончился (клиент закрыл соединение).
		Eof,

		/// Строка длиннее лимита; граница сообщения потеряна, соединение
		/// нужно закрыть.
		TooLong,
	}

	/// Читает одну строку канала, не позволяя ей вырасти больше `limit`.
	///
	/// `TooLong` возвращается, не дочитывая строку до конца: продолжать разбор
	/// такого потока нельзя, вызывающий закрывает соединение.
	pub(crate) async fn read_line<R>(
		reader: &mut R,
		line: &mut Vec<u8>,
		limit: usize,
	) -> io::Result<Line>
	where
		R: AsyncBufRead + Unpin,
	{
		line.clear();

		loop {
			let (consumed, complete) = {
				let available = reader.fill_buf().await?;

				if available.is_empty() {
					return Ok(if line.is_empty() {
						Line::Eof
					} else {
						Line::Message
					});
				}

				let end = available
					.iter()
					.position(|byte| *byte == b'\n')
					.map(|index| index + 1);
				let chunk = match end {
					Some(end) => &available[..end],
					None => available,
				};

				if line.len() + chunk.len() > limit {
					return Ok(Line::TooLong);
				}

				line.extend_from_slice(chunk);

				(chunk.len(), end.is_some())
			};

			reader.consume(consumed);

			if complete {
				line.pop();

				if line.last() == Some(&b'\r') {
					line.pop();
				}

				return Ok(Line::Message);
			}
		}
	}

	/// Сообщение канала от моста.
	#[derive(Debug, Clone, PartialEq)]
	pub(crate) struct Request {
		/// Номер запроса: по нему мост сопоставляет ответ.
		pub(crate) id: i64,

		/// Метод: `hello` или `call`.
		pub(crate) method: String,

		/// Имя клиента из `hello`.
		pub(crate) client: Option<String>,

		/// Версия клиента из `hello`.
		pub(crate) version: Option<String>,

		/// Имя инструмента у `call`.
		pub(crate) tool: Option<String>,

		/// Аргументы инструмента у `call`.
		pub(crate) args: Option<Value>,
	}

	/// Сырое сообщение: поля проверяются по отдельности, чтобы вернуть `id`
	/// даже при ошибке в другом поле.
	#[derive(Deserialize)]
	struct RawRequest {
		#[serde(default)]
		v: Option<u32>,

		#[serde(default)]
		method: Option<String>,

		#[serde(default)]
		client: Option<String>,

		#[serde(default)]
		version: Option<String>,

		#[serde(default)]
		tool: Option<String>,

		#[serde(default)]
		args: Option<Value>,
	}

	/// Ошибка разбора строки канала.
	#[derive(Debug, Clone, PartialEq, Eq)]
	pub(crate) struct ProtocolError {
		/// Номер запроса; `-1`, если его не удалось прочитать.
		pub(crate) id: i64,

		/// Код из констант модуля.
		pub(crate) code: &'static str,

		/// Сообщение для лога моста.
		pub(crate) message: String,
	}

	impl ProtocolError {
		/// Ошибка с кодом и сообщением.
		fn new(id: i64, code: &'static str, message: impl Into<String>) -> Self {
			Self {
				id,
				code,
				message: message.into(),
			}
		}

		/// Представление ошибки в формате ответа канала.
		pub(crate) fn to_wire(&self) -> WireError {
			WireError::new(self.code, self.message.clone())
		}
	}

	/// Ошибка канала: сбой протокола или ошибка инструмента от приложения.
	#[derive(Debug, Clone, PartialEq)]
	pub(crate) struct WireError {
		/// Код ошибки (коды `mcp/error.rs` или протокольные).
		pub(crate) code: String,

		/// Сообщение для агента.
		pub(crate) message: String,

		/// Подсказка, что делать дальше.
		pub(crate) hint: Option<String>,

		/// Дополнительные поля ответа (`valid`, `current`, `expected`, …).
		pub(crate) extra: Map<String, Value>,
	}

	impl WireError {
		/// Ошибка с кодом и сообщением.
		pub(crate) fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
			Self {
				code: code.into(),
				message: message.into(),
				hint: None,
				extra: Map::new(),
			}
		}

		/// Подсказка «что делать дальше».
		pub(crate) fn with_hint(mut self, hint: impl Into<String>) -> Self {
			self.hint = Some(hint.into());
			self
		}

		/// Переносит поля [`ToolError`] в формат канала.
		pub(crate) fn from_tool(error: &ToolError) -> Self {
			let mut extra = error.extra.clone();

			if let Some(valid) = &error.valid {
				extra.insert("valid".to_owned(), valid.clone());
			}

			if let Some(current) = &error.current {
				extra.insert("current".to_owned(), current.clone());
			}

			if let Some(expected) = &error.expected {
				extra.insert("expected".to_owned(), expected.clone());
			}

			Self {
				code: error.code.to_owned(),
				message: error.message.clone(),
				hint: error.hint.clone(),
				extra,
			}
		}

		/// Разбирает объект ошибки из ответа приложения.
		pub(crate) fn from_json(value: &Value) -> Self {
			let Some(object) = value.as_object() else {
				return Self::new("internal", "The app returned a malformed error.");
			};

			let code = object
				.get("code")
				.and_then(Value::as_str)
				.unwrap_or("internal")
				.to_owned();
			let message = object
				.get("message")
				.and_then(Value::as_str)
				.unwrap_or("The app returned an error.")
				.to_owned();
			let hint = object
				.get("hint")
				.and_then(Value::as_str)
				.map(str::to_owned);
			let mut extra = Map::new();

			for (key, value) in object {
				if !matches!(key.as_str(), "code" | "message" | "hint") {
					extra.insert(key.clone(), value.clone());
				}
			}

			Self {
				code,
				message,
				hint,
				extra,
			}
		}

		/// JSON-объект ошибки для ответа канала и `structuredContent`.
		pub(crate) fn to_json(&self) -> Value {
			let mut object = Map::new();

			object.insert("code".to_owned(), Value::String(self.code.clone()));
			object.insert("message".to_owned(), Value::String(self.message.clone()));

			if let Some(hint) = &self.hint {
				object.insert("hint".to_owned(), Value::String(hint.clone()));
			}

			for (key, value) in &self.extra {
				object.insert(key.clone(), value.clone());
			}

			Value::Object(object)
		}

		/// Текст ошибки для `content[].text`: `[код] сообщение` и подсказка.
		pub(crate) fn text(&self) -> String {
			let mut text = format!("[{}] {}", self.code, self.message);

			if let Some(hint) = &self.hint {
				text.push_str(&format!("\nHint: {hint}"));
			}

			text
		}

		/// Ошибка «программа не запущена или закрылась».
		pub(crate) fn app_unavailable() -> Self {
			Self::from_tool(&ToolError::app_unavailable())
		}

		/// Ошибка «MCP выключен в настройках».
		pub(crate) fn mcp_disabled() -> Self {
			Self::from_tool(&tools::mcp_disabled())
		}

		/// Внутренняя ошибка транспорта.
		pub(crate) fn internal(message: impl Into<String>) -> Self {
			Self::new("internal", message)
		}
	}

	/// Ответ приложения на запрос канала.
	#[derive(Debug, Clone, Deserialize)]
	pub(crate) struct Response {
		/// Номер запроса.
		pub(crate) id: i64,

		/// Запрос выполнен.
		pub(crate) ok: bool,

		/// Результат при `ok`.
		#[serde(default)]
		pub(crate) result: Option<Value>,

		/// Ошибка при `!ok`.
		#[serde(default)]
		pub(crate) error: Option<Value>,
	}

	impl Response {
		/// Результат или ошибка канала.
		pub(crate) fn into_result(self) -> Result<Value, WireError> {
			if self.ok {
				return Ok(self.result.unwrap_or(Value::Null));
			}

			Err(match self.error {
				Some(error) => WireError::from_json(&error),
				None => WireError::internal("The app returned an empty error."),
			})
		}
	}

	/// Разбирает запрос канала.
	pub(crate) fn parse_request(line: &[u8]) -> Result<Request, ProtocolError> {
		let value: Value = serde_json::from_slice(line).map_err(|error| {
			ProtocolError::new(
				-1,
				CODE_INVALID_REQUEST,
				format!("Malformed channel message: {error}"),
			)
		})?;
		let Some(object) = value.as_object() else {
			return Err(ProtocolError::new(
				-1,
				CODE_INVALID_REQUEST,
				"Channel message must be a JSON object.",
			));
		};

		let id = match object.get("id") {
			Some(Value::Number(number)) => number.as_i64().ok_or_else(|| {
				ProtocolError::new(-1, CODE_INVALID_REQUEST, "`id` must be an integer.")
			})?,
			Some(_) => {
				return Err(ProtocolError::new(
					-1,
					CODE_INVALID_REQUEST,
					"`id` must be an integer.",
				));
			}
			None => {
				return Err(ProtocolError::new(
					-1,
					CODE_INVALID_REQUEST,
					"Channel message needs an `id`.",
				));
			}
		};

		let raw: RawRequest = serde_json::from_value(value).map_err(|error| {
			ProtocolError::new(
				id,
				CODE_INVALID_REQUEST,
				format!("Malformed channel message: {error}"),
			)
		})?;

		match raw.v {
			Some(VERSION) => {}
			Some(version) => {
				return Err(ProtocolError::new(
					id,
					CODE_UNSUPPORTED_VERSION,
					format!(
						"Unsupported channel version {version}; this server speaks version {VERSION}."
					),
				));
			}
			None => {
				return Err(ProtocolError::new(
					id,
					CODE_INVALID_REQUEST,
					"Channel message needs a `v` version.",
				));
			}
		}

		let method = raw
			.method
			.filter(|method| !method.is_empty())
			.ok_or_else(|| {
				ProtocolError::new(
					id,
					CODE_INVALID_REQUEST,
					"Channel message needs a `method`.",
				)
			})?;

		Ok(Request {
			id,
			method,
			client: raw.client,
			version: raw.version,
			tool: raw.tool,
			args: raw.args,
		})
	}

	/// Ответ канала «успех».
	pub(crate) fn ok(id: i64, result: Value) -> Value {
		json!({
			"v": VERSION,
			"id": id,
			"ok": true,
			"result": result,
		})
	}

	/// Ответ канала «ошибка».
	pub(crate) fn error(id: i64, error: &WireError) -> Value {
		json!({
			"v": VERSION,
			"id": id,
			"ok": false,
			"error": error.to_json(),
		})
	}

	/// FNV-1a 32 бита: стабильный хеш имени канала.
	pub(crate) fn fnv1a(input: &str) -> u32 {
		let mut hash: u32 = 0x811c_9dc5;

		for byte in input.as_bytes() {
			hash ^= u32::from(*byte);
			hash = hash.wrapping_mul(0x0100_0193);
		}

		hash
	}
}

#[cfg(test)]
mod tests {
	use std::path::Path;
	use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
	use std::sync::{Arc, Mutex, PoisonError};
	use std::time::Duration;

	use serde_json::{Value, json};
	use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};

	use super::wire;
	use super::{Backend, channel_name, handle_connection, hello_payload};
	use crate::mcp::error::ToolError;
	use crate::mcp::tools::ToolFuture;

	/// Подделка исполнителя: запоминает сессии и вызовы, не трогая Tauri.
	#[derive(Clone, Default)]
	struct FakeBackend {
		/// Общие данные подделки: копия дешёвая, задача `call` живёт отдельно.
		inner: Arc<FakeInner>,
	}

	/// Данные подделки.
	#[derive(Default)]
	struct FakeInner {
		/// Сессии, зарегистрированные `hello`.
		sessions: Mutex<Vec<u64>>,
		/// Следующий номер сессии.
		next_session: AtomicU64,
		/// Имена вызванных инструментов.
		calls: Mutex<Vec<String>>,
		/// Сколько вызовов идёт прямо сейчас.
		concurrent: AtomicUsize,
		/// Наибольшее число одновременных вызовов.
		max_concurrent: AtomicUsize,
	}

	impl FakeBackend {
		/// Текущие сессии.
		fn sessions(&self) -> Vec<u64> {
			self.inner
				.sessions
				.lock()
				.unwrap_or_else(PoisonError::into_inner)
				.clone()
		}
	}

	impl Backend for FakeBackend {
		fn hello(&self, _client: &str, _version: &str) -> (u64, Value) {
			let id = self.inner.next_session.fetch_add(1, Ordering::SeqCst) + 1;

			self.inner
				.sessions
				.lock()
				.unwrap_or_else(PoisonError::into_inner)
				.push(id);

			(id, hello_payload("2.0.0", true, false))
		}

		fn goodbye(&self, session: u64) {
			self.inner
				.sessions
				.lock()
				.unwrap_or_else(PoisonError::into_inner)
				.retain(|id| *id != session);
		}

		fn call(&self, tool: String, args: Value) -> ToolFuture {
			let inner = Arc::clone(&self.inner);

			Box::pin(async move {
				let concurrent = inner.concurrent.fetch_add(1, Ordering::SeqCst) + 1;

				inner.max_concurrent.fetch_max(concurrent, Ordering::SeqCst);
				inner
					.calls
					.lock()
					.unwrap_or_else(PoisonError::into_inner)
					.push(tool.clone());

				tokio::time::sleep(Duration::from_millis(20)).await;
				let _ = inner.concurrent.fetch_sub(1, Ordering::SeqCst);

				if tool.contains("write") {
					Err(ToolError::ai_mode_required())
				} else {
					Ok(json!({ "echo": tool, "args": args }))
				}
			})
		}
	}

	/// Пишет JSON-сообщение канала одной строкой.
	async fn write_json<W>(writer: &mut W, value: &Value)
	where
		W: AsyncWrite + Unpin,
	{
		let mut line = serde_json::to_vec(value).expect("сообщение — JSON");

		line.push(b'\n');

		writer.write_all(&line).await.expect("запись в канал");
		writer.flush().await.expect("сброс канала");
	}

	/// Читает одно JSON-сообщение канала.
	async fn read_json<R>(reader: &mut R) -> Value
	where
		R: AsyncBufRead + Unpin,
	{
		let mut line = String::new();
		let read = reader.read_line(&mut line).await.expect("чтение канала");

		assert!(read > 0, "соединение закрылось без ответа");

		serde_json::from_str(&line).expect("ответ — JSON")
	}

	#[test]
	fn fnv1a_совпадает_с_эталоном() {
		assert_eq!(wire::fnv1a(""), 0x811c_9dc5);
		assert_eq!(wire::fnv1a("abc"), 0x1a47_e90b);
		assert_eq!(wire::fnv1a("hello"), 0x4f9f_2cab);
	}

	#[test]
	fn имя_канала_стабильно_и_не_зависит_от_регистра() {
		let name = channel_name(Path::new(
			r"C:\Users\User\AppData\Roaming\SnowRunnerXMLEditor",
		));
		let other = channel_name(Path::new(
			r"c:\users\user\appdata\roaming\snowrunnerxmleditor",
		));

		assert_eq!(name, other);
		assert!(name.starts_with(wire::PIPE_PREFIX));

		let hash = name
			.strip_prefix(wire::PIPE_PREFIX)
			.expect("префикс канала");

		assert_eq!(hash.len(), 8);
		assert!(hash.chars().all(|symbol| symbol.is_ascii_hexdigit()));
		assert_ne!(name, channel_name(Path::new(r"D:\portable\data")));
	}

	#[test]
	fn ответ_hello_содержит_права() {
		let payload = hello_payload("2.0.0", true, false);

		assert_eq!(payload["appVersion"], "2.0.0");
		assert_eq!(payload["mcpEnabled"], true);
		assert_eq!(payload["writeAccess"], false);
	}

	#[test]
	fn разбор_hello_и_call() {
		let hello = wire::parse_request(
			br#"{"v":1,"id":7,"method":"hello","client":"Claude Desktop","version":"0.7.30","extra":true}"#,
		)
		.expect("hello");

		assert_eq!(hello.id, 7);
		assert_eq!(hello.method, "hello");
		assert_eq!(hello.client.as_deref(), Some("Claude Desktop"));
		assert_eq!(hello.version.as_deref(), Some("0.7.30"));

		let call = wire::parse_request(
			br#"{"v":1,"id":8,"method":"call","tool":"sxmle_apply","args":{"edits":[]}}"#,
		)
		.expect("call");

		assert_eq!(call.id, 8);
		assert_eq!(call.tool.as_deref(), Some("sxmle_apply"));
		assert!(call.args.expect("аргументы").is_object());
	}

	#[test]
	fn ошибки_протокола_содержат_id() {
		let malformed = wire::parse_request(b"{not json").expect_err("мусор");

		assert_eq!(malformed.id, -1);
		assert_eq!(malformed.code, wire::CODE_INVALID_REQUEST);

		let no_id = wire::parse_request(br#"{"v":1,"method":"hello"}"#).expect_err("нет id");

		assert_eq!(no_id.id, -1);
		assert_eq!(no_id.code, wire::CODE_INVALID_REQUEST);

		let wrong_id =
			wire::parse_request(br#"{"v":1,"id":"x","method":"hello"}"#).expect_err("id строкой");

		assert_eq!(wrong_id.id, -1);

		let old_version =
			wire::parse_request(br#"{"v":2,"id":3,"method":"hello"}"#).expect_err("версия");

		assert_eq!(old_version.id, 3);
		assert_eq!(old_version.code, wire::CODE_UNSUPPORTED_VERSION);

		let no_version =
			wire::parse_request(br#"{"id":5,"method":"hello"}"#).expect_err("нет версии");

		assert_eq!(no_version.id, 5);
		assert_eq!(no_version.code, wire::CODE_INVALID_REQUEST);

		let no_method = wire::parse_request(br#"{"v":1,"id":6}"#).expect_err("нет метода");

		assert_eq!(no_method.id, 6);
		assert_eq!(no_method.code, wire::CODE_INVALID_REQUEST);
	}

	#[test]
	fn ответ_успеха_и_ошибки_по_формату() {
		let ok = wire::ok(5, json!({ "writeAccess": false }));

		assert_eq!(ok["v"], 1);
		assert_eq!(ok["id"], 5);
		assert_eq!(ok["ok"], true);
		assert_eq!(ok["result"]["writeAccess"], false);
		assert!(ok.get("error").is_none());

		let error = wire::error(
			6,
			&wire::WireError::new("aiModeRequired", "off").with_hint("enable"),
		);

		assert_eq!(error["ok"], false);
		assert_eq!(error["error"]["code"], "aiModeRequired");
		assert_eq!(error["error"]["hint"], "enable");
	}

	#[test]
	fn ошибка_инструмента_переносит_поля() {
		let tool = ToolError::conflict("value changed")
			.with_hint("re-read the document")
			.with_valid(json!(["engine_1500"]))
			.with_current_expected("a", "b");
		let error = wire::WireError::from_tool(&tool);
		let json = error.to_json();

		assert_eq!(json["code"], "conflict");
		assert_eq!(json["message"], "value changed");
		assert_eq!(json["hint"], "re-read the document");
		assert_eq!(json["valid"][0], "engine_1500");
		assert_eq!(json["current"], "a");
		assert_eq!(json["expected"], "b");
		assert_eq!(
			error.text(),
			"[conflict] value changed\nHint: re-read the document"
		);
	}

	#[test]
	fn ошибка_из_json_разбирается_как_есть() {
		let error = wire::WireError::from_json(&json!({
			"code": "ambiguous",
			"message": "3 documents match",
			"hint": "ask the user",
			"valid": [1, 2],
		}));

		assert_eq!(error.code, "ambiguous");
		assert_eq!(error.hint.as_deref(), Some("ask the user"));
		assert_eq!(error.extra["valid"], json!([1, 2]));
	}

	#[test]
	fn ответ_приложения_превращается_в_результат() {
		let ok: wire::Response =
			serde_json::from_value(json!({"v":1,"id":3,"ok":true,"result":{"a":1}}))
				.expect("ответ");

		assert_eq!(ok.into_result().expect("результат"), json!({ "a": 1 }));

		let failed: wire::Response = serde_json::from_value(json!({
			"v": 1,
			"id": 4,
			"ok": false,
			"error": {"code": "notFound", "message": "no such document"},
		}))
		.expect("ответ");
		let error = failed.into_result().expect_err("ошибка");

		assert_eq!(error.code, "notFound");
		assert_eq!(error.message, "no such document");
	}

	#[tokio::test]
	async fn чтение_строк_и_лимит() {
		let (mut client, server) = tokio::io::duplex(1024);

		client.write_all(b"one\r\n\ntwo").await.expect("запись");
		drop(client);

		let mut reader = BufReader::new(server);
		let mut line = Vec::new();

		assert_eq!(
			wire::read_line(&mut reader, &mut line, 16)
				.await
				.expect("строка"),
			wire::Line::Message
		);
		assert_eq!(line, b"one".to_vec());

		assert_eq!(
			wire::read_line(&mut reader, &mut line, 16)
				.await
				.expect("пустая строка"),
			wire::Line::Message
		);
		assert!(line.is_empty());

		assert_eq!(
			wire::read_line(&mut reader, &mut line, 16)
				.await
				.expect("хвост без перевода строки"),
			wire::Line::Message
		);
		assert_eq!(line, b"two".to_vec());

		assert_eq!(
			wire::read_line(&mut reader, &mut line, 16)
				.await
				.expect("конец потока"),
			wire::Line::Eof
		);
	}

	#[tokio::test]
	async fn слишком_длинная_строка_отвергается() {
		let (mut client, server) = tokio::io::duplex(1024);

		client
			.write_all(b"0123456789abcdef\n")
			.await
			.expect("запись");
		drop(client);

		let mut reader = BufReader::new(server);
		let mut line = Vec::new();

		assert_eq!(
			wire::read_line(&mut reader, &mut line, 8)
				.await
				.expect("лимит"),
			wire::Line::TooLong
		);
	}

	#[tokio::test]
	async fn соединение_обслуживает_hello_call_и_ошибки() {
		let (client, server) = tokio::io::duplex(64 * 1024);
		let backend = FakeBackend::default();
		let task = tokio::spawn(handle_connection(server, Arc::new(backend.clone())));
		let (client_read, mut client_write) = tokio::io::split(client);
		let mut reader = BufReader::new(client_read);

		write_json(
			&mut client_write,
			&json!({"v":1,"id":1,"method":"hello","client":"Claude Desktop","version":"0.7.30"}),
		)
		.await;

		let hello = read_json(&mut reader).await;

		assert_eq!(hello["id"], 1);
		assert_eq!(hello["ok"], true);
		assert_eq!(hello["result"]["mcpEnabled"], true);
		assert_eq!(backend.sessions(), vec![1]);

		write_json(
			&mut client_write,
			&json!({"v":1,"id":2,"method":"call","tool":"sxmle_status","args":{}}),
		)
		.await;

		let call = read_json(&mut reader).await;

		assert_eq!(call["id"], 2);
		assert_eq!(call["ok"], true);
		assert_eq!(call["result"]["echo"], "sxmle_status");

		write_json(
			&mut client_write,
			&json!({"v":1,"id":3,"method":"call","tool":"sxmle_write_file","args":{}}),
		)
		.await;

		let refused = read_json(&mut reader).await;

		assert_eq!(refused["id"], 3);
		assert_eq!(refused["ok"], false);
		assert_eq!(refused["error"]["code"], "aiModeRequired");
		assert_eq!(
			refused["error"]["message"],
			"Write access is disabled: AI mode is off."
		);

		write_json(&mut client_write, &json!({"v":1,"id":4,"method":"nope"})).await;

		let unknown = read_json(&mut reader).await;

		assert_eq!(unknown["id"], 4);
		assert_eq!(unknown["error"]["code"], wire::CODE_UNKNOWN_METHOD);

		client_write
			.write_all(b"{broken\n")
			.await
			.expect("мусорная строка");

		let garbage = read_json(&mut reader).await;

		assert_eq!(garbage["id"], -1);
		assert_eq!(garbage["error"]["code"], wire::CODE_INVALID_REQUEST);

		// Мусорная строка не рвёт соединение: следующий hello отвечает.
		write_json(
			&mut client_write,
			&json!({"v":1,"id":5,"method":"hello","client":"Cursor"}),
		)
		.await;

		let hello = read_json(&mut reader).await;

		assert_eq!(hello["id"], 5);
		assert_eq!(backend.sessions(), vec![2], "старая сессия заменена");

		drop(client_write);
		drop(reader);
		task.await.expect("соединение завершилось");
		assert!(backend.sessions().is_empty(), "EOF удаляет сессию");
	}

	#[tokio::test]
	async fn вызовы_одного_соединения_идут_конкурентно() {
		let (client, server) = tokio::io::duplex(64 * 1024);
		let backend = FakeBackend::default();
		let task = tokio::spawn(handle_connection(server, Arc::new(backend.clone())));
		let (client_read, mut client_write) = tokio::io::split(client);
		let mut reader = BufReader::new(client_read);

		write_json(
			&mut client_write,
			&json!({"v":1,"id":1,"method":"call","tool":"sxmle_status","args":{}}),
		)
		.await;
		write_json(
			&mut client_write,
			&json!({"v":1,"id":2,"method":"call","tool":"sxmle_list_vehicles","args":{}}),
		)
		.await;

		let mut ids = Vec::new();

		for _ in 0..2 {
			let response = read_json(&mut reader).await;

			ids.push(response["id"].as_i64().expect("id ответа"));
		}

		ids.sort_unstable();

		assert_eq!(ids, vec![1, 2]);
		assert!(
			backend.inner.max_concurrent.load(Ordering::SeqCst) >= 2,
			"вызовы одного соединения должны идти параллельно"
		);

		drop(client_write);
		drop(reader);
		task.await.expect("соединение завершилось");
	}

	#[tokio::test]
	async fn реальный_канал_обслуживает_подключение() {
		use tokio::net::windows::named_pipe::{ClientOptions, ServerOptions};

		static SEQUENCE: AtomicU64 = AtomicU64::new(0);

		let name = format!(
			r"\\.\pipe\sxmle-mcp-test-{}-{}",
			std::process::id(),
			SEQUENCE.fetch_add(1, Ordering::Relaxed)
		);
		let server = ServerOptions::new()
			.first_pipe_instance(true)
			.create(&name)
			.expect("канал создан");
		let backend = FakeBackend::default();
		let serving = backend.clone();

		let task = tokio::spawn(async move {
			server.connect().await.expect("клиент подключился");
			handle_connection(server, Arc::new(serving)).await;
		});
		let client = ClientOptions::new().open(&name).expect("клиент канала");
		let (client_read, mut client_write) = tokio::io::split(client);
		let mut reader = BufReader::new(client_read);

		write_json(
			&mut client_write,
			&json!({"v":1,"id":1,"method":"hello","client":"Named pipe","version":"1.0"}),
		)
		.await;

		let hello = read_json(&mut reader).await;

		assert_eq!(hello["ok"], true);
		assert_eq!(hello["result"]["appVersion"], "2.0.0");

		write_json(
			&mut client_write,
			&json!({"v":1,"id":2,"method":"call","tool":"sxmle_status","args":{}}),
		)
		.await;

		let call = read_json(&mut reader).await;

		assert_eq!(call["id"], 2);
		assert_eq!(call["result"]["echo"], "sxmle_status");

		drop(client_write);
		drop(reader);
		task.await.expect("соединение завершилось");
		assert!(backend.sessions().is_empty(), "EOF удаляет сессию");
	}
}
