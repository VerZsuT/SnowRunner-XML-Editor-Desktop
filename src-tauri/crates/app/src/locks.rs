//! Замки сценариев, принадлежащие состоянию приложения.
//!
//! Замок архивных операций раньше был глобальным `static Mutex` в Tauri-слое
//! (`commands/mod.rs`): команды брали его напрямую, поэтому владелец замка не
//! был виден из `sxmle-app`, а тесты сценариев не могли получить тот же
//! эксклюзивный доступ. Теперь замок — часть состояния: [`ArchiveService`]
//! живёт рядом с данными, команды берут его через геттеры `AppState`, а
//! `spawn_blocking`-замыкания получают `Arc` сервиса.
//!
//! Замок не заменяет `OperationControl`: он сериализует только тяжёлые
//! операции с архивами и распакованными каталогами (распаковка, пересборка,
//! сохранение, бэкап, восстановление, синхронизация модов, импорт 1.4.0),
//! чтобы они не писали один `.pak` или временный файл одновременно.

use std::sync::{Mutex, MutexGuard, PoisonError};

/// Один писатель для тяжёлых операций с архивами и распакованными каталогами.
///
/// Guard нужен только на время операции: он освобождается при `Drop`, в том
/// числе при ошибке и панике. Отравление мьютекса игнорируется: предыдущая
/// операция могла упасть на панике, но сам архив от этого не становится
/// нечитаемым, а следующая операция всё равно выполнит свои проверки.
#[derive(Debug, Default)]
pub struct ArchiveService {
	/// Замок; полезной нагрузки нет — важен сам факт эксклюзивного владения.
	lock: Mutex<()>,
}

impl ArchiveService {
	/// Новый незанятый замок.
	pub fn new() -> Self {
		Self::default()
	}

	/// Занимает замок архивных операций.
	///
	/// Отравление игнорируется так же, как в прежнем глобальном замке Tauri-слоя:
	/// паника под замком не должна навсегда отключать сохранение и бэкапы.
	pub fn guard(&self) -> MutexGuard<'_, ()> {
		self.lock.lock().unwrap_or_else(PoisonError::into_inner)
	}
}

#[cfg(test)]
mod tests {
	use std::panic::{AssertUnwindSafe, catch_unwind};
	use std::sync::{Arc, Barrier, mpsc};
	use std::thread;
	use std::time::Duration;

	use super::*;

	/// Сколько ждать сигнала от второго потока в тестах.
	const WAIT: Duration = Duration::from_millis(5_000);

	#[test]
	fn второй_поток_ждёт_первого() {
		let service = Arc::new(ArchiveService::new());
		let barrier = Arc::new(Barrier::new(2));
		let (sender, receiver) = mpsc::channel();
		let waiting = Arc::clone(&service);
		let waiting_barrier = Arc::clone(&barrier);

		// Main берёт замок первым: второй поток заведомо застаёт его занятым.
		let guard = service.guard();
		let waiter = thread::spawn(move || {
			// Сигнал «приступил» отправляется до `guard`, барьер отпускает поток
			// ровно на захват: так main не гадает, успел ли второй поток начать.
			sender.send("приступил").expect("сигнал потока");
			waiting_barrier.wait();

			let guard = waiting.guard();

			sender.send("захвачен").expect("сигнал захвата");
			drop(guard);
		});

		assert_eq!(
			receiver.recv_timeout(WAIT).ok().as_deref(),
			Some("приступил"),
			"второй поток не запустился"
		);
		barrier.wait();

		assert!(
			receiver.recv_timeout(Duration::from_millis(200)).is_err(),
			"второй поток прошёл, пока замок занят"
		);

		drop(guard);

		assert_eq!(
			receiver.recv_timeout(WAIT).ok().as_deref(),
			Some("захвачен"),
			"второй поток не прошёл после освобождения"
		);
		assert!(waiter.join().is_ok());
	}

	#[test]
	fn drop_освобождает_замок() {
		let service = ArchiveService::new();

		{
			let _guard = service.guard();
		}

		assert!(
			service.lock.try_lock().is_ok(),
			"после Drop замок остался занятым"
		);
	}

	#[test]
	fn отравленный_замок_не_паникует() {
		let service = Arc::new(ArchiveService::new());
		let poisoned = Arc::clone(&service);

		let outcome = catch_unwind(AssertUnwindSafe(move || {
			let _guard = poisoned.guard();
			panic!("паника под замком");
		}));

		assert!(outcome.is_err(), "паника не дошла до catch_unwind");
		assert!(service.lock.is_poisoned(), "замок не отравлен");

		// Отравление игнорируется: `guard` не паникует и отдаёт владение.
		let guard = service.guard();

		drop(guard);
	}
}
