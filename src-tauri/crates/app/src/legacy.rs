//! Перенос данных 1.4.0: поиск каталога, чтение старых json и копирование.
//!
//! 1.4.0 — Electron-приложение: данные лежат внутри установки
//! (`resources/app/jsons`, `backups`), а списки завёрнуты в `{version, data}`.
//! Модуль ищет каталог, терпимо читает файлы, переносит настройки и бэкапы,
//! не трогая уже настроенную 2.0.0.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::config::{Config, LANGUAGES};
use crate::lists::EditedFile;
use crate::mods::ModEntry;

/// Откуда взят каталог 1.4.0.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LegacyKind {
	/// Установленная версия.
	Installed,

	/// Портативная версия.
	Portable,

	/// Каталог выбран вручную.
	#[default]
	Manual,
}

/// Найденный каталог 1.4.0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyCandidate {
	/// Каталог данных 1.4.0 (`resources\app\.vite\build` у установленной 1.4.0).
	pub path: PathBuf,

	/// Корень установки (`unins000.exe` рядом с `resources`).
	pub install_root: PathBuf,

	/// Откуда взят каталог; `probe` всегда отдаёт `Manual`.
	pub kind: LegacyKind,

	/// Язык интерфейса 1.4.0.
	pub lang: Option<String>,

	/// Путь к `initial.pak` из конфигурации 1.4.0.
	pub initial_path: Option<String>,

	/// Файл по `initial_path` существует.
	pub initial_path_exists: bool,

	/// Сколько записей в избранном.
	pub favorites: usize,

	/// Сколько изменённых файлов.
	pub edited: usize,

	/// Сколько модов.
	pub mods: usize,

	/// Есть `backups/initial.pak`.
	pub backup_initial: bool,

	/// Сколько датированных бэкапов `initial_<суффикс>.pak`.
	pub backup_dated: usize,

	/// Есть каталог `backups/previous_initial`.
	pub previous_initial: bool,
}

/// Настройки 1.4.0, прочитанные частично.
///
/// Поля — `Option`, чтобы отличить «поле есть» от «поля нет»: старые версии
/// 1.4.0 писали не все переключатели.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyConfig {
	/// Язык интерфейса.
	#[serde(default)]
	pub lang: Option<String>,

	/// Путь к `initial.pak`.
	#[serde(default)]
	pub initial_path: Option<String>,

	/// Проверять обновления.
	#[serde(default)]
	pub check_updates: Option<bool>,

	/// Использовать моды.
	#[serde(default)]
	pub use_mods: Option<bool>,

	/// Расширенный режим.
	#[serde(default)]
	pub advanced_mode: Option<bool>,
}

/// Прочитанные данные 1.4.0.
#[derive(Debug, Clone)]
pub struct LegacyData {
	/// Настройки программы.
	pub config: LegacyConfig,

	/// Избранные файлы.
	pub favorites: Vec<String>,

	/// Изменённые файлы.
	pub edited: Vec<EditedFile>,

	/// Моды.
	pub mods: Vec<ModEntry>,

	/// `(имя файла, источник)`: `initial.pak` и `initial_<суффикс>.pak`.
	pub backups: Vec<(String, PathBuf)>,

	/// Каталог `backups/previous_initial`.
	pub previous_initial: Option<PathBuf>,

	/// Ошибки чтения отдельных файлов: импорт продолжается.
	pub errors: Vec<String>,
}

/// Место, где ищется установка 1.4.0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanRoot {
	/// Каталог поиска.
	pub path: PathBuf,

	/// Вид кандидата, найденного здесь.
	pub kind: LegacyKind,

	/// Проверять подкаталоги первого уровня.
	pub nested: bool,
}

/// Ошибка импорта данных 1.4.0.
#[derive(Debug, thiserror::Error)]
pub enum LegacyError {
	/// Каталог не прочитан или файл не скопирован.
	#[error("ошибка файловой системы {path}: {source}")]
	Io {
		/// Путь.
		path: PathBuf,

		/// Ошибка ввода-вывода.
		#[source]
		source: io::Error,
	},

	/// Файл 1.4.0 не разобран.
	#[error("некорректный файл 1.4.0 {path}: {source}")]
	Format {
		/// Путь.
		path: PathBuf,

		/// Ошибка разбора json.
		#[source]
		source: serde_json::Error,
	},

	/// Выбранный каталог — не данные 1.4.0.
	#[error("данные 1.4.0 не найдены: {0}")]
	NotFound(PathBuf),
}

/// Проверяет каталог и читает его данные; `kind` всегда `Manual`.
///
/// `None` — каталог не похож на данные 1.4.0.
pub fn probe(path: &Path) -> Option<LegacyCandidate> {
	let (app, install) = locate(path)?;
	let app = canonical(app);
	let install = canonical(install);
	let jsons = app.join("jsons");
	let config = read_config(&jsons.join("config.json")).unwrap_or_default();
	let backups = read_backups(&app.join("backups"));
	let initial_path_exists = config
		.initial_path
		.as_deref()
		.map(|value| Path::new(value).is_file())
		.unwrap_or(false);
	let previous_initial = app.join("backups").join("previous_initial").is_dir();

	Some(LegacyCandidate {
		path: app,
		install_root: install,
		kind: LegacyKind::Manual,
		lang: config.lang,
		initial_path: config.initial_path,
		initial_path_exists,
		favorites: list_len::<String>(&jsons.join("favorites.json")),
		edited: list_len::<EditedFile>(&jsons.join("edited.json")),
		mods: list_len::<ModEntry>(&jsons.join("mods.json")),
		backup_initial: backups
			.iter()
			.any(|(name, _)| name.eq_ignore_ascii_case("initial.pak")),
		backup_dated: backups
			.iter()
			.filter(|(name, _)| !name.eq_ignore_ascii_case("initial.pak"))
			.count(),
		previous_initial,
	})
}

/// Кандидаты среди корней; один каталог возвращается один раз.
///
/// Ошибки чтения каталогов игнорируются: скан никогда не возвращает ошибку.
pub fn scan(roots: &[ScanRoot]) -> Vec<LegacyCandidate> {
	let mut result = Vec::new();
	let mut seen: Vec<String> = Vec::new();

	for root in roots {
		let mut dirs = vec![root.path.clone()];

		if root.nested
			&& let Ok(entries) = fs::read_dir(&root.path)
		{
			let mut children: Vec<PathBuf> = entries
				.flatten()
				.map(|entry| entry.path())
				.filter(|path| path.is_dir())
				.collect();

			children.sort();

			dirs.extend(children);
		}

		for dir in dirs {
			let Some(mut candidate) = probe(&dir) else {
				continue;
			};

			candidate.kind = root.kind;

			// Windows не различает регистр: сравнение по каноническому пути в нижнем регистре.
			let key = candidate.path.to_string_lossy().to_lowercase();

			if seen.contains(&key) {
				continue;
			}

			seen.push(key);
			result.push(candidate);
		}
	}

	result
}

/// Читает данные 1.4.0; ошибка разбора отдельного файла попадает в `errors`.
pub fn read(path: &Path) -> Result<LegacyData, LegacyError> {
	let (app, _install) = locate(path).ok_or_else(|| LegacyError::NotFound(path.to_path_buf()))?;
	let app = canonical(app);
	let jsons = app.join("jsons");
	let mut errors = Vec::new();

	let config = match read_config(&jsons.join("config.json")) {
		Ok(config) => config,
		Err(error) => {
			errors.push(error.to_string());

			LegacyConfig::default()
		}
	};

	let favorites = list_or_default::<String>(&jsons.join("favorites.json"), &mut errors);
	let edited = list_or_default::<EditedFile>(&jsons.join("edited.json"), &mut errors);
	let mods = list_or_default::<ModEntry>(&jsons.join("mods.json"), &mut errors);
	let backups = read_backups(&app.join("backups"));
	let previous = app.join("backups").join("previous_initial");
	let previous_initial = previous.is_dir().then_some(previous);

	Ok(LegacyData {
		config,
		favorites,
		edited,
		mods,
		backups,
		previous_initial,
		errors,
	})
}

/// Переносит настройки 1.4.0 в конфигурацию 2.0.0.
///
/// Если у 2.0.0 уже задан `initialPath`, конфигурация не меняется совсем:
/// настроенная программа сохраняет свои настройки.
pub fn apply_config(current: &Config, legacy: &LegacyConfig, archive_exists: bool) -> Config {
	if current.initial_path.is_some() {
		return current.clone();
	}

	let mut next = current.clone();

	if let Some(lang) = &legacy.lang {
		let lang = lang.trim().to_ascii_uppercase();

		if LANGUAGES.contains(&lang.as_str()) {
			next.lang = lang;
		}
	}

	if let Some(path) = &legacy.initial_path
		&& archive_exists
	{
		next.initial_path = Some(path.clone());
	}

	if let Some(value) = legacy.check_updates {
		next.check_updates = value;
	}

	if let Some(value) = legacy.use_mods {
		next.use_mods = value;
	}

	if let Some(value) = legacy.advanced_mode {
		next.advanced_mode = value;
	}

	// Пользователь, закрывший «Что нового» в 1.4.0, должен увидеть изменения 2.0.0.
	next.open_whats_new = true;

	next
}

/// Копирует файл, не перезаписывая существующий. `true` — файл скопирован.
///
/// Копия идёт в `<target>.part` и переименовывается: оборванная копия не
/// выглядит готовой. Ошибка удаляет `.part`.
pub fn copy_backup(source: &Path, target: &Path) -> Result<bool, LegacyError> {
	if target.exists() {
		return Ok(false);
	}

	if let Some(parent) = target.parent() {
		fs::create_dir_all(parent).map_err(|source| LegacyError::Io {
			path: parent.to_path_buf(),
			source,
		})?;
	}

	let part = part_path(target);
	let copied = fs::copy(source, &part);

	if let Err(error) = copied {
		let _ = fs::remove_file(&part);

		return Err(LegacyError::Io {
			path: source.to_path_buf(),
			source: error,
		});
	}

	fs::rename(&part, target).map_err(|source| {
		let _ = fs::remove_file(&part);

		LegacyError::Io {
			path: target.to_path_buf(),
			source,
		}
	})?;

	Ok(true)
}

/// Копирует каталог `previous_initial` рекурсивно; возвращает число файлов.
///
/// Ошибка на одном файле не прерывает остальные: копируем всё, что можем,
/// и возвращаем первую ошибку — каталог остаётся неполным, о чём сообщает отчёт.
pub fn copy_dir(source: &Path, target: &Path) -> Result<usize, LegacyError> {
	copy_dir_with(source, target, || false, |_, _, _| {}).map(|(copied, _)| copied)
}

/// Копирует каталог с прогрессом и отменой.
///
/// `cancel` проверяется перед каждым файлом: `true` прекращает копирование,
/// уже скопированные файлы остаются. Возвращает число скопированных файлов и
/// признак отмены. Ошибка на одном файле не прерывает остальные (как у
/// [copy_dir]); `progress` вызывается после каждого скопированного файла.
pub fn copy_dir_with(
	source: &Path,
	target: &Path,
	mut cancel: impl FnMut() -> bool,
	mut progress: impl FnMut(usize, usize, &Path),
) -> Result<(usize, bool), LegacyError> {
	fs::create_dir_all(target).map_err(|source| LegacyError::Io {
		path: target.to_path_buf(),
		source,
	})?;

	let total = count_files(source);
	let mut copied = 0_usize;
	let mut first_error = None;
	let mut cancelled = false;

	copy_dir_into(
		source,
		target,
		&mut copied,
		&mut first_error,
		&mut cancel,
		&mut progress,
		total,
		&mut cancelled,
	);

	match first_error {
		Some(error) => Err(error),
		None => Ok((copied, cancelled)),
	}
}

/// Число файлов каталога рекурсивно; ошибки чтения пропускаются.
fn count_files(dir: &Path) -> usize {
	let mut total = 0_usize;
	let Ok(entries) = fs::read_dir(dir) else {
		return 0;
	};

	for entry in entries.flatten() {
		let path = entry.path();

		if path.is_dir() {
			total += count_files(&path);
		} else if path.is_file() {
			total += 1;
		}
	}

	total
}

/// Импорт в самого себя: каталог данных 2.0.0 совпадает с 1.4.0 или лежит внутри.
///
/// Канонизация — best-effort: каталог данных может ещё не существовать (первый
/// запуск), поэтому проверяются и исходные, и канонические пути.
pub fn is_own_data(source: &Path, data_root: &Path) -> bool {
	let inside =
		|source: &Path, data_root: &Path| data_root == source || data_root.starts_with(source);
	let canonical_source = canonical(source.to_path_buf());
	let canonical_root = canonical(data_root.to_path_buf());

	inside(source, data_root) || inside(&canonical_source, &canonical_root)
}

/// Каталог данных 1.4.0 и корень установки.
///
/// Кандидат — каталог установки, `resources\app`, `.vite\build` или сам каталог
/// данных. Каталог с `jsons\config.json` принимается сразу, остальные —
/// по `jsons`, `mainTemp` или `backups`.
fn locate(path: &Path) -> Option<(PathBuf, PathBuf)> {
	let dirs = data_dirs(path);

	for dir in &dirs {
		if dir.join("jsons").join("config.json").is_file() {
			return Some((dir.clone(), install_root(path)));
		}
	}

	let data = dirs.into_iter().find(|dir| confirmed(dir))?;

	Some((data, install_root(path)))
}

/// Каталоги данных 1.4.0 внутри кандидата, в порядке проверки.
///
/// Сборка 1.4.0 (electron-forge + vite) держит `jsons`, `backups` и `mainTemp`
/// рядом с main-скриптом в `resources\app\.vite\build`; ранние сборки — прямо
/// в `resources\app`, портативные — рядом с exe в выбранном каталоге.
fn data_dirs(path: &Path) -> Vec<PathBuf> {
	let mut dirs = Vec::new();
	let app = if is_named(path, "app") {
		path.to_path_buf()
	} else {
		path.join("resources").join("app")
	};

	push_dir(&mut dirs, path.to_path_buf());
	push_dir(&mut dirs, path.join(".vite").join("build"));
	push_dir(&mut dirs, app.join(".vite").join("build"));
	push_dir(&mut dirs, app);

	// Выбран сам каталог `jsons`.
	if is_named(path, "jsons")
		&& let Some(parent) = path.parent()
	{
		push_dir(&mut dirs, parent.to_path_buf());
	}

	dirs
}

/// Добавляет каталог-кандидат, если его ещё нет.
fn push_dir(dirs: &mut Vec<PathBuf>, dir: PathBuf) {
	if !dirs.contains(&dir) {
		dirs.push(dir);
	}
}

/// Корень установки: каталог над `resources` с подкаталогом `app`, иначе сам
/// кандидат.
fn install_root(path: &Path) -> PathBuf {
	for ancestor in path.ancestors() {
		if is_named(ancestor, "resources") && ancestor.join("app").is_dir() {
			return ancestor
				.parent()
				.map_or_else(|| path.to_path_buf(), Path::to_path_buf);
		}
	}

	path.to_path_buf()
}

/// Подтверждает каталог данных: есть `jsons\config.json` или каталог данных.
fn confirmed(app: &Path) -> bool {
	app.join("jsons").join("config.json").is_file()
		|| app.join("jsons").is_dir()
		|| app.join("mainTemp").is_dir()
		|| app.join("backups").is_dir()
}

/// Совпадает ли имя последнего элемента пути (без учёта регистра).
fn is_named(path: &Path, expected: &str) -> bool {
	path.file_name()
		.and_then(|name| name.to_str())
		.is_some_and(|name| name.eq_ignore_ascii_case(expected))
}

/// Канонический путь; при ошибке — исходный.
fn canonical(path: PathBuf) -> PathBuf {
	match fs::canonicalize(&path) {
		Ok(resolved) => resolved,
		Err(_) => path,
	}
}

/// Читает конфигурацию 1.4.0; отсутствующий файл — пустая конфигурация.
fn read_config(path: &Path) -> Result<LegacyConfig, LegacyError> {
	match fs::read(path) {
		Ok(bytes) => serde_json::from_slice(&bytes).map_err(|source| LegacyError::Format {
			path: path.to_path_buf(),
			source,
		}),
		Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(LegacyConfig::default()),
		Err(source) => Err(LegacyError::Io {
			path: path.to_path_buf(),
			source,
		}),
	}
}

/// Читает список 1.4.0: обёртку `{version, data}` или голый массив.
fn read_legacy_list<T: DeserializeOwned>(path: &Path) -> Result<Option<Vec<T>>, LegacyError> {
	let bytes = match fs::read(path) {
		Ok(bytes) => bytes,
		Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
		Err(source) => {
			return Err(LegacyError::Io {
				path: path.to_path_buf(),
				source,
			});
		}
	};

	let value: serde_json::Value =
		serde_json::from_slice(&bytes).map_err(|source| LegacyError::Format {
			path: path.to_path_buf(),
			source,
		})?;
	let data = match value {
		serde_json::Value::Object(mut map) => {
			map.remove("data").unwrap_or(serde_json::Value::Object(map))
		}
		other => other,
	};

	serde_json::from_value(data)
		.map(Some)
		.map_err(|source| LegacyError::Format {
			path: path.to_path_buf(),
			source,
		})
}

/// Длина списка для карточки кандидата; ошибки и отсутствие файла — ноль.
fn list_len<T: DeserializeOwned>(path: &Path) -> usize {
	read_legacy_list::<T>(path)
		.ok()
		.flatten()
		.map_or(0, |items| items.len())
}

/// Список для импорта; ошибка чтения попадает в `errors`, импорт продолжается.
fn list_or_default<T: DeserializeOwned>(path: &Path, errors: &mut Vec<String>) -> Vec<T> {
	match read_legacy_list(path) {
		Ok(items) => items.unwrap_or_default(),
		Err(error) => {
			errors.push(error.to_string());

			Vec::new()
		}
	}
}

/// Бэкапы 1.4.0: `initial.pak` и `initial_<суффикс>.pak`; имена отсортированы.
fn read_backups(directory: &Path) -> Vec<(String, PathBuf)> {
	let Ok(entries) = fs::read_dir(directory) else {
		return Vec::new();
	};

	let mut result: Vec<(String, PathBuf)> = Vec::new();

	for entry in entries.flatten() {
		let path = entry.path();

		if !path.is_file() {
			continue;
		}

		let Some(name) = path
			.file_name()
			.and_then(|name| name.to_str())
			.map(str::to_owned)
		else {
			continue;
		};
		let lower = name.to_lowercase();
		let backup = lower == "initial.pak"
			|| lower
				.strip_prefix("initial_")
				.is_some_and(|suffix| suffix.len() > ".pak".len() && suffix.ends_with(".pak"));

		if backup {
			result.push((name, path));
		}
	}

	result.sort_by(|left, right| left.0.cmp(&right.0));

	result
}

/// Путь незавершённой копии: `<target>.part`.
fn part_path(target: &Path) -> PathBuf {
	let mut name = target
		.file_name()
		.map(|name| name.to_os_string())
		.unwrap_or_default();

	name.push(".part");

	target.with_file_name(name)
}

/// Копирует содержимое каталога, продолжая после ошибки.
#[allow(clippy::too_many_arguments)]
fn copy_dir_into(
	source: &Path,
	target: &Path,
	copied: &mut usize,
	first_error: &mut Option<LegacyError>,
	cancel: &mut dyn FnMut() -> bool,
	progress: &mut dyn FnMut(usize, usize, &Path),
	total: usize,
	cancelled: &mut bool,
) {
	if cancel() {
		*cancelled = true;

		return;
	}

	let entries = match fs::read_dir(source) {
		Ok(entries) => entries,
		Err(source_error) => {
			remember(
				first_error,
				LegacyError::Io {
					path: source.to_path_buf(),
					source: source_error,
				},
			);

			return;
		}
	};

	for entry in entries.flatten() {
		if *cancelled || cancel() {
			*cancelled = true;

			return;
		}

		let path = entry.path();
		let destination = target.join(entry.file_name());

		if path.is_dir() {
			if let Err(source_error) = fs::create_dir_all(&destination) {
				remember(
					first_error,
					LegacyError::Io {
						path: destination.clone(),
						source: source_error,
					},
				);

				continue;
			}

			copy_dir_into(
				&path,
				&destination,
				copied,
				first_error,
				cancel,
				progress,
				total,
				cancelled,
			);

			if *cancelled {
				return;
			}

			continue;
		}

		if destination.exists() {
			continue;
		}

		match fs::copy(&path, &destination) {
			Ok(_) => {
				*copied += 1;
				progress(*copied, total, &path);
			}
			Err(source_error) => remember(
				first_error,
				LegacyError::Io {
					path: destination,
					source: source_error,
				},
			),
		}
	}
}

/// Запоминает первую ошибку обхода.
fn remember(first_error: &mut Option<LegacyError>, error: LegacyError) {
	if first_error.is_none() {
		*first_error = Some(error);
	}
}

#[cfg(test)]
mod tests;
