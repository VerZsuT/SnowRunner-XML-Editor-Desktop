//! Состояние режима AI: право записи, запросы доступа, журнал и сессии.
//!
//! Единственный источник права записи и расширенных разрешений на записи
//! архива (план 14, §4.1, §8.1). Живёт в процессе приложения: падение
//! программы завершает режим, «забытого» разрешения не бывает.
//!
//! Запрос доступа ждёт решения пользователя на `Condvar`: вызывающий поток
//! (обработчик инструмента в `spawn_blocking`) блокируется, `ai_enter`,
//! `ai_deny` и `ai_exit` его будят.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chrono::{DateTime, Utc};

use crate::mcp::error::ToolError;

/// Предельное число записей журнала вызовов.
pub const CALL_LOG_LIMIT: usize = 200;

/// Сколько последних вызовов отдаётся в статусе.
pub const STATUS_CALLS_LIMIT: usize = 100;

/// Таймаут ожидания решения пользователя по запросу доступа, секунды.
pub const REQUEST_TIMEOUT_SECS: u64 = 90;

/// Пауза после отказа, чтобы агент не «стучался» повторно.
pub const DENY_PAUSE_SECS: u64 = 10;

/// Автовыход после стольких секунд без вызовов (30 минут).
pub const IDLE_TIMEOUT_SECS: u64 = 30 * 60;

/// На сколько продлевается режим кнопкой «Продлить» в предупреждении.
pub const IDLE_EXTEND_SECS: u64 = 2 * 60;

/// Предел записей архива в одном запросе доступа.
pub const MAX_REQUEST_ENTRIES: usize = 20;

/// Не чаще одной копии архива в минуту через MCP.
pub const BACKUP_PAUSE_SECS: u64 = 60;

/// Режим разрешения на запись/чтение записей архива.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantMode {
	/// Чтение записей архива.
	Read,

	/// Запись записей архива.
	Write,
}

impl GrantMode {
	/// Значение режима в DTO и аргументах инструментов.
	pub fn as_str(self) -> &'static str {
		match self {
			Self::Read => "read",
			Self::Write => "write",
		}
	}
}

/// Вид ожидающего решения запроса.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingKind {
	/// Включение режима AI.
	Mode,

	/// Доступ к записям архива.
	Archive {
		/// Имена записей, до 20; `["*"]` — только для чтения.
		entries: Vec<String>,

		/// Режим доступа.
		mode: GrantMode,
	},
}

impl PendingKind {
	/// Значение вида в DTO: `mode` или `archive`.
	pub fn as_str(&self) -> &'static str {
		match self {
			Self::Mode => "mode",
			Self::Archive { .. } => "archive",
		}
	}
}

/// Ожидающий решения запрос пользователя.
#[derive(Debug, Clone)]
pub struct PendingRequest {
	/// Номер запроса: по нему вызывающий отличает своё решение.
	pub id: u64,

	/// Что просит агент.
	pub kind: PendingKind,

	/// Причина простым текстом.
	pub reason: String,

	/// Имя клиента (для диалога и журнала).
	pub client: String,

	/// Время запроса.
	pub at: DateTime<Utc>,
}

/// Решение по запросу.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
	/// Пользователь разрешил.
	Granted,

	/// Пользователь отклонил.
	Denied,

	/// Уже есть ожидающий запрос.
	Busy,

	/// Пользователь не ответил за отведённое время.
	Timeout,

	/// Программа закрывается (ожидание прервано).
	AppUnavailable,
}

/// Запись журнала вызовов.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallRecord {
	/// Время вызова.
	pub at: DateTime<Utc>,

	/// Имя инструмента.
	pub tool: String,

	/// Цель вызова: имя документа, трака или записи архива.
	pub target: Option<String>,

	/// Вызов завершился успешно.
	pub ok: bool,

	/// Длительность в миллисекундах.
	pub ms: u64,

	/// Код ошибки.
	pub code: Option<String>,
}

/// Подключённый клиент.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
	/// Номер сессии.
	pub id: u64,

	/// Имя клиента из `hello`.
	pub client: String,

	/// Версия клиента.
	pub version: String,

	/// Время подключения.
	pub connected_at: DateTime<Utc>,

	/// Время последнего вызова.
	pub last_call_at: Option<DateTime<Utc>>,
}

/// Выданное разрешение на запись/чтение записей архива.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantRecord {
	/// Режим.
	pub mode: GrantMode,

	/// Имя записи; `*` — чтение любых записей.
	pub archive_name: String,

	/// Время выдачи.
	pub since: DateTime<Utc>,
}

/// Снимок состояния режима AI для DTO и интерфейса.
#[derive(Debug, Clone, Default)]
pub struct AiSnapshot {
	/// Режим активен.
	pub active: bool,

	/// Время включения режима.
	pub since: Option<DateTime<Utc>>,

	/// Бэкап, созданный при входе.
	pub backup: Option<PathBuf>,

	/// Ожидающий решения запрос.
	pub pending: Option<PendingRequest>,

	/// Выданные разрешения архива.
	pub grants: Vec<GrantRecord>,

	/// Журнал вызовов (последние 100, новые первыми).
	pub calls: Vec<CallRecord>,

	/// Подключённые клиенты.
	pub sessions: Vec<Session>,

	/// Когда сработает автовыход.
	pub idle_exit_at: Option<DateTime<Utc>>,
}

/// Начало ожидания: запрос зарегистрирован.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestStart {
	/// Запрос принят, номер — для [`AiState::wait_decision`].
	Waiting(u64),

	/// Уже есть ожидающий запрос.
	Busy,

	/// После недавнего отказа нужно подождать.
	Pause(u64),
}

/// Внутренние данные режима.
#[derive(Debug)]
struct AiInner {
	/// Режим активен.
	active: bool,

	/// Время включения.
	since: Option<DateTime<Utc>>,

	/// Бэкап при входе.
	backup: Option<PathBuf>,

	/// Ожидающий решения запрос.
	pending: Option<PendingRequest>,

	/// Следующий номер запроса.
	next_request: u64,

	/// Последнее решение ожидающего запроса.
	last_decision: Option<(u64, Decision)>,

	/// Время последнего отказа: пауза перед следующим запросом.
	denied_at: Option<DateTime<Utc>>,

	/// Выдано разрешение на чтение любых записей.
	read_all_since: Option<DateTime<Utc>>,

	/// Разрешения на чтение конкретных записей: имя в нижнем регистре → время.
	read_grants: BTreeMap<String, DateTime<Utc>>,

	/// Разрешения на запись конкретных записей: имя в нижнем регистре → время.
	write_grants: BTreeMap<String, DateTime<Utc>>,

	/// Журнал вызовов.
	calls: VecDeque<CallRecord>,

	/// Подключённые клиенты.
	sessions: BTreeMap<u64, Session>,

	/// Следующий номер сессии.
	next_session: u64,

	/// Время последнего вызова инструмента.
	last_call: Option<DateTime<Utc>>,

	/// До какого времени режим продлён кнопкой «Продлить».
	extended_until: Option<DateTime<Utc>>,

	/// Время последней копии архива через MCP.
	last_backup: Option<DateTime<Utc>>,
}

impl Default for AiInner {
	fn default() -> Self {
		Self {
			active: false,
			since: None,
			backup: None,
			pending: None,
			next_request: 1,
			last_decision: None,
			denied_at: None,
			read_all_since: None,
			read_grants: BTreeMap::new(),
			write_grants: BTreeMap::new(),
			calls: VecDeque::new(),
			sessions: BTreeMap::new(),
			next_session: 1,
			last_call: None,
			extended_until: None,
			last_backup: None,
		}
	}
}

/// Снимок права записи: эпоха на момент проверки режима и поимённого гранта.
///
/// Билет берётся до замка документов, а проверяется под ним — атомарным
/// чтением эпохи, без мьютекса [`AiState`]. Так отзыв разрешения или выход из
/// режима, произошедший, пока вызов ждал замок, отменяет запоздалую мутацию
/// (план 16, §3.1).
#[derive(Debug, Clone, Copy)]
pub struct WriteTicket {
	/// Эпоха авторизации на момент выдачи билета.
	epoch: u64,
}

impl WriteTicket {
	/// Режим не менялся с момента выдачи билета.
	pub fn ensure_mode(&self, ai: &AiState) -> Result<(), ToolError> {
		if self.epoch == ai.epoch() {
			return Ok(());
		}

		Err(ToolError::ai_mode_required().with_hint(
			"AI mode was turned off or a write permission was revoked while the call was waiting; ask the user to enable it again.",
		))
	}

	/// Разрешение на запись записи не менялось.
	pub fn ensure_entry(&self, ai: &AiState, archive_name: &str) -> Result<(), ToolError> {
		if self.epoch == ai.epoch() {
			return Ok(());
		}

		Err(ToolError::access_denied(format!(
			"Permission to write archive entry `{archive_name}` was revoked while the call was waiting."
		))
		.with_hint("Ask the user to grant access again with sxmle_request_archive_access.")
		.with_extra("archiveName", archive_name.to_owned()))
	}
}

/// Состояние режима AI.
///
/// Эпоха авторизации растёт при `enter`, `leave` и отзыве разрешения на запись;
/// `grant` и отзыв чтения её не трогают. Она лежит рядом с `inner`, а не внутри:
/// её читают под замком документов без мьютекса `AiState` (план 16, §3.1).
#[derive(Debug, Default)]
pub struct AiState {
	inner: Mutex<AiInner>,
	decided: Condvar,
	epoch: AtomicU64,
}

impl AiState {
	/// Новое состояние: режим выключен, разрешений нет.
	pub fn new() -> Self {
		Self::default()
	}

	/// Захватывает данные, игнорируя отравление мьютекса.
	fn lock(&self) -> MutexGuard<'_, AiInner> {
		self.inner.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// Текущая эпоха авторизации записи.
	///
	/// Читается без мьютекса `AiState`: только так билет можно проверить под
	/// замком документов, не нарушая порядок блокировок (`documents → ai`
	/// запрещён, docs/backend.md).
	pub fn epoch(&self) -> u64 {
		self.epoch.load(Ordering::Acquire)
	}

	/// Увеличивает эпоху: выданные билеты становятся недействительными.
	///
	/// Вызывается под замком `inner`, поэтому билет, взятый под тем же замком,
	/// видит либо старую эпоху целиком, либо новую.
	fn bump_epoch(&self) {
		self.epoch.fetch_add(1, Ordering::AcqRel);
	}

	/// Билет на запись документов: режим AI активен.
	pub fn authorize_write(&self) -> Result<WriteTicket, ToolError> {
		let inner = self.lock();

		if !inner.active {
			return Err(ToolError::ai_mode_required());
		}

		Ok(WriteTicket {
			epoch: self.epoch(),
		})
	}

	/// Билет на запись записи архива: режим активен и грант выдан поимённо.
	pub fn authorize_entry_write(&self, archive_name: &str) -> Result<WriteTicket, ToolError> {
		let inner = self.lock();

		if !inner.active {
			return Err(ToolError::ai_mode_required());
		}

		if !inner
			.write_grants
			.contains_key(&archive_name.to_lowercase())
		{
			return Err(ToolError::access_denied(format!(
				"No permission to write archive entry `{archive_name}`."
			))
			.with_hint(
				"Call sxmle_request_archive_access with mode `write` and this entry name to ask the user.",
			)
			.with_extra("archiveName", archive_name.to_owned()));
		}

		Ok(WriteTicket {
			epoch: self.epoch(),
		})
	}

	/// Режим AI активен: инструменты записи разрешены.
	pub fn is_active(&self) -> bool {
		self.lock().active
	}

	/// Право записи: то же, что активный режим.
	pub fn write_access(&self) -> bool {
		self.is_active()
	}

	/// Включает режим после предусловий и бэкапа.
	///
	/// Ожидающий запрос режима получает `granted`; журнал вызовов и сессии
	/// сохраняются, разрешения очищаются.
	pub fn enter(&self, backup: Option<PathBuf>) {
		let mut inner = self.lock();

		// Новая сессия отменяет билеты прошлой.
		self.bump_epoch();

		inner.active = true;
		inner.since = Some(Utc::now());
		inner.backup = backup;
		inner.last_call = Some(Utc::now());
		inner.extended_until = None;
		inner.read_all_since = None;
		inner.read_grants.clear();
		inner.write_grants.clear();
		inner.denied_at = None;

		self.resolve_locked(&mut inner, Decision::Granted);
	}

	/// Выключает режим: снимает право записи, разрешения и ожидания.
	///
	/// Возвращает путь бэкапа, созданного при входе.
	pub fn leave(&self) -> Option<PathBuf> {
		let mut inner = self.lock();

		// Право записи снимается немедленно: взятые билеты недействительны.
		self.bump_epoch();

		inner.active = false;
		inner.since = None;
		inner.last_call = None;
		inner.extended_until = None;
		inner.read_all_since = None;
		inner.read_grants.clear();
		inner.write_grants.clear();
		inner.denied_at = None;
		inner.calls.clear();
		self.resolve_locked(&mut inner, Decision::AppUnavailable);

		inner.backup.take()
	}

	/// Снимок состояния для статуса и интерфейса.
	pub fn snapshot(&self) -> AiSnapshot {
		let inner = self.lock();

		AiSnapshot {
			active: inner.active,
			since: inner.since,
			backup: inner.backup.clone(),
			pending: inner.pending.clone(),
			grants: Self::grants_locked(&inner),
			calls: inner
				.calls
				.iter()
				.rev()
				.take(STATUS_CALLS_LIMIT)
				.cloned()
				.collect(),
			sessions: inner.sessions.values().cloned().collect(),
			idle_exit_at: Self::idle_exit_at_locked(&inner),
		}
	}

	/// Когда сработает автовыход, если режим активен.
	pub fn idle_exit_at(&self) -> Option<DateTime<Utc>> {
		Self::idle_exit_at_locked(&self.lock())
	}

	/// Момент автовыхода по данным режима.
	fn idle_exit_at_locked(inner: &AiInner) -> Option<DateTime<Utc>> {
		if !inner.active {
			return None;
		}

		let last = inner.last_call.or(inner.since)?;
		let idle = last + chrono::Duration::seconds(IDLE_TIMEOUT_SECS as i64);

		Some(match inner.extended_until {
			Some(extended) => idle.max(extended),
			None => idle,
		})
	}

	/// Пора ли выполнить автовыход по бездействию.
	pub fn should_auto_exit(&self) -> bool {
		self.idle_exit_at().is_some_and(|at| Utc::now() >= at)
	}

	/// Продлевает режим на две минуты («Продлить» в предупреждении).
	pub fn extend_idle(&self) {
		let mut inner = self.lock();

		inner.extended_until =
			Some(Utc::now() + chrono::Duration::seconds(IDLE_EXTEND_SECS as i64));
	}

	/// Записывает вызов в журнал и сдвигает таймер бездействия.
	pub fn record_call(&self, record: CallRecord) {
		let mut inner = self.lock();
		let now = record.at;

		inner.last_call = Some(now);

		if let Some(session) = inner
			.sessions
			.values_mut()
			.max_by_key(|session| session.connected_at)
		{
			session.last_call_at = Some(now);
		}

		inner.calls.push_back(record);

		while inner.calls.len() > CALL_LOG_LIMIT {
			inner.calls.pop_front();
		}
	}

	/// Регистрирует сессию клиента, возвращает её номер.
	pub fn register_session(&self, client: &str, version: &str) -> u64 {
		let mut inner = self.lock();
		let id = inner.next_session;
		inner.next_session += 1;

		inner.sessions.insert(
			id,
			Session {
				id,
				client: client.to_owned(),
				version: version.to_owned(),
				connected_at: Utc::now(),
				last_call_at: None,
			},
		);

		id
	}

	/// Удаляет сессию.
	pub fn unregister_session(&self, id: u64) {
		self.lock().sessions.remove(&id);
	}

	/// Время последней копии архива через MCP; `None` — копию можно делать.
	pub fn backup_due(&self, now: DateTime<Utc>) -> bool {
		self.lock()
			.last_backup
			.map(|at| (now - at).num_seconds() >= BACKUP_PAUSE_SECS as i64)
			.unwrap_or(true)
	}

	/// Запоминает время копии архива через MCP.
	pub fn mark_backup(&self, at: DateTime<Utc>) {
		self.lock().last_backup = Some(at);
	}

	/// Начинает ожидающий запрос.
	pub fn begin_request(&self, kind: PendingKind, reason: String, client: String) -> RequestStart {
		let mut inner = self.lock();

		if inner.pending.is_some() {
			return RequestStart::Busy;
		}

		let now = Utc::now();

		if let Some(denied) = inner.denied_at {
			let until = denied + chrono::Duration::seconds(DENY_PAUSE_SECS as i64);

			if now < until {
				return RequestStart::Pause((until - now).num_seconds().max(0) as u64);
			}
		}

		let id = inner.next_request;
		inner.next_request += 1;
		inner.last_decision = None;

		inner.pending = Some(PendingRequest {
			id,
			kind,
			reason,
			client,
			at: now,
		});

		RequestStart::Waiting(id)
	}

	/// Ждёт решения пользователя; по таймауту снимает запрос.
	pub fn wait_decision(&self, id: u64, timeout: Duration) -> Decision {
		let deadline = Utc::now() + chrono::Duration::seconds(timeout.as_secs() as i64);
		let mut inner = self.lock();

		loop {
			// Решение по этому запросу уже принято.
			if inner.pending.as_ref().map(|pending| pending.id) != Some(id) {
				return match inner.last_decision.take() {
					Some((decided_id, decision)) if decided_id == id => decision,
					_ => Decision::AppUnavailable,
				};
			}

			let now = Utc::now();

			if now >= deadline {
				inner.pending = None;

				return Decision::Timeout;
			}

			let wait = (deadline - now).to_std().unwrap_or(Duration::from_secs(1));
			let (next, _timeout) = self
				.decided
				.wait_timeout(inner, wait)
				.unwrap_or_else(PoisonError::into_inner);

			inner = next;
		}
	}

	/// Принимает решение по запросу и будит ожидающий поток.
	pub fn decide(&self, id: u64, decision: Decision) -> bool {
		let mut inner = self.lock();

		if inner.pending.as_ref().map(|pending| pending.id) != Some(id) {
			return false;
		}

		self.resolve_locked(&mut inner, decision);

		true
	}

	/// Завершает ожидающий запрос решением; вызывается под замком.
	fn resolve_locked(&self, inner: &mut AiInner, decision: Decision) {
		let Some(pending) = inner.pending.take() else {
			return;
		};

		match (decision, &pending.kind) {
			(Decision::Granted, PendingKind::Archive { entries, mode }) => {
				self.apply_grant_locked(inner, *mode, entries);
			}
			(Decision::Denied, _) => {
				inner.denied_at = Some(Utc::now());
			}
			_ => {}
		}

		inner.last_decision = Some((pending.id, decision));
		self.decided.notify_all();
	}

	/// Выдаёт разрешение на записи архива.
	pub fn grant(&self, mode: GrantMode, entries: &[String]) {
		let mut inner = self.lock();

		self.apply_grant_locked(&mut inner, mode, entries);
	}

	/// Применяет разрешение к данным режима.
	fn apply_grant_locked(&self, inner: &mut AiInner, mode: GrantMode, entries: &[String]) {
		let now = Utc::now();

		match mode {
			GrantMode::Read => {
				for entry in entries {
					if entry == "*" {
						inner.read_all_since = Some(now);
					} else if !entry.is_empty() {
						inner.read_grants.insert(entry.to_lowercase(), now);
					}
				}
			}
			GrantMode::Write => {
				for entry in entries {
					if entry == "*" || entry.is_empty() {
						continue;
					}

					inner.write_grants.insert(entry.to_lowercase(), now);
				}
			}
		}
	}

	/// Есть ли разрешение читать произвольные записи архива.
	pub fn can_read_all(&self) -> bool {
		self.lock().read_all_since.is_some()
	}

	/// Есть ли разрешение читать конкретную запись архива.
	pub fn can_read_entry(&self, archive_name: &str) -> bool {
		let inner = self.lock();

		inner.read_all_since.is_some()
			|| inner.read_grants.contains_key(&archive_name.to_lowercase())
	}

	/// Есть ли разрешение писать конкретную запись архива.
	pub fn can_write_entry(&self, archive_name: &str) -> bool {
		let inner = self.lock();

		inner
			.write_grants
			.contains_key(&archive_name.to_lowercase())
	}

	/// Отзывает разрешение: `mode` + имя записи; без имени — read-all или все.
	///
	/// Эпоху увеличивает только снятие разрешения на запись: отзыв несуществующего
	/// гранта не отменяет уже взятые билеты (план 16, §8).
	pub fn revoke(&self, mode: GrantMode, archive_name: Option<&str>) {
		let mut inner = self.lock();

		let revoked_write = match (mode, archive_name) {
			(GrantMode::Read, Some(name)) => {
				if name == "*" {
					inner.read_all_since = None;
				}

				inner.read_grants.remove(&name.to_lowercase());

				false
			}
			(GrantMode::Read, None) => {
				inner.read_all_since = None;
				inner.read_grants.clear();

				false
			}
			(GrantMode::Write, Some(name)) => {
				inner.write_grants.remove(&name.to_lowercase()).is_some()
			}
			(GrantMode::Write, None) => {
				inner.write_grants.clear();

				true
			}
		};

		if revoked_write {
			self.bump_epoch();
		}
	}

	/// Снимок выданных разрешений.
	pub fn grants(&self) -> Vec<GrantRecord> {
		Self::grants_locked(&self.lock())
	}

	/// Разрешения по данным режима.
	fn grants_locked(inner: &AiInner) -> Vec<GrantRecord> {
		let mut grants = Vec::new();

		if let Some(since) = inner.read_all_since {
			grants.push(GrantRecord {
				mode: GrantMode::Read,
				archive_name: "*".to_owned(),
				since,
			});
		}

		for (name, since) in &inner.read_grants {
			grants.push(GrantRecord {
				mode: GrantMode::Read,
				archive_name: name.clone(),
				since: *since,
			});
		}

		for (name, since) in &inner.write_grants {
			grants.push(GrantRecord {
				mode: GrantMode::Write,
				archive_name: name.clone(),
				since: *since,
			});
		}

		grants
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// Разрешение на запись записи архива.
	fn write_grant() -> PendingKind {
		PendingKind::Archive {
			entries: vec!["[media]\\classes\\_templates\\x.xml".to_owned()],
			mode: GrantMode::Write,
		}
	}

	#[test]
	fn режим_включается_и_выключается() {
		let state = AiState::new();
		let backup = PathBuf::from("C:/data/backups/initial_1.pak");

		assert!(!state.write_access());

		state.enter(Some(backup.clone()));

		assert!(state.write_access());
		assert_eq!(state.snapshot().backup, Some(backup.clone()));

		let taken = state.leave();

		assert!(!state.write_access());
		assert_eq!(taken, Some(backup));
	}

	#[test]
	fn запрос_будит_ожидающего() {
		let state = std::sync::Arc::new(AiState::new());
		let waiter = std::sync::Arc::clone(&state);

		let start = state.begin_request(
			PendingKind::Mode,
			"need torque change".to_owned(),
			"Claude Desktop".to_owned(),
		);
		let RequestStart::Waiting(id) = start else {
			panic!("запрос должен быть принят: {start:?}");
		};

		let handle = std::thread::spawn(move || waiter.wait_decision(id, Duration::from_secs(5)));
		let mut decided = false;

		for _ in 0..200 {
			if state.decide(id, Decision::Granted) {
				decided = true;
				break;
			}

			std::thread::sleep(Duration::from_millis(5));
		}

		assert!(decided, "ожидающий запрос зарегистрирован");
		assert_eq!(handle.join().expect("поток"), Decision::Granted);
	}

	#[test]
	fn второй_запрос_получает_busy() {
		let state = AiState::new();

		assert!(matches!(
			state.begin_request(PendingKind::Mode, String::new(), String::new()),
			RequestStart::Waiting(_)
		));
		assert_eq!(
			state.begin_request(PendingKind::Mode, String::new(), String::new()),
			RequestStart::Busy
		);
	}

	#[test]
	fn отказ_держит_паузу_и_разрешения_снимаются() {
		let state = AiState::new();

		state.grant(GrantMode::Read, &["*".to_owned()]);
		assert!(state.can_read_all());

		let RequestStart::Waiting(id) =
			state.begin_request(write_grant(), "reason".to_owned(), "client".to_owned())
		else {
			panic!("запрос принят");
		};

		assert!(state.decide(id, Decision::Denied));

		// Пауза отсчитывается от момента отказа: остаток может быть на секунду меньше.
		let RequestStart::Pause(remaining) =
			state.begin_request(PendingKind::Mode, String::new(), String::new())
		else {
			panic!("после отказа действует пауза");
		};

		assert!(
			remaining <= DENY_PAUSE_SECS && remaining + 2 >= DENY_PAUSE_SECS,
			"пауза около {DENY_PAUSE_SECS} с, получено {remaining}"
		);

		state.leave();
		assert!(!state.can_read_all());
	}

	#[test]
	fn разрешение_на_запись_касается_только_перечисленных_записей() {
		let state = AiState::new();
		let name = "[media]\\classes\\_templates\\x.xml".to_owned();

		assert!(!state.can_write_entry(&name));

		state.grant(GrantMode::Write, std::slice::from_ref(&name));

		assert!(state.can_write_entry(&name));
		assert!(state.can_write_entry(&name.to_uppercase()));
		assert!(!state.can_write_entry("[media]\\classes\\_templates\\y.xml"));

		state.revoke(GrantMode::Write, Some(&name));
		assert!(!state.can_write_entry(&name));
	}

	#[test]
	fn журнал_ограничен_и_последние_сверху() {
		let state = AiState::new();

		for index in 0..(CALL_LOG_LIMIT + 5) {
			state.record_call(CallRecord {
				at: Utc::now(),
				tool: format!("sxmle_tool_{index}"),
				target: None,
				ok: true,
				ms: 1,
				code: None,
			});
		}

		let calls = state.snapshot().calls;

		assert_eq!(calls.len(), STATUS_CALLS_LIMIT);
		assert_eq!(calls[0].tool, format!("sxmle_tool_{}", CALL_LOG_LIMIT + 4));
	}

	#[test]
	fn выход_отменяет_билет() {
		let state = AiState::new();

		state.enter(None);
		let ticket = state.authorize_write().expect("режим активен");

		state.leave();

		let error = ticket.ensure_mode(&state).expect_err("билет устарел");

		assert_eq!(error.code, crate::mcp::error::codes::AI_MODE_REQUIRED);
	}

	#[test]
	fn вход_отменяет_билет_прошлой_сессии() {
		let state = AiState::new();

		state.enter(None);
		let ticket = state.authorize_write().expect("режим активен");
		state.leave();
		state.enter(None);
		let error = ticket
			.ensure_mode(&state)
			.expect_err("билет прошлой сессии");

		assert_eq!(error.code, crate::mcp::error::codes::AI_MODE_REQUIRED);
	}

	#[test]
	fn отзыв_записи_отменяет_билет() {
		let state = AiState::new();
		let name = "[media]\\classes\\_templates\\x.xml".to_owned();

		state.enter(None);
		state.grant(GrantMode::Write, std::slice::from_ref(&name));
		let ticket = state
			.authorize_entry_write(&name)
			.expect("грант выдан поимённо");

		state.revoke(GrantMode::Write, Some(&name));

		let error = ticket
			.ensure_entry(&state, &name)
			.expect_err("билет устарел");

		assert_eq!(error.code, crate::mcp::error::codes::ACCESS_DENIED);
	}

	#[test]
	fn отзыв_несуществующего_гранта_не_отменяет_билет() {
		let state = AiState::new();
		let name = "[media]\\classes\\_templates\\x.xml".to_owned();

		state.enter(None);
		state.grant(GrantMode::Write, std::slice::from_ref(&name));
		let ticket = state
			.authorize_entry_write(&name)
			.expect("грант выдан поимённо");

		state.revoke(
			GrantMode::Write,
			Some("[media]\\classes\\_templates\\other.xml"),
		);

		ticket
			.ensure_entry(&state, &name)
			.expect("отзыв чужого гранта билет не отменяет");
	}

	#[test]
	fn grant_не_отменяет_билет() {
		let state = AiState::new();
		let name = "[media]\\classes\\_templates\\x.xml".to_owned();

		state.enter(None);
		let ticket = state.authorize_write().expect("режим активен");
		state.grant(GrantMode::Write, std::slice::from_ref(&name));

		ticket
			.ensure_mode(&state)
			.expect("выдача разрешения билет не отменяет");
	}

	#[test]
	fn authorize_без_режима_отклоняется() {
		let state = AiState::new();

		assert_eq!(
			state.authorize_write().expect_err("режим выключен").code,
			crate::mcp::error::codes::AI_MODE_REQUIRED
		);

		state.enter(None);

		assert_eq!(
			state
				.authorize_entry_write("[media]\\_templates\\x.xml")
				.expect_err("гранта нет")
				.code,
			crate::mcp::error::codes::ACCESS_DENIED
		);
	}
}
