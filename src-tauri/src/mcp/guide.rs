//! Официальный гайд: загрузка `assets/guide.json.gz`, оглавление, разделы, поиск.
//!
//! Ассет собирается одноразовым `scripts/guide-extract.mjs` из `guide.pdf`
//! (план 14, §4.16) и встроен в бинарник сжатым JSON: чтения с диска нет,
//! распаковка — один раз при первом обращении. Главы API программы (`start`,
//! `api-*`) живут строками в [`super::guide_app`] и идут первыми, поэтому
//! повторное извлечение PDF не затирает рецепты.
//!
//! Ответ по разделу ограничен 16 КиБ: длинный текст режется на части по
//! границам абзацев, сумма частей равна исходному тексту.

// `ToolError` содержит подсказки и `valid[]` и потому велик для `Err`; это
// осознанная цена единого типа ошибок инструментов MCP.
#![allow(clippy::result_large_err)]

use std::collections::HashMap;
use std::io::Read;
use std::sync::OnceLock;

use flate2::read::GzDecoder;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::mcp::error::{ToolError, codes};
use crate::mcp::guide_app;

/// Язык гайда.
pub const GUIDE_LANG: &str = "en";

/// Предел ответа по разделу (план 14, §4.16).
pub const PART_BYTES: usize = 16 * 1024;

/// Предел текста части: запас на JSON-обёртку ответа (`id`, `title`, `parts`, …)
/// и экранирование кавычек в XML-примерах.
const PART_TEXT_BYTES: usize = PART_BYTES - 2048;

/// Больше совпадений, чем это, `sxmle_guide_search` не отдаёт (план 14, §4.16).
pub const MAX_SEARCH_RESULTS: usize = 10;

/// Сколько символов текста попадает в сниппет до и после совпадения.
const SNIPPET_BEFORE: usize = 80;
const SNIPPET_AFTER: usize = 120;

/// Сколько ближайших заголовков отдаётся в `valid[]` при неизвестном `id`.
const VALID_TITLES: usize = 5;

/// `meta` ассета.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
	/// Название гайда.
	pub title: String,

	/// Язык текста (`en`).
	pub lang: String,

	/// Источник (`guide.pdf`).
	pub source: String,

	/// Версия документа, если известна.
	#[serde(default)]
	pub version: Option<String>,

	/// Когда собран ассет (ISO 8601).
	pub generated_at: String,

	/// Число глав PDF в ассете.
	pub chapters: usize,
}

/// Раздел в формате ассета.
#[derive(Debug, Clone, Deserialize)]
pub struct AssetChapter {
	/// Стабильный id.
	pub id: String,

	/// Заголовок из оглавления PDF.
	pub title: String,

	/// Уровень вложенности (0 — верхний).
	#[serde(default)]
	pub level: u8,

	/// id родительского раздела.
	#[serde(default)]
	pub parent: Option<String>,

	/// Страницы PDF `[первая, последняя]`.
	#[serde(default)]
	pub pages: Option<[u32; 2]>,

	/// Число частей, посчитанное при извлечении.
	#[serde(default)]
	pub parts: usize,

	/// Источник раздела (`guide`).
	#[serde(default = "asset_source")]
	pub source: String,

	/// Текст раздела.
	pub text: String,
}

fn asset_source() -> String {
	"guide".to_owned()
}

/// Ассет гайда.
#[derive(Debug, Clone, Deserialize)]
pub struct Asset {
	/// Сведения о гайде.
	pub meta: Meta,

	/// Разделы PDF.
	pub chapters: Vec<AssetChapter>,
}

/// Раздел объединённого оглавления: главы API программы и разделы PDF.
#[derive(Debug, Clone)]
pub struct Chapter {
	/// Стабильный id.
	pub id: String,

	/// Заголовок.
	pub title: String,

	/// Уровень вложенности.
	pub level: u8,

	/// id родительского раздела.
	pub parent: Option<String>,

	/// Источник: `app` (текст программы) или `guide` (PDF).
	pub source: &'static str,

	/// Страницы PDF.
	pub pages: Option<[u32; 2]>,

	/// Текст раздела.
	pub text: String,

	/// Число частей.
	pub parts: usize,
}

impl Chapter {
	/// Раздел с посчитанным числом частей.
	fn new(
		id: String,
		title: String,
		level: u8,
		parent: Option<String>,
		source: &'static str,
		pages: Option<[u32; 2]>,
		text: String,
	) -> Self {
		let parts = split_parts(&text).len();

		Self {
			id,
			title,
			level,
			parent,
			source,
			pages,
			text,
			parts,
		}
	}
}

/// Одна часть раздела.
#[derive(Debug, Clone)]
pub struct Section {
	/// Раздел.
	pub chapter: &'static Chapter,

	/// Номер части (1-based).
	pub part: u64,

	/// Всего частей.
	pub parts: usize,

	/// Текст части.
	pub text: &'static str,
}

/// Совпадение поиска по гайду.
#[derive(Debug, Clone)]
pub struct SearchHit {
	/// Раздел с совпадением.
	pub chapter: &'static Chapter,

	/// Фрагмент текста вокруг совпадения.
	pub snippet: String,
}

/// Загруженный гайд: оглавление и индекс по id.
#[derive(Debug)]
pub struct Guide {
	meta: Meta,
	chapters: Vec<Chapter>,
	index: HashMap<String, usize>,
}

impl Guide {
	/// `meta` ассета.
	pub fn meta(&self) -> &Meta {
		&self.meta
	}

	/// Разделы в порядке выдачи: главы API, затем PDF.
	pub fn chapters(&self) -> &[Chapter] {
		&self.chapters
	}

	/// Оглавление: все разделы или отобранные по словам запроса.
	pub fn topics(&self, query: Option<&str>) -> Vec<&Chapter> {
		let Some(query) = query.map(str::trim).filter(|query| !query.is_empty()) else {
			return self.chapters.iter().collect();
		};
		let words: Vec<String> = query
			.to_lowercase()
			.split_whitespace()
			.map(str::to_owned)
			.collect();

		self.chapters
			.iter()
			.filter(|chapter| {
				let title = chapter.title.to_lowercase();
				let id = chapter.id.to_lowercase();

				words
					.iter()
					.all(|word| title.contains(word.as_str()) || id.contains(word.as_str()))
			})
			.collect()
	}

	/// Раздел по id.
	pub fn find(&self, id: &str) -> Result<&Chapter, ToolError> {
		self.index
			.get(id)
			.and_then(|&index| self.chapters.get(index))
			.ok_or_else(|| not_found(self, id))
	}
}

/// Встроенный гайд; `None` — ассет битый (в тестах не встречается).
pub fn guide() -> Option<&'static Guide> {
	GUIDE.get_or_init(load).as_ref()
}

static GUIDE: OnceLock<Option<Guide>> = OnceLock::new();

/// Читает и распаковывает встроенный ассет.
fn load() -> Option<Guide> {
	let mut decoder = GzDecoder::new(&include_bytes!("../../assets/guide.json.gz")[..]);
	let mut json = String::new();
	decoder.read_to_string(&mut json).ok()?;
	let asset: Asset = serde_json::from_str(&json).ok()?;

	from_asset(asset)
}

/// Объединяет главы API программы и разделы PDF; `None` — ассет некорректен.
fn from_asset(asset: Asset) -> Option<Guide> {
	let mut chapters = Vec::with_capacity(asset.chapters.len() + 6);

	for chapter in guide_app::chapters() {
		chapters.push(Chapter::new(
			chapter.id.to_owned(),
			chapter.title.to_owned(),
			0,
			None,
			"app",
			None,
			chapter.text.to_owned(),
		));
	}

	for chapter in asset.chapters {
		if chapter.text.trim().is_empty() {
			return None;
		}

		chapters.push(Chapter::new(
			chapter.id,
			chapter.title,
			chapter.level,
			chapter.parent,
			"guide",
			chapter.pages,
			chapter.text,
		));
	}

	let mut index = HashMap::with_capacity(chapters.len());
	for (position, chapter) in chapters.iter().enumerate() {
		if index.insert(chapter.id.clone(), position).is_some() {
			return None;
		}
	}

	Some(Guide {
		meta: asset.meta,
		chapters,
		index,
	})
}

/// Оглавление (главы API первыми, затем PDF).
pub fn topics(query: Option<&str>) -> Result<Vec<&'static Chapter>, ToolError> {
	guide()
		.map(|guide| guide.topics(query))
		.ok_or_else(asset_unavailable)
}

/// Раздел по id с проверкой номера части.
pub fn section(id: &str, part: Option<u64>) -> Result<Section, ToolError> {
	let chapter = find(id)?;
	let parts = split_parts(&chapter.text);
	let part = match part {
		None => 1,
		Some(part) if part >= 1 => part,
		Some(part) => {
			return Err(ToolError::invalid_argument(format!(
				"Argument `part` must be a positive integer, got {part}."
			))
			.with_hint("Omit `part` to get the first part."));
		}
	};

	if part as usize > parts.len() {
		let valid: Vec<u64> = (1..=parts.len() as u64).collect();

		return Err(ToolError::invalid_argument(format!(
			"Topic `{id}` has {} part(s); `part` {part} is out of range.",
			parts.len()
		))
		.with_hint("Call `sxmle_guide` again with `part` from `valid`.")
		.with_valid(json!(valid)));
	}

	let text = parts[part as usize - 1];

	Ok(Section {
		chapter,
		part,
		parts: parts.len(),
		text,
	})
}

/// Раздел по id.
pub fn find(id: &str) -> Result<&'static Chapter, ToolError> {
	guide().ok_or_else(asset_unavailable)?.find(id)
}

/// Поиск по тексту гайда: не больше [`MAX_SEARCH_RESULTS`] совпадений.
pub fn search(query: &str, limit: Option<u64>) -> Result<Vec<SearchHit>, ToolError> {
	let query = query.trim();
	if query.is_empty() {
		return Err(
			ToolError::invalid_argument("Argument `query` must not be empty.")
				.with_hint("Pass a word or phrase, for example \"torque\" or \"addon\"."),
		);
	}

	let guide = guide().ok_or_else(asset_unavailable)?;
	let limit = limit
		.map(|limit| limit.clamp(1, MAX_SEARCH_RESULTS as u64) as usize)
		.unwrap_or(MAX_SEARCH_RESULTS);
	let needle = query.to_lowercase();
	let mut hits = Vec::new();

	for chapter in &guide.chapters {
		if let Some(position) = chapter.text.to_lowercase().find(&needle) {
			hits.push(SearchHit {
				chapter,
				snippet: snippet(&chapter.text, position, needle.len()),
			});

			if hits.len() >= limit {
				break;
			}
		}
	}

	Ok(hits)
}

/// JSON раздела для `sxmle_guide`.
pub fn section_json(section: &Section) -> Value {
	json!({
		"id": section.chapter.id,
		"title": section.chapter.title,
		"lang": GUIDE_LANG,
		"source": section.chapter.source,
		"part": section.part,
		"parts": section.parts,
		"text": section.text,
	})
}

/// JSON оглавления для `sxmle_guide_topics`.
pub fn topic_json(chapter: &Chapter) -> Value {
	json!({
		"id": chapter.id,
		"title": chapter.title,
		"level": chapter.level,
		"parent": chapter.parent,
		"parts": chapter.parts,
		"source": chapter.source,
	})
}

/// JSON совпадения для `sxmle_guide_search`.
pub fn search_json(hit: &SearchHit) -> Value {
	json!({
		"id": hit.chapter.id,
		"title": hit.chapter.title,
		"source": hit.chapter.source,
		"snippet": hit.snippet,
	})
}

/// Режет текст на части ≤ [`PART_TEXT_BYTES`]; сумма частей равна тексту.
///
/// Граница выбирается по абзацу, затем по строке, затем по слову, иначе — по
/// границе символа. Пустые части не появляются, склеивание частей даёт исходный
/// текст без потерь.
pub fn split_parts(text: &str) -> Vec<&str> {
	if text.len() <= PART_TEXT_BYTES {
		return vec![text];
	}

	let mut parts = Vec::new();
	let mut start = 0;

	while text.len() - start > PART_TEXT_BYTES {
		let limit = char_boundary_floor(text, start + PART_TEXT_BYTES);
		let floor = char_boundary_ceil(text, start + PART_TEXT_BYTES / 2);
		let window = &text[floor.min(limit)..limit];
		let cut = if let Some(position) = window.rfind("\n\n") {
			floor.min(limit) + position + 2
		} else if let Some(position) = window.rfind('\n') {
			floor.min(limit) + position + 1
		} else if let Some(position) = window.rfind(' ') {
			floor.min(limit) + position + 1
		} else {
			limit
		};

		parts.push(&text[start..cut]);
		start = cut;
	}

	if start < text.len() {
		parts.push(&text[start..]);
	}

	parts
}

/// Ближайший меньший индекс на границе символа.
fn char_boundary_floor(text: &str, mut index: usize) -> usize {
	index = index.min(text.len());
	while index > 0 && !text.is_char_boundary(index) {
		index -= 1;
	}

	index
}

/// Ближайший больший индекс на границе символа.
fn char_boundary_ceil(text: &str, mut index: usize) -> usize {
	index = index.min(text.len());
	while index < text.len() && !text.is_char_boundary(index) {
		index += 1;
	}

	index
}

/// Сниппет вокруг совпадения: без переводов строк, с многоточиями по краям.
fn snippet(text: &str, position: usize, needle_len: usize) -> String {
	let position = char_boundary_floor(text, position);
	let start = char_boundary_floor(text, position.saturating_sub(SNIPPET_BEFORE));
	let end = char_boundary_ceil(
		text,
		position
			.saturating_add(needle_len)
			.saturating_add(SNIPPET_AFTER)
			.min(text.len()),
	);
	let fragment = text[start..end]
		.split_whitespace()
		.collect::<Vec<_>>()
		.join(" ");
	let prefix = if start > 0 { "…" } else { "" };
	let suffix = if end < text.len() { "…" } else { "" };

	format!("{prefix}{fragment}{suffix}")
}

/// Ошибка «ассет гайда не загружается».
fn asset_unavailable() -> ToolError {
	ToolError::new(
		codes::INTERNAL,
		"The built-in guide asset cannot be loaded.",
	)
	.with_hint(
		"The guide is embedded in the application; reinstall SnowRunner XML Editor and restart the app.",
	)
}

/// Ошибка «раздел не найден» с ближайшими заголовками в `valid[]`.
fn not_found(guide: &Guide, id: &str) -> ToolError {
	let needle = id.to_lowercase();
	let mut scored: Vec<(usize, &Chapter)> = guide
		.chapters
		.iter()
		.map(|chapter| {
			let by_id = distance(&needle, &chapter.id.to_lowercase());
			let by_title = distance(&needle, &chapter.title.to_lowercase());

			(by_id.min(by_title), chapter)
		})
		.collect();
	scored.sort_by(|left, right| {
		left.0
			.cmp(&right.0)
			.then_with(|| left.1.id.cmp(&right.1.id))
	});

	let mut valid: Vec<Value> = scored
		.iter()
		.filter(|(distance, _)| *distance <= 3)
		.take(VALID_TITLES)
		.map(|(_, chapter)| json!({ "id": chapter.id, "title": chapter.title }))
		.collect();

	if valid.is_empty() {
		valid = guide
			.chapters
			.iter()
			.take(VALID_TITLES)
			.map(|chapter| json!({ "id": chapter.id, "title": chapter.title }))
			.collect();
	}

	ToolError::not_found(format!("Guide topic `{id}` not found."))
		.with_hint(
			"Call `sxmle_guide_topics` to list topic ids, or `sxmle_guide_search` to find one.",
		)
		.with_valid(json!(valid))
}

/// Расстояние Левенштейна: подсказка «похожие заголовки».
fn distance(left: &str, right: &str) -> usize {
	let right: Vec<char> = right.chars().collect();
	let mut previous: Vec<usize> = (0..=right.len()).collect();

	for (row, left_char) in left.chars().enumerate() {
		let mut current = Vec::with_capacity(right.len() + 1);
		current.push(row + 1);

		for (column, right_char) in right.iter().enumerate() {
			let substitution = previous[column] + usize::from(left_char != *right_char);
			let value = (previous[column + 1] + 1)
				.min(current[column] + 1)
				.min(substitution);
			current.push(value);
		}

		previous = current;
	}

	previous[right.len()]
}

#[cfg(test)]
mod tests {
	use std::collections::HashSet;

	use super::*;

	/// Загруженный встроенный гайд.
	fn loaded() -> &'static Guide {
		guide().expect("встроенный ассет гайда загружается")
	}

	#[test]
	fn ассет_гайда_разбирается() {
		let guide = loaded();

		assert_eq!(guide.meta().lang, GUIDE_LANG);
		assert_eq!(guide.meta().source, "guide.pdf");
		assert!(
			guide.meta().chapters > 100,
			"разделов PDF: {}",
			guide.meta().chapters
		);
		assert_eq!(
			guide
				.chapters()
				.iter()
				.filter(|chapter| chapter.source == "guide")
				.count(),
			guide.meta().chapters
		);
	}

	#[test]
	fn оглавление_начинается_с_глав_api() {
		let topics = topics(None).expect("оглавление доступно");
		let ids: Vec<&str> = topics.iter().map(|chapter| chapter.id.as_str()).collect();

		assert_eq!(
			ids[..6],
			[
				"start",
				"api-addons",
				"api-wheels",
				"api-fields",
				"api-permissions",
				"api-errors",
			]
		);
		assert!(
			topics
				.iter()
				.skip(6)
				.all(|chapter| chapter.source == "guide")
		);
	}

	#[test]
	fn id_уникальны_и_тексты_непустые() {
		let guide = loaded();
		let mut ids = HashSet::new();

		for chapter in guide.chapters() {
			assert!(
				ids.insert(chapter.id.clone()),
				"повторный id: {}",
				chapter.id
			);
			assert!(
				!chapter.text.trim().is_empty(),
				"пустой текст: {}",
				chapter.id
			);
			assert!(chapter.parts >= 1, "частей меньше одной: {}", chapter.id);
			assert!(
				channel_source(chapter.source),
				"источник: {}",
				chapter.source
			);
		}
	}

	/// Источник раздела — только `app` или `guide`.
	fn channel_source(source: &str) -> bool {
		source == "app" || source == "guide"
	}

	#[test]
	fn разделы_отдаются_по_id() {
		for id in ["start", "api-fields", "8-truck", "5-1-main-principles"] {
			let section = section(id, None).unwrap_or_else(|error| panic!("{id}: {error}"));
			let json = section_json(&section);

			assert!(!section.text.trim().is_empty(), "пустой текст: {id}");
			assert_eq!(json["lang"], GUIDE_LANG);
			assert_eq!(json["part"], 1);
			assert_eq!(json["source"], section.chapter.source);
		}
	}

	#[test]
	fn часть_режет_длинный_раздел_и_сумма_равна_тексту() {
		let guide = loaded();
		let chapter = guide
			.chapters()
			.iter()
			.find(|chapter| chapter.parts > 1)
			.expect("есть раздел длиннее 16 КиБ");
		let parts = split_parts(&chapter.text);

		assert!(parts.len() > 1);
		assert_eq!(parts.len(), chapter.parts);
		assert_eq!(parts.concat(), chapter.text);

		for (index, part) in parts.iter().enumerate() {
			assert!(
				part.len() <= PART_TEXT_BYTES,
				"часть {} больше лимита",
				index + 1
			);
		}

		let second = section(&chapter.id, Some(2)).expect("вторая часть доступна");
		assert_eq!(second.part, 2);
		assert_eq!(second.parts, chapter.parts);
		assert_eq!(second.text, parts[1]);
	}

	#[test]
	fn неизвестный_id_даёт_notfound_с_valid() {
		let error = section("no-such-topic", None).expect_err("неизвестный id");

		assert_eq!(error.code, codes::NOT_FOUND);
		let valid = error
			.valid
			.as_ref()
			.expect("valid есть")
			.as_array()
			.expect("valid — массив");
		assert!(!valid.is_empty() && valid.len() <= VALID_TITLES);
		assert!(
			valid
				.iter()
				.all(|item| item.get("id").is_some() && item.get("title").is_some())
		);
		assert!(error.hint.is_some());
	}

	#[test]
	fn часть_вне_диапазона_даёт_invalidargument() {
		let guide = loaded();
		let chapter = guide
			.chapters()
			.iter()
			.find(|chapter| chapter.parts > 1)
			.expect("есть раздел с частями");
		let error =
			section(&chapter.id, Some(chapter.parts as u64 + 1)).expect_err("часть вне диапазона");

		assert_eq!(error.code, codes::INVALID_ARGUMENT);
		assert_eq!(
			error.valid.as_ref().and_then(Value::as_array).map(Vec::len),
			Some(chapter.parts)
		);

		let zero = section(&chapter.id, Some(0)).expect_err("часть 0");
		assert_eq!(zero.code, codes::INVALID_ARGUMENT);
	}

	#[test]
	fn поиск_находит_слово() {
		let hits = search("момент", None).expect("поиск работает");

		assert!(
			hits.iter().any(|hit| hit.chapter.id == "api-fields"),
			"«момент» находится в api-fields"
		);
		assert!(hits.iter().all(|hit| !hit.snippet.is_empty()));

		let winch = search("winch", Some(2)).expect("поиск winch");
		assert!(!winch.is_empty() && winch.len() <= 2);
		assert!(search("winch", Some(100)).expect("лимит").len() <= MAX_SEARCH_RESULTS);
		assert_eq!(
			search("   ", None).expect_err("пустой запрос").code,
			codes::INVALID_ARGUMENT
		);
	}

	#[test]
	fn api_fields_содержит_глоссарий() {
		let section = section("api-fields", None).expect("api-fields есть");

		for word in ["Torque", "момент", "Mass", "масса", "Drehmoment", "Masse"] {
			assert!(section.text.contains(word), "в api-fields нет слова {word}");
		}
	}

	#[test]
	fn бюджеты_глав_api() {
		for chapter in guide_app::chapters() {
			let limit = if chapter.id == "start" {
				6 * 1024
			} else {
				8 * 1024
			};

			assert!(
				chapter.text.len() <= limit,
				"{}: {} байт > {}",
				chapter.id,
				chapter.text.len(),
				limit
			);
			assert!(!chapter.text.trim().is_empty());
		}
	}

	#[test]
	fn ответы_по_разделу_не_больше_16_кибиба() {
		let guide = loaded();

		for chapter in guide.chapters() {
			for part in 1..=chapter.parts as u64 {
				let section = section(
					&chapter.id,
					if chapter.parts > 1 { Some(part) } else { None },
				)
				.unwrap_or_else(|error| panic!("{}: {error}", chapter.id));
				let json = serde_json::to_string(&section_json(&section)).expect("сериализация");

				assert!(
					json.len() <= PART_BYTES,
					"{}: ответ {} байт > {}",
					chapter.id,
					json.len(),
					PART_BYTES
				);
			}
		}

		let hits = search("addon", None).expect("поиск addon");
		let json = serde_json::to_string(&Value::Array(hits.iter().map(search_json).collect()))
			.expect("сериализация поиска");

		assert!(json.len() <= PART_BYTES, "ответ поиска {} байт", json.len());
	}

	#[test]
	fn оглавление_содержит_все_разделы_и_фильтруется() {
		let guide = loaded();
		let all = topics(None).expect("полное оглавление");

		assert_eq!(all.len(), guide.chapters().len());

		let wheels = topics(Some("wheel")).expect("фильтр оглавления");
		assert!(!wheels.is_empty());
		assert!(wheels.iter().all(|chapter| {
			let text = format!("{} {}", chapter.title, chapter.id).to_lowercase();

			text.contains("wheel")
		}));

		// Оглавление — список на 251 запись: бюджеты 16 КиБ относятся к ответу по
		// разделу (§4.16), здесь ограничен общий размер списка (≈34 КБ).
		let json = serde_json::to_string(&Value::Array(
			all.iter().map(|chapter| topic_json(chapter)).collect(),
		))
		.expect("сериализация оглавления");
		assert!(json.len() <= 40 * 1024, "оглавление {} байт", json.len());
	}
}
