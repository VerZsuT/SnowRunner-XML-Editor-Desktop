//! Записи `initial.pak` вне документов редактора (план 14, §4.14).
//!
//! Сценарии для MCP: список записей central directory, извлечение по требованию
//! в `mainTemp`, чтение текста и запись существующей текстовой записи.
//!
//! Запись адресуется именем записи архива, а не путём файловой системы. Имя
//! сверяется с central directory без учёта регистра и разделителя (`/` и `\`),
//! в архив идёт написание из central directory. Перед работой с `mainTemp`
//! проверяются компоненты пути (запрет `..`, абсолютных путей, `:`, UNC,
//! хвостовых точек и пробелов, зарезервированных имён Windows), итоговый путь
//! канонизируется и обязан лежать внутри `mainTemp`, символические ссылки и
//! репарсинг-точки отвергаются.
//!
//! Модуль не знает о Tauri и разрешениях: допуск выдаёт `mcp::entries`,
//! очередь несохранённых записей — [`PendingEntries`] в реестре документов.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

use sxmle_domain::xml::{self, DocumentEncoding};
use sxmle_storage::fs::write_atomic;
use sxmle_storage::zip::{EntryMeta, ZipArchive, ZipError};

use crate::archive::UnpackList;
use crate::documents::{PendingEntries, PendingEntry, hash_bytes};
use crate::texts;

/// Предел ответа `read_entry`: 128 КиБ (план 14, §7.1, §4.14).
pub const READ_LIMIT: u64 = 128 * 1024;

/// Предел текста `write_entry`: 4 МиБ (план 14, §7.1, §4.14).
pub const WRITE_LIMIT: u64 = 4 * 1024 * 1024;

/// Каталоги `classes`, файлы которых — документы редактора.
///
/// Записи этих файлов подтверждения не требуют: это те же документы, что
/// открываются в списках программы. `_templates`, `strings_*.str`, `GameData`
/// и прочие записи требуют разрешения пользователя (§4.14).
const DOCUMENT_FOLDERS: [&str; 6] = [
	"trucks",
	"engines",
	"gearboxes",
	"suspensions",
	"winches",
	"wheels",
];

/// Заведомо бинарные расширения: содержимое не читается и не пишется.
const BINARY_EXTENSIONS: [&str; 27] = [
	"bmp", "cgf", "cga", "dds", "dll", "exe", "fbx", "gif", "ico", "jpeg", "jpg", "mesh", "mp3",
	"mtl", "obj", "ogg", "pak", "png", "psd", "tga", "tif", "tiff", "wav", "webp", "dib", "zip",
	"7z",
];

/// Зарезервированные имена Windows (сравнение без учёта регистра).
const RESERVED_NAMES: [&str; 22] = [
	"con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
	"com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Запись central directory, доступная MCP-агент у.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveEntry {
	/// Имя записи в написании central directory (обратные слэши).
	pub name: String,

	/// Размер распакованных данных в байтах.
	pub size: u64,

	/// Метод сжатия: 0 — stored, 8 — deflate.
	pub method: u16,

	/// Запись входит в список распаковки редактора.
	pub managed: bool,
}

impl ArchiveEntry {
	/// Запись — файл документа редактора: подтверждение не требуется.
	pub fn is_document(&self) -> bool {
		is_editor_document(&self.name)
	}
}

/// Текст записи архива: результат `sxmle_read_entry`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryText {
	/// Имя записи в написании central directory.
	pub name: String,

	/// Декодированный текст без BOM.
	pub text: String,

	/// Кодировка записи (`utf-8`, `utf-16le`, …).
	pub encoding: String,

	/// CRC32 байтов записи, восемь шестнадцатеричных цифр.
	pub hash: String,

	/// Размер записи в байтах.
	pub size: u64,
}

/// Результат записи записи архива.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenEntry {
	/// Имя записи в написании central directory.
	pub name: String,

	/// Кодировка, в которой записаны байты.
	pub encoding: String,

	/// CRC32 новых байтов.
	pub hash: String,

	/// Размер новых байтов.
	pub size: u64,

	/// Байты изменились относительно файла в `mainTemp`.
	pub changed: bool,
}

/// Ошибка сценария записей архива.
#[derive(Debug, Error)]
pub enum EntryError {
	/// Имя записи некорректно или опасно.
	#[error("некорректное имя записи `{name}`: {problem}")]
	InvalidName {
		/// Имя, которое проверялось.
		name: String,

		/// В чём нарушение (английская формулировка для агента).
		problem: NameProblem,
	},

	/// Записи нет в central directory.
	#[error("запись не найдена: {name}")]
	NotFound {
		/// Имя, которое искали.
		name: String,

		/// Ближайшие имена записей архива (до пяти).
		valid: Vec<String>,
	},

	/// Запись бинарная: чтение и запись текста недоступны.
	#[error("запись бинарная: {name}")]
	Binary {
		/// Имя записи.
		name: String,
	},

	/// Кодировка из аргумента не поддерживается.
	#[error("неподдерживаемая кодировка `{encoding}`")]
	UnsupportedEncoding {
		/// Метка кодировки.
		encoding: String,
	},

	/// Байты не декодируются как текст или текст не кодируется обратно.
	#[error("запись `{name}` не разбирается как текст: {reason}")]
	InvalidText {
		/// Имя записи.
		name: String,

		/// Причина (английская формулировка для агента).
		reason: String,
	},

	/// Присланный XML не разбирается.
	#[error("запись `{name}` не разбирается как XML: {reason} (позиция {position})")]
	InvalidXml {
		/// Имя записи.
		name: String,

		/// Причина (английская формулировка для агента).
		reason: String,

		/// Байтовая позиция ошибки.
		position: usize,
	},

	/// Запись больше предела чтения.
	#[error("запись `{name}` больше предела чтения: {size} байт при пределе {limit}")]
	TooLargeRead {
		/// Имя записи.
		name: String,

		/// Размер записи.
		size: u64,

		/// Предел чтения.
		limit: u64,
	},

	/// Присланный текст больше предела записи.
	#[error("текст записи больше предела записи: {size} байт при пределе {limit}")]
	TooLargeWrite {
		/// Размер текста или закодированных байтов.
		size: u64,

		/// Предел записи.
		limit: u64,
	},

	/// `expectHash` не совпал с текущим содержимым записи.
	#[error("хеш записи не совпал: текущий {current}, ожидался {expected}")]
	HashMismatch {
		/// Текущий хеш байтов.
		current: String,

		/// Ожидаемый хеш.
		expected: String,
	},

	/// Итоговый путь вышел за пределы `mainTemp`.
	#[error("путь вне каталога распаковки: {path}")]
	OutsideTemp {
		/// Итоговый путь.
		path: String,
	},

	/// Внутри `mainTemp` встретилась символическая ссылка или репарсинг-точка.
	#[error("символическая ссылка в пути: {path}")]
	Symlink {
		/// Путь до ссылки.
		path: String,
	},

	/// Ошибка zip-слоя.
	#[error("ошибка zip: {0}")]
	Zip(#[from] ZipError),

	/// Ошибка файловой системы.
	#[error("ошибка файловой системы: {0}")]
	Io(#[from] io::Error),
}

/// Нарушение правил имени записи архива.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameProblem {
	/// Имя пустое.
	Empty,

	/// В имени управляющий символ.
	ControlCharacter,

	/// Абсолютный путь или UNC.
	Absolute,

	/// Двоеточие: диск или альтернативный поток.
	Colon,

	/// Пустой компонент пути (двойной разделитель).
	EmptyComponent,

	/// Компонент `.`.
	CurrentComponent,

	/// Компонент `..`.
	ParentComponent,

	/// Хвостовая точка или пробел в компоненте.
	TrailingDotOrSpace,

	/// Зарезервированное имя устройства Windows.
	ReservedName,

	/// Недопустимый для Windows символ.
	InvalidCharacter,
}

impl NameProblem {
	/// Формулировка для агента (английский).
	pub fn as_str(self) -> &'static str {
		match self {
			Self::Empty => "the name is empty",
			Self::ControlCharacter => "the name contains a control character",
			Self::Absolute => "absolute paths and UNC names are not allowed",
			Self::Colon => "`:` is not allowed (drive letter or alternate data stream)",
			Self::EmptyComponent => "the name has an empty path component",
			Self::CurrentComponent => "`.` path components are not allowed",
			Self::ParentComponent => "`..` path components are not allowed",
			Self::TrailingDotOrSpace => "a path component ends with a dot or a space",
			Self::ReservedName => "reserved Windows device names are not allowed",
			Self::InvalidCharacter => "the name contains characters invalid on Windows",
		}
	}
}

impl std::fmt::Display for NameProblem {
	fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		formatter.write_str(self.as_str())
	}
}

/// Проверяет и нормализует имя записи архива.
///
/// Разделитель приводится к `\`; регистр сохраняется, написание сверяется с
/// central directory отдельно. Любое нарушение — [`EntryError::InvalidName`].
pub fn normalize_name(name: &str) -> Result<String, EntryError> {
	let normalized = name.replace('/', "\\");
	let invalid = |problem| EntryError::InvalidName {
		name: name.to_owned(),
		problem,
	};

	if normalized.is_empty() {
		return Err(invalid(NameProblem::Empty));
	}

	if normalized
		.chars()
		.any(|character| character == '\0' || (character as u32) < 0x20)
	{
		return Err(invalid(NameProblem::ControlCharacter));
	}

	if normalized.starts_with('\\') {
		return Err(invalid(NameProblem::Absolute));
	}

	if normalized.contains(':') {
		return Err(invalid(NameProblem::Colon));
	}

	for component in normalized.split('\\') {
		if component.is_empty() {
			return Err(invalid(NameProblem::EmptyComponent));
		}

		if component == "." {
			return Err(invalid(NameProblem::CurrentComponent));
		}

		if component == ".." {
			return Err(invalid(NameProblem::ParentComponent));
		}

		if component.ends_with('.') || component.ends_with(' ') {
			return Err(invalid(NameProblem::TrailingDotOrSpace));
		}

		if component
			.chars()
			.any(|character| matches!(character, '<' | '>' | '"' | '|' | '?' | '*'))
		{
			return Err(invalid(NameProblem::InvalidCharacter));
		}

		if is_reserved_name(component) {
			return Err(invalid(NameProblem::ReservedName));
		}
	}

	Ok(normalized)
}

/// Зарезервированное имя устройства Windows: `CON`, `NUL`, `COM1`, …
///
/// Проверяется базовая часть до первой точки: `CON.xml` тоже зарезервировано.
fn is_reserved_name(component: &str) -> bool {
	let base = component.split('.').next().unwrap_or(component);

	RESERVED_NAMES
		.iter()
		.any(|reserved| base.eq_ignore_ascii_case(reserved))
}

/// Файл документа редактора: XML из `classes/<вид>`.
///
/// Только эти записи обходятся без подтверждения пользователя (§4.14).
pub fn is_editor_document(name: &str) -> bool {
	let lower = name.replace('/', "\\").to_lowercase();

	if !lower.ends_with(".xml") {
		return false;
	}

	let Some((_, rest)) = lower.split_once("\\classes\\") else {
		return false;
	};
	let folder = rest.split('\\').next().unwrap_or_default();

	DOCUMENT_FOLDERS.contains(&folder)
}

/// Документ редактора для имени записи архива или файла мода.
///
/// Запись `initial.pak` называется `[media]\classes\…`, файл мода —
/// `classes\…` (префикс мода срезан при распаковке). Для записей архива
/// остаётся строгий [`is_editor_document`].
pub fn is_editor_document_path(name: &str) -> bool {
	let lower = name.replace('/', "\\").to_lowercase();
	let rest = lower
		.split_once("\\classes\\")
		.map(|(_, rest)| rest)
		.or_else(|| lower.strip_prefix("classes\\"));

	rest.and_then(|rest| rest.split('\\').next())
		.is_some_and(|folder| DOCUMENT_FOLDERS.contains(&folder))
		&& lower.ends_with(".xml")
}

/// Список записей архива из central directory.
///
/// Каталоги не входят; порядок — как в central directory. `managed` — запись
/// входит в список распаковки редактора ([`UnpackList::main`]).
pub fn list(archive: &Path) -> Result<Vec<ArchiveEntry>, EntryError> {
	let zip = ZipArchive::open(archive)?;
	let unpack = UnpackList::main();

	Ok(zip
		.entries()
		.iter()
		.filter(|entry| !entry.is_directory())
		.map(|entry| ArchiveEntry {
			name: entry.name.clone(),
			size: entry.uncompressed_size,
			method: entry.method,
			managed: unpack.matches(&entry.name),
		})
		.collect())
}

/// Запись списка по имени без учёта регистра и разделителя.
pub fn find<'a>(entries: &'a [ArchiveEntry], name: &str) -> Option<&'a ArchiveEntry> {
	let target = name.replace('/', "\\").to_lowercase();

	entries
		.iter()
		.find(|entry| entry.name.replace('/', "\\").to_lowercase() == target)
}

/// Извлекает запись архива в `mainTemp` по требованию.
///
/// Существующий файл не перезаписывается: после «Перечитать архив» записи не
/// из списка распаковки исчезают и извлекаются снова при следующем чтении.
/// Запись пишется атомарно, каталоги создаются.
pub fn extract(archive: &Path, name: &str, main_temp: &Path) -> Result<PathBuf, EntryError> {
	let normalized = normalize_name(name)?;
	let zip = ZipArchive::open(archive)?;
	let entry = find_entry(&zip, &normalized)?;
	let path = safe_path(main_temp, &entry.name)?;

	if path.is_file() {
		return Ok(path);
	}

	let bytes = zip.read(entry)?;
	let parent = path.parent().map(Path::to_path_buf);

	if let Some(parent) = parent {
		fs::create_dir_all(&parent)?;
	}

	write_atomic(&path, &bytes)?;

	Ok(path)
}

/// Читает текстовую запись архива.
///
/// Запись извлекается в `mainTemp`, если её там нет. `encoding` — необязательная
/// метка кодировки (`utf-8`, `utf-16le`, `utf-16be`; для `.str` по умолчанию
/// `utf-16le`). Бинарные записи и записи больше [`READ_LIMIT`] отвергаются.
pub fn read(
	archive: &Path,
	name: &str,
	main_temp: &Path,
	encoding: Option<&str>,
) -> Result<EntryText, EntryError> {
	let normalized = normalize_name(name)?;
	let zip = ZipArchive::open(archive)?;
	let entry = find_entry(&zip, &normalized)?;

	if entry.uncompressed_size > READ_LIMIT {
		return Err(EntryError::TooLargeRead {
			name: entry.name.clone(),
			size: entry.uncompressed_size,
			limit: READ_LIMIT,
		});
	}

	let path = ensure_extracted(&zip, entry, main_temp)?;
	let bytes = fs::read(&path)?;

	if bytes.len() as u64 > READ_LIMIT {
		return Err(EntryError::TooLargeRead {
			name: entry.name.clone(),
			size: bytes.len() as u64,
			limit: READ_LIMIT,
		});
	}

	let format = text_format(&entry.name, &bytes, encoding)?;
	let text = format.decode(&entry.name, &bytes)?;

	Ok(EntryText {
		name: entry.name.clone(),
		text,
		encoding: format.label().to_owned(),
		hash: hash_bytes(&bytes),
		size: bytes.len() as u64,
	})
}

/// Записывает текст в существующую текстовую запись архива.
///
/// Текст приходит в UTF-8 и кодируется в кодировку записи; для `.xml`
/// проверяется корректность XML, для `.str` — штатный разбор текстов.
/// Новые байты пишутся в `mainTemp` атомарно и попадают в [`PendingEntries`]:
/// архив пересобирается только явным сохранением. `expect_hash` сравнивается
/// с текущим содержимым файла в `mainTemp`.
pub fn write(
	archive: &Path,
	name: &str,
	main_temp: &Path,
	pending: &mut PendingEntries,
	text: &str,
	expect_hash: Option<&str>,
) -> Result<WrittenEntry, EntryError> {
	let prepared = prepare_write(archive, name, main_temp, pending, text, expect_hash)?;

	if prepared.changed {
		if let Some(parent) = prepared.path.parent() {
			fs::create_dir_all(parent)?;
		}

		write_atomic(&prepared.path, &prepared.bytes)?;
	}

	// Исходные байты наследуются от прошлой правки: отмена вернёт файл к архиву,
	// а не к предыдущей несохранённой версии.
	pending.add(match prepared.original.clone() {
		Some(original) => PendingEntry::with_original(
			prepared.name.clone(),
			prepared.bytes.clone(),
			prepared.format.label(),
			original,
		),
		None => PendingEntry::new(
			prepared.name.clone(),
			prepared.bytes.clone(),
			prepared.format.label(),
		),
	});

	Ok(prepared.into_written())
}

/// Проверяет запись текста без единого изменения: `dryRun` в batch (§7.4).
///
/// Текст, размер, кодировка и `expectHash` проверяются теми же правилами, что
/// у [`write`], но `mainTemp` не меняется и очередь `pending` не пополняется:
/// текущее содержимое берётся из очереди, файла `mainTemp` или архива.
pub fn dry_run(
	archive: &Path,
	name: &str,
	main_temp: &Path,
	pending: &PendingEntries,
	text: &str,
	expect_hash: Option<&str>,
) -> Result<WrittenEntry, EntryError> {
	Ok(prepare_write(archive, name, main_temp, pending, text, expect_hash)?.into_written())
}

/// Что получилось при отмене очереди.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscardReport {
	/// Сколько записей убрано из очереди.
	pub discarded: u32,

	/// Записи, файл которых вернулся к содержимому архива.
	pub restored: Vec<String>,

	/// Записи, файл которых не удалось вернуть к содержимому архива.
	pub leftover: Vec<String>,
}

/// Забирает записи из очереди и возвращает их файлы в `mainTemp`.
///
/// `names = None` — вся очередь. `main_temp = None` — каталога распаковки
/// ещё нет: файлов нет, очередь только чистится. Исходные байты пишутся
/// атомарно; если запись не удалась, файл удаляется (чтение восстановит его
/// из архива); если не удалось и это, имя попадает в `leftover`. Записи без
/// `original` только убираются из очереди.
pub fn discard_pending(
	pending: &mut PendingEntries,
	main_temp: Option<&Path>,
	names: Option<&[String]>,
) -> DiscardReport {
	let taken = match names {
		Some(names) => names
			.iter()
			.filter_map(|name| pending.take(name))
			.collect::<Vec<_>>(),
		None => pending.take_all(),
	};
	let mut report = DiscardReport {
		discarded: taken.len() as u32,
		..DiscardReport::default()
	};

	for entry in taken {
		// Восстанавливать нечего: запись создана без чтения содержимого.
		let Some(original) = entry.original else {
			continue;
		};
		let Some(main_temp) = main_temp else {
			continue;
		};
		let path = match safe_path(main_temp, &entry.archive_name) {
			Ok(path) => path,
			Err(_) => {
				report.leftover.push(entry.archive_name);

				continue;
			}
		};

		if let Some(parent) = path.parent()
			&& fs::create_dir_all(parent).is_err()
		{
			report.leftover.push(entry.archive_name);

			continue;
		}

		match write_atomic(&path, &original) {
			Ok(()) => report.restored.push(entry.archive_name),
			Err(_) => {
				// Файл с правкой не перезаписался: удаляем его, и чтение снова
				// извлечёт запись из архива.
				if fs::remove_file(&path).is_ok() {
					report.restored.push(entry.archive_name);
				} else {
					report.leftover.push(entry.archive_name);
				}
			}
		}
	}

	report
}

/// Подготовленная запись: проверки пройдены, байты посчитаны.
struct PreparedWrite {
	/// Имя записи в написании central directory.
	name: String,

	/// Путь файла в `mainTemp`.
	path: PathBuf,

	/// Новые байты в кодировке записи.
	bytes: Vec<u8>,

	/// Кодировка записи.
	format: TextFormat,

	/// Байты отличаются от текущих.
	changed: bool,

	/// Байты записи до правки: ими восстанавливается файл при отмене.
	original: Option<Vec<u8>>,
}

impl PreparedWrite {
	/// Результат для ответа инструмента.
	fn into_written(self) -> WrittenEntry {
		WrittenEntry {
			name: self.name,
			encoding: self.format.label().to_owned(),
			hash: hash_bytes(&self.bytes),
			size: self.bytes.len() as u64,
			changed: self.changed,
		}
	}
}

/// Общая часть записи: проверки имени, размера, кодировки, `expectHash` и XML.
///
/// Текущее содержимое берётся сначала из очереди (при повторной правке файл в
/// `mainTemp` уже содержит первую несохранённую версию), затем из файла, затем
/// из архива. `original` — байты архива: у повторной правки они наследуются от
/// прошлой записи очереди, у первой — это текущее содержимое.
fn prepare_write(
	archive: &Path,
	name: &str,
	main_temp: &Path,
	pending: &PendingEntries,
	text: &str,
	expect_hash: Option<&str>,
) -> Result<PreparedWrite, EntryError> {
	let normalized = normalize_name(name)?;
	let zip = ZipArchive::open(archive)?;
	let entry = find_entry(&zip, &normalized)?;

	if text.len() as u64 > WRITE_LIMIT {
		return Err(EntryError::TooLargeWrite {
			size: text.len() as u64,
			limit: WRITE_LIMIT,
		});
	}

	if is_binary_extension(&entry.name) {
		return Err(EntryError::Binary {
			name: entry.name.clone(),
		});
	}

	if entry.uncompressed_size > WRITE_LIMIT {
		return Err(EntryError::TooLargeWrite {
			size: entry.uncompressed_size,
			limit: WRITE_LIMIT,
		});
	}

	let path = safe_path(main_temp, &entry.name)?;
	let queued = pending.get(&entry.name);
	let current = if let Some(queued) = queued {
		queued.bytes.clone()
	} else if path.is_file() {
		fs::read(&path)?
	} else {
		zip.read(entry)?
	};
	// Байты архива: у повторной правки — `original` прошлой записи очереди,
	// у первой — текущее содержимое (файл `mainTemp` ещё не правился).
	let original = match queued {
		Some(queued) => queued.original.clone(),
		None => Some(current.clone()),
	};

	let current_hash = hash_bytes(&current);

	if let Some(expected) = expect_hash
		&& !expected.eq_ignore_ascii_case(&current_hash)
	{
		return Err(EntryError::HashMismatch {
			current: current_hash,
			expected: expected.to_owned(),
		});
	}

	let format = text_format(&entry.name, &current, None)?;
	validate_text(&entry.name, text)?;
	let bytes = format.encode(&entry.name, text)?;

	if bytes.len() as u64 > WRITE_LIMIT {
		return Err(EntryError::TooLargeWrite {
			size: bytes.len() as u64,
			limit: WRITE_LIMIT,
		});
	}

	Ok(PreparedWrite {
		name: entry.name.clone(),
		path,
		changed: bytes != current,
		bytes,
		format,
		original,
	})
}

/// Находит запись архива по нормализованному имени.
fn find_entry<'a>(zip: &'a ZipArchive, normalized: &str) -> Result<&'a EntryMeta, EntryError> {
	let target = normalized.to_lowercase();

	for entry in zip.entries() {
		if !entry.is_directory() && entry.name.replace('/', "\\").to_lowercase() == target {
			return Ok(entry);
		}
	}

	Err(EntryError::NotFound {
		name: normalized.to_owned(),
		valid: nearest_names(zip, normalized),
	})
}

/// Ближайшие имена записей для ошибки `notFound`.
fn nearest_names(zip: &ZipArchive, name: &str) -> Vec<String> {
	let needle = name.to_lowercase();
	let mut candidates: Vec<(u32, String)> = zip
		.entries()
		.iter()
		.filter(|entry| !entry.is_directory())
		.map(|entry| {
			(
				levenshtein(&needle, &entry.name.to_lowercase()),
				entry.name.clone(),
			)
		})
		.collect();

	candidates.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
	candidates.truncate(5);
	candidates.into_iter().map(|(_, name)| name).collect()
}

/// Извлекает запись, если файла в `mainTemp` ещё нет.
fn ensure_extracted(
	zip: &ZipArchive,
	entry: &EntryMeta,
	main_temp: &Path,
) -> Result<PathBuf, EntryError> {
	let path = safe_path(main_temp, &entry.name)?;

	if path.is_file() {
		return Ok(path);
	}

	let bytes = zip.read(entry)?;

	if let Some(parent) = path.parent() {
		fs::create_dir_all(parent)?;
	}

	write_atomic(&path, &bytes)?;

	Ok(path)
}

/// Путь файла записи внутри `mainTemp` с проверкой безопасности.
///
/// Компоненты уже проверены [`normalize_name`]; здесь дополнительно
/// канонизируется каталог распаковки, отвергаются символические ссылки и
/// репарсинг-точки на пути, а итоговый путь обязан остаться внутри `mainTemp`.
fn safe_path(main_temp: &Path, name: &str) -> Result<PathBuf, EntryError> {
	let normalized = normalize_name(name)?;
	let root = fs::canonicalize(main_temp)?;
	let components: Vec<&str> = normalized.split('\\').collect();
	let mut path = root.clone();

	for (index, component) in components.iter().enumerate() {
		path.push(component);

		let last = index + 1 == components.len();

		match fs::symlink_metadata(&path) {
			Ok(metadata) => {
				if is_link(&metadata) {
					return Err(EntryError::Symlink {
						path: path.to_string_lossy().into_owned(),
					});
				}

				if !last && !metadata.is_dir() {
					return Err(EntryError::InvalidName {
						name: name.to_owned(),
						problem: NameProblem::EmptyComponent,
					});
				}
			}
			Err(error) if error.kind() == io::ErrorKind::NotFound => {}
			Err(error) => return Err(EntryError::Io(error)),
		}
	}

	if path.exists() {
		let canonical = fs::canonicalize(&path)?;

		if !canonical.starts_with(&root) {
			return Err(EntryError::OutsideTemp {
				path: canonical.to_string_lossy().into_owned(),
			});
		}
	}

	Ok(path)
}

/// Символическая ссылка или репарсинг-точка Windows.
fn is_link(metadata: &fs::Metadata) -> bool {
	if metadata.file_type().is_symlink() {
		return true;
	}

	#[cfg(windows)]
	{
		use std::os::windows::fs::MetadataExt;

		/// Атрибут «репарсинг-точка» (символическая ссылка, junction).
		const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

		if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
			return true;
		}
	}

	false
}

/// Кодировка текстовой записи и наличие BOM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TextFormat {
	/// Кодировка записи.
	encoding: DocumentEncoding,

	/// В файле есть BOM.
	bom: bool,
}

impl TextFormat {
	/// Метка кодировки для ответа и очереди записей.
	fn label(self) -> &'static str {
		self.encoding.label()
	}

	/// Декодирует байты в текст без BOM.
	fn decode(self, name: &str, bytes: &[u8]) -> Result<String, EntryError> {
		let text = self
			.encoding
			.decode(bytes)
			.map_err(|error| EntryError::InvalidText {
				name: name.to_owned(),
				reason: error.to_string(),
			})?;

		Ok(match text.strip_prefix('\u{FEFF}') {
			Some(text) => text.to_owned(),
			None => text,
		})
	}

	/// Кодирует текст в байты записи, возвращая BOM, если он был.
	fn encode(self, name: &str, text: &str) -> Result<Vec<u8>, EntryError> {
		let mut full = String::with_capacity(text.len() + 1);

		if self.bom {
			full.push('\u{FEFF}');
		}

		full.push_str(text);

		self.encoding
			.encode(&full)
			.map_err(|error| EntryError::InvalidText {
				name: name.to_owned(),
				reason: error.to_string(),
			})
	}
}

/// Определяет кодировку записи и проверяет, что она текстовая.
///
/// Порядок: явная метка агента → BOM → `.str`/`.xml` по расширению → UTF-8 →
/// UTF-16; если ничего не подошло, запись бинарная.
fn text_format(
	name: &str,
	bytes: &[u8],
	requested: Option<&str>,
) -> Result<TextFormat, EntryError> {
	if let Some(label) = requested
		&& !label.eq_ignore_ascii_case("auto")
	{
		return requested_format(label, bytes);
	}

	if let Some(format) = bom_format(bytes) {
		return Ok(format);
	}

	let extension = extension_of(name);

	if is_binary_extension(name) {
		return Err(EntryError::Binary {
			name: name.to_owned(),
		});
	}

	if extension == "str"
		&& let Some(format) = utf16_format(bytes)
	{
		return Ok(format);
	}

	if extension == "xml" {
		// Объявление `encoding` и BOM разбирает тот же слой, что документы.
		if let Ok(document) = xml::parse_bytes(bytes) {
			return Ok(TextFormat {
				encoding: document.encoding,
				bom: document.bom,
			});
		}
	}

	if std::str::from_utf8(bytes).is_ok_and(looks_text) {
		return Ok(TextFormat {
			encoding: DocumentEncoding::Utf8,
			bom: false,
		});
	}

	if let Some(format) = utf16_format(bytes) {
		return Ok(format);
	}

	Err(EntryError::Binary {
		name: name.to_owned(),
	})
}

/// Кодировка по явной метке из аргумента `encoding`.
fn requested_format(label: &str, bytes: &[u8]) -> Result<TextFormat, EntryError> {
	let normalized = label.trim().to_ascii_lowercase();
	let encoding = match normalized.as_str() {
		"utf-8" | "utf8" => DocumentEncoding::Utf8,
		"utf-16le" | "utf16le" | "utf-16" | "utf16" | "ucs-2" | "ucs2" => DocumentEncoding::Utf16Le,
		"utf-16be" | "utf16be" => DocumentEncoding::Utf16Be,
		other => {
			return Err(EntryError::UnsupportedEncoding {
				encoding: other.to_owned(),
			});
		}
	};
	// BOM учитывается, только если он относится к запрошенной кодировке.
	let bom = bom_format(bytes).is_some_and(|format| format.encoding == encoding);

	Ok(TextFormat { encoding, bom })
}

/// Кодировка по BOM файла.
fn bom_format(bytes: &[u8]) -> Option<TextFormat> {
	if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
		return Some(TextFormat {
			encoding: DocumentEncoding::Utf8,
			bom: true,
		});
	}

	if bytes.starts_with(&[0xFF, 0xFE]) {
		return Some(TextFormat {
			encoding: DocumentEncoding::Utf16Le,
			bom: true,
		});
	}

	if bytes.starts_with(&[0xFE, 0xFF]) {
		return Some(TextFormat {
			encoding: DocumentEncoding::Utf16Be,
			bom: true,
		});
	}

	None
}

/// UTF-16 без BOM, если байты похожи на текст.
fn utf16_format(bytes: &[u8]) -> Option<TextFormat> {
	if !bytes.len().is_multiple_of(2) || bytes.len() < 4 {
		return None;
	}

	if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
		return None;
	}

	for (encoding, read) in [
		(
			DocumentEncoding::Utf16Le,
			u16::from_le_bytes as fn([u8; 2]) -> u16,
		),
		(
			DocumentEncoding::Utf16Be,
			u16::from_be_bytes as fn([u8; 2]) -> u16,
		),
	] {
		let units: Vec<u16> = bytes
			.as_chunks::<2>()
			.0
			.iter()
			.map(|pair| read(*pair))
			.collect();

		if let Ok(text) = String::from_utf16(&units)
			&& looks_text(&text)
		{
			return Some(TextFormat {
				encoding,
				bom: false,
			});
		}
	}

	None
}

/// Похож ли текст на текстовый файл: нет управляющих символов и замен.
fn looks_text(text: &str) -> bool {
	!text.is_empty()
		&& text.chars().all(|character| {
			character == '\u{FEFF}'
				|| character == '\t'
				|| character == '\r'
				|| character == '\n'
				|| !character.is_control()
		})
}

/// Расширение записи в нижнем регистре; пустое, если его нет.
fn extension_of(name: &str) -> String {
	let file = name.rsplit(['\\', '/']).next().unwrap_or(name);

	match file.rsplit_once('.') {
		Some((stem, extension)) if !stem.is_empty() => extension.to_lowercase(),
		_ => String::new(),
	}
}

/// Расширение записи заведомо бинарное: текст не читается и не пишется.
fn is_binary_extension(name: &str) -> bool {
	BINARY_EXTENSIONS.contains(&extension_of(name).as_str())
}

/// Проверка присланного текста до записи в `mainTemp`.
fn validate_text(name: &str, text: &str) -> Result<(), EntryError> {
	match extension_of(name).as_str() {
		"xml" => {
			let body = text.strip_prefix('\u{FEFF}').unwrap_or(text);

			xml::parse(body).map_err(|error| {
				let position = match &error {
					xml::XmlError::Syntax { position, .. } => *position,
					xml::XmlError::InvalidUtf8 { position } => *position,
					_ => 0,
				};

				EntryError::InvalidXml {
					name: name.to_owned(),
					reason: error.to_string(),
					position,
				}
			})?;
		}
		"str" if texts::parse(text).is_empty() => {
			return Err(EntryError::InvalidText {
				name: name.to_owned(),
				reason: "no `key \"value\"` strings found".to_owned(),
			});
		}
		_ => {}
	}

	Ok(())
}

/// Расстояние Левенштейна: ближайшие имена для подсказки.
fn levenshtein(left: &str, right: &str) -> u32 {
	let right: Vec<char> = right.chars().collect();
	let mut previous: Vec<u32> = (0..=right.len() as u32).collect();
	let mut current = vec![0_u32; right.len() + 1];

	for (row, left_char) in left.chars().enumerate() {
		current[0] = row as u32 + 1;

		for (column, right_char) in right.iter().enumerate() {
			let substitution = previous[column] + u32::from(left_char != *right_char);

			current[column + 1] = (previous[column + 1] + 1)
				.min(current[column] + 1)
				.min(substitution);
		}

		std::mem::swap(&mut previous, &mut current);
	}

	previous[right.len()]
}

#[cfg(test)]
mod tests {
	use super::*;

	/// Имя записи трака — документ редактора.
	#[test]
	fn документы_редактора_определяются_по_каталогу_classes() {
		assert!(is_editor_document("[media]\\classes\\trucks\\ank_mk38.xml"));
		assert!(is_editor_document(
			"[media]\\classes\\trucks\\trailers\\t.xml"
		));
		assert!(is_editor_document("[media]\\classes\\engines\\e.xml"));
		assert!(is_editor_document(
			"[media]\\_dlc\\dlc_1\\classes\\winches\\w.xml"
		));
		assert!(
			!is_editor_document("[media]\\_templates\\trucks.xml"),
			"_templates требует подтверждения"
		);
		assert!(
			!is_editor_document("[strings]\\strings_english.str"),
			"строки требуют подтверждения"
		);
		assert!(!is_editor_document("[media]\\classes\\trucks\\a.dds"));
	}

	/// Предикат пути принимает файл мода, а строгий предикат — нет.
	#[test]
	fn предикат_пути_мода_отличается_от_записи_архива() {
		assert!(
			!is_editor_document("classes\\trucks\\ank_mk38.xml"),
			"запись архива без [media] документом не считается"
		);
		assert!(is_editor_document_path("classes\\trucks\\ank_mk38.xml"));
		assert!(
			is_editor_document_path("classes/trucks/x.xml"),
			"прямые слэши"
		);
		assert!(is_editor_document_path(
			"[media]\\classes\\trucks\\ank_mk38.xml"
		));
		assert!(
			!is_editor_document_path("classes\\addons\\x.xml"),
			"аддон — не документ редактора"
		);
		assert!(!is_editor_document_path("classes\\trucks\\a.dds"));
	}

	#[test]
	fn имя_нормализуется_и_проверяется() {
		assert_eq!(
			normalize_name("[media]/classes/trucks/a.xml").expect("корректное имя"),
			"[media]\\classes\\trucks\\a.xml"
		);

		let cases = [
			("", NameProblem::Empty),
			("a\0b", NameProblem::ControlCharacter),
			("\\media\\a.xml", NameProblem::Absolute),
			("//server/share/a.xml", NameProblem::Absolute),
			("C:\\a.xml", NameProblem::Colon),
			("a:b.xml", NameProblem::Colon),
			("a\\\\b.xml", NameProblem::EmptyComponent),
			("a\\..\\b.xml", NameProblem::ParentComponent),
			("a\\.\\b.xml", NameProblem::CurrentComponent),
			("a\\b.\\c.xml", NameProblem::TrailingDotOrSpace),
			("a\\b \\c.xml", NameProblem::TrailingDotOrSpace),
			("a\\CON.xml", NameProblem::ReservedName),
			("a\\nul", NameProblem::ReservedName),
			("a\\b<c.xml", NameProblem::InvalidCharacter),
			("a\\b|c.xml", NameProblem::InvalidCharacter),
		];

		for (name, expected) in cases {
			let error = normalize_name(name).expect_err("имя должно быть отклонено");

			match error {
				EntryError::InvalidName { problem, .. } => {
					assert_eq!(problem, expected, "имя {name:?}");
				}
				other => panic!("имя {name:?}: ожидался InvalidName, получено {other:?}"),
			}
		}
	}

	#[test]
	fn зарезервированное_имя_сравнивается_без_учёта_регистра() {
		assert!(is_reserved_name("CON"));
		assert!(is_reserved_name("nul.txt"));
		assert!(!is_reserved_name("console.xml"));
	}

	#[test]
	fn бинарные_расширения_не_читаются() {
		let error = text_format("textures/a.dds", &[0, 1, 2, 3], None).expect_err("dds бинарный");

		assert!(matches!(error, EntryError::Binary { .. }));
	}

	#[test]
	fn utf8_текст_определяется_без_bom() {
		let format = text_format("a.txt", "привет".as_bytes(), None).expect("текст");

		assert_eq!(format.encoding, DocumentEncoding::Utf8);
		assert!(!format.bom);
	}
}
