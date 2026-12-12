//! Инструменты чтения MCP: списки, документы, поля, поиск и контекст машины.
//!
//! Наполняется этапом чтения (план 14, §7.2). Все инструменты только читают:
//! `write: false`. Имена документов проходят через резолвер §4.18
//! ([`sxmle_app::search`]); в каждом успешном ответе есть эхо `resolved`
//! (`{name, uiNameText, kind, mod?, dlc?}`), а неоднозначность — ошибка
//! `ambiguous` с `valid[]` и подсказкой спросить пользователя.
//!
//! Блокирующая работа (обход каталогов, разбор XML, чтение архива) уводится в
//! пул через [`blocking`]: обработчик остаётся асинхронным.
//!
//! `ToolError` несёт `valid`/`current`/`expected` (JSON) и общий для всей
//! таблицы инструментов: ошибка в 184 байта — цена единого контракта, поэтому
//! `result_large_err` на возвращаемых значениях здесь не включается.

#![allow(clippy::result_large_err)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use tauri::{AppHandle, Manager};

use super::{ToolDef, blocking, number_arg, object_schema, optional_string, string_arg};
use crate::defaults;
use crate::mcp::error::{ToolError, codes};
use crate::state::AppState;
use sxmle_app::documents::{DocumentError, DocumentInfo, DocumentKind, DocumentText};
use sxmle_app::editable;
use sxmle_app::game::{AddonFile, GameDirs, GameError, GameFiles};
use sxmle_app::search::{
	self, NameIndex, ResolveError, ResolveTrust, Resolved, SearchKind, SearchRequest, SearchScope,
};
use sxmle_app::sockets;
use sxmle_app::texts::GameTexts;
use sxmle_domain::game::editable as domain_editable;
use sxmle_domain::game::editable::{CollectedField, FieldRule, label as field_label};
use sxmle_domain::game::entities::Truck;
use sxmle_domain::game::entities::TruckSocket;
use sxmle_domain::xml::{Element, FormatPolicy, Node, XmlDocument, resolve, walk_paths};

/// Предел ответа `read_file`/`read_xml`: 128 КиБ (§4.12, §7.1).
const READ_LIMIT_BYTES: usize = 128 * 1024;

/// Предельная глубина `read_xml` в уровнях (§7.1).
const MAX_DEPTH: u64 = 64;

/// Сколько строк отдают списки по умолчанию (лимит §7.1 — 50).
const LIST_LIMIT: usize = 50;

/// Языки ответа читающих инструментов.
const LOCALE_VALUES: [&str; 4] = ["en", "ru", "de", "ch"];

/// Описания инструментов чтения.
pub fn defs() -> Vec<ToolDef> {
	vec![
		ToolDef {
			name: "sxmle_list_vehicles",
			title: "List vehicles",
			description: "List truck or trailer files from the base game, DLC and mods. \
Each row has name, archiveName, path, truckType and the translated uiNameText; total and \
hasMore show the full count even when the page is cut. Use kind `truck` or `trailer` and \
optional query, mod and locale.",
			schema: list_vehicles_schema,
			write: false,
			handler: list_vehicles,
		},
		ToolDef {
			name: "sxmle_get_vehicle",
			title: "Get vehicle context",
			description: "Get everything about one vehicle in a single call: the main document, \
related socket files (engine, gearbox, suspension, winch, wheels), installed addons, socket \
refs with current types and missing files. Addon candidates are not listed: call \
`sxmle_list_available` with kind `addons` for them. User words are resolved to a file name; an \
ambiguous name returns code `ambiguous` with valid[] instead of a guess.",
			schema: get_vehicle_schema,
			write: false,
			handler: get_vehicle,
		},
		ToolDef {
			name: "sxmle_read_file",
			title: "Read document XML",
			description: "Read the real XML tree of a document (not the inherited view) together \
with hash, encoding, BOM, byte and line count. Answers are limited to 128 KiB: a larger file \
returns fileTooLarge, so read a fragment with sxmle_read_xml or change fields with \
sxmle_set_fields. Optionally include the effective view with inherited values.",
			schema: read_file_schema,
			write: false,
			handler: read_file,
		},
		ToolDef {
			name: "sxmle_read_fields",
			title: "Read editable fields",
			description: "List editable fields of a document: selector, XML attribute, current \
value, label key and defaultValue. fields `changed` returns only values that differ from the \
game defaults. inherited shows values that exist only in the parent chain. Use it before \
sxmle_set_fields to see what is already written in the file.",
			schema: read_fields_schema,
			write: false,
			handler: read_fields,
		},
		ToolDef {
			name: "sxmle_read_xml",
			title: "Read XML fragment",
			description: "Read a formatted XML fragment by selector or by a socket ref returned \
from sxmle_get_vehicle, with a depth limit. The output is capped at 128 KiB and the truncated \
flag tells whether children or bytes were cut. Use it when the whole file is too large.",
			schema: read_xml_schema,
			write: false,
			handler: read_xml,
		},
		ToolDef {
			name: "sxmle_list_available",
			title: "List socket candidates",
			description: "List upgrade candidates for a vehicle socket: engines, gearboxes, \
suspensions, winches, wheels or addons, with technical names and key specs (torque, price, \
radius, installType). Take the returned name for sxmle_set_socket or sxmle_install_addon; \
total and hasMore show the full count.",
			schema: list_available_schema,
			write: false,
			handler: list_available,
		},
		ToolDef {
			name: "sxmle_search",
			title: "Search names",
			description: "Search all loaded names by the user's words: file names, translated \
titles, transliterated Cyrillic and archive entry names. Rows carry kind, name, uiNameText, \
archiveName, matchedBy and score plus total and hasMore. Never guess a file name: search first, \
then pass the exact name to another tool.",
			schema: search_schema,
			write: false,
			handler: search,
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

/// Свойство `locale`.
fn locale_property() -> Value {
	json!({
		"type": "string",
		"enum": LOCALE_VALUES,
		"description": "Response language: en (default), ru, de or ch. Search matches names in all languages.",
	})
}

/// Схема адреса документа: `{kind?, name, mod?}`.
fn document_property() -> Value {
	json!({
		"type": "object",
		"description": "Document address. `name` is a file name without extension or any user wording: it is resolved by the name resolver.",
		"properties": {
			"kind": string_property("Document kind (truck, trailer, engines, gearboxes, suspensions, winches, wheels, addon). Optional: resolved from the name."),
			"name": string_property("File name without extension, or the user's words for it."),
			"mod": string_property("Mod name used to disambiguate a name that exists in both the base game and a mod."),
		},
		"required": ["name"],
		"additionalProperties": true,
	})
}

/// Схема `sxmle_list_vehicles`.
fn list_vehicles_schema() -> Value {
	object_schema(
		json!({
			"kind": {
				"type": "string",
				"enum": ["truck", "trailer"],
				"description": "What to list: `truck` or `trailer`.",
			},
			"query": string_property("Filter by user words: matches file names and all loaded titles."),
			"mod": string_property("Only files from this mod."),
			"locale": locale_property(),
			"limit": integer_property("Rows per page, 1..50 (default 50)."),
			"offset": integer_property("Rows to skip, up to 1000 (default 0)."),
		}),
		&["kind"],
	)
}

/// Схема `sxmle_get_vehicle`.
fn get_vehicle_schema() -> Value {
	object_schema(
		json!({
			"name": string_property("Vehicle file name without extension, or the user's words for it."),
			"kind": {
				"type": "string",
				"enum": ["truck", "trailer"],
				"description": "Restrict the search to trucks or trailers.",
			},
			"mod": string_property("Mod name used to disambiguate a name that exists in both the base game and a mod."),
			"locale": locale_property(),
		}),
		&["name"],
	)
}

/// Схема `sxmle_read_file`.
fn read_file_schema() -> Value {
	object_schema(
		json!({
			"document": document_property(),
			"name": string_property("Shorthand for document.name when no `document` object is given."),
			"kind": string_property("Shorthand for document.kind."),
			"mod": string_property("Shorthand for document.mod."),
			"includeView": {
				"type": "boolean",
				"description": "Also return the effective view with values inherited from _parent and _templates.",
			},
		}),
		&[],
	)
}

/// Схема `sxmle_read_fields`.
fn read_fields_schema() -> Value {
	object_schema(
		json!({
			"document": document_property(),
			"docId": string_property("Identifier of an already open document (advanced API)."),
			"name": string_property("Shorthand for document.name."),
			"kind": string_property("Shorthand for document.kind."),
			"mod": string_property("Shorthand for document.mod."),
			"fields": {
				"type": "string",
				"enum": ["all", "changed"],
				"description": "`all` (default) lists every editable field, `changed` only values that differ from the game defaults.",
			},
			"locale": locale_property(),
		}),
		&[],
	)
}

/// Схема `sxmle_read_xml`.
fn read_xml_schema() -> Value {
	object_schema(
		json!({
			"document": document_property(),
			"name": string_property("Shorthand for document.name."),
			"kind": string_property("Shorthand for document.kind."),
			"mod": string_property("Shorthand for document.mod."),
			"ref": string_property("Element ref: a selector such as `/Truck/TruckData/Wheels` or a socket ref from sxmle_get_vehicle."),
			"selector": string_property("Alias of `ref`."),
			"depth": integer_property("Maximum nesting depth to return, 1..64 (default 64)."),
		}),
		&[],
	)
}

/// Схема `sxmle_list_available`.
fn list_available_schema() -> Value {
	object_schema(
		json!({
			"vehicle": string_property("Vehicle name or the user's words for it."),
			"kind": {
				"type": "string",
				"enum": [
					"engines", "gearboxes", "suspensions", "winches", "wheels", "addons",
				],
				"description": "Socket kind: engines, gearboxes, suspensions, winches, wheels or addons.",
			},
			"query": string_property("Filter candidates by user words."),
			"limit": integer_property("Rows per page, 1..50 (default 50)."),
			"offset": integer_property("Rows to skip, up to 1000 (default 0)."),
			"locale": locale_property(),
		}),
		&["vehicle", "kind"],
	)
}

/// Схема `sxmle_search`.
fn search_schema() -> Value {
	object_schema(
		json!({
			"query": string_property("The user's words: words from a title, a file name, Russian text or an archive entry. Empty returns the first page of documents."),
			"scope": {
				"type": "string",
				"enum": ["documents", "entries", "all"],
				"description": "What to search: documents (default), archive entries or all. Entries are matched by name only, their content is not read.",
			},
			"kinds": {
				"type": "array",
				"items": {
					"type": "string",
					"enum": [
						"truck", "trailer", "engine", "gearbox", "suspension", "winch",
						"wheel", "addon", "mod", "entry",
					],
				},
				"description": "Only these kinds: truck, trailer, engine, gearbox, suspension, winch, wheel, addon, mod, entry.",
			},
			"mod": string_property("Only names from this mod."),
			"locale": locale_property(),
			"limit": integer_property("Rows per page, 1..50 (default 20)."),
			"offset": integer_property("Rows to skip, up to 1000 (default 0)."),
		}),
		&["query"],
	)
}

// ---------------------------------------------------------------------------
// Обработчики
// ---------------------------------------------------------------------------

/// `sxmle_list_vehicles`: траки или прицепы с переводом названия.
fn list_vehicles(app: AppHandle, args: Value) -> super::ToolFuture {
	Box::pin(async move { blocking(move || list_vehicles_blocking(&app, &args)).await })
}

/// `sxmle_get_vehicle`: контекст машины одним вызовом.
fn get_vehicle(app: AppHandle, args: Value) -> super::ToolFuture {
	Box::pin(async move { blocking(move || get_vehicle_blocking(&app, &args)).await })
}

/// `sxmle_read_file`: реальное дерево XML документа.
fn read_file(app: AppHandle, args: Value) -> super::ToolFuture {
	Box::pin(async move { blocking(move || read_file_blocking(&app, &args)).await })
}

/// `sxmle_read_fields`: поля документа по правилам редактора.
fn read_fields(app: AppHandle, args: Value) -> super::ToolFuture {
	Box::pin(async move { blocking(move || read_fields_blocking(&app, &args)).await })
}

/// `sxmle_read_xml`: форматированный фрагмент по селектору.
fn read_xml(app: AppHandle, args: Value) -> super::ToolFuture {
	Box::pin(async move { blocking(move || read_xml_blocking(&app, &args)).await })
}

/// `sxmle_list_available`: кандидаты сокета с характеристиками.
fn list_available(app: AppHandle, args: Value) -> super::ToolFuture {
	Box::pin(async move { blocking(move || list_available_blocking(&app, &args)).await })
}

/// `sxmle_search`: свободный поиск по именам.
fn search(app: AppHandle, args: Value) -> super::ToolFuture {
	Box::pin(async move { blocking(move || search_blocking(&app, &args)).await })
}

// ---------------------------------------------------------------------------
// Общие помощники чтения
// ---------------------------------------------------------------------------

/// Файлы игры по путям программы и необязательному моду.
fn game_files(state: &AppState, mod_name: Option<&str>) -> GameFiles {
	GameFiles::new(
		GameDirs::from_paths(state.paths()),
		mod_name.map(str::to_owned),
	)
}

/// Язык ответа из аргумента `locale` (по умолчанию `EN`).
fn locale_from_args(args: &Value) -> Result<&'static str, ToolError> {
	match optional_string(args, "locale")? {
		None => Ok("EN"),
		Some(value) => search::locale_key(&value).ok_or_else(|| {
			ToolError::invalid_argument("Argument `locale` must be one of: en, ru, de, ch.")
				.with_valid(json!(LOCALE_VALUES))
		}),
	}
}

/// Ограничение и смещение страницы из аргументов.
fn page_args(args: &Value, default_limit: usize) -> Result<(usize, usize), ToolError> {
	let limit = number_arg(args, "limit", default_limit as u64)?;

	if limit == 0 || limit > search::MAX_LIMIT as u64 {
		return Err(
			ToolError::invalid_argument("Argument `limit` must be between 1 and 50.")
				.with_valid(json!({ "minimum": 1, "maximum": search::MAX_LIMIT })),
		);
	}

	let offset = number_arg(args, "offset", 0)?;

	if offset > search::MAX_OFFSET as u64 {
		return Err(
			ToolError::invalid_argument("Argument `offset` must not exceed 1000.")
				.with_valid(json!({ "minimum": 0, "maximum": search::MAX_OFFSET })),
		);
	}

	Ok((limit as usize, offset as usize))
}

/// Переводы всех языков индекса: кэш `GameTexts` в `AppState`.
fn load_texts(state: &AppState) -> BTreeMap<String, Arc<GameTexts>> {
	search::LOCALES
		.iter()
		.map(|locale| ((*locale).to_owned(), state.game_texts(locale)))
		.collect()
}

/// Имена установленных модов.
fn mod_names(state: &AppState) -> Vec<String> {
	state
		.mods()
		.entries()
		.iter()
		.map(|entry| entry.name.clone())
		.collect()
}

/// Путь к `initial.pak` из конфигурации, если он задан.
fn archive_path(state: &AppState) -> Option<PathBuf> {
	state.config().initial_path.map(PathBuf::from)
}

/// Индекс имён с проверкой отпечатка источников (§4.18).
///
/// Кэш `AppState` живёт, пока не изменились каталоги данных, архив и список
/// модов; после распаковки и перечитывания кэш сбрасывается отдельно.
fn name_index(state: &AppState) -> Arc<NameIndex> {
	let files = game_files(state, None);
	let mods = mod_names(state);
	let archive = archive_path(state);
	let fingerprint = search::source_fingerprint(&files.dirs, archive.as_deref(), &mods);

	if let Some(cached) = state.names().get()
		&& cached.fingerprint() == fingerprint
	{
		return cached;
	}

	state.names().clear();

	let texts = load_texts(state);

	state
		.names()
		.get_or_build(|| NameIndex::build(&files, &texts, &mods, archive.as_deref()))
}

/// Ошибка резолвера: `ambiguous` с вариантами, иначе `notFound` с ближайшими.
fn resolve_error(query: &str, error: ResolveError) -> ToolError {
	match error {
		ResolveError::Ambiguous { valid } => {
			let count = valid.len();
			let message = if count == 1 {
				format!("One name matches \"{query}\", but it is ambiguous.")
			} else {
				format!("{count} documents match \"{query}\".")
			};

			ToolError::new(codes::AMBIGUOUS, message)
				.with_valid(serde_json::to_value(valid).unwrap_or(Value::Null))
				.with_hint("Ask the user which one, then call again with its exact name and `mod` when the variant names a mod.")
		}
		ResolveError::NotFound { valid } => {
			ToolError::not_found(format!("No document matches \"{query}\"."))
				.with_valid(serde_json::to_value(valid).unwrap_or(Value::Null))
				.with_hint(
					"Call sxmle_search with the user's words, then repeat with the exact name.",
				)
		}
	}
}

/// Разрешает имя инструмента в документ (режим чтения — все уровни).
fn resolve_name(
	index: &NameIndex,
	query: &str,
	kinds: &[SearchKind],
	mod_name: Option<&str>,
	locale: &str,
) -> Result<Resolved, ToolError> {
	index
		.resolve(query, ResolveTrust::Full, kinds, mod_name, locale)
		.map_err(|error| resolve_error(query, error))
}

/// Ошибка документа в ошибку инструмента.
fn document_error(error: DocumentError) -> ToolError {
	match &error {
		DocumentError::NotFound(_) | DocumentError::Game(GameError::NotFound(_)) => {
			ToolError::not_found(error.to_string())
		}
		_ => ToolError::internal(error.to_string()),
	}
}

/// Адрес документа из аргументов: объект `document` или поля верхнего уровня.
struct Address {
	/// Вид документа, если указан.
	kind: Option<SearchKind>,

	/// Имя или слова пользователя.
	name: String,

	/// Мод для разрешения неоднозначности.
	mod_name: Option<String>,
}

/// Разбирает адрес документа из аргументов.
fn address_arg(args: &Value) -> Result<Address, ToolError> {
	let object = args
		.get("document")
		.filter(|value| value.is_object())
		.unwrap_or(args);
	let name = string_arg(object, "name")?;
	let kind = optional_string(object, "kind")?
		.map(|value| {
			SearchKind::parse(&value).ok_or_else(|| {
				ToolError::invalid_argument(format!("Unknown document kind `{value}`."))
					.with_valid(search_kind_values())
			})
		})
		.transpose()?;

	Ok(Address {
		kind,
		name,
		mod_name: optional_string(object, "mod")?,
	})
}

/// Допустимые виды для подсказки `valid`.
fn search_kind_values() -> Value {
	json!(SearchKind::ALL.map(SearchKind::as_str))
}

/// Вид документа в строке ответа MCP.
fn document_kind_label(kind: DocumentKind) -> &'static str {
	match kind {
		DocumentKind::Truck => "truck",
		DocumentKind::Trailer => "trailer",
		DocumentKind::Engines => "engine",
		DocumentKind::Gearboxes => "gearbox",
		DocumentKind::Suspensions => "suspension",
		DocumentKind::Winches => "winch",
		DocumentKind::Wheels | DocumentKind::Wheel => "wheel",
		DocumentKind::Addon => "addon",
	}
}

/// Вид поиска по виду документа.
fn search_kind_of_document(kind: DocumentKind) -> SearchKind {
	match kind {
		DocumentKind::Truck => SearchKind::Truck,
		DocumentKind::Trailer => SearchKind::Trailer,
		DocumentKind::Engines => SearchKind::Engine,
		DocumentKind::Gearboxes => SearchKind::Gearbox,
		DocumentKind::Suspensions => SearchKind::Suspension,
		DocumentKind::Winches => SearchKind::Winch,
		DocumentKind::Wheels | DocumentKind::Wheel => SearchKind::Wheel,
		DocumentKind::Addon => SearchKind::Addon,
	}
}

/// Открывает документ по адресу резолвера; возвращает сведения и признак
/// «открыт этим вызовом» (такие документы закрываются после чтения).
fn open_resolved(
	state: &AppState,
	files: &GameFiles,
	resolved: &Resolved,
	build_view: bool,
) -> Result<(DocumentInfo, bool), ToolError> {
	if resolved.path.is_empty() {
		return Err(ToolError::invalid_argument(format!(
			"\"{}\" is a {}, not a document file.",
			resolved.name,
			resolved.kind.as_str()
		))
		.with_hint("Use sxmle_search to find a document file name."));
	}

	let kind = resolved.kind.document_kind().ok_or_else(|| {
		ToolError::invalid_argument(format!(
			"\"{}\" is a {}, not a document file.",
			resolved.name,
			resolved.kind.as_str()
		))
		.with_hint("Use sxmle_search to find a document file name.")
	})?;
	let path = Path::new(&resolved.path);
	let mut documents = state.documents();
	let was_open = documents.is_open(path);
	let info = if build_view {
		documents.open_at(files, kind, path)
	} else {
		documents.open_at_raw(files, kind, path)
	}
	.map_err(document_error)?;

	Ok((info, !was_open))
}

/// Закрывает документ, открытый инструментом только для чтения.
fn close_if_opened(state: &AppState, info: &DocumentInfo, opened_by_us: bool) {
	if !opened_by_us {
		return;
	}

	let mut documents = state.documents();

	let _ = documents.close(&info.doc_id, true);
}

/// Адрес документа для ответа.
fn document_json(info: &DocumentInfo) -> Value {
	json!({
		"kind": document_kind_label(info.kind),
		"name": info.name,
		"path": info.path,
		"archiveName": info.archive_name,
		"mod": info.mod_name,
		"dlc": info.dlc,
	})
}

/// `Resolved` из сведений об открытом документе (ветка `docId`).
fn resolved_from_info(index: &NameIndex, info: &DocumentInfo, locale: &str) -> Resolved {
	let kind = search_kind_of_document(info.kind);
	let ui_name_text = index
		.find_stem(kind, &info.name, info.mod_name.as_deref())
		.and_then(|entry| search::display_name(entry, locale));

	Resolved {
		name: info.name.clone(),
		ui_name_text,
		kind,
		archive_name: info.archive_name.clone(),
		path: info.path.clone(),
		mod_name: info.mod_name.clone(),
		dlc: info.dlc.clone(),
	}
}

/// Эхо `resolved` для ответа.
fn resolved_json(resolved: &Resolved) -> Result<Value, ToolError> {
	Ok(serde_json::to_value(resolved)?)
}

/// Перевод ключа названия: запрошенный язык → EN → ключ (§8.6).
fn translate(
	texts: &GameTexts,
	english: &GameTexts,
	key: Option<&str>,
	mod_name: Option<&str>,
) -> Option<String> {
	let key = key?;

	texts
		.get(key, mod_name)
		.or_else(|| english.get(key, mod_name))
		.map_or_else(|| Some(key.to_owned()), |value| Some(value.to_owned()))
}

// ---------------------------------------------------------------------------
// sxmle_list_vehicles
// ---------------------------------------------------------------------------

/// Траки или прицепы с переводом названия и страницами.
fn list_vehicles_blocking(app: &AppHandle, args: &Value) -> Result<Value, ToolError> {
	let state = app.state::<AppState>();
	let locale = locale_from_args(args)?;
	let kind = string_arg(args, "kind")?;
	let trailers = match SearchKind::parse(&kind) {
		Some(SearchKind::Truck) => false,
		Some(SearchKind::Trailer) => true,
		_ => {
			return Err(ToolError::invalid_argument(
				"Argument `kind` must be `truck` or `trailer`.",
			)
			.with_valid(json!(["truck", "trailer"])));
		}
	};
	let query = optional_string(args, "query")?.unwrap_or_default();
	let mod_filter = optional_string(args, "mod")?;
	let (limit, offset) = page_args(args, LIST_LIMIT)?;
	let files = game_files(&state, None);
	let list = files
		.vehicle_files(trailers)
		.map_err(|error| ToolError::internal(error.to_string()))?;
	let texts = load_texts(&state);
	let english = state.game_texts("EN");
	let russian = state.game_texts("RU");
	let mut rows: Vec<Value> = Vec::new();

	for file in list {
		if let Some(filter) = &mod_filter
			&& !file
				.mod_name
				.as_deref()
				.is_some_and(|name| name.eq_ignore_ascii_case(filter))
		{
			continue;
		}

		let ui_name_text = translate(
			texts.get(locale).unwrap_or(&english),
			&english,
			file.ui_name.as_deref(),
			file.mod_name.as_deref(),
		);

		if !query.is_empty() && !vehicle_matches(&file, &query, &texts, &english, &russian) {
			continue;
		}

		let mut row = serde_json::to_value(&file)?;

		if let Value::Object(object) = &mut row {
			object.insert("uiNameText".to_owned(), json!(ui_name_text));
		}

		rows.push(row);
	}

	let total = rows.len();
	let page: Vec<Value> = rows.into_iter().skip(offset).take(limit).collect();

	Ok(json!({
		"kind": kind.to_ascii_lowercase(),
		"files": page,
		"total": total,
		"hasMore": offset + page.len() < total,
	}))
}

/// Подходит ли файл машины под слова запроса.
fn vehicle_matches(
	file: &sxmle_app::game::VehicleFile,
	query: &str,
	texts: &BTreeMap<String, Arc<GameTexts>>,
	english: &GameTexts,
	russian: &GameTexts,
) -> bool {
	let mut values = vec![file.name.as_str()];

	if let Some(key) = file.ui_name.as_deref() {
		for source in [english, russian] {
			if let Some(text) = source.get(key, file.mod_name.as_deref()) {
				values.push(text);
			}
		}

		for locale in search::LOCALES {
			if let Some(locale_texts) = texts.get(locale)
				&& let Some(text) = locale_texts.get(key, file.mod_name.as_deref())
			{
				values.push(text);
			}
		}
	}

	search::matches_text(query, &values)
}

// ---------------------------------------------------------------------------
// sxmle_get_vehicle
// ---------------------------------------------------------------------------

/// Сокеты эффективного вида: пути, текущие типы и значения по умолчанию.
#[derive(Default)]
struct SocketScan {
	/// Сокет двигателей: путь, текущий тип, значение по умолчанию.
	engine: Option<(String, Option<String>, Option<String>)>,
	/// Сокет коробок передач.
	gearbox: Option<(String, Option<String>, Option<String>)>,
	/// Сокет подвесок.
	suspension: Option<(String, Option<String>, Option<String>)>,
	/// Сокет лебёдок.
	winch: Option<(String, Option<String>, Option<String>)>,
	/// Колёса: путь и тип по умолчанию.
	wheels: Option<(String, Option<String>)>,
	/// Совместимые наборы колёс: путь, тип, скейл.
	compatible_wheels: Vec<(String, Option<String>, Option<String>)>,
	/// Секции аддонов: путь и аддон по умолчанию.
	addon_sockets: Vec<(String, Option<String>)>,
	/// Места крепления аддонов: путь, `Names`, `NamesBlock`.
	sockets: Vec<(String, Vec<String>, Vec<String>)>,
}

/// Обходит эффективный вид и собирает сокеты.
fn scan_sockets(view: &XmlDocument) -> SocketScan {
	let mut scan = SocketScan::default();

	walk_paths(view, &mut |path, element| match element.name.as_str() {
		"EngineSocket" if scan.engine.is_none() => {
			scan.engine = Some((
				path,
				element.attr_value("Type"),
				element.attr_value("Default"),
			));
		}
		"GearboxSocket" if scan.gearbox.is_none() => {
			scan.gearbox = Some((
				path,
				element.attr_value("Type"),
				element.attr_value("Default"),
			));
		}
		"SuspensionSocket" if scan.suspension.is_none() => {
			scan.suspension = Some((
				path,
				element.attr_value("Type"),
				element.attr_value("Default"),
			));
		}
		"WinchUpgradeSocket" if scan.winch.is_none() => {
			scan.winch = Some((
				path,
				element.attr_value("Type"),
				element.attr_value("Default"),
			));
		}
		"Wheels" if scan.wheels.is_none() => {
			scan.wheels = Some((path, element.attr_value("DefaultWheelType")));
		}
		"CompatibleWheels" => scan.compatible_wheels.push((
			path,
			element.attr_value("Type"),
			element.attr_value("Scale"),
		)),
		"AddonSockets" => {
			scan.addon_sockets
				.push((path, element.attr_value("DefaultAddon")));
		}
		"Socket" => scan.sockets.push((
			path,
			attribute_list(element, "Names"),
			attribute_list(element, "NamesBlock"),
		)),
		_ => {}
	});

	scan
}

/// Список из атрибута через запятую.
fn attribute_list(element: &Element, name: &str) -> Vec<String> {
	element
		.attr_value(name)
		.map(|raw| {
			raw.split(',')
				.map(str::trim)
				.filter(|value| !value.is_empty())
				.map(str::to_owned)
				.collect()
		})
		.unwrap_or_default()
}

/// Ссылка на сокет с текущим и значением по умолчанию.
fn socket_json(item: Option<&(String, Option<String>, Option<String>)>) -> Value {
	item.map_or(
		Value::Null,
		|(path, current, default)| json!({ "ref": path, "current": current, "default": default }),
	)
}

/// Ссылки сокетов и мест крепления аддонов для ответа.
fn sockets_json(scan: &SocketScan) -> Value {
	let compatible: Vec<Value> = scan
		.compatible_wheels
		.iter()
		.map(|(path, wheel_type, scale)| json!({ "ref": path, "type": wheel_type, "scale": scale }))
		.collect();

	let addon_sockets: Vec<Value> = scan
		.addon_sockets
		.iter()
		.map(|(path, default_addon)| {
			let prefix = format!("{path}/");
			let sockets: Vec<Value> = scan
				.sockets
				.iter()
				.filter(|(socket_path, _, _)| {
					socket_path
						.strip_prefix(&prefix)
						.is_some_and(|rest| !rest.contains('/'))
				})
				.map(|(socket_path, names, names_block)| {
					json!({
						"ref": socket_path,
						"names": names,
						"namesBlock": names_block,
					})
				})
				.collect();

			json!({
				"ref": path,
				"defaultAddon": default_addon,
				"sockets": sockets,
			})
		})
		.collect();

	json!({
		"engine": socket_json(scan.engine.as_ref()),
		"gearbox": socket_json(scan.gearbox.as_ref()),
		"suspension": socket_json(scan.suspension.as_ref()),
		"winch": socket_json(scan.winch.as_ref()),
		"wheels": scan.wheels.as_ref().map_or(Value::Null, |(path, default)| {
			json!({ "ref": path, "default": default })
		}),
		"compatibleWheels": compatible,
		"addonSockets": addon_sockets,
	})
}

/// Сокеты трака: название сокета, вид файла и текущий тип.
fn vehicle_sockets(truck: &Truck) -> Vec<(&'static str, SearchKind, Option<String>)> {
	let data = truck.truck_data.as_ref();

	vec![
		(
			"engine",
			SearchKind::Engine,
			data.and_then(|data| data.engine_socket.as_ref())
				.and_then(|socket| socket.r#type.value.clone()),
		),
		(
			"gearbox",
			SearchKind::Gearbox,
			data.and_then(|data| data.gearbox_socket.as_ref())
				.and_then(|socket| socket.r#type.value.clone()),
		),
		(
			"suspension",
			SearchKind::Suspension,
			data.and_then(|data| data.suspension_socket.as_ref())
				.and_then(|socket| socket.r#type.value.clone()),
		),
		(
			"winch",
			SearchKind::Winch,
			data.and_then(|data| data.winch_upgrade_socket.as_ref())
				.and_then(|socket| socket.r#type.value.clone()),
		),
	]
}

/// Связанные файлы и отсутствующие по сокетам трака.
fn related_files(
	index: &NameIndex,
	truck: &Truck,
	mod_name: Option<&str>,
	locale: &str,
) -> (Vec<Value>, Vec<Value>) {
	let mut related = Vec::new();
	let mut missing = Vec::new();

	for (socket, kind, current) in vehicle_sockets(truck) {
		let Some(current) = current else {
			continue;
		};

		match index.find_stem(kind, &current, mod_name) {
			Some(entry) => related.push(json!({
				"socket": socket,
				"kind": entry.kind.as_str(),
				"name": entry.stem,
				"archiveName": entry.archive_name,
				"path": entry.path,
				"uiNameText": search::display_name(entry, locale),
				"current": current,
			})),
			None => missing.push(json!({
				"socket": socket,
				"kind": kind.as_str(),
				"name": current,
				"hint": "File not found in the game files.",
			})),
		}
	}

	let data = truck.truck_data.as_ref();

	if let Some(wheels) = data.and_then(|data| data.wheels.as_ref())
		&& let Some(current) = wheels.default_wheel_type.value.clone()
	{
		match index.find_stem(SearchKind::Wheel, &current, mod_name) {
			Some(entry) => related.push(json!({
				"socket": "wheels",
				"kind": entry.kind.as_str(),
				"name": entry.stem,
				"archiveName": entry.archive_name,
				"path": entry.path,
				"uiNameText": search::display_name(entry, locale),
				"current": current,
			})),
			None => missing.push(json!({
				"socket": "wheels",
				"kind": "wheel",
				"name": current,
				"hint": "File not found in the game files.",
			})),
		}
	}

	if let Some(data) = data {
		for compatible in &data.compatible_wheels {
			let Some(current) = compatible.r#type.value.clone() else {
				continue;
			};

			if let Some(entry) = index.find_stem(SearchKind::Wheel, &current, mod_name) {
				related.push(json!({
					"socket": "compatibleWheels",
					"kind": entry.kind.as_str(),
					"name": entry.stem,
					"archiveName": entry.archive_name,
					"path": entry.path,
					"uiNameText": search::display_name(entry, locale),
					"current": current,
				}));
			} else {
				missing.push(json!({
					"socket": "compatibleWheels",
					"kind": "wheel",
					"name": current,
					"hint": "File not found in the game files.",
				}));
			}
		}
	}

	(related, missing)
}

/// `sxmle_get_vehicle`: контекст машины.
/// Установленные аддоны трака для ответа `get_vehicle`.
///
/// В ответ попадают только установленные аддоны: полный каталог кандидатов
/// (включая неустановленные) агент запрашивает отдельно через
/// `sxmle_list_available`, иначе ответ раздувается на сотни строк.
fn installed_addons(addons: &[AddonFile]) -> impl Iterator<Item = &AddonFile> {
	addons.iter().filter(|addon| addon.installed)
}

/// `sxmle_get_vehicle`: контекст машины одним вызовом.
fn get_vehicle_blocking(app: &AppHandle, args: &Value) -> Result<Value, ToolError> {
	let state = app.state::<AppState>();
	let locale = locale_from_args(args)?;
	let address = address_arg(args)?;
	let index = name_index(&state);
	let mut kinds = Vec::new();

	if let Some(kind) = address.kind {
		if !matches!(kind, SearchKind::Truck | SearchKind::Trailer) {
			return Err(ToolError::invalid_argument(
				"Argument `kind` must be `truck` or `trailer`.",
			)
			.with_valid(json!(["truck", "trailer"])));
		}

		kinds.push(kind);
	} else {
		kinds.extend([SearchKind::Truck, SearchKind::Trailer]);
	}

	let resolved = resolve_name(
		&index,
		&address.name,
		&kinds,
		address.mod_name.as_deref(),
		locale,
	)?;

	if !matches!(resolved.kind, SearchKind::Truck | SearchKind::Trailer) {
		return Err(ToolError::invalid_argument(format!(
			"\"{}\" is a {}, not a vehicle.",
			resolved.name,
			resolved.kind.as_str()
		)));
	}

	let files = game_files(&state, resolved.mod_name.as_deref());
	let (info, opened) = open_resolved(&state, &files, &resolved, true)?;
	let (truck, view) = {
		let documents = state.documents();
		let truck = documents.truck(&info.doc_id).map_err(document_error)?;
		let view = documents
			.get(&info.doc_id)
			.map_err(document_error)?
			.view()
			.clone();

		(truck, view)
	};
	let scan = scan_sockets(&view);
	let (related, missing) = related_files(&index, &truck, resolved.mod_name.as_deref(), locale);
	let english = state.game_texts("EN");
	let texts = state.game_texts(locale);
	let all_addons = files
		.addon_files(&resolved.name)
		.map_err(|error| ToolError::internal(error.to_string()))?;
	let addons_total = all_addons.len();
	let mut addons = Vec::new();

	for addon in installed_addons(&all_addons) {
		addons.push(json!({
			"name": addon.name,
			"path": addon.path,
			"archiveName": addon.archive_name,
			"installed": addon.installed,
			"tuning": addon.tuning,
			"installType": addon.install_type,
			"dlc": addon.dlc,
			"mod": addon.mod_name,
			"uiNameText": translate(&texts, &english, addon.ui_name.as_deref(), addon.mod_name.as_deref()),
		}));
	}

	close_if_opened(&state, &info, opened);

	Ok(json!({
		"resolved": resolved_json(&resolved)?,
		"main": {
			"kind": document_kind_label(info.kind),
			"name": info.name,
			"path": info.path,
			"archiveName": info.archive_name,
			"mod": info.mod_name,
			"dlc": info.dlc,
			"uiNameText": resolved.ui_name_text,
			"revision": info.revision,
			"dirty": info.dirty,
		},
		"related": related,
		"addons": addons,
		"addonsTotal": addons_total,
		"sockets": sockets_json(&scan),
		"missing": missing,
		"next": if addons_total > addons.len() {
			Some("sxmle_list_available")
		} else {
			None
		},
	}))
}

// ---------------------------------------------------------------------------
// sxmle_read_file
// ---------------------------------------------------------------------------

/// Ограничивает текст лимитом ответа по границе символа.
fn truncate_xml(text: &str) -> (String, bool) {
	if text.len() <= READ_LIMIT_BYTES {
		return (text.to_owned(), false);
	}

	let mut end = READ_LIMIT_BYTES;

	while end > 0 && !text.is_char_boundary(end) {
		end -= 1;
	}

	(text[..end].to_owned(), true)
}

/// `sxmle_read_file`: реальное дерево XML.
fn read_file_blocking(app: &AppHandle, args: &Value) -> Result<Value, ToolError> {
	let state = app.state::<AppState>();
	let locale = locale_from_args(args)?;
	let address = address_arg(args)?;
	let include_view = super::bool_arg(args, "includeView", false)?;
	let index = name_index(&state);
	let resolved = resolve_name(
		&index,
		&address.name,
		address.kind.as_slice(),
		address.mod_name.as_deref(),
		locale,
	)?;
	let files = game_files(&state, resolved.mod_name.as_deref());
	let (info, opened) = open_resolved(&state, &files, &resolved, include_view)?;

	// Текст и хеш берутся из `Document::text`: тем же хешем отвечает
	// `sxmle_write_file` в `expectHash`, иначе чтение и запись разошлись бы.
	let (text, view_xml) = {
		let documents = state.documents();
		let document = documents.get(&info.doc_id).map_err(document_error)?;
		let text = document.text().map_err(document_error)?;
		let view_xml = if include_view && document.view_built() {
			Some(document.view().to_xml_formatted(&FormatPolicy::default()))
		} else {
			None
		};

		(text, view_xml)
	};

	close_if_opened(&state, &info, opened);

	let DocumentText {
		xml,
		hash,
		encoding,
		bom,
		bytes,
		lines,
	} = text;
	let total = xml.len() + view_xml.as_ref().map_or(0, String::len);

	if total > READ_LIMIT_BYTES {
		return Err(ToolError::file_too_large(
			total as u64,
			READ_LIMIT_BYTES as u64,
		));
	}

	let mut result = json!({
		"resolved": resolved_json(&resolved)?,
		"document": document_json(&info),
		"xml": xml,
		"hash": hash,
		"encoding": encoding,
		"bom": bom,
		"bytes": bytes,
		"lines": lines,
	});

	if let Some(view) = view_xml
		&& let Value::Object(object) = &mut result
	{
		object.insert("view".to_owned(), Value::String(view));
	}

	Ok(result)
}

// ---------------------------------------------------------------------------
// sxmle_read_fields
// ---------------------------------------------------------------------------

/// Собирает поля документа по правилам редактора.
///
/// Наследованные поля (есть в эффективном виде, но не в реальном дереве)
/// помечаются `inherited: true`. `changed_only` оставляет поля, значение
/// которых отличается от выгрузки игры или которых в выгрузке нет.
fn collect_fields(
	real: &XmlDocument,
	view: Option<&XmlDocument>,
	rules: &[FieldRule],
	changed_only: bool,
	defaults: &sxmle_app::defaults::FileDefaults,
) -> Vec<Value> {
	let real_values = domain_editable::collect(real, rules);
	let mut inherited: Vec<CollectedField> = match view {
		Some(view) => domain_editable::collect(view, rules),
		None => Vec::new(),
	};
	let real_keys: std::collections::HashSet<(String, String)> = real_values
		.iter()
		.map(|field| (field.selector.clone(), field.attribute.clone()))
		.collect();

	inherited
		.retain(|field| !real_keys.contains(&(field.selector.clone(), field.attribute.clone())));

	let mut fields = Vec::new();

	for (field, is_inherited) in real_values
		.into_iter()
		.map(|field| (field, false))
		.chain(inherited.into_iter().map(|field| (field, true)))
	{
		let Some(value) = field.value else {
			continue;
		};
		let default_value = defaults
			.get(&field.selector)
			.and_then(|attributes| attributes.get(&field.attribute))
			.cloned();
		let is_changed = default_value.as_deref() != Some(value.as_str());

		if changed_only && !is_changed {
			continue;
		}

		let label = field_label(rules, &field.selector, &field.attribute)
			.map_or_else(|| field.attribute.clone(), str::to_owned);

		fields.push(json!({
			"selector": field.selector,
			"attribute": field.attribute,
			"value": value,
			"label": label,
			"defaultValue": default_value,
			"inherited": is_inherited,
		}));
	}

	fields
}

/// Фильтр полей из аргумента `fields`.
fn fields_filter(args: &Value) -> Result<bool, ToolError> {
	match optional_string(args, "fields")?.as_deref() {
		None | Some("all") => Ok(false),
		Some("changed") => Ok(true),
		Some(_) => Err(ToolError::invalid_argument(
			"Argument `fields` must be `all` or `changed`.",
		)
		.with_valid(json!(["all", "changed"]))),
	}
}

/// `sxmle_read_fields`: поля документа.
fn read_fields_blocking(app: &AppHandle, args: &Value) -> Result<Value, ToolError> {
	let state = app.state::<AppState>();
	let locale = locale_from_args(args)?;
	let changed_only = fields_filter(args)?;
	let doc_id = optional_string(args, "docId")?;

	let (info, resolved, opened) = if let Some(doc_id) = doc_id {
		let documents = state.documents();
		let document = documents.get(&doc_id).map_err(document_error)?;
		let info = document.info().clone();
		drop(documents);

		let index = name_index(&state);
		let resolved = resolved_from_info(&index, &info, locale);

		(info, resolved, false)
	} else {
		let address = address_arg(args)?;
		let index = name_index(&state);
		let resolved = resolve_name(
			&index,
			&address.name,
			address.kind.as_slice(),
			address.mod_name.as_deref(),
			locale,
		)?;
		let files = game_files(&state, resolved.mod_name.as_deref());
		let (info, opened) = open_resolved(&state, &files, &resolved, true)?;

		(info, resolved, opened)
	};

	let defaults = defaults::attributes(&info);
	let rules = editable::rules(info.kind);
	let (fields, revision) = {
		let documents = state.documents();
		let document = documents.get(&info.doc_id).map_err(document_error)?;
		let fields = rules.map_or_else(Vec::new, |rules| {
			collect_fields(
				document.document(),
				document.view_built().then(|| document.view()),
				rules,
				changed_only,
				&defaults,
			)
		});
		let revision = document.info().revision;

		(fields, revision)
	};

	close_if_opened(&state, &info, opened);

	let mut result = json!({
		"resolved": resolved_json(&resolved)?,
		"document": document_json(&info),
		"revision": revision,
		"fields": fields,
	});

	if rules.is_none()
		&& let Value::Object(object) = &mut result
	{
		object.insert(
			"hint".to_owned(),
			Value::String(
				"This document kind has no editable fields; read it with sxmle_read_file."
					.to_owned(),
			),
		);
	}

	Ok(result)
}

// ---------------------------------------------------------------------------
// sxmle_read_xml
// ---------------------------------------------------------------------------

/// Копия элемента с обрезанными по глубине потомками.
///
/// `depth` — сколько уровней от корня фрагмента вернуть: `1` — только сам
/// элемент. Признак `truncated` ставится, если элементы отброшены.
fn prune_element(element: &Element, depth: u64, level: u64, truncated: &mut bool) -> Element {
	let mut copy = element.clone();

	if level + 1 >= depth {
		if copy
			.children
			.iter()
			.any(|node| matches!(node, Node::Element(_)))
		{
			*truncated = true;
			copy.children
				.retain(|node| !matches!(node, Node::Element(_)));
		}

		return copy;
	}

	for node in &mut copy.children {
		if let Node::Element(child) = node {
			*child = prune_element(child, depth, level + 1, truncated);
		}
	}

	copy
}

/// Форматирует элемент с ограничением глубины и размера.
fn fragment_xml(element: &Element, depth: u64) -> (String, bool) {
	let mut truncated = false;
	let pruned = prune_element(element, depth, 0, &mut truncated);
	let text = XmlDocument::new(pruned).to_xml_formatted(&FormatPolicy::default());
	let (text, size_truncated) = truncate_xml(&text);

	(text, truncated || size_truncated)
}

/// `sxmle_read_xml`: форматированный фрагмент реального дерева.
fn read_xml_blocking(app: &AppHandle, args: &Value) -> Result<Value, ToolError> {
	let state = app.state::<AppState>();
	let locale = locale_from_args(args)?;
	let address = address_arg(args)?;
	let selector = optional_string(args, "ref")?
		.or(optional_string(args, "selector")?)
		.filter(|value| !value.trim().is_empty());
	let depth_value = number_arg(args, "depth", MAX_DEPTH)?;

	if depth_value == 0 || depth_value > MAX_DEPTH {
		return Err(
			ToolError::invalid_argument("Argument `depth` must be between 1 and 64.")
				.with_valid(json!({ "minimum": 1, "maximum": MAX_DEPTH })),
		);
	}

	let index = name_index(&state);
	let resolved = resolve_name(
		&index,
		&address.name,
		address.kind.as_slice(),
		address.mod_name.as_deref(),
		locale,
	)?;
	let files = game_files(&state, resolved.mod_name.as_deref());
	let (info, opened) = open_resolved(&state, &files, &resolved, false)?;

	let (xml, truncated) = {
		let documents = state.documents();
		let document = documents.get(&info.doc_id).map_err(document_error)?;

		match selector.as_deref() {
			Some(selector) => {
				let element = resolve(document.document(), selector).map_err(|error| {
					ToolError::not_found(format!(
						"Selector `{selector}` not found in {}: {error}",
						info.archive_name
					))
					.with_hint(
						"Take selectors from sxmle_read_fields or refs from sxmle_get_vehicle.",
					)
				})?;

				fragment_xml(element, depth_value)
			}
			None => {
				let text = document
					.document()
					.to_xml_formatted(&FormatPolicy::default());

				truncate_xml(&text)
			}
		}
	};

	close_if_opened(&state, &info, opened);

	Ok(json!({
		"resolved": resolved_json(&resolved)?,
		"document": document_json(&info),
		"selector": selector,
		"xml": xml,
		"truncated": truncated,
	}))
}

// ---------------------------------------------------------------------------
// sxmle_list_available
// ---------------------------------------------------------------------------

/// Типы сокета трака: что именно принимает его сокет нужного вида.
///
/// Каталог кандидатов строит `sxmle_app::sockets::available`; инструмент
/// оставляет только подходящие этому траку файлы. У аддонов фильтр уже внутри
/// каталога (`available_addons`), поэтому здесь пусто.
fn socket_values(truck: &Truck, kind: sockets::AvailableKind) -> Vec<String> {
	let Some(data) = truck.truck_data.as_ref() else {
		return Vec::new();
	};

	let single = |socket: Option<&TruckSocket>| {
		socket
			.and_then(|socket| socket.r#type.value.clone())
			.into_iter()
			.collect::<Vec<String>>()
	};

	match kind {
		sockets::AvailableKind::Engines => single(data.engine_socket.as_ref()),
		sockets::AvailableKind::Gearboxes => single(data.gearbox_socket.as_ref()),
		sockets::AvailableKind::Suspensions => single(data.suspension_socket.as_ref()),
		sockets::AvailableKind::Winches => single(data.winch_upgrade_socket.as_ref()),
		sockets::AvailableKind::Wheels => {
			let mut types: Vec<String> = Vec::new();

			if let Some(default) = data
				.wheels
				.as_ref()
				.and_then(|wheels| wheels.default_wheel_type.value.clone())
			{
				types.push(default);
			}

			for compatible in &data.compatible_wheels {
				if let Some(value) = compatible.r#type.value.clone()
					&& !types.contains(&value)
				{
					types.push(value);
				}
			}

			types
		}
		sockets::AvailableKind::Addons => Vec::new(),
	}
}

/// Кандидат подходит под слова запроса.
fn candidate_matches(candidate: &Value, query: &str) -> bool {
	let mut values: Vec<&str> = Vec::new();

	for key in ["name", "uiName", "uiNameText", "installType", "archiveName"] {
		if let Some(value) = candidate.get(key).and_then(Value::as_str) {
			values.push(value);
		}
	}

	search::matches_text(query, &values)
}

/// `sxmle_list_available`: кандидаты сокета трака.
///
/// Каталог и характеристики даёт сценарий `sxmle_app::sockets::available`
/// (план 14, §4.12, §8.4): здесь остаются фильтр по сокету машины, язык ответа
/// и страницы `total`/`hasMore`.
fn list_available_blocking(app: &AppHandle, args: &Value) -> Result<Value, ToolError> {
	let state = app.state::<AppState>();
	let locale = locale_from_args(args)?;
	let vehicle = optional_string(args, "vehicle")?
		.or(optional_string(args, "name")?)
		.ok_or_else(|| {
			ToolError::invalid_argument("Argument `vehicle` must be a string.")
				.with_hint("Pass the vehicle name or the user's words for it.")
		})?;
	let kind_value = string_arg(args, "kind")?;
	let kind = sockets::AvailableKind::parse(&kind_value).ok_or_else(|| {
		ToolError::invalid_argument(format!("Unknown socket kind `{kind_value}`.")).with_valid(
			json!([
				"engines",
				"gearboxes",
				"suspensions",
				"winches",
				"wheels",
				"addons"
			]),
		)
	})?;
	let query = optional_string(args, "query")?.unwrap_or_default();
	let (limit, offset) = page_args(args, LIST_LIMIT)?;
	let index = name_index(&state);
	let resolved = resolve_name(
		&index,
		&vehicle,
		&[SearchKind::Truck, SearchKind::Trailer],
		None,
		locale,
	)?;
	let files = game_files(&state, resolved.mod_name.as_deref());
	let (info, opened) = open_resolved(&state, &files, &resolved, true)?;
	let truck = {
		let documents = state.documents();
		documents.truck(&info.doc_id).map_err(document_error)?
	};
	let allowed = socket_values(&truck, kind);
	let requested = state.game_texts(locale);
	let english = state.game_texts("EN");
	let mut candidates: Vec<Value> =
		sockets::available(&files, &requested, kind, Some(&resolved.name), None)
			.into_iter()
			.filter(|item| {
				kind == sockets::AvailableKind::Addons
					|| allowed.iter().any(|allowed| allowed == &item.name)
			})
			.filter_map(|mut item| {
				if item.ui_name_text.is_none() {
					item.ui_name_text = translate(
						&requested,
						&english,
						item.ui_name.as_deref(),
						item.mod_name.as_deref(),
					);
				}

				serde_json::to_value(&item).ok()
			})
			.collect();

	close_if_opened(&state, &info, opened);

	if !query.is_empty() {
		candidates.retain(|candidate| candidate_matches(candidate, &query));
	}

	let total = candidates.len();
	let page: Vec<Value> = candidates.into_iter().skip(offset).take(limit).collect();
	let socket = allowed.first().cloned();
	let mut result = json!({
		"resolved": resolved_json(&resolved)?,
		"kind": kind_value.to_ascii_lowercase(),
		"socket": socket,
		"candidates": page,
		"total": total,
		"hasMore": offset + page.len() < total,
	});

	if total == 0
		&& let Value::Object(object) = &mut result
	{
		object.insert(
			"hint".to_owned(),
			Value::String(if kind == sockets::AvailableKind::Addons {
				"No addon candidates for this vehicle. Check the vehicle name and the installed mods."
					.to_owned()
			} else if allowed.is_empty() {
				format!(
					"Vehicle has no `{}` socket; read the XML with sxmle_read_file to check the TruckData block.",
					kind_value.to_ascii_lowercase()
				)
			} else {
				"No candidates for this socket. Try another query or check the game files."
					.to_owned()
			}),
		);
	}

	Ok(result)
}

// ---------------------------------------------------------------------------
// sxmle_search
// ---------------------------------------------------------------------------

/// Виды из аргумента `kinds`.
fn kinds_arg(args: &Value) -> Result<Vec<SearchKind>, ToolError> {
	let Some(value) = args.get("kinds") else {
		return Ok(Vec::new());
	};
	let Value::Array(items) = value else {
		return Err(ToolError::invalid_argument(
			"Argument `kinds` must be an array of kind names.",
		)
		.with_valid(search_kind_values()));
	};
	let mut kinds = Vec::new();

	for item in items {
		let Some(text) = item.as_str() else {
			return Err(
				ToolError::invalid_argument("Argument `kinds` must contain strings only.")
					.with_valid(search_kind_values()),
			);
		};
		let Some(kind) = SearchKind::parse(text) else {
			return Err(
				ToolError::invalid_argument(format!("Unknown kind `{text}`."))
					.with_valid(search_kind_values()),
			);
		};

		kinds.push(kind);
	}

	Ok(kinds)
}

/// `sxmle_search`: свободный поиск по именам.
fn search_blocking(app: &AppHandle, args: &Value) -> Result<Value, ToolError> {
	let state = app.state::<AppState>();
	let locale = locale_from_args(args)?;
	let query = match args.get("query") {
		Some(Value::String(value)) => value.clone(),
		None | Some(Value::Null) => String::new(),
		Some(_) => {
			return Err(ToolError::invalid_argument(
				"Argument `query` must be a string.",
			));
		}
	};
	let scope = match optional_string(args, "scope")? {
		None => SearchScope::All,
		Some(value) => SearchScope::parse(&value).ok_or_else(|| {
			ToolError::invalid_argument("Argument `scope` must be `documents`, `entries` or `all`.")
				.with_valid(json!(["documents", "entries", "all"]))
		})?,
	};
	let kinds = kinds_arg(args)?;
	let mod_filter = optional_string(args, "mod")?;
	let (limit, offset) = page_args(args, search::DEFAULT_LIMIT)?;
	let index = name_index(&state);
	let page = index.search(
		&SearchRequest::new(&query)
			.in_scope(scope)
			.of_kinds(&kinds)
			.from_mod(mod_filter.as_deref())
			.in_locale(locale)
			.page(limit, offset),
	);
	let mut result = json!({
		"results": serde_json::to_value(&page.results)?,
		"total": page.total,
		"hasMore": page.has_more,
	});

	if page.results.is_empty()
		&& let Value::Object(object) = &mut result
	{
		object.insert(
			"hint".to_owned(),
			Value::String(
				"No matches. Try fewer words, another spelling, or read the `start` guide topic."
					.to_owned(),
			),
		);
	}

	Ok(result)
}

// ---------------------------------------------------------------------------
// Тесты метаданных и чистых помощников
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
	use super::*;
	use sxmle_app::defaults::FileDefaults;
	use sxmle_domain::xml::parse;

	/// Предел длины описания инструмента (§7.1).
	const DESCRIPTION_LIMIT: usize = 600;

	/// Непустой текст и предел длины.
	fn assert_short_text(value: &str, limit: usize, name: &str) {
		assert!(!value.trim().is_empty(), "{name}: пустой текст");
		assert!(
			value.chars().count() <= limit,
			"{name}: {} символов",
			value.chars().count()
		);
	}

	/// Таблица чтения: имена, описания, схемы и флаг `write`.
	#[test]
	fn таблица_чтения_описывает_инструменты() {
		let tools = defs();
		let names: Vec<&str> = tools.iter().map(|tool| tool.name).collect();

		assert!(!tools.is_empty());

		for name in [
			"sxmle_list_vehicles",
			"sxmle_get_vehicle",
			"sxmle_read_file",
			"sxmle_read_fields",
			"sxmle_read_xml",
			"sxmle_list_available",
			"sxmle_search",
		] {
			assert!(names.contains(&name), "нет инструмента {name}");
		}

		assert_eq!(names.len(), 7);
		assert_eq!(
			names.iter().collect::<std::collections::HashSet<_>>().len(),
			names.len(),
			"имена уникальны"
		);

		let mut budget = 0;

		for tool in &tools {
			assert!(!tool.write, "{}: чтение не пишет", tool.name);
			assert!(
				tool.name.starts_with("sxmle_")
					&& tool
						.name
						.chars()
						.all(|character| character.is_ascii_lowercase() || character == '_'),
				"{}: имя по шаблону",
				tool.name
			);
			assert!(tool.name.len() <= 64);
			assert_short_text(tool.title, 64, tool.name);
			assert_short_text(tool.description, DESCRIPTION_LIMIT, tool.name);
			budget += tool.title.chars().count() + tool.description.chars().count();

			let schema = (tool.schema)();

			assert_eq!(schema["type"], "object", "{}: схема-объект", tool.name);
			assert!(
				schema["properties"].is_object(),
				"{}: есть свойства",
				tool.name
			);
		}

		assert!(budget <= 20 * 1024, "бюджет описаний: {budget}");
	}

	/// Поля собираются по правилам, помечают наследование и отличие от умолчаний.
	#[test]
	fn поля_собираются_по_правилам() {
		let document = parse(
			r#"<Truck Type="Truck"><TruckData FuelCapacity="200" BackSteerSpeed="0.5" /><GameData><UiDesc UiName="UI_ANK" /></GameData></Truck>"#,
		)
		.expect("разбор");
		let inherited = parse(
			r#"<Truck Type="Truck"><TruckData FuelCapacity="200" BackSteerSpeed="0.5" SteerSpeed="0.1" /></Truck>"#,
		)
		.expect("разбор вида");
		let rules = domain_editable::TRUCK;
		let mut defaults = FileDefaults::new();
		let mut attributes = BTreeMap::new();

		attributes.insert("FuelCapacity".to_owned(), "200".to_owned());
		defaults.insert("/Truck/TruckData".to_owned(), attributes);

		let all = collect_fields(&document, Some(&inherited), rules, false, &defaults);
		let changed = collect_fields(&document, Some(&inherited), rules, true, &defaults);
		let fuel = all
			.iter()
			.find(|field| field["attribute"] == "FuelCapacity")
			.expect("поле FuelCapacity");

		assert_eq!(fuel["selector"], "/Truck/TruckData");
		assert_eq!(fuel["value"], "200");
		assert_eq!(fuel["label"], "truckData.fuelCapacity");
		assert_eq!(fuel["defaultValue"], "200");
		assert_eq!(fuel["inherited"], false);
		assert!(
			changed
				.iter()
				.all(|field| field["attribute"] != "FuelCapacity"),
			"совпавшее с умолчанием не попадает в changed"
		);

		let steer = all
			.iter()
			.find(|field| field["attribute"] == "SteerSpeed")
			.expect("унаследованное поле SteerSpeed");

		assert_eq!(steer["inherited"], true, "поле есть только в виде");
		assert!(
			changed
				.iter()
				.any(|field| field["attribute"] == "SteerSpeed"),
			"унаследованное поле без умолчания остаётся в changed"
		);
	}

	/// Фрагмент обрезается по глубине и помечает `truncated`.
	#[test]
	fn фрагмент_обрезается_по_глубине() {
		let document = parse(
			r#"<Truck><GameData><UiDesc UiName="UI" /><WinchSocket Pos="1" /></GameData></Truck>"#,
		)
		.expect("разбор");
		let element = resolve(&document, "/Truck/GameData").expect("селектор");

		let (full, truncated) = fragment_xml(element, MAX_DEPTH);

		assert!(full.contains("UiDesc"), "без глубины фрагмент полный");
		assert!(!truncated);

		let (shallow, truncated) = fragment_xml(element, 1);

		assert!(shallow.contains("GameData"));
		assert!(!shallow.contains("UiDesc"), "потомки отброшены");
		assert!(truncated, "обрезание помечено");
	}

	/// Хеш меняется вместе с деревом.
	#[test]
	fn хеш_меняется_с_деревом() {
		let first = parse(r#"<Truck Type="Truck" />"#).expect("разбор");
		let second = parse(r#"<Truck Type="Trailer" />"#).expect("разбор");

		assert_ne!(
			sxmle_app::documents::document_hash(&first),
			sxmle_app::documents::document_hash(&second)
		);
		assert_eq!(
			sxmle_app::documents::document_hash(&first),
			sxmle_app::documents::document_hash(&first)
		);
		assert_eq!(sxmle_app::documents::document_hash(&first).len(), 8);
	}

	/// Длинный текст обрезается по границе символа.
	#[test]
	fn длинный_текст_обрезается_по_границе() {
		let text = "я".repeat(READ_LIMIT_BYTES);

		let (cut, truncated) = truncate_xml(&text);

		assert!(truncated);
		assert!(cut.len() <= READ_LIMIT_BYTES);
		assert!(cut.is_char_boundary(cut.len()));
		assert!(
			std::str::from_utf8(cut.as_bytes()).is_ok(),
			"граница символа не разрезана"
		);
		assert!(!truncate_xml("short").1);
	}

	/// Лимиты страниц проверяются, а не зажимаются молча.
	#[test]
	fn лимиты_страниц_проверяются() {
		assert_eq!(page_args(&json!({ "limit": 20 }), 20).unwrap(), (20, 0));
		assert!(page_args(&json!({ "limit": 0 }), 20).is_err());
		assert!(page_args(&json!({ "limit": 51 }), 20).is_err());
		assert!(page_args(&json!({ "offset": 1001 }), 20).is_err());
		assert_eq!(
			page_args(&json!({ "limit": 50, "offset": 1000 }), 20).unwrap(),
			(50, 1000)
		);
	}

	/// Адрес документа читается из объекта и с верхнего уровня.
	#[test]
	fn адрес_документа_читается() {
		let nested = address_arg(&json!({
			"document": { "name": "ank_mk38", "kind": "truck" }
		}))
		.expect("объект документа");

		assert_eq!(nested.name, "ank_mk38");
		assert_eq!(nested.kind, Some(SearchKind::Truck));

		let flat = address_arg(&json!({ "name": "ank_mk38" })).expect("верхний уровень");

		assert_eq!(flat.name, "ank_mk38");
		assert_eq!(flat.kind, None);
		assert!(address_arg(&json!({})).is_err());
	}

	/// Вид документа переводится в строку поиска и обратно.
	#[test]
	fn виды_документов_переводятся() {
		for kind in [
			DocumentKind::Truck,
			DocumentKind::Trailer,
			DocumentKind::Engines,
			DocumentKind::Gearboxes,
			DocumentKind::Suspensions,
			DocumentKind::Winches,
			DocumentKind::Wheels,
			DocumentKind::Wheel,
			DocumentKind::Addon,
		] {
			let search_kind = search_kind_of_document(kind);

			assert!(search_kind.document_kind().is_some());
			assert!(!document_kind_label(kind).is_empty());
		}
	}

	/// Сканер сокетов видит типы и места крепления аддонов.
	#[test]
	fn сканер_сокетов_видит_сокеты() {
		let document = parse(
			r#"<Truck><TruckData><EngineSocket Type="e_ru" Default="e_ru" /><Wheels DefaultWheelType="wheels_a" /><CompatibleWheels Type="wheels_b" Scale="1.0" /></TruckData><GameData><AddonSockets DefaultAddon="a"><Socket Names="FuelTank, Spare" NamesBlock="Crane" /></AddonSockets></GameData></Truck>"#,
		)
		.expect("разбор");
		let scan = scan_sockets(&document);
		let engine = scan.engine.as_ref().expect("двигатель");

		assert_eq!(engine.0, "/Truck/TruckData/EngineSocket");
		assert_eq!(engine.1.as_deref(), Some("e_ru"));
		assert_eq!(
			scan.wheels
				.as_ref()
				.and_then(|wheels| wheels.1.clone())
				.as_deref(),
			Some("wheels_a")
		);
		assert_eq!(scan.compatible_wheels.len(), 1);

		let json = sockets_json(&scan);

		assert_eq!(json["engine"]["current"], "e_ru");
		assert_eq!(
			json["addonSockets"][0]["sockets"][0]["names"][0],
			"FuelTank"
		);
		assert_eq!(
			json["addonSockets"][0]["sockets"][0]["namesBlock"][0],
			"Crane"
		);
	}

	/// Ошибка резолвера превращается в `ambiguous` с `valid`.
	#[test]
	fn ошибка_резолвера_учит() {
		let resolved = [
			Resolved {
				name: "scout_800".to_owned(),
				ui_name_text: Some("Scout 800".to_owned()),
				kind: SearchKind::Truck,
				archive_name: "a".to_owned(),
				path: "b".to_owned(),
				mod_name: None,
				dlc: None,
			},
			Resolved {
				name: "scout_800".to_owned(),
				ui_name_text: Some("Scout 800".to_owned()),
				kind: SearchKind::Truck,
				archive_name: "c".to_owned(),
				path: "d".to_owned(),
				mod_name: Some("scout_pack".to_owned()),
				dlc: None,
			},
		];
		let error = resolve_error(
			"scout_800",
			ResolveError::Ambiguous {
				valid: resolved.to_vec(),
			},
		);

		assert_eq!(error.code, codes::AMBIGUOUS);
		assert!(error.hint.is_some());
		assert_eq!(
			error.valid.as_ref().and_then(Value::as_array).map(Vec::len),
			Some(2)
		);

		let error = resolve_error("нет_такого", ResolveError::NotFound { valid: Vec::new() });

		assert_eq!(error.code, codes::NOT_FOUND);
		assert!(error.hint.is_some());
	}

	/// `get_vehicle` отдаёт только установленные аддоны: остальные — отдельно.
	#[test]
	fn get_vehicle_отдаёт_только_установленные_аддоны() {
		let addon = |name: &str, installed: bool| AddonFile {
			name: name.to_owned(),
			path: format!("classes/addons/{name}.xml"),
			archive_name: format!("[media]\\classes\\addons\\{name}.xml"),
			ui_name: None,
			install_type: Some("Type".to_owned()),
			tuning: false,
			installed,
			dlc: None,
			mod_name: None,
		};
		let addons = [
			addon("installed_one", true),
			addon("candidate_one", false),
			addon("installed_two", true),
		];
		let names: Vec<&str> = installed_addons(&addons)
			.map(|addon| addon.name.as_str())
			.collect();

		assert_eq!(names, ["installed_one", "installed_two"]);
		assert_eq!(
			addons.len() - names.len(),
			1,
			"кандидаты не попадают в ответ get_vehicle"
		);
	}
}
