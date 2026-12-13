//! Tauri-адаптер сценария сохранения: события, watcher и уход в пул потоков.
//!
//! Сценарий [`SaveSession`](sxmle_app::save::SaveSession) живёт в `sxmle-app` и
//! не знает ни `AppHandle`, ни `AppState`. Здесь — единственное место, где он
//! соединяется с окном приложения:
//!
//! * [`TauriSaveProgress`] реализует порт
//!   [`SaveProgress`](sxmle_app::save::SaveProgress): прогресс и состояние
//!   архива уходят событиями webview, записанные документы — в
//!   [`WatcherState`], чтобы watcher отличил свою запись от внешней по
//!   содержимому, а не по времени;
//! * [`run_save`] уводит синхронный `run` в `spawn_blocking` (пересборка `.pak`
//!   не блокирует главный поток) и переводит ошибку сценария в
//!   [`CommandError`].
//!
//! Захват операции — не здесь: его делает
//! [`SaveSession::begin`](sxmle_app::save::SaveSession::begin) через
//! [`SaveGate`](sxmle_app::save::SaveGate), который реализует
//! [`AppState`](crate::state::AppState). Поэтому адаптер UI и адаптер MCP
//! пользуются одним сценарием и одним захватом.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sxmle_app::integrity::ArchiveState;
use sxmle_app::mods::archive_crc;
use sxmle_app::save::{SaveOutcome, SaveProgress, SaveReason, SaveRequest, SaveSession};
use sxmle_app::workspace::Workspace;
use tauri::{AppHandle, Manager};

use crate::commands::archive::emit_state;
use crate::commands::operations::{OperationKind, emit_progress};
use crate::error::{AppResult, CommandError};
use crate::state::AppState;
use crate::watcher::WatcherState;

/// Вид операции для события прогресса по причине сохранения.
///
/// Обычное сохранение и выход из режима AI показываются как сохранение
/// документов; пакетный импорт `.epf` уже идёт под своим видом и не должен
/// менять окно прогресса на середине.
fn operation_kind(reason: SaveReason) -> OperationKind {
	match reason {
		SaveReason::Save | SaveReason::ExitAi => OperationKind::SaveDocuments,
		SaveReason::ImportEpf => OperationKind::ImportEpf,
	}
}

/// Порт сохранения для Tauri: события webview и отпечатки записанных файлов.
pub struct TauriSaveProgress {
	/// Окно приложения.
	app: AppHandle,
}

impl TauriSaveProgress {
	/// Порт событий окна приложения.
	pub fn shared(app: AppHandle) -> Arc<dyn SaveProgress> {
		Arc::new(Self { app })
	}
}

impl SaveProgress for TauriSaveProgress {
	fn progress(&self, reason: SaveReason, current: usize, total: usize) {
		emit_progress(&self.app, operation_kind(reason), current, total, None);
	}

	fn archive_state(&self, state: ArchiveState) {
		emit_state(&self.app, state);
	}

	fn documents_written(&self, paths: &[PathBuf], bytes: &[Vec<u8>]) {
		// Сохранение запоминает размер и CRC32 записанных файлов: watcher
		// отбросит события о них по содержимому, а не по времени.
		if let Some(watcher) = self.app.try_state::<WatcherState>() {
			watcher.remember_written(paths, bytes);
		}
	}
}

impl Drop for TauriSaveProgress {
	fn drop(&mut self) {
		// Порт дропается после пересборки — и при ошибке архива тоже, поэтому
		// отпечатки снимаются на любом пути. Иначе следующее внешнее изменение
		// файла приняли бы за свою запись.
		if let Some(watcher) = self.app.try_state::<WatcherState>() {
			watcher.clear_written();
		}
	}
}

/// Выполняет сценарий сохранения в пуле потоков и переводит его ошибку.
///
/// Фаза пересборки `.pak` синхронная: на главном потоке Tauri она заморозила бы
/// окно, поэтому `run` уходит в `spawn_blocking`. Ошибка [`SaveError`] маппится
/// внутри замыкания (тип замыкания не должен зависеть от Tauri), а ошибка
/// `JoinError` — здесь.
pub async fn run_save(
	app: &AppHandle,
	state: &AppState,
	session: Arc<SaveSession<AppState>>,
	request: SaveRequest,
) -> AppResult<SaveOutcome> {
	// Замыканию нужен `'static`: пул потоков переживает команду. Замки и данные
	// берутся из состояния до ухода в поток.
	let workspace = state.workspace_arc();
	let archive = state.archive_arc();
	let progress = TauriSaveProgress::shared(app.clone());

	tauri::async_runtime::spawn_blocking(move || {
		let result = session
			.run(progress, &workspace, &archive, request)
			.map_err(CommandError::from);

		if let Ok(outcome) = &result {
			refresh_mod_entries(&workspace, &outcome.archives);
		}

		result
	})
	.await
	.map_err(CommandError::internal)?
}

/// Обновляет размер и CRC32 записей `mods.json` после пересборки `.pak` мода.
///
/// Запись списка хранит состояние `.pak` на момент распаковки: без обновления
/// следующая `sync_mods` увидит расхождение и распакует мод заново, хотя его
/// файлы уже записаны этим сохранением. Ошибка записи списка не отменяет
/// сохранение: `.pak` уже на диске, повторное сохранение ничего не исправит.
pub(crate) fn refresh_mod_entries(workspace: &Workspace, archives: &[PathBuf]) {
	for archive in archives {
		let entry = {
			let mods = workspace.mods();

			mods.entries()
				.iter()
				.find(|entry| Path::new(&entry.path) == archive)
				.cloned()
		};
		let Some(mut entry) = entry else {
			continue;
		};
		let Ok(metadata) = fs::metadata(archive) else {
			continue;
		};
		let Some(crc32) = archive_crc(archive) else {
			continue;
		};

		entry.size = metadata.len() as f64;
		entry.crc32 = Some(crc32);

		let _ = workspace.mods().store(entry);
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	use sxmle_app::config::Config;
	use sxmle_app::mods::ModEntry;
	use sxmle_app::paths::{DataMode, Paths};

	/// Собирает `.pak` с одной записью: пустой zip плюс добавление.
	fn write_pak(path: &Path) {
		let mut empty = vec![0u8; 22];

		empty[..4].copy_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
		fs::write(path, empty).expect("пустой архив");

		let update = sxmle_storage::zip::ArchiveUpdate {
			appended: vec![("classes/trucks/a.xml".to_owned(), b"<Truck/>".to_vec())],
			..sxmle_storage::zip::ArchiveUpdate::default()
		};

		sxmle_storage::zip::update(path, &update, |_, _| {}).expect("запись архива");
	}

	#[test]
	fn refresh_mod_entries_обновляет_размер_и_crc() {
		let root = std::env::temp_dir().join(format!("sxmle-refresh-{}", std::process::id()));
		let _ = fs::remove_dir_all(&root);
		fs::create_dir_all(&root).expect("каталог теста");

		let paths = Paths {
			root: root.clone(),
			data_root: root.clone(),
			mode: DataMode::Installed,
		};
		let workspace = Workspace::new(paths, Config::default());
		let pak = root.join("mod.pak");

		write_pak(&pak);

		workspace
			.mods()
			.store(ModEntry {
				file_name: "mod.pak".to_owned(),
				name: "mod".to_owned(),
				title: None,
				path: pak.to_string_lossy().into_owned(),
				size: 0.0,
				crc32: None,
			})
			.expect("запись `mods.json`");

		refresh_mod_entries(&workspace, std::slice::from_ref(&pak));

		let entry = workspace.mods().entries()[0].clone();

		assert_eq!(
			entry.size,
			fs::metadata(&pak).expect("размер архива").len() as f64
		);
		assert_eq!(entry.crc32, archive_crc(&pak));

		let _ = fs::remove_dir_all(&root);
	}
}
