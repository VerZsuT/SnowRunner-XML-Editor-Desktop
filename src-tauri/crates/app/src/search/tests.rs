//! Тесты индекса имён и резолвера (план 14, §4.18, §11.20–21).
//!
//! Каталог игры синтетический: файлы пишутся во временное дерево
//! [`crate::test_support::TestGame`], переводы — в UTF-16LE `strings_*.str`.
//! Локальная фикстура `initialpak/` не нужна.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use super::{
	AMBIGUOUS_LIMIT, LOCALES, MAX_LIMIT, NEAREST_LIMIT, NameIndex, ResolveError, ResolveTrust,
	SearchKind, SearchRequest, SearchScope, all_tokens_in, source_fingerprint,
};
use crate::game::GameFiles;
use crate::test_support::{TestGame, build_stored_zip};
use crate::texts::GameTexts;

/// Синтетический каталог игры с переводами и архивом.
struct Catalog {
	/// Дерево `mainTemp`.
	game: TestGame,
	/// Каталог `[strings]`.
	strings: PathBuf,
	/// Каталог модов.
	mods: PathBuf,
	/// Собранный `initial.pak`.
	archive: PathBuf,
}

impl Catalog {
	/// Пустой каталог.
	fn new() -> Self {
		let game = TestGame::new("search");
		let strings = game.root.join("[strings]");
		let mods = game.root.join("mods");
		let archive = game.root.join("initial.pak");

		fs::create_dir_all(&strings).unwrap();

		Self {
			game,
			strings,
			mods,
			archive,
		}
	}

	/// Пишет трак с названием из `UiName`.
	fn truck(&self, name: &str, ui_name: &str) {
		self.game.write(
			"trucks",
			name,
			&format!(
				r#"<Truck Type="Truck"><GameData><UiDesc UiName="{ui_name}" /></GameData></Truck>"#
			),
		);
	}

	/// Пишет трак без блока `UiDesc`: у него нет названия.
	fn plain_truck(&self, name: &str) {
		self.game.write(
			"trucks",
			name,
			r#"<Truck Type="Truck"><GameData /></Truck>"#,
		);
	}

	/// Пишет прицеп с названием из `UiName`.
	fn trailer(&self, name: &str, ui_name: &str) {
		self.game.write(
			"trucks/trailers",
			name,
			&format!(
				r#"<Truck Type="Trailer"><GameData><UiDesc UiName="{ui_name}" /></GameData></Truck>"#
			),
		);
	}

	/// Пишет аддон с типом сокета установки.
	fn addon(&self, name: &str, ui_name: &str, install_type: &str) {
		self.game.write(
			"trucks/addons",
			name,
			&format!(
				r#"<TruckAddon><GameData><UiDesc UiName="{ui_name}" /><InstallSocket Type="{install_type}" /></GameData></TruckAddon>"#
			),
		);
	}

	/// Пишет файл двигателей с названием первого варианта.
	fn engine(&self, name: &str, ui_name: &str) {
		self.game.write(
			"engines",
			name,
			&format!(
				r#"<Engines><Engine Name="{name}_1"><GameData><UiDesc UiName="{ui_name}" /></GameData></Engine></Engines>"#
			),
		);
	}

	/// Пишет трак в мод: имя совпадает с файлом основной игры.
	fn mod_truck(&self, mod_name: &str, name: &str, ui_name: &str) {
		let dir = self.mods.join(mod_name).join("classes/trucks");

		fs::create_dir_all(&dir).unwrap();
		fs::write(
			dir.join(format!("{name}.xml")),
			format!(
				r#"<Truck Type="Truck"><GameData><UiDesc UiName="{ui_name}" /></GameData></Truck>"#
			),
		)
		.unwrap();
	}

	/// Пишет файл переводов `strings_<язык>.str` в UTF-16LE.
	fn strings(&self, lang: &str, pairs: &[(&str, &str)]) {
		let mut text = String::new();

		for (key, value) in pairs {
			text.push_str(&format!("{key}\t\t\"{value}\"\n"));
		}

		let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
		let name = match lang {
			"RU" => "russian",
			"DE" => "german",
			"CH" => "chinese_simplified",
			_ => "english",
		};

		fs::write(self.strings.join(format!("strings_{name}.str")), bytes).unwrap();
	}

	/// Собирает `initial.pak` из перечисленных записей.
	fn archive(&self, entries: &[(&str, &str)]) {
		let owned: Vec<(&str, &[u8])> = entries
			.iter()
			.map(|(name, content)| (*name, content.as_bytes()))
			.collect();

		build_stored_zip(&self.archive, &owned);
	}

	/// Файлы игры по текущему дереву.
	fn files(&self) -> GameFiles {
		self.game.files()
	}

	/// Переводы по всем языкам.
	fn texts(&self) -> std::collections::BTreeMap<String, Arc<GameTexts>> {
		LOCALES
			.iter()
			.map(|locale| {
				(
					(*locale).to_owned(),
					Arc::new(GameTexts::load(&self.strings, &self.mods, locale)),
				)
			})
			.collect()
	}

	/// Имена модов из каталога модов.
	fn mod_names(&self) -> Vec<String> {
		let mut names: Vec<String> = fs::read_dir(&self.mods)
			.into_iter()
			.flatten()
			.flatten()
			.filter(|entry| entry.path().is_dir())
			.map(|entry| entry.file_name().to_string_lossy().into_owned())
			.collect();

		names.sort();

		names
	}

	/// Строит индекс по текущему каталогу.
	fn index(&self) -> NameIndex {
		let files = self.files();
		let texts = self.texts();

		NameIndex::build(&files, &texts, &self.mod_names(), Some(&self.archive))
	}
}

/// Каталог с траками, прицепом, аддоном, двигателем и записями архива.
fn catalog() -> Catalog {
	let catalog = Catalog::new();

	catalog.strings(
		"EN",
		&[
			("UI_TRUCK_ANK_MK38_NAME", "ANK MK38"),
			("UI_TRUCK_SCOUT_800_NAME", "Scout 800"),
			("UI_TRUCK_PLAIN_NAME", "Plain truck"),
			("UI_ADDON_FUEL_TANK_NAME", "Fuel tank extra"),
			("UI_TRAILER_FLATBED_NAME", "Flatbed trailer"),
			("UI_ENGINE_MODERN_NAME", "Modern engine"),
		],
	);
	catalog.strings(
		"RU",
		&[
			("UI_TRUCK_ANK_MK38_NAME", "АНК МК38"),
			("UI_TRUCK_SCOUT_800_NAME", "Скаут 800"),
			("UI_TRUCK_PLAIN_NAME", "Обычный грузовик"),
			("UI_ADDON_FUEL_TANK_NAME", "Топливный бак"),
			("UI_TRAILER_FLATBED_NAME", "Бортовой прицеп"),
			("UI_ENGINE_MODERN_NAME", "Современный двигатель"),
		],
	);

	catalog.truck("ank_mk38", "UI_TRUCK_ANK_MK38_NAME");
	catalog.truck("scout_800", "UI_TRUCK_SCOUT_800_NAME");
	catalog.truck("plain_truck", "UI_TRUCK_PLAIN_NAME");
	catalog.plain_truck("zil_130");
	catalog.trailer("scout_trailer_flatbed_1", "UI_TRAILER_FLATBED_NAME");
	catalog.addon("fuel_tank_extra", "UI_ADDON_FUEL_TANK_NAME", "FuelTank");
	catalog.engine("e_ru_truck_modern", "UI_ENGINE_MODERN_NAME");

	catalog.archive(&[
		(
			r"[media]\classes\trucks\ank_mk38.xml",
			r#"<Truck Type="Truck" />"#,
		),
		(
			r"[media]\classes\engines\e_ru_truck_modern.xml",
			r"<Engines />",
		),
		(
			r"[media]\classes\trucks\addons\fuel_tank_extra.xml",
			r"<TruckAddon />",
		),
	]);

	catalog
}

/// Ссылка `<файл>/<id>` находит файл установленного мода по идентификатору.
#[test]
fn ссылка_на_файл_мода_ищется_по_идентификатору() {
	let catalog = Catalog::new();
	let dir = catalog.mods.join("mrb-wheels/classes/wheels");

	fs::create_dir_all(&dir).unwrap();
	fs::write(
		dir.join("wheels_mod.xml"),
		"<TruckWheels><TruckTires><TruckTire Name=\"t\" /></TruckTires></TruckWheels>",
	)
	.unwrap();
	fs::create_dir_all(catalog.game.root.join("jsons")).unwrap();
	fs::write(
		catalog.game.root.join("jsons/mods.json"),
		concat!(
			r#"[{"fileName":"pc.pak","name":"mrb-wheels","#,
			r#""path":"C:/Mods/.modio/mods/3280471/pc.pak"}]"#,
		),
	)
	.unwrap();

	let index = catalog.index();
	let entry = index
		.find_stem(SearchKind::Wheel, "wheels_mod/3280471", None)
		.expect("файл мода");

	assert_eq!(entry.stem, "wheels_mod");
	assert_eq!(entry.mod_name.as_deref(), Some("mrb-wheels"));
	assert!(
		index
			.find_stem(SearchKind::Wheel, "wheels_mod/999999", None)
			.is_none(),
		"неустановленный мод не находится"
	);
}

/// Резолвер понимает регистр, `_`/`-` и лишние пробелы.
#[test]
fn резолвер_понимает_регистр_подчёркивания_и_дефисы() {
	let catalog = catalog();
	let index = catalog.index();

	for query in [
		"ank_mk38",
		"ANK_MK38",
		"ank-mk38",
		"ank mk38",
		"  Ank_MK38  ",
	] {
		let resolved = index
			.resolve(query, ResolveTrust::Full, &[], None, "en")
			.unwrap_or_else(|error| panic!("{query}: {error:?}"));

		assert_eq!(resolved.name, "ank_mk38", "{query}");
		assert_eq!(resolved.kind, SearchKind::Truck, "{query}");
		assert_eq!(
			resolved.ui_name_text.as_deref(),
			Some("ANK MK38"),
			"{query}"
		);
		assert!(
			resolved.archive_name.ends_with("ank_mk38.xml"),
			"{query}: {}",
			resolved.archive_name
		);
	}
}

/// Русское название находит тот же файл; язык ответа задаёт `locale`.
#[test]
fn русское_название_находит_документ() {
	let catalog = catalog();
	let index = catalog.index();

	let russian = index
		.resolve("АНК МК38", ResolveTrust::Full, &[], None, "ru")
		.expect("русское название");
	let english = index
		.resolve("анк мк38", ResolveTrust::Full, &[], None, "en")
		.expect("русское название строчными");

	assert_eq!(russian.name, "ank_mk38");
	assert_eq!(english.name, "ank_mk38");
	assert_eq!(russian.ui_name_text.as_deref(), Some("АНК МК38"));
	assert_eq!(
		english.ui_name_text.as_deref(),
		Some("ANK MK38"),
		"язык ответа EN, а поиск — по всем названиям"
	);
}

/// Транслитерация находит латинское имя; `Reliable` её не использует.
#[test]
fn транслитерация_находит_имя_а_надёжный_режим_нет() {
	let catalog = catalog();
	let index = catalog.index();

	let resolved = index
		.resolve("зил", ResolveTrust::Full, &[], None, "en")
		.expect("транслитерация");

	assert_eq!(resolved.name, "zil_130");

	assert!(
		index
			.resolve("зил", ResolveTrust::Reliable, &[], None, "en")
			.is_err(),
		"в режиме записи транслитерация запрещена"
	);

	assert_eq!(
		index
			.resolve("ank_mk38", ResolveTrust::Reliable, &[], None, "en")
			.expect("точное имя")
			.name,
		"ank_mk38"
	);
	assert_eq!(
		index
			.resolve("АНК МК38", ResolveTrust::Reliable, &[], None, "ru")
			.expect("название")
			.name,
		"ank_mk38"
	);
}

/// Одинаковые названия двух траков дают `ambiguous` с адресами вариантов.
#[test]
fn неоднозначное_слово_даёт_ambiguous() {
	let catalog = Catalog::new();

	catalog.strings(
		"EN",
		&[
			("UI_SCOUT_LIGHT_NAME", "Scout light"),
			("UI_SCOUT_HEAVY_NAME", "Scout heavy"),
		],
	);
	catalog.truck("scout_light", "UI_SCOUT_LIGHT_NAME");
	catalog.truck("scout_heavy", "UI_SCOUT_HEAVY_NAME");

	let index = catalog.index();
	let before = index.len();

	let error = index
		.resolve("scout", ResolveTrust::Full, &[], None, "en")
		.expect_err("ожидалась неоднозначность");

	match error {
		ResolveError::Ambiguous { valid } => {
			assert_eq!(valid.len(), 2);
			assert!(valid.iter().any(|item| item.name == "scout_light"));
			assert!(valid.iter().any(|item| item.name == "scout_heavy"));
			assert!(valid.len() <= AMBIGUOUS_LIMIT);
		}
		other => panic!("ожидалась Ambiguous, получено {other:?}"),
	}

	assert_eq!(index.len(), before, "ошибка резолвера индекс не меняет");
}

/// Одинаковое имя в игре и моде даёт `ambiguous` с `mod` в вариантах.
#[test]
fn одинаковое_имя_в_игре_и_моде_даёт_ambiguous() {
	let catalog = Catalog::new();

	catalog.strings("EN", &[("UI_SCOUT_800_NAME", "Scout 800")]);
	catalog.truck("scout_800", "UI_SCOUT_800_NAME");
	catalog.mod_truck("scout_pack", "scout_800", "UI_SCOUT_800_NAME");

	let index = catalog.index();

	match index
		.resolve("scout_800", ResolveTrust::Full, &[], None, "en")
		.expect_err("одинаковое имя")
	{
		ResolveError::Ambiguous { valid } => {
			assert_eq!(valid.len(), 2);
			assert!(
				valid
					.iter()
					.any(|item| item.mod_name.as_deref() == Some("scout_pack")),
				"в вариантах есть мод"
			);
			assert!(
				valid.iter().any(|item| item.mod_name.is_none()),
				"в вариантах есть основная игра"
			);
		}
		other => panic!("ожидалась Ambiguous, получено {other:?}"),
	}

	assert_eq!(
		index
			.resolve(
				"scout_800",
				ResolveTrust::Reliable,
				&[],
				Some("scout_pack"),
				"en"
			)
			.expect("фильтр по моду")
			.mod_name
			.as_deref(),
		Some("scout_pack")
	);
}

/// Несуществующее имя даёт `notFound` с ближайшими адресами.
#[test]
fn несуществующее_имя_даёт_ближайшие() {
	let catalog = catalog();
	let index = catalog.index();

	match index
		.resolve("анк-3000", ResolveTrust::Full, &[], None, "ru")
		.expect_err("нет такого имени")
	{
		ResolveError::NotFound { valid } => {
			assert!(!valid.is_empty(), "ближайшие имена не пусты");
			assert!(valid.len() <= NEAREST_LIMIT, "не больше пяти");
			assert!(
				valid.iter().any(|item| item.name == "ank_mk38"),
				"ank_mk38 среди ближайших: {valid:?}"
			);
		}
		other => panic!("ожидалась NotFound, получено {other:?}"),
	}
}

/// Точное имя впереди названия, транслит ниже, запись архива последней.
#[test]
fn поиск_ранжирует_и_помечает_уровень() {
	let catalog = catalog();
	let index = catalog.index();
	let page = index.search(
		&SearchRequest::new("ank_mk38")
			.in_scope(SearchScope::All)
			.in_locale("en"),
	);

	assert!(page.total >= 2, "документ и запись архива не найдены");
	assert_eq!(page.results[0].kind, SearchKind::Truck);
	assert_eq!(page.results[0].score, 100);
	assert_eq!(page.results[0].matched_by.as_deref(), Some("stem"));

	let entry = page
		.results
		.iter()
		.find(|hit| hit.kind == SearchKind::Entry)
		.expect("запись архива");
	assert_eq!(entry.score, 30);
	assert_eq!(entry.matched_by.as_deref(), Some("entry"));

	let by_title = index.search(&SearchRequest::new("АНК МК38").in_locale("en"));
	let first = by_title.results.first().expect("название");

	assert_eq!(first.name, "ank_mk38");
	assert_eq!(first.score, 90);
	assert_eq!(first.matched_by.as_deref(), Some("name:ru"));
	assert_eq!(first.ui_name_text.as_deref(), Some("ANK MK38"));

	let translated = index.search(&SearchRequest::new("зил").in_locale("en"));
	let first = translated.results.first().expect("транслитерация");

	assert_eq!(first.name, "zil_130");
	assert_eq!(first.score, 40);
	assert_eq!(first.matched_by.as_deref(), Some("translit"));
}

/// Мод ищется по имени и помечается уровнем `mod`.
#[test]
fn мод_помечается_как_мод() {
	let catalog = Catalog::new();

	catalog.strings("EN", &[("UI_SCOUT_800_NAME", "Scout 800")]);
	catalog.truck("scout_800", "UI_SCOUT_800_NAME");
	catalog.mod_truck("scout_pack", "scout_800", "UI_SCOUT_800_NAME");

	let index = catalog.index();
	let page = index.search(&SearchRequest::new("scout_pack").in_locale("en"));
	let hit = page
		.results
		.iter()
		.find(|hit| hit.kind == SearchKind::Mod)
		.expect("мод в результатах");

	assert_eq!(hit.score, 100);
	assert_eq!(hit.matched_by.as_deref(), Some("mod"));
}

/// `total`, `hasMore` и `offset`; пустой запрос — первая страница документов.
#[test]
fn страницы_считают_total_и_has_more() {
	let catalog = catalog();
	let index = catalog.index();
	let expected = index
		.rows()
		.iter()
		.filter(|row| row.kind != SearchKind::Entry)
		.count();

	assert_eq!(expected, 7);

	let first = index.search(&SearchRequest::new("").page(2, 0));

	assert_eq!(first.total, expected, "total не зависит от страницы");
	assert_eq!(first.results.len(), 2);
	assert!(first.has_more);

	let second = index.search(&SearchRequest::new("").page(2, 2));

	assert_eq!(second.total, expected);
	assert_eq!(second.results.len(), 2);
	assert!(second.has_more);

	let all = index.search(&SearchRequest::new("").page(MAX_LIMIT, 0));

	assert_eq!(all.results.len(), expected);
	assert!(!all.has_more, "вся выборка помещается на страницу");

	let beyond = index.search(&SearchRequest::new("").page(2, 100));

	assert!(beyond.results.is_empty());
	assert!(!beyond.has_more);

	let trucks = index.search(
		&SearchRequest::new("")
			.of_kinds(&[SearchKind::Truck])
			.page(MAX_LIMIT, 0),
	);

	assert_eq!(trucks.total, 4, "фильтр по видам");
}

/// `scope` разделяет документы и записи архива; пустой ответ без ошибки.
#[test]
fn область_поиска_разделяет_документы_и_записи() {
	let catalog = catalog();
	let index = catalog.index();

	let documents = index.search(&SearchRequest::new("ank_mk38").in_locale("en"));
	let entries = index.search(
		&SearchRequest::new("ank_mk38")
			.in_scope(SearchScope::Entries)
			.in_locale("en"),
	);
	let all = index.search(
		&SearchRequest::new("ank_mk38")
			.in_scope(SearchScope::All)
			.in_locale("en"),
	);

	assert_eq!(documents.total, 1);
	assert!(
		documents
			.results
			.iter()
			.all(|hit| hit.kind != SearchKind::Entry)
	);
	assert!(entries.total >= 1);
	assert!(
		entries
			.results
			.iter()
			.all(|hit| hit.kind == SearchKind::Entry)
	);
	assert!(all.total > documents.total);
	assert!(all.total > entries.total);

	let empty = index.search(
		&SearchRequest::new("zzz_unknown_name")
			.in_scope(SearchScope::All)
			.in_locale("en"),
	);

	assert_eq!(empty.total, 0);
	assert!(empty.results.is_empty());
	assert!(!empty.has_more);
}

/// Запись по модам фильтруется, уникальное слово названия решается.
#[test]
fn фильтр_по_моду_и_уникальное_слово_названия() {
	let catalog = catalog();
	let index = catalog.index();

	let resolved = index
		.resolve("топливный", ResolveTrust::Full, &[], None, "ru")
		.expect("слово названия");

	assert_eq!(resolved.name, "fuel_tank_extra");
	assert_eq!(resolved.kind, SearchKind::Addon);
	assert_eq!(resolved.ui_name_text.as_deref(), Some("Топливный бак"));
}

/// Гомоглифы в запросе не мешают точному имени.
#[test]
fn гомоглифы_в_запросе() {
	let catalog = catalog();
	let index = catalog.index();
	let resolved = index
		.resolve("аnk_mk38", ResolveTrust::Full, &[], None, "en")
		.expect("кириллическая «а» в латинском имени");

	assert_eq!(resolved.name, "ank_mk38");
}

/// Кириллическое название трака находит файл по транслитерации названия.
#[test]
fn кириллическое_название_резолвится_в_документ() {
	let catalog = catalog();
	let index = catalog.index();
	let resolved = index
		.resolve("анк мк38", ResolveTrust::Full, &[], None, "ru")
		.expect("транслитерация названия");

	assert_eq!(resolved.name, "ank_mk38");
	assert_eq!(resolved.kind, SearchKind::Truck);
}

/// Отпечаток источников учитывает моды; после сохранения обновляется одно имя.
#[test]
fn отпечаток_и_обновление_имени_без_обхода() {
	let catalog = catalog();
	let files = catalog.files();
	let fingerprint = source_fingerprint(&files.dirs, Some(&catalog.archive), &[]);
	let index = catalog.index();

	assert_eq!(index.fingerprint(), fingerprint);
	assert_ne!(
		fingerprint,
		source_fingerprint(
			&files.dirs,
			Some(&catalog.archive),
			&["scout_pack".to_owned()]
		),
		"список модов входит в отпечаток"
	);

	let len = index.len();
	let mut index = catalog.index();

	catalog.strings("EN", &[("UI_TRUCK_ANK_MK38_NAME", "ANK MK38 Civilian")]);

	let texts = catalog.texts();

	assert!(index.update_ui_name(
		SearchKind::Truck,
		"ank_mk38",
		None,
		Some("UI_TRUCK_ANK_MK38_NAME"),
		&texts
	));
	assert_eq!(
		index.len(),
		len,
		"полного обхода нет: число строк не изменилось"
	);

	let page = index.search(&SearchRequest::new("ANK MK38 Civilian").in_locale("en"));
	let hit = page.results.first().expect("обновлённое название");

	assert_eq!(hit.name, "ank_mk38");
	assert_eq!(hit.matched_by.as_deref(), Some("name:en"));
}

/// Слово запроса совпадает с началом слова текста, а не с его серединой.
///
/// На реальных данных подстрочный поиск находил «анк» внутри «туманки»
/// и выдавал сотни противотуманок вместо трака ANK.
#[test]
fn слово_запроса_не_находится_внутри_чужого_слова() {
	let query = vec!["анк".to_owned()];

	assert!(!all_tokens_in(&query, "противотуманки на крыше"));
	assert!(!all_tokens_in(&query, "фонари"));
	assert!(all_tokens_in(&["топливный".to_owned()], "топливный бак"));
	assert!(all_tokens_in(&query, "анк мк38"));
	assert!(all_tokens_in(&["mk38".to_owned()], "ank mk38"));
	assert!(all_tokens_in(&["ant".to_owned()], "antarctic 4220"));
	assert!(all_tokens_in(&["tank".to_owned()], "rezvani tank"));
	assert!(!all_tokens_in(&["ank".to_owned()], "rezvani tank"));
}

/// Индекс отличает аддон от произвольной записи архива и трака.
#[test]
fn индекс_отличает_аддон_от_произвольной_записи() {
	let catalog = catalog();
	let index = catalog.index();

	assert!(
		index.has_addon(r"[media]\classes\trucks\addons\fuel_tank_extra.xml"),
		"аддон из каталога входит в индекс"
	);
	assert!(
		index.has_addon(r"[MEDIA]\CLASSES\TRUCKS\ADDONS\FUEL_TANK_EXTRA.XML"),
		"сравнение без учёта регистра"
	);
	assert!(
		!index.has_addon(r"[media]\_templates\trucks.xml"),
		"произвольная запись архива не аддон"
	);
	assert!(
		!index.has_addon(r"[media]\classes\trucks\ank_mk38.xml"),
		"трак не аддон"
	);
}
