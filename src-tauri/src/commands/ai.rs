//! Команды режима AI и MCP: статус, вход и выход, доступ к записям архива.
//!
//! Режим AI включает только человек из меню AI: в протоколе канала нет метода
//! включения (план 14, §4.4). Команды отдают DTO для интерфейса; журнал вызовов
//! и разрешения живут в [`crate::mcp::ai::AiState`].

use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use specta::Type;
use sxmle_app::archive;
use sxmle_app::backups;
use sxmle_app::documents::{DocumentInfo, SaveResult};
use sxmle_app::entries as app_entries;
use sxmle_app::integrity;
use sxmle_app::save::{SaveError, SaveReason, SaveRequest, SaveSession};
use tauri::{AppHandle, Manager, State};

use crate::commands::archive::{ArchiveStatusDto, emit_state};
use crate::commands::operations::OperationKind;
use crate::error::{AppResult, CommandError};
use crate::mcp::ai::{
	AiSnapshot, AiState, CallRecord, Decision, GrantMode, GrantRecord, PendingKind, PendingRequest,
	Session,
};
use crate::mcp::entries::invalidate_after_write;
use crate::save_progress::run_save;
use crate::state::AppState;
use crate::watcher::WatcherState;

/// Ожидающий решения запрос доступа.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AiPendingDto {
	/// Причина запроса простым текстом.
	pub reason: String,

	/// Время запроса (RFC 3339, UTC).
	pub at: String,

	/// Имя клиента.
	pub client: String,

	/// Вид запроса: `mode` или `archive`.
	pub kind: String,

	/// Записи архива в запросе доступа (только для `archive`, до 20; `*` — все).
	pub entries: Option<Vec<String>>,

	/// Режим доступа в запросе (`read`/`write`; только для `archive`).
	pub mode: Option<String>,
}

/// Выданное разрешение на записи архива.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AiGrantDto {
	/// Режим: `read` или `write`.
	pub mode: String,

	/// Имя записи; `*` — чтение любых записей.
	pub archive_name: String,

	/// Время выдачи (RFC 3339, UTC).
	pub since: String,
}

/// Запись журнала вызовов MCP.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AiCallDto {
	/// Время вызова (RFC 3339, UTC).
	pub at: String,

	/// Имя инструмента.
	pub tool: String,

	/// Цель вызова.
	pub target: Option<String>,

	/// Вызов завершился успешно.
	pub ok: bool,

	/// Длительность в миллисекундах.
	pub ms: u32,

	/// Код ошибки.
	pub code: Option<String>,
}

/// Подключённый MCP-клиент.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AiSessionDto {
	/// Имя клиента из `hello`.
	pub client: String,

	/// Версия клиента.
	pub version: String,

	/// Время подключения (RFC 3339, UTC).
	pub connected_at: String,

	/// Время последнего вызова (RFC 3339, UTC).
	pub last_call_at: Option<String>,
}

/// Статус режима AI и MCP для интерфейса.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AiStatusDto {
	/// MCP включён в настройках.
	pub mcp_enabled: bool,

	/// Режим AI активен (есть право записи).
	pub active: bool,

	/// Время включения режима (RFC 3339, UTC).
	pub since: Option<String>,

	/// Бэкап, созданный при входе.
	pub backup: Option<String>,

	/// Право записи (то же, что активный режим).
	pub write_access: bool,

	/// Ожидающий решения запрос.
	pub pending: Option<AiPendingDto>,

	/// Выданные разрешения архива.
	pub grants: Vec<AiGrantDto>,

	/// Последние 100 вызовов, новые первыми.
	pub calls: Vec<AiCallDto>,

	/// Подключённые клиенты.
	pub sessions: Vec<AiSessionDto>,

	/// Несохранённые документы.
	pub dirty: Vec<DocumentInfo>,

	/// Все открытые документы: интерфейс блокирует вход при открытом редакторе.
	pub open_documents: Vec<DocumentInfo>,

	/// Идущая длительная операция; `null` — операций нет.
	pub operation: Option<OperationKind>,

	/// Когда сработает автовыход из режима.
	pub idle_exit_at: Option<String>,
}

/// Отчёт о выходе из режима AI.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AiExitReportDto {
	/// Сохранённые документы.
	pub saved: Vec<SaveResult>,

	/// Сохранённые записи архива.
	pub entries_saved: u32,

	/// Сколько документов и записей отменено.
	pub discarded: u32,

	/// Бэкап, созданный при входе.
	pub backup: Option<String>,

	/// Записи архива, чьи файлы не удалось вернуть к содержимому архива.
	pub leftover: Vec<String>,

	/// Состояние архива после выхода.
	pub archive: ArchiveStatusDto,
}

/// Данные для подключения MCP-клиента.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AiSetupDto {
	/// Путь к исполняемому файлу программы.
	pub exe_path: String,

	/// Аргументы запуска сервера.
	pub args: Vec<String>,

	/// Каталог данных программы.
	pub data_root: String,

	/// Путь к `initial.pak`.
	pub archive_path: Option<String>,

	/// MCP включён в настройках.
	pub mcp_enabled: bool,
}

/// Предусловия входа в режим AI (план 14, §4.5).
///
/// Чистые данные, без обращений к Tauri: так проверка тестируется отдельно от
/// состояния приложения. Отпечаток архива проверяется после неё — это чтение
/// central directory.
#[derive(Debug, Clone, Copy, Default)]
struct EnterFacts {
	/// MCP включён в настройках.
	mcp_enabled: bool,

	/// Идёт длительная операция.
	operation_running: bool,

	/// Сколько документов открыто в реестре.
	open_documents: usize,

	/// Сколько документов имеет несохранённые правки.
	dirty_documents: usize,

	/// В конфигурации выбран `initial.pak`.
	archive_selected: bool,

	/// `mainTemp` распакован.
	unpacked: bool,
}

/// Проверяет предусловия входа; ошибка — `conflict` с конкретной причиной.
fn check_enter(facts: EnterFacts) -> AppResult<()> {
	if !facts.mcp_enabled {
		return Err(CommandError::conflict(
			"MCP-сервер выключен в настройках: включите его и перезапустите программу",
		));
	}

	if facts.operation_running {
		return Err(CommandError::conflict(
			"идёт длительная операция: дождитесь её окончания и повторите вход",
		));
	}

	if facts.dirty_documents > 0 {
		return Err(CommandError::conflict(
			"есть несохранённые документы: сохраните или закройте их до входа в режим AI",
		));
	}

	if facts.open_documents > 0 {
		return Err(CommandError::conflict(
			"есть открытые документы: закройте редактор до входа в режим AI",
		));
	}

	if !facts.archive_selected || !facts.unpacked {
		return Err(CommandError::conflict(
			"архив не распакован: сначала распакуйте файлы игры в программе",
		));
	}

	Ok(())
}

/// Статус режима AI; архив не читается, поэтому дёшево опрашивать.
#[tauri::command]
#[specta::specta]
pub async fn ai_status(state: State<'_, AppState>) -> AppResult<AiStatusDto> {
	Ok(status_dto(&state))
}

/// Входит в режим AI: бэкап, блокировка интерфейса, право записи.
///
/// Порядок §4.5: предусловия → датированный бэкап → watcher выключен, реестр
/// документов и кэш шаблонов очищены → флаг режима. Запущенная игра вход не
/// блокирует: сохранение само вернёт `archiveLocked`. Повторный вызов при
/// активном режиме продлевает автовыход (кнопка «Продлить»).
#[tauri::command]
#[specta::specta]
pub async fn ai_enter(app: AppHandle, state: State<'_, AppState>) -> AppResult<AiStatusDto> {
	if state.ai().is_active() {
		state.ai().extend_idle();

		return Ok(status_dto(&state));
	}

	let config = state.config();
	let (open_documents, dirty_documents) = {
		let documents = state.documents();

		(documents.list().len(), documents.dirty().len())
	};
	let facts = EnterFacts {
		mcp_enabled: config.ai_mcp,
		operation_running: state.operation().kind().is_some(),
		open_documents,
		dirty_documents,
		archive_selected: config.initial_path.is_some(),
		unpacked: state.paths().main_temp().is_dir(),
	};

	if let Err(error) = check_enter(facts) {
		// Ожидающий запрос доступа не должен висеть до таймаута: вход не удался.
		deny_mode_pending(state.ai());

		return Err(error);
	}

	let keep = usize::from(config.backup_limit);
	let Some(archive_path) = config.initial_path.clone() else {
		deny_mode_pending(state.ai());

		return Err(CommandError::conflict(
			"архив не выбран: распакуйте файлы игры",
		));
	};

	// Отпечаток проверяется до бэкапа: в изменившийся архив писать всё равно нельзя.
	let store = state.paths().archive_fingerprint();
	let fingerprinted = archive_path.clone();
	let fingerprint_archive = state.archive_arc();
	let fingerprint = tauri::async_runtime::spawn_blocking(move || {
		let _guard = fingerprint_archive.guard();
		integrity::require_unchanged(Path::new(&fingerprinted), &store)
	})
	.await
	.map_err(CommandError::internal)?;

	if let Err(error) = fingerprint {
		deny_mode_pending(state.ai());

		return Err(CommandError::conflict(format!(
			"архив изменился или не проверен: перечитайте архив ({error})"
		)));
	}

	let source = PathBuf::from(&archive_path);
	let folder = state.paths().backup_folder();
	let backup_archive = state.archive_arc();
	let backup = tauri::async_runtime::spawn_blocking(move || {
		let _guard = backup_archive.guard();
		let backup = backups::create_now(&source, &folder).map_err(CommandError::from)?;
		let (removed, failed) = backups::prune(&folder, keep);

		if !failed.is_empty() {
			eprintln!(
				"копия {} создана, старые копии удалить не удалось: {failed:?}",
				backup.name
			);
		} else if !removed.is_empty() {
			eprintln!("удалены старые копии архива: {removed:?}");
		}

		Ok::<_, CommandError>(backup.path)
	})
	.await
	.map_err(CommandError::internal)?;

	let backup = match backup {
		Ok(path) => path,
		Err(error) => {
			deny_mode_pending(state.ai());

			return Err(error);
		}
	};

	// Watcher выключен, документы закрыты: агент работает без реестра редактора.
	if let Some(watcher) = app.try_state::<WatcherState>() {
		let _ = watcher.stop();
	}

	state.documents().clear();
	state.ai().enter(Some(backup));

	Ok(status_dto(&state))
}

/// Выходит из режима AI: сохраняет или отменяет несохранённые правки.
#[tauri::command]
#[specta::specta]
pub async fn ai_exit(
	app: AppHandle,
	state: State<'_, AppState>,
	save_dirty: bool,
) -> AppResult<AiExitReportDto> {
	exit_mode(&app, &state, save_dirty).await
}

/// Данные подключения MCP-клиента: путь к exe и аргументы.
#[tauri::command]
#[specta::specta]
pub fn ai_setup(state: State<'_, AppState>) -> AppResult<AiSetupDto> {
	let config = state.config();
	let exe_path = std::env::current_exe().map_err(CommandError::io)?;

	Ok(AiSetupDto {
		exe_path: exe_path.to_string_lossy().into_owned(),
		args: vec!["--mcp".to_owned()],
		data_root: state.paths().data_root.to_string_lossy().into_owned(),
		archive_path: config.initial_path,
		mcp_enabled: config.ai_mcp,
	})
}

/// Отклоняет ожидающий запрос доступа.
#[tauri::command]
#[specta::specta]
pub fn ai_deny(state: State<'_, AppState>) -> AppResult<AiStatusDto> {
	deny_pending(state.ai());

	Ok(status_dto(&state))
}

/// Разрешает ожидающий запрос доступа (кнопка «Разрешить» в диалоге).
///
/// `remember` — галочка «Больше не спрашивать»: для запроса на чтение она
/// расширяет разрешение до чтения любых записей. Записи на запись решение
/// выдаёт само (`AiState::decide`), а разрешения живут до выхода из режима.
/// Без ожидающего запроса команда ничего не меняет и возвращает статус.
#[tauri::command]
#[specta::specta]
pub fn ai_approve(state: State<'_, AppState>, remember: Option<bool>) -> AppResult<AiStatusDto> {
	approve_pending(state.ai(), remember.unwrap_or(false));

	Ok(status_dto(&state))
}

/// Отзывает разрешение на записи архива.
///
/// Отзыв разрешения на запись сразу отбрасывает несохранённую правку записи
/// (§4.14): режим уже без права писать её, и очередь не должна пережить отзыв.
/// Очистка идёт под охранником операции: идущее сохранение не должно пережить
/// отзыв со снимком очереди (план 16, §3.1, этап 3).
#[tauri::command]
#[specta::specta]
pub fn ai_revoke(
	state: State<'_, AppState>,
	mode: String,
	archive_name: Option<String>,
) -> AppResult<AiStatusDto> {
	// Захват — только как охранник: `run` не вызывается, отзыв не сохраняет.
	let _session = begin_operation(&state)?;
	let mode = revoke_grants(state.ai(), &mode, archive_name.as_deref())?;

	if mode == GrantMode::Write {
		let main_temp = state.paths().main_temp();
		let main_temp = main_temp.is_dir().then_some(main_temp.as_path());
		let names = archive_name.as_ref().map(|name| vec![name.clone()]);
		let report = {
			let mut documents = state.documents();

			app_entries::discard_pending(documents.pending_mut(), main_temp, names.as_deref())
		};

		for name in &report.restored {
			invalidate_after_write(&state, name);
		}

		review_leftovers(&report.leftover);
	}

	Ok(status_dto(&state))
}

/// Занимает операцию для отзыва, отмены и выхода из режима AI.
///
/// Охранник живёт, пока жив `SaveSession`: сохранение и отзыв/выход
/// взаимоисключающие (план 16, §3.1).
fn begin_operation(state: &AppState) -> AppResult<Arc<SaveSession<AppState>>> {
	match SaveSession::begin(state, SaveReason::ExitAi) {
		Ok(session) => Ok(Arc::new(session)),
		Err(SaveError::Busy) => Err(CommandError::conflict("дождитесь окончания операции")),
		Err(other) => Err(other.into()),
	}
}

/// Результат закрытия сессии AI: режим снят, реестр и очередь очищены.
struct ClosedSession {
	/// Бэкап, созданный при входе.
	backup: Option<PathBuf>,

	/// Сколько записей архива осталось в очереди и было отменено.
	pending_discarded: u32,

	/// Записи, чьи файлы не удалось вернуть к содержимому архива.
	leftover: Vec<String>,
}

/// Снимает режим AI и очищает реестр документов и очередь записей.
///
/// Вызывается под охранником операции: пока идёт выход, сохранение не начнётся,
/// а запоздавший MCP-вызов не зарегистрирует документ и не пополнит очередь.
/// Порядок «снять режим → очистить» фиксируется тестом.
fn close_ai_session(state: &AppState) -> ClosedSession {
	let backup = state.ai().leave();
	let main_temp = state.paths().main_temp();
	let main_temp = main_temp.is_dir().then_some(main_temp.as_path());
	let report = {
		let mut documents = state.documents();
		// «Снять режим → отменить остаток → очистить реестр»: порядок держится
		// тестом `выход_держит_операцию_до_очистки_реестра`.
		let report = app_entries::discard_pending(documents.pending_mut(), main_temp, None);

		// `Documents::clear` чистит только реестр: очередь отменена выше.
		documents.clear();

		report
	};

	// Восстановленный файл снова архивный: кэши перестраиваются по нему.
	for name in &report.restored {
		invalidate_after_write(state, name);
	}

	ClosedSession {
		backup,
		pending_discarded: report.discarded,
		leftover: report.leftover,
	}
}

/// Выход из режима AI: общий сценарий команды и автовыхода по бездействию.
///
/// Операция занимается всегда, в том числе в ветке «Отменить изменения»: пока
/// идёт выход, ни одно сохранение не начнётся, а режим снимается под
/// охранником (план 16, §3.1). При ошибке сохранения режим всё равно
/// выключается, а документы остаются в памяти: пользователь может сохранить их
/// вручную (§4.7).
pub(crate) async fn exit_mode(
	app: &AppHandle,
	state: &AppState,
	save_dirty: bool,
) -> AppResult<AiExitReportDto> {
	let dirty = state.documents().dirty();
	let dirty_count = dirty.len();
	let pending_before = state.documents().pending().count();
	// Сохранять нужно и `pending`-записи архива без dirty-документов: иначе
	// «Сохранить и выйти» молча отменил бы правки `sxmle_write_entry`.
	let save = save_dirty && (dirty_count > 0 || pending_before > 0);
	// Охранник берётся до выхода из режима: между снятием флага и сохранением
	// не должна начаться другая операция. Сессия живёт до очистки реестра.
	let session = begin_operation(state)?;

	let save_result = if save {
		Some(
			run_save(
				app,
				state,
				Arc::clone(&session),
				SaveRequest {
					documents: dirty,
					force_rebuild: false,
				},
			)
			.await,
		)
	} else {
		None
	};

	// Режим снимается и реестр чистится, пока операция занята: запоздавшее
	// MCP-сохранение не стартует после `leave` и не переживёт очистку.
	let closed = close_ai_session(state);

	let (saved, entries_saved): (Vec<SaveResult>, u32) = match save_result {
		Some(result) => {
			let outcome = result?;

			// Сценарий сам забирает сохранённые записи архива из очереди: их имена
			// приходят в `pending_saved`, остаток очередь выход отменяет.
			(outcome.saved, outcome.pending_saved.len() as u32)
		}
		None => (Vec::new(), 0),
	};

	let pending_discarded = closed.pending_discarded;
	let discarded = if save_dirty {
		dirty_count.saturating_sub(saved.len()) as u32 + pending_discarded
	} else {
		(dirty_count + pending_before) as u32
	};
	let archive = current_archive_status(state).await?;

	review_leftovers(&closed.leftover);
	drop(session);

	emit_state(app, archive.state);

	Ok(AiExitReportDto {
		saved,
		entries_saved,
		discarded,
		backup: closed.backup.map(path_string),
		leftover: closed.leftover,
		archive,
	})
}

/// Пишет в лог имена записей, чей файл не удалось вернуть к архиву.
///
/// В DTO выхода `leftover` уходит, у `ai_revoke` поля нет — остаточный риск
/// фиксируется в `docs/limits.md` (план 16, §8).
fn review_leftovers(leftover: &[String]) {
	if leftover.is_empty() {
		return;
	}

	eprintln!("не удалось восстановить файлы отменённых записей архива: {leftover:?}");
}

/// DTO статуса из снимка состояния (чистая функция — тестируется без Tauri).
fn status_dto(state: &AppState) -> AiStatusDto {
	let snapshot = state.ai().snapshot();
	let mcp_enabled = state.config().ai_mcp;
	let operation = state.operation().kind();
	let (open_documents, dirty) = {
		let documents = state.documents();

		(documents.list(), documents.dirty())
	};

	status_from(snapshot, mcp_enabled, operation, open_documents, dirty)
}

/// Собирает DTO статуса из снимка и документов реестра.
fn status_from(
	snapshot: AiSnapshot,
	mcp_enabled: bool,
	operation: Option<OperationKind>,
	open_documents: Vec<DocumentInfo>,
	dirty: Vec<DocumentInfo>,
) -> AiStatusDto {
	let active = snapshot.active;

	AiStatusDto {
		mcp_enabled,
		active,
		since: timestamp_opt(snapshot.since),
		backup: snapshot.backup.map(path_string),
		write_access: active,
		pending: snapshot.pending.map(pending_dto),
		grants: snapshot.grants.into_iter().map(grant_dto).collect(),
		calls: snapshot.calls.into_iter().map(call_dto).collect(),
		sessions: snapshot.sessions.into_iter().map(session_dto).collect(),
		dirty,
		open_documents,
		operation,
		idle_exit_at: timestamp_opt(snapshot.idle_exit_at),
	}
}

/// Текущее состояние архива для отчёта о выходе: чтение под замком архива.
async fn current_archive_status(state: &AppState) -> AppResult<ArchiveStatusDto> {
	let config = state.config();
	let shown = config.initial_path.clone();
	let archive_path = config.initial_path.map(PathBuf::from);
	let paths = state.paths().clone();
	let edited_count = state.library().edited().len() as u32;
	let previous_initial = paths.backup_initial_data().is_dir();
	let archive = state.archive_arc();

	let (status, writable, game_running) = tauri::async_runtime::spawn_blocking(move || {
		let _guard = archive.guard();
		let status = integrity::check(archive_path.as_deref(), &paths.archive_fingerprint());
		let writable = archive_path
			.as_deref()
			.filter(|file| file.is_file())
			.is_some_and(archive::writable);
		let game_running = sxmle_app::game::running();

		(status, writable, game_running)
	})
	.await
	.map_err(CommandError::internal)?;

	Ok(ArchiveStatusDto {
		path: shown,
		state: status.state,
		previous_initial,
		edited_count,
		marker_present: status.marker_present,
		writable,
		game_running,
	})
}

/// Снимает ожидающий запрос решением «Отклонено»; `false` — запроса не было.
fn deny_pending(ai: &AiState) -> bool {
	match ai.snapshot().pending {
		Some(pending) => ai.decide(pending.id, Decision::Denied),
		None => false,
	}
}

/// Отклоняет только запрос включения режима.
///
/// Неудачный `ai_enter` не должен трогать запрос на доступ к записям архива:
/// его решает пользователь отдельным диалогом `ai_approve`/`ai_deny`.
fn deny_mode_pending(ai: &AiState) -> bool {
	let Some(pending) = ai.snapshot().pending else {
		return false;
	};

	if !matches!(pending.kind, PendingKind::Mode) {
		return false;
	}

	ai.decide(pending.id, Decision::Denied)
}

/// Разрешает ожидающий запрос; `remember` расширяет чтение до любых записей.
///
/// Возвращает `false`, если ожидающего запроса не было. Для запроса режима
/// решение только будит ожидающий вызов: сам режим включает `ai_enter`.
fn approve_pending(ai: &AiState, remember: bool) -> bool {
	let Some(pending) = ai.snapshot().pending else {
		return false;
	};

	if !ai.decide(pending.id, Decision::Granted) {
		return false;
	}

	// «Больше не спрашивать» на чтение — разрешение на любые записи архива.
	if remember
		&& matches!(
			pending.kind,
			PendingKind::Archive {
				mode: GrantMode::Read,
				..
			}
		) {
		ai.grant(GrantMode::Read, &["*".to_owned()]);
	}

	true
}

/// Отзывает разрешение: `read` без имени — read-all, с именем — конкретную
/// запись; `write` — одну запись или все разрешения на запись.
///
/// Возвращает разобранный режим: вызывающему нужно знать, отзывается ли запись.
fn revoke_grants(ai: &AiState, mode: &str, archive_name: Option<&str>) -> AppResult<GrantMode> {
	let mode = parse_grant_mode(mode)?;

	ai.revoke(mode, archive_name);

	Ok(mode)
}

/// Режим разрешения из строки команды.
fn parse_grant_mode(mode: &str) -> AppResult<GrantMode> {
	match mode {
		"read" => Ok(GrantMode::Read),
		"write" => Ok(GrantMode::Write),
		other => Err(CommandError::invalid_argument(format!(
			"неизвестный режим разрешения: {other} (допустимо read или write)"
		))),
	}
}

/// DTO ожидающего запроса.
fn pending_dto(pending: PendingRequest) -> AiPendingDto {
	let (entries, mode) = match &pending.kind {
		PendingKind::Mode => (None, None),
		PendingKind::Archive { entries, mode } => {
			(Some(entries.clone()), Some(mode.as_str().to_owned()))
		}
	};

	AiPendingDto {
		reason: pending.reason,
		at: timestamp(pending.at),
		client: pending.client,
		kind: pending.kind.as_str().to_owned(),
		entries,
		mode,
	}
}

/// DTO выданного разрешения.
fn grant_dto(grant: GrantRecord) -> AiGrantDto {
	AiGrantDto {
		mode: grant.mode.as_str().to_owned(),
		archive_name: grant.archive_name,
		since: timestamp(grant.since),
	}
}

/// DTO записи журнала вызовов.
fn call_dto(record: CallRecord) -> AiCallDto {
	AiCallDto {
		at: timestamp(record.at),
		tool: record.tool,
		target: record.target,
		ok: record.ok,
		ms: record.ms.min(u64::from(u32::MAX)) as u32,
		code: record.code,
	}
}

/// DTO подключённого клиента.
fn session_dto(session: Session) -> AiSessionDto {
	AiSessionDto {
		client: session.client,
		version: session.version,
		connected_at: timestamp(session.connected_at),
		last_call_at: timestamp_opt(session.last_call_at),
	}
}

/// Время в RFC 3339, UTC и `Z` (как в DTO интерфейса).
fn timestamp(at: DateTime<Utc>) -> String {
	at.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// Время в RFC 3339 или `None`.
fn timestamp_opt(at: Option<DateTime<Utc>>) -> Option<String> {
	at.map(timestamp)
}

/// Путь в виде строки для webview.
fn path_string(path: PathBuf) -> String {
	path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
	use chrono::TimeZone;
	use sxmle_app::documents::DocumentKind;

	use super::*;
	use crate::mcp::ai::PendingKind;

	/// Время тестов: фиксированное, чтобы строки DTO были предсказуемы.
	fn at() -> DateTime<Utc> {
		Utc.with_ymd_and_hms(2026, 12, 6, 10, 0, 0)
			.single()
			.expect("корректное время")
	}

	/// Несохранённый документ для статуса.
	fn document() -> DocumentInfo {
		DocumentInfo {
			doc_id: "doc-1".to_owned(),
			kind: DocumentKind::Truck,
			name: "ank_mk38".to_owned(),
			path: "C:/data/mainTemp/[media]/classes/trucks/ank_mk38.xml".to_owned(),
			archive_name: "[media]\\classes\\trucks\\ank_mk38.xml".to_owned(),
			dlc: None,
			mod_name: None,
			revision: 3,
			dirty: true,
		}
	}

	/// Снимок активного режима с запросом, разрешением, вызовом и клиентом.
	fn snapshot() -> AiSnapshot {
		AiSnapshot {
			active: true,
			since: Some(at()),
			backup: Some(PathBuf::from("C:/data/backups/initial_1.pak")),
			pending: Some(PendingRequest {
				id: 7,
				kind: PendingKind::Mode,
				reason: "need write access".to_owned(),
				client: "Claude Desktop".to_owned(),
				at: at(),
			}),
			grants: vec![GrantRecord {
				mode: GrantMode::Read,
				archive_name: "*".to_owned(),
				since: at(),
			}],
			calls: vec![CallRecord {
				at: at(),
				tool: "sxmle_status".to_owned(),
				target: None,
				ok: true,
				ms: 25,
				code: None,
			}],
			sessions: vec![Session {
				id: 1,
				client: "Claude Desktop".to_owned(),
				version: "0.7.30".to_owned(),
				connected_at: at(),
				last_call_at: Some(at()),
			}],
			idle_exit_at: Some(at()),
		}
	}

	#[test]
	fn вход_без_предусловий_отклоняется_причинами() {
		let ready = EnterFacts {
			mcp_enabled: true,
			operation_running: false,
			open_documents: 0,
			dirty_documents: 0,
			archive_selected: true,
			unpacked: true,
		};

		assert!(check_enter(ready).is_ok());

		let cases = [
			(
				EnterFacts {
					mcp_enabled: false,
					..ready
				},
				"MCP",
			),
			(
				EnterFacts {
					operation_running: true,
					..ready
				},
				"операция",
			),
			(
				EnterFacts {
					dirty_documents: 1,
					..ready
				},
				"несохранённые",
			),
			(
				EnterFacts {
					open_documents: 1,
					..ready
				},
				"открытые",
			),
			(
				EnterFacts {
					archive_selected: false,
					..ready
				},
				"распакован",
			),
			(
				EnterFacts {
					unpacked: false,
					..ready
				},
				"распакован",
			),
		];

		for (facts, fragment) in cases {
			let error = check_enter(facts).expect_err("предусловие нарушено");

			assert_eq!(error.code, crate::error::ErrorCode::Conflict);
			assert!(
				error.message.contains(fragment),
				"сообщение {:?} содержит {fragment:?}",
				error.message
			);
		}
	}

	#[test]
	fn статус_отдаёт_снимок_и_документы() {
		let dto = status_from(
			snapshot(),
			true,
			Some(OperationKind::SaveDocuments),
			vec![document()],
			vec![document()],
		);

		assert!(dto.mcp_enabled);
		assert!(dto.active);
		assert!(dto.write_access);
		assert_eq!(dto.operation, Some(OperationKind::SaveDocuments));
		assert_eq!(dto.since.as_deref(), Some("2026-12-06T10:00:00Z"));
		assert_eq!(dto.backup.as_deref(), Some("C:/data/backups/initial_1.pak"));
		assert_eq!(
			dto.pending.as_ref().map(|pending| pending.kind.as_str()),
			Some("mode")
		);
		assert_eq!(
			dto.pending.as_ref().map(|pending| pending.client.as_str()),
			Some("Claude Desktop")
		);
		// Запрос режима не несёт записей архива и режима доступа.
		assert_eq!(
			dto.pending
				.as_ref()
				.and_then(|pending| pending.entries.as_ref()),
			None
		);
		assert_eq!(
			dto.pending
				.as_ref()
				.and_then(|pending| pending.mode.as_ref()),
			None
		);
		assert_eq!(dto.grants.len(), 1);
		assert_eq!(dto.grants[0].mode, "read");
		assert_eq!(dto.grants[0].archive_name, "*");
		assert_eq!(dto.calls.len(), 1);
		assert_eq!(dto.calls[0].ms, 25);
		assert_eq!(dto.sessions.len(), 1);
		assert_eq!(dto.sessions[0].client, "Claude Desktop");
		assert_eq!(dto.dirty.len(), 1);
		assert_eq!(dto.open_documents.len(), 1);
		assert_eq!(dto.idle_exit_at.as_deref(), Some("2026-12-06T10:00:00Z"));
	}

	#[test]
	fn запрос_доступа_архива_отдаёт_записи_и_режим() {
		let mut snapshot = snapshot();
		let entry = "[media]\\classes\\_templates\\x.xml".to_owned();

		snapshot.pending = Some(PendingRequest {
			id: 8,
			kind: PendingKind::Archive {
				entries: vec![entry.clone()],
				mode: GrantMode::Write,
			},
			reason: "edit templates".to_owned(),
			client: "MCP client".to_owned(),
			at: at(),
		});

		let dto = status_from(snapshot, true, None, Vec::new(), Vec::new());
		let pending = dto.pending.expect("запрос в статусе");

		assert_eq!(pending.kind, "archive");
		assert_eq!(pending.mode.as_deref(), Some("write"));
		assert_eq!(pending.entries, Some(vec![entry]));
	}

	#[test]
	fn выключенный_режим_не_даёт_права_и_без_запроса() {
		let mut snapshot = snapshot();
		snapshot.active = false;
		snapshot.since = None;
		snapshot.backup = None;
		snapshot.pending = None;
		snapshot.grants.clear();
		snapshot.idle_exit_at = None;

		let dto = status_from(snapshot, false, None, Vec::new(), Vec::new());

		assert!(!dto.active);
		assert!(!dto.write_access);
		assert!(!dto.mcp_enabled);
		assert!(dto.operation.is_none());
		assert!(dto.pending.is_none());
		assert!(dto.grants.is_empty());
		assert!(dto.dirty.is_empty());
		assert!(dto.open_documents.is_empty());
		assert!(dto.idle_exit_at.is_none());
	}

	#[test]
	fn отказ_снимает_ожидающий_запрос() {
		let ai = AiState::new();

		ai.begin_request(
			PendingKind::Mode,
			"need write".to_owned(),
			"MCP client".to_owned(),
		);

		assert!(deny_pending(&ai));
		assert!(ai.snapshot().pending.is_none());
		assert!(!deny_pending(&ai), "повторный отказ: запроса уже нет");
	}

	#[test]
	fn разрешение_запроса_выдаёт_доступ_и_расширяет_чтение() {
		let entry = "[media]\\classes\\_templates\\x.xml".to_owned();

		let write = AiState::new();
		write.begin_request(
			PendingKind::Archive {
				entries: vec![entry.clone()],
				mode: GrantMode::Write,
			},
			"edit".to_owned(),
			"client".to_owned(),
		);

		assert!(approve_pending(&write, false));
		assert!(write.can_write_entry(&entry));
		assert!(!write.can_read_all());
		assert!(write.snapshot().pending.is_none());

		// Запрос на чтение конкретной записи: без галочки — только эта запись.
		let read = AiState::new();
		read.begin_request(
			PendingKind::Archive {
				entries: vec![entry.clone()],
				mode: GrantMode::Read,
			},
			String::new(),
			String::new(),
		);

		assert!(approve_pending(&read, false));
		assert!(read.can_read_entry(&entry));
		assert!(!read.can_read_all());

		// «Больше не спрашивать» на чтение расширяет до любых записей.
		let remembered = AiState::new();
		remembered.begin_request(
			PendingKind::Archive {
				entries: vec![entry],
				mode: GrantMode::Read,
			},
			String::new(),
			String::new(),
		);

		assert!(approve_pending(&remembered, true));
		assert!(remembered.can_read_all());
	}

	#[test]
	fn разрешение_без_запроса_ничего_не_делает() {
		let ai = AiState::new();

		assert!(!approve_pending(&ai, true));
		assert!(!ai.can_read_all());
	}

	#[test]
	fn отзыв_разрешений_идёт_по_режиму() {
		let ai = AiState::new();
		let entry = "[media]\\classes\\_templates\\x.xml".to_owned();

		ai.grant(GrantMode::Read, &["*".to_owned()]);
		ai.grant(GrantMode::Write, std::slice::from_ref(&entry));
		assert!(ai.can_read_all());
		assert!(ai.can_write_entry(&entry));

		revoke_grants(&ai, "read", None).expect("чтение отзывается");
		assert!(!ai.can_read_all());
		assert!(
			ai.can_write_entry(&entry),
			"отзыв чтения не трогает разрешения на запись"
		);

		revoke_grants(&ai, "write", Some(&entry)).expect("запись отзывается");
		assert!(!ai.can_write_entry(&entry));

		let error = revoke_grants(&ai, "all", None).expect_err("неизвестный режим");

		assert_eq!(error.code, crate::error::ErrorCode::InvalidArgument);
	}

	#[test]
	fn выход_держит_операцию_до_очистки_реестра() {
		let dir = std::env::temp_dir().join(format!("sxmle-exit-session-{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&dir);
		std::fs::create_dir_all(&dir).expect("каталог теста");

		let state = AppState::new(sxmle_app::paths::Paths {
			root: dir.clone(),
			data_root: dir.clone(),
			mode: sxmle_app::paths::DataMode::Installed,
		});

		state.ai().enter(None);
		state
			.documents()
			.pending_mut()
			.add(sxmle_app::documents::PendingEntry::new(
				"[media]\\classes\\_templates\\trucks.xml",
				b"<_templates />".to_vec(),
				"utf-8",
			));

		// Операция занята выходом: пока охранник жив, второе сохранение/выход
		// получает conflict.
		let session =
			SaveSession::<AppState>::begin(&state, SaveReason::ExitAi).expect("операция свободна");

		let closed = close_ai_session(&state);

		assert!(!state.ai().is_active(), "режим снят");
		assert!(state.documents().pending().is_empty(), "очередь очищена");
		assert_eq!(closed.pending_discarded, 1);

		let error = match begin_operation(&state) {
			Ok(_) => panic!("операция занята выходом"),
			Err(error) => error,
		};

		assert_eq!(error.code, crate::error::ErrorCode::Conflict);

		drop(session);

		let free = begin_operation(&state).expect("после выхода операция свободна");

		drop(free);

		let _ = std::fs::remove_dir_all(&dir);
	}
}
