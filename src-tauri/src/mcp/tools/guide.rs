//! Инструменты MCP официального гайда (план 14, §4.16).
//!
//! Гайд встроен в бинарник и доступен всегда, когда MCP включён: распакованный
//! архив игры и режим AI не нужны, поэтому `write` у всех трёх инструментов
//! выключен. Обработчики работают с [`crate::mcp::guide`] и не трогают
//! `AppState` — `AppHandle` остаётся в сигнатуре обработчика ради единого типа.

// `ToolError` содержит подсказки и `valid[]` и потому велик для `Err`; это
// осознанная цена единого типа ошибок инструментов MCP.
#![allow(clippy::result_large_err)]

use serde_json::{Value, json};
use tauri::AppHandle;

use super::{ToolDef, ToolFuture, number_arg, object_schema, optional_string, string_arg};
use crate::mcp::guide;

/// Описания инструментов гайда.
pub fn defs() -> Vec<ToolDef> {
	vec![
		ToolDef {
			name: "sxmle_guide_topics",
			title: "Guide Topics",
			description: "List the built-in guide table of contents: API chapters first (start, api-*), \
				then the PDF sections. Use `query` to filter by words in titles or ids. Call this \
				before `sxmle_guide`: it returns ids, levels, parents, part counts and source \
				(app or guide); the full outline is a few hundred entries.",
			schema: topics_schema,
			write: false,
			handler: topics_handler,
		},
		ToolDef {
			name: "sxmle_guide",
			title: "Read Guide Section",
			description: "Return the text of one guide section by id from `sxmle_guide_topics`. \
				Long sections are split into parts of at most 16 KiB; pass `part` (1-based) from \
				`parts` in the response. Use it for recipes, tag tables and the field reference. \
				`lang` is en and `source` says whether the text is app documentation or PDF.",
			schema: section_schema,
			write: false,
			handler: section_handler,
		},
		ToolDef {
			name: "sxmle_guide_search",
			title: "Search Guide Text",
			description: "Search the guide text for a word or phrase and return up to ten matching \
				sections with snippets. Use it when you know a term but not the section id, then \
				call `sxmle_guide` with the returned id. Does not search game documents: use \
				`sxmle_search` for game names.",
			schema: search_schema,
			write: false,
			handler: search_handler,
		},
	]
}

/// Оглавление: `query?`.
fn topics_schema() -> Value {
	object_schema(
		json!({
			"query": {
				"type": "string",
				"description": "Words to filter topic titles and ids; omit for the full table of contents.",
			},
		}),
		&[],
	)
}

/// Раздел: `id`, `part?`.
fn section_schema() -> Value {
	object_schema(
		json!({
			"id": {
				"type": "string",
				"description": "Topic id from `sxmle_guide_topics`, for example `start` or `8-truck`.",
			},
			"part": {
				"type": "integer",
				"description": "1-based part number for long sections; omit for the first part.",
			},
		}),
		&["id"],
	)
}

/// Поиск: `query`, `limit?`.
fn search_schema() -> Value {
	object_schema(
		json!({
			"query": {
				"type": "string",
				"description": "Word or phrase to find in the guide text.",
			},
			"limit": {
				"type": "integer",
				"description": "Maximum number of results, 1 to 10; defaults to 10.",
			},
		}),
		&["query"],
	)
}

/// `sxmle_guide_topics`: оглавление с фильтром.
fn topics_handler(_app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		let query = optional_string(&args, "query")?;
		let topics = guide::topics(query.as_deref())?;

		Ok(Value::Array(
			topics
				.iter()
				.map(|chapter| guide::topic_json(chapter))
				.collect(),
		))
	})
}

/// `sxmle_guide`: текст одной части раздела.
fn section_handler(_app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		let id = string_arg(&args, "id")?;
		let part = optional_number(&args, "part")?;
		let section = guide::section(&id, part)?;

		Ok(guide::section_json(&section))
	})
}

/// `sxmle_guide_search`: поиск по тексту.
fn search_handler(_app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		let query = string_arg(&args, "query")?;
		let limit = match args.get("limit") {
			None | Some(Value::Null) => None,
			Some(_) => Some(number_arg(&args, "limit", 0)?),
		};
		let hits = guide::search(&query, limit)?;

		Ok(Value::Array(hits.iter().map(guide::search_json).collect()))
	})
}

/// Необязательный числовой аргумент.
fn optional_number(args: &Value, key: &str) -> Result<Option<u64>, crate::mcp::error::ToolError> {
	match args.get(key) {
		None | Some(Value::Null) => Ok(None),
		Some(_) => {
			let value = args.get(key).and_then(Value::as_u64).ok_or_else(|| {
				crate::mcp::error::ToolError::invalid_argument(format!(
					"Argument `{key}` must be a non-negative integer."
				))
			})?;

			Ok(Some(value))
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn описания_инструментов_в_бюджете() {
		let tools = defs();

		assert_eq!(tools.len(), 3);
		for tool in &tools {
			assert!(
				tool.name.starts_with("sxmle_guide"),
				"имя инструмента: {}",
				tool.name
			);
			assert!(!tool.title.is_empty() && tool.title.split_whitespace().count() <= 4);
			assert!(
				!tool.description.is_empty() && tool.description.len() <= 600,
				"{}: {} байт описания",
				tool.name,
				tool.description.len()
			);
			assert!(!tool.write, "гайд только читает: {}", tool.name);
			assert_eq!((tool.schema)()["type"], "object");
		}
	}
}
