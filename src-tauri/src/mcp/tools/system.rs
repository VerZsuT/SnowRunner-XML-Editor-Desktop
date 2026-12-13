//! Служебные инструменты MCP: статус, доступ к записи, бэкап, сессии.
//!
//! `sxmle_status` даёт агенту всё для плана (план 14, §7.2): режим AI, право
//! записи, состояние архива, открытые документы, моды и клиентов.
//! `sxmle_request_write_access` — блокирующий запрос: вызов ждёт решения
//! пользователя и не требует опроса (§4.8). `sxmle_backup`/`sxmle_list_backups`
//! работают с датированными копиями архива, как кнопки интерфейса.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Value, json};
use sxmle_app::archive;
use sxmle_app::backups;
use sxmle_app::integrity::{self, ArchiveState};
use sxmle_app::locks::ArchiveService;
use sxmle_app::mods::ModEntry;
use sxmle_app::paths::DataMode;
use tauri::{AppHandle, Manager, UserAttentionType};

use super::{ToolDef, ToolFuture, blocking, object_schema, optional_string};
use crate::mcp::ai::{
	AiSnapshot, AiState, BACKUP_PAUSE_SECS, Decision, PendingKind, REQUEST_TIMEOUT_SECS,
	RequestStart,
};
use crate::mcp::error::{ToolError, codes};
use crate::state::AppState;

/// Предел длины причины запроса в диалоге пользователя.
const REASON_LIMIT: usize = 300;

/// Описания служебных инструментов.
pub fn defs() -> Vec<ToolDef> {
	vec![
		ToolDef {
			name: "sxmle_status",
			title: "Editor status",
			description: "Report the app state for planning: MCP availability, AI mode and write access, archive availability, game data mode, open and unsaved documents, installed mods and connected clients. Call it first - it changes nothing and does not re-read the archive. Check `archive.writable` before saving: while SnowRunner is running the archive cannot be rebuilt.",
			schema: no_arguments,
			write: false,
			handler: status,
		},
		ToolDef {
			name: "sxmle_request_write_access",
			title: "Request write access",
			description: "Ask the user to enable AI mode and wait for the decision (up to 90 seconds). Call it when a write tool returns `aiModeRequired`; the app shows the request to the user and waits for the answer. Returns `granted: true` once write access is on, otherwise `busy`, `denied` or `timeout`. Only the user can enable AI mode - this tool never grants it.",
			schema: request_write_access_schema,
			write: false,
			handler: request_write_access,
		},
		ToolDef {
			name: "sxmle_backup",
			title: "Create archive backup",
			description: "Create a dated copy of initial.pak in the app's backups folder; copies beyond the configured limit are pruned. Use it before risky structural edits; at most one backup per minute. It only copies the archive - it does not save documents or rebuild the archive.",
			schema: no_arguments,
			write: true,
			handler: backup,
		},
		ToolDef {
			name: "sxmle_list_backups",
			title: "List archive backups",
			description: "List the archive backups available in the app, newest first, with name, size and modification time. Use it to find a rollback point. The agent cannot restore a backup: ask the user to restore it.",
			schema: no_arguments,
			write: false,
			handler: list_backups,
		},
	]
}

/// Аргументов нет: пустая схема объекта.
fn no_arguments() -> Value {
	object_schema(json!({}), &[])
}

/// Схема `sxmle_request_write_access`.
fn request_write_access_schema() -> Value {
	object_schema(
		json!({
			"reason": {
				"type": "string",
				"description": "Why write access is needed; shown to the user in the request dialog.",
			},
		}),
		&[],
	)
}

/// `sxmle_status`: полный статус для плана агента.
fn status(app: AppHandle, _args: Value) -> ToolFuture {
	Box::pin(async move {
		let (input, paths) = {
			let state = app.state::<AppState>();
			let (open_documents, dirty_documents) = {
				let documents = state.documents();

				(documents.list().len(), documents.dirty().len())
			};

			(
				StatusInput {
					mcp_enabled: state.config().ai_mcp,
					app_version: env!("CARGO_PKG_VERSION"),
					data_mode: state.paths().mode,
					data_root: state.paths().data_root.to_string_lossy().into_owned(),
					game_data_ready: state.paths().classes().is_dir(),
					write_access: state.ai().write_access(),
					ai: state.ai().snapshot(),
					open_documents,
					dirty_documents,
					mods: state.mods().entries().to_vec(),
					archive_path: state.config().initial_path,
				},
				state.paths().clone(),
			)
		};

		let archive = archive_facts(
			input.archive_path.clone(),
			paths,
			app.state::<AppState>().archive_arc(),
		)
		.await?;

		Ok(status_json(input, archive))
	})
}

/// `sxmle_request_write_access`: просьба включить режим AI, ожидание решения.
fn request_write_access(app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		let reason = optional_string(&args, "reason")?;
		{
			let state = app.state::<AppState>();

			if state.ai().write_access() {
				return Ok(granted_json(&state.ai().snapshot()));
			}
		}

		let request_app = app.clone();

		blocking(move || {
			let state = request_app.state::<AppState>();
			let ai = state.ai();
			let reason = request_reason(reason);
			let client = latest_client(ai);
			let start = ai.begin_request(PendingKind::Mode, reason, client);

			match start {
				RequestStart::Waiting(id) => {
					raise_window(&request_app);
					let decision = ai.wait_decision(id, Duration::from_secs(REQUEST_TIMEOUT_SECS));
					stop_attention(&request_app);

					Ok(decision_json(ai, decision))
				}
				RequestStart::Busy => Ok(json!({ "granted": false, "reason": "busy" })),
				RequestStart::Pause(seconds) => Ok(json!({
					"granted": false,
					"reason": "denied",
					"retryAfter": seconds,
				})),
			}
		})
		.await
	})
}

/// `sxmle_backup`: датированная копия архива не чаще раза в минуту.
fn backup(app: AppHandle, _args: Value) -> ToolFuture {
	Box::pin(async move {
		let now = Utc::now();
		let state = app.state::<AppState>();
		// Билет права записи: режим мог быть выключен, пока вызов ждал.
		// Копия не меняет архив, поэтому окно «проверили → вышли → скопировали»
		// остаётся принятым остаточным риском (план 16, §8).
		let ticket = state.ai().authorize_write()?;
		let (source, folder, keep) = {
			if !state.ai().backup_due(now) {
				return Err(ToolError::new(
					codes::CONFLICT,
					format!("A backup copy was created less than {BACKUP_PAUSE_SECS} seconds ago."),
				)
				.with_hint("Wait a minute before creating another backup."));
			}

			let config = state.config();
			let Some(archive_path) = config.initial_path.clone() else {
				return Err(ToolError::new(
					codes::CONFLICT,
					"No initial.pak is selected in the app.",
				)
				.with_hint("Ask the user to unpack the game archive first."));
			};

			(
				PathBuf::from(archive_path),
				state.paths().backup_folder(),
				usize::from(config.backup_limit),
			)
		};

		if !source.is_file() {
			return Err(
				ToolError::new(codes::CONFLICT, "initial.pak is missing on disk.")
					.with_hint("Ask the user to choose the game archive again."),
			);
		}

		// Проверка билета непосредственно перед копированием: выход из режима,
		// случившийся за время проверок, отменяет вызов.
		ticket.ensure_mode(state.ai())?;

		let archive = app.state::<AppState>().archive_arc();
		let (path, size) = blocking(move || {
			let _guard = archive.guard();
			let backup = backups::create_now(&source, &folder)
				.map_err(|error| ToolError::internal(error.to_string()))?;
			let (removed, failed) = backups::prune(&folder, keep);

			if !failed.is_empty() {
				eprintln!(
					"копия {} создана, старые копии удалить не удалось: {failed:?}",
					backup.name
				);
			} else if !removed.is_empty() {
				eprintln!("удалены старые копии архива: {removed:?}");
			}

			Ok((backup.path.to_string_lossy().into_owned(), backup.size))
		})
		.await?;

		app.state::<AppState>().ai().mark_backup(now);

		Ok(json!({ "path": path, "size": size }))
	})
}

/// `sxmle_list_backups`: копии архива, новые сверху.
fn list_backups(app: AppHandle, _args: Value) -> ToolFuture {
	Box::pin(async move {
		let folder = { app.state::<AppState>().paths().backup_folder() };
		let copies = blocking(move || Ok(backups::list(&folder))).await?;
		let backups: Vec<Value> = copies
			.iter()
			.map(|copy| {
				json!({
					"name": copy.name,
					"size": copy.size,
					"modified": DateTime::<Utc>::from_timestamp_millis(copy.modified_ms as i64)
						.map(timestamp),
					"dated": copy.dated,
				})
			})
			.collect();

		Ok(json!({ "backups": backups, "total": backups.len() }))
	})
}

/// Данные статуса, собранные до чтения архива.
struct StatusInput {
	/// MCP включён в настройках.
	mcp_enabled: bool,

	/// Версия программы.
	app_version: &'static str,

	/// Режим хранения данных.
	data_mode: DataMode,

	/// Каталог данных программы.
	data_root: String,

	/// Файлы игры распакованы.
	game_data_ready: bool,

	/// Право записи (режим AI активен).
	write_access: bool,

	/// Снимок режима AI и сессий.
	ai: AiSnapshot,

	/// Сколько документов открыто.
	open_documents: usize,

	/// Сколько документов с несохранёнными правками.
	dirty_documents: usize,

	/// Установленные моды.
	mods: Vec<ModEntry>,

	/// Путь к выбранному архиву.
	archive_path: Option<String>,
}

/// Факты об архиве: читаются под замком архива.
struct ArchiveFacts {
	/// Путь к архиву.
	path: Option<String>,

	/// Состояние отпечатка.
	state: ArchiveState,

	/// Архив можно открыть на запись.
	writable: bool,

	/// Игра запущена.
	game_running: bool,

	/// Прежняя распаковка сохранена.
	previous_initial: bool,
}

/// Читает состояние архива: отпечаток, записываемость, процесс игры.
async fn archive_facts(
	archive_path: Option<String>,
	paths: sxmle_app::paths::Paths,
	archive: Arc<ArchiveService>,
) -> Result<ArchiveFacts, ToolError> {
	blocking(move || {
		let _guard = archive.guard();
		let file = archive_path.map(PathBuf::from);
		let shown = file
			.as_ref()
			.map(|path| path.to_string_lossy().into_owned());
		let status = integrity::check(file.as_deref(), &paths.archive_fingerprint());
		let writable = file
			.as_deref()
			.filter(|path| path.is_file())
			.is_some_and(archive::writable);
		let game_running = sxmle_app::game::running();
		let previous_initial = paths.backup_initial_data().is_dir();

		Ok(ArchiveFacts {
			path: shown,
			state: status.state,
			writable,
			game_running,
			previous_initial,
		})
	})
	.await
}

/// JSON-ответ статуса.
fn status_json(input: StatusInput, archive: ArchiveFacts) -> Value {
	let pending = input.ai.pending.as_ref().map(|request| {
		let (entries, mode) = match &request.kind {
			PendingKind::Mode => (None, None),
			PendingKind::Archive { entries, mode } => (Some(entries.clone()), Some(mode.as_str())),
		};

		json!({
			"reason": request.reason,
			"at": timestamp(request.at),
			"client": request.client,
			"kind": request.kind.as_str(),
			"entries": entries,
			"mode": mode,
		})
	});
	let backup = input
		.ai
		.backup
		.as_ref()
		.map(|path| path.to_string_lossy().into_owned());
	let clients: Vec<Value> = input
		.ai
		.sessions
		.iter()
		.map(|session| {
			json!({
				"client": session.client,
				"version": session.version,
				"connectedAt": timestamp(session.connected_at),
				"lastCallAt": session.last_call_at.map(timestamp),
			})
		})
		.collect();
	let mods: Vec<Value> = input
		.mods
		.iter()
		.map(|entry| {
			json!({
				"name": entry.name,
				"fileName": entry.file_name,
				"size": entry.size,
			})
		})
		.collect();

	json!({
		"mcpEnabled": input.mcp_enabled,
		"appVersion": input.app_version,
		"dataMode": data_mode_name(input.data_mode),
		"dataRoot": input.data_root,
		"archive": {
			"path": archive.path,
			"state": archive_state_name(archive.state),
			"writable": archive.writable,
			"gameRunning": archive.game_running,
			"previousInitial": archive.previous_initial,
		},
		"gameDataReady": input.game_data_ready,
		"writeAccess": input.write_access,
		"aiMode": {
			"active": input.ai.active,
			"since": input.ai.since.map(timestamp),
			"backup": backup,
			"pending": pending,
		},
		"documents": {
			"open": input.open_documents,
			"dirty": input.dirty_documents,
		},
		"mods": mods,
		"clients": clients,
	})
}

/// Ответ «право записи выдано».
fn granted_json(snapshot: &AiSnapshot) -> Value {
	json!({
		"granted": true,
		"since": snapshot.since.map(timestamp),
		"backup": snapshot
			.backup
			.as_ref()
			.map(|path| path.to_string_lossy().into_owned()),
	})
}

/// Ответ по решению пользователя.
fn decision_json(ai: &AiState, decision: Decision) -> Value {
	if decision == Decision::Granted && ai.write_access() {
		return granted_json(&ai.snapshot());
	}

	let reason = match decision {
		Decision::Denied => "denied",
		Decision::Timeout => "timeout",
		// Программа закрывается: ожидание прервано.
		Decision::AppUnavailable => "appUnavailable",
		// Вход не удался (конфликт предусловий или ошибка бэкапа): ждать дальше
		// смысла нет, пользователь увидел причину в интерфейсе.
		Decision::Granted | Decision::Busy => "unavailable",
	};

	json!({ "granted": false, "reason": reason })
}

/// Имя последнего подключённого клиента для диалога.
fn latest_client(ai: &AiState) -> String {
	ai.snapshot()
		.sessions
		.last()
		.map(|session| session.client.clone())
		.unwrap_or_else(|| "MCP client".to_owned())
}

/// Причина запроса для диалога: без управляющих символов, не длиннее 300 символов.
fn request_reason(reason: Option<String>) -> String {
	let text = reason.unwrap_or_default();
	let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
	let trimmed = filtered.trim();

	if trimmed.is_empty() {
		return "The agent asks for write access to change game files.".to_owned();
	}

	let mut chars = trimmed.chars();
	let cut: String = chars.by_ref().take(REASON_LIMIT).collect();

	if chars.next().is_some() {
		format!("{cut}…")
	} else {
		cut
	}
}

/// Показывает окно и requests внимание пользователя (§4.8).
fn raise_window(app: &AppHandle) {
	let Some(window) = app.get_webview_window("general") else {
		return;
	};

	let _ = window.show();
	let _ = window.unminimize();
	let _ = window.set_focus();
	let _ = window.request_user_attention(Some(UserAttentionType::Critical));
}

/// Снимает мерцание в панели задач.
fn stop_attention(app: &AppHandle) {
	if let Some(window) = app.get_webview_window("general") {
		let _ = window.request_user_attention(None);
	}
}

/// Время в RFC 3339, UTC и `Z`.
fn timestamp(at: DateTime<Utc>) -> String {
	at.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// Имя режима хранения данных для агента.
fn data_mode_name(mode: DataMode) -> &'static str {
	match mode {
		DataMode::Installed => "installed",
		DataMode::Portable => "portable",
		DataMode::Dev => "dev",
	}
}

/// Имя состояния отпечатка для агента.
fn archive_state_name(state: ArchiveState) -> &'static str {
	match state {
		ArchiveState::Ok => "ok",
		ArchiveState::Changed => "changed",
		ArchiveState::Unknown => "unknown",
	}
}

#[cfg(test)]
mod tests {
	use chrono::TimeZone;

	use super::*;

	#[test]
	fn таблица_служебных_инструментов_полная() {
		let tools = defs();

		assert_eq!(
			tools.iter().map(|tool| tool.name).collect::<Vec<_>>(),
			[
				"sxmle_status",
				"sxmle_request_write_access",
				"sxmle_backup",
				"sxmle_list_backups",
			]
		);

		for tool in &tools {
			assert!(
				tool.name.starts_with("sxmle_"),
				"имя {} с префиксом",
				tool.name
			);
			assert!(!tool.description.is_empty(), "{}: описание", tool.name);
			assert!(
				tool.description.chars().count() <= 600,
				"{}: описание длиннее 600 символов",
				tool.name
			);
			assert!(
				tool.description.is_ascii(),
				"{}: описание английское",
				tool.name
			);

			let title_words = tool.title.split_whitespace().count();

			assert!(
				(2..=4).contains(&title_words),
				"{}: заголовок в 2–4 слова",
				tool.name
			);

			let schema = (tool.schema)();

			assert_eq!(schema["type"], "object", "{}: схема — объект", tool.name);
		}

		// Запись — только у бэкапа: он меняет каталог копий (§7.3).
		let write: Vec<&str> = tools
			.iter()
			.filter(|tool| tool.write)
			.map(|tool| tool.name)
			.collect();

		assert_eq!(write, ["sxmle_backup"]);
	}

	/// Снимок выключенного режима с одним клиентом.
	fn snapshot() -> AiSnapshot {
		let mut snapshot = AiSnapshot::default();

		snapshot.sessions.push(crate::mcp::ai::Session {
			id: 1,
			client: "Claude Desktop".to_owned(),
			version: "0.7.30".to_owned(),
			connected_at: Utc
				.with_ymd_and_hms(2026, 12, 6, 10, 0, 0)
				.single()
				.expect("корректное время"),
			last_call_at: None,
		});

		snapshot
	}

	/// Факты об архиве для теста.
	fn archive() -> ArchiveFacts {
		ArchiveFacts {
			path: Some("C:/Games/SnowRunner/initial.pak".to_owned()),
			state: ArchiveState::Ok,
			writable: true,
			game_running: false,
			previous_initial: true,
		}
	}

	#[test]
	fn статус_содержит_поля_контракта() {
		let input = StatusInput {
			mcp_enabled: true,
			app_version: "2.0.0",
			data_mode: DataMode::Portable,
			data_root: "C:/Games/SnowRunnerEditor/data".to_owned(),
			game_data_ready: true,
			write_access: false,
			ai: snapshot(),
			open_documents: 2,
			dirty_documents: 1,
			mods: vec![ModEntry {
				file_name: "mod.pak".to_owned(),
				name: "mod".to_owned(),
				title: None,
				path: "C:/mods/mod.pak".to_owned(),
				size: 10.0,
				crc32: None,
			}],
			archive_path: Some("C:/Games/SnowRunner/initial.pak".to_owned()),
		};

		let value = status_json(input, archive());

		assert_eq!(value["mcpEnabled"], true);
		assert_eq!(value["appVersion"], "2.0.0");
		assert_eq!(value["dataMode"], "portable");
		assert_eq!(value["gameDataReady"], true);
		assert_eq!(value["writeAccess"], false);
		assert_eq!(value["archive"]["state"], "ok");
		assert_eq!(value["archive"]["writable"], true);
		assert_eq!(value["archive"]["gameRunning"], false);
		assert_eq!(value["archive"]["previousInitial"], true);
		assert_eq!(value["documents"]["open"], 2);
		assert_eq!(value["documents"]["dirty"], 1);
		assert_eq!(value["mods"][0]["name"], "mod");
		assert_eq!(value["clients"][0]["client"], "Claude Desktop");
		assert_eq!(value["clients"][0]["version"], "0.7.30");
	}

	#[test]
	fn причина_запроса_чистится_и_обрезается() {
		assert_eq!(
			request_reason(None),
			"The agent asks for write access to change game files."
		);
		assert_eq!(
			request_reason(Some("  need torque\nchange  ".to_owned())),
			"need torquechange"
		);

		let long = "я".repeat(REASON_LIMIT + 5);
		let cut = request_reason(Some(long));

		assert_eq!(cut.chars().count(), REASON_LIMIT + 1, "300 символов и …");
		assert!(cut.ends_with('…'));
	}

	#[test]
	fn имена_режимов_и_состояний_стабильны() {
		assert_eq!(data_mode_name(DataMode::Installed), "installed");
		assert_eq!(data_mode_name(DataMode::Portable), "portable");
		assert_eq!(data_mode_name(DataMode::Dev), "dev");
		assert_eq!(archive_state_name(ArchiveState::Ok), "ok");
		assert_eq!(archive_state_name(ArchiveState::Changed), "changed");
		assert_eq!(archive_state_name(ArchiveState::Unknown), "unknown");
	}
}
