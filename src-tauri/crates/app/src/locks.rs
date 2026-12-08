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
//!
//! Здесь же задана иерархия замков. [`LockKind`] присваивает каждому виду ранг
//! (1 — верхний), а [`TrackedGuard`] регистрирует захват в debug-сборке и
//! паникует, если поток, держа замок, берёт такой же или более верхний: именно
//! из такого обращения возникает взаимная блокировка. В release-сборке
//! проверки нет, обёртка не стоит ничего сверх самого `MutexGuard`.

use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::{Mutex, MutexGuard, PoisonError};

#[cfg(debug_assertions)]
use std::cell::RefCell;

/// Вид замка и его место в иерархии.
///
/// Ранги заданы сверху вниз: `Archive` (1) → `Documents` (2) → `Baselines` (3)
/// → `Library` (4) → `Mods` (5). Держа замок с рангом `N`, можно брать только
/// замки с рангом строго больше `N`; повторный вход того же вида запрещён.
/// `config` в иерархию не входит: его геттер отдаёт клон и держит мьютекс
/// только на время копирования.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockKind {
	/// Замок архивных операций ([`ArchiveService`]).
	Archive,

	/// Реестр открытых документов.
	Documents,

	/// Снимки действий траков.
	Baselines,

	/// Избранное, изменённые файлы и журнал полей.
	Library,

	/// Установленные модификации.
	Mods,
}

impl LockKind {
	/// Ранг в иерархии: 1 — верхний замок, 5 — нижний.
	pub fn rank(self) -> u8 {
		match self {
			Self::Archive => 1,
			Self::Documents => 2,
			Self::Baselines => 3,
			Self::Library => 4,
			Self::Mods => 5,
		}
	}

	/// Русское название вида для сообщения о нарушении порядка.
	pub fn title(self) -> &'static str {
		match self {
			Self::Archive => "архив",
			Self::Documents => "документы",
			Self::Baselines => "снимки действий",
			Self::Library => "списки",
			Self::Mods => "моды",
		}
	}
}

// Зажатые в текущем потоке замки в порядке захвата.
//
// Реестр потоковый: замки разных потоков не пересекаются, и проверка не
// создаёт общего состояния, которое пришлось бы синхронизировать.
#[cfg(debug_assertions)]
thread_local! {
	static HELD: RefCell<Vec<LockKind>> = const { RefCell::new(Vec::new()) };
}

/// Регистрирует вход в замок; в debug-сборке проверяет порядок захвата.
///
/// Проверка срабатывает, когда поток уже держит замок с рангом не меньше
/// нового: это либо обратный порядок, либо повторный вход того же вида. Паника
/// называет всю цепочку зажатых замков — по ней видно место нарушения.
#[cfg(debug_assertions)]
fn enter(kind: LockKind) {
	HELD.with(|held| {
		let mut held = held.borrow_mut();

		debug_assert!(
			held.last().is_none_or(|last| last.rank() < kind.rank()),
			"нарушен порядок блокировок: зажато «{}» (ранг {}), затем берётся «{}» (ранг {}); цепочка: {} → {}",
			held.last().map_or("—", |last| last.title()),
			held.last().map_or(0, |last| last.rank()),
			kind.title(),
			kind.rank(),
			held.iter().map(|item| item.title()).collect::<Vec<_>>().join(" → "),
			kind.title()
		);

		held.push(kind);
	});
}

/// Регистрация входа в release-сборке: проверки порядка нет.
#[cfg(not(debug_assertions))]
#[inline]
fn enter(_kind: LockKind) {}

/// Снимает регистрацию замка; в debug-сборке — последнее вхождение этого вида.
///
/// Именно последнее: вложенные замки снимаются в обратном порядке, но если
/// проверка была отключена (release) или вид встречался несколько раз, важно
/// не потерять более раннюю запись.
#[cfg(debug_assertions)]
fn exit(kind: LockKind) {
	HELD.with(|held| {
		let mut held = held.borrow_mut();

		if let Some(index) = held.iter().rposition(|item| *item == kind) {
			held.remove(index);
		}
	});
}

/// Снятие регистрации в release-сборке: делать нечего.
#[cfg(not(debug_assertions))]
#[inline]
fn exit(_kind: LockKind) {}

/// Замок, который в debug-сборке проверяет порядок захвата.
///
/// Обёртка ведёт себя как `MutexGuard`: `Deref`/`DerefMut` дают доступ к
/// данным, `Debug` делегирует внутреннему замку, `Drop` снимает регистрацию.
/// Вид хранится и в release-сборке: поле `Copy` и ничего не аллоцирует, зато
/// `Drop` не зависит от конфигурации сборки.
pub struct TrackedGuard<'a, T: ?Sized> {
	/// Внутренний замок; всё поведение прежнее.
	guard: MutexGuard<'a, T>,

	/// Вид замка для реестра.
	kind: LockKind,
}

impl<'a, T: ?Sized> TrackedGuard<'a, T> {
	/// Оборачивает занятый замок и регистрирует вход.
	pub fn new(kind: LockKind, guard: MutexGuard<'a, T>) -> Self {
		enter(kind);

		Self { guard, kind }
	}
}

impl<T: ?Sized> Deref for TrackedGuard<'_, T> {
	type Target = T;

	fn deref(&self) -> &Self::Target {
		&self.guard
	}
}

impl<T: ?Sized> DerefMut for TrackedGuard<'_, T> {
	fn deref_mut(&mut self) -> &mut Self::Target {
		&mut self.guard
	}
}

impl<T: fmt::Debug + ?Sized> fmt::Debug for TrackedGuard<'_, T> {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		fmt::Debug::fmt(&self.guard, formatter)
	}
}

impl<T: ?Sized> Drop for TrackedGuard<'_, T> {
	fn drop(&mut self) {
		exit(self.kind);
	}
}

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
	/// Возвращается [`TrackedGuard`] с видом [`LockKind::Archive`]: он же
	/// проверяет, что после архива берутся только более нижние замки.
	pub fn guard(&self) -> TrackedGuard<'_, ()> {
		TrackedGuard::new(
			LockKind::Archive,
			self.lock.lock().unwrap_or_else(PoisonError::into_inner),
		)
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

	/// Захват мьютекса без паники на отравлении: как в [`ArchiveService::guard`].
	fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
		mutex.lock().unwrap_or_else(PoisonError::into_inner)
	}

	#[test]
	fn порядок_соблюдается() {
		let archive = Mutex::new(());
		let documents = Mutex::new(());
		let baselines = Mutex::new(());
		let library = Mutex::new(());
		let mods = Mutex::new(());

		let archive = TrackedGuard::new(LockKind::Archive, lock(&archive));
		let documents = TrackedGuard::new(LockKind::Documents, lock(&documents));
		let baselines = TrackedGuard::new(LockKind::Baselines, lock(&baselines));
		let library = TrackedGuard::new(LockKind::Library, lock(&library));
		let mods = TrackedGuard::new(LockKind::Mods, lock(&mods));

		// Снимаются в обратном порядке, как обычные вложенные замки.
		drop(mods);
		drop(library);
		drop(baselines);
		drop(documents);
		drop(archive);
	}

	#[test]
	fn drop_снимает_регистрацию() {
		let archive = Mutex::new(());
		let documents = Mutex::new(());

		{
			let guard = TrackedGuard::new(LockKind::Archive, lock(&archive));

			drop(guard);
		}

		// После Drop нижнего замка верхний разрешён, повторный вид — тоже.
		let documents = TrackedGuard::new(LockKind::Documents, lock(&documents));

		drop(documents);

		let archive = TrackedGuard::new(LockKind::Archive, lock(&archive));

		drop(archive);
	}

	/// Обратный порядок: `library`, затем `documents`.
	#[cfg(debug_assertions)]
	#[test]
	#[should_panic(expected = "нарушен порядок блокировок")]
	fn обратный_порядок_ловится() {
		let library = Mutex::new(());
		let documents = Mutex::new(());
		let _library = TrackedGuard::new(LockKind::Library, lock(&library));
		let _documents = TrackedGuard::new(LockKind::Documents, lock(&documents));
	}

	/// В release проверки нет — обёртка обязана просто работать.
	#[cfg(not(debug_assertions))]
	#[test]
	fn обратный_порядок_ловится() {
		let library = Mutex::new(());
		let documents = Mutex::new(());
		let library = TrackedGuard::new(LockKind::Library, lock(&library));
		let documents = TrackedGuard::new(LockKind::Documents, lock(&documents));

		drop(documents);
		drop(library);
	}

	/// Повторный вход того же вида: реентерабельность не нужна и запрещена.
	#[cfg(debug_assertions)]
	#[test]
	#[should_panic(expected = "нарушен порядок блокировок")]
	fn повторный_вход_того_же_вида_ловится() {
		let first = Mutex::new(());
		let second = Mutex::new(());
		let _first = TrackedGuard::new(LockKind::Documents, lock(&first));
		let _second = TrackedGuard::new(LockKind::Documents, lock(&second));
	}

	/// В release повторный вход не проверяется — это документированное отличие.
	#[cfg(not(debug_assertions))]
	#[test]
	fn повторный_вход_того_же_вида_ловится() {
		let first = Mutex::new(());
		let second = Mutex::new(());
		let first = TrackedGuard::new(LockKind::Documents, lock(&first));
		let second = TrackedGuard::new(LockKind::Documents, lock(&second));

		drop(second);
		drop(first);
	}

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
