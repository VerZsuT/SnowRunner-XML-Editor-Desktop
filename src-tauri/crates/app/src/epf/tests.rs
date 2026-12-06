//! Тесты формата `.epf`: чтение, миграция, сканирование, слияние и фильтр полей.

use super::*;

use sxmle_domain::game::editable::FieldPath;
use sxmle_domain::xml::parse;

use crate::documents::{DocumentKind, Documents};
use crate::test_support::TestGame;

/// Трак дерева теста: сокеты всех связанных документов, сокет аддона и действия.
const TRUCK: &str = r#"<Truck>
	<TruckData FuelCapacity="200" SomeHidden="1">
		<EngineSocket Type="engine_a" />
		<GearboxSocket Type="gearbox_a" />
		<SuspensionSocket Type="susp_a" />
		<WinchUpgradeSocket Type="winch_a" />
		<CompatibleWheels Type="wheels_a" Scale="1.0" />
		<Winch Length="14" StrengthMult="1.0" />
		<FuelTank DamageCapacity="200" />
	</TruckData>
	<GameData Price="100" Country="RU">
		<UiDesc UiName="UI_TRUCK" UiDesc="UI_TRUCK_DESC" />
		<AddonSockets>
			<Socket Names="MinicraneRU" />
			<Socket Names="Trailer" />
			<Socket Names="ScautTrailer" />
			<Socket Names="SocketA" />
		</AddonSockets>
	</GameData>
	<PhysicsModel>
		<Body CenterOfMassOffset="(0; 1; 0)" />
	</PhysicsModel>
</Truck>"#;

/// Прицеп дерева теста с редактируемыми полями.
const TRAILER: &str = r#"<Truck Type="Trailer">
	<TruckData FuelCapacity="10" WaterCapacity="1" RepairsCapacity="1" WheelRepairsCapacity="1">
		<Wheels>
			<Wheel SuspensionHeight="0.1" SuspensionStrength="0.3" />
		</Wheels>
	</TruckData>
	<GameData Price="1">
		<AddonSlots Quantity="2" />
	</GameData>
	<PhysicsModel>
		<Body CenterOfMassOffset="(0; 0.5; 0)" Mass="900" />
	</PhysicsModel>
	<FuelMass>
		<Body Mass="100" />
	</FuelMass>
</Truck>"#;

/// Файл двигателей дерева теста.
const ENGINES: &str = r#"<EngineVariants>
	<Engine Name="engine_a" Torque="100" FuelConsumption="0.2" SomeHidden="1">
		<GameData Price="1000" />
	</Engine>
</EngineVariants>"#;

/// Файл коробок дерева теста.
const GEARBOXES: &str = r#"<GearboxVariants>
	<Gearbox DamageCapacity="120" FuelConsumption="1.8" SomeHidden="1">
		<GameData Price="1500" />
	</Gearbox>
</GearboxVariants>"#;

/// Файл подвесок дерева теста.
const SUSPENSIONS: &str = r#"<SuspensionSetVariants>
	<SuspensionSet DamageCapacity="120" SomeHidden="1">
		<Suspension Height="1.0" Strength="1.0" />
		<GameData Price="1500" />
	</SuspensionSet>
</SuspensionSetVariants>"#;

/// Файл лебёдок дерева теста.
const WINCHES: &str = r#"<WinchVariants>
	<Winch Length="14" StrengthMult="1.0" SomeHidden="1">
		<GameData Price="1000" />
	</Winch>
</WinchVariants>"#;

/// Файл колёс дерева теста.
const WHEELS: &str = r#"<TruckWheels BodyFriction="2" SomeHidden="1">
	<TruckTires>
		<TruckTire Name="tire_a">
			<GameData Price="7500" />
		</TruckTire>
	</TruckTires>
</TruckWheels>"#;

/// Установленный аддон дерева теста.
const ADDON: &str = r#"<TruckAddon>
	<TruckData RepairsCapacity="600" SomeHidden="1" />
	<GameData>
		<InstallSocket Type="SocketA" />
	</GameData>
</TruckAddon>"#;

/// Дерево игры с траком, прицепом, связанными документами и аддоном.
fn game(prefix: &str) -> TestGame {
	let game = TestGame::new(prefix);

	game.write("trucks", "truck_a", TRUCK);
	game.write("trucks/trailers", "trailer_a", TRAILER);
	game.write("engines", "engine_a", ENGINES);
	game.write("gearboxes", "gearbox_a", GEARBOXES);
	game.write("suspensions", "susp_a", SUSPENSIONS);
	game.write("winches", "winch_a", WINCHES);
	game.write("wheels", "wheels_a", WHEELS);
	game.write("trucks/addons", "addon_a", ADDON);

	game
}

/// Открытый основной документ тестового дерева.
fn open_truck(documents: &mut Documents, game: &TestGame, name: &str) -> DocumentInfo {
	documents
		.open(&game.files(), DocumentKind::Truck, name)
		.expect("открытие трака")
}

/// Пишет JSON-файл теста.
fn write_json(game: &TestGame, name: &str, value: &serde_json::Value) -> PathBuf {
	let path = game.root.join(name);

	fs::write(&path, serde_json::to_vec_pretty(value).expect("JSON теста")).expect("файл теста");

	path
}

#[test]
fn сканирует_несколько_файлов() {
	let game = TestGame::new("epf-scan");
	let path = write_json(
		&game,
		"two.epf",
		&serde_json::json!({
			"version": "4.0",
			"vehicles": [
				{
					"info": { "name": "a", "isTrailer": false },
					"exportedAt": "2026-12-06T12:00:00Z",
					"data": {
						"/Truck/TruckData": {
							"FuelCapacity": "200",
							"Responsiveness": "1.2"
						}
					},
					"actionsData": { "cranes": { "hasRUCrane": true } },
					"related": [
						{
							"kind": "engines",
							"name": "e",
							"archiveName": "[media]\\classes\\engines\\e.xml",
							"data": { "/EngineVariants/Engine": { "Torque": "1" } }
						}
					],
					"addons": [
						{
							"kind": "addon",
							"name": "x",
							"archiveName": "[media]\\classes\\trucks\\addons\\x.xml",
							"data": { "/TruckAddon/TruckData": { "RepairsCapacity": "1" } }
						}
					]
				},
				{
					"info": { "name": "a", "isTrailer": false },
					"data": { "/Truck/TruckData": { "FuelCapacity": "1" } }
				},
				{ "info": { "name": "b", "isTrailer": true }, "data": {} }
			]
		}),
	);
	let report = scan(std::slice::from_ref(&path));

	assert_eq!(report.files.len(), 1);
	assert_eq!(report.files[0].version.as_deref(), Some("4.0"));
	assert!(report.files[0].error.is_none());
	assert_eq!(report.files[0].entries.len(), 2, "дубликат info схлопнут");

	let first = &report.files[0].entries[0];

	assert_eq!(first.name, "a");
	assert_eq!(first.exported_at.as_deref(), Some("2026-12-06T12:00:00Z"));
	assert_eq!(first.selectors, 1);
	assert_eq!(first.attributes, 2);
	assert_eq!(first.actions, 1);
	assert_eq!(first.related, 1);
	assert_eq!(first.addons, 1);

	let second = &report.files[0].entries[1];

	assert_eq!(second.name, "b");
	assert!(second.is_trailer);
	assert_eq!(second.attributes, 0);
	assert_eq!(second.related, 0);
}

#[test]
fn сканирование_пропускает_битый_файл_и_чужую_версию() {
	let game = TestGame::new("epf-scan-errors");
	let broken = game.root.join("broken.epf");
	let old = write_json(
		&game,
		"old.epf",
		&serde_json::json!({ "version": "2.0", "vehicles": [] }),
	);

	fs::write(&broken, "{").expect("битый файл");

	let report = scan(&[broken, old.clone()]);

	assert_eq!(report.files.len(), 2);
	assert!(report.files[0].error.is_some());
	assert!(report.files[0].entries.is_empty());
	assert_eq!(report.files[1].version.as_deref(), Some("2.0"));
	assert!(report.files[1].error.is_some());
	assert!(report.files[1].entries.is_empty());
}

#[test]
fn читает_3_0_как_только_основной() {
	let game = TestGame::new("epf-legacy-read");
	let path = write_json(
		&game,
		"legacy.epf",
		&serde_json::json!({
			"version": "3.0",
			"info": [
				{ "name": "truck_a", "isTrailer": false },
				{ "name": "other", "isTrailer": false, "dlc": "dlc_1" }
			],
			"data": {
				"truck_a_default": {
					"/Truck/TruckData": { "FuelCapacity": "210" }
				},
				"other_dlc_1": { "/Truck/TruckData": { "FuelCapacity": "1" } }
			},
			"actionsData": {
				"truck_a_default": { "cranes": { "hasRUCrane": true } }
			}
		}),
	);
	let file = read(&path).expect("чтение 3.0");

	assert_eq!(file.version, VERSION);
	assert_eq!(file.vehicles.len(), 2);
	assert!(file.vehicles[0].related.is_empty());
	assert!(file.vehicles[0].addons.is_empty());
	assert!(file.vehicles[0].exported_at.is_none());
	assert_eq!(
		file.vehicles[0]
			.data
			.get("/Truck/TruckData")
			.and_then(|values| values.get("FuelCapacity"))
			.and_then(Value::as_str),
		Some("210")
	);
	assert!(file.vehicles[0].actions_data.contains_key("cranes"));
	assert_eq!(file.vehicles[1].info.dlc.as_deref(), Some("dlc_1"));
}

#[test]
fn экспорт_3_0_сохраняет_другие_автомобили() {
	let game = game("epf-legacy-export");
	let files = game.files();
	let mut documents = Documents::new();
	let main = open_truck(&mut documents, &game, "truck_a");
	let path = write_json(
		&game,
		"shared.epf",
		&serde_json::json!({
			"version": "3.0",
			"info": [{ "name": "other", "isTrailer": false }],
			"data": {
				"other_default": { "/Other": { "A": "1" } }
			},
			"actionsData": {}
		}),
	);
	let collected =
		crate::graph::collect_vehicle(&mut documents, &files, &main, EpfScope::default())
			.expect("сбор профиля");
	let mut file = read_optional(&path).expect("чтение совместимого файла");

	merge(&mut file, collected.vehicle, EpfScope::default());
	write_file(&path, &file).expect("запись файла");

	let file = read(&path).expect("повторное чтение");

	assert_eq!(file.version, VERSION);
	assert_eq!(file.vehicles.len(), 2);

	let other = file
		.vehicles
		.iter()
		.find(|vehicle| vehicle.info.name == "other")
		.expect("чужой профиль сохранён");

	assert_eq!(
		other
			.data
			.get("/Other")
			.and_then(|values| values.get("A"))
			.and_then(Value::as_str),
		Some("1")
	);

	let ours = file
		.vehicles
		.iter()
		.find(|vehicle| vehicle.info.name == "truck_a")
		.expect("экспортированный профиль");

	assert!(
		ours.data
			.get("/Truck/TruckData")
			.is_some_and(|values| values.contains_key("FuelCapacity"))
	);
}

#[test]
fn импорт_3_0_не_трогает_связанные() {
	let game = game("epf-legacy-import");
	let files = game.files();
	let mut documents = Documents::new();
	let main = open_truck(&mut documents, &game, "truck_a");
	let path = write_json(
		&game,
		"legacy.epf",
		&serde_json::json!({
			"version": "3.0",
			"info": [{ "name": "truck_a", "isTrailer": false }],
			"data": {
				"truck_a_default": {
					"/Truck/TruckData": { "FuelCapacity": "210" }
				}
			},
			"actionsData": {}
		}),
	);
	let before = fs::read(game.path("engines", "engine_a")).expect("файл двигателя");
	let file = read(&path).expect("чтение 3.0");
	let mut shared = crate::graph::SharedTracker::new();
	let applied = crate::graph::apply_vehicle(
		&mut documents,
		&files,
		&main,
		&file.vehicles[0],
		EpfScope::default(),
		&mut shared,
	)
	.expect("импорт");

	assert_eq!(applied.attributes, 1);
	assert_eq!(applied.related, 0);
	assert_eq!(documents.list().len(), 1, "граф не открывался");
	assert_eq!(
		fs::read(game.path("engines", "engine_a")).expect("файл двигателя"),
		before,
		"файл двигателя не изменился"
	);
	assert_eq!(
		documents
			.get(&main.doc_id)
			.expect("документ")
			.document()
			.element("Truck")
			.expect("Truck")
			.child("TruckData")
			.expect("TruckData")
			.attr_value("FuelCapacity")
			.as_deref(),
		Some("210")
	);
}

#[test]
fn экспорт_пишет_дату() {
	let game = game("epf-dates");
	let files = game.files();
	let mut documents = Documents::new();
	let main = open_truck(&mut documents, &game, "truck_a");
	let path = game.root.join("dates.epf");
	let collected =
		crate::graph::collect_vehicle(&mut documents, &files, &main, EpfScope::default())
			.expect("сбор профиля");
	let mut file = empty_file();

	merge(&mut file, collected.vehicle, EpfScope::default());
	write_file(&path, &file).expect("запись");

	let file = read(&path).expect("чтение");

	assert_eq!(file.vehicles.len(), 1);

	let vehicle = &file.vehicles[0];
	let exported_at = vehicle.exported_at.as_deref().expect("дата профиля");

	assert!(chrono::DateTime::parse_from_rfc3339(exported_at).is_ok());
	assert!(!vehicle.related.is_empty());
	assert!(!vehicle.addons.is_empty());

	for record in vehicle.related.iter().chain(vehicle.addons.iter()) {
		let date = record.exported_at.as_deref().expect("дата записи");

		assert!(chrono::DateTime::parse_from_rfc3339(date).is_ok());
	}

	// Частичный экспорт не трогает связанные записи: их даты остаются прежними.
	let old_date = "2020-01-01T00:00:00Z".to_owned();
	let mut old = read(&path).expect("чтение");

	for record in &mut old.vehicles[0].related {
		record.exported_at = Some(old_date.clone());
	}

	write_file(&path, &old).expect("запись старых дат");

	let partial = EpfScope {
		main: true,
		related: false,
		addons: false,
		actions: false,
	};
	let collected = crate::graph::collect_vehicle(&mut documents, &files, &main, partial)
		.expect("частичный сбор");
	let mut file = read_optional(&path).expect("чтение файла");

	merge(&mut file, collected.vehicle, partial);
	write_file(&path, &file).expect("запись");

	let file = read(&path).expect("чтение после частичного экспорта");

	for record in &file.vehicles[0].related {
		assert_eq!(
			record.exported_at.as_deref(),
			Some(old_date.as_str()),
			"старая дата сохранена"
		);
	}
}

#[test]
fn импорт_игнорирует_нередактируемые_поля() {
	let mut document = parse("<Truck><TruckData FuelCapacity=\"100\" /></Truck>").expect("трак");
	let data = SelectorData::from([
		(
			"/Truck/TruckData".to_owned(),
			AttributeData::from([
				("FuelCapacity".to_owned(), Value::String("200".to_owned())),
				("SomeHidden".to_owned(), Value::String("1".to_owned())),
			]),
		),
		(
			"/Truck/Missing".to_owned(),
			AttributeData::from([("Torque".to_owned(), Value::String("1".to_owned()))]),
		),
	]);
	let (applied, skipped) = apply_fields(&mut document, DocumentKind::Truck, &data);

	assert_eq!(applied, 1);
	assert_eq!(skipped, 2);
	assert_eq!(
		document
			.element("Truck")
			.and_then(|truck| truck.child("TruckData"))
			.and_then(|data| data.attr_value("FuelCapacity"))
			.as_deref(),
		Some("200")
	);
	assert!(
		document
			.element("Truck")
			.and_then(|truck| truck.child("TruckData"))
			.and_then(|data| data.attr_value("SomeHidden"))
			.is_none(),
		"нередактируемое поле не применено"
	);
}

#[test]
fn экспорт_пишет_только_редактируемые_поля() {
	let game = game("epf-editable");
	let files = game.files();
	let mut documents = Documents::new();
	let main = open_truck(&mut documents, &game, "truck_a");
	let collected =
		crate::graph::collect_vehicle(&mut documents, &files, &main, EpfScope::default())
			.expect("сбор профиля");
	let vehicle = collected.vehicle;

	assert!(
		vehicle
			.data
			.get("/Truck/TruckData")
			.is_some_and(|values| values.contains_key("FuelCapacity")),
		"редактируемое поле основного файла записано"
	);
	assert!(
		!vehicle
			.data
			.values()
			.any(|values| values.contains_key("SomeHidden")),
		"скрытый атрибут основного файла не записан"
	);
	assert!(
		!vehicle
			.data
			.values()
			.any(|values| values.contains_key("Socket")),
		"сокеты не записаны"
	);

	let engine = vehicle
		.related
		.iter()
		.find(|record| record.kind == DocumentKind::Engines)
		.expect("двигатель в графе");

	assert!(
		engine
			.data
			.get("/EngineVariants/Engine")
			.is_some_and(|values| values.contains_key("Torque"))
	);
	assert!(
		!engine
			.data
			.values()
			.any(|values| values.contains_key("SomeHidden"))
	);

	let addon = vehicle
		.addons
		.iter()
		.find(|record| record.name == "addon_a")
		.expect("аддон в графе");

	assert!(
		addon
			.data
			.get("/TruckAddon/TruckData")
			.is_some_and(|values| values.contains_key("RepairsCapacity"))
	);
}

#[test]
fn экспорт_заменяет_запись_автомобиля() {
	let game = game("epf-replace");
	let files = game.files();
	let mut documents = Documents::new();
	let main = open_truck(&mut documents, &game, "truck_a");
	let path = write_json(
		&game,
		"existing.epf",
		&serde_json::json!({
			"version": "4.0",
			"vehicles": [
				{
					"info": { "name": "truck_a", "isTrailer": false },
					"exportedAt": "2020-01-01T00:00:00Z",
					"data": {
						"/Truck/TruckData": {
							"FuelCapacity": "1",
							"SomeHidden": "1"
						}
					}
				},
				{
					"info": { "name": "other", "isTrailer": false },
					"data": { "/Other": { "A": "1" } }
				}
			]
		}),
	);
	let collected =
		crate::graph::collect_vehicle(&mut documents, &files, &main, EpfScope::default())
			.expect("сбор профиля");
	let mut file = read_optional(&path).expect("чтение файла");

	merge(&mut file, collected.vehicle, EpfScope::default());
	write_file(&path, &file).expect("запись");

	let file = read(&path).expect("чтение после экспорта");

	assert_eq!(file.vehicles.len(), 2, "чужие профили сохранены");

	let ours = file
		.vehicles
		.iter()
		.find(|vehicle| vehicle.info.name == "truck_a")
		.expect("профиль трака");
	let data = ours.data.get("/Truck/TruckData").expect("TruckData");

	assert!(data.contains_key("FuelCapacity"));
	assert!(!data.contains_key("SomeHidden"), "лишние атрибуты исчезли");

	let other = file
		.vehicles
		.iter()
		.find(|vehicle| vehicle.info.name == "other")
		.expect("чужой профиль");

	assert_eq!(
		other
			.data
			.get("/Other")
			.and_then(|values| values.get("A"))
			.and_then(Value::as_str),
		Some("1")
	);
}

#[test]
fn экспорт_прицепа() {
	let game = game("epf-trailer");
	let files = game.files();
	let mut documents = Documents::new();
	let main = documents
		.open(&files, DocumentKind::Trailer, "trailer_a")
		.expect("открытие прицепа");
	let collected =
		crate::graph::collect_vehicle(&mut documents, &files, &main, EpfScope::default())
			.expect("сбор профиля");
	let vehicle = collected.vehicle;

	assert!(!vehicle.data.is_empty());
	assert!(vehicle.actions_data.is_empty(), "у прицепа действий нет");
	assert!(vehicle.related.is_empty());
	assert!(vehicle.addons.is_empty());

	let rules = crate::editable::rules(DocumentKind::Trailer).expect("правила");

	for (selector, values) in &vehicle.data {
		for attribute in values.keys() {
			assert!(
				allows(rules, selector, attribute),
				"в data попало нередактируемое поле {selector}/{attribute}"
			);
		}
	}
	assert!(
		vehicle
			.data
			.get("/Truck/TruckData")
			.is_some_and(|values| values.contains_key("FuelCapacity"))
	);
}

#[test]
fn пустой_состав_отвергается() {
	let game = game("epf-empty-scope");
	let files = game.files();
	let mut documents = Documents::new();
	let main = open_truck(&mut documents, &game, "truck_a");
	let empty = EpfScope {
		main: false,
		related: false,
		addons: false,
		actions: false,
	};

	assert!(matches!(
		crate::graph::collect_vehicle(&mut documents, &files, &main, empty),
		Err(EpfError::EmptyScope)
	));

	let file = empty_file();

	assert!(matches!(
		crate::graph::apply_vehicle(
			&mut documents,
			&files,
			&main,
			&file.vehicles.first().cloned().unwrap_or_default(),
			empty,
			&mut crate::graph::SharedTracker::new(),
		),
		Err(EpfError::EmptyScope)
	));
}

#[test]
fn разделы_состава_независимы() {
	let game = game("epf-scope-parts");
	let files = game.files();
	let mut documents = Documents::new();
	let main = open_truck(&mut documents, &game, "truck_a");
	let sections = [
		EpfScope {
			main: false,
			related: true,
			addons: false,
			actions: false,
		},
		EpfScope {
			main: false,
			related: false,
			addons: true,
			actions: false,
		},
		EpfScope {
			main: false,
			related: false,
			addons: false,
			actions: true,
		},
	];

	for scope in sections {
		let vehicle = crate::graph::collect_vehicle(&mut documents, &files, &main, scope)
			.expect("сбор профиля")
			.vehicle;

		assert!(vehicle.data.is_empty(), "основной файл не выбран");
		assert_eq!(
			vehicle.actions_data.is_empty(),
			!scope.actions,
			"действия следуют своему разделу"
		);
		assert_eq!(
			vehicle.related.is_empty(),
			!scope.related,
			"связанные следуют своему разделу"
		);
		assert_eq!(
			vehicle.addons.is_empty(),
			!scope.addons,
			"аддоны следуют своему разделу"
		);

		if scope.related {
			assert!(!vehicle.related.is_empty());
		}

		if scope.addons {
			assert!(!vehicle.addons.is_empty());
		}

		if scope.actions {
			assert!(!vehicle.actions_data.is_empty());
		}
	}
}

/// Образец документа, покрывающий все правила таблицы вида.
fn sample(kind: DocumentKind) -> &'static str {
	match kind {
		DocumentKind::Truck => {
			r#"<Truck>
	<TruckData Responsiveness="0.3" BackSteerSpeed="0.02" SteerSpeed="0.03"
		DiffLockType="Always" EngineStartDelay="0.8" ExhaustStartTime="0.9"
		FuelCapacity="200">
		<Winch Length="14" StrengthMult="1.0" />
		<Wheels><Wheel Torque="default" SteeringAngle="0" /></Wheels>
		<ExtraWheels><Wheel Torque="default" SteeringAngle="0" /></ExtraWheels>
		<CompatibleWheels Scale="1.0" />
		<FuelTank DamageCapacity="200" />
	</TruckData>
	<GameData Country="RU" Price="100" UnlockByExploration="false" UnlockByRank="1">
		<UiDesc UiName="UI_TRUCK" UiDesc="UI_TRUCK_DESC" />
	</GameData>
	<PhysicsModel><Body CenterOfMassOffset="(0; 0; 0)" /></PhysicsModel>
</Truck>"#
		}
		DocumentKind::Trailer => {
			r#"<Truck Type="Trailer">
	<TruckData FuelCapacity="10" WaterCapacity="1" RepairsCapacity="1"
		WheelRepairsCapacity="1">
		<Wheels><Wheel SuspensionHeight="0.1" SuspensionStrength="0.3" /></Wheels>
	</TruckData>
	<GameData Price="1"><AddonSlots Quantity="2" /></GameData>
	<PhysicsModel><Body CenterOfMassOffset="(0; 0; 0)" Mass="900" /></PhysicsModel>
	<FuelMass><Body Mass="100" /></FuelMass>
</Truck>"#
		}
		DocumentKind::Engines => {
			r#"<EngineVariants><Engine
	DamageCapacity="1" CriticalDamageThreshold="1" DamagedConsumptionModifier="1"
	EngineResponsiveness="1" FuelConsumption="1" Torque="1"
	DamagedMinTorqueMultiplier="1" DamagedMaxTorqueMultiplier="1"
	BrakesDelay="1" MaxDeltaAngVel="1">
	<GameData Price="1" UnlockByExploration="false" UnlockByRank="1" />
</Engine></EngineVariants>"#
		}
		DocumentKind::Gearboxes => {
			r#"<GearboxVariants><Gearbox
	AWDConsumptionModifier="1" CriticalDamageThreshold="1" DamageCapacity="1"
	DamagedConsumptionModifier="1" FuelConsumption="1" IdleFuelModifier="1"
	MinBreakFreq="1" MaxBreakFreq="1">
	<Gear AngVel="1" FuelModifier="1" />
	<GameData Price="1" UnlockByExploration="false" UnlockByRank="1">
		<GearboxParams IsHighGearExists="false" IsLowerPlusGearExists="false"
			IsLowerGearExists="false" IsManualLowGear="false"
			IsLowerMinusGearExists="false" />
	</GameData>
</Gearbox></GearboxVariants>"#
		}
		DocumentKind::Suspensions => {
			r#"<SuspensionSetVariants><SuspensionSet
	DamageCapacity="1" CriticalDamageThreshold="1" BrokenWheelDamageMultiplier="1">
	<Suspension Height="1" Strength="1" Damping="1" SuspensionMin="1"
		SuspensionMax="1" BrokenSuspensionMax="1" />
	<GameData Price="1" UnlockByExploration="false" UnlockByRank="1" />
</SuspensionSet></SuspensionSetVariants>"#
		}
		DocumentKind::Winches => {
			r#"<WinchVariants><Winch Length="1" StrengthMult="1"
	IsEngineIgnitionRequired="false">
	<GameData Price="1" UnlockByExploration="false" UnlockByRank="1" />
</Winch></WinchVariants>"#
		}
		DocumentKind::Wheels => {
			r#"<TruckWheels BodyFriction="1" BodyFrictionAsphalt="1"
	SubstanceFriction="1" IsIgnoreIce="false">
	<TruckTires><TruckTire Name="tire_a">
		<GameData Price="1" UnlockByExploration="false" UnlockByRank="1" />
	</TruckTire></TruckTires>
</TruckWheels>"#
		}
		DocumentKind::Addon => {
			r#"<TruckAddon><TruckData FuelCapacity="1"
	WaterCapacity="1" RepairsCapacity="1" WheelRepairsCapacity="1" /></TruckAddon>"#
		}
		DocumentKind::Wheel => "<TruckWheel />",
	}
}

#[test]
fn merge_схлопывает_дубликаты_профиля() {
	let info = EpfInfo {
		name: "truck_a".to_owned(),
		is_trailer: false,
		dlc: None,
		mod_name: None,
	};
	let vehicle = |fuel: &str| EpfVehicle {
		info: info.clone(),
		exported_at: Some("2026-12-06T12:00:00Z".to_owned()),
		data: SelectorData::from([(
			"/Truck/TruckData".to_owned(),
			AttributeData::from([("FuelCapacity".to_owned(), Value::String(fuel.to_owned()))]),
		)]),
		..EpfVehicle::default()
	};
	let other = EpfInfo {
		name: "other".to_owned(),
		is_trailer: false,
		dlc: None,
		mod_name: None,
	};
	let mut file = EpfFile {
		version: LEGACY_VERSION.to_owned(),
		vehicles: vec![
			vehicle("1"),
			EpfVehicle {
				info: other.clone(),
				..EpfVehicle::default()
			},
			vehicle("2"),
		],
	};

	merge(&mut file, vehicle("3"), EpfScope::default());

	assert_eq!(file.version, VERSION);
	assert_eq!(file.vehicles.len(), 2, "дубликаты схлопнуты");
	assert_eq!(file.vehicles[0].info, info);
	assert_eq!(file.vehicles[1].info, other, "порядок чужого профиля");
	assert_eq!(
		file.vehicles[0]
			.data
			.get("/Truck/TruckData")
			.and_then(|values| values.get("FuelCapacity"))
			.and_then(Value::as_str),
		Some("3"),
		"побеждает новый профиль"
	);
}

#[test]
fn find_item_ищет_профиль_по_имени_и_моду() {
	let info = EpfInfo {
		name: "truck_a".to_owned(),
		is_trailer: false,
		dlc: Some("dlc_1".to_owned()),
		mod_name: None,
	};
	let file = EpfFile {
		version: VERSION.to_owned(),
		vehicles: vec![EpfVehicle {
			info: info.clone(),
			..EpfVehicle::default()
		}],
	};

	let found = find_item(&file, "truck_a", DocumentKind::Truck, None).expect("профиль");

	assert_eq!(found.info, info);
	assert!(find_item(&file, "truck_a", DocumentKind::Trailer, None).is_none());
	assert!(find_item(&file, "other", DocumentKind::Truck, None).is_none());
	assert!(find_item(&file, "truck_a", DocumentKind::Wheels, None).is_none());
}

#[test]
fn экспорт_покрывает_поля_таблицы() {
	let kinds = [
		DocumentKind::Truck,
		DocumentKind::Trailer,
		DocumentKind::Engines,
		DocumentKind::Gearboxes,
		DocumentKind::Suspensions,
		DocumentKind::Winches,
		DocumentKind::Wheels,
		DocumentKind::Addon,
	];

	for kind in kinds {
		let document = parse(sample(kind)).expect("образец документа");
		let data = collect_fields(&document, kind);
		let rules = crate::editable::rules(kind).expect("правила вида");

		assert!(!data.is_empty(), "{kind:?}: поля не собраны");

		for rule in rules {
			let found = match rule.path {
				FieldPath::Any => data
					.values()
					.any(|values| values.contains_key(rule.attribute)),
				FieldPath::Prefix(path) | FieldPath::Exact(path) => data
					.get(path)
					.is_some_and(|values| values.contains_key(rule.attribute)),
			};

			assert!(found, "{kind:?}: поле {} не попало в data", rule.attribute);
		}
	}
}
