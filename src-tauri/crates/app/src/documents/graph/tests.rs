//! Тесты графа автомобиля: открытие, сопоставление и общие документы.

use super::*;

use std::collections::BTreeMap;
use std::fs;

use crate::epf::{self, AttributeData, EpfDocument, EpfScope, EpfVehicle, SelectorData};
use crate::test_support::TestGame;
use serde_json::Value;

use super::apply::find_target;

/// Трак с повторами в сокетах и установленным аддоном.
const TRUCK: &str = r#"<Truck>
	<TruckData>
		<EngineSocket Type="engine_a, engine_a, engine_b" />
		<GearboxSocket Type="gearbox_a" />
		<CompatibleWheels Type="wheels_a" Scale="1.0" />
		<CompatibleWheels Type="wheels_a" Scale="1.1" />
	</TruckData>
	<GameData Price="100">
		<AddonSockets>
			<Socket Names="SocketA" />
		</AddonSockets>
	</GameData>
</Truck>"#;

/// Файл двигателей.
const ENGINES: &str = r#"<EngineVariants><Engine Name="engine_a" Torque="100" /></EngineVariants>"#;

/// Файл коробок.
const GEARBOXES: &str =
	r#"<GearboxVariants><Gearbox Name="gearbox_a" DamageCapacity="120" /></GearboxVariants>"#;

/// Файл колёс.
const WHEELS: &str = r#"<TruckWheels><TruckTires><TruckTire Name="tire_a" />
</TruckTires></TruckWheels>"#;

/// Установленный аддон: сокет SocketA есть у трака.
const ADDON_INSTALLED: &str = r#"<TruckAddon>
	<GameData><InstallSocket Type="SocketA" /></GameData>
</TruckAddon>"#;

/// Неустановленный аддон: сокета SocketB у трака нет.
const ADDON_UNINSTALLED: &str = r#"<TruckAddon>
	<GameData><InstallSocket Type="SocketB" /></GameData>
</TruckAddon>"#;

/// Дерево игры с траком и связанными файлами.
fn game(prefix: &str) -> TestGame {
	let game = TestGame::new(prefix);

	game.write("trucks", "truck_a", TRUCK);
	game.write("engines", "engine_a", ENGINES);
	game.write("gearboxes", "gearbox_a", GEARBOXES);
	game.write("wheels", "wheels_a", WHEELS);
	game.write("trucks/addons", "addon_installed", ADDON_INSTALLED);
	game.write("trucks/addons", "addon_uninstalled", ADDON_UNINSTALLED);

	game
}

/// Сведения о документе для чистых проверок сопоставления.
fn info(kind: DocumentKind, name: &str, archive_name: &str) -> DocumentInfo {
	DocumentInfo {
		doc_id: format!("doc-{name}-{archive_name}"),
		kind,
		name: name.to_owned(),
		path: String::new(),
		archive_name: archive_name.to_owned(),
		dlc: None,
		mod_name: None,
		revision: 0,
		dirty: false,
	}
}

#[test]
fn открывает_связанные_по_сокетам() {
	let game = game("graph-related");
	let files = game.files();
	let mut documents = Documents::new();
	let main = documents
		.open(&files, DocumentKind::Truck, "truck_a")
		.expect("открытие трака");
	let graph = open_graph(&mut documents, &files, &main, true, false).expect("граф");

	let names: Vec<(DocumentKind, &str)> = graph
		.related
		.iter()
		.map(|info| (info.kind, info.name.as_str()))
		.collect();

	assert_eq!(
		names,
		vec![
			(DocumentKind::Engines, "engine_a"),
			(DocumentKind::Gearboxes, "gearbox_a"),
			(DocumentKind::Wheels, "wheels_a"),
		],
		"повторы в сокетах схлопнуты"
	);
	assert!(
		graph
			.missing
			.contains(&(DocumentKind::Engines, "engine_b".to_owned()))
	);
	assert!(graph.addons.is_empty(), "аддоны не запрошены");
	assert_eq!(graph.main.doc_id, main.doc_id);
	assert_eq!(graph.all().count(), 4, "основной и три связанных");
}

/// Трак со ссылкой на файл другого мода и ссылкой на неустановленный мод.
const TRUCK_WITH_MOD_REFERENCE: &str = r#"<Truck>
	<TruckData>
		<CompatibleWheels Type="wheels_mod/3280471" Scale="1.0" />
		<CompatibleWheels Type="wheels_absent/777777" Scale="1.0" />
	</TruckData>
</Truck>"#;

#[test]
fn ссылка_на_файл_мода_открывается_а_неустановленный_мод_молчит() {
	let game = TestGame::new("graph-mod-reference");
	let mod_dir = game.root.join("mods/mrb-wheels/classes/wheels");

	fs::create_dir_all(&mod_dir).expect("каталог мода");
	fs::write(mod_dir.join("wheels_mod.xml"), WHEELS).expect("колёса мода");
	fs::create_dir_all(game.root.join("jsons")).expect("каталог jsons");
	fs::write(
		game.root.join("jsons/mods.json"),
		concat!(
			r#"[{"fileName":"pc.pak","name":"mrb-wheels","#,
			r#""path":"C:/Mods/.modio/mods/3280471/pc.pak"}]"#,
		),
	)
	.expect("mods.json");
	game.write("trucks", "truck_mod", TRUCK_WITH_MOD_REFERENCE);

	let files = game.files();
	let mut documents = Documents::new();
	let main = documents
		.open(&files, DocumentKind::Truck, "truck_mod")
		.expect("открытие трака");
	let graph = open_graph(&mut documents, &files, &main, true, false).expect("граф");

	assert_eq!(graph.related.len(), 1, "файл установленного мода открыт");
	assert_eq!(graph.related[0].kind, DocumentKind::Wheels);
	assert_eq!(graph.related[0].name, "wheels_mod", "имя — файл, не ссылка");
	assert_eq!(graph.related[0].mod_name.as_deref(), Some("mrb-wheels"));
	assert_eq!(
		graph.related[0].archive_name,
		"classes\\wheels\\wheels_mod.xml"
	);
	assert!(
		graph.missing.is_empty(),
		"ссылка на неустановленный мод не считается ошибкой"
	);
}

#[test]
fn открывает_только_установленные_аддоны() {
	let game = game("graph-addons");
	let files = game.files();
	let mut documents = Documents::new();
	let main = documents
		.open(&files, DocumentKind::Truck, "truck_a")
		.expect("открытие трака");
	let graph = open_graph(&mut documents, &files, &main, false, true).expect("граф");

	assert_eq!(graph.addons.len(), 1);
	assert_eq!(graph.addons[0].name, "addon_installed");
	assert!(graph.addons[0].kind == DocumentKind::Addon);
	assert!(graph.related.is_empty(), "связанные не запрошены");
	assert!(
		!graph
			.missing
			.iter()
			.any(|(_, name)| name == "addon_uninstalled"),
		"неустановленный аддон не открывается"
	);
}

#[test]
fn сопоставление_по_архиву_и_имени() {
	let targets = [
		info(
			DocumentKind::Engines,
			"engine_a",
			"[media]\\classes\\engines\\engine_a.xml",
		),
		info(
			DocumentKind::Engines,
			"engine_dup",
			"[media]\\classes\\engines\\one.xml",
		),
		info(
			DocumentKind::Engines,
			"engine_dup",
			"[media]\\classes\\engines\\two.xml",
		),
	];
	let record = |name: &str, archive_name: &str| EpfDocument {
		kind: DocumentKind::Engines,
		name: name.to_owned(),
		dlc: None,
		mod_name: None,
		archive_name: archive_name.to_owned(),
		exported_at: None,
		data: SelectorData::new(),
	};

	let exact = find_target(&targets, &record("other", &targets[0].archive_name))
		.expect("точное совпадение пути");

	assert_eq!(exact.doc_id, targets[0].doc_id);

	let by_name = find_target(&targets, &record("engine_a", "other")).expect("уникальное имя");

	assert_eq!(by_name.doc_id, targets[0].doc_id);
	assert!(
		find_target(&targets, &record("engine_dup", "other")).is_none(),
		"неоднозначное имя пропускается"
	);
	assert!(
		find_target(&targets, &record("engine_missing", "other")).is_none(),
		"отсутствующий документ пропускается"
	);
}

#[test]
fn сопоставление_учитывает_мод() {
	// Относительный путь у файлов двух модов одинаковый: без мода запись
	// импорта ушла бы в первый документ.
	let target = |mod_name: &str| DocumentInfo {
		doc_id: format!("doc-{mod_name}"),
		kind: DocumentKind::Wheels,
		name: "w".to_owned(),
		path: String::new(),
		archive_name: "classes\\wheels\\w.xml".to_owned(),
		dlc: None,
		mod_name: Some(mod_name.to_owned()),
		revision: 0,
		dirty: false,
	};
	let record = |mod_name: Option<&str>| EpfDocument {
		kind: DocumentKind::Wheels,
		name: "w".to_owned(),
		dlc: None,
		mod_name: mod_name.map(str::to_owned),
		archive_name: "classes\\wheels\\w.xml".to_owned(),
		exported_at: None,
		data: SelectorData::new(),
	};
	let targets = [target("mod-a"), target("mod-b")];

	assert_eq!(
		find_target(&targets, &record(Some("mod-b")))
			.expect("запись второго мода")
			.doc_id,
		"doc-mod-b"
	);
	assert!(
		find_target(&targets, &record(None)).is_none(),
		"без мода совпадение неоднозначно — запись пропускается"
	);
	assert!(
		find_target(&targets, &record(Some("mod-c"))).is_none(),
		"запись мода C не уходит в файл другого мода с тем же путём"
	);

	// Старый профиль без поля `mod` при единственном кандидате однозначен.
	let single = [target("mod-a")];

	assert_eq!(
		find_target(&single, &record(None))
			.expect("единственный кандидат")
			.doc_id,
		"doc-mod-a"
	);
}

#[test]
fn общий_документ_даты() {
	let mut shared = SharedTracker::new();

	assert!(shared.check("doc-1", None), "первая запись применяется");
	assert!(
		!shared.record("doc-1", "a", Some("2020-01-01T00:00:00Z")),
		"прежней записи нет"
	);
	assert!(!shared.is_empty());

	assert!(
		!shared.check("doc-1", Some("2019-01-01T00:00:00Z")),
		"старая дата пропускается"
	);
	assert!(!shared.check("doc-1", None), "запись без даты самая старая");
	assert!(
		shared.check("doc-1", Some("2026-01-01T00:00:00Z")),
		"более свежая дата применяется"
	);
	assert!(
		shared.record("doc-1", "b", Some("2026-01-01T00:00:00Z")),
		"более свежая запись перезаписывает прежнюю"
	);
	assert!(
		!shared.check("doc-1", Some("2026-01-01T00:00:00Z")),
		"равная дата не новее"
	);
	assert!(
		!shared.check("doc-1", Some("not-a-date")),
		"невалидная дата самая старая"
	);
	assert!(shared.check("doc-2", None), "другой документ независим");
	assert_eq!(shared.len(), 1);
}

/// Пустой профиль автомобиля для применения.
fn vehicle(main: &DocumentInfo) -> EpfVehicle {
	EpfVehicle {
		info: epf::info_for(main),
		exported_at: None,
		data: SelectorData::new(),
		actions_data: BTreeMap::new(),
		related: Vec::new(),
		addons: Vec::new(),
	}
}

/// Запись связанного документа с одним значением.
fn related_engine(name: &str, archive_name: &str, torque: &str) -> EpfDocument {
	EpfDocument {
		kind: DocumentKind::Engines,
		name: name.to_owned(),
		dlc: None,
		mod_name: None,
		archive_name: archive_name.to_owned(),
		exported_at: None,
		data: SelectorData::from([(
			"/EngineVariants/Engine".to_owned(),
			AttributeData::from([("Torque".to_owned(), Value::String(torque.to_owned()))]),
		)]),
	}
}

#[test]
fn граф_закрывает_только_открытые_им_документы() {
	let game = game("graph-opened");
	let files = game.files();
	let mut documents = Documents::new();
	let main = documents
		.open(&files, DocumentKind::Truck, "truck_a")
		.expect("открытие трака");
	let engine = documents
		.open(&files, DocumentKind::Engines, "engine_a")
		.expect("двигатель открыт заранее");

	let collected =
		collect_vehicle(&mut documents, &files, &main, EpfScope::default()).expect("сбор профиля");

	assert!(!collected.vehicle.related.is_empty());

	let open: Vec<String> = documents
		.list()
		.into_iter()
		.map(|info| info.doc_id)
		.collect();

	assert!(open.contains(&main.doc_id), "основной документ не закрыт");
	assert!(
		open.contains(&engine.doc_id),
		"документ, открытый до сбора, остался"
	);
	assert_eq!(open.len(), 2, "остальные документы графа закрыты");

	let _ = std::fs::remove_dir_all(&game.root);
}

#[test]
fn открытый_граф_помнит_только_новые_документы() {
	let game = game("graph-tracked");
	let files = game.files();
	let mut documents = Documents::new();
	let main = documents
		.open(&files, DocumentKind::Truck, "truck_a")
		.expect("открытие трака");
	let engine = documents
		.open(&files, DocumentKind::Engines, "engine_a")
		.expect("двигатель открыт заранее");
	let graph = open_graph(&mut documents, &files, &main, true, true).expect("граф");

	assert!(
		!graph
			.opened
			.iter()
			.any(|doc_id| *doc_id == main.doc_id || *doc_id == engine.doc_id),
		"основной и заранее открытый документы не считаются новыми"
	);
	assert_eq!(
		graph.opened.len(),
		graph.related.len() + graph.addons.len() - 1,
		"новые — все связанные и аддоны, кроме уже открытого двигателя"
	);

	let _ = std::fs::remove_dir_all(&game.root);
}

#[test]
fn batch_граф_не_строит_вид_и_не_закрывает_документы() {
	let game = game("graph-batch");
	let files = game.files();
	let mut documents = Documents::new();
	let main = documents
		.open(&files, DocumentKind::Truck, "truck_a")
		.expect("открытие трака");

	assert!(documents.get(&main.doc_id).expect("документ").view_built());

	let graph = open_graph_batch(&mut documents, &files, &main, true, true).expect("граф");

	assert!(!graph.related.is_empty());
	assert!(!graph.addons.is_empty());

	for info in graph.related.iter().chain(graph.addons.iter()) {
		assert!(
			!documents.get(&info.doc_id).expect("документ").view_built(),
			"вид batch-документа не строится: {}",
			info.name
		);
	}

	assert!(documents.get(&main.doc_id).expect("документ").view_built());

	let _ = std::fs::remove_dir_all(&game.root);
}

#[test]
fn batch_сбор_оставляет_документы_в_реестре() {
	let game = game("graph-collect-batch");
	let files = game.files();
	let mut documents = Documents::new();
	let main = documents
		.open(&files, DocumentKind::Truck, "truck_a")
		.expect("открытие трака");

	let collected =
		collect_vehicle_batch(&mut documents, &files, &main, EpfScope::default()).expect("сбор");
	let opened = documents.list().len();

	assert!(collected.vehicle.related.len() >= 2);
	assert!(
		opened > 1,
		"batch-сбор не закрывает документы, в реестре {opened}"
	);

	let _ = std::fs::remove_dir_all(&game.root);
}

#[test]
fn batch_применение_меняет_реальное_дерево_без_вида() {
	let game = game("graph-apply-batch");
	let files = game.files();
	let mut documents = Documents::new();
	let main = documents
		.open(&files, DocumentKind::Truck, "truck_a")
		.expect("открытие трака");
	let mut profile = vehicle(&main);

	profile.related.push(related_engine(
		"engine_a",
		"[media]\\classes\\engines\\engine_a.xml",
		"999",
	));

	let scope = EpfScope {
		main: false,
		related: true,
		addons: false,
		actions: false,
	};
	let applied = apply_vehicle_batch(
		&mut documents,
		&files,
		&main,
		&profile,
		scope,
		&mut SharedTracker::new(),
	)
	.expect("применение профиля");

	assert_eq!(applied.related, 1);

	let engine = documents
		.list()
		.into_iter()
		.find(|info| info.kind == DocumentKind::Engines)
		.expect("двигатель открыт");
	let document = documents.get(&engine.doc_id).expect("документ");

	assert!(!document.view_built(), "вид batch-документа не строится");
	assert!(document.info().dirty);

	let element = sxmle_domain::xml::resolve(document.document(), "/EngineVariants/Engine")
		.expect("элемент реального дерева");

	assert_eq!(
		element.attr_value("Torque").as_deref(),
		Some("999"),
		"значение применено к реальному дереву"
	);

	let _ = std::fs::remove_dir_all(&game.root);
}
