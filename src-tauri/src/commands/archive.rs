//! Команды работы с архивами игры.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Instant;

use crate::commands::operations::{OperationKind, ProgressThrottle, emit_progress};
use crate::error::{AppResult, CommandError};
use crate::save_progress::refresh_mod_entries;
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use specta::Type;
use sxmle_app::archive::{self, UnpackList};
use sxmle_app::backups::{self, Backup};
use sxmle_app::integrity::{self, ArchiveState};
use tauri::{AppHandle, State};
use tauri_specta::Event;

/// Отчёт о распаковке.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UnpackResultDto {
	/// Сколько файлов извлечено.
	pub files: u32,

	/// Сколько байт записано.
	pub bytes: f64,

	/// Длительность операции в миллисекундах.
	pub duration_ms: u32,

	/// Каталог, который не удалось удалить после подмены.
	pub leftover: Option<String>,

	/// Операция прервана пользователем: архив и распаковка не менялись.
	pub cancelled: bool,
}

/// Отчёт о повторной распаковке архива.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RefreshResultDto {
	/// Сколько файлов извлечено.
	pub files: u32,

	/// Сколько байт записано.
	pub bytes: f64,

	/// Длительность операции в миллисекундах.
	pub duration_ms: u32,

	/// Прежняя распаковка сохранена в `backups/previous_initial`.
	pub previous_initial: bool,

	/// Каталог, который не удалось удалить после подмены.
	pub leftover: Option<String>,

	/// Операция прервана пользователем: архив не менялся.
	pub cancelled: bool,
}

/// Состояние архива относительно сохранённого отпечатка.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveStatusDto {
	/// Путь к выбранному архиву.
	pub path: Option<String>,

	/// Состояние отпечатка.
	pub state: ArchiveState,

	/// Прежняя распаковка сохранена в `backups/previous_initial`.
	pub previous_initial: bool,

	/// Сколько файлов отмечено изменёнными.
	pub edited_count: u32,

	/// В архиве есть маркер `edited`.
	pub marker_present: bool,

	/// Архив можно открыть на запись (игра не держит файл).
	pub writable: bool,

	/// Процесс SnowRunner запущен: архив недоступен для записи.
	pub game_running: bool,
}

/// Состояние архива изменилось.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveStatusChanged {
	/// Новое состояние.
	pub state: ArchiveState,
}

/// Отчёт об обновлении архива.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateResultDto {
	/// Пересобранные записи.
	pub changed: Vec<String>,

	/// Добавленные записи.
	pub added: Vec<String>,

	/// Размер архива до обновления.
	pub size_before: f64,

	/// Размер архива после обновления.
	pub size_after: f64,

	/// Длительность операции в миллисекундах.
	pub duration_ms: u32,
}

/// Копия архива в каталоге `backups`.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BackupDto {
	/// Имя файла копии.
	pub name: String,

	/// Размер в байтах.
	pub size: f64,

	/// Время изменения в миллисекундах UNIX.
	pub modified_ms: f64,

	/// Датированная копия; `false` — `initial.pak`.
	pub dated: bool,
}

/// Итог восстановления копии: архив уже заменён и перечитан.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RestoreResultDto {
	/// Имя восстановленной копии.
	pub name: String,

	/// Сколько файлов распаковано.
	pub files: u32,

	/// Сколько байт записано.
	pub bytes: f64,

	/// Длительность операции в миллисекундах.
	pub duration_ms: u32,
}

/// Ищет `initial.pak` в выбранном каталоге игры; `null` — архив не найден.
#[tauri::command]
#[specta::specta]
pub fn find_initial(folder: String) -> AppResult<Option<String>> {
	Ok(archive::find_initial(Path::new(&folder)).map(|path| path.to_string_lossy().into_owned()))
}

/// Распаковывает файлы игры из архива в каталог данных приложения.
///
/// Прежняя распаковка удаляется: новый `mainTemp` не смешивается со старым.
/// Отмена между файлами возвращает `Ok` с `cancelled: true`: `mainTemp`,
/// `previous_initial` и отпечаток остаются прежними.
#[tauri::command]
#[specta::specta]
pub async fn unpack_initial(
	app: AppHandle,
	state: State<'_, AppState>,
	archive_path: String,
) -> AppResult<UnpackResultDto> {
	state.reject_if_ai()?;

	let archive_path = PathBuf::from(archive_path);
	let dest = state.paths().main_temp();
	let store = state.paths().archive_fingerprint();
	let guard = start(&state, OperationKind::Unpack)?;
	let started = Instant::now();
	let cancel = state.operation().flag();
	let archive = state.archive_arc();
	let progress_app = app.clone();

	let outcome = tauri::async_runtime::spawn_blocking(move || {
		let _guard = archive.guard();
		let mut throttle = ProgressThrottle::new();
		let mut progress = |current: usize, total: usize| {
			if throttle.should_emit(current, total) {
				emit_progress(&progress_app, OperationKind::Unpack, current, total, None);
			}
		};

		archive::unpack_and_remember(
			&archive_path,
			&UnpackList::main(),
			&dest,
			None,
			&store,
			|| cancel.load(Ordering::SeqCst),
			&mut progress,
		)
	})
	.await
	.map_err(CommandError::internal)?;

	let duration_ms = millis(started.elapsed());

	match outcome {
		Ok(result) => {
			clear_documents(&state);
			// Файлы игры другие: ревизия растёт, переводы и индекс имён перестроятся.
			state.bump_game_revision();
			emit_state(&app, ArchiveState::Ok);
			// Снимки действий относятся к прежней версии файлов игры.
			state.clear_baselines()?;

			Ok(UnpackResultDto {
				files: result.report.files as u32,
				bytes: result.report.bytes as f64,
				duration_ms,
				leftover: result.leftover.as_deref().map(lossy),
				cancelled: false,
			})
		}
		Err(archive::ArchiveError::Cancelled) => Ok(UnpackResultDto {
			files: 0,
			bytes: 0.0,
			duration_ms,
			leftover: None,
			cancelled: true,
		}),
		Err(error) => {
			drop(guard);

			Err(CommandError::from(error))
		}
	}
}

/// Перечитывает архив игры, сохраняя прежнюю распаковку в `previous_initial`.
#[tauri::command]
#[specta::specta]
pub async fn refresh_archive(
	app: AppHandle,
	state: State<'_, AppState>,
) -> AppResult<RefreshResultDto> {
	state.reject_if_ai()?;

	let Some(archive_path) = state.config().initial_path else {
		return Err(CommandError::invalid_argument("архив не выбран"));
	};
	let archive_path = PathBuf::from(archive_path);
	let dest = state.paths().main_temp();
	let previous = state.paths().backup_initial_data();
	let store = state.paths().archive_fingerprint();
	let source = previous.clone();
	let guard = start(&state, OperationKind::Refresh)?;
	let started = Instant::now();
	let cancel = state.operation().flag();
	let archive = state.archive_arc();
	let progress_app = app.clone();

	let outcome = tauri::async_runtime::spawn_blocking(move || {
		let _guard = archive.guard();
		let mut throttle = ProgressThrottle::new();
		let mut progress = |current: usize, total: usize| {
			if throttle.should_emit(current, total) {
				emit_progress(&progress_app, OperationKind::Refresh, current, total, None);
			}
		};

		archive::unpack_and_remember(
			&archive_path,
			&UnpackList::main(),
			&dest,
			Some(&previous),
			&store,
			|| cancel.load(Ordering::SeqCst),
			&mut progress,
		)
	})
	.await
	.map_err(CommandError::internal)?;

	let duration_ms = millis(started.elapsed());

	match outcome {
		Ok(result) => {
			clear_documents(&state);
			// Файлы игры другие: ревизия растёт, переводы и индекс имён перестроятся.
			state.bump_game_revision();
			emit_state(&app, ArchiveState::Ok);
			// Снимки действий относятся к прежней версии файлов игры.
			state.clear_baselines()?;

			Ok(RefreshResultDto {
				files: result.report.files as u32,
				bytes: result.report.bytes as f64,
				duration_ms,
				previous_initial: source.is_dir(),
				leftover: result.leftover.as_deref().map(lossy),
				cancelled: false,
			})
		}
		Err(archive::ArchiveError::Cancelled) => Ok(RefreshResultDto {
			files: 0,
			bytes: 0.0,
			duration_ms,
			previous_initial: source.is_dir(),
			leftover: None,
			cancelled: true,
		}),
		Err(error) => {
			drop(guard);

			Err(CommandError::from(error))
		}
	}
}

/// Состояние архива относительно отпечатка.
#[tauri::command]
#[specta::specta]
pub async fn archive_status(state: State<'_, AppState>) -> AppResult<ArchiveStatusDto> {
	let config = state.config();
	let paths = state.paths().clone();
	let edited_count = state.library().edited().len() as u32;
	let path = config.initial_path.clone().map(PathBuf::from);
	let shown = config.initial_path;
	let archive = state.archive_arc();

	let status = tauri::async_runtime::spawn_blocking(move || {
		let _guard = archive.guard();
		let status = integrity::check(path.as_deref(), &paths.archive_fingerprint());
		let writable = path
			.as_deref()
			.filter(|file| file.is_file())
			.is_some_and(archive::writable);
		let game_running = sxmle_app::game::running();

		(
			status,
			paths.backup_initial_data().is_dir(),
			writable,
			game_running,
		)
	})
	.await
	.map_err(CommandError::internal)?;

	Ok(ArchiveStatusDto {
		path: shown,
		state: status.0.state,
		previous_initial: status.1,
		edited_count,
		marker_present: status.0.marker_present,
		writable: status.2,
		game_running: status.3,
	})
}

/// Обновляет архив файлами из каталога данных.
///
/// `mod_name` задаёт мод: его файлы берутся из `modsTemp/<мод>`.
/// Основной архив пересобирается только при совпадении отпечатка.
/// Пересборка не прерывается: отмена возможна только до её начала.
#[tauri::command]
#[specta::specta]
pub async fn update_archive(
	app: AppHandle,
	state: State<'_, AppState>,
	archive_path: String,
	mod_name: Option<String>,
) -> AppResult<UpdateResultDto> {
	state.reject_if_ai()?;

	let archive_path = PathBuf::from(archive_path);
	let store = state.paths().archive_fingerprint();
	let main = state.config().initial_path.map(PathBuf::from);
	let checked = mod_name.is_none();
	// Пересобранный `.pak` мода нужно отразить в `mods.json`: путь уходит в
	// поток, а обновление записи идёт после успешной пересборки.
	let refresh_path = (!checked).then(|| archive_path.clone());
	let dir = match mod_name {
		Some(name) => {
			if name.is_empty()
				|| name == "."
				|| name == ".."
				|| name.contains(['/', '\\', ':', '\0'])
			{
				return Err(CommandError::invalid_argument(format!(
					"некорректное имя мода: {name}"
				)));
			}

			state.paths().mods_temp().join(name)
		}
		None => state.paths().main_temp(),
	};

	// Архив, занятый игрой, не пересобирается: сообщаем до начала работы.
	if archive_path.is_file() && !archive::writable(&archive_path) {
		return Err(CommandError::archive_locked(
			"SnowRunner запущен — закройте игру: архив недоступен для записи",
		));
	}

	let guard = start(&state, OperationKind::UpdateArchive)?;
	let archive = state.archive_arc();
	let progress_app = app.clone();

	let (result, updated) = tauri::async_runtime::spawn_blocking(move || {
		let _guard = archive.guard();
		let mut throttle = ProgressThrottle::new();
		let mut progress = |current: usize, total: usize| {
			if throttle.should_emit(current, total) {
				emit_progress(
					&progress_app,
					OperationKind::UpdateArchive,
					current,
					total,
					None,
				);
			}
		};

		if checked {
			let result = archive::update_checked(&archive_path, &dir, &store, &mut progress)?;

			Ok::<_, archive::ArchiveError>((result, ArchiveState::Ok))
		} else {
			let result = archive::update_from_dir(&archive_path, &dir, &mut progress)?;
			// Пересборка мода не трогает основной архив: сообщаем его настоящее состояние.
			let state = integrity::check(main.as_deref(), &store).state;

			Ok((result, state))
		}
	})
	.await
	.map_err(CommandError::internal)?
	.map_err(CommandError::from)?;

	drop(guard);
	emit_state(&app, updated);
	// Пересборка меняет файлы игры: ревизия растёт, кэши перестроятся.
	state.bump_game_revision();

	if let Some(path) = refresh_path {
		refresh_mod_entries(state.workspace(), &[path]);
	}

	Ok(UpdateResultDto {
		changed: result.changed,
		added: result.added,
		size_before: result.report.size_before as f64,
		size_after: result.report.size_after as f64,
		duration_ms: millis(result.report.duration),
	})
}

/// Делает датированную копию архива в каталоге данных приложения.
///
/// Имя — `initial_<локальное время>.pak`; `backups/initial.pak` не трогается.
/// После успешного создания удаляются старейшие копии сверх `backupLimit`.
#[tauri::command]
#[specta::specta]
pub async fn backup_archive(state: State<'_, AppState>, archive_path: String) -> AppResult<String> {
	state.reject_if_ai()?;

	let source = PathBuf::from(archive_path);
	let folder = state.paths().backup_folder();
	let keep = usize::from(state.config().backup_limit);
	let archive = state.archive_arc();

	tauri::async_runtime::spawn_blocking(move || {
		let _guard = archive.guard();
		let backup = backups::create_now(&source, &folder)?;
		let (removed, failed) = backups::prune(&folder, keep);

		if !failed.is_empty() {
			eprintln!(
				"копия {} создана, старые копии удалить не удалось: {failed:?}",
				backup.name
			);
		} else if !removed.is_empty() {
			eprintln!("удалены старые копии архива: {removed:?}");
		}

		Ok::<_, backups::BackupError>(backup.path.to_string_lossy().into_owned())
	})
	.await
	.map_err(CommandError::internal)?
	.map_err(CommandError::from)
}

/// Копии архива в каталоге `backups`.
///
/// Всегда `Ok`: отсутствующий каталог — пустой список.
#[tauri::command]
#[specta::specta]
pub async fn backups_list(state: State<'_, AppState>) -> AppResult<Vec<BackupDto>> {
	let folder = state.paths().backup_folder();

	let copies = tauri::async_runtime::spawn_blocking(move || backups::list(&folder))
		.await
		.map_err(CommandError::internal)?;

	Ok(copies.iter().map(backup_dto).collect())
}

/// Восстанавливает выбранную копию архива и сразу перечитывает архив.
///
/// Порядок фиксирован: проверить копию → заменить архив → распаковать →
/// запомнить отпечаток. `previous_initial` не создаётся и не удаляется:
/// источник восстановления параметров (02) остаётся прежним.
#[tauri::command]
#[specta::specta]
pub async fn restore_backup(
	app: AppHandle,
	state: State<'_, AppState>,
	archive_path: String,
	name: String,
) -> AppResult<RestoreResultDto> {
	state.reject_if_ai()?;

	if !state.documents().dirty().is_empty() {
		return Err(CommandError::conflict(
			"есть несохранённые документы: сохраните или закройте их",
		));
	}

	let folder = state.paths().backup_folder();
	let target = PathBuf::from(archive_path);
	let dest = state.paths().main_temp();
	let store = state.paths().archive_fingerprint();

	// Архив, занятый игрой, не заменяется: сообщаем до операции.
	if target.is_file() && !archive::writable(&target) {
		return Err(CommandError::archive_locked(
			"SnowRunner запущен — закройте игру: архив недоступен для записи",
		));
	}

	let guard = start(&state, OperationKind::Restore)?;
	let started = Instant::now();
	let cancel = state.operation().flag();
	let progress_app = app.clone();
	let progress_name = name.clone();
	let restore_name = name.clone();
	let archive = state.archive_arc();

	let outcome = tauri::async_runtime::spawn_blocking(move || {
		let _guard = archive.guard();
		let backup = backups::find(&folder, &name)?;
		let mut throttle = ProgressThrottle::new();
		let mut progress = |current: usize, total: usize| {
			if throttle.should_emit(current, total) {
				emit_progress(&progress_app, OperationKind::Restore, current, total, None);
			}
		};

		// Битая копия отвергается до замены архива.
		backups::validate(&backup)?;
		emit_progress(
			&progress_app,
			OperationKind::Restore,
			0,
			0,
			Some(&progress_name),
		);
		archive::backup_file(&backup.path, &target).map_err(backups::BackupError::Archive)?;

		archive::unpack_and_remember(
			&target,
			&UnpackList::main(),
			&dest,
			None,
			&store,
			|| cancel.load(Ordering::SeqCst),
			&mut progress,
		)
		.map_err(backups::BackupError::Archive)
	})
	.await
	.map_err(CommandError::internal)?;

	let duration_ms = millis(started.elapsed());

	match outcome {
		Ok(result) => {
			drop(guard);
			clear_documents(&state);
			// Файлы игры другие: ревизия растёт, переводы и индекс имён перестроятся.
			state.bump_game_revision();
			emit_state(&app, ArchiveState::Ok);
			// Снимки действий относятся к прежней версии файлов игры.
			state.clear_baselines()?;

			Ok(RestoreResultDto {
				name: restore_name,
				files: result.report.files as u32,
				bytes: result.report.bytes as f64,
				duration_ms,
			})
		}
		Err(error) => {
			drop(guard);
			// Аварийный путь: копия уже могла заменить архив, поэтому сообщаем
			// фактическое состояние — обычно `changed`.
			emit_state(&app, actual_state(&state));

			Err(CommandError::from(error))
		}
	}
}

/// Занимает управление операцией; занято — `conflict`.
fn start(state: &AppState, kind: OperationKind) -> AppResult<crate::state::OperationGuard> {
	state
		.operation()
		.try_start(kind)
		.ok_or_else(|| CommandError::conflict("другая операция уже выполняется"))
}

/// Отправляет webview фактическое состояние архива.
pub(crate) fn emit_state(app: &AppHandle, state: ArchiveState) {
	let _ = ArchiveStatusChanged { state }.emit(app);
}

/// Фактическое состояние архива относительно отпечатка.
pub(crate) fn actual_state(state: &AppState) -> ArchiveState {
	let archive = state.config().initial_path.map(PathBuf::from);
	let store = state.paths().archive_fingerprint();

	integrity::check(archive.as_deref(), &store).state
}

/// Очищает реестр документов после перечитывания архива.
fn clear_documents(state: &State<'_, AppState>) {
	let mut documents = state.documents();

	// Отброшенные несохранённые записи архива не должны пережить смену файлов.
	documents.pending_mut().clear();
	documents.clear();
}

/// DTO копии архива.
fn backup_dto(backup: &Backup) -> BackupDto {
	BackupDto {
		name: backup.name.clone(),
		size: backup.size as f64,
		modified_ms: backup.modified_ms as f64,
		dated: backup.dated,
	}
}

/// Путь в виде строки для webview.
fn lossy(path: &Path) -> String {
	path.to_string_lossy().into_owned()
}

/// Миллисекунды длительности, ограниченные разрядностью `u32`.
fn millis(duration: std::time::Duration) -> u32 {
	duration.as_millis().min(u128::from(u32::MAX)) as u32
}
