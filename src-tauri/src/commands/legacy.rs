//! Команды импорта данных 1.4.0: поиск каталога и перенос.
//!
//! Поиск только читает: реестр открывается с `KEY_READ`, ничего не пишется.
//! Импорт меняет конфигурацию, списки, моды и бэкапы через `AppState` — они
//! кэшированы в памяти; архив не распаковывается и не пересобирается.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use sxmle_app::legacy::{self, LegacyKind, ScanRoot};
use tauri::{AppHandle, Manager};
use winreg::RegKey;
use winreg::enums::{
	HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
};

use crate::commands::operations::{OperationKind, ProgressThrottle, emit_progress};
use crate::error::{AppResult, CommandError};
use crate::state::AppState;

/// Результат сканирования.
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LegacyScanDto {
	/// Найденные каталоги 1.4.0.
	pub candidates: Vec<LegacyCandidateDto>,
}

/// Найденный каталог 1.4.0.
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LegacyCandidateDto {
	/// Каталог данных 1.4.0 (`resources\app\.vite\build`).
	pub path: String,

	/// Корень установки (`unins000.exe` рядом с `resources`).
	pub install_root: String,

	/// Откуда взят каталог.
	pub kind: LegacyKind,

	/// Язык интерфейса 1.4.0.
	pub lang: Option<String>,

	/// Путь к `initial.pak` из конфигурации 1.4.0.
	pub initial_path: Option<String>,

	/// Файл по `initial_path` существует.
	pub initial_path_exists: bool,

	/// Сколько записей в избранном.
	pub favorites: u32,

	/// Сколько изменённых файлов.
	pub edited: u32,

	/// Сколько модов.
	pub mods: u32,

	/// Есть `backups/initial.pak`.
	pub backup_initial: bool,

	/// Сколько датированных бэкапов.
	pub backup_dated: u32,

	/// Есть каталог `backups/previous_initial`.
	pub previous_initial: bool,
}

/// Отчёт импорта.
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LegacyReportDto {
	/// Настройки применены.
	pub config: bool,

	/// Сколько избранного добавлено.
	pub favorites: u32,

	/// Сколько изменённых добавлено.
	pub edited: u32,

	/// Сколько модов добавлено.
	pub mods: u32,

	/// Имена скопированных файлов бэкапа.
	pub backups: Vec<String>,

	/// Скопирован `previous_initial`.
	pub previous_initial: bool,

	/// Пропущенные пункты.
	pub skipped: Vec<LegacySkipDto>,

	/// Ошибки чтения и копирования.
	pub errors: Vec<LegacySkipDto>,

	/// Итоговый путь к архиву.
	pub initial_path: Option<String>,

	/// Файл по `initial_path` существует.
	pub initial_path_exists: bool,

	/// Импорт прерван пользователем: часть данных уже скопирована.
	pub cancelled: bool,
}

/// Пропущенный пункт или ошибка.
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LegacySkipDto {
	/// Пункт импорта.
	pub item: String,

	/// Причина пропуска или текст ошибки.
	pub reason: String,
}

impl LegacySkipDto {
	/// Пропущенный пункт с причиной.
	pub fn new(item: impl Into<String>, reason: impl Into<String>) -> Self {
		Self {
			item: item.into(),
			reason: reason.into(),
		}
	}
}

/// Найденные каталоги 1.4.0.
#[tauri::command]
#[specta::specta]
pub fn legacy_scan() -> LegacyScanDto {
	let roots = scan_roots();

	LegacyScanDto {
		candidates: legacy::scan(&roots)
			.into_iter()
			.map(candidate_dto)
			.collect(),
	}
}

/// Проверяет каталог, выбранный вручную; `null` — данных 1.4.0 нет.
#[tauri::command]
#[specta::specta]
pub fn legacy_probe(path: String) -> Option<LegacyCandidateDto> {
	legacy::probe(Path::new(&path)).map(candidate_dto)
}

/// Переносит данные 1.4.0; распаковка архива не выполняется.
///
/// Импорт — длительная операция: прогресс идёт по копируемым файлам, отмена
/// между файлами оставляет уже скопированное и возвращает `cancelled: true`.
#[tauri::command]
#[specta::specta]
pub async fn legacy_import(app: AppHandle, path: String) -> AppResult<LegacyReportDto> {
	let source = PathBuf::from(path);
	let guard = {
		let state = app.state::<AppState>();

		state.reject_if_ai()?;

		state
			.operation()
			.try_start(OperationKind::LegacyImport)
			.ok_or_else(|| CommandError::conflict("другая операция уже выполняется"))?
	};
	let cancel = app.state::<AppState>().operation().flag();
	let task_app = app.clone();

	// `State` нельзя унести в замыкание: состояние берётся из `AppHandle`.
	let result = tauri::async_runtime::spawn_blocking(move || {
		let state = task_app.state::<AppState>();
		let mut throttle = ProgressThrottle::new();
		let mut progress = |current: usize, total: usize, file: &str| {
			if throttle.should_emit(current, total) {
				emit_progress(
					&task_app,
					OperationKind::LegacyImport,
					current,
					total,
					Some(file),
				);
			}
		};

		import(&state, &source, &cancel, &mut progress)
	})
	.await
	.map_err(CommandError::internal)?;

	drop(guard);

	let report = result?;
	let state = app.state::<AppState>();

	// Импорт меняет настройки, моды и бэкапы: файлы игры и модов считаются
	// другими, ревизия растёт. Снимки действий относятся к прежним файлам игры;
	// при отмене файлы не менялись, поэтому снимки остаются.
	if !report.cancelled {
		state.clear_baselines()?;
	}

	state.bump_game_revision();

	Ok(report)
}

/// Шаги импорта: чтение, бэкапы, настройки, списки и моды.
fn import(
	state: &AppState,
	source: &Path,
	cancel: &AtomicBool,
	progress: &mut dyn FnMut(usize, usize, &str),
) -> AppResult<LegacyReportDto> {
	let paths = state.paths().clone();
	let source = std::fs::canonicalize(source).unwrap_or_else(|_| source.to_path_buf());

	// Импорт в самого себя не бывает осмысленным.
	if legacy::is_own_data(&source, &paths.data_root) {
		return Err(CommandError::invalid_argument(
			"каталог совпадает с данными 2.0.0",
		));
	}

	let data = legacy::read(&source)?;
	let mut report = LegacyReportDto::default();

	// Бэкапы: замок архива, чтобы не пересечься с `backup_archive`.
	{
		let _guard = state.archive().guard();
		let total = data.backups.len();

		for (index, (name, from)) in data.backups.iter().enumerate() {
			if cancel.load(Ordering::SeqCst) {
				report.cancelled = true;

				return Ok(report);
			}

			progress(index + 1, total, name.as_str());

			let target = paths.data(&format!("backups/{name}"));

			match legacy::copy_backup(from, &target) {
				Ok(true) => report.backups.push(name.clone()),
				Ok(false) => report
					.skipped
					.push(LegacySkipDto::new(name.as_str(), "уже есть")),
				Err(error) => report
					.errors
					.push(LegacySkipDto::new(name.as_str(), error.to_string())),
			}
		}
	}

	if let Some(previous) = &data.previous_initial {
		let target = paths.backup_initial_data();

		if target.exists() {
			report
				.skipped
				.push(LegacySkipDto::new("previous_initial", "уже есть"));
		} else {
			let _guard = state.archive().guard();

			match legacy::copy_dir_with(
				previous,
				&target,
				|| cancel.load(Ordering::SeqCst),
				|current, total, path| progress(current, total, &path.to_string_lossy()),
			) {
				Ok((_, true)) => {
					report.cancelled = true;
					report.previous_initial = target.is_dir();

					return Ok(report);
				}
				Ok(_) => report.previous_initial = true,
				Err(error) => report
					.errors
					.push(LegacySkipDto::new("previous_initial", error.to_string())),
			}
		}
	}

	// Настройки: применяются, только если 2.0.0 ещё не настроена.
	let archive_exists = data
		.config
		.initial_path
		.as_deref()
		.map(|value| Path::new(value).is_file())
		.unwrap_or(false);
	let current = state.config();
	let next = legacy::apply_config(&current, &data.config, archive_exists);

	report.config = next != current;

	let actual = if report.config {
		state.save_config(next)?
	} else {
		current
	};

	report.initial_path = actual.initial_path.clone();
	report.initial_path_exists = report
		.initial_path
		.as_deref()
		.map(|value| Path::new(value).is_file())
		.unwrap_or(false);

	// Списки и моды — через состояние: они кэшированы в памяти.
	if !data.favorites.is_empty() || !data.edited.is_empty() {
		let merged = state
			.library()
			.merge_legacy(&data.favorites, &data.edited)?;

		report.favorites = merged.favorites as u32;
		report.edited = merged.edited as u32;
	}

	if !data.mods.is_empty() {
		let (added, skipped) = state.mods().merge(data.mods)?;

		report.mods = added as u32;
		report.skipped.extend(
			skipped
				.into_iter()
				.map(|name| LegacySkipDto::new(name, "некорректное имя мода")),
		);
	}

	report.errors.extend(
		data.errors
			.into_iter()
			.map(|message| LegacySkipDto::new("чтение", message)),
	);

	Ok(report)
}

/// DTO кандидата для webview.
fn candidate_dto(candidate: legacy::LegacyCandidate) -> LegacyCandidateDto {
	LegacyCandidateDto {
		path: shown(candidate.path),
		install_root: shown(candidate.install_root),
		kind: candidate.kind,
		lang: candidate.lang,
		initial_path: candidate.initial_path,
		initial_path_exists: candidate.initial_path_exists,
		favorites: candidate.favorites as u32,
		edited: candidate.edited as u32,
		mods: candidate.mods as u32,
		backup_initial: candidate.backup_initial,
		backup_dated: candidate.backup_dated as u32,
		previous_initial: candidate.previous_initial,
	}
}

/// Путь для показа: без префикса канонизации `\\?\` Windows.
///
/// Каталоги 1.4.0 канонизируются при поиске; путь нужен только для чтения
/// и для отчёта, поэтому показывается в привычном виде.
fn shown(value: PathBuf) -> String {
	let text = value.to_string_lossy().into_owned();

	if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
		format!(r"\\{rest}")
	} else {
		text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
	}
}

/// Корни автопоиска 1.4.0 в порядке приоритета.
fn scan_roots() -> Vec<ScanRoot> {
	let mut roots: Vec<ScanRoot> = Vec::new();

	if let Ok(exe) = std::env::current_exe() {
		let dir = exe.parent().unwrap_or(&exe).to_path_buf();

		roots.push(ScanRoot {
			path: dir.clone(),
			kind: LegacyKind::Portable,
			nested: false,
		});

		if let Some(parent) = dir.parent() {
			roots.push(ScanRoot {
				path: parent.to_path_buf(),
				kind: LegacyKind::Portable,
				nested: false,
			});
		}
	}

	for (variable, nested) in [
		("ProgramFiles", true),
		("ProgramFiles(x86)", true),
		("LOCALAPPDATA", true),
	] {
		let Ok(base) = std::env::var(variable) else {
			continue;
		};
		let path = if variable == "LOCALAPPDATA" {
			PathBuf::from(base).join("Programs")
		} else {
			PathBuf::from(base)
		};

		roots.push(ScanRoot {
			path,
			kind: LegacyKind::Installed,
			nested,
		});
	}

	for path in installed_locations() {
		roots.push(ScanRoot {
			path,
			kind: LegacyKind::Installed,
			nested: false,
		});
	}

	roots
}

/// Ключ реестра с установленными программами.
const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

/// `InstallLocation` установленного «SnowRunner XML Editor» из реестра.
///
/// Только чтение: `KEY_READ`, без `CreateKey`/`SetValue`. Ошибки доступа
/// и отсутствующие ключи пропускаются.
fn installed_locations() -> Vec<PathBuf> {
	let mut result = Vec::new();

	for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
		for flags in [KEY_READ | KEY_WOW64_32KEY, KEY_READ | KEY_WOW64_64KEY] {
			let Ok(root) = RegKey::predef(hive).open_subkey_with_flags(UNINSTALL, flags) else {
				continue;
			};

			for name in root.enum_keys().flatten() {
				let Ok(key) = root.open_subkey_with_flags(&name, KEY_READ) else {
					continue;
				};
				let display: String = key.get_value("DisplayName").unwrap_or_default();

				if !is_editor_name(&display) {
					continue;
				}

				let version: String = key.get_value("DisplayVersion").unwrap_or_default();

				if !is_old_version(&display, &version) {
					continue;
				}

				let Ok(location) = key.get_value::<String, _>("InstallLocation") else {
					continue;
				};

				// Установщик 2.0.0 пишет путь в кавычках.
				let location = location.trim().trim_matches('"').trim();

				if !location.is_empty() {
					result.push(PathBuf::from(location));
				}
			}
		}
	}

	result
}

/// Имя программы в реестре без учёта пробелов и регистра.
///
/// 1.4.0 пишет `SnowRunnerXMLEditor 1.4.0` — без пробелов в имени,
/// ранние установщики — `SnowRunner XML Editor`.
fn is_editor_name(display: &str) -> bool {
	let normalized: String = display
		.chars()
		.filter(|symbol| !symbol.is_whitespace())
		.collect();

	normalized.to_lowercase().contains("snowrunnerxmleditor")
}

/// Запись старой версии: у 1.4.0 `DisplayVersion` = `1.4.0`, у 2.0.0 — `2.0.0`.
///
/// Без версии запись считается старой: каталог всё равно подтверждается данными.
fn is_old_version(display: &str, version: &str) -> bool {
	let value = if version.trim().is_empty() {
		display.rsplit(' ').next().unwrap_or_default()
	} else {
		version.trim()
	};

	!value.starts_with("2.")
}

#[cfg(test)]
mod tests {
	use std::path::PathBuf;

	use super::{is_editor_name, is_old_version, shown};

	#[test]
	fn имя_1_4_0_без_пробелов_распознаётся() {
		assert!(is_editor_name("SnowRunnerXMLEditor 1.4.0"));
		assert!(is_editor_name("SnowRunner XML Editor"));
		assert!(is_editor_name("snowrunnerxmleditor"));
		assert!(!is_editor_name("SnowRunner"));
		assert!(!is_editor_name(""));
	}

	#[test]
	fn версия_2_0_0_не_старая() {
		assert!(is_old_version("SnowRunnerXMLEditor 1.4.0", "1.4.0"));
		assert!(is_old_version("SnowRunner XML Editor", "1.2.0"));
		assert!(!is_old_version("SnowRunnerXMLEditor", "2.0.0"));
	}

	#[test]
	fn без_версии_запись_считается_старой() {
		assert!(is_old_version("SnowRunnerXMLEditor 1.4.0", ""));
		assert!(is_old_version("SnowRunnerXMLEditor", ""));
	}

	#[test]
	fn путь_показывается_без_префикса_канонизации() {
		assert_eq!(
			shown(PathBuf::from(
				r"\\?\C:\Program Files (x86)\SnowRunnerXMLEditor"
			)),
			r"C:\Program Files (x86)\SnowRunnerXMLEditor"
		);
		assert_eq!(
			shown(PathBuf::from(r"\\?\UNC\server\share")),
			r"\\server\share"
		);
		assert_eq!(shown(PathBuf::from(r"D:\Portable")), r"D:\Portable");
	}
}
