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
/// Имена сопоставляются с central directory без учёта регистра, как в
/// [`update_from_dir`]: совпадение заменяет запись (с её точным именем), а
/// отсутствующее имя добавляется в конец. Пустой список ничего не пересобирает:
/// если изменений нет, вызывающий сценарий использует `update_from_dir`.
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

	let (changed, appended) =
		Phase::with("archive scan/CRC", || split_changes(archive_path, changes))?;

	rebuild(
		archive_path,
		ArchiveUpdate { changed, appended },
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
/// Файлы, содержимое которых совпадает с записью архива (CRC32 и размер), не пересобираются.
/// Маркер `edited` не добавляется: в 2.0.0 признак правки — обновлённый отпечаток архива.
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

	let (changed, appended) = Phase::with("archive scan/CRC", || {
		scan_dir_changes(archive_path, &files)
	})?;

	rebuild(
		archive_path,
		ArchiveUpdate { changed, appended },
		on_progress,
	)
}

/// Пары «имя записи / новые байты» для zip-слоя: изменённые и добавленные.
type ArchivePairs = (Vec<(String, Vec<u8>)>, Vec<(String, Vec<u8>)>);

/// Разделяет изменения на существующие записи архива и новые.
///
/// Индекс — по имени без учёта регистра, как в [`update_from_dir`]; для
/// существующей записи берётся её точное имя из central directory, иначе
/// zip-слой не нашёл бы запись.
fn split_changes(
	archive_path: &Path,
	changes: &[ArchiveChange],
) -> Result<ArchivePairs, ArchiveError> {
	let archive = ZipArchive::open(archive_path)?;
	let index = entry_index(&archive);
	let mut changed = Vec::with_capacity(changes.len());
	let mut appended = Vec::new();

	for change in changes {
		match index.get(&change.name.to_lowercase()) {
			Some(entry) => changed.push((entry.name.clone(), change.bytes.clone())),
			None => appended.push((change.name.clone(), change.bytes.clone())),
		}
	}

	Ok((changed, appended))
}

/// Сравнивает файлы каталога с записями архива по CRC32 и размеру.
fn scan_dir_changes(
	archive_path: &Path,
	files: &[(String, PathBuf)],
) -> Result<ArchivePairs, ArchiveError> {
	let archive = ZipArchive::open(archive_path)?;
	let index = entry_index(&archive);
	let mut changed = Vec::new();
	let mut appended = Vec::new();

	for (name, path) in files {
		match index.get(&name.to_lowercase()) {
			Some(entry) => {
				let (crc32, size) = file_crc32(path)?;

				if crc32 != entry.crc32 || size != entry.uncompressed_size {
					changed.push((entry.name.clone(), fs::read(path)?));
				}
			}
			None => appended.push((name.clone(), fs::read(path)?)),
		}
	}

	Ok((changed, appended))
}

/// Индекс записей архива по имени без учёта регистра: побеждает первая запись.
fn entry_index(archive: &ZipArchive) -> HashMap<String, &EntryMeta> {
	let mut index = HashMap::new();

	for entry in archive.entries() {
		if !entry.is_directory() {
			index.entry(entry.name.to_lowercase()).or_insert(entry);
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
