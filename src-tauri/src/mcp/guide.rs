//! Официальный гайд: загрузка `assets/guide.json.gz`, оглавление, разделы, поиск.
//!
//! Ассет собирается одноразовым `scripts/guide-extract.mjs` из `guide.pdf`
//! (план 14, §4.16) и встроен в бинарник сжатым JSON: чтения с диска нет,
//! распаковка — один раз при первом обращении. Главы API программы (`start`,
//! `api-*`) живут строками в [`super::guide_app`] и идут первыми, поэтому
//! повторное извлечение PDF не затирает рецепты.
//!
//! Выдача рассчитана на агента, а не на чтение человеком:
//! * оглавление по умолчанию — только главы API и верхние разделы PDF, с
//!   однострочным `summary` и числом подтем; `parent` открывает следующий уровень;
//! * поиск ранжируется по id, заголовку, summary и тексту, а не идёт по порядку глав;
//! * ответ по разделу несёт summary, подтемы и части, но остаётся ≤ 16 КиБ.
//!
//! Длинный текст режется на части по границам абзацев, сумма частей равна
//! исходному тексту.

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

/// Предел текста части: запас на JSON-обёртку ответа (`id`, `title`, `summary`,
/// `children`, `parts`, …) и экранирование кавычек в XML-примерах.
const PART_TEXT_BYTES: usize = 12 * 1024;

/// Больше совпадений, чем это, `sxmle_guide_search` не отдаёт (план 14, §4.16).
pub const MAX_SEARCH_RESULTS: usize = 10;

/// Сколько символов текста попадает в сниппет до и после совпадения.
const SNIPPET_BEFORE: usize = 80;
const SNIPPET_AFTER: usize = 120;

/// Сколько подтем отдаётся в ответе `sxmle_guide`; полный список — через
/// `sxmle_guide_topics {parent}`.
const MAX_CHILDREN: usize = 12;

/// Предел однострочного summary.
const SUMMARY_CHARS: usize = 160;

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

/// Прямая подтема раздела: id и заголовок.
#[derive(Debug, Clone)]
pub struct ChildTopic {
	/// id подтемы.
	pub id: String,

	/// Заголовок подтемы.
	pub title: String,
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

	/// Текст раздела.
	pub text: String,

	/// Число частей.
	pub parts: usize,

	/// Одна строка: что внутри и когда открывать.
	pub summary: String,

	/// Прямые подтемы в порядке документа.
	pub children: Vec<ChildTopic>,
}

impl Chapter {
	/// Раздел с посчитанным числом частей и однострочным описанием.
	fn new(
		id: String,
		title: String,
		level: u8,
		parent: Option<String>,
		source: &'static str,
		summary: String,
		text: String,
	) -> Self {
		let parts = split_parts(&text).len();

		Self {
			id,
			title,
			level,
			parent,
			source,
			text,
			parts,
			summary,
			children: Vec::new(),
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

	/// Оценка релевантности: выше — лучше.
	pub score: usize,

	/// Поле, по которому совпало лучше всего: `id`, `title`, `summary` или `text`.
	pub matched: &'static str,

	/// Короткий фрагмент: summary или текст вокруг совпадения.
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

	/// Оглавление: верхний уровень, подтемы, все разделы или совпадения запроса.
	///
	/// * `query` ищет по id, заголовку и summary на всех уровнях; вместе с
	///   `parent` — только среди прямых подтем;
	/// * `parent` отдаёт прямые подтемы раздела;
	/// * `all` — плоский список всех разделов;
	/// * без аргументов — главы API и верхние разделы PDF, то есть маршрут,
	///   с которого начинает агент.
	pub fn topics(
		&self,
		query: Option<&str>,
		parent: Option<&str>,
		all: bool,
	) -> Result<Vec<&Chapter>, ToolError> {
		let parent = parent
			.map(str::trim)
			.filter(|parent| !parent.is_empty())
			.map(|parent| self.find(parent))
			.transpose()?;
		let query = query.map(str::trim).filter(|query| !query.is_empty());

		if let Some(query) = query {
			let words = query_words(query);
			let phrase = query.to_ascii_lowercase();
			let mut matched: Vec<(&Chapter, usize)> = self
				.chapters
				.iter()
				.filter(|chapter| match parent {
					Some(parent) => chapter.parent.as_deref() == Some(parent.id.as_str()),
					None => true,
				})
				.filter_map(|chapter| {
					topic_score(chapter, &words, &phrase).map(|score| (chapter, score))
				})
				.collect();

			matched.sort_by(|(left, left_score), (right, right_score)| {
				right_score
					.cmp(left_score)
					.then_with(|| source_rank(left).cmp(&source_rank(right)))
			});

			return Ok(matched.into_iter().map(|(chapter, _)| chapter).collect());
		}

		if let Some(parent) = parent {
			return Ok(self
				.chapters
				.iter()
				.filter(|chapter| chapter.parent.as_deref() == Some(parent.id.as_str()))
				.collect());
		}

		if all {
			return Ok(self.chapters.iter().collect());
		}

		Ok(self
			.chapters
			.iter()
			.filter(|chapter| chapter.source == "app" || chapter.level == 0)
			.collect())
	}

	/// Раздел по id.
	pub fn find(&self, id: &str) -> Result<&Chapter, ToolError> {
		self.index
			.get(id)
			.and_then(|&index| self.chapters.get(index))
			.ok_or_else(|| not_found(self, id))
	}

	/// Прямые подтемы раздела.
	pub fn children(&self, id: &str) -> Vec<&Chapter> {
		self.chapters
			.iter()
			.filter(|chapter| chapter.parent.as_deref() == Some(id))
			.collect()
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
			chapter.summary.to_owned(),
			chapter.text.to_owned(),
		));
	}

	for chapter in asset.chapters {
		if chapter.text.trim().is_empty() {
			return None;
		}

		let summary = pdf_summary(&chapter.id, &chapter.text);

		chapters.push(Chapter::new(
			chapter.id,
			chapter.title,
			chapter.level,
			chapter.parent,
			"guide",
			summary,
			chapter.text,
		));
	}

	let mut index = HashMap::with_capacity(chapters.len());
	for (position, chapter) in chapters.iter().enumerate() {
		if index.insert(chapter.id.clone(), position).is_some() {
			return None;
		}
	}

	// Подтемы считаются один раз: родитель обязан существовать, иначе ассет битый.
	let mut children: Vec<Vec<ChildTopic>> = vec![Vec::new(); chapters.len()];
	for chapter in &chapters {
		let Some(parent) = &chapter.parent else {
			continue;
		};
		let owner = *index.get(parent)?;
		children[owner].push(ChildTopic {
			id: chapter.id.clone(),
			title: chapter.title.clone(),
		});
	}
	for (position, list) in children.into_iter().enumerate() {
		chapters[position].children = list;
	}

	Some(Guide {
		meta: asset.meta,
		chapters,
		index,
	})
}

/// Оглавление (главы API первыми, затем PDF).
pub fn topics(
	query: Option<&str>,
	parent: Option<&str>,
	all: bool,
) -> Result<Vec<&'static Chapter>, ToolError> {
	guide()
		.ok_or_else(asset_unavailable)?
		.topics(query, parent, all)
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
///
/// Совпадение засчитывается, только если найдены все слова запроса; результат
/// сортируется по релевантности (id → заголовок → summary → текст), а не по
/// порядку глав. Так `FuelHide` находит раздел тега, а не первое упоминание.
pub fn search(query: &str, limit: Option<u64>) -> Result<Vec<SearchHit>, ToolError> {
	let query = query.trim();
	if query.is_empty() {
		return Err(
			ToolError::invalid_argument("Argument `query` must not be empty.")
				.with_hint("Pass a word or phrase, for example \"torque\" or \"FuelHide\"."),
		);
	}

	let guide = guide().ok_or_else(asset_unavailable)?;
	let limit = limit
		.map(|limit| limit.clamp(1, MAX_SEARCH_RESULTS as u64) as usize)
		.unwrap_or(MAX_SEARCH_RESULTS);
	let words = query_words(query);
	let phrase = query.to_ascii_lowercase();
	let mut hits = Vec::new();

	for chapter in &guide.chapters {
		let Some((score, matched)) = search_score(chapter, &words, &phrase) else {
			continue;
		};
		let snippet = if matched == "text" {
			text_snippet(chapter, &words, &phrase)
		} else {
			chapter.summary.clone()
		};

		hits.push(SearchHit {
			chapter,
			score,
			matched,
			snippet,
		});
	}

	hits.sort_by(|left, right| {
		right
			.score
			.cmp(&left.score)
			.then_with(|| source_rank(left.chapter).cmp(&source_rank(right.chapter)))
	});
	hits.truncate(limit);

	Ok(hits)
}

/// JSON раздела для `sxmle_guide`.
pub fn section_json(section: &Section) -> Value {
	let chapter = section.chapter;
	let children: Vec<Value> = chapter
		.children
		.iter()
		.take(MAX_CHILDREN)
		.map(|child| json!({ "id": child.id, "title": child.title }))
		.collect();

	json!({
		"id": chapter.id,
		"title": chapter.title,
		"lang": GUIDE_LANG,
		"source": chapter.source,
		"level": chapter.level,
		"parent": chapter.parent,
		"part": section.part,
		"parts": section.parts,
		"summary": chapter.summary,
		"childCount": chapter.children.len(),
		"children": children,
		"text": section.text,
	})
}

/// JSON оглавления для `sxmle_guide_topics`.
///
/// `with_summary` выключается для `all:true`: плоский список на 251 запись с
/// описаниями раздувается вдвое, а нужен только для обзора id.
pub fn topic_json(chapter: &Chapter, with_summary: bool) -> Value {
	let mut value = json!({
		"id": chapter.id,
		"title": chapter.title,
		"source": chapter.source,
		"level": chapter.level,
		"parent": chapter.parent,
		"parts": chapter.parts,
		"childCount": chapter.children.len(),
	});

	if with_summary && let Value::Object(object) = &mut value {
		object.insert("summary".to_owned(), json!(chapter.summary));
	}

	value
}

/// JSON совпадения для `sxmle_guide_search`.
pub fn search_json(hit: &SearchHit) -> Value {
	json!({
		"id": hit.chapter.id,
		"title": hit.chapter.title,
		"source": hit.chapter.source,
		"level": hit.chapter.level,
		"parent": hit.chapter.parent,
		"score": hit.score,
		"matchedBy": hit.matched,
		"snippet": hit.snippet,
	})
}

/// Оценка раздела для `sxmle_guide_topics` (без текста: оглавление не читает его).
fn topic_score(chapter: &Chapter, words: &[String], phrase: &str) -> Option<usize> {
	let id = chapter.id.to_ascii_lowercase();
	let title = chapter.title.to_ascii_lowercase();
	let summary = chapter.summary.to_ascii_lowercase();
	let mut score = 0;

	for word in words {
		let mut found = false;

		if id.contains(word) {
			score += 8;
			found = true;
		}
		if title.contains(word) {
			score += 6;
			found = true;
		}
		if summary.contains(word) {
			score += 2;
			found = true;
		}
		if !found {
			return None;
		}
	}

	if words.len() > 1 {
		if id.contains(phrase) {
			score += 12;
		} else if title.contains(phrase) {
			score += 10;
		} else if summary.contains(phrase) {
			score += 4;
		}
	}

	Some(score)
}

/// Оценка раздела для поиска: id, заголовок, summary и текст.
fn search_score(
	chapter: &Chapter,
	words: &[String],
	phrase: &str,
) -> Option<(usize, &'static str)> {
	let id = chapter.id.to_ascii_lowercase();
	let title = chapter.title.to_ascii_lowercase();
	let summary = chapter.summary.to_ascii_lowercase();
	let text = chapter.text.to_ascii_lowercase();
	let mut score = 0;
	let mut matched = 0_u8;

	for word in words {
		let mut found = false;

		if id.contains(word) {
			score += 40;
			matched = matched.max(4);
			found = true;
		}
		if title.contains(word) {
			score += 32;
			matched = matched.max(3);
			found = true;
		}
		if summary.contains(word) {
			score += 12;
			matched = matched.max(2);
			found = true;
		}

		let count = text.matches(word).count();
		if count > 0 {
			score += 6 + (count.min(4) - 1) * 2;
			matched = matched.max(1);
			found = true;
		}

		if !found {
			return None;
		}
	}

	if words.len() > 1 {
		if id.contains(phrase) {
			score += 60;
			matched = matched.max(4);
		} else if title.contains(phrase) {
			score += 50;
			matched = matched.max(3);
		} else if summary.contains(phrase) {
			score += 20;
			matched = matched.max(2);
		} else if text.contains(phrase) {
			score += 15;
			matched = matched.max(1);
		}
	}

	Some((
		score,
		match matched {
			4 => "id",
			3 => "title",
			2 => "summary",
			_ => "text",
		},
	))
}

/// Сниппет лучшего текстового совпадения.
fn text_snippet(chapter: &Chapter, words: &[String], phrase: &str) -> String {
	let text = &chapter.text;
	let lower = text.to_ascii_lowercase();
	let (position, length) = match lower.find(phrase) {
		Some(position) => (position, phrase.len()),
		None => match words
			.iter()
			.filter_map(|word| {
				lower
					.find(word.as_str())
					.map(|position| (position, word.len()))
			})
			.min_by_key(|(position, _)| *position)
		{
			Some(found) => found,
			None => return chapter.summary.clone(),
		},
	};

	snippet(text, position, length)
}

/// Слова запроса без повторов, в нижнем регистре.
fn query_words(query: &str) -> Vec<String> {
	let mut words: Vec<String> = query
		.to_ascii_lowercase()
		.split_whitespace()
		.map(str::to_owned)
		.collect();
	words.sort();
	words.dedup();

	words
}

/// Главы API идут раньше PDF при равной оценке: это наши рецепты.
fn source_rank(chapter: &Chapter) -> u8 {
	if chapter.source == "app" { 0 } else { 1 }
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

/// Однострочное описание раздела: ручное для верхних глав PDF, иначе первое
/// предложение текста, а для разделов без прозы — список XML-тегов.
fn pdf_summary(id: &str, text: &str) -> String {
	if let Some((_, summary)) = PDF_SUMMARIES.iter().find(|(topic, _)| *topic == id) {
		return (*summary).to_owned();
	}

	let sentence = first_sentence(text);
	if !sentence.is_empty() {
		return sentence;
	}

	tag_summary(text).unwrap_or_else(|| "No own text; see subtopics.".to_owned())
}

/// «Tags: <TruckData>, <Wheels>, …» для разделов, где нет прозы, только скелет XML.
fn tag_summary(text: &str) -> Option<String> {
	let mut tags: Vec<&str> = Vec::new();
	let mut rest = text;

	while let Some(start) = rest.find('<') {
		let after = &rest[start + 1..];
		let Some(end) =
			after.find(|symbol: char| symbol.is_whitespace() || symbol == '>' || symbol == '/')
		else {
			break;
		};
		let tag = &after[..end];
		if !tag.is_empty()
			&& tag
				.chars()
				.all(|symbol| symbol.is_ascii_alphanumeric() || symbol == '_')
			&& !tags.contains(&tag)
		{
			tags.push(tag);
			if tags.len() == 6 {
				break;
			}
		}
		rest = &after[end..];
	}

	if tags.is_empty() {
		return None;
	}

	let mut summary = format!("Tags: {}.", tags.join(", "));
	if summary.chars().count() > SUMMARY_CHARS {
		summary = summary.chars().take(SUMMARY_CHARS - 1).collect::<String>();
		summary.push('…');
	}

	Some(summary)
}

/// Ручные summary верхних разделов PDF: агент выбирает главу по ним, поэтому
/// они называют содержимое, а не повторяют заголовок.
const PDF_SUMMARIES: &[(&str, &str)] = &[
	(
		"revision-history",
		"Changes in each guide version; check when a game update breaks a mod.",
	),
	(
		"1-organization-of-files",
		"File layout per entity and the four log files used to debug a broken mod.",
	),
	(
		"2-fbx-file-structure",
		"3D asset rules: axes, meshes, textures, bones. For new models, not XML-only edits.",
	),
	(
		"3-xml-description-of-a-truck",
		"Which XML file describes what: mesh, truck class, suspension, engine, gearbox.",
	),
	(
		"4-description-of-wheels",
		"Wheel as one entity (12) or as a set of tires and rims (13); file layout.",
	),
	(
		"5-xml-structure",
		"XML syntax and inheritance: templates, _parent, addon classes. Read before structural edits.",
	),
	(
		"6-tags-and-their-parameters",
		"Index of the tag reference in chapters 7-20; mandatory attributes are marked *.",
	),
	(
		"7-combinexmesh",
		"<CombineXMesh> mesh root; <Material> and <MaterialOverrides>.",
	),
	(
		"8-truck",
		"<Truck> class and all sections: physics, wheels, sockets, lights, addons, GameData.",
	),
	(
		"9-suspensionsetvariants",
		"<SuspensionSetVariants> suspension file; <SuspensionSet> entries.",
	),
	(
		"10-enginevariants",
		"<EngineVariants> engine file; <Engine> attributes such as Torque and fuel.",
	),
	(
		"11-gearboxvariants",
		"<GearboxVariants> gearbox file; <Gearbox> entries.",
	),
	(
		"12-truckwheel",
		"<TruckWheel> single-entity wheel: Mass, Radius, Width, friction, softness.",
	),
	(
		"13-truckwheels",
		"<TruckWheels> wheel set: tires, rims, radius and damage capacity.",
	),
	(
		"14-truckaddon",
		"<TruckAddon> addon root: FuelHide, RepairHide, Snorkel, Rotator, PoweredConstraints.",
	),
	(
		"15-color-customization",
		"Skins and color presets: <CustomizationPreset>, <TruckSet>, color maps.",
	),
	(
		"16-modding-of-dlc-trucks",
		"DLC truck as a base: OriginalTruck attribute and DLC usage policy.",
	),
	(
		"17-addons-selected-info",
		"Addon specifics: FastMode and controls for controlled constraints.",
	),
	(
		"18-farming-trailers",
		"Farming trailers: cultivator, harvester, planter, constraint activation.",
	),
	(
		"19-water-as-cargo",
		"Water as cargo: WaterCapacity, LimitedFluid, tank and water mass.",
	),
	(
		"20-powered-constraints",
		"Powered constraints overview and mapping to action buttons.",
	),
];

/// Первое предложение текста, без маркеров списка и ведущей нумерации.
///
/// Пустая строка — в тексте нет прозы (например, только скелет XML): вызывающий
/// заменяет её списком тегов.
fn first_sentence(text: &str) -> String {
	let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
	let flat = strip_leading_markup(&flat);
	let end = sentence_end(flat);
	let mut summary = flat[..end].trim().to_owned();

	if summary.is_empty() {
		return summary;
	}
	if summary.chars().count() > SUMMARY_CHARS {
		summary = summary.chars().take(SUMMARY_CHARS - 1).collect::<String>();
		summary.push('…');
	}

	summary
}

/// Убирает ведущие маркеры списка, нумерацию и одиночный XML-тег.
fn strip_leading_markup(text: &str) -> &str {
	let mut rest = text.trim_start();

	loop {
		let trimmed = rest.trim_start();
		if let Some(after) = trimmed
			.strip_prefix('•')
			.or_else(|| trimmed.strip_prefix('*'))
		{
			rest = after.trim_start();
		} else if let Some(after) = trimmed.strip_prefix("o ") {
			rest = after;
		} else if trimmed.starts_with('<') {
			match trimmed.find('>') {
				Some(end) => rest = trimmed[end + 1..].trim_start(),
				None => return trimmed,
			}
		} else {
			let end = trimmed
				.bytes()
				.take_while(|byte| byte.is_ascii_digit() || *byte == b'.')
				.count();
			if end == 0 {
				return trimmed;
			}
			let after = &trimmed[end..];
			if !after.chars().next().is_some_and(char::is_whitespace) {
				return trimmed;
			}
			rest = after.trim_start();
		}

		if rest.is_empty() {
			return rest;
		}
	}
}

/// Индекс конца первого предложения: точка с пробелом или концом строки.
fn sentence_end(text: &str) -> usize {
	let bytes = text.as_bytes();

	for (index, byte) in bytes.iter().enumerate() {
		if *byte == b'.' {
			match bytes.get(index + 1) {
				None | Some(b' ') | Some(b'\n') => return index + 1,
				_ => {}
			}
		}
		if *byte == b'\n' {
			return index;
		}
	}

	text.len()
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

	/// id верхних разделов PDF в порядке документа.
	fn top_level_ids() -> Vec<&'static str> {
		loaded()
			.chapters()
			.iter()
			.filter(|chapter| chapter.source == "guide" && chapter.level == 0)
			.map(|chapter| chapter.id.as_str())
			.collect()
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
	fn оглавление_начинается_с_глав_api_и_верхних_глав_pdf() {
		let topics = topics(None, None, false).expect("оглавление доступно");
		let ids: Vec<&str> = topics.iter().map(|chapter| chapter.id.as_str()).collect();

		assert_eq!(
			ids[..7],
			[
				"start",
				"api-actions",
				"api-addons",
				"api-wheels",
				"api-fields",
				"api-permissions",
				"api-errors",
			]
		);
		assert!(
			topics[..7]
				.iter()
				.all(|chapter| chapter.source == "app" && chapter.level == 0)
		);
		assert!(
			topics
				.iter()
				.skip(7)
				.all(|chapter| chapter.source == "guide" && chapter.level == 0)
		);
		assert_eq!(topics.len(), 7 + top_level_ids().len());
	}

	#[test]
	fn id_уникальны_тексты_и_сводки_непустые() {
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
			assert!(
				!chapter.summary.trim().is_empty(),
				"пустая сводка: {}",
				chapter.id
			);
			assert!(
				chapter.summary.chars().count() <= 200,
				"длинная сводка: {}",
				chapter.id
			);
			assert!(chapter.parts >= 1, "частей меньше одной: {}", chapter.id);
			assert!(
				chapter.source == "app" || chapter.source == "guide",
				"источник: {}",
				chapter.source
			);
		}
	}

	#[test]
	fn родитель_каждой_подтемы_существует_и_число_подтем_сходится() {
		let guide = loaded();

		for chapter in guide.chapters() {
			if let Some(parent) = &chapter.parent {
				assert!(
					guide.find(parent).is_ok(),
					"{}: родитель {parent} не найден",
					chapter.id
				);
			}

			let children = guide.children(&chapter.id);
			assert_eq!(
				children.len(),
				chapter.children.len(),
				"{}: подтемы расходятся",
				chapter.id
			);
		}
	}

	#[test]
	fn разделы_отдаются_по_id_с_сводкой_и_подтемами() {
		for id in ["start", "api-fields", "8-truck", "5-1-main-principles"] {
			let section = section(id, None).unwrap_or_else(|error| panic!("{id}: {error}"));
			let json = section_json(&section);

			assert!(!section.text.trim().is_empty(), "пустой текст: {id}");
			assert_eq!(json["lang"], GUIDE_LANG);
			assert_eq!(json["part"], 1);
			assert_eq!(json["source"], section.chapter.source);
			assert_eq!(json["summary"], section.chapter.summary);
			assert_eq!(
				json["childCount"].as_u64(),
				Some(section.chapter.children.len() as u64)
			);
		}

		let truck = section_json(&section("8-truck", None).expect("8-truck"));
		assert_eq!(truck["children"].as_array().map(Vec::len), Some(11));
		assert_eq!(truck["children"][0]["id"], "8-1-truckdata");
	}

	#[test]
	fn часть_режет_длинный_раздел_и_сумма_равна_тексту() {
		let guide = loaded();
		let chapter = guide
			.chapters()
			.iter()
			.find(|chapter| chapter.parts > 1)
			.expect("есть раздел длиннее 12 КиБ");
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
	fn поиск_находит_слово_и_соблюдает_лимит() {
		let hits = search("момент", None).expect("поиск работает");

		assert!(
			hits.iter().any(|hit| hit.chapter.id == "api-fields"),
			"«момент» находится в api-fields"
		);
		assert!(hits.iter().all(|hit| !hit.snippet.is_empty()));
		assert!(hits.iter().all(|hit| hit.score > 0));

		let winch = search("winch", Some(2)).expect("поиск winch");
		assert!(!winch.is_empty() && winch.len() <= 2);
		assert!(search("winch", Some(100)).expect("лимит").len() <= MAX_SEARCH_RESULTS);
		assert_eq!(
			search("   ", None).expect_err("пустой запрос").code,
			codes::INVALID_ARGUMENT
		);
	}

	#[test]
	fn поиск_ранжирует_заголовок_выше_упоминания() {
		let hits = search("FuelHide", None).expect("поиск FuelHide");

		assert!(!hits.is_empty());
		assert_eq!(
			hits[0].chapter.id, "14-3-fuelhide",
			"раздел тега должен быть первым"
		);
		assert!(
			hits[0].matched == "title" || hits[0].matched == "id",
			"совпадение по заголовку: {}",
			hits[0].matched
		);
	}

	#[test]
	fn поиск_ищет_по_заголовку_даже_без_слова_в_тексте() {
		let hits = search("EngineVariants", None).expect("поиск EngineVariants");
		let hit = hits
			.iter()
			.find(|hit| hit.chapter.id == "10-enginevariants")
			.expect("глава <EngineVariants> найдена");
		let words = query_words("EngineVariants");

		assert_eq!(words.len(), 1);
		assert!(!hit.chapter.text.to_ascii_lowercase().contains(&words[0]));
		assert!(hit.matched == "title" || hit.matched == "id");
		assert!(hit.snippet.to_ascii_lowercase().contains("engine"));
	}

	#[test]
	fn поиск_требует_все_слова_запроса() {
		let hits = search("limited fluid", None).expect("поиск фразы");

		assert!(!hits.is_empty());
		for hit in &hits {
			let haystack = format!(
				"{} {} {} {}",
				hit.chapter.id, hit.chapter.title, hit.chapter.summary, hit.chapter.text
			)
			.to_ascii_lowercase();

			assert!(haystack.contains("limited") && haystack.contains("fluid"));
		}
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
			assert!(
				!chapter.summary.trim().is_empty(),
				"{}: пустая сводка",
				chapter.id
			);
			assert!(
				chapter.summary.chars().count() <= SUMMARY_CHARS,
				"{}: длинная сводка",
				chapter.id
			);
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
	fn оглавление_по_умолчанию_компактное_и_с_сводками() {
		let all = topics(None, None, false).expect("оглавление");
		let json = serde_json::to_string(&Value::Array(
			all.iter()
				.map(|chapter| topic_json(chapter, true))
				.collect(),
		))
		.expect("сериализация");

		assert!(
			json.len() <= 8 * 1024,
			"оглавление по умолчанию {} байт",
			json.len()
		);
		assert!(all.iter().all(|chapter| !chapter.summary.is_empty()));
		assert!(
			all.iter()
				.all(|chapter| json_has_summary(&topic_json(chapter, true)))
		);
	}

	/// Есть ли в JSON раздела `summary`.
	fn json_has_summary(value: &Value) -> bool {
		value
			.get("summary")
			.and_then(Value::as_str)
			.is_some_and(|summary| !summary.is_empty())
	}

	#[test]
	fn подтемы_открываются_по_parent() {
		let children = topics(None, Some("8-truck"), false).expect("подтемы 8-truck");

		assert_eq!(children.len(), 11);
		assert_eq!(children[0].id, "8-1-truckdata");
		assert!(
			children
				.iter()
				.all(|chapter| chapter.parent.as_deref() == Some("8-truck"))
		);

		let error = topics(None, Some("no-such-parent"), false).expect_err("неизвестный родитель");
		assert_eq!(error.code, codes::NOT_FOUND);
	}

	#[test]
	fn все_разделы_отдаются_по_all_и_фильтруются_запросом() {
		let guide = loaded();
		let all = topics(None, None, true).expect("полное оглавление");

		assert_eq!(all.len(), guide.chapters().len());

		let wheels = topics(Some("wheel"), None, false).expect("фильтр оглавления");
		assert!(!wheels.is_empty());
		assert_eq!(wheels[0].id, "api-wheels", "глава API колёс первая");
		assert!(wheels.iter().all(|chapter| {
			let text =
				format!("{} {} {}", chapter.title, chapter.id, chapter.summary).to_lowercase();

			text.contains("wheel")
		}));

		let tires =
			topics(Some("tire"), Some("13-truckwheels"), false).expect("поиск внутри подтем");
		assert!(!tires.is_empty());
		assert!(
			tires
				.iter()
				.all(|chapter| chapter.parent.as_deref() == Some("13-truckwheels"))
		);

		// Оглавление — список на 251 запись без сводок: ограничен общий размер.
		let json = serde_json::to_string(&Value::Array(
			all.iter()
				.map(|chapter| topic_json(chapter, false))
				.collect(),
		))
		.expect("сериализация оглавления");
		assert!(json.len() <= 40 * 1024, "оглавление {} байт", json.len());
	}

	#[test]
	fn ручные_сводки_покрывают_ровно_верхние_главы_pdf() {
		let top = top_level_ids();
		let mut expected: HashSet<&str> = top.iter().copied().collect();
		let mut seen = HashSet::new();

		for (id, summary) in PDF_SUMMARIES {
			assert!(seen.insert(*id), "повторная ручная сводка: {id}");
			assert!(expected.remove(id), "сводка для не-верхней главы: {id}");
			assert!(!summary.trim().is_empty());
			assert!(summary.chars().count() <= SUMMARY_CHARS);
		}

		assert!(expected.is_empty(), "нет сводок: {expected:?}");
	}

	#[test]
	fn сводка_чистого_xml_перечисляет_теги() {
		let guide = loaded();

		for id in ["5-2-1-minimum-set", "5-4-1-2-all-tags"] {
			let chapter = guide.find(id).expect("раздел");

			assert!(!chapter.summary.is_empty(), "{id}: пустая сводка");
			assert!(
				chapter.summary.starts_with("Tags:"),
				"{id}: {}",
				chapter.summary
			);
		}

		let minimum = guide.find("5-2-1-minimum-set").expect("5-2-1");
		assert!(minimum.summary.contains("CombineXMesh"));
		assert!(minimum.summary.chars().count() <= SUMMARY_CHARS);
	}

	#[test]
	fn маршрут_start_ссылается_на_существующие_темы() {
		let guide = loaded();

		// id из блока «Task router» главы `start`: опечатка отправит агента в пустоту.
		for id in [
			"api-actions",
			"api-addons",
			"api-fields",
			"api-wheels",
			"api-permissions",
			"api-errors",
			"8-truck",
			"8-1-truckdata",
			"9-suspensionsetvariants",
			"10-enginevariants",
			"11-gearboxvariants",
			"4-description-of-wheels",
			"12-truckwheel",
			"13-truckwheels",
			"17-addons-selected-info",
			"20-powered-constraints",
			"14-truckaddon",
			"5-4-classes-of-the-truck-addons-tags",
			"5-xml-structure",
			"5-4-5-trailer",
			"15-color-customization",
			"16-modding-of-dlc-trucks",
			"18-farming-trailers",
			"19-water-as-cargo",
			"2-fbx-file-structure",
		] {
			assert!(guide.find(id).is_ok(), "в start нет темы {id}");
		}
	}
}
