//! Инструменты MCP для записей `initial.pak` (план 14, §4.14, §7.2).
//!
//! Список central directory — без разрешения; чтение и запись записи — с
//! подтверждением пользователя (`sxmle_request_archive_access`), кроме файлов
//! документов редактора. Чтение и запись идут сценариями `sxmle-app::entries`;
//! запись остаётся в очереди `pending` до `sxmle_save`.

use std::time::Duration;

use serde_json::{Value, json};
use tauri::{AppHandle, Manager, UserAttentionType};

use sxmle_app::search;

use super::{
	ToolDef, ToolFuture, blocking, bool_arg, number_arg, object_schema, optional_string, string_arg,
};
use crate::mcp::ai::{
	Decision, GrantMode, MAX_REQUEST_ENTRIES, PendingKind, REQUEST_TIMEOUT_SECS, RequestStart,
};
use crate::mcp::entries as archive_entries;
use crate::mcp::error::ToolError;
use crate::state::AppState;

/// Сколько строк отдаёт список по умолчанию и максимум (§7.1).
const LIST_LIMIT: usize = 50;

/// Максимальное смещение страницы списка (§7.1).
const MAX_OFFSET: usize = 1000;

/// Описания инструментов записей архива.
pub fn defs() -> Vec<ToolDef> {
	vec![
		ToolDef {
			name: "sxmle_list_archive",
			title: "List archive entries",
			description: "List names from the initial.pak central directory with size, compression \
method and two flags: `document` marks a game document the app manages - use the document tools and \
no access grant is needed; `managed` marks an entry the app unpacks with the game files. Filter by \
the user's words with query; total and hasMore show the full count. It only lists names and never \
reads entry contents.",
			schema: list_archive_schema,
			write: false,
			handler: list_archive,
		},
		ToolDef {
			name: "sxmle_read_entry",
			title: "Read archive entry",
			description: "Read one existing text entry of initial.pak as text with encoding, CRC32 \
hash and size. Entries that are not documents (templates, strings, GameData) need the user's \
approval: call sxmle_request_archive_access with mode read first. The entry is extracted into the \
unpacked game folder on demand. Responses are limited to 128 KiB and binary entries are rejected.",
			schema: read_entry_schema,
			write: false,
			handler: read_entry,
		},
		ToolDef {
			name: "sxmle_write_entry",
			title: "Write archive entry",
			description: "Replace the text of one existing text entry of initial.pak. Needs AI mode \
and a per-entry write permission: ask for it with sxmle_request_archive_access mode `write`. The \
text is validated (XML well-formedness, .str parsing), written in the entry's own encoding and \
queued as unsaved: archive rebuild happens only on sxmle_save. dryRun validates without writing. \
Does not create or delete entries.",
			schema: write_entry_schema,
			write: true,
			handler: write_entry,
		},
		ToolDef {
			name: "sxmle_request_archive_access",
			title: "Request archive access",
			description: "Ask the user for permission to read or write archive entries that are not \
documents (templates, strings, GameData). Blocks up to 90 seconds: the app shows the request to the \
user and waits for the decision. Use [\"*\"] with mode read for any entry, or list up to 20 exact \
names; write access is always per entry. Does not grant anything itself.",
			schema: request_archive_access_schema,
			write: false,
			handler: request_archive_access,
		},
	]
}

// ---------------------------------------------------------------------------
// Схемы аргументов
// ---------------------------------------------------------------------------

/// Строковое свойство схемы.
fn string_property(description: &str) -> Value {
	json!({ "type": "string", "description": description })
}

/// Целочисленное свойство схемы.
fn integer_property(description: &str) -> Value {
	json!({ "type": "integer", "minimum": 0, "description": description })
}

/// Схема `sxmle_list_archive`.
fn list_archive_schema() -> Value {
	object_schema(
		json!({
			"query": string_property("Filter entries by the user's words: tokens, case, homoglyphs and transliteration are handled."),
			"limit": integer_property("Rows per page, 1..50 (default 50)."),
			"offset": integer_property("Rows to skip, up to 1000 (default 0)."),
		}),
		&[],
	)
}

/// Схема `sxmle_read_entry`.
fn read_entry_schema() -> Value {
	object_schema(
		json!({
			"archiveName": string_property("Exact archive entry name as returned by sxmle_list_archive; case and slash style do not matter."),
			"encoding": string_property("Optional encoding override: auto (default), utf-8, utf-16le or utf-16be. Strings files default to utf-16le."),
		}),
		&["archiveName"],
	)
}

/// Схема `sxmle_write_entry`.
fn write_entry_schema() -> Value {
	object_schema(
		json!({
			"archiveName": string_property("Exact archive entry name as returned by sxmle_list_archive."),
			"text": string_property("New whole text in UTF-8; it is encoded back into the entry's own encoding."),
			"expectHash": string_property("Compare-and-swap: refuse to write unless the current entry hash equals this value (the hash from sxmle_read_entry)."),
			"save": {
				"type": "boolean",
				"description": "Save immediately with sxmle_save; false keeps the edit unsaved (default).",
			},
			"dryRun": {
				"type": "boolean",
				"description": "Preview only: validate the text and compute the new hash without writing files or queueing the edit.",
			},
		}),
		&["archiveName", "text"],
	)
}

/// Схема `sxmle_request_archive_access`.
fn request_archive_access_schema() -> Value {
	object_schema(
		json!({
			"entries": {
				"type": "array",
				"items": { "type": "string" },
				"minItems": 1,
				"maxItems": MAX_REQUEST_ENTRIES,
				"description": "Exact archive entry names (up to 20), or [\"*\"] for read mode only: any entry until AI mode ends.",
			},
			"mode": {
				"type": "string",
				"enum": ["read", "write"],
				"description": "Access to ask for: read one entry, or read any entry with [\"*\"]; write only per entry and only in AI mode.",
			},
			"reason": string_property("Why the access is needed; shown to the user in the request dialog. Plain text, up to 300 characters."),
		}),
		&["entries", "mode"],
	)
}

// ---------------------------------------------------------------------------
// Обработчики
// ---------------------------------------------------------------------------

/// `sxmle_list_archive`: имена записей central directory без чтения содержимого.
fn list_archive(app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		let query = optional_string(&args, "query")?;
		let (limit, offset) = page_args(&args)?;

		blocking(move || {
			let state = app.state::<AppState>();
			let entries = archive_entries::list(&state)?;
			let filtered: Vec<&sxmle_app::entries::ArchiveEntry> = match query.as_deref() {
				Some(query) if !query.trim().is_empty() => entries
					.iter()
					.filter(|entry| search::matches_text(query, &[entry.name.as_str()]))
					.collect(),
				_ => entries.iter().collect(),
			};
			let total = filtered.len();
			let rows: Vec<Value> = filtered
				.iter()
				.skip(offset)
				.take(limit)
				.map(|entry| {
					json!({
						"name": entry.name,
						"size": entry.size,
						"method": archive_entries::method_name(entry.method),
						"managed": entry.managed,
						"document": entry.is_document(),
					})
				})
				.collect();
			let shown = rows.len();

			Ok(json!({
				"entries": rows,
				"total": total,
				"hasMore": offset + shown < total,
			}))
		})
		.await
	})
}

/// `sxmle_read_entry`: текст существующей записи архива.
fn read_entry(app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		let name = string_arg(&args, "archiveName")?;
		let encoding = optional_string(&args, "encoding")?;

		blocking(move || {
			let state = app.state::<AppState>();
			let entry = archive_entries::read_entry(&state, &name, encoding.as_deref())?;

			Ok(json!({
				"archiveName": entry.name,
				"text": entry.text,
				"encoding": entry.encoding,
				"hash": entry.hash,
				"size": entry.size,
			}))
		})
		.await
	})
}

/// `sxmle_write_entry`: запись текста в существующую запись архива.
fn write_entry(app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		let name = string_arg(&args, "archiveName")?;
		let text = string_arg(&args, "text")?;
		let expect_hash = optional_string(&args, "expectHash")?;
		let save = bool_arg(&args, "save", false)?;
		let dry_run = bool_arg(&args, "dryRun", false)?;

		if save && dry_run {
			return Err(ToolError::invalid_argument(
				"`save` cannot be combined with `dryRun`.",
			));
		}

		let write_app = app.clone();

		let mut value = blocking(move || {
			let state = write_app.state::<AppState>();
			let written = archive_entries::write_entry(
				&state,
				&name,
				&text,
				expect_hash.as_deref(),
				dry_run,
			)?;

			Ok(json!({
				"archiveName": written.name,
				"changed": written.changed,
				"encoding": written.encoding,
				"hash": written.hash,
				"size": written.size,
				"dryRun": dry_run,
				"unsaved": !dry_run,
				"saved": false,
			}))
		})
		.await?;

		if save {
			let archive_name = value
				.get("archiveName")
				.and_then(Value::as_str)
				.unwrap_or_default()
				.to_owned();

			match super::call(
				&app,
				"sxmle_save",
				json!({ "entries": [archive_name.clone()] }),
			)
			.await
			{
				Ok(saved) => {
					let pending = {
						let state = app.state::<AppState>();

						state.documents().pending().contains(&archive_name)
					};

					if let Some(object) = value.as_object_mut() {
						object.insert("unsaved".to_owned(), Value::Bool(pending));
						object.insert("saved".to_owned(), Value::Bool(!pending));

						if let Some(archive) = saved.get("archive") {
							object.insert("archive".to_owned(), archive.clone());
						}
					}
				}
				Err(error) => return Err(error.with_extra("unsaved", true)),
			}
		}

		Ok(value)
	})
}

/// `sxmle_request_archive_access`: блокирующий запрос доступа к записям.
fn request_archive_access(app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		let mode = grant_mode(&args)?;
		let names = string_array_arg(&args, "entries")?;
		let reason = optional_string(&args, "reason")?;

		blocking(move || {
			let state = app.state::<AppState>();

			if mode == GrantMode::Write && !state.ai().is_active() {
				return Err(ToolError::ai_mode_required().with_hint(
					"Call `sxmle_request_write_access` first; the user must enable AI mode before write access to entries.",
				));
			}

			let entries = archive_entries::list(&state)?;
			let names = archive_entries::request_entries(&entries, mode, &names)?;
			let ai = state.ai();

			if archive_entries::already_granted(ai, mode, &names) {
				return Ok(granted_json(ai, &names, mode));
			}

			let fallback = match mode {
				GrantMode::Read => {
					"The agent asks to read archive entries that are not managed documents."
				}
				GrantMode::Write => {
					"The agent asks to edit archive entries that are not managed documents."
				}
			};
			let reason = archive_entries::request_reason(reason, fallback);
			let client = archive_entries::latest_client(ai);
			let start = ai.begin_request(
				PendingKind::Archive {
					entries: names.clone(),
					mode,
				},
				reason,
				client,
			);

			match start {
				RequestStart::Waiting(id) => {
					raise_window(&app);
					let decision = ai.wait_decision(id, Duration::from_secs(REQUEST_TIMEOUT_SECS));
					stop_attention(&app);

					Ok(decision_json(ai, decision, &names, mode))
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

// ---------------------------------------------------------------------------
// Помощники
// ---------------------------------------------------------------------------

/// Ограничение и смещение страницы списка.
fn page_args(args: &Value) -> Result<(usize, usize), ToolError> {
	let limit = number_arg(args, "limit", LIST_LIMIT as u64)?;

	if limit == 0 || limit > LIST_LIMIT as u64 {
		return Err(
			ToolError::invalid_argument("Argument `limit` must be between 1 and 50.")
				.with_valid(json!({ "minimum": 1, "maximum": LIST_LIMIT })),
		);
	}

	let offset = number_arg(args, "offset", 0)?;

	if offset > MAX_OFFSET as u64 {
		return Err(
			ToolError::invalid_argument("Argument `offset` must not exceed 1000.")
				.with_valid(json!({ "minimum": 0, "maximum": MAX_OFFSET })),
		);
	}

	Ok((limit as usize, offset as usize))
}

/// Режим доступа из аргумента `mode`.
fn grant_mode(args: &Value) -> Result<GrantMode, ToolError> {
	match string_arg(args, "mode")?.as_str() {
		"read" => Ok(GrantMode::Read),
		"write" => Ok(GrantMode::Write),
		other => Err(
			ToolError::invalid_argument(format!("Unknown access mode: {other}."))
				.with_valid(json!(["read", "write"])),
		),
	}
}

/// Непустой массив строк из аргумента.
fn string_array_arg(args: &Value, key: &str) -> Result<Vec<String>, ToolError> {
	let Some(items) = args.get(key).and_then(Value::as_array) else {
		return Err(ToolError::invalid_argument(format!(
			"Argument `{key}` must be an array of strings."
		)));
	};

	let mut values = Vec::with_capacity(items.len());

	for item in items {
		let Some(value) = item.as_str() else {
			return Err(ToolError::invalid_argument(format!(
				"Argument `{key}` must be an array of strings."
			)));
		};

		values.push(value.to_owned());
	}

	Ok(values)
}

/// Ответ «доступ уже выдан».
fn granted_json(ai: &crate::mcp::ai::AiState, names: &[String], mode: GrantMode) -> Value {
	json!({
		"granted": true,
		"mode": mode.as_str(),
		"entries": names,
		"grants": archive_entries::grants_json(ai),
	})
}

/// Ответ по решению пользователя.
fn decision_json(
	ai: &crate::mcp::ai::AiState,
	decision: Decision,
	names: &[String],
	mode: GrantMode,
) -> Value {
	match decision {
		Decision::Granted => granted_json(ai, names, mode),
		Decision::Denied => json!({ "granted": false, "reason": "denied" }),
		Decision::Timeout => json!({ "granted": false, "reason": "timeout" }),
		Decision::Busy => json!({ "granted": false, "reason": "busy" }),
		Decision::AppUnavailable => json!({ "granted": false, "reason": "appUnavailable" }),
	}
}

/// Показывает окно и запрашивает внимание пользователя (§4.8).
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

#[cfg(test)]
mod tests {
	use super::*;
	use crate::mcp::error::codes;

	#[test]
	fn таблица_записей_архива_полная() {
		let names: Vec<&str> = defs().iter().map(|tool| tool.name).collect();

		assert_eq!(
			names,
			[
				"sxmle_list_archive",
				"sxmle_read_entry",
				"sxmle_write_entry",
				"sxmle_request_archive_access",
			]
		);
	}

	#[test]
	fn запись_текста_требует_режима_а_чтение_нет() {
		let write: Vec<&str> = defs()
			.iter()
			.filter(|tool| tool.write)
			.map(|tool| tool.name)
			.collect();

		assert_eq!(write, ["sxmle_write_entry"]);
	}

	#[test]
	fn режим_доступа_разбирается_и_проверяется() {
		assert_eq!(
			grant_mode(&json!({ "mode": "read" })).expect("read"),
			GrantMode::Read
		);
		assert_eq!(
			grant_mode(&json!({ "mode": "write" })).expect("write"),
			GrantMode::Write
		);

		let error = grant_mode(&json!({ "mode": "all" })).expect_err("неизвестный режим");

		assert_eq!(error.code, codes::INVALID_ARGUMENT);
	}

	#[test]
	fn страница_списка_ограничена() {
		assert_eq!(page_args(&json!({})).expect("по умолчанию"), (50, 0));
		assert!(page_args(&json!({ "limit": 0 })).is_err());
		assert!(page_args(&json!({ "limit": 51 })).is_err());
		assert!(page_args(&json!({ "offset": 1001 })).is_err());
	}

	#[test]
	fn описания_и_схемы_в_бюджете() {
		for tool in defs() {
			let description = tool.description;

			assert!(
				description.is_ascii(),
				"описание {} должно быть английским",
				tool.name
			);
			assert!(
				!description.contains('{') && !description.contains('<'),
				"в описании {} пример",
				tool.name
			);
			assert!(
				description.chars().count() <= 600,
				"описание {} длиннее 600 символов",
				tool.name
			);

			let words = tool.title.split_whitespace().count();

			assert!(
				(2..=4).contains(&words),
				"title {}: {words} слов",
				tool.name
			);

			let schema = (tool.schema)();

			assert_eq!(schema["type"], "object", "схема {} — объект", tool.name);
			assert!(
				schema["properties"].is_object(),
				"у схемы {} нет properties",
				tool.name
			);
		}
	}

	#[test]
	fn массив_имён_проверяется() {
		assert_eq!(
			string_array_arg(&json!({ "entries": ["a.xml", "b.xml"] }), "entries").expect("массив"),
			vec!["a.xml".to_owned(), "b.xml".to_owned()]
		);

		assert!(string_array_arg(&json!({ "entries": "a.xml" }), "entries").is_err());
		assert!(string_array_arg(&json!({ "entries": [1] }), "entries").is_err());
	}
}
