//! Общий прогресс и отмена длительных операций.
//!
//! Одно событие [OperationProgress] и одна команда [cancel_operation] на все
//! сценарии: распаковку, перечитывание, пересборку архива, сохранение
//! документов, восстановление копии, синхронизацию модов и импорт 1.4.0.
//! Управление живёт в [AppState](crate::state::AppState): одновременно идёт
//! не более одной операции, а отмена проверяется между файлами.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;

use crate::state::AppState;

/// Интервал событий прогресса: не чаще десяти раз в секунду.
pub const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// Ограничитель частоты событий прогресса.
///
/// Долгие сценарии вызывают колбэк на каждый файл (распаковка — более десяти
/// тысяч раз), а webview перерисовывает окно прогресса на каждое событие.
/// Ограничитель пропускает первое событие, затем не чаще интервала, а последнее
/// событие (`current >= total`) отправляет всегда: интерфейс должен увидеть
/// завершение, даже если оно пришло раньше интервала.
#[derive(Debug)]
pub struct ProgressThrottle {
	/// Минимальный промежуток между событиями.
	interval: Duration,
	/// Время последнего отправленного события.
	last: Option<Instant>,
}

impl ProgressThrottle {
	/// Новый ограничитель с интервалом [PROGRESS_INTERVAL].
	pub fn new() -> Self {
		Self::with_interval(PROGRESS_INTERVAL)
	}

	/// Новый ограничитель с явным интервалом.
	pub fn with_interval(interval: Duration) -> Self {
		Self {
			interval,
			last: None,
		}
	}

	/// Можно ли отправлять событие сейчас.
	pub fn should_emit(&mut self, current: usize, total: usize) -> bool {
		self.should_emit_at(current, total, Instant::now())
	}

	/// То же с явным временем: нужно тестам без сна.
	pub fn should_emit_at(&mut self, current: usize, total: usize, now: Instant) -> bool {
		// `total == 0` — объём неизвестен: такие события не считаются завершением.
		let finished = total > 0 && current >= total;
		let elapsed = self
			.last
			.is_none_or(|last| now.saturating_duration_since(last) >= self.interval);

		if !finished && !elapsed {
			return false;
		}

		self.last = Some(now);

		true
	}
}

impl Default for ProgressThrottle {
	fn default() -> Self {
		Self::new()
	}
}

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

	/// Пакетный импорт параметров из `.epf` с графом автомобиля.
	ImportEpf,

	/// Пакетный экспорт параметров в `.epf` с графом автомобиля.
	ExportEpf,

	/// Сканирование выбранных `.epf` перед импортом.
	///
	/// Операция нужна только для взаимного исключения с импортом: скан и
	/// пакетный импорт делят кэш разбора `EpfScanCache`. Прогресса и отмены у
	/// неё нет — сканирование короткое, а окно прогресса не открывается.
	ScanEpf,
}

impl OperationKind {
	/// Операцию можно прервать между файлами (пересборку архива прерывать нельзя).
	///
	/// Истинно для `Unpack`, `Refresh`, `SyncMods`, `Recovery`, `LegacyImport`,
	/// `ImportEpf`, `ExportEpf`; ложно для `UpdateArchive`, `SaveDocuments`,
	/// `Restore`, `ScanEpf`.
	pub fn cancellable(self) -> bool {
		matches!(
			self,
			Self::Unpack
				| Self::Refresh
				| Self::SyncMods
				| Self::Recovery
				| Self::LegacyImport
				| Self::ImportEpf
				| Self::ExportEpf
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

#[cfg(test)]
mod tests {
	use super::*;

	/// Интервал тестов: любой, тесты двигают время вручную.
	fn throttle() -> ProgressThrottle {
		ProgressThrottle::with_interval(Duration::from_millis(100))
	}

	#[test]
	fn scan_epf_не_отменяется_и_не_в_списке_отменяемых() {
		assert!(!OperationKind::ScanEpf.cancellable());
		assert_eq!(
			serde_json::to_string(&OperationKind::ScanEpf).expect("сериализация вида"),
			"\"scanEpf\"",
			"контракт bindings.ts: вариант в camelCase"
		);
	}

	#[test]
	fn первое_событие_проходит() {
		let mut throttle = throttle();

		assert!(throttle.should_emit_at(1, 100, Instant::now()));
	}

	#[test]
	fn второе_событие_сразу_не_проходит() {
		let mut throttle = throttle();
		let start = Instant::now();

		assert!(throttle.should_emit_at(1, 100, start));
		assert!(!throttle.should_emit_at(2, 100, start + Duration::from_millis(50)));
	}

	#[test]
	fn после_интервала_проходит() {
		let mut throttle = throttle();
		let start = Instant::now();

		assert!(throttle.should_emit_at(1, 100, start));
		assert!(throttle.should_emit_at(2, 100, start + Duration::from_millis(100)));
	}

	#[test]
	fn последнее_событие_проходит_всегда() {
		let mut throttle = throttle();
		let start = Instant::now();

		assert!(throttle.should_emit_at(1, 100, start));
		assert!(throttle.should_emit_at(100, 100, start + Duration::from_millis(1)));
	}

	#[test]
	fn неизвестный_объём_не_считается_завершением() {
		let mut throttle = throttle();
		let start = Instant::now();

		assert!(throttle.should_emit_at(0, 0, start));
		assert!(!throttle.should_emit_at(0, 0, start + Duration::from_millis(1)));
	}

	#[test]
	fn события_не_зависят_от_реальных_часов() {
		let mut throttle = throttle();
		let start = Instant::now();

		for step in 0..10 {
			let now = start + Duration::from_millis(step * 10);

			assert_eq!(
				throttle.should_emit_at(step as usize, 100, now),
				step == 0,
				"шаг {step}"
			);
		}
	}
}
