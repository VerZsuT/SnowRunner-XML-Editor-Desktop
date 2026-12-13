//! Записи `initial.pak` вне документов: кэш списка, разрешения, очередь.
//!
//! Слой между инструментами MCP (`mcp::tools::entries`) и сценариями
//! `sxmle-app::entries` (план 14, §4.14, §8.4). Здесь живёт то, что требует
//! состояния приложения: кэш central directory по отпечатку архива, проверка
//! разрешений [`AiState`], конфликт с открытым документом и инвалидация кэшей
//! после записи.
//!
//! Разрешения: записи документов редактора (`classes/<вид>/*.xml`) доступны без
//! подтверждения — это те же файлы, что открывает интерфейс. Остальные записи
//! (`_templates`, `strings_*.str`, `GameData`, DLC вне списка) требуют
//! разрешения пользователя: чтение — read-all или поимённое, запись — только
//! поимённый allowlist.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::UNIX_EPOCH;

use serde_json::{Value, json};

use sxmle_app::documents::Documents;
use sxmle_app::entries::{self as app_entries, ArchiveEntry, EntryError, WrittenEntry};

use super::ai::{AiState, GrantMode, GrantRecord};
use super::error::{ToolError, codes};
use crate::state::AppState;

/// Предел длины причины запроса в диалоге пользователя.
const REASON_LIMIT: usize = 300;

/// Кэш списка записей: ключ — файл архива и его метаданные.
#[derive(Debug)]
struct CachedList {
	/// Путь к архиву.
	path: String,

	/// Размер файла архива.
	size: u64,

	/// Время изменения в миллисекундах UNIX.
	modified_ms: u128,

	/// Записи central directory.
	entries: Arc<Vec<ArchiveEntry>>,
}

/// Единственный кэш списка на процесс приложения.
static LIST_CACHE: OnceLock<Mutex<Option<CachedList>>> = OnceLock::new();

/// Захватывает кэш, игнорируя отравление мьютекса.
fn cache() -> MutexGuard<'static, Option<CachedList>> {
	LIST_CACHE
		.get_or_init(|| Mutex::new(None))
		.lock()
		.unwrap_or_else(PoisonError::into_inner)
}

/// Сбрасывает кэш списка записей.
pub(crate) fn invalidate_list() {
	*cache() = None;
}

/// Путь `initial.pak` из конфигурации.
pub(crate) fn archive_path(state: &AppState) -> Result<PathBuf, ToolError> {
	match state.config().initial_path {
		Some(path) => Ok(PathBuf::from(path)),
		None => Err(
			ToolError::conflict("No initial.pak is selected in the app.")
				.with_hint("Ask the user to unpack the game archive first."),
		),
	}
}

/// Каталог распаковки `mainTemp`; без него записи архива недоступны.
pub(crate) fn main_temp(state: &AppState) -> Result<PathBuf, ToolError> {
	let dir = state.paths().main_temp();

	if !dir.is_dir() {
		return Err(ToolError::conflict("The game archive is not unpacked yet.")
			.with_hint("Ask the user to unpack the game files in the app."));
	}

	Ok(dir)
}

/// Список записей архива с кэшем по метаданным файла.
///
/// Кэш сбрасывается сам, когда меняются размер или время изменения `.pak`
/// (сохранение, обновление игры, восстановление), и явно — после записи.
pub(crate) fn list(state: &AppState) -> Result<Arc<Vec<ArchiveEntry>>, ToolError> {
	let archive = archive_path(state)?;
	let metadata =
		fs::metadata(&archive).map_err(|error| ToolError::internal(error.to_string()))?;
	let modified_ms = metadata
		.modified()
		.ok()
		.and_then(|time| time.duration_since(UNIX_EPOCH).ok())
		.map(|duration| duration.as_millis())
		.unwrap_or_default();
	let path = archive.to_string_lossy().into_owned();

	{
		let guard = cache();

		if let Some(cached) = guard.as_ref()
			&& cached.path == path
			&& cached.size == metadata.len()
			&& cached.modified_ms == modified_ms
		{
			return Ok(Arc::clone(&cached.entries));
		}
	}

	let entries = Arc::new(app_entries::list(&archive).map_err(entry_error)?);

	*cache() = Some(CachedList {
		path,
		size: metadata.len(),
		modified_ms,
		entries: Arc::clone(&entries),
	});

	Ok(entries)
}

/// Запись архива по имени: нормализация, поиск без учёта регистра.
pub(crate) fn resolve_entry(
	entries: &[ArchiveEntry],
	name: &str,
) -> Result<ArchiveEntry, ToolError> {
	let normalized = app_entries::normalize_name(name).map_err(entry_error)?;

	match app_entries::find(entries, &normalized) {
		Some(entry) => Ok(entry.clone()),
		None => Err(
			ToolError::not_found(format!("No archive entry named `{normalized}`."))
				.with_valid(json!(nearest_names(entries, &normalized)))
				.with_hint("Call sxmle_list_archive to find the exact entry name."),
		),
	}
}

/// Разрешение на чтение записи.
///
/// Документы редактора подтверждения не требуют; остальным нужно read-all
/// («Больше не спрашивать», `["*"]`) или поимённое разрешение.
pub(crate) fn ensure_readable(ai: &AiState, entry: &ArchiveEntry) -> Result<(), ToolError> {
	if entry.is_document() || ai.can_read_all() || ai.can_read_entry(&entry.name) {
		return Ok(());
	}

	Err(ToolError::access_denied(format!(
		"No permission to read archive entry `{}`.",
		entry.name
	))
	.with_hint(
		"Call sxmle_request_archive_access with mode `read` and this entry name to ask the user.",
	)
	.with_extra("archiveName", entry.name.clone()))
}

/// Запись открыта как документ: два пути чтения и правки не смешиваются.
///
/// `write` выбирает подсказку: для записи — `sxmle_write_file`, для чтения —
/// `sxmle_read_file` (план 14, §4.14, §8.5). Принимает уже взятый замок
/// документов: вызывающий обязан держать его и проверить билет под ним
/// (разрешение записи проверяет [`AiState::authorize_entry_write`] до замка,
/// план 16, §3.1).
pub(crate) fn ensure_not_open_locked(
	documents: &Documents,
	archive_name: &str,
	write: bool,
) -> Result<(), ToolError> {
	let open = documents
		.list()
		.into_iter()
		.find(|info| info.archive_name.eq_ignore_ascii_case(archive_name));

	let Some(info) = open else {
		return Ok(());
	};

	let tool = if write {
		"sxmle_write_file"
	} else {
		"sxmle_read_file"
	};

	Err(
		ToolError::conflict(format!(
			"Entry `{}` is open as document `{}`.",
			info.archive_name, info.name
		))
		.with_hint(format!(
			"Use `{tool}` to read or edit this document; archive entries and documents must not be mixed for one file."
		)),
	)
}

/// Предусловия записи `.xml` в `_templates`: нет dirty-документов.
///
/// Иначе эффективные виды и переводы останутся старыми (план 14, §4.14).
/// Принимает уже взятый замок документов.
pub(crate) fn ensure_write_preconditions_locked(
	documents: &Documents,
	archive_name: &str,
) -> Result<(), ToolError> {
	if !is_template(archive_name) {
		return Ok(());
	}

	let dirty = documents.dirty().len();

	if dirty == 0 {
		return Ok(());
	}

	Err(ToolError::conflict(format!(
		"Entry `{archive_name}` changes templates, but {dirty} document(s) have unsaved edits."
	))
	.with_hint("Save or discard the open documents with sxmle_save or sxmle_discard first."))
}

/// Инвалидация после успешной записи записи архива.
///
/// `.str` увеличивает ревизию файлов игры: переводы и индекс имён перестроятся.
/// `.xml` в `_templates` очищает реестр документов и увеличивает ревизию, иначе
/// эффективные виды и переводы останутся старыми.
pub(crate) fn invalidate_after_write(state: &AppState, archive_name: &str) {
	let lower = archive_name.replace('/', "\\").to_lowercase();

	if lower.ends_with(".str") {
		state.bump_game_revision();

		return;
	}

	if is_template(archive_name) {
		state.documents().clear();
		state.bump_game_revision();
	}
}

/// Прочитать текстовую запись: разрешение, конфликт с документом, извлечение.
pub(crate) fn read_entry(
	state: &AppState,
	name: &str,
	encoding: Option<&str>,
) -> Result<app_entries::EntryText, ToolError> {
	let archive = archive_path(state)?;
	let main_temp = main_temp(state)?;
	let entries = list(state)?;
	let entry = resolve_entry(&entries, name)?;

	// Разрешение чтения проверяется до замка документов: чтение не меняет
	// данные, отзыв разрешения гонку с ним не создаёт.
	ensure_readable(state.ai(), &entry)?;
	{
		let documents = state.documents();

		ensure_not_open_locked(&documents, &entry.name, false)?;
	}

	app_entries::read(&archive, &entry.name, &main_temp, encoding).map_err(entry_error)
}

/// Записать текст в запись: разрешение, предусловия, очередь, инвалидация.
///
/// `dry_run` проверяет текст и `expectHash` теми же правилами, но не трогает
/// `mainTemp`, не пополняет очередь и не сбрасывает кэши (план 14, §7.4).
///
/// Билет авторизации берётся до замка документов, а проверяется под ним:
/// отзыв разрешения, произошедший, пока вызов ждал замок, отменяет запись
/// (план 16, §3.1).
pub(crate) fn write_entry(
	state: &AppState,
	name: &str,
	text: &str,
	expect_hash: Option<&str>,
	dry_run: bool,
) -> Result<WrittenEntry, ToolError> {
	let archive = archive_path(state)?;
	let main_temp = main_temp(state)?;
	let entries = list(state)?;
	let entry = resolve_entry(&entries, name)?;

	let ticket = state.ai().authorize_entry_write(&entry.name)?;
	let mut documents = state.documents();

	ticket.ensure_entry(state.ai(), &entry.name)?;
	ensure_not_open_locked(&documents, &entry.name, true)?;
	ensure_write_preconditions_locked(&documents, &entry.name)?;

	let written = if dry_run {
		app_entries::dry_run(
			&archive,
			&entry.name,
			&main_temp,
			documents.pending(),
			text,
			expect_hash,
		)
		.map_err(entry_error)?
	} else {
		app_entries::write(
			&archive,
			&entry.name,
			&main_temp,
			documents.pending_mut(),
			text,
			expect_hash,
		)
		.map_err(entry_error)?
	};

	drop(documents);

	if !dry_run {
		invalidate_after_write(state, &entry.name);
		// Список на следующем вызове читается заново: запись могла изменить
		// содержимое, и кэш central directory не должен пережить правку.
		invalidate_list();
	}

	Ok(written)
}

/// Проверка запроса доступа: имена записей из аргумента.
///
/// `["*"]` разрешено только для чтения; для записи — до [`MAX_REQUEST_ENTRIES`]
/// конкретных имён. Имена нормализуются и сверяются с central directory.
pub(crate) fn request_entries(
	entries: &[ArchiveEntry],
	mode: GrantMode,
	names: &[String],
) -> Result<Vec<String>, ToolError> {
	if names.is_empty() {
		return Err(ToolError::invalid_argument(
			"Argument `entries` must name at least one archive entry or be [\"*\" for read].",
		));
	}

	if names.iter().any(|name| name == "*") {
		if mode == GrantMode::Write {
			return Err(ToolError::invalid_argument(
				"`[\"*\"]` is allowed only for read mode: write access is granted per entry name.",
			)
			.with_hint("List the up to 20 entries that may be written."));
		}

		if names.len() > 1 {
			return Err(ToolError::invalid_argument(
				"`[\"*\"]` cannot be combined with entry names.",
			));
		}

		return Ok(vec!["*".to_owned()]);
	}

	if names.len() > super::ai::MAX_REQUEST_ENTRIES {
		return Err(ToolError::invalid_argument(format!(
			"At most {} entries may be requested at once.",
			super::ai::MAX_REQUEST_ENTRIES
		)));
	}

	let mut result = Vec::with_capacity(names.len());

	for name in names {
		let normalized = app_entries::normalize_name(name).map_err(entry_error)?;
		let entry = app_entries::find(entries, &normalized).ok_or_else(|| {
			ToolError::not_found(format!("No archive entry named `{normalized}`."))
				.with_valid(json!(nearest_names(entries, name)))
				.with_hint("Call sxmle_list_archive to find the exact entry name.")
		})?;

		result.push(entry.name.clone());
	}

	result.dedup();

	Ok(result)
}

/// Уже выданы все запрошенные разрешения: диалог не нужен.
pub(crate) fn already_granted(ai: &AiState, mode: GrantMode, entries: &[String]) -> bool {
	match mode {
		GrantMode::Read => {
			if entries.iter().any(|name| name == "*") {
				return ai.can_read_all();
			}

			ai.can_read_all() || entries.iter().all(|name| ai.can_read_entry(name))
		}
		GrantMode::Write => entries
			.iter()
			.all(|name| name != "*" && ai.can_write_entry(name)),
	}
}

/// Разрешения для ответа запроса доступа.
pub(crate) fn grants_json(ai: &AiState) -> Value {
	let grants: Vec<Value> = ai.grants().iter().map(grant_json).collect();

	json!(grants)
}

/// Одно разрешение для ответа.
pub(crate) fn grant_json(grant: &GrantRecord) -> Value {
	json!({
		"mode": grant.mode.as_str(),
		"archiveName": grant.archive_name,
		"since": grant.since.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
	})
}

/// Имя последнего подключённого клиента для диалога.
pub(crate) fn latest_client(ai: &AiState) -> String {
	ai.snapshot()
		.sessions
		.last()
		.map(|session| session.client.clone())
		.unwrap_or_else(|| "MCP client".to_owned())
}

/// Причина запроса для диалога: без управляющих символов, до 300 символов.
pub(crate) fn request_reason(reason: Option<String>, fallback: &str) -> String {
	let text = reason.unwrap_or_default();
	let filtered: String = text
		.chars()
		.filter(|character| !character.is_control())
		.collect();
	let trimmed = filtered.trim();

	if trimmed.is_empty() {
		return fallback.to_owned();
	}

	let mut chars = trimmed.chars();
	let cut: String = chars.by_ref().take(REASON_LIMIT).collect();

	if chars.next().is_some() {
		format!("{cut}…")
	} else {
		cut
	}
}

/// Имя метода сжатия для ответа списка.
pub(crate) fn method_name(method: u16) -> String {
	match method {
		0 => "stored".to_owned(),
		8 => "deflate".to_owned(),
		other => format!("method{other}"),
	}
}

/// Имя записи — `.xml` в `_templates` (эффективные виды и переводы).
fn is_template(name: &str) -> bool {
	let lower = name.replace('/', "\\").to_lowercase();

	lower.contains("\\_templates\\") || lower.ends_with("\\_templates")
}

/// Пять ближайших имён для ошибки `notFound`.
fn nearest_names(entries: &[ArchiveEntry], name: &str) -> Vec<String> {
	let needle = name.replace('/', "\\").to_lowercase();
	let mut names: Vec<(usize, String)> = entries
		.iter()
		.map(|entry| {
			(
				prefix_length(&needle, &entry.name.to_lowercase()),
				entry.name.clone(),
			)
		})
		.collect();

	names.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
	names.truncate(5);
	names.into_iter().map(|(_, name)| name).collect()
}

/// Длина общего префикса: дешёвая «похожесть» для подсказки.
fn prefix_length(left: &str, right: &str) -> usize {
	left.chars()
		.zip(right.chars())
		.take_while(|(a, b)| a == b)
		.count()
}

/// Ошибка сценария записей архива → ошибка инструмента (план 14, §7.1).
pub(crate) fn entry_error(error: EntryError) -> ToolError {
	match error {
		EntryError::InvalidName { name, problem } => {
			ToolError::access_denied(format!(
				"Entry name `{name}` is not allowed: {}.",
				problem.as_str()
			))
			.with_hint("Use an exact name from sxmle_list_archive: archive entries are addressed by name, not by a file path.")
		}
		EntryError::NotFound { name, valid } => {
			ToolError::not_found(format!("No archive entry named `{name}`."))
				.with_valid(json!(valid))
				.with_hint("Call sxmle_list_archive to find the exact entry name.")
		}
		EntryError::Binary { name } => {
			ToolError::new(codes::BINARY_ENTRY, format!("Entry `{name}` is binary.")).with_hint(
				"Only text entries can be read or written; use sxmle_read_file/write_file for documents.",
			)
		}
		EntryError::UnsupportedEncoding { encoding } => {
			ToolError::invalid_argument(format!("Encoding `{encoding}` is not supported."))
				.with_valid(json!(["utf-8", "utf-16le", "utf-16be"]))
		}
		EntryError::InvalidText { name, reason } => ToolError::new(
			codes::INVALID_ENTRY,
			format!("Entry `{name}` is not valid text: {reason}."),
		),
		EntryError::InvalidXml {
			name,
			reason,
			position,
		} => ToolError::new(
			codes::INVALID_XML,
			format!("Entry `{name}` is not valid XML: {reason} (position {position})."),
		),
		EntryError::TooLargeRead {
			name,
			size,
			limit,
		} => ToolError::new(
			codes::FILE_TOO_LARGE,
			format!("Entry `{name}` is {size} bytes; the read limit is {limit} bytes."),
		)
		.with_hint("The read limit for archive entries is 128 KiB.")
		.with_extra("size", size)
		.with_extra("limit", limit),
		EntryError::TooLargeWrite { size, limit } => ToolError::new(
			codes::FILE_TOO_LARGE,
			format!("Text is {size} bytes; the write limit is {limit} bytes."),
		)
		.with_hint("The write limit for archive entries is 4 MiB.")
		.with_extra("size", size)
		.with_extra("limit", limit),
		EntryError::HashMismatch { current, expected } => {
			ToolError::conflict("Entry hash does not match `expectHash`; the entry is unchanged.")
				.with_current_expected(current, expected)
				.with_hint("Read the entry again with sxmle_read_entry and retry with its new hash.")
		}
		EntryError::OutsideTemp { path } => ToolError::access_denied(format!(
			"Resolved path `{path}` is outside the unpacked game directory."
		)),
		EntryError::Symlink { path } => ToolError::access_denied(format!(
			"Path `{path}` contains a symbolic link or reparse point."
		)),
		EntryError::Zip(error) => ToolError::internal(error.to_string()),
		EntryError::Io(error) => ToolError::internal(error.to_string()),
	}
}

#[cfg(test)]
mod tests {
	use std::fs;
	use std::path::{Path, PathBuf};

	use sxmle_app::documents::DocumentKind;
	use sxmle_app::game::{GameDirs, GameFiles};
	use sxmle_app::paths::{DataMode, Paths};

	use super::*;
	use crate::mcp::ai::AiState;

	/// Состояние приложения во временном каталоге с распакованными каталогами.
	fn app_state(prefix: &str) -> (AppState, PathBuf) {
		let dir =
			std::env::temp_dir().join(format!("sxmle-mcp-entries-{prefix}-{}", std::process::id()));

		let _ = fs::remove_dir_all(&dir);
		fs::create_dir_all(dir.join("mainTemp/[media]/classes/trucks")).expect("каталог траков");
		fs::create_dir_all(dir.join("mainTemp/[media]/_templates")).expect("каталог шаблонов");

		let state = AppState::new(Paths {
			root: dir.clone(),
			data_root: dir.clone(),
			mode: DataMode::Installed,
		});

		// Прямые вызовы сценария записи берут билет права записи.
		state.ai().enter(None);

		(state, dir)
	}

	/// Открывает документ трака и возвращает его `DocumentInfo`.
	fn open_truck(state: &AppState, dir: &Path) -> sxmle_app::documents::DocumentInfo {
		let path = dir.join("mainTemp/[media]/classes/trucks/truck.xml");

		fs::write(&path, "<Truck><TruckData FuelCapacity=\"200\"/></Truck>").expect("файл трака");

		let files = GameFiles::new(GameDirs::from_paths(state.paths()), None);

		state
			.documents()
			.open(&files, DocumentKind::Truck, "truck")
			.expect("документ открыт")
	}

	/// Запись трака — документ редактора.
	fn document() -> ArchiveEntry {
		ArchiveEntry {
			name: "[media]\\classes\\trucks\\ank_mk38.xml".to_owned(),
			size: 1024,
			method: 8,
			managed: true,
		}
	}

	/// Запись `_templates` — вне документов.
	fn template() -> ArchiveEntry {
		ArchiveEntry {
			name: "[media]\\_templates\\trucks.xml".to_owned(),
			size: 512,
			method: 0,
			managed: true,
		}
	}

	#[test]
	fn документ_редактора_читается_без_разрешения() {
		let ai = AiState::new();

		assert!(ensure_readable(&ai, &document()).is_ok());
		assert!(ensure_readable(&ai, &template()).is_err());
	}

	#[test]
	fn read_all_открывает_любые_записи_а_запись_только_поимённо() {
		let ai = AiState::new();
		let name = template().name;

		ai.enter(None);
		ai.grant(GrantMode::Read, &["*".to_owned()]);

		assert!(ensure_readable(&ai, &template()).is_ok());
		assert!(
			ai.authorize_entry_write(&name).is_err(),
			"read-all не даёт запись"
		);

		ai.grant(GrantMode::Write, std::slice::from_ref(&name));

		assert!(ai.authorize_entry_write(&name).is_ok());
	}

	#[test]
	fn звёздочка_на_запись_запрещена() {
		let ai = AiState::new();
		let entries = vec![template()];

		ai.grant(GrantMode::Read, &["*".to_owned()]);

		let error = request_entries(&entries, GrantMode::Write, &["*".to_owned()])
			.expect_err("запись всего подряд запрещена");

		assert_eq!(error.code, codes::INVALID_ARGUMENT);
	}

	#[test]
	fn звёздочка_на_чтение_выдаётся_без_имён() {
		let entries = vec![template()];
		let granted = request_entries(&entries, GrantMode::Read, &["*".to_owned()])
			.expect("read-all разрешён");

		assert_eq!(granted, vec!["*".to_owned()]);
	}

	#[test]
	fn запрос_имён_нормализует_и_проверяет_записи() {
		let entries = vec![template()];
		let granted = request_entries(
			&entries,
			GrantMode::Read,
			&["[MEDIA]/_TEMPLATES/TRUCKS.XML".to_owned()],
		)
		.expect("имя без учёта регистра");

		assert_eq!(granted, vec![template().name]);
	}

	#[test]
	fn запрос_двадцати_одной_записи_отклоняется() {
		let entries = vec![template()];
		let names: Vec<String> = (0..=super::super::ai::MAX_REQUEST_ENTRIES)
			.map(|index| format!("a{index}.xml"))
			.collect();
		let error = request_entries(&entries, GrantMode::Read, &names).expect_err("лимит 20");

		assert_eq!(error.code, codes::INVALID_ARGUMENT);
	}

	#[test]
	fn уже_выданное_разрешение_не_спрашивает_повторно() {
		let ai = AiState::new();
		let names = vec![template().name];

		assert!(!already_granted(&ai, GrantMode::Write, &names));

		ai.grant(GrantMode::Write, &names);

		assert!(already_granted(&ai, GrantMode::Write, &names));
		assert!(
			!already_granted(&ai, GrantMode::Read, &["*".to_owned()]),
			"разрешение на запись не даёт чтения всего"
		);

		ai.grant(GrantMode::Read, &["*".to_owned()]);

		assert!(already_granted(&ai, GrantMode::Read, &["*".to_owned()]));
	}

	#[test]
	fn причина_запроса_чистится_и_обрезается() {
		let reason = request_reason(
			Some(format!("\u{1}need{}", "x".repeat(REASON_LIMIT + 10))),
			"fallback",
		);

		assert!(!reason.contains('\u{1}'));
		assert_eq!(reason.chars().count(), REASON_LIMIT + 1);
		assert_eq!(
			request_reason(Some("  \r\n ".to_owned()), "fallback"),
			"fallback",
			"пустая причина заменяется"
		);
	}

	#[test]
	fn шаблоны_и_строки_определяются_по_пути() {
		assert!(is_template("[media]\\_templates\\trucks.xml"));
		assert!(!is_template("[media]\\classes\\trucks\\a.xml"));
		assert_eq!(method_name(0), "stored");
		assert_eq!(method_name(8), "deflate");
	}

	#[test]
	fn запись_открытого_документа_не_смешивается_с_read_entry() {
		let (state, dir) = app_state("open-document");
		let info = open_truck(&state, &dir);

		let error = {
			let documents = state.documents();

			ensure_not_open_locked(&documents, &info.archive_name, true)
				.expect_err("открыт документ")
		};

		assert_eq!(error.code, codes::CONFLICT);
		assert!(
			error
				.hint
				.as_deref()
				.is_some_and(|hint| hint.contains("write_file")),
			"подсказка про write_file: {error:?}"
		);

		let error = {
			let documents = state.documents();

			ensure_not_open_locked(&documents, &info.archive_name, false)
				.expect_err("открыт документ")
		};

		assert!(
			error
				.hint
				.as_deref()
				.is_some_and(|hint| hint.contains("read_file")),
			"подсказка про read_file: {error:?}"
		);

		assert!(
			ensure_not_open_locked(&state.documents(), &template().name, true).is_ok(),
			"другая запись не конфликтует"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn правка_шаблона_требует_отсутствия_dirty_документов() {
		let (state, dir) = app_state("template-dirty");
		let info = open_truck(&state, &dir);

		{
			let documents = state.documents();

			assert!(
				ensure_write_preconditions_locked(&documents, &template().name).is_ok(),
				"чистый документ не мешает"
			);
		}

		state
			.documents()
			.set_attr(
				&info.doc_id,
				info.revision,
				"/Truck/TruckData",
				"FuelCapacity",
				Some("300"),
			)
			.expect("документ изменён");

		{
			let documents = state.documents();

			let error = ensure_write_preconditions_locked(&documents, &template().name)
				.expect_err("есть dirty-документ");

			assert_eq!(error.code, codes::CONFLICT);
		}

		// `_templates` после записи очищает реестр документов.
		invalidate_after_write(&state, &template().name);

		assert!(
			state.documents().list().is_empty(),
			"реестр очищен после правки шаблона"
		);
		{
			let documents = state.documents();

			assert!(
				ensure_write_preconditions_locked(&documents, &template().name).is_ok(),
				"dirty-документов больше нет"
			);
		}

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn строки_и_шаблоны_сбрасывают_кэши_а_документ_нет() {
		let (state, dir) = app_state("strings-cache");
		let before = state.game_texts("EN");
		let revision = state.game_revision();

		invalidate_after_write(&state, &template().name);

		assert!(
			state.game_revision() > revision,
			"правка шаблона увеличивает ревизию файлов игры"
		);

		let template_after = state.game_texts("EN");

		assert!(
			!Arc::ptr_eq(&before, &template_after),
			"шаблон сбрасывает кэш переводов"
		);

		let revision = state.game_revision();

		invalidate_after_write(&state, "[strings]\\strings_english.str");

		assert!(
			state.game_revision() > revision,
			"правка строк увеличивает ревизию файлов игры"
		);

		let strings_after = state.game_texts("EN");

		assert!(
			!Arc::ptr_eq(&template_after, &strings_after),
			".str сбрасывает кэш переводов"
		);

		let revision = state.game_revision();

		invalidate_after_write(&state, &document().name);

		assert_eq!(
			state.game_revision(),
			revision,
			"запись документа редактора ревизию не меняет"
		);
		assert!(
			Arc::ptr_eq(&strings_after, &state.game_texts("EN")),
			"запись документа редактора кэши не трогает"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn неизвестная_запись_даёт_ближайшие_имена() {
		let entries = vec![template(), document()];

		let error =
			resolve_entry(&entries, "[media]\\_templates\\truck.xml").expect_err("записи нет");

		assert_eq!(error.code, codes::NOT_FOUND);
		assert!(
			error
				.valid
				.as_ref()
				.is_some_and(|valid| valid.as_array().is_some_and(|items| !items.is_empty())),
			"valid с ближайшими именами: {error:?}"
		);
	}

	/// Пустой zip: только EOCD, без записей (как `save/tests.rs`).
	fn empty_zip() -> Vec<u8> {
		let mut bytes = vec![0u8; 22];

		bytes[..4].copy_from_slice(&[0x50, 0x4b, 0x05, 0x06]);

		bytes
	}

	/// Архив из одной записи `_templates` и `initial_path` в конфигурации.
	fn state_with_archive(state: &AppState, dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
		let archive = dir.join("initial.pak");

		fs::write(&archive, empty_zip()).expect("пустой архив");
		sxmle_app::archive::update_changed(
			&archive,
			&[sxmle_app::archive::ArchiveChange {
				name: name.to_owned(),
				bytes: bytes.to_vec(),
			}],
			|_, _| {},
		)
		.expect("запись в архив");

		state
			.save_config(sxmle_app::config::Config {
				initial_path: Some(archive.to_string_lossy().into_owned()),
				..Default::default()
			})
			.expect("конфигурация с архивом");

		archive
	}

	#[test]
	fn write_entry_после_отзыва_гранта_отклоняется() {
		let (state, dir) = app_state("entry-revoke");
		let name = template().name;

		state_with_archive(&state, &dir, &name, b"<Truck/>");

		state.ai().enter(None);
		state
			.ai()
			.grant(GrantMode::Write, std::slice::from_ref(&name));

		write_entry(&state, &name, "<Truck FuelCapacity=\"300\"/>", None, false)
			.expect("запись по гранту");
		assert!(state.documents().pending().contains(&name));

		// Отзыв гранта: отозванная запись убирается из очереди, как в `ai_revoke`.
		state.ai().revoke(GrantMode::Write, Some(&name));
		state.documents().pending_mut().clear();

		let error = write_entry(&state, &name, "<Truck FuelCapacity=\"400\"/>", None, false)
			.expect_err("грант отозван");

		assert_eq!(error.code, codes::ACCESS_DENIED);
		assert!(
			state.documents().pending().is_empty(),
			"запоздалая запись не попала в очередь"
		);

		let _ = fs::remove_dir_all(&dir);
	}
}
