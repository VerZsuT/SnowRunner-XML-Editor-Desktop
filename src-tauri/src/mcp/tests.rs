//! Сквозные проверки таблицы инструментов MCP (план 14, §7.1, §11.1, §11.19).
//!
//! Таблица — общий контракт моста и исполнителя: имена, флаги записи, схемы и
//! бюджеты описаний. Тесты здесь не зависят от Tauri-контекста.

use crate::mcp::tools::{self, ToolDef};

/// Инструменты записи по §7.3 (нужен режим AI).
const WRITE_TOOLS: [&str; 13] = [
	"sxmle_apply",
	"sxmle_backup",
	"sxmle_close",
	"sxmle_discard",
	"sxmle_install_addon",
	"sxmle_save",
	"sxmle_set_action",
	"sxmle_set_fields",
	"sxmle_set_socket",
	"sxmle_set_wheels",
	"sxmle_uninstall_addon",
	"sxmle_write_entry",
	"sxmle_write_file",
];

/// Все инструменты плана: полный список §7.2–§7.5.
const PLANNED_TOOLS: [&str; 30] = [
	"sxmle_apply",
	"sxmle_backup",
	"sxmle_close",
	"sxmle_discard",
	"sxmle_get_vehicle",
	"sxmle_guide",
	"sxmle_guide_search",
	"sxmle_guide_topics",
	"sxmle_install_addon",
	"sxmle_list_archive",
	"sxmle_list_available",
	"sxmle_list_backups",
	"sxmle_list_vehicles",
	"sxmle_open",
	"sxmle_read_entry",
	"sxmle_read_fields",
	"sxmle_read_file",
	"sxmle_read_xml",
	"sxmle_request_archive_access",
	"sxmle_request_write_access",
	"sxmle_save",
	"sxmle_search",
	"sxmle_set_action",
	"sxmle_set_fields",
	"sxmle_set_socket",
	"sxmle_set_wheels",
	"sxmle_status",
	"sxmle_uninstall_addon",
	"sxmle_write_entry",
	"sxmle_write_file",
];

/// Имя инструмента допустимо по §7.1: `sxmle_` + строчная латиница/цифры/`_`, ≤64.
fn valid_name(name: &str) -> bool {
	let Some(rest) = name.strip_prefix("sxmle_") else {
		return false;
	};

	!rest.is_empty()
		&& name.len() <= 64
		&& rest
			.bytes()
			.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// Английский текст: без кириллицы (допускаются типографские символы вроде тире).
fn english_text(text: &str) -> bool {
	!text
		.chars()
		.any(|symbol| matches!(symbol as u32, 0x0400..=0x052F))
}

#[test]
fn имена_уникальны_и_соответствуют_схеме() {
	let mut seen = std::collections::BTreeSet::new();

	for tool in tools::all() {
		assert!(valid_name(tool.name), "недопустимое имя: {}", tool.name);
		assert!(
			seen.insert(tool.name),
			"дубликат инструмента: {}",
			tool.name
		);
	}
}

#[test]
fn таблица_совпадает_с_планом() {
	let actual: std::collections::BTreeSet<&str> =
		tools::all().iter().map(|tool| tool.name).collect();
	let planned: std::collections::BTreeSet<&str> = PLANNED_TOOLS.into_iter().collect();

	assert_eq!(actual, planned, "состав инструментов разошёлся с планом");
}

#[test]
fn флаги_записи_совпадают_с_планом() {
	for tool in tools::all() {
		let expected = WRITE_TOOLS.contains(&tool.name);

		assert_eq!(tool.write, expected, "флаг write у {}", tool.name);
	}
}

#[test]
fn у_каждого_инструмента_есть_заголовок_описание_и_схема() {
	for tool in tools::all() {
		assert!(
			!tool.title.trim().is_empty(),
			"пустой title у {}",
			tool.name
		);

		let words = tool.title.split_whitespace().count();

		assert!(
			(1..=5).contains(&words),
			"title в 2–4 слова, у {} слов: {words}",
			tool.name
		);

		assert!(
			!tool.description.trim().is_empty(),
			"пустое description у {}",
			tool.name
		);
		assert!(
			tool.description.chars().count() <= 600,
			"description длиннее 600 символов у {}: {}",
			tool.name,
			tool.description.chars().count()
		);
		assert!(
			english_text(tool.title) && english_text(tool.description),
			"тексты инструмента {} должны быть английскими",
			tool.name
		);
		// Примеры XML/JSON живут в гайде, а не в описании. Плейсхолдеры вида
		// `{kind, name, mod?}` допустимы.
		assert!(
			!tool.description.contains('<') && !tool.description.contains("{\""),
			"в description {} попал пример",
			tool.name
		);

		let schema = (tool.schema)();

		assert_eq!(
			schema["type"], "object",
			"схема {} должна быть объектом",
			tool.name
		);
		assert!(
			schema["properties"].is_object(),
			"у схемы {} нет properties",
			tool.name
		);
	}
}

#[test]
fn описания_укладываются_в_бюджеты() {
	let mut total = 0_usize;

	for tool in tools::all() {
		total += tool.title.chars().count() + tool.description.chars().count();
	}

	assert!(
		total <= 20 * 1024,
		"title+description вместе {total} байт, бюджет 20 КиБ"
	);

	let list = serde_json::to_string(&tools::list_json()).expect("tools/list");
	let limit = 60 * 1024;

	assert!(
		list.len() <= limit,
		"tools/list {} байт, бюджет {limit}",
		list.len()
	);
}

#[test]
fn документация_не_ссылается_на_правила_редактора() {
	// Агент видит tools/list и гайд, но не интерфейс: «как в редакторе» ему ничего
	// не объясняет. Правило проверяется по описаниям, схемам и главам `api-*`.
	const BANNED: [&str; 8] = [
		"same rules as the editor",
		"editor rules",
		"editor window",
		"ai menu",
		"interface action",
		"editor document",
		"editor documents",
		"unpack list",
	];

	let mut texts: Vec<(String, String)> = Vec::new();
	for tool in tools::all() {
		let schema = serde_json::to_string(&(tool.schema)()).expect("схема инструмента");

		texts.push((
			tool.name.to_owned(),
			format!("{} {} {}", tool.title, tool.description, schema),
		));
	}
	for chapter in crate::mcp::guide_app::chapters() {
		texts.push((
			chapter.id.to_owned(),
			format!("{} {} {}", chapter.title, chapter.summary, chapter.text),
		));
	}

	for (name, text) in texts {
		let text = text.to_lowercase();

		for phrase in BANNED {
			assert!(
				!text.contains(phrase),
				"{name}: ссылка на правила редактора «{phrase}»"
			);
		}
	}
}

#[test]
fn инструмент_ищется_по_имени() {
	let tool: Option<&ToolDef> = tools::find("sxmle_status");

	assert!(tool.is_some(), "sxmle_status есть в таблице");
	assert!(
		tools::find("sxmle_edit_xml").is_none(),
		"инструмента edit_xml быть не должно"
	);
}
