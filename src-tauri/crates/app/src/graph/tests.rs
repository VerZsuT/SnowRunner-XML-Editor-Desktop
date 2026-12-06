//! Тесты графа автомобиля: открытие, сопоставление и общие документы.

use super::*;

use crate::test_support::TestGame;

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
