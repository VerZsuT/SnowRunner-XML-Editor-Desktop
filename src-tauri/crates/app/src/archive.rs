//! Сценарии работы с архивами игры: распаковка, обновление, проверка, бэкап.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sxmle_storage::zip::{self, ArchiveUpdate, EntryMeta, UpdateReport, ZipArchive, ZipError};
use thiserror::Error;

use crate::integrity;
use crate::perf::{self, Phase};

/// Маркер отредактированного архива 1.x.
///
/// 2.0.0 маркер не пишет: обновление игры определяется отпечатком архива.
/// Константа остаётся для чтения старых архивов в диагностике `integrity`.
pub const EDITED_MARKER: &str = "edited";

/// Список файлов и каталогов для распаковки.
#[derive(Debug, Clone, Default)]
pub struct UnpackList {
	/// Пункты уже приведены к нижнему регистру и разделителю `\`.
	items: Vec<String>,
}

impl UnpackList {
	/// Встроенный список основных файлов игры.
	///
	/// Каталог `_dlc` указан целиком, поэтому файлы новой DLC попадают
	/// в распаковку без правки списка.
	pub fn main() -> Self {
		Self::parse(include_str!("../lists/unpack-list.lst"))
	}

	/// Встроенный список файлов модификаций.
	pub fn mods() -> Self {
		Self::parse(include_str!("../lists/unpack-mod-list.lst"))
	}

	/// Разбирает список: по строке на путь, пустые строки и комментарии пропускаются.
	pub fn parse(text: &str) -> Self {
		let items = text
			.lines()
			.map(|line| line.trim())
			.filter(|line| !line.is_empty() && !line.starts_with(';'))
			.map(|line| line.replace('/', "\\").to_lowercase())
			.collect();

		Self { items }
	}

	/// Элементы списка в нормализованном виде: нижний регистр, разделитель `\`.
	pub fn items(&self) -> &[String] {
		&self.items
	}

	/// Проверяет, попадает ли имя записи архива в список.
	///
	/// Регистр и разделитель не важны: `/` и `\` равнозначны.
	pub fn matches(&self, name: &str) -> bool {
		let name = name.replace('/', "\\").to_lowercase();

		self.items.iter().any(|item| {
			name == *item || (name.starts_with(item) && name[item.len()..].starts_with('\\'))
		})
	}
}

/// Ищет `initial.pak` в каталоге игры или его типовых подкаталогах.
///
/// Пользователь может выбрать корень установки (Epic/Steam), папку игры или `client`:
/// подходит первый существующий вариант из типового хвоста пути.
/// Ищет `initial.pak` в каталоге игры.
pub fn find_initial(dir: &Path) -> Option<PathBuf> {
	const TAIL: [&str; 8] = [
		"steamapps",
		"common",
		"SnowRunner",
		"en_us",
		"preload",
		"paks",
		"client",
		"initial.pak",
	];

	(0..TAIL.len())
		.map(|start| {
			TAIL[start..]
				.iter()
				.fold(dir.to_path_buf(), |path, part| path.join(part))
		})
		.find(|path| path.is_file())
}

/// Можно ли открыть файл архива на запись, не усекая его.
///
/// Проба открывает файл на запись с обычным совместным доступом. Если игра
/// (или другой процесс) держит `.pak` с запретом записи, открытие не удаётся
/// (`ERROR_SHARING_VIOLATION`). Это эвристика: окончательная атомарная замена
/// файла всё равно может не пройти, и тогда сработает ветка ошибки записи.
pub fn writable(path: &Path) -> bool {
	fs::OpenOptions::new().write(true).open(path).is_ok()
}

/// Ошибка работы с архивом.
#[derive(Debug, Error)]
pub enum ArchiveError {
	/// Ошибка zip-слоя.
	#[error("{0}")]
	Zip(ZipError),

	/// Операция прервана по запросу пользователя.
	#[error("операция отменена")]
	Cancelled,

	/// Ошибка файловой системы.
	#[error("ошибка файловой системы: {0}")]
	Io(#[from] io::Error),

	/// Каталога с распакованными файлами нет.
	#[error("каталог не найден: {0}")]
	DirNotFound(PathBuf),

	/// В каталоге нет файлов.
	#[error("в каталоге нет файлов: {0}")]
	EmptyDir(PathBuf),

	/// Архив не найден.
	#[error("архив не найден: {0}")]
	ArchiveNotFound(PathBuf),

	/// Архив изменился с момента распаковки.
	#[error("архив изменился с момента распаковки: {0}")]
	Changed(PathBuf),

	/// Отпечатка архива нет: запись запрещена до распаковки.
	#[error("нет отпечатка архива: {0}")]
	Unknown(PathBuf),

	/// Отпечаток не записан или не удалён.
	#[error("ошибка отпечатка {path}: {source}")]
	Fingerprint {
		/// Путь к файлу отпечатка.
		path: PathBuf,

		/// Ошибка ввода-вывода.
		#[source]
		source: io::Error,
	},
}

impl From<ZipError> for ArchiveError {
	/// Отмена отличается от ошибки zip: команда превращает её в `Ok(cancelled)`.
	fn from(error: ZipError) -> Self {
		match error {
			ZipError::Cancelled => Self::Cancelled,
			other => Self::Zip(other),
		}
	}
}

/// Отчёт о распаковке.
#[derive(Debug, Clone, Copy)]
pub struct UnpackReport {
	/// Сколько файлов извлечено.
	pub files: usize,

	/// Сколько байт записано.
	pub bytes: u64,

	/// Длительность операции.
	pub duration: Duration,
}

/// Отчёт об обновлении архива.
#[derive(Debug, Clone)]
pub struct UpdateResult {
	/// Отчёт zip-слоя.
	pub report: UpdateReport,

	/// Имена пересобранных записей.
	pub changed: Vec<String>,

	/// Имена добавленных записей.
	pub added: Vec<String>,
}

/// Одно изменение записи архива: имя как в central directory и новые байты.
///
/// Сценарий сохранения документов уже знает новые байты (они только что
/// записаны в `mainTemp`/`modsTemp`), поэтому обновление архива не обходит
/// каталог и не считает CRC всех файлов: сравнивать с записями архива нечего.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveChange {
	/// Имя записи в архиве, как в central directory.
	pub name: String,

	/// Новые байты файла.
	pub bytes: Vec<u8>,
}

/// Распаковывает из архива записи по списку.
///
/// `cancel` проверяется перед каждой записью: `true` прерывает распаковку
/// с [ArchiveError::Cancelled], уже записанные файлы остаются в `dest`.
pub fn unpack(
	archive_path: &Path,
	list: &UnpackList,
	dest: &Path,
	cancel: impl FnMut() -> bool,
	mut on_progress: impl FnMut(usize, usize),
) -> Result<UnpackReport, ArchiveError> {
	if !archive_path.is_file() {
		return Err(ArchiveError::ArchiveNotFound(archive_path.to_path_buf()));
	}

	let started = Instant::now();
	let archive = ZipArchive::open(archive_path)?;

	fs::create_dir_all(dest)?;

	let extracted = archive.extract_selected(
		|entry| list.matches(&entry.name),
		dest,
		cancel,
		&mut on_progress,
	)?;

	Ok(UnpackReport {
		files: extracted.files,
		bytes: extracted.bytes,
		duration: started.elapsed(),
	})
}

/// Результат чистой распаковки.
#[derive(Debug, Clone)]
pub struct FreshUnpack {
	/// Отчёт о распаковке.
	pub report: UnpackReport,

	/// Каталог, который не удалось удалить после подмены.
	pub leftover: Option<PathBuf>,
}

/// Распаковывает архив в пустой каталог, не смешивая файлы старой и новой версии.
///
/// Прежний каталог при `previous = Some` уходит в `previous`, иначе удаляется
/// после успешной подмены. Распаковка идёт в промежуточный каталог, поэтому
/// битый архив не уничтожает рабочие файлы. Ошибка удаления старого каталога
/// не блокирует операцию: путь возвращается в [FreshUnpack::leftover].
pub fn unpack_fresh(
	archive_path: &Path,
	list: &UnpackList,
	dest: &Path,
	previous: Option<&Path>,
	cancel: impl FnMut() -> bool,
	on_progress: impl FnMut(usize, usize),
) -> Result<FreshUnpack, ArchiveError> {
	remove_leftovers(dest);

	let staging = sibling(dest, "new");
	let trash = previous
		.map(Path::to_path_buf)
		.unwrap_or_else(|| sibling(dest, "old"));

	let report = match unpack(archive_path, list, &staging, cancel, on_progress) {
		Ok(report) => report,
		Err(error) => {
			let _ = fs::remove_dir_all(&staging);

			return Err(error);
		}
	};

	let leftover = replace_dir(dest, &staging, &trash, previous.is_some())?;

	Ok(FreshUnpack { report, leftover })
}

/// Распаковывает архив и запоминает его отпечаток.
pub fn unpack_and_remember(
	archive_path: &Path,
	list: &UnpackList,
	dest: &Path,
	previous: Option<&Path>,
	store: &Path,
	cancel: impl FnMut() -> bool,
	on_progress: impl FnMut(usize, usize),
) -> Result<FreshUnpack, ArchiveError> {
	let result = unpack_fresh(archive_path, list, dest, previous, cancel, on_progress)?;

	integrity::remember(archive_path, store)?;

	Ok(result)
}

/// Обновляет основной архив, если он не изменился с момента распаковки,
/// и запоминает отпечаток пересобранного файла.
pub fn update_checked(
	archive_path: &Path,
	dir: &Path,
	store: &Path,
	on_progress: impl FnMut(usize, usize),
) -> Result<UpdateResult, ArchiveError> {
	integrity::require_unchanged(archive_path, store)?;

	let result = update_from_dir(archive_path, dir, on_progress)?;

	integrity::remember(archive_path, store)?;

	Ok(result)
}

/// Обновляет архив только перечисленными записями, не обходя каталог.
///
/// Имена сопоставляются с central directory без учёта регистра и разделителя
/// `/`/`\`, как в [`update_from_dir`]: совпадение заменяет запись (с её точным
/// именем), дубли того же пути удаляются, отсутствующее имя добавляется в конец
/// в стиле разделителя архива. Пустой список ничего не пересобирает: если
/// изменений нет, вызывающий сценарий использует `update_from_dir`.
pub fn update_changed(
	archive_path: &Path,
	changes: &[ArchiveChange],
	on_progress: impl FnMut(usize, usize),
) -> Result<UpdateResult, ArchiveError> {
	if !archive_path.is_file() {
		return Err(ArchiveError::ArchiveNotFound(archive_path.to_path_buf()));
	}

	if changes.is_empty() {
		return empty_result(archive_path);
	}

	let delta = Phase::with("archive scan/CRC", || split_changes(archive_path, changes))?;

	rebuild(
		archive_path,
		ArchiveUpdate {
			changed: delta.changed,
			appended: delta.appended,
			removed: delta.removed,
		},
		on_progress,
	)
}

/// Вариант [`update_changed`] для основного архива: проверка отпечатка до
/// пересборки и обновление отпечатка после неё.
pub fn update_changed_checked(
	archive_path: &Path,
	changes: &[ArchiveChange],
	store: &Path,
	on_progress: impl FnMut(usize, usize),
) -> Result<UpdateResult, ArchiveError> {
	integrity::require_unchanged(archive_path, store)?;

	let result = update_changed(archive_path, changes, on_progress)?;

	integrity::remember(archive_path, store)?;

	Ok(result)
}

/// Подменяет каталог `dir` готовым каталогом `staging`.
///
/// Прежний каталог переименовывается в `trash` до подмены: при сбое второго
/// переименования он возвращается на место. С `keep_trash` прежний каталог
/// остаётся, иначе удаляется после успеха; ошибка удаления возвращается как
/// путь остатка и не блокирует операцию. `staging` при любой ошибке удаляется.
pub fn replace_dir(
	dir: &Path,
	staging: &Path,
	trash: &Path,
	keep_trash: bool,
) -> Result<Option<PathBuf>, ArchiveError> {
	let result = swap_dir(dir, staging, trash, keep_trash);

	if result.is_err() {
		let _ = fs::remove_dir_all(staging);
	}

	result
}

/// Переименования подмены каталога; очистку `staging` делает [replace_dir].
fn swap_dir(
	dir: &Path,
	staging: &Path,
	trash: &Path,
	keep_trash: bool,
) -> Result<Option<PathBuf>, ArchiveError> {
	let had_dir = dir.exists();

	if had_dir {
		if keep_trash {
			if let Some(parent) = trash.parent() {
				fs::create_dir_all(parent)?;
			}

			remove_dir_all_if_exists(trash)?;
		}

		fs::rename(dir, trash)?;
	}

	if let Err(source) = fs::rename(staging, dir) {
		if had_dir {
			let _ = fs::rename(trash, dir);
		}

		return Err(ArchiveError::Io(source));
	}

	if keep_trash {
		return Ok(None);
	}

	match fs::remove_dir_all(trash) {
		Ok(()) => Ok(None),
		Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
		Err(_) => Ok(Some(trash.to_path_buf())),
	}
}

/// Убирает остатки прошлых распаковок рядом с целевым каталогом.
fn remove_leftovers(dest: &Path) {
	let Some(parent) = dest.parent() else {
		return;
	};
	let Some(name) = dest.file_name().and_then(|name| name.to_str()) else {
		return;
	};
	let Ok(entries) = fs::read_dir(parent) else {
		return;
	};

	for entry in entries.flatten() {
		let Some(file_name) = entry.file_name().to_str().map(str::to_owned) else {
			continue;
		};

		if file_name.starts_with(&format!("{name}.new-"))
			|| file_name.starts_with(&format!("{name}.old-"))
		{
			let _ = fs::remove_dir_all(entry.path());
		}
	}
}

/// Путь промежуточного каталога рядом с целевым: `<dest>.<kind>-<pid>`.
fn sibling(dest: &Path, kind: &str) -> PathBuf {
	let mut name = dest.as_os_str().to_os_string();

	name.push(format!(".{kind}-{}", std::process::id()));

	PathBuf::from(name)
}

/// Удаляет каталог, если он существует.
fn remove_dir_all_if_exists(path: &Path) -> io::Result<()> {
	match fs::remove_dir_all(path) {
		Ok(()) => Ok(()),
		Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
		Err(source) => Err(source),
	}
}

/// Обновляет архив файлами из каталога.
///
/// Файлы, содержимое которых совпадает с записью архива (CRC32 и размер), не
/// пересобираются; дубли одного пути с разными разделителями удаляются, новые
/// файлы получают разделитель, преобладающий в архиве. Маркер `edited` не
/// добавляется: в 2.0.0 признак правки — обновлённый отпечаток архива.
pub fn update_from_dir(
	archive_path: &Path,
	dir: &Path,
	on_progress: impl FnMut(usize, usize),
) -> Result<UpdateResult, ArchiveError> {
	if !archive_path.is_file() {
		return Err(ArchiveError::ArchiveNotFound(archive_path.to_path_buf()));
	}

	if !dir.is_dir() {
		return Err(ArchiveError::DirNotFound(dir.to_path_buf()));
	}

	let files = Phase::with("archive collect files", || collect_files(dir))?;

	if files.is_empty() {
		return Err(ArchiveError::EmptyDir(dir.to_path_buf()));
	}

	let delta = Phase::with("archive scan/CRC", || {
		scan_dir_changes(archive_path, &files)
	})?;

	rebuild(
		archive_path,
		ArchiveUpdate {
			changed: delta.changed,
			appended: delta.appended,
			removed: delta.removed,
		},
		on_progress,
	)
}

/// Изменения для zip-слоя: заменяемые записи, новые записи и удаляемые дубли.
#[derive(Debug, Default)]
struct ArchiveDelta {
	/// Записи на замену: точное имя из central directory и новые байты.
	changed: Vec<(String, Vec<u8>)>,

	/// Новые записи в стиле разделителя архива.
	appended: Vec<(String, Vec<u8>)>,

	/// Дубли того же пути с другим разделителем: игра читает первый, лишний удаляется.
	removed: Vec<String>,
}

/// Разделяет изменения на существующие записи архива и новые.
///
/// Имена сравниваются без учёта регистра и разделителя: мод хранит записи как
/// `classes/engines/e.xml`, а документ адресуется именем `classes\engines\e.xml`.
/// Совпадение заменяет запись под её точным именем из central directory, а
/// оставшиеся дубли того же пути удаляются: игра читает первый, и без удаления
/// правка осталась бы только во второй записи.
fn split_changes(
	archive_path: &Path,
	changes: &[ArchiveChange],
) -> Result<ArchiveDelta, ArchiveError> {
	let archive = ZipArchive::open(archive_path)?;
	let index = entry_index(&archive);
	let separator = archive_separator(&archive);
	let mut delta = ArchiveDelta::default();

	for change in changes {
		match index.get(&entry_key(&change.name)) {
			Some(entries) => {
				let Some((entry, duplicates)) = resolve_entry(entries, &change.name, separator)
				else {
					continue;
				};

				delta
					.changed
					.push((entry.name.clone(), change.bytes.clone()));
				delta
					.removed
					.extend(duplicates.into_iter().map(|entry| entry.name.clone()));
			}
			None => delta
				.appended
				.push((entry_name(separator, &change.name), change.bytes.clone())),
		}
	}

	Ok(delta)
}

/// Сравнивает файлы каталога с записями архива по CRC32 и размеру.
fn scan_dir_changes(
	archive_path: &Path,
	files: &[(String, PathBuf)],
) -> Result<ArchiveDelta, ArchiveError> {
	let archive = ZipArchive::open(archive_path)?;
	let index = entry_index(&archive);
	let separator = archive_separator(&archive);
	let mut delta = ArchiveDelta::default();

	for (name, path) in files {
		match index.get(&entry_key(name)) {
			Some(entries) => {
				let Some((entry, duplicates)) = resolve_entry(entries, name, separator) else {
					continue;
				};

				// Дубли одного пути снимаются даже при совпадении содержимого:
				// так архив, испорченный прежней записью, очищается пересборкой.
				delta.removed.extend(
					duplicates
						.into_iter()
						.map(|duplicate| duplicate.name.clone()),
				);

				let (crc32, size) = file_crc32(path)?;

				if crc32 != entry.crc32 || size != entry.uncompressed_size {
					delta.changed.push((entry.name.clone(), fs::read(path)?));
				}
			}
			None => {
				let bytes = fs::read(path)?;

				delta.appended.push((entry_name(separator, name), bytes));
			}
		}
	}

	Ok(delta)
}

/// Ключ сравнения имён записей: без регистра и с `/` вместо `\`.
fn entry_key(name: &str) -> String {
	name.replace('\\', "/").to_lowercase()
}

/// Имя без вариантов разделителя: `\` → `/`, регистр сохраняется.
fn entry_identity(name: &str) -> String {
	name.replace('\\', "/")
}

/// Разделитель, которым пользуется архив: `/`, если он есть хотя бы в одной
/// записи, иначе `\` (так записан основной `initial.pak`).
fn archive_separator(archive: &ZipArchive) -> char {
	if archive
		.entries()
		.iter()
		.any(|entry| entry.name.contains('/'))
	{
		'/'
	} else {
		'\\'
	}
}

/// Имя записи в стиле архива: новые файлы мода получают `/`, игры — `\`.
fn entry_name(separator: char, name: &str) -> String {
	if separator == '/' {
		name.replace('\\', "/")
	} else {
		name.replace('/', "\\")
	}
}

/// Запись для замены и дубли того же пути с другим разделителем.
///
/// Точное имя (с регистром) предпочитается: у мода и игры регистр записи
/// совпадает с именем файла на диске. Если регистр не совпал, берётся первая
/// запись без удаления дублей — прежнее поведение, чтобы не угадывать.
fn resolve_entry<'a>(
	entries: &[&'a EntryMeta],
	name: &str,
	separator: char,
) -> Option<(&'a EntryMeta, Vec<&'a EntryMeta>)> {
	let wanted = entry_identity(name);
	let group: Vec<&EntryMeta> = entries
		.iter()
		.copied()
		.filter(|entry| entry_identity(&entry.name) == wanted)
		.collect();

	if group.is_empty() {
		return entries.first().map(|entry| (*entry, Vec::new()));
	}

	let kept = group
		.iter()
		.copied()
		.find(|entry| entry.name.contains(separator))
		.unwrap_or(group[0]);
	let duplicates = group
		.into_iter()
		.filter(|entry| !std::ptr::eq(*entry, kept))
		.collect();

	Some((kept, duplicates))
}

/// Индекс записей архива по нормализованному имени: все записи одного пути.
fn entry_index(archive: &ZipArchive) -> HashMap<String, Vec<&EntryMeta>> {
	let mut index: HashMap<String, Vec<&EntryMeta>> = HashMap::new();

	for entry in archive.entries() {
		if !entry.is_directory() {
			index.entry(entry_key(&entry.name)).or_default().push(entry);
		}
	}

	index
}

/// Отчёт об обновлении без изменений: архив не пересобирается.
fn empty_result(archive_path: &Path) -> Result<UpdateResult, ArchiveError> {
	let size = fs::metadata(archive_path)?.len();

	Ok(UpdateResult {
		report: UpdateReport {
			copied: 0,
			recompressed: 0,
			added: 0,
			size_before: size,
			size_after: size,
			duration: Duration::ZERO,
		},
		changed: Vec::new(),
		added: Vec::new(),
	})
}

/// Пересобирает архив по подготовленным изменениям и собирает имена для отчёта.
fn rebuild(
	archive_path: &Path,
	update: ArchiveUpdate,
	on_progress: impl FnMut(usize, usize),
) -> Result<UpdateResult, ArchiveError> {
	let changed_names = update
		.changed
		.iter()
		.map(|(name, _)| name.clone())
		.collect();
	let added_names = update
		.appended
		.iter()
		.map(|(name, _)| name.clone())
		.collect();
	let changed = update.changed.len() as u64;
	let added = update.appended.len() as u64;
	let report = Phase::with("zip rebuild", || {
		zip::update(archive_path, &update, on_progress)
	})?;

	perf::count("archive changes", changed);
	perf::count("archive appended", added);

	Ok(UpdateResult {
		report,
		changed: changed_names,
		added: added_names,
	})
}

/// Копирует файл в бэкап атомарной заменой, создавая каталоги.
pub fn backup_file(source: &Path, target: &Path) -> Result<u64, ArchiveError> {
	if !source.is_file() {
		return Err(ArchiveError::ArchiveNotFound(source.to_path_buf()));
	}

	copy_atomic(source, target).map_err(ArchiveError::Io)
}

/// Восстанавливает файл из бэкапа атомарной заменой.
pub fn restore_backup(backup: &Path, target: &Path) -> Result<u64, ArchiveError> {
	if !backup.is_file() {
		return Err(ArchiveError::ArchiveNotFound(backup.to_path_buf()));
	}

	copy_atomic(backup, target).map_err(ArchiveError::Io)
}

/// Копирует файл во временный рядом с целевым и переименовывает:
/// обрыв копирования не портит уже существующий файл.
fn copy_atomic(source: &Path, target: &Path) -> io::Result<u64> {
	if let Some(parent) = target.parent() {
		fs::create_dir_all(parent)?;
	}

	let mut temporary = target.as_os_str().to_os_string();

	temporary.push(".tmp");

	let temporary = PathBuf::from(temporary);
	let result = fs::copy(source, &temporary).and_then(|bytes| {
		fs::rename(&temporary, target)?;

		Ok(bytes)
	});

	if result.is_err() {
		let _ = fs::remove_file(&temporary);
	}

	result
}

/// Собирает файлы каталога рекурсивно: пары «имя записи в архиве» и «путь на диске».
fn collect_files(dir: &Path) -> io::Result<Vec<(String, PathBuf)>> {
	let mut files = Vec::new();
	collect_into(dir, dir, &mut files)?;
	files.sort_by(|left, right| left.0.cmp(&right.0));

	Ok(files)
}

/// Рекурсивный обход каталога.
fn collect_into(root: &Path, dir: &Path, files: &mut Vec<(String, PathBuf)>) -> io::Result<()> {
	for entry in fs::read_dir(dir)? {
		let entry = entry?;
		let path = entry.path();
		let metadata = entry.metadata()?;

		if metadata.is_dir() {
			collect_into(root, &path, files)?;
			continue;
		}

		if !metadata.is_file() {
			continue;
		}

		let relative = path.strip_prefix(root).map_err(io::Error::other)?;
		let name = relative
			.components()
			.map(|component| component.as_os_str().to_string_lossy().into_owned())
			.collect::<Vec<_>>()
			.join("\\");

		files.push((name, path));
	}

	Ok(())
}

/// Считает CRC32 и размер файла потоково.
fn file_crc32(path: &Path) -> io::Result<(u32, u64)> {
	let mut file = fs::File::open(path)?;
	let mut hasher = crc32fast::Hasher::new();
	let mut buffer = vec![0_u8; 64 * 1024];
	let mut size = 0_u64;

	loop {
		let read = file.read(&mut buffer)?;

		if read == 0 {
			break;
		}

		hasher.update(&buffer[..read]);
		size += read as u64;
	}

	Ok((hasher.finalize(), size))
}
