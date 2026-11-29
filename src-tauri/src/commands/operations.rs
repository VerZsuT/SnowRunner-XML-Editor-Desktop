//! Общий прогресс и отмена длительных операций.
//!
//! Одно событие [OperationProgress] и одна команда [cancel_operation] на все
//! сценарии: распаковку, перечитывание, пересборку архива, сохранение
//! документов, восстановление копии, синхронизацию модов и импорт 1.4.0.
//! Управление живёт в [AppState](crate::state::AppState): одновременно идёт
//! не более одной операции, а отмена проверяется между файлами.

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;

use crate::state::AppState;

/// Вид длительной операции.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum OperationKind {
	/// Распаковка архива в `mainTemp`.
	Unpack,

	/// Перечитывание изменившегося архива.
	Refresh,

	/// Пересборка архива из распакованных файлов.
	UpdateArchive,

	/// Сохранение документов в архив.
	SaveDocuments,

	/// Восстановление датированной копии архива.
	Restore,

	/// Синхронизация распакованных модов.
	SyncMods,

	/// Восстановление параметров после обновления игры.
	Recovery,

	/// Импорт данных 1.4.0.
	LegacyImport,
}

impl OperationKind {
	/// Операцию можно прервать между файлами (пересборку архива прерывать нельзя).
	///
	/// Истинно для `Unpack`, `Refresh`, `SyncMods`, `Recovery`, `LegacyImport`;
	/// ложно для `UpdateArchive`, `SaveDocuments`, `Restore`.
	pub fn cancellable(self) -> bool {
		matches!(
			self,
			Self::Unpack | Self::Refresh | Self::SyncMods | Self::Recovery | Self::LegacyImport
		)
	}
}

/// Прогресс длительной операции.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct OperationProgress {
	/// Какую операцию описывает событие.
	pub operation: OperationKind,

	/// Сколько единиц обработано.
	pub current: u32,

	/// Всего единиц; 0 — объём неизвестен.
	pub total: u32,

	/// Обрабатываемый файл или мод; `null` — пересборка архива.
	pub file: Option<String>,
}

/// Отправляет прогресс операции в webview.
///
/// `total == 0` означает, что объём неизвестен: интерфейс покажет
/// «Сборка архива…» без процентов.
pub fn emit_progress(
	app: &AppHandle,
	operation: OperationKind,
	current: usize,
	total: usize,
	file: Option<&str>,
) {
	let _ = OperationProgress {
		operation,
		current: current.min(u32::MAX as usize) as u32,
		total: total.min(u32::MAX as usize) as u32,
		file: file.map(str::to_owned),
	}
	.emit(app);
}

/// Отменяет идущую длительную операцию; false — отменять нечего.
#[tauri::command]
#[specta::specta]
pub fn cancel_operation(state: State<'_, AppState>) -> bool {
	state.operation().cancel().is_some()
}
