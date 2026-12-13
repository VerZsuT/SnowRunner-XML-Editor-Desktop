//! Команды модификаций: список, добавление, удаление и синхронизация.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use serde::{Deserialize, Serialize};
use specta::Type;
use sxmle_app::mods::{self, ModCandidate, ModEntry};
use tauri::{AppHandle, State};

use crate::commands::operations::{OperationKind, ProgressThrottle, emit_progress};
use crate::error::{AppResult, CommandError};
use crate::state::AppState;

/// Итог синхронизации модов.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncModsResultDto {
	/// Список модов после синхронизации.
	pub mods: Vec<ModEntry>,

	/// Синхронизация прервана пользователем: часть модов осталась как была.
	pub cancelled: bool,
}

/// Установленные моды.
#[tauri::command]
#[specta::specta]
pub fn list_mods(state: State<'_, AppState>) -> Vec<ModEntry> {
	state.mods().entries().to_vec()
}

/// Моды, найденные по стандартному пути SnowRunner.
///
/// Поиск читает каталоги игры, поэтому команда исполняется в пуле потоков
/// Tauri (`#[tauri::command(async)]`), а не в главном.
#[tauri::command(async)]
#[specta::specta]
pub fn find_mods() -> Vec<ModCandidate> {
	mods::find_candidates()
}

/// Добавляет `.pak` моду: распаковывает файлы игры и сохраняет запись в списке.
#[tauri::command]
#[specta::specta]
pub async fn add_mod(state: State<'_, AppState>, path: String) -> AppResult<Vec<ModEntry>> {
	state.reject_if_ai()?;

	let pak = PathBuf::from(&path);

	if !pak.is_file() {
		return Err(CommandError::not_found(path));
	}

	// Название берётся из `modio.json` рядом с `.pak`: у модов файл обычно
	// называется `pc.pak`, и имя файла не годится ни в подпись, ни в каталог.
	let title = mods::read_title(&pak);
	let target = state.paths().mods_temp();
	// Оставшиеся на диске каталоги тоже заняты: иначе новый мод молча
	// перезаписал бы каталог без записи в `mods.json`.
	let dirs = mods::dir_names(&target);
	let name = {
		let store = state.mods();

		mods::entry_name(&pak, title.as_deref(), store.entries(), &dirs)
	};
	let unpack_pak = pak.clone();
	let unpack_name = name.clone();
	let archive = state.archive_arc();

	let size = tauri::async_runtime::spawn_blocking(move || {
		let _guard = archive.guard();

		mods::unpack(&unpack_pak, &target, &unpack_name)
	})
	.await
	.map_err(CommandError::internal)?
	.map_err(CommandError::archive)?;

	let entry = ModEntry {
		file_name: pak
			.file_name()
			.map(|name| name.to_string_lossy().into_owned())
			.unwrap_or_default(),
		name,
		title,
		path: pak.to_string_lossy().into_owned(),
		size,
		crc32: mods::archive_crc(&pak),
	};

	let mut store = state.mods();

	store.store(entry)?;
	let entries = store.entries().to_vec();
	drop(store);
	// Файлы модов изменились: ревизия растёт, кэши имён и переводов перестроятся.
	state.bump_game_revision();

	Ok(entries)
}

/// Убирает мод из списка и удаляет его распакованные файлы; `.pak` остаётся.
///
/// Запись списка уже удалена, поэтому ошибка удаления каталога не возвращается
/// как ошибка команды: она попадает в журнал, а `.pak` можно добавить заново.
#[tauri::command]
#[specta::specta]
pub async fn remove_mod(state: State<'_, AppState>, name: String) -> AppResult<Vec<ModEntry>> {
	state.reject_if_ai()?;

	let dir = {
		let mut store = state.mods();

		if !store.remove(&name)? {
			return Ok(store.entries().to_vec());
		}

		state.paths().mods_temp().join(&name)
	};

	let archive = state.archive_arc();

	tauri::async_runtime::spawn_blocking(move || {
		let _guard = archive.guard();

		if dir.is_dir()
			&& let Err(error) = fs::remove_dir_all(&dir)
		{
			eprintln!(
				"не удалось удалить распакованный мод {}: {error}",
				dir.display()
			);
		}
	})
	.await
	.map_err(CommandError::internal)?;

	// Файлы модов изменились: ревизия растёт, кэши индекса и переводов перестроятся.
	state.bump_game_revision();

	Ok(state.mods().entries().to_vec())
}

/// Пересобирает распакованные файлы модов, чей `.pak` изменился.
///
/// Мод пересобирается при смене CRC32 central directory или размера; отмена
/// между модами возвращает `Ok` с `cancelled: true`: уже синхронизированные
/// моды остаются, список сохраняется целиком.
#[tauri::command]
#[specta::specta]
pub async fn sync_mods(app: AppHandle, state: State<'_, AppState>) -> AppResult<SyncModsResultDto> {
	state.reject_if_ai()?;

	let guard = state
		.operation()
		.try_start(OperationKind::SyncMods)
		.ok_or_else(|| CommandError::conflict("другая операция уже выполняется"))?;

	state.mods().retain_existing()?;

	let entries = state.mods().entries().to_vec();
	let target = state.paths().mods_temp();
	let cancel = state.operation().flag();
	let archive = state.archive_arc();
	let progress_app = app.clone();

	let (synced, cancelled) = tauri::async_runtime::spawn_blocking(move || {
		let _guard = archive.guard();
		let mut throttle = ProgressThrottle::new();

		mods::sync(
			&entries,
			&target,
			|| cancel.load(Ordering::SeqCst),
			|current, total, name| {
				if throttle.should_emit(current, total) {
					emit_progress(
						&progress_app,
						OperationKind::SyncMods,
						current,
						total,
						Some(name),
					);
				}
			},
		)
	})
	.await
	.map_err(CommandError::internal)?;

	drop(guard);

	let mut store = state.mods();

	store.set(synced.clone())?;
	drop(store);
	// Файлы модов могли измениться: ревизия растёт, кэши перестроятся.
	state.bump_game_revision();

	Ok(SyncModsResultDto {
		mods: synced,
		cancelled,
	})
}

/// Превью мода как data URL; null — картинки нет.
///
/// Читает PNG из `modsTemp/<мод>/ui/textures` по значению `UiIcon328x458`.
/// Готовый data URL разрешён CSP для `img-src`: webview не читает файлы сам.
/// Чтение файла — ввод-вывод, поэтому команда исполняется в пуле потоков Tauri.
#[tauri::command(async)]
#[specta::specta]
pub fn mod_preview(
	state: State<'_, AppState>,
	mod_name: String,
	texture: String,
) -> AppResult<Option<String>> {
	let bytes = mods::preview(&state.paths().mods_temp(), &mod_name, &texture)?;

	Ok(bytes.map(|bytes| format!("data:image/png;base64,{}", BASE64.encode(bytes))))
}
