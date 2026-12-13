//! Индекс имён и резолвер имён (план 14, §4.18).
//!
//! Индекс строится по перечислениям файлов игры и названиям из `UiDesc`
//! и используется инструментами MCP: поиск по словам пользователя и
//! разрешение имени документа в `{kind, name, mod?}`.
//!
//! Источники: траки и прицепы ([`GameFiles::vehicle_files`]), каталог аддонов,
//! файлы `engines`/`gearboxes`/`suspensions`/`winches`/`wheels`, имена модов и
//! central directory `initial.pak` (только имена записей). Содержимое
//! документов и архива индекс не читает: у файлов классов разбирается только
//! блок `UiDesc`/`UiName`, чтобы получить ключ названия.
//!
//! Нормализация: нижний регистр, `ё` → `е`, `_` и `-` → пробел, латинские и
//! кириллические гомоглифы сводятся (`а/a`, `к/k`, `м/m`, …), запрос режется
//! на слова. Кириллический запрос дополнительно транслитерируется
//! (`анк` → `ank`, `мк38` → `mk38`) и ищется в латинских именах.
//!
//! Порядок уровней поиска (§7.2): точное имя (100) → название целиком (90) →
//! все слова в имени (70) → все слова в названии (65) → транслитерация (40) →
//! запись архива (30); при равенстве — по имени.
//!
//! Резолвер (§4.18) работает в двух режимах: [`ResolveTrust::Full`] для чтения
//! (все уровни, включая транслитерацию и ближайшие имена) и
//! [`ResolveTrust::Reliable`] для записи (только точное имя, название и
//! уникальное вхождение слов).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use serde::Serialize;

use crate::documents::DocumentKind;
use crate::game::{GameDirs, GameFiles, split_mod_reference};
use crate::texts::GameTexts;
use sxmle_domain::xml::{XmlDocument, walk_paths};

/// Языки, которые загружает индекс: ключи `GameTexts` в `AppState`.
pub const LOCALES: [&str; 4] = ["EN", "RU", "DE", "CH"];

/// Сколько результатов отдаёт поиск по умолчанию.
pub const DEFAULT_LIMIT: usize = 20;

/// Предельное число строк страницы (§7.1: не больше 50).
pub const MAX_LIMIT: usize = 50;

/// Предельное смещение страницы (§7.1: до 1000).
pub const MAX_OFFSET: usize = 1000;

/// Сколько ближайших имён отдаёт `notFound`.
pub const NEAREST_LIMIT: usize = 5;

/// Сколько адресов отдаёт `ambiguous`.
pub const AMBIGUOUS_LIMIT: usize = 5;

/// Код веса: точное имя.
const SCORE_NAME: u32 = 100;

/// Код веса: название целиком.
const SCORE_TITLE: u32 = 90;

/// Код веса: все слова в имени.
const SCORE_NAME_WORDS: u32 = 70;

/// Код веса: все слова в названии.
const SCORE_TITLE_WORDS: u32 = 65;

/// Код веса: транслитерация.
const SCORE_TRANSLIT: u32 = 40;

/// Код веса: имя записи архива.
const SCORE_ENTRY: u32 = 30;

/// Вид объекта в индексе имён.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SearchKind {
	/// Трак.
	Truck,
	/// Прицеп.
	Trailer,
	/// Файл двигателей.
	Engine,
	/// Файл коробок передач.
	Gearbox,
	/// Файл наборов подвесок.
	Suspension,
	/// Файл лебёдок.
	Winch,
	/// Файл набора колёс или одиночное колесо.
	Wheel,
	/// Аддон.
	Addon,
	/// Мод.
	Mod,
	/// Запись `initial.pak`.
	Entry,
}

impl SearchKind {
	/// Все виды в порядке выдачи.
	pub const ALL: [Self; 10] = [
		Self::Truck,
		Self::Trailer,
		Self::Engine,
		Self::Gearbox,
		Self::Suspension,
		Self::Winch,
		Self::Wheel,
		Self::Addon,
		Self::Mod,
		Self::Entry,
	];

	/// Строка вида для ответа MCP (`truck`, `engine`, …).
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::Truck => "truck",
			Self::Trailer => "trailer",
			Self::Engine => "engine",
			Self::Gearbox => "gearbox",
			Self::Suspension => "suspension",
			Self::Winch => "winch",
			Self::Wheel => "wheel",
			Self::Addon => "addon",
			Self::Mod => "mod",
			Self::Entry => "entry",
		}
	}

	/// Разбирает строку вида; понимает и единственное, и множественное число.
	pub fn parse(value: &str) -> Option<Self> {
		match value.trim().to_ascii_lowercase().as_str() {
			"truck" | "trucks" => Some(Self::Truck),
			"trailer" | "trailers" => Some(Self::Trailer),
			"engine" | "engines" => Some(Self::Engine),
			"gearbox" | "gearboxes" => Some(Self::Gearbox),
			"suspension" | "suspensions" => Some(Self::Suspension),
			"winch" | "winches" => Some(Self::Winch),
			"wheel" | "wheels" => Some(Self::Wheel),
			"addon" | "addons" => Some(Self::Addon),
			"mod" | "mods" => Some(Self::Mod),
			"entry" | "entries" => Some(Self::Entry),
			_ => None,
		}
	}

	/// Вид документа редактора для открытия файла этого вида.
	pub const fn document_kind(self) -> Option<DocumentKind> {
		match self {
			Self::Truck => Some(DocumentKind::Truck),
			Self::Trailer => Some(DocumentKind::Trailer),
			Self::Engine => Some(DocumentKind::Engines),
			Self::Gearbox => Some(DocumentKind::Gearboxes),
			Self::Suspension => Some(DocumentKind::Suspensions),
			Self::Winch => Some(DocumentKind::Winches),
			Self::Wheel => Some(DocumentKind::Wheel),
			Self::Addon => Some(DocumentKind::Addon),
			Self::Mod | Self::Entry => None,
		}
	}

	/// Вид — документ редактора, а не мод или запись архива.
	pub const fn is_document(self) -> bool {
		!matches!(self, Self::Mod | Self::Entry)
	}
}

/// Что искать: документы редактора, записи архива или всё (§7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchScope {
	/// Документы: траки, прицепы, двигатели, КПП, подвески, лебёдки, колёса,
	/// аддоны и моды.
	Documents,
	/// Имена записей `initial.pak` (содержимое не читается).
	Entries,
	/// И документы, и записи архива.
	All,
}

impl SearchScope {
	/// Разбирает значение аргумента `scope`.
	pub fn parse(value: &str) -> Option<Self> {
		match value.trim().to_ascii_lowercase().as_str() {
			"documents" | "document" => Some(Self::Documents),
			"entries" | "entry" | "archive" => Some(Self::Entries),
			"all" => Some(Self::All),
			_ => None,
		}
	}

	/// Подходит ли вид под область поиска.
	const fn matches(self, kind: SearchKind) -> bool {
		match self {
			Self::Documents => !matches!(kind, SearchKind::Entry),
			Self::Entries => matches!(kind, SearchKind::Entry),
			Self::All => true,
		}
	}
}

/// Доверие к резолверу: чтение использует все уровни, запись — только надёжные.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolveTrust {
	/// Чтение: точное имя, название, слова, транслитерация.
	Full,

	/// Запись: только точное имя, название и уникальное вхождение слов.
	Reliable,
}

/// Строка индекса имён.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexEntry {
	/// Вид объекта.
	pub kind: SearchKind,

	/// Имя файла без расширения (у записи архива — имя файла в записи).
	pub stem: String,

	/// Имя записи архива, в которую файл попадает при сохранении.
	pub archive_name: String,

	/// Путь файла на диске; пусто у записи архива и у мода.
	pub path: String,

	/// Мод, из которого взят файл.
	pub mod_name: Option<String>,

	/// DLC, из которого взят файл.
	pub dlc: Option<String>,

	/// Ключ перевода названия (`UiName`), если он есть в файле.
	pub ui_name_key: Option<String>,

	/// Тип сокета установки аддона (`InstallSocket@Type`).
	pub install_type: Option<String>,

	/// Названия по языкам: `EN`/`RU`/`DE`/`CH` → текст.
	///
	/// Если перевода нет, остаётся английский текст или сам ключ.
	pub names: BTreeMap<String, String>,
}

/// Предвычисленные нормализованные строки записи индекса.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct EntryNorm {
	/// Имя файла: нормализация с гомоглифами.
	stem: String,

	/// Имя файла, транслитерированное в латиницу.
	stem_translit: String,

	/// Названия: язык → нормализация с гомоглифами.
	titles: BTreeMap<String, String>,

	/// Названия: язык → транслитерация в латиницу.
	titles_translit: BTreeMap<String, String>,

	/// Имя записи архива: нормализация с гомоглифами.
	archive: String,

	/// Имя записи архива, транслитерированное в латиницу.
	archive_translit: String,
}

impl EntryNorm {
	/// Считает нормализованные строки записи.
	fn new(entry: &IndexEntry) -> Self {
		Self {
			stem: fold_homoglyphs(&normalize(&entry.stem)),
			stem_translit: transliterate(&normalize(&entry.stem)),
			titles: entry
				.names
				.iter()
				.map(|(locale, text)| (locale.clone(), fold_homoglyphs(&normalize(text))))
				.collect(),
			titles_translit: entry
				.names
				.iter()
				.map(|(locale, text)| (locale.clone(), transliterate(&normalize(text))))
				.collect(),
			archive: fold_homoglyphs(&normalize(&entry.archive_name)),
			archive_translit: transliterate(&normalize(&entry.archive_name)),
		}
	}
}

/// Найденный документ: эхо выбора в ответе инструмента (§7.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Resolved {
	/// Имя файла без расширения.
	pub name: String,

	/// Человекочитаемое название на языке ответа.
	pub ui_name_text: Option<String>,

	/// Вид объекта.
	pub kind: SearchKind,

	/// Имя записи архива.
	pub archive_name: String,

	/// Путь файла на диске.
	pub path: String,

	/// DLC, из которого взят файл.
	pub mod_name: Option<String>,

	/// Мод, из которого взят файл.
	pub dlc: Option<String>,
}

impl Resolved {
	/// Адрес записи индекса.
	fn from_entry(entry: &IndexEntry, locale: &str) -> Self {
		Self {
			name: entry.stem.clone(),
			ui_name_text: display_name(entry, locale),
			kind: entry.kind,
			archive_name: entry.archive_name.clone(),
			path: entry.path.clone(),
			mod_name: entry.mod_name.clone(),
			dlc: entry.dlc.clone(),
		}
	}
}

/// Ошибка резолвера: имя неоднозначно или не найдено (§4.18).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveError {
	/// Имени соответствует несколько объектов; `valid` — полные адреса.
	Ambiguous {
		/// Адреса подходящих объектов (до [`AMBIGUOUS_LIMIT`]).
		valid: Vec<Resolved>,
	},

	/// Имя не найдено; `valid` — ближайшие имена.
	NotFound {
		/// Ближайшие адреса (до [`NEAREST_LIMIT`]).
		valid: Vec<Resolved>,
	},
}

/// Результат поиска.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
	/// Вид объекта.
	pub kind: SearchKind,

	/// Имя файла без расширения.
	pub name: String,

	/// Человекочитаемое название на языке ответа.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub ui_name_text: Option<String>,

	/// Имя записи архива.
	pub archive_name: String,

	/// Путь файла на диске; у записи архива и мода нет.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub path: Option<String>,

	/// Мод, из которого взят файл.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub mod_name: Option<String>,

	/// DLC, из которого взят файл.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub dlc: Option<String>,

	/// По какому уровню нашлось: `stem`, `name:ru`, `translit`, `entry`, `mod`.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub matched_by: Option<String>,

	/// Вес совпадения (§7.2).
	pub score: u32,
}

/// Страница поиска: строки, всего совпадений и признак продолжения.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchPage {
	/// Строки страницы.
	pub results: Vec<SearchHit>,

	/// Сколько всего строк подходит под запрос.
	pub total: usize,

	/// За страницей есть ещё строки.
	pub has_more: bool,
}

/// Параметры поиска: запрос, фильтры и страница.
#[derive(Debug, Clone, Copy)]
pub struct SearchRequest<'a> {
	/// Слова пользователя; пусто — первая страница документов.
	pub query: &'a str,

	/// Что искать: документы, записи архива или всё.
	pub scope: SearchScope,

	/// Виды-фильтр; пусто — все.
	pub kinds: &'a [SearchKind],

	/// Мод-фильтр, если задан.
	pub mod_name: Option<&'a str>,

	/// Язык ответа (`EN`/`RU`/`DE`/`CH`).
	pub locale: &'a str,

	/// Строк на странице.
	pub limit: usize,

	/// Строк пропустить.
	pub offset: usize,
}

impl<'a> SearchRequest<'a> {
	/// Запрос по документам с умолчаниями: язык `EN`, страница 20.
	pub const fn new(query: &'a str) -> Self {
		Self {
			query,
			scope: SearchScope::Documents,
			kinds: &[],
			mod_name: None,
			locale: "EN",
			limit: DEFAULT_LIMIT,
			offset: 0,
		}
	}

	/// Меняет область поиска.
	pub const fn in_scope(mut self, scope: SearchScope) -> Self {
		self.scope = scope;
		self
	}

	/// Ограничивает виды.
	pub const fn of_kinds(mut self, kinds: &'a [SearchKind]) -> Self {
		self.kinds = kinds;
		self
	}

	/// Ограничивает мод.
	pub const fn from_mod(mut self, mod_name: Option<&'a str>) -> Self {
		self.mod_name = mod_name;
		self
	}

	/// Задаёт язык ответа.
	pub const fn in_locale(mut self, locale: &'a str) -> Self {
		self.locale = locale;
		self
	}

	/// Задаёт страницу.
	pub const fn page(mut self, limit: usize, offset: usize) -> Self {
		self.limit = limit;
		self.offset = offset;
		self
	}
}

/// Нормализованный запрос: слова, транслитерация и признак кириллицы.
#[derive(Debug, Clone, Default)]
struct QueryNorm {
	/// Запрос после нормализации и сведения гомоглифов.
	text: String,

	/// Слова запроса.
	tokens: Vec<String>,

	/// Запрос после нормализации и транслитерации.
	translit: String,

	/// Слова транслитерированного запроса.
	translit_tokens: Vec<String>,

	/// В запросе была кириллица.
	has_cyrillic: bool,
}

impl QueryNorm {
	/// Нормализует запрос.
	fn new(query: &str) -> Self {
		let normalized = normalize(query);
		let text = fold_homoglyphs(&normalized);
		let translit = transliterate(&normalized);

		Self {
			tokens: split_tokens(&text),
			translit_tokens: split_tokens(&translit),
			text,
			translit,
			has_cyrillic: has_cyrillic(query),
		}
	}

	/// Запрос пуст: искать нечего, отдаётся первая страница.
	fn is_empty(&self) -> bool {
		self.text.is_empty()
	}
}

/// Индекс имён файлов игры и их названий.
#[derive(Debug, Default, Clone)]
pub struct NameIndex {
	/// Отпечаток источников на момент построения.
	fingerprint: String,

	/// Строки индекса.
	entries: Vec<IndexEntry>,

	/// Нормализованные строки: параллельно `entries`.
	norms: Vec<EntryNorm>,

	/// Имена записей аддонов в нижнем регистре (ветка `document.path`).
	addons: HashSet<String>,

	/// Каталоги модов по идентификатору mod.io: ссылки `<файл>/<id>`.
	mod_ids: HashMap<String, String>,
}

impl NameIndex {
	/// Строит индекс по файлам игры, переводам, модам и архиву.
	///
	/// `texts` — переводы по языкам (`EN`/`RU`/`DE`/`CH`); `mod_names` — моды
	/// из `mods.json`; `archive` — путь к `initial.pak`, из которого берутся
	/// только имена записей central directory.
	pub fn build(
		files: &GameFiles,
		texts: &BTreeMap<String, Arc<GameTexts>>,
		mod_names: &[String],
		archive: Option<&Path>,
	) -> Self {
		let mut entries = Vec::new();

		if let Ok(list) = files.vehicle_files(false) {
			for file in list {
				entries.push(vehicle_entry(SearchKind::Truck, &file, texts));
			}
		}

		if let Ok(list) = files.vehicle_files(true) {
			for file in list {
				entries.push(vehicle_entry(SearchKind::Trailer, &file, texts));
			}
		}

		for file in files.all_addon_files() {
			entries.push(addon_entry(&file, texts));
		}

		for (kind, folder) in [
			(SearchKind::Engine, "engines"),
			(SearchKind::Gearbox, "gearboxes"),
			(SearchKind::Suspension, "suspensions"),
			(SearchKind::Winch, "winches"),
			(SearchKind::Wheel, "wheels"),
		] {
			for file in files.class_files(folder) {
				entries.push(class_entry(kind, &file, files, texts));
			}
		}

		for name in mod_names {
			entries.push(IndexEntry {
				kind: SearchKind::Mod,
				stem: name.clone(),
				archive_name: String::new(),
				path: files.dirs.mods.join(name).to_string_lossy().into_owned(),
				mod_name: Some(name.clone()),
				dlc: None,
				ui_name_key: None,
				install_type: None,
				names: LOCALES
					.iter()
					.map(|locale| ((*locale).to_owned(), name.clone()))
					.collect(),
			});
		}

		if let Some(archive) = archive
			&& let Ok(list) = sxmle_storage::zip::read_entries(archive)
		{
			for meta in list {
				if meta.is_directory() {
					continue;
				}

				if let Some(entry) = archive_entry(&meta.name) {
					entries.push(entry);
				}
			}
		}

		let addons = entries
			.iter()
			.filter(|entry| entry.kind == SearchKind::Addon && !entry.archive_name.is_empty())
			.map(|entry| entry.archive_name.to_lowercase())
			.collect();
		let mod_ids = mod_names
			.iter()
			.filter_map(|name| {
				files
					.mod_id_of(name)
					.map(|id| (id.to_owned(), name.clone()))
			})
			.collect();
		let mut index = Self {
			fingerprint: source_fingerprint(&files.dirs, archive, mod_names),
			entries,
			norms: Vec::new(),
			addons,
			mod_ids,
		};

		index.rebuild_norms();

		index
	}

	/// Отпечаток источников на момент построения.
	pub fn fingerprint(&self) -> &str {
		&self.fingerprint
	}

	/// Сколько строк в индексе.
	pub fn len(&self) -> usize {
		self.entries.len()
	}

	/// Индекс пуст.
	pub fn is_empty(&self) -> bool {
		self.entries.is_empty()
	}

	/// Строки индекса.
	pub fn rows(&self) -> &[IndexEntry] {
		&self.entries
	}

	/// Имя записи аддона есть в индексе (без учёта регистра).
	pub fn has_addon(&self, archive_name: &str) -> bool {
		self.addons.contains(&archive_name.to_lowercase())
	}

	/// Ищет запись по точному имени файла без учёта регистра, `_`/`-` и мода.
	///
	/// `mod_name` предпочитается: так сокет трака находит файл своего мода.
	pub fn find_stem(
		&self,
		kind: SearchKind,
		stem: &str,
		mod_name: Option<&str>,
	) -> Option<&IndexEntry> {
		// Ссылка `<файл>/<id>` адресует файл конкретного мода: подходящий
		// документ обязан быть в нём, откат к другому моду или игре недопустим.
		if let Some((file, mod_id)) = split_mod_reference(stem) {
			let directory = self.mod_ids.get(mod_id)?;
			let wanted = fold_homoglyphs(&normalize(file));

			return self
				.entries
				.iter()
				.zip(&self.norms)
				.find(|(entry, norm)| {
					entry.kind == kind
						&& norm.stem == wanted
						&& entry.mod_name.as_deref() == Some(directory.as_str())
				})
				.map(|(entry, _)| entry);
		}

		let wanted = fold_homoglyphs(&normalize(stem));
		let mut fallback: Option<&IndexEntry> = None;

		for (entry, norm) in self.entries.iter().zip(&self.norms) {
			if entry.kind != kind || norm.stem != wanted {
				continue;
			}

			if mod_name.is_some() && entry.mod_name.as_deref() == mod_name {
				return Some(entry);
			}

			let is_primary = entry.mod_name.is_none();

			if fallback.is_none()
				|| (is_primary && fallback.is_some_and(|found| found.mod_name.is_some()))
			{
				fallback = Some(entry);
			}
		}

		fallback
	}

	/// Обновляет название одной строки без полного обхода (§4.18).
	///
	/// Нужно после сохранения документа: остальные строки индекса не меняются.
	pub fn update_ui_name(
		&mut self,
		kind: SearchKind,
		stem: &str,
		mod_name: Option<&str>,
		ui_name: Option<&str>,
		texts: &BTreeMap<String, Arc<GameTexts>>,
	) -> bool {
		let Some(index) = self.entries.iter().position(|entry| {
			entry.kind == kind && entry.stem == stem && entry.mod_name.as_deref() == mod_name
		}) else {
			return false;
		};

		self.entries[index].ui_name_key = ui_name.map(str::to_owned);
		self.entries[index].names = translated_names(texts, ui_name, mod_name);
		self.norms[index] = EntryNorm::new(&self.entries[index]);

		true
	}

	/// Поиск по словам пользователя: страница с `total` и `hasMore`.
	///
	/// `kinds` — фильтр по видам (пусто — все), `mod_name` — фильтр по моду.
	/// Пустой запрос отдаёт первую страницу документов: так агент узнаёт,
	/// сколько всего файлов и какие они бывают (§7.2).
	pub fn search(&self, request: &SearchRequest<'_>) -> SearchPage {
		let limit = request.limit.clamp(1, MAX_LIMIT);
		let offset = request.offset.min(MAX_OFFSET);
		let query = QueryNorm::new(request.query.trim());
		let mut hits: Vec<SearchHit> = Vec::new();

		for (entry, norm) in self.entries.iter().zip(&self.norms) {
			if !request.scope.matches(entry.kind) {
				continue;
			}

			if !request.kinds.is_empty() && !request.kinds.contains(&entry.kind) {
				continue;
			}

			if let Some(filter) = request.mod_name
				&& !entry
					.mod_name
					.as_deref()
					.is_some_and(|mod_name| mod_name.eq_ignore_ascii_case(filter))
			{
				continue;
			}

			let matched = if query.is_empty() {
				// Пустой запрос — все документы, записи архива не перечисляются:
				// «сколько всего» спрашивают про файлы игры, а не про десятки тысяч записей.
				if matches!(entry.kind, SearchKind::Entry) {
					continue;
				}

				Some((0, None))
			} else {
				direct_match(entry, norm, &query).or_else(|| {
					query
						.has_cyrillic
						.then(|| translit_match(entry, norm, &query))
						.flatten()
				})
			};

			let Some((score, matched_by)) = matched else {
				continue;
			};

			hits.push(SearchHit {
				kind: entry.kind,
				name: entry.stem.clone(),
				ui_name_text: display_name(entry, request.locale),
				archive_name: entry.archive_name.clone(),
				path: match entry.kind {
					SearchKind::Mod | SearchKind::Entry => None,
					_ if entry.path.is_empty() => None,
					_ => Some(entry.path.clone()),
				},
				mod_name: entry.mod_name.clone(),
				dlc: entry.dlc.clone(),
				matched_by,
				score,
			});
		}

		hits.sort_by(|left, right| {
			right
				.score
				.cmp(&left.score)
				.then_with(|| left.name.cmp(&right.name))
				.then_with(|| left.kind.as_str().cmp(right.kind.as_str()))
				.then_with(|| left.mod_name.cmp(&right.mod_name))
		});

		let total = hits.len();
		let results: Vec<SearchHit> = hits.into_iter().skip(offset).take(limit).collect();

		SearchPage {
			has_more: offset + results.len() < total,
			results,
			total,
		}
	}

	/// Разрешает имя в документ по уровням §4.18.
	///
	/// В чтении ([`ResolveTrust::Full`]) используются все уровни, включая
	/// транслитерацию и ближайшие имена; в записи
	/// ([`ResolveTrust::Reliable`]) — только надёжные, без угадывания.
	pub fn resolve(
		&self,
		query: &str,
		trust: ResolveTrust,
		kinds: &[SearchKind],
		mod_name: Option<&str>,
		locale: &str,
	) -> Result<Resolved, ResolveError> {
		let query = QueryNorm::new(query);
		let candidates: Vec<usize> = self
			.entries
			.iter()
			.enumerate()
			.filter(|(_, entry)| {
				// Записи архива адресуются точным именем (`read_entry`), а не
				// резолвером; мод — тоже не документ, но он попадает в `valid`.
				entry.kind != SearchKind::Entry
					&& (kinds.is_empty() || kinds.contains(&entry.kind))
					&& mod_name.is_none_or(|filter| {
						entry
							.mod_name
							.as_deref()
							.is_some_and(|name| name.eq_ignore_ascii_case(filter))
					})
			})
			.map(|(index, _)| index)
			.collect();

		if query.is_empty() || candidates.is_empty() {
			return Err(ResolveError::NotFound {
				valid: self.nearest(&candidates, &query, locale),
			});
		}

		let levels: [Vec<usize>; 4] = [
			// 1. Точное имя без учёта регистра, `_`/`-` и гомоглифов.
			candidates
				.iter()
				.copied()
				.filter(|&index| query.text == self.norms[index].stem)
				.collect(),
			// 2. Название на любом языке целиком; в режиме чтения сравнивается
			// и транслитерация названия: «Анк МК38» должно совпасть с «ANK MK38».
			candidates
				.iter()
				.copied()
				.filter(|&index| {
					let norm = &self.norms[index];
					let direct = norm.titles.values().any(|title| query.text == *title);
					let translit = trust == ResolveTrust::Full
						&& query.has_cyrillic
						&& norm
							.titles_translit
							.values()
							.any(|title| query.translit == *title);

					direct || translit
				})
				.collect(),
			// 3. Все слова запроса входят в имя или название.
			candidates
				.iter()
				.copied()
				.filter(|&index| unique_words(&self.norms[index], &query))
				.collect(),
			// 4. Транслитерация: только чтение.
			if trust == ResolveTrust::Full && query.has_cyrillic {
				candidates
					.iter()
					.copied()
					.filter(|&index| translit_words(&self.norms[index], &query))
					.collect()
			} else {
				Vec::new()
			},
		];

		for matches in levels {
			if matches.is_empty() {
				continue;
			}

			let mut valid: Vec<Resolved> = dedupe_resolved(
				matches
					.iter()
					.map(|&index| Resolved::from_entry(&self.entries[index], locale))
					.collect(),
			);

			if valid.len() == 1 {
				return Ok(valid.remove(0));
			}

			valid.truncate(AMBIGUOUS_LIMIT);

			return Err(ResolveError::Ambiguous { valid });
		}

		Err(ResolveError::NotFound {
			valid: self.nearest(&candidates, &query, locale),
		})
	}

	/// Ближайшие имена к запросу: расстояние Левенштейна ≤ 2 или общий префикс.
	fn nearest(&self, candidates: &[usize], query: &QueryNorm, locale: &str) -> Vec<Resolved> {
		let mut scored: Vec<(u32, usize, usize)> = candidates
			.iter()
			.filter_map(|&index| {
				let norm = &self.norms[index];
				let (distance, prefix) = closeness(norm, query);

				(distance <= 2 || prefix >= 3).then_some((distance, prefix, index))
			})
			.collect();

		scored.sort_by(|left, right| {
			left.0
				.cmp(&right.0)
				.then_with(|| right.1.cmp(&left.1))
				.then_with(|| self.entries[left.2].stem.cmp(&self.entries[right.2].stem))
		});

		dedupe_resolved(
			scored
				.into_iter()
				.take(NEAREST_LIMIT)
				.map(|(_, _, index)| Resolved::from_entry(&self.entries[index], locale))
				.collect(),
		)
	}

	/// Пересчитывает нормализованные строки всех записей.
	fn rebuild_norms(&mut self) {
		self.norms = self.entries.iter().map(EntryNorm::new).collect();
	}
}

/// Отпечаток источников индекса: каталоги данных, архив и список модов.
///
/// Кэш [`crate::search::NameIndex`] в `AppState` живёт, пока не изменилась
/// `GameRevision` (её увеличивают места смены файлов игры и модов); отпечаток —
/// вторая линия защиты, если файлы изменились в обход `AppState`.
pub fn source_fingerprint(dirs: &GameDirs, archive: Option<&Path>, mod_names: &[String]) -> String {
	let mut parts = Vec::with_capacity(6);

	for path in [&dirs.classes, &dirs.templates, &dirs.dlc, &dirs.mods] {
		parts.push(path_stamp(path));
	}

	parts.push(path_stamp_option(archive));

	let mut mods = mod_names.to_vec();

	mods.sort();
	mods.dedup();
	parts.push(mods.join("|"));

	parts.join("#")
}

/// Штамп файла или каталога: размер и время изменения в наносекундах.
fn path_stamp(path: &Path) -> String {
	let Ok(meta) = fs::metadata(path) else {
		return "none".to_owned();
	};
	let modified = meta
		.modified()
		.ok()
		.and_then(|time| time.duration_since(UNIX_EPOCH).ok())
		.map_or(0, |duration| duration.as_nanos());

	format!("{}:{modified}", meta.len())
}

/// Штамп необязательного пути.
fn path_stamp_option(path: Option<&Path>) -> String {
	path.map_or_else(|| "none".to_owned(), path_stamp)
}

/// Строка индекса для трака или прицепа.
fn vehicle_entry(
	kind: SearchKind,
	file: &crate::game::VehicleFile,
	texts: &BTreeMap<String, Arc<GameTexts>>,
) -> IndexEntry {
	IndexEntry {
		kind,
		stem: file.name.clone(),
		archive_name: file.archive_name.clone(),
		path: file.path.clone(),
		mod_name: file.mod_name.clone(),
		dlc: file.dlc.clone(),
		ui_name_key: file.ui_name.clone(),
		install_type: None,
		names: translated_names(texts, file.ui_name.as_deref(), file.mod_name.as_deref()),
	}
}

/// Строка индекса для аддона.
fn addon_entry(
	file: &crate::game::AddonFile,
	texts: &BTreeMap<String, Arc<GameTexts>>,
) -> IndexEntry {
	IndexEntry {
		kind: SearchKind::Addon,
		stem: file.name.clone(),
		archive_name: file.archive_name.clone(),
		path: file.path.clone(),
		mod_name: file.mod_name.clone(),
		dlc: file.dlc.clone(),
		ui_name_key: file.ui_name.clone(),
		install_type: file.install_type.clone(),
		names: translated_names(texts, file.ui_name.as_deref(), file.mod_name.as_deref()),
	}
}

/// Строка индекса для файла каталога `classes` (двигатели, КПП, …).
fn class_entry(
	kind: SearchKind,
	file: &crate::game::ClassFile,
	files: &GameFiles,
	texts: &BTreeMap<String, Arc<GameTexts>>,
) -> IndexEntry {
	let ui_name_key = files
		.read_document(&file.path)
		.ok()
		.and_then(|document| first_ui_name(&document));

	IndexEntry {
		kind,
		stem: file.name.clone(),
		archive_name: file.archive_name.clone(),
		path: file.path.to_string_lossy().into_owned(),
		mod_name: file.mod_name.clone(),
		dlc: file.dlc.clone(),
		ui_name_key: ui_name_key.clone(),
		install_type: None,
		names: translated_names(texts, ui_name_key.as_deref(), file.mod_name.as_deref()),
	}
}

/// Строка индекса для записи `initial.pak`: только имя, без содержимого.
fn archive_entry(name: &str) -> Option<IndexEntry> {
	let file_name = name.rsplit(['\\', '/']).next()?;
	let stem = file_name
		.rsplit_once('.')
		.map_or(file_name, |(before, _)| before);

	if stem.is_empty() {
		return None;
	}

	Some(IndexEntry {
		kind: SearchKind::Entry,
		stem: stem.to_owned(),
		archive_name: name.to_owned(),
		path: String::new(),
		mod_name: None,
		dlc: None,
		ui_name_key: None,
		install_type: None,
		names: BTreeMap::new(),
	})
}

/// Первый ключ `UiName` документа: у файлов классов название лежит в вариантах.
fn first_ui_name(document: &XmlDocument) -> Option<String> {
	let mut found = None;

	walk_paths(document, &mut |_, element| {
		if found.is_none() {
			found = element.attr_value("UiName");
		}
	});

	found
}

/// Названия по языкам: перевод, затем английский, затем сам ключ (§8.6).
fn translated_names(
	texts: &BTreeMap<String, Arc<GameTexts>>,
	ui_name: Option<&str>,
	mod_name: Option<&str>,
) -> BTreeMap<String, String> {
	let mut names = BTreeMap::new();
	let Some(key) = ui_name else {
		return names;
	};

	for locale in LOCALES {
		let text = texts
			.get(locale)
			.and_then(|texts| texts.get(key, mod_name))
			.or_else(|| texts.get("EN").and_then(|texts| texts.get(key, mod_name)))
			.map_or_else(|| key.to_owned(), str::to_owned);

		names.insert(locale.to_owned(), text);
	}

	names
}

/// Человекочитаемое название на языке ответа: запрошенный → EN → RU → ключ.
pub fn display_name(entry: &IndexEntry, locale: &str) -> Option<String> {
	let locale = locale.to_ascii_uppercase();

	entry
		.names
		.get(&locale)
		.or_else(|| entry.names.get("EN"))
		.or_else(|| entry.names.get("RU"))
		.cloned()
		.or_else(|| entry.ui_name_key.clone())
}

/// Порядок языков при сопоставлении названий: ответ EN, затем RU, DE, CH.
const TITLE_LOCALE_ORDER: [&str; 4] = ["EN", "RU", "DE", "CH"];

/// Совпадение без транслитерации: точное имя, название, вхождение слов.
fn direct_match(
	entry: &IndexEntry,
	norm: &EntryNorm,
	query: &QueryNorm,
) -> Option<(u32, Option<String>)> {
	if entry.kind == SearchKind::Entry {
		return archive_match(norm, query).map(|score| (score, Some("entry".to_owned())));
	}

	if query.text == norm.stem {
		return Some((SCORE_NAME, Some(stem_label(entry))));
	}

	for locale in TITLE_LOCALE_ORDER {
		if let Some(title) = norm.titles.get(locale)
			&& query.text == *title
		{
			return Some((SCORE_TITLE, Some(name_label(locale))));
		}
	}

	if !query.tokens.is_empty() && all_tokens_in(&query.tokens, &norm.stem) {
		return Some((SCORE_NAME_WORDS, Some(stem_label(entry))));
	}

	for locale in TITLE_LOCALE_ORDER {
		if let Some(title) = norm.titles.get(locale)
			&& !query.tokens.is_empty()
			&& all_tokens_in(&query.tokens, title)
		{
			return Some((SCORE_TITLE_WORDS, Some(name_label(locale))));
		}
	}

	None
}

/// Совпадение записи архива: имя записи или имя файла целиком.
fn archive_match(norm: &EntryNorm, query: &QueryNorm) -> Option<u32> {
	if query.text == norm.stem || query.text == norm.archive {
		return Some(SCORE_ENTRY);
	}

	if !query.tokens.is_empty()
		&& (all_tokens_in(&query.tokens, &norm.stem) || all_tokens_in(&query.tokens, &norm.archive))
	{
		return Some(SCORE_ENTRY);
	}

	None
}

/// Совпадение через транслитерацию: кириллический запрос в латинских именах.
fn translit_match(
	entry: &IndexEntry,
	norm: &EntryNorm,
	query: &QueryNorm,
) -> Option<(u32, Option<String>)> {
	if entry.kind == SearchKind::Entry {
		let found = (!query.translit_tokens.is_empty()
			&& (all_tokens_in(&query.translit_tokens, &norm.stem_translit)
				|| all_tokens_in(&query.translit_tokens, &norm.archive_translit)))
		.then_some(SCORE_ENTRY);

		return found.map(|score| (score, Some("entry".to_owned())));
	}

	if query.translit == norm.stem_translit
		|| norm
			.titles_translit
			.values()
			.any(|title| query.translit == *title)
	{
		return Some((SCORE_TRANSLIT, Some("translit".to_owned())));
	}

	if !query.translit_tokens.is_empty()
		&& (all_tokens_in(&query.translit_tokens, &norm.stem_translit)
			|| norm
				.titles_translit
				.values()
				.any(|title| all_tokens_in(&query.translit_tokens, title)))
	{
		return Some((SCORE_TRANSLIT, Some("translit".to_owned())));
	}

	None
}

/// Уровень резолвера «уникальные слова»: все слова в имени или названии.
fn unique_words(norm: &EntryNorm, query: &QueryNorm) -> bool {
	if query.tokens.is_empty() {
		return false;
	}

	all_tokens_in(&query.tokens, &norm.stem)
		|| norm
			.titles
			.values()
			.any(|title| all_tokens_in(&query.tokens, title))
}

/// Уровень резолвера «транслитерация».
fn translit_words(norm: &EntryNorm, query: &QueryNorm) -> bool {
	if query.translit_tokens.is_empty() {
		return false;
	}

	all_tokens_in(&query.translit_tokens, &norm.stem_translit)
		|| norm
			.titles_translit
			.values()
			.any(|title| all_tokens_in(&query.translit_tokens, title))
}

/// Все слова запроса входят в текст как начала слов.
///
/// Текст нормализован: слова разделены пробелами, `_`/`-` уже заменены.
/// Слово запроса должно совпадать с началом слова текста — иначе короткий
/// запрос находился бы внутри чужих слов: «анк» внутри «туманки», «бак»
/// внутри «бака» и т. п., и поиск выдавал бы сотни ложных совпадений.
fn all_tokens_in(tokens: &[String], text: &str) -> bool {
	let words: Vec<&str> = text.split_whitespace().collect();

	tokens
		.iter()
		.all(|token| words.iter().any(|word| word.starts_with(token.as_str())))
}

/// Подпись уровня для имени файла: у мода — `mod`, иначе `stem`.
fn stem_label(entry: &IndexEntry) -> String {
	if entry.kind == SearchKind::Mod {
		"mod".to_owned()
	} else {
		"stem".to_owned()
	}
}

/// Подпись уровня для названия: `name:<язык в нижнем регистре>`.
fn name_label(locale: &str) -> String {
	format!("name:{}", locale.to_ascii_lowercase())
}

/// Убирает повторы адресов, сохраняя порядок.
fn dedupe_resolved(items: Vec<Resolved>) -> Vec<Resolved> {
	let mut unique: Vec<Resolved> = Vec::with_capacity(items.len());

	for item in items {
		if !unique.iter().any(|existing| {
			existing.kind == item.kind
				&& existing.name == item.name
				&& existing.mod_name == item.mod_name
				&& existing.dlc == item.dlc
		}) {
			unique.push(item);
		}
	}

	unique
}

/// Ближайшее расстояние и общая длина префикса: по имени, названиям и транслиту.
fn closeness(norm: &EntryNorm, query: &QueryNorm) -> (u32, usize) {
	let mut distance = levenshtein(&query.text, &norm.stem);
	let mut prefix = common_prefix(&query.text, &norm.stem);

	for title in norm.titles.values() {
		distance = distance.min(levenshtein(&query.text, title));
		prefix = prefix.max(common_prefix(&query.text, title));
	}

	if query.has_cyrillic {
		distance = distance.min(levenshtein(&query.translit, &norm.stem_translit));
		prefix = prefix.max(common_prefix(&query.translit, &norm.stem_translit));

		for title in norm.titles_translit.values() {
			distance = distance.min(levenshtein(&query.translit, title));
			prefix = prefix.max(common_prefix(&query.translit, title));
		}
	}

	(distance, prefix)
}

/// Расстояние Левенштейна по символам.
fn levenshtein(left: &str, right: &str) -> u32 {
	let left: Vec<char> = left.chars().collect();
	let right: Vec<char> = right.chars().collect();
	let mut previous: Vec<u32> = (0..=right.len() as u32).collect();

	for (row, left_char) in left.iter().enumerate() {
		let mut current = vec![row as u32 + 1];

		for (column, right_char) in right.iter().enumerate() {
			let cost = u32::from(left_char != right_char);
			let insertion = current[column] + 1;
			let deletion = previous[column + 1] + 1;
			let substitution = previous[column] + cost;

			current.push(insertion.min(deletion).min(substitution));
		}

		previous = current;
	}

	previous[right.len()]
}

/// Длина общего префикса по символам.
fn common_prefix(left: &str, right: &str) -> usize {
	left.chars()
		.zip(right.chars())
		.take_while(|(left, right)| left == right)
		.count()
}

/// Нижний регистр, `ё` → `е`, `_`/`-` → пробел, повторные пробелы свёрнуты.
pub fn normalize(text: &str) -> String {
	let mut output = String::with_capacity(text.len());
	let mut pending_space = false;

	for character in text.chars().flat_map(char::to_lowercase) {
		let character = match character {
			'ё' => 'е',
			'_' | '-' => ' ',
			other => other,
		};

		if character.is_whitespace() {
			pending_space = !output.is_empty();

			continue;
		}

		if pending_space {
			output.push(' ');
			pending_space = false;
		}

		output.push(character);
	}

	output
}

/// Латинские и кириллические гомоглифы сводятся к латинице (§4.18).
pub fn fold_homoglyphs(text: &str) -> String {
	text.chars()
		.map(|character| match character {
			'а' => 'a',
			'е' => 'e',
			'о' => 'o',
			'р' => 'p',
			'с' => 'c',
			'у' => 'y',
			'х' => 'x',
			'к' => 'k',
			'м' => 'm',
			other => other,
		})
		.collect()
}

/// Транслитерация кириллицы в латиницу для поиска в именах файлов (§4.18).
///
/// Символы не из кириллицы сохраняются: цифры и латиница остаются как есть.
pub fn transliterate(text: &str) -> String {
	let mut output = String::with_capacity(text.len());

	for character in text.chars() {
		let lower = character.to_lowercase().next().unwrap_or(character);
		let latin = match lower {
			'а' => Some("a"),
			'б' => Some("b"),
			'в' => Some("v"),
			'г' => Some("g"),
			'д' => Some("d"),
			'е' | 'ё' => Some("e"),
			'ж' => Some("zh"),
			'з' => Some("z"),
			'и' | 'й' => Some("i"),
			'к' => Some("k"),
			'л' => Some("l"),
			'м' => Some("m"),
			'н' => Some("n"),
			'о' => Some("o"),
			'п' => Some("p"),
			'р' => Some("r"),
			'с' => Some("s"),
			'т' => Some("t"),
			'у' => Some("u"),
			'ф' => Some("f"),
			'х' => Some("kh"),
			'ц' => Some("ts"),
			'ч' => Some("ch"),
			'ш' => Some("sh"),
			'щ' => Some("shch"),
			'ъ' | 'ь' => Some(""),
			'ы' => Some("y"),
			'э' => Some("e"),
			'ю' => Some("yu"),
			'я' => Some("ya"),
			_ => None,
		};

		match latin {
			Some(latin) => output.push_str(latin),
			None => output.push(lower),
		}
	}

	output
}

/// Есть ли в тексте кириллица.
fn has_cyrillic(text: &str) -> bool {
	text.chars()
		.any(|character| matches!(character, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё'))
}

/// Слова нормализованного текста.
fn split_tokens(text: &str) -> Vec<String> {
	text.split_whitespace().map(str::to_owned).collect()
}

/// Подходит ли текст под свободные слова запроса: фильтр списков MCP.
///
/// Сравнение идёт по нормализации и гомоглифам, кириллический запрос
/// дополнительно проверяется транслитерацией (`анк` находит `ank_mk38`).
pub fn matches_text(query: &str, texts: &[&str]) -> bool {
	let query = QueryNorm::new(query);

	if query.is_empty() {
		return true;
	}

	let mut normalized: Vec<String> = texts
		.iter()
		.map(|text| fold_homoglyphs(&normalize(text)))
		.collect();

	if query.has_cyrillic {
		normalized.extend(texts.iter().map(|text| transliterate(&normalize(text))));
	}

	normalized.iter().any(|text| {
		(!query.tokens.is_empty() && all_tokens_in(&query.tokens, text))
			|| (query.has_cyrillic
				&& !query.translit_tokens.is_empty()
				&& all_tokens_in(&query.translit_tokens, text))
	})
}

/// Ключ языка индекса из аргумента `locale` (`en` → `EN`).
pub fn locale_key(value: &str) -> Option<&'static str> {
	let normalized = value.trim().to_ascii_uppercase();

	LOCALES.iter().copied().find(|locale| *locale == normalized)
}

#[cfg(test)]
mod tests;
