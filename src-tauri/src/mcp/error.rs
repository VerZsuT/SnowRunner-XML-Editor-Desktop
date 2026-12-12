//! Ошибки инструментов MCP: коды, сообщения для агента и поля-подсказки.
//!
//! Ошибка инструмента — это результат вызова с `isError: true` (план 14, §7.1),
//! а не сбой JSON-RPC. Сообщение — английское: его читает агент; интерфейс
//! локализует по `code`. Дополнительно ошибка несёт `hint`, `valid`
//! (допустимые значения) и `current`/`expected` (конфликт сравнения).

use serde_json::{Map, Value, json};

/// Коды ошибок инструментов MCP (план 14, §7.1).
pub mod codes {
	/// MCP выключен в настройках программы.
	pub const MCP_DISABLED: &str = "mcpDisabled";

	/// Программа не запущена или закрылась.
	pub const APP_UNAVAILABLE: &str = "appUnavailable";

	/// Для записи нужен режим AI.
	pub const AI_MODE_REQUIRED: &str = "aiModeRequired";

	/// Идёт другая длительная операция.
	pub const OPERATION_BUSY: &str = "operationBusy";

	/// Архив изменился: запись запрещена.
	pub const ARCHIVE_CHANGED: &str = "archiveChanged";

	/// Архив занят игрой или другим процессом.
	pub const ARCHIVE_LOCKED: &str = "archiveLocked";

	/// Нет разрешения на запись или чтение записи архива.
	pub const ACCESS_DENIED: &str = "accessDenied";

	/// Запись архива бинарная.
	pub const BINARY_ENTRY: &str = "binaryEntry";

	/// Запись архива не разбирается как текст.
	pub const INVALID_ENTRY: &str = "invalidEntry";

	/// Файл больше лимита чтения/записи.
	pub const FILE_TOO_LARGE: &str = "fileTooLarge";

	/// Присланный XML не разбирается.
	pub const INVALID_XML: &str = "invalidXml";

	/// Аргумент некорректен.
	pub const INVALID_ARGUMENT: &str = "invalidArgument";

	/// Объект не найден.
	pub const NOT_FOUND: &str = "notFound";

	/// Имени соответствует несколько объектов.
	pub const AMBIGUOUS: &str = "ambiguous";

	/// Конфликт `expect`/`expectHash`/ревизии.
	pub const CONFLICT: &str = "conflict";

	/// Операция отменена пользователем или сценарием.
	pub const CANCELLED: &str = "cancelled";

	/// Внутренняя ошибка.
	pub const INTERNAL: &str = "internal";
}

/// Предел длины `hint` и `message` в ответе: длинные тексты раздувают контекст.
const MESSAGE_LIMIT: usize = 2000;

/// Ошибка инструмента MCP.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolError {
	/// Код из [`codes`].
	pub code: &'static str,

	/// Сообщение для агента (английский).
	pub message: String,

	/// Подсказка, что делать дальше.
	pub hint: Option<String>,

	/// Допустимые значения (например, ближайшие имена).
	pub valid: Option<Value>,

	/// Текущее значение при конфликте.
	pub current: Option<Value>,

	/// Ожидаемое значение при конфликте.
	pub expected: Option<Value>,

	/// Дополнительные поля ответа (`size`, `encoding`, `errors`, …).
	pub extra: Map<String, Value>,
}

impl ToolError {
	/// Ошибка с кодом и сообщением.
	pub fn new(code: &'static str, message: impl Into<String>) -> Self {
		let message = message.into();
		let message = if message.chars().count() > MESSAGE_LIMIT {
			let cut: String = message.chars().take(MESSAGE_LIMIT).collect();

			format!("{cut}…")
		} else {
			message
		};

		Self {
			code,
			message,
			hint: None,
			valid: None,
			current: None,
			expected: None,
			extra: Map::new(),
		}
	}

	/// Подсказка «что делать дальше».
	pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
		self.hint = Some(hint.into());
		self
	}

	/// Допустимые значения.
	pub fn with_valid(mut self, valid: impl Into<Value>) -> Self {
		self.valid = Some(valid.into());
		self
	}

	/// Пара текущего и ожидаемого значения при конфликте.
	pub fn with_current_expected(
		mut self,
		current: impl Into<Value>,
		expected: impl Into<Value>,
	) -> Self {
		self.current = Some(current.into());
		self.expected = Some(expected.into());
		self
	}

	/// Дополнительное поле ответа.
	pub fn with_extra(mut self, key: &str, value: impl Into<Value>) -> Self {
		self.extra.insert(key.to_owned(), value.into());
		self
	}

	/// JSON-объект ошибки для ответа инструмента.
	pub fn to_json(&self) -> Value {
		let mut object = Map::new();

		object.insert("code".to_owned(), Value::String(self.code.to_owned()));
		object.insert("message".to_owned(), Value::String(self.message.clone()));

		if let Some(hint) = &self.hint {
			object.insert("hint".to_owned(), Value::String(hint.clone()));
		}

		if let Some(valid) = &self.valid {
			object.insert("valid".to_owned(), valid.clone());
		}

		if let Some(current) = &self.current {
			object.insert("current".to_owned(), current.clone());
		}

		if let Some(expected) = &self.expected {
			object.insert("expected".to_owned(), expected.clone());
		}

		for (key, value) in &self.extra {
			object.insert(key.clone(), value.clone());
		}

		Value::Object(object)
	}

	/// Ошибка «для записи нужен режим AI».
	pub fn ai_mode_required() -> Self {
		Self::new(
			codes::AI_MODE_REQUIRED,
			"Write access is disabled: AI mode is off.",
		)
		.with_hint("Call `sxmle_request_write_access`; the app shows the request to the user and waits for the decision.")
	}

	/// Ошибка «программа не запущена».
	pub fn app_unavailable() -> Self {
		Self::new(
			codes::APP_UNAVAILABLE,
			"SnowRunner XML Editor is not running.",
		)
		.with_hint("Start SnowRunner XML Editor; the next call reconnects automatically.")
	}

	/// Аргумент некорректен.
	pub fn invalid_argument(message: impl Into<String>) -> Self {
		Self::new(codes::INVALID_ARGUMENT, message)
	}

	/// Объект не найден.
	pub fn not_found(message: impl Into<String>) -> Self {
		Self::new(codes::NOT_FOUND, message)
	}

	/// Конфликт состояния.
	pub fn conflict(message: impl Into<String>) -> Self {
		Self::new(codes::CONFLICT, message)
	}

	/// Операция отменена пользователем или сценарием.
	pub fn cancelled(message: impl Into<String>) -> Self {
		Self::new(codes::CANCELLED, message)
	}

	/// Нет разрешения.
	pub fn access_denied(message: impl Into<String>) -> Self {
		Self::new(codes::ACCESS_DENIED, message)
	}

	/// Идёт другая операция.
	pub fn operation_busy() -> Self {
		Self::new(codes::OPERATION_BUSY, "Another long operation is running.")
			.with_hint("Retry after the operation finishes.")
	}

	/// Внутренняя ошибка.
	pub fn internal(message: impl Into<String>) -> Self {
		Self::new(codes::INTERNAL, message)
	}

	/// Файл больше лимита.
	pub fn file_too_large(size: u64, limit: u64) -> Self {
		Self::new(
			codes::FILE_TOO_LARGE,
			format!("Response would be {size} bytes; the limit is {limit} bytes."),
		)
		.with_hint(
			"Read a fragment with sxmle_read_xml, or edit known fields with sxmle_set_fields.",
		)
		.with_extra("size", size)
		.with_extra("limit", limit)
	}
}

impl std::fmt::Display for ToolError {
	fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(formatter, "[{}] {}", self.code, self.message)?;

		if let Some(hint) = &self.hint {
			write!(formatter, " — {hint}")?;
		}

		Ok(())
	}
}

impl std::error::Error for ToolError {}

impl From<serde_json::Error> for ToolError {
	fn from(error: serde_json::Error) -> Self {
		Self::internal(error.to_string())
	}
}

impl From<crate::error::CommandError> for ToolError {
	fn from(error: crate::error::CommandError) -> Self {
		use crate::error::ErrorCode;

		let code = match error.code {
			ErrorCode::Io | ErrorCode::Zip | ErrorCode::Archive | ErrorCode::Update => {
				codes::INTERNAL
			}
			ErrorCode::ArchiveChanged => codes::ARCHIVE_CHANGED,
			ErrorCode::Xml => codes::INVALID_XML,
			ErrorCode::InvalidArgument => codes::INVALID_ARGUMENT,
			ErrorCode::NotFound => codes::NOT_FOUND,
			ErrorCode::Conflict => codes::CONFLICT,
			ErrorCode::Cancelled => codes::CANCELLED,
			ErrorCode::AiModeActive => codes::AI_MODE_REQUIRED,
			ErrorCode::ArchiveLocked => codes::ARCHIVE_LOCKED,
			ErrorCode::AccessDenied => codes::ACCESS_DENIED,
			ErrorCode::Internal => codes::INTERNAL,
		};

		Self::new(code, error.message)
	}
}

impl From<sxmle_app::save::SaveError> for ToolError {
	fn from(error: sxmle_app::save::SaveError) -> Self {
		use sxmle_app::save::SaveError;

		// Коды прежние: занятая операция — `operationBusy`, остальные — через
		// общий маппинг `CommandError`, как у остальных инструментов.
		match error {
			SaveError::Busy => Self::operation_busy(),
			other => Self::from(crate::error::CommandError::from(other)),
		}
	}
}

/// Ответ инструмента с данными: `{ "isError": false, "result": … }` не нужен —
/// мост сам оборачивает результат; здесь только JSON-значение.
pub fn error_result(error: &ToolError) -> Value {
	json!({ "isError": true, "error": error.to_json() })
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::error::CommandError;

	#[test]
	fn отмена_команды_мапится_в_код_cancelled() {
		let error = ToolError::from(CommandError::cancelled("операция отменена"));

		assert_eq!(error.code, codes::CANCELLED);
		assert_eq!(error.message, "операция отменена");
	}

	#[test]
	fn конструктор_cancelled_ставит_код_и_сообщение() {
		let error = ToolError::cancelled("Operation cancelled.");

		assert_eq!(error.code, "cancelled");
		assert_eq!(error.to_json()["code"], "cancelled");
	}
}
