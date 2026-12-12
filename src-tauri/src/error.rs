//! Ошибки, возвращаемые командами Tauri.

use serde::{Deserialize, Serialize};
use specta::Type;

/// Категория ошибки: по ней UI выбирает сообщение и реакцию.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
	/// Ошибка файловой системы.
	Io,

	/// Ошибка zip-слоя.
	Zip,

	/// Ошибка сценария работы с архивом.
	Archive,

	/// Архив изменился или его отпечаток неизвестен: запись запрещена.
	ArchiveChanged,

	/// Ошибка разбора или записи XML.
	Xml,

	/// Аргумент команды некорректен.
	InvalidArgument,

	/// Запрошенный объект не найден.
	NotFound,

	/// Конфликт версий или несохранённые правки.
	Conflict,

	/// Операция отменена пользователем или сценарием.
	Cancelled,

	/// Команда интерфейса недоступна: включён режим AI.
	AiModeActive,

	/// Архив занят игрой или другим процессом: запись невозможна.
	ArchiveLocked,

	/// Нет разрешения на запись или чтение записи архива (MCP).
	AccessDenied,

	/// Ошибка проверки обновлений или загрузки файла.
	Update,

	/// Внутренняя ошибка приложения.
	Internal,
}

/// Ошибка команды в виде, пригодном для webview.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CommandError {
	/// Категория ошибки.
	pub code: ErrorCode,

	/// Текст ошибки для журнала и отладки.
	pub message: String,

	/// Путь, к которому относится ошибка.
	pub path: Option<String>,
}

impl CommandError {
	/// Создаёт ошибку с явной категорией.
	pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
		Self {
			code,
			message: message.into(),
			path: None,
		}
	}

	/// Ошибка файловой системы.
	pub fn io(error: impl std::fmt::Display) -> Self {
		Self::new(ErrorCode::Io, error.to_string())
	}

	/// Ошибка zip-слоя.
	pub fn zip(error: impl std::fmt::Display) -> Self {
		Self::new(ErrorCode::Zip, error.to_string())
	}

	/// Ошибка сценария работы с архивом.
	pub fn archive(error: impl std::fmt::Display) -> Self {
		Self::new(ErrorCode::Archive, error.to_string())
	}

	/// Архив изменился или его отпечаток неизвестен.
	pub fn archive_changed(error: impl std::fmt::Display) -> Self {
		Self::new(ErrorCode::ArchiveChanged, error.to_string())
	}

	/// Ошибка XML.
	pub fn xml(error: impl std::fmt::Display) -> Self {
		Self::new(ErrorCode::Xml, error.to_string())
	}

	/// Ошибка аргумента.
	pub fn invalid_argument(error: impl std::fmt::Display) -> Self {
		Self::new(ErrorCode::InvalidArgument, error.to_string())
	}

	/// Запрошенный объект не найден.
	pub fn not_found(error: impl std::fmt::Display) -> Self {
		Self::new(ErrorCode::NotFound, error.to_string())
	}

	/// Конфликт версий или несохранённые правки.
	pub fn conflict(error: impl std::fmt::Display) -> Self {
		Self::new(ErrorCode::Conflict, error.to_string())
	}

	/// Операция отменена пользователем или сценарием.
	pub fn cancelled(error: impl std::fmt::Display) -> Self {
		Self::new(ErrorCode::Cancelled, error.to_string())
	}

	/// Режим AI активен: команда интерфейса недоступна.
	pub fn ai_mode_active(error: impl std::fmt::Display) -> Self {
		Self::new(ErrorCode::AiModeActive, error.to_string())
	}

	/// Архив занят игрой или другим процессом.
	pub fn archive_locked(error: impl std::fmt::Display) -> Self {
		Self::new(ErrorCode::ArchiveLocked, error.to_string())
	}

	/// Нет разрешения на запись или чтение записи архива.
	pub fn access_denied(error: impl std::fmt::Display) -> Self {
		Self::new(ErrorCode::AccessDenied, error.to_string())
	}

	/// Ошибка проверки обновлений или загрузки файла.
	pub fn update(error: impl std::fmt::Display) -> Self {
		Self::new(ErrorCode::Update, error.to_string())
	}

	/// Внутренняя ошибка.
	pub fn internal(error: impl std::fmt::Display) -> Self {
		Self::new(ErrorCode::Internal, error.to_string())
	}

	/// Добавляет путь к ошибке.
	pub fn with_path(mut self, path: impl Into<String>) -> Self {
		self.path = Some(path.into());
		self
	}
}

impl std::fmt::Display for CommandError {
	fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match &self.path {
			Some(path) => write!(formatter, "{} ({path})", self.message),
			None => formatter.write_str(&self.message),
		}
	}
}

impl std::error::Error for CommandError {}

impl From<std::io::Error> for CommandError {
	fn from(error: std::io::Error) -> Self {
		Self::io(error)
	}
}

impl From<tauri::Error> for CommandError {
	fn from(error: tauri::Error) -> Self {
		Self::internal(error)
	}
}

impl From<sxmle_app::game::GameError> for CommandError {
	fn from(error: sxmle_app::game::GameError) -> Self {
		use sxmle_app::game::GameError;

		match error {
			GameError::NotFound(name) => Self::not_found(name),
			GameError::Read { path, source } => {
				Self::io(source).with_path(path.display().to_string())
			}
			GameError::Xml { path, source } => {
				Self::xml(source).with_path(path.display().to_string())
			}
		}
	}
}

impl From<sxmle_app::config::ConfigError> for CommandError {
	fn from(error: sxmle_app::config::ConfigError) -> Self {
		use sxmle_app::config::ConfigError;

		match error {
			ConfigError::Write { path, source } => {
				Self::io(source).with_path(path.display().to_string())
			}
			ConfigError::Serialize(error) => Self::internal(error),
		}
	}
}

impl From<sxmle_app::lists::LibraryError> for CommandError {
	fn from(error: sxmle_app::lists::LibraryError) -> Self {
		use sxmle_app::lists::LibraryError;

		match error {
			LibraryError::Write { path, source } => {
				Self::io(source).with_path(path.display().to_string())
			}
			LibraryError::Serialize(error) => Self::internal(error),
		}
	}
}

impl From<sxmle_app::paths::SwitchError> for CommandError {
	fn from(error: sxmle_app::paths::SwitchError) -> Self {
		use sxmle_app::paths::SwitchError;

		match error {
			SwitchError::Io { path, source } => {
				Self::io(source).with_path(path.display().to_string())
			}
			SwitchError::Dev => {
				Self::invalid_argument("в режиме разработки каталог данных не переключается")
			}
		}
	}
}

impl From<sxmle_app::reset::ResetError> for CommandError {
	fn from(error: sxmle_app::reset::ResetError) -> Self {
		use sxmle_app::reset::ResetError;

		match error {
			ResetError::Remove { path, source } => {
				Self::io(source).with_path(path.display().to_string())
			}
			ResetError::Config(error) => error.into(),
		}
	}
}

impl From<sxmle_app::archive::ArchiveError> for CommandError {
	fn from(error: sxmle_app::archive::ArchiveError) -> Self {
		use sxmle_app::archive::ArchiveError;

		match error {
			ArchiveError::Zip(error) => Self::zip(error),
			ArchiveError::Cancelled => Self::cancelled("операция отменена"),
			ArchiveError::Io(error) => Self::io(error),
			ArchiveError::DirNotFound(path) => {
				Self::not_found(format!("каталог не найден: {}", path.display()))
			}
			ArchiveError::EmptyDir(path) => {
				Self::not_found(format!("в каталоге нет файлов: {}", path.display()))
			}
			ArchiveError::ArchiveNotFound(path) => Self::not_found(path.display().to_string()),
			ArchiveError::Changed(path) => {
				Self::archive_changed("архив изменился с момента распаковки: перечитайте архив")
					.with_path(path.display().to_string())
			}
			ArchiveError::Unknown(path) => {
				Self::archive_changed("нет отпечатка архива: перечитайте архив")
					.with_path(path.display().to_string())
			}
			ArchiveError::Fingerprint { path, source } => {
				Self::io(source).with_path(path.display().to_string())
			}
		}
	}
}

impl From<sxmle_app::backups::BackupError> for CommandError {
	fn from(error: sxmle_app::backups::BackupError) -> Self {
		use sxmle_app::backups::BackupError;

		match error {
			BackupError::Archive(error) => error.into(),
			BackupError::Missing { name } => {
				Self::not_found(format!("копия архива не найдена: {name}"))
			}
			BackupError::InvalidName { name } => {
				Self::invalid_argument(format!("некорректное имя копии: {name}"))
			}
		}
	}
}

impl From<sxmle_app::recovery::RecoveryError> for CommandError {
	fn from(error: sxmle_app::recovery::RecoveryError) -> Self {
		use sxmle_app::recovery::RecoveryError;

		match error {
			RecoveryError::Archive(error) => error.into(),
			RecoveryError::PlanStale | RecoveryError::MissingDecision => {
				Self::conflict("план восстановления устарел: проверьте конфликты заново")
			}
		}
	}
}

impl From<sxmle_app::legacy::LegacyError> for CommandError {
	fn from(error: sxmle_app::legacy::LegacyError) -> Self {
		use sxmle_app::legacy::LegacyError;

		match error {
			LegacyError::Io { path, source } => {
				Self::io(source).with_path(path.display().to_string())
			}
			LegacyError::Format { path, source } => {
				Self::invalid_argument(source).with_path(path.display().to_string())
			}
			LegacyError::NotFound(path) => Self::not_found(path.display().to_string()),
		}
	}
}

impl From<sxmle_app::mods::ModsError> for CommandError {
	fn from(error: sxmle_app::mods::ModsError) -> Self {
		use sxmle_app::mods::ModsError;

		match error {
			ModsError::Archive(error) => Self::archive(error),
			ModsError::Io { path, source } => {
				Self::io(source).with_path(path.display().to_string())
			}
			ModsError::NoClasses(path) => Self::invalid_argument(format!(
				"мод не содержит каталога classes: {}",
				path.display()
			)),
			ModsError::InvalidName(name) => {
				Self::invalid_argument(format!("некорректное имя мода: {name}"))
			}
			ModsError::Serialize(error) => Self::internal(error),
		}
	}
}

impl From<sxmle_app::epf::EpfError> for CommandError {
	fn from(error: sxmle_app::epf::EpfError) -> Self {
		use sxmle_app::epf::EpfError;

		match error {
			EpfError::Read { path, source } | EpfError::Write { path, source } => {
				Self::io(source).with_path(path.display().to_string())
			}
			EpfError::Json(error) => Self::invalid_argument(error),
			EpfError::Version(version) => {
				Self::invalid_argument(format!("версия файла .epf {version} не поддерживается"))
			}
			EpfError::Missing(name) => {
				Self::not_found(format!("в файле .epf нет параметров для {name}"))
			}
			EpfError::NotVehicle => {
				Self::invalid_argument("документ не является файлом трака или прицепа")
			}
			EpfError::EmptyScope => Self::invalid_argument("не выбран ни один набор данных .epf"),
			EpfError::Document(message) => Self::internal(message),
			EpfError::Action(error) => Self::not_found(error),
		}
	}
}

impl From<sxmle_app::documents::DocumentError> for CommandError {
	fn from(error: sxmle_app::documents::DocumentError) -> Self {
		use sxmle_app::documents::DocumentError;
		use sxmle_domain::xml::SelectorError;

		match error {
			DocumentError::NotFound(id) => Self::not_found(id),
			DocumentError::Dirty(id) => {
				Self::conflict(format!("документ изменён и не сохранён: {id}"))
			}
			DocumentError::StaleRevision {
				doc_id,
				expected,
				actual,
			} => Self::conflict(format!(
				"версия документа {doc_id} устарела: ожидалась {expected}, текущая {actual}"
			)),
			DocumentError::Selector(SelectorError::NotFound(path)) => Self::not_found(path),
			DocumentError::Selector(error) => Self::invalid_argument(error),
			DocumentError::Xml(error) => Self::xml(error),
			DocumentError::Write { path, source } => {
				Self::io(source).with_path(path.display().to_string())
			}
			DocumentError::Game(error) => error.into(),
			DocumentError::Action(error) => Self::not_found(error),
			DocumentError::Epf(error) => error.into(),
		}
	}
}

impl From<sxmle_app::save::SaveError> for CommandError {
	fn from(error: sxmle_app::save::SaveError) -> Self {
		use sxmle_app::save::SaveError;

		// Тексты прежних ошибок сохранения сохранены дословно: на них завязаны
		// интерфейс и ответы агента.
		match error {
			SaveError::Busy => Self::conflict("другая операция уже выполняется"),
			SaveError::NoArchive => {
				Self::conflict("архив не выбран: несохранённые записи архива сохранить некуда")
			}
			SaveError::NotFound(message) => Self::not_found(message),
			SaveError::ArchiveLocked(text) => Self::archive_locked(text),
			SaveError::Archive(error) => error.into(),
			SaveError::Document(error) => error.into(),
			SaveError::Library(error) => error.into(),
			SaveError::Io(error) => Self::io(error),
		}
	}
}

impl From<sxmle_app::updates::UpdateError> for CommandError {
	fn from(error: sxmle_app::updates::UpdateError) -> Self {
		use sxmle_app::updates::UpdateError;

		match error {
			UpdateError::InvalidUrl(error) | UpdateError::InvalidVersion(error) => {
				Self::invalid_argument(error)
			}
			UpdateError::Io { path, source } => {
				Self::io(source).with_path(path.display().to_string())
			}
			error => Self::update(error),
		}
	}
}

impl From<sxmle_app::system::SystemError> for CommandError {
	fn from(error: sxmle_app::system::SystemError) -> Self {
		use sxmle_app::system::SystemError;

		match error {
			SystemError::InvalidUrl(error) => Self::invalid_argument(error),
			SystemError::NotFound(path) => {
				Self::not_found(format!("путь не найден: {}", path.display()))
					.with_path(path.display().to_string())
			}
			SystemError::Create { path, source } => Self::io(format!(
				"не удалось создать каталог {}: {source}",
				path.display()
			))
			.with_path(path.display().to_string()),
			SystemError::Spawn { path, source } => {
				Self::io(source).with_path(path.display().to_string())
			}
			SystemError::Shell { path, reason } => {
				Self::io(format!("не удалось открыть {}: {reason}", path.display()))
					.with_path(path.display().to_string())
			}
		}
	}
}

/// Результат команды.
pub type AppResult<T> = Result<T, CommandError>;

#[cfg(test)]
mod tests {
	use super::*;
	use sxmle_app::archive::ArchiveError;

	#[test]
	fn отмена_архивной_операции_даёт_код_cancelled() {
		let error = CommandError::from(ArchiveError::Cancelled);

		assert_eq!(error.code, ErrorCode::Cancelled);
		assert_eq!(error.message, "операция отменена");
	}

	#[test]
	fn конструктор_cancelled_выставляет_код() {
		let error = CommandError::cancelled("операция отменена");

		assert_eq!(error.code, ErrorCode::Cancelled);
		assert!(error.path.is_none());
	}
}
