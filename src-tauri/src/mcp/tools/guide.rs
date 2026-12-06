//! Инструменты MCP официального гайда (план 14, §4.16).
//!
//! Гайд встроен в бинарник и доступен всегда, когда MCP включён: распакованный
//! архив игры и режим AI не нужны, поэтому `write` у всех трёх инструментов
//! выключен. Обработчики работают с [`crate::mcp::guide`] и не трогают
//! `AppState` — `AppHandle` остаётся в сигнатуре обработчика ради единого типа.
//!
//! Документация в ответах рассчитана на агента: компактное оглавление со
//! сводками, переход по `parent`, ранжированный поиск и summary в каждом разделе.

// `ToolError` содержит подсказки и `valid[]` и потому велик для `Err`; это
// осознанная цена единого типа ошибок инструментов MCP.
#![allow(clippy::result_large_err)]

use serde_json::{Value, json};
use tauri::AppHandle;

use super::{
	ToolDef, ToolFuture, bool_arg, number_arg, object_schema, optional_string, string_arg,
};
use crate::mcp::guide;

/// Описания инструментов гайда.
pub fn defs() -> Vec<ToolDef> {
	vec![
		ToolDef {
			name: "sxmle_guide_topics",
			title: "Guide Topics",
			description: "List guide topics as a compact outline: API chapters first, then top-level \
				PDF parts, each with a one-line summary and child count. Pass `parent` to list direct \
				subtopics, `query` to match ids, titles and summaries across all levels, or `all` for \
				the flat id list. Read the `start` topic first: it routes tasks to the right topic.",
			schema: topics_schema,
			write: false,
			handler: topics_handler,
		},
		ToolDef {
			name: "sxmle_guide",
			title: "Read Guide Section",
			description: "Return one guide topic by id: summary, text, part/parts for long texts (at \
				most 16 KiB each) and up to 12 direct subtopics with ids. Use it after `start` or a \
				search hit; call it again with `part` when `parts` is greater than 1. `source` says \
				whether the text is app documentation or the official PDF guide.",
			schema: section_schema,
			write: false,
			handler: section_handler,
		},
		ToolDef {
			name: "sxmle_guide_search",
			title: "Search Guide Text",
			description: "Ranked search over guide ids, titles, summaries and text; returns up to ten \
				matches with snippet, score and matchedBy. Use it when you have a term but not an id \
				(for example FuelHide or torque), then read the hit with `sxmle_guide`. It searches \
				documentation only: use `sxmle_search` for game names.",
			schema: search_schema,
			write: false,
			handler: search_handler,
		},
	]
}

/// Оглавление: `query?`, `parent?`, `all?`.
fn topics_schema() -> Value {
	object_schema(
		json!({
			"query": {
				"type": "string",
				"description": "Words to match in ids, titles and summaries; searches all levels.",
			},
			"parent": {
				"type": "string",
				"description": "Topic id whose direct subtopics to list, for example `8-truck`.",
			},
			"all": {
				"type": "boolean",
				"description": "Return the flat list of every topic without summaries. Default: app chapters and top-level PDF parts.",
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
				"description": "Word or phrase to find in guide ids, titles, summaries and text.",
			},
			"limit": {
				"type": "integer",
				"description": "Maximum number of results, 1 to 10; defaults to 10.",
			},
		}),
		&["query"],
	)
}

/// `sxmle_guide_topics`: оглавление, подтемы или поиск по заголовкам.
fn topics_handler(_app: AppHandle, args: Value) -> ToolFuture {
	Box::pin(async move {
		let query = optional_string(&args, "query")?;
		let parent = optional_string(&args, "parent")?;
		let all = bool_arg(&args, "all", false)?;
		let query_text = query
			.as_deref()
			.map(str::trim)
			.filter(|query| !query.is_empty());
		let parent_text = parent
			.as_deref()
			.map(str::trim)
			.filter(|parent| !parent.is_empty());
		// Плоский список `all` без запроса и родителя отдаётся без сводок: иначе
		// ответ на 251 запись раздувается вдвое, а нужен только обзор id.
		let with_summary = !(all && query_text.is_none() && parent_text.is_none());
		let topics = guide::topics(query_text, parent_text, all)?;

		Ok(Value::Array(
			topics
				.iter()
				.map(|chapter| guide::topic_json(chapter, with_summary))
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

/// `sxmle_guide_search`: ранжированный поиск по тексту.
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

	#[test]
	fn схема_оглавления_умеет_подтемы_и_полный_список() {
		let schema = (topics_schema)();
		let properties = schema["properties"].as_object().expect("properties");

		for key in ["query", "parent", "all"] {
			assert!(properties.contains_key(key), "нет аргумента {key}");
		}
		assert!(schema.get("required").is_none());
	}

	#[test]
	fn сводки_глав_api_попадают_в_общий_гайд() {
		let guide = guide::guide().expect("ассет гайда");

		for chapter in crate::mcp::guide_app::chapters() {
			let topic = guide.find(chapter.id).expect("глава в гайде");

			assert_eq!(topic.summary, chapter.summary, "{}", chapter.id);
			assert_eq!(topic.source, "app");
		}
	}
}
