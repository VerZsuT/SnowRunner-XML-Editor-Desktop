//! Модификации: список `mods.json`, имена каталогов и распаковка `.pak`.
//!
//! Мод распаковывается в `modsTemp/<имя>` по списку `unpack-mod-list.lst`
//! (`classes`, `texts`, `ui`): распакованные файлы читаются и правятся как
//! файлы игры, а `.pak` пересобирается командой обновления архива.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;
use thiserror::Error;

use crate::archive::{self, ArchiveError, UnpackList};

/// Модификация.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModEntry {
	/// Имя `.pak` файла.
	pub file_name: String,

	/// Название: имя каталога с распакованными файлами.
	pub name: String,

	/// Название мода для интерфейса из `modio.json` рядом с `.pak`.
	///
	/// У большинства модов файл называется `pc.pak`, поэтому имя файла ничего
	/// не говорит пользователю: подпись берётся из метаданных mod.io, а `name`
	/// остаётся техническим именем каталога `modsTemp`.
	#[serde(default)]
	pub title: Option<String>,

	/// Путь к `.pak` файлу.
	pub path: String,

	/// Размер `.pak` при последней распаковке.
	#[serde(default)]
	pub size: f64,

	/// CRC32 central directory `.pak` при последней распаковке.
	///
	/// `None` у старых `mods.json`: первая синхронизация пересоберёт мод один раз
	/// и запишет CRC, дальше сравнение идёт без распаковки.
	#[serde(default)]
	pub crc32: Option<u32>,
}

impl ModEntry {
	/// Идентификатор мода на mod.io: имя каталога `.modio/mods/<id>`.
	///
	/// Игра ссылается на файл чужого мода как `<файл>/<id>`, поэтому по
	/// идентификатору нужно найти каталог `modsTemp` с распакованными файлами.
	/// `None` — `.pak` лежит вне стандартного каталога mod.io (или имя каталога
	/// не числовое): такую ссылку сопоставить не с чем.
	pub fn resource_id(&self) -> Option<&str> {
		modio_id(Path::new(&self.path))
	}
}

/// Идентификатор мода на mod.io для `.pak` из `.modio/mods/<id>`.
///
/// Числовое имя каталога-родителя принимается только внутри стандартного
/// каталога mod.io: `mods` и `.modio` сравниваются без учёта регистра.
/// `None` — `.pak` лежит в произвольном числовом каталоге или имя не числовое.
fn modio_id(pak: &Path) -> Option<&str> {
	let id_dir = pak.parent()?;
	let id = id_dir.file_name()?.to_str()?;

	if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
		return None;
	}

	let mods_dir = id_dir.parent()?;
	let root_dir = mods_dir.parent()?;
	let mods = mods_dir.file_name()?.to_str()?;
	let root = root_dir.file_name()?.to_str()?;

	(mods.eq_ignore_ascii_case("mods") && root.eq_ignore_ascii_case(".modio")).then_some(id)
}

/// Найденный `.pak` модификации, ещё не добавленный в программу.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModCandidate {
	/// Название мода: имя `.pak` без расширения.
	pub name: String,

	/// Название мода для интерфейса из `modio.json`; `None` — файла нет.
	#[serde(default)]
	pub title: Option<String>,

	/// Путь к `.pak` файлу.
	pub path: String,
}

/// Ошибка работы с модами.
#[derive(Debug, Error)]
pub enum ModsError {
	/// Ошибка архива.
	#[error(transparent)]
	Archive(#[from] ArchiveError),

	/// Файл не прочитан или каталог не создан.
	#[error("ошибка файловой системы {path}: {source}")]
	Io {
		/// Путь.
		path: PathBuf,
		/// Ошибка ввода-вывода.
		#[source]
		source: io::Error,
	},

	/// Мод не содержит файлов игры.
	#[error("мод не содержит каталога classes: {0}")]
	NoClasses(PathBuf),

	/// Имя каталога мода некорректно: оно должно быть одним компонентом пути.
	#[error("некорректное имя мода: {0}")]
	InvalidName(String),

	/// Список модов не сериализован.
	#[error("ошибка сериализации списка модов: {0}")]
	Serialize(#[from] serde_json::Error),
}

/// Список модов `mods.json`.
#[derive(Debug)]
pub struct Mods {
	/// Установленные моды.
	entries: Vec<ModEntry>,
	/// Путь к списку.
	path: PathBuf,
}

impl Mods {
	/// Читает список; отсутствующий или битый файл даёт пустой список.
	pub fn load(path: impl Into<PathBuf>) -> Self {
		let path = path.into();
		let mut entries: Vec<ModEntry> = fs::read(&path)
			.ok()
			.and_then(|source| serde_json::from_slice(&source).ok())
			.unwrap_or_default();

		// mods.json можно изменить вручную: имя становится каталогом на диске.
		entries.retain(|entry| is_valid_name(&entry.name));

		// У записей прежних версий названия нет: подпись читается из modio.json
		// при загрузке, чтобы список не показывал `pc.pak` до синхронизации.
		for entry in &mut entries {
			if entry.title.is_none() {
				entry.title = read_title(Path::new(&entry.path));
			}
		}

		Self { entries, path }
	}

	/// Установленные моды.
	pub fn entries(&self) -> &[ModEntry] {
		&self.entries
	}

	/// Добавляет мод или обновляет запись с тем же именем.
	pub fn store(&mut self, entry: ModEntry) -> Result<(), ModsError> {
		if !is_valid_name(&entry.name) {
			return Err(ModsError::InvalidName(entry.name));
		}

		match self.entries.iter_mut().find(|item| item.name == entry.name) {
			Some(current) => *current = entry,
			None => self.entries.push(entry),
		}

		self.save()
	}

	/// Убирает мод из списка; распакованные файлы остаются на диске.
	pub fn remove(&mut self, name: &str) -> Result<bool, ModsError> {
		let Some(index) = self.entries.iter().position(|item| item.name == name) else {
			return Ok(false);
		};

		self.entries.remove(index);
		self.save()?;

		Ok(true)
	}

	/// Заменяет записи целиком и сохраняет список.
	pub fn set(&mut self, entries: Vec<ModEntry>) -> Result<(), ModsError> {
		if let Some(entry) = entries.iter().find(|entry| !is_valid_name(&entry.name)) {
			return Err(ModsError::InvalidName(entry.name.clone()));
		}

		self.entries = entries;
		self.save()
	}

	/// Убирает записи, чьи `.pak` файлы больше не существуют.
	pub fn retain_existing(&mut self) -> Result<(), ModsError> {
		let before = self.entries.len();

		self.entries
			.retain(|entry| Path::new(&entry.path).is_file());

		if self.entries.len() == before {
			return Ok(());
		}

		self.save()
	}

	/// Добавляет записи, которых нет по имени. Возвращает число добавленных.
	///
	/// Существующие записи и `size` не меняются; невалидное имя пропускается
	/// и возвращается в `skipped`.
	pub fn merge(&mut self, entries: Vec<ModEntry>) -> Result<(usize, Vec<String>), ModsError> {
		let mut added = 0_usize;
		let mut skipped = Vec::new();

		for entry in entries {
			if !is_valid_name(&entry.name) {
				skipped.push(entry.name);

				continue;
			}

			if self.entries.iter().any(|item| item.name == entry.name) {
				continue;
			}

			self.entries.push(entry);
			added += 1;
		}

		if added > 0 {
			self.save()?;
		}

		Ok((added, skipped))
	}

	/// Записывает список.
	fn save(&self) -> Result<(), ModsError> {
		let bytes = serde_json::to_vec_pretty(&self.entries)?;

		if let Some(parent) = self.path.parent() {
			fs::create_dir_all(parent).map_err(|source| ModsError::Io {
				path: parent.to_path_buf(),
				source,
			})?;
		}

		sxmle_storage::fs::write_atomic(&self.path, &bytes).map_err(|source| ModsError::Io {
			path: self.path.clone(),
			source,
		})
	}
}

/// Распаковывает `.pak` мода в `target/<name>`, заменяя прежние файлы.
///
/// Распаковка идёт в промежуточный каталог, а готовый результат подменяет
/// прежний одной операцией переименования: битый `.pak` не уничтожает
/// рабочий мод, а обрыв операции не оставляет половину файлов.
pub fn unpack(pak: &Path, target: &Path, name: &str) -> Result<f64, ModsError> {
	if !is_valid_name(name) {
		return Err(ModsError::InvalidName(name.to_owned()));
	}

	let dir = target.join(name);
	let staging = target.join(format!(".{name}.unpack"));
	let previous = target.join(format!(".{name}.old"));

	// Остатки прошлой неудачной распаковки или подмены.
	remove_dir(&staging)?;
	remove_dir(&previous)?;

	let extracted = archive::unpack(pak, &UnpackList::mods(), &staging, || false, |_, _| {});

	if let Err(error) = extracted {
		let _ = fs::remove_dir_all(&staging);

		return Err(error.into());
	}

	if !staging.join("classes").is_dir() {
		let _ = fs::remove_dir_all(&staging);

		return Err(ModsError::NoClasses(pak.to_path_buf()));
	}

	// Размер читается до подмены: ошибка метаданных не должна менять мод.
	let size = fs::metadata(pak)
		.map(|meta| meta.len() as f64)
		.map_err(|source| {
			let _ = fs::remove_dir_all(&staging);

			ModsError::Io {
				path: pak.to_path_buf(),
				source,
			}
		})?;

	archive::replace_dir(&dir, &staging, &previous, false).map_err(|error| match error {
		ArchiveError::Io(source) => ModsError::Io {
			path: dir.clone(),
			source,
		},
		other => ModsError::Archive(other),
	})?;

	Ok(size)
}

/// Синхронизирует распакованные моды; false из cancel прерывает цикл.
///
/// Мод пересобирается, если каталога нет, CRC или размер `.pak` изменились,
/// либо CRC ещё не записан. Ошибка чтения `.pak` оставляет запись как есть:
/// повреждённый мод не должен ломать запуск. Отмена обрабатывается между
/// модами: уже синхронизированные остаются, остальные не трогаются.
pub fn sync(
	entries: &[ModEntry],
	target: &Path,
	mut cancel: impl FnMut() -> bool,
	mut progress: impl FnMut(usize, usize, &str),
) -> (Vec<ModEntry>, bool) {
	let total = entries.len();
	let mut result = Vec::with_capacity(total);

	for (index, entry) in entries.iter().enumerate() {
		if cancel() {
			result.extend(entries[index..].iter().cloned());

			return (result, true);
		}

		result.push(sync_entry(entry, target));
		progress(index + 1, total, &entry.name);
	}

	(result, false)
}

/// Приводит одну запись в соответствие с `.pak` на диске.
fn sync_entry(entry: &ModEntry, target: &Path) -> ModEntry {
	let pak = Path::new(&entry.path);
	let unpacked = target.join(&entry.name);
	let mut current = entry.clone();

	// Название могло появиться в modio.json после добавления мода.
	if let Some(title) = read_title(pak) {
		current.title = Some(title);
	}

	let Ok(metadata) = fs::metadata(pak) else {
		return current;
	};

	if !metadata.is_file() {
		return current;
	}

	let size = metadata.len() as f64;
	let Some(crc32) = archive_crc(pak) else {
		return current;
	};

	if unpacked.is_dir() && entry.size == size && entry.crc32 == Some(crc32) {
		return current;
	}

	match unpack(pak, target, &entry.name) {
		Ok(size) => ModEntry {
			size,
			crc32: Some(crc32),
			..current
		},
		Err(_) => current,
	}
}

/// CRC32 central directory `.pak`; ошибка чтения — `None`.
pub fn archive_crc(pak: &Path) -> Option<u32> {
	let entries = sxmle_storage::zip::read_entries(pak).ok()?;

	Some(crate::integrity::central_crc(&entries))
}

/// Максимальный размер превью: защита от подмены файла.
const MAX_PREVIEW_BYTES: u64 = 4 * 1024 * 1024;

/// Читает PNG-превью мода из `ui/textures`.
///
/// `root` — каталог распакованных модов (`modsTemp`), `mod_name` — имя
/// каталога мода, `texture` — значение `UiIcon328x458` из XML (имя файла без
/// пути; расширение `.png` отбрасывается, если передано). Файл ищется по
/// `file_stem` без учёта регистра: регистр в XML может не совпадать с именем
/// на диске. `None` — картинки нет, имя некорректно, расширение не `.png`
/// или файл больше [MAX_PREVIEW_BYTES]. Ошибка чтения существующего каталога
/// или файла — [ModsError::Io].
pub fn preview(root: &Path, mod_name: &str, texture: &str) -> Result<Option<Vec<u8>>, ModsError> {
	if !is_valid_name(mod_name) {
		return Ok(None);
	}

	let Some(stem) = texture_stem(texture) else {
		return Ok(None);
	};
	let dir = root.join(mod_name).join("ui").join("textures");

	let entries = match fs::read_dir(&dir) {
		Ok(entries) => entries,
		Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
		Err(source) => {
			return Err(ModsError::Io { path: dir, source });
		}
	};

	for entry in entries {
		let entry = entry.map_err(|source| ModsError::Io {
			path: dir.clone(),
			source,
		})?;
		let path = entry.path();

		if !is_png_stem(&path, &stem) {
			continue;
		}

		let metadata = fs::metadata(&path).map_err(|source| ModsError::Io {
			path: path.clone(),
			source,
		})?;

		if !metadata.is_file() || metadata.len() > MAX_PREVIEW_BYTES {
			return Ok(None);
		}

		let bytes = fs::read(&path).map_err(|source| ModsError::Io {
			path: path.clone(),
			source,
		})?;

		return Ok(Some(bytes));
	}

	Ok(None)
}

/// Имя файла совпадает с искомым и имеет расширение `.png`.
fn is_png_stem(path: &Path, stem: &str) -> bool {
	path.extension()
		.and_then(|extension| extension.to_str())
		.is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
		&& path
			.file_stem()
			.and_then(|name| name.to_str())
			.is_some_and(|name| name.eq_ignore_ascii_case(stem))
}

/// Имя текстуры без расширения `.png`; None — некорректное имя.
///
/// Разрешается только один компонент пути: значения с `/`, `\`, `:` и `\0`
/// отбрасываются, как и `.` и `..`: превью не должно выходить за `ui/textures`.
fn texture_stem(texture: &str) -> Option<String> {
	if texture.is_empty()
		|| texture == "."
		|| texture == ".."
		|| texture.contains(['/', '\\', ':', '\0'])
	{
		return None;
	}

	let stem = match texture.len().checked_sub(4) {
		Some(index)
			if texture
				.get(index..)
				.is_some_and(|tail| tail.eq_ignore_ascii_case(".png")) =>
		{
			&texture[..index]
		}
		_ => texture,
	};

	if stem.is_empty() {
		return None;
	}

	Some(stem.to_owned())
}

/// Удаляет каталог, если он существует.
fn remove_dir(path: &Path) -> Result<(), ModsError> {
	if !path.exists() {
		return Ok(());
	}

	fs::remove_dir_all(path).map_err(|source| ModsError::Io {
		path: path.to_path_buf(),
		source,
	})
}

/// Ищет моды в стандартном каталоге SnowRunner (`.modio/mods`).
///
/// Каталог документов может быть перенаправлен в OneDrive, поэтому
/// проверяются оба варианта. Ошибки чтения пропускаются: список не обязателен.
pub fn find_candidates() -> Vec<ModCandidate> {
	let mut result = Vec::new();

	for dir in standard_dirs() {
		merge_candidates(&mut result, find_candidates_in(&dir));
	}

	sort_candidates(&mut result);
	result
}

/// Название мода из `modio.json` рядом с `.pak`.
///
/// mod.io складывает мод в `<id>/modio.json` и `<id>/pc.pak`: поле `name` —
/// название мода, `name_id` — запасной вариант, если `name` пуст. Нет файла,
/// битый JSON или пустое имя — `None`: подпись строит интерфейс.
pub fn read_title(pak: &Path) -> Option<String> {
	let dir = pak.parent()?;
	let source = fs::read(dir.join("modio.json")).ok()?;
	let value: serde_json::Value = serde_json::from_slice(&source).ok()?;

	for key in ["name", "name_id"] {
		let title = value
			.get(key)
			.and_then(serde_json::Value::as_str)
			.map(str::trim)
			.filter(|title| !title.is_empty());

		if let Some(title) = title {
			return Some(title.to_owned());
		}
	}

	None
}

/// Имя каталога мода для добавляемого `.pak`.
///
/// Запись с тем же путём сохраняет прежнее имя: повторное добавление файла
/// обновляет мод, а не создаёт второй каталог. Новое имя — название из
/// `modio.json`, иначе имя файла; `pc.pak` из каталога mod.io получает номер
/// вместо бесполезного `pc`. Занятое имя получает суффикс `-2`, `-3`, …;
/// занятыми считаются и записи списка, и существующие каталоги `dirs`.
pub fn entry_name(
	pak: &Path,
	title: Option<&str>,
	existing: &[ModEntry],
	dirs: &[String],
) -> String {
	let path = pak.to_string_lossy();

	if let Some(entry) = existing
		.iter()
		.find(|entry| entry.path.eq_ignore_ascii_case(&path))
	{
		return entry.name.clone();
	}

	let stem = pak
		.file_stem()
		.and_then(|stem| stem.to_str())
		.unwrap_or_default();
	let base = match title.map(str::trim).filter(|title| !title.is_empty()) {
		Some(title) => title,
		None => fallback_stem(pak, stem),
	};
	let base = sanitize_name(base);
	let mut name = base.clone();
	let mut counter = 1_usize;

	while is_taken_name(&name, existing, dirs) {
		counter += 1;
		name = format!("{base}-{counter}");
	}

	name
}

/// Имя каталога занято записью списка или каталогом модов (без учёта регистра).
fn is_taken_name(name: &str, existing: &[ModEntry], dirs: &[String]) -> bool {
	existing
		.iter()
		.any(|entry| entry.name.eq_ignore_ascii_case(name))
		|| dirs.iter().any(|dir| dir.eq_ignore_ascii_case(name))
}

/// Имена каталогов внутри `dir` по алфавиту; нет каталога — пустой список.
pub fn dir_names(dir: &Path) -> Vec<String> {
	let Ok(entries) = fs::read_dir(dir) else {
		return Vec::new();
	};

	let mut names: Vec<String> = entries
		.flatten()
		.filter(|entry| entry.path().is_dir())
		.map(|entry| entry.file_name().to_string_lossy().into_owned())
		.collect();

	names.sort();

	names
}

/// Имя файла без названия мода: `pc.pak` заменяется номером каталога mod.io.
fn fallback_stem<'a>(pak: &'a Path, stem: &'a str) -> &'a str {
	if !stem.eq_ignore_ascii_case("pc") {
		return stem;
	}

	modio_id(pak).unwrap_or(stem)
}

/// Порядок найденных модов: по названию для интерфейса, затем по пути.
///
/// Без названия список сортировался бы по имени `.pak`, а у большинства
/// модов это `pc` — порядок ничего не говорил бы пользователю.
fn sort_candidates(candidates: &mut [ModCandidate]) {
	candidates.sort_by_key(|candidate| {
		let title = candidate.title.as_deref().unwrap_or(&candidate.name);

		(title.to_lowercase(), candidate.path.to_lowercase())
	});
}

/// `.pak` моды в каталоге и его непосредственных подкаталогах.
pub fn find_candidates_in(dir: &Path) -> Vec<ModCandidate> {
	let mut result = Vec::new();
	let Ok(entries) = fs::read_dir(dir) else {
		return result;
	};

	for entry in entries.flatten() {
		let path = entry.path();

		if path.is_file() {
			push_candidate(&mut result, &path);
			continue;
		}

		if !path.is_dir() {
			continue;
		}

		let Ok(inner) = fs::read_dir(&path) else {
			continue;
		};

		for entry in inner.flatten() {
			let path = entry.path();

			if path.is_file() {
				push_candidate(&mut result, &path);
			}
		}
	}

	sort_candidates(&mut result);
	result
}

/// Стандартные каталоги установленных модов.
fn standard_dirs() -> Vec<PathBuf> {
	let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) else {
		return Vec::new();
	};
	let home = PathBuf::from(home);
	let mut result = Vec::new();

	for documents in [
		home.join("Documents"),
		home.join("OneDrive").join("Documents"),
	] {
		for games in ["My Games", "my games", "MyGames", "mygames"] {
			result.push(
				documents
					.join(games)
					.join("SnowRunner/base/Mods/.modio/mods"),
			);
		}
	}

	result
}

/// Добавляет `.pak` в список, если он ещё не добавлен.
fn push_candidate(result: &mut Vec<ModCandidate>, path: &Path) {
	if !path
		.extension()
		.and_then(|extension| extension.to_str())
		.is_some_and(|extension| extension.eq_ignore_ascii_case("pak"))
	{
		return;
	}

	let Some(name) = path
		.file_stem()
		.and_then(|stem| stem.to_str())
		.filter(|name| !name.is_empty())
	else {
		return;
	};
	let path = path.to_string_lossy().into_owned();

	if result
		.iter()
		.any(|item| item.path.eq_ignore_ascii_case(&path))
	{
		return;
	}

	result.push(ModCandidate {
		title: read_title(Path::new(&path)),
		name: name.to_owned(),
		path,
	});
}

/// Переносит найденные моды без повторов.
fn merge_candidates(target: &mut Vec<ModCandidate>, source: Vec<ModCandidate>) {
	for candidate in source {
		if target
			.iter()
			.any(|item| item.path.eq_ignore_ascii_case(&candidate.path))
		{
			continue;
		}

		target.push(candidate);
	}
}

/// Имя каталога мода: один безопасный компонент пути.
fn is_valid_name(name: &str) -> bool {
	!name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':', '\0'])
}

/// Готовит название файла к использованию в файловой системе.
///
/// Повторяет правило программы: пробелы заменяются дефисом, запрещённые
/// символы удаляются, точки схлопываются, имя обрезается до 80 символов.
pub fn sanitize_name(name: &str) -> String {
	let mut processed = String::with_capacity(name.len());
	let mut last_dot = false;

	for character in name.trim().chars() {
		match character {
			' ' => {
				processed.push('-');
				last_dot = false;
			}
			character if "!\"#$%&'*+/:<=>?@\\`{|}".contains(character) => {}
			'.' => {
				if !last_dot {
					processed.push('.');
				}

				last_dot = true;
			}
			character => {
				processed.push(character);
				last_dot = false;
			}
		}
	}

	let trimmed = processed
		.trim_matches(|character| character == '.' || character == '-')
		.to_lowercase();
	let name: String = trimmed.chars().take(80).collect();

	if name.is_empty() {
		return "mod".to_owned();
	}

	// Windows считает зарезервированным и имя с расширением: CON.pak, LPT1.dir.
	let base = name.split('.').next().unwrap_or(&name);

	if matches!(
		base,
		"con"
			| "prn"
			| "aux"
			| "nul"
			| "com1"
			| "com2"
			| "com3"
			| "com4"
			| "com5"
			| "com6"
			| "com7"
			| "com8"
			| "com9"
			| "lpt1"
			| "lpt2"
			| "lpt3"
			| "lpt4"
			| "lpt5"
			| "lpt6"
			| "lpt7"
			| "lpt8"
			| "lpt9"
	) {
		return format!("_{name}");
	}

	name
}

#[cfg(test)]
mod tests;
