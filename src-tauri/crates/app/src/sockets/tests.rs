//! Тесты модуля `sockets`: сокеты, колёса и аддоны вне интерфейса.
//!
//! Фикстуры синтетические: каталог `initialpak/` в CI отсутствует.

use std::fs;

use crate::documents::{DocumentKind, Documents};
use crate::game::AddonFile as GameAddonFile;
use crate::test_support::TestGame;
use crate::texts::GameTexts;
use sxmle_domain::xml::resolve;

use super::*;

/// Трак с простыми сокетами, колёсами и аддонами.
const TRUCK: &str = r#"<Truck>
	<TruckData>
		<EngineSocket Type="engine_old" Default="e_old" />
		<GearboxSocket Type="gearbox_old" />
		<SuspensionSocket Type="suspension_old" />
		<WinchUpgradeSocket Type="winch_old" />
		<Wheels DefaultWheelType="wheels_a">
			<Wheel Type="wheel_front" Pos="(0; 1; 0)" />
		</Wheels>
		<CompatibleWheels Type="wheels_a" Scale="1" />
		<CompatibleWheels Type="wheels_b" Scale="1" />
	</TruckData>
	<GameData>
		<UiDesc UiName="UI_ANK" />
		<AddonSockets>
			<Socket Names="BumperSocket, OtherSocket" Offset="(0; 0; 0)" />
			<Socket Names="TrailerSocket" NamesBlock="BumperSocket, FuelTank" />
		</AddonSockets>
	</GameData>
</Truck>
"#;

/// Синтетическое дерево игры: трак, файлы-кандидаты и аддоны.
fn game() -> TestGame {
	let game = TestGame::new("sockets");

	game.write("trucks", "ank_mk38", TRUCK);
	game.write(
		"engines",
		"engine_old",
		"<EngineVariants><Engine Name=\"e_old\" Torque=\"120000\"><GameData Price=\"100\" /></Engine></EngineVariants>",
	);
	game.write(
		"engines",
		"engine_new",
		"<EngineVariants><Engine Name=\"e_new\" Torque=\"150000\"><GameData Price=\"200\" /></Engine></EngineVariants>",
	);
	game.write(
		"gearboxes",
		"gearbox_old",
		"<GearboxVariants><Gearbox Name=\"g_old\" DamageCapacity=\"120\" /></GearboxVariants>",
	);
	game.write(
		"suspensions",
		"suspension_old",
		"<SuspensionSetVariants><SuspensionSet Name=\"s_old\" /></SuspensionSetVariants>",
	);
	game.write(
		"winches",
		"winch_old",
		"<WinchVariants><Winch Name=\"w_old\" Length=\"14\" /></WinchVariants>",
	);
	game.write(
		"wheels",
		"wheels_a",
		"<TruckWheels Radius=\"0.55\" Width=\"0.4\"><TruckTires><TruckTire Name=\"tire_a\"><GameData Price=\"50\" /></TruckTire></TruckTires></TruckWheels>",
	);
	game.write(
		"wheels",
		"wheels_b",
		"<TruckWheels Radius=\"0.6\" Width=\"0.45\" />",
	);
	game.write(
		"wheels",
		"wheels_c",
		"<TruckWheels Radius=\"0.65\" Width=\"0.5\" />",
	);
	game.write(
		"wheels",
		"wheel_rear",
		"<TruckWheel Mass=\"50\" Radius=\"0.5\" Width=\"0.4\" />",
	);
	game.write(
		"trucks/addons",
		"fuel_tank_extra",
		"<TruckAddon><GameData Price=\"1500\"><UiDesc UiName=\"UI_FUEL_TANK\" /><InstallSocket Type=\"BumperSocket\" /></GameData></TruckAddon>",
	);
	game.write(
		"trucks/addons",
		"other_addon",
		"<TruckAddon><GameData Price=\"700\"><InstallSocket Type=\"OtherSocket\" /></GameData></TruckAddon>",
	);

	game
}

/// Аддон-описание для сценария установки.
fn addon_file(name: &str, install_type: Option<&str>) -> GameAddonFile {
	GameAddonFile {
		name: name.to_owned(),
		path: format!("trucks/addons/{name}.xml"),
		archive_name: format!("[media]\\classes\\trucks\\addons\\{name}.xml"),
		ui_name: None,
		install_type: install_type.map(str::to_owned),
		tuning: false,
		installed: false,
		dlc: None,
		mod_name: None,
	}
}

/// Открывает документ трака в отдельном реестре.
fn open_truck(game: &TestGame, name: &str) -> (GameFiles, Documents, String) {
	let files = game.files();
	let mut documents = Documents::new();
	let info = documents
		.open(&files, DocumentKind::Truck, name)
		.expect("документ трака");

	(files, documents, info.doc_id)
}

/// Эффективный вид документа.
fn view_of(documents: &Documents, doc_id: &str) -> XmlDocument {
	documents
		.get(doc_id)
		.expect("открытый документ")
		.view()
		.clone()
}

/// Применяет сценарий к реальному дереву открытого документа.
fn edit_with<T>(
	documents: &mut Documents,
	doc_id: &str,
	apply: impl FnOnce(&mut XmlDocument, &XmlDocument) -> Result<T, SocketError>,
) -> Result<T, SocketError> {
	let view = view_of(documents, doc_id);
	let mut outcome = None;

	documents
		.edit(doc_id, |tree| {
			let result = apply(tree, &view);

			outcome = Some(result);

			1
		})
		.expect("мутация");

	outcome.expect("сценарий")
}

#[test]
fn инвентарь_перечисляет_сокеты_с_ref() {
	let game = game();
	let files = game.files();
	let document = files
		.read_document(&game.path("trucks", "ank_mk38"))
		.expect("трак");
	let entries = inventory(&document).expect("инвентарь");
	let references: Vec<&str> = entries
		.iter()
		.map(|entry| entry.reference.as_str())
		.collect();

	assert_eq!(
		references,
		[
			"engine",
			"gearbox",
			"suspension",
			"winch",
			"addonSockets[0].sockets[0]",
			"addonSockets[0].sockets[1]",
		]
	);
	assert_eq!(entries[0].types, ["engine_old"]);
	assert_eq!(entries[1].types, ["gearbox_old"]);
	assert_eq!(entries[2].types, ["suspension_old"]);
	assert_eq!(entries[3].types, ["winch_old"]);
	assert_eq!(entries[4].types, ["BumperSocket", "OtherSocket"]);
	assert_eq!(entries[4].offset.as_deref(), Some("(0; 0; 0)"));
	assert_eq!(
		entries
			.iter()
			.filter(|entry| entry.kind == SocketKind::Addon)
			.count(),
		2
	);
}

#[test]
fn заменяет_тип_сокета_и_проверяет_файл() {
	let game = game();
	let files = game.files();
	let path = game.path("trucks", "ank_mk38");
	let mut document = files.read_document(&path).expect("трак");
	let view = document.clone();
	let result = set_socket(&mut document, &view, &files, "engine", "engine_new").expect("замена");

	assert!(result.changed);
	assert_eq!(result.from.as_deref(), Some("engine_old"));
	assert_eq!(result.to, "engine_new");
	assert_eq!(
		result.file.as_deref(),
		Some("[media]\\classes\\engines\\engine_new.xml")
	);
	assert_eq!(
		resolve(&document, "/Truck/TruckData/EngineSocket")
			.expect("сокет")
			.attr_value("Type")
			.as_deref(),
		Some("engine_new")
	);

	// Повторная запись того же значения идемпотентна.
	let view = document.clone();
	let again = set_socket(&mut document, &view, &files, "engine", "engine_new").expect("повтор");

	assert!(!again.changed);

	// Несуществующий файл-кандидат отвергается с ближайшими именами.
	let error = set_socket(&mut document, &view, &files, "engine", "engine_missing")
		.expect_err("нет файла");

	match error {
		SocketError::FileMissing {
			folder, ref valid, ..
		} => {
			assert_eq!(folder, "engines");
			assert!(valid.contains(&"engine_new".to_owned()));
		}
		other => panic!("ожидалась FileMissing, получено {other:?}"),
	}

	// Сокет аддонов в set_socket не принимается.
	assert!(matches!(
		set_socket(
			&mut document,
			&view,
			&files,
			"addonSockets[0].sockets[0]",
			"engine_new"
		),
		Err(SocketError::UnknownSocket { .. })
	));
}

#[test]
fn пишет_ссылку_на_файл_мода() {
	let game = TestGame::new("sockets-mod-reference");

	game.write("trucks", "truck", TRUCK);

	let engines = game.root.join("mods/mrb/classes/engines");
	let wheels = game.root.join("mods/mrb/classes/wheels");

	fs::create_dir_all(&engines).expect("каталог двигателей мода");
	fs::write(
		engines.join("e_mod.xml"),
		"<EngineVariants><Engine Name=\"e_mod\" Torque=\"1\" /></EngineVariants>",
	)
	.expect("двигатель мода");
	fs::create_dir_all(&wheels).expect("каталог колёс мода");
	fs::write(wheels.join("wheels_mod.xml"), "<TruckWheels />").expect("колёса мода");
	fs::create_dir_all(game.root.join("jsons")).expect("каталог jsons");
	fs::write(
		game.root.join("jsons/mods.json"),
		concat!(
			r#"[{"fileName":"pc.pak","name":"mrb","#,
			r#""path":"C:/Mods/.modio/mods/3280471/pc.pak"}]"#,
		),
	)
	.expect("mods.json");

	let (files, mut documents, doc_id) = open_truck(&game, "truck");
	let socket = edit_with(&mut documents, &doc_id, |tree, view| {
		set_socket(tree, view, &files, "engine", "e_mod/3280471")
	})
	.expect("замена сокета");

	assert_eq!(socket.to, "e_mod/3280471");
	assert_eq!(
		socket.file.as_deref(),
		Some("classes\\engines\\e_mod.xml"),
		"файл мода, а не основной игры"
	);

	let wheels = edit_with(&mut documents, &doc_id, |tree, view| {
		set_wheels(
			tree,
			view,
			&files,
			&WheelsRequest {
				add: vec!["wheels_mod/3280471".to_owned()],
				..WheelsRequest::default()
			},
		)
	})
	.expect("добавление колёс");

	assert!(
		wheels
			.compatible
			.iter()
			.any(|wheel| wheel.r#type == "wheels_mod/3280471")
	);
}

#[test]
fn каталог_адресует_файл_чужого_мода_по_идентификатору() {
	let game = TestGame::new("sockets-mod-reference-available");
	let engines = game.root.join("mods/mrb/classes/engines");

	fs::create_dir_all(&engines).expect("каталог двигателей мода");
	fs::write(
		engines.join("e_mod.xml"),
		"<EngineVariants><Engine Name=\"e_mod\" Torque=\"1\" /></EngineVariants>",
	)
	.expect("двигатель мода");
	fs::create_dir_all(game.root.join("jsons")).expect("каталог jsons");
	fs::write(
		game.root.join("jsons/mods.json"),
		concat!(
			r#"[{"fileName":"pc.pak","name":"mrb","#,
			r#""path":"C:/Mods/.modio/mods/3280471/pc.pak"}]"#,
		),
	)
	.expect("mods.json");

	let files = game.files();
	let texts = GameTexts::default();
	let items = available(&files, &texts, AvailableKind::Engines, None, None);

	assert_eq!(items.len(), 1);
	assert_eq!(items[0].name, "e_mod/3280471");
}

#[test]
fn каталог_не_предлагает_чужой_мод_без_идентификатора() {
	// У мода без `.modio/mods/<id>` ссылки нет, а простое имя в чужом контексте
	// нашло бы другой файл или не нашлось вовсе — кандидат не предлагается.
	let game = TestGame::new("sockets-orphan-mod");
	let engines = game.root.join("mods/orphan/classes/engines");

	fs::create_dir_all(&engines).expect("каталог двигателей мода");
	fs::write(
		engines.join("e_orphan.xml"),
		"<EngineVariants><Engine Name=\"e_orphan\" Torque=\"1\" /></EngineVariants>",
	)
	.expect("двигатель мода");

	let texts = GameTexts::default();
	let foreign = available(&game.files(), &texts, AvailableKind::Engines, None, None);

	assert!(
		foreign.is_empty(),
		"значение не разрешается — кандидат не предлагается"
	);

	// В контексте самого мода обычное имя правильно и предлагается.
	let own = available(
		&game.files_in("orphan"),
		&texts,
		AvailableKind::Engines,
		None,
		None,
	);

	assert_eq!(own.len(), 1);
	assert_eq!(own[0].name, "e_orphan");
}

#[test]
fn материализует_унаследованный_сокет() {
	let game = TestGame::new("sockets-parent");
	game.write(
		"trucks",
		"parent_truck",
		r#"<Truck>
	<TruckData FuelCapacity="100">
		<EngineSocket Type="engine_old" Default="e_old" />
	</TruckData>
</Truck>"#,
	);
	game.write(
		"trucks",
		"child_truck",
		"<_parent File=\"parent_truck\" />\r\n<Truck><TruckData /></Truck>",
	);
	game.write(
		"engines",
		"engine_new",
		"<EngineVariants><Engine Name=\"e_new\" Torque=\"150000\" /></EngineVariants>",
	);

	let (files, mut documents, doc_id) = open_truck(&game, "child_truck");

	// В реальном дереве сокета нет: он унаследован.
	assert!(
		resolve(
			documents.get(&doc_id).expect("документ").document(),
			"/Truck/TruckData/EngineSocket"
		)
		.is_err()
	);

	let result = edit_with(&mut documents, &doc_id, |tree, view| {
		set_socket(tree, view, &files, "engine", "engine_new")
	})
	.expect("сценарий");

	assert!(result.changed);

	let document = documents.get(&doc_id).expect("документ");
	let socket = resolve(document.document(), "/Truck/TruckData/EngineSocket")
		.expect("ветка материализована");

	assert_eq!(socket.attr_value("Type").as_deref(), Some("engine_new"));
	assert_eq!(
		socket.attr_value("Default"),
		None,
		"остальные значения не материализуются, а продолжают наследоваться"
	);

	let socket = resolve(document.view(), "/Truck/TruckData/EngineSocket").expect("сокет вида");

	assert_eq!(socket.attr_value("Type").as_deref(), Some("engine_new"));
	assert_eq!(socket.attr_value("Default").as_deref(), Some("e_old"));
}

#[test]
fn наследованное_поле_материализуется_при_записи() {
	let game = TestGame::new("sockets-set-fields");
	game.write(
		"trucks",
		"parent_truck",
		r#"<Truck><TruckData FuelCapacity="100" /></Truck>"#,
	);
	game.write(
		"trucks",
		"child_truck",
		"<_parent File=\"parent_truck\" />\r\n<Truck />",
	);

	let (_, mut documents, doc_id) = open_truck(&game, "child_truck");

	// Это часть сценария `sxmle_set_fields`: правка унаследованного поля
	// материализует ветку в реальном дереве.
	let result = documents
		.set_attr(&doc_id, 0, "/Truck/TruckData", "FuelCapacity", Some("200"))
		.expect("правка");

	assert_eq!(result.revision, 1);

	let document = documents.get(&doc_id).expect("документ");
	let data = resolve(document.document(), "/Truck/TruckData").expect("ветка");

	assert_eq!(data.attr_value("FuelCapacity").as_deref(), Some("200"));
	assert_eq!(
		resolve(document.view(), "/Truck/TruckData")
			.expect("вид")
			.attr_value("FuelCapacity")
			.as_deref(),
		Some("200")
	);
}

#[test]
fn меняет_колёса_и_совместимость() {
	let game = game();
	let files = game.files();
	let path = game.path("trucks", "ank_mk38");
	let mut document = files.read_document(&path).expect("трак");
	let view = document.clone();
	let request = WheelsRequest {
		default: Some("wheels_b".to_owned()),
		add: vec!["wheels_c".to_owned()],
		remove: vec!["wheels_a".to_owned()],
		entry: None,
	};
	let result = set_wheels(&mut document, &view, &files, &request).expect("колёса");

	assert!(result.changed);
	assert_eq!(result.default.as_deref(), Some("wheels_b"));
	assert_eq!(
		result
			.compatible
			.iter()
			.map(|wheel| wheel.r#type.as_str())
			.collect::<Vec<_>>(),
		["wheels_b", "wheels_c"]
	);

	let data = resolve(&document, "/Truck/TruckData").expect("TruckData");
	let default = data
		.child("Wheels")
		.expect("Wheels")
		.attr_value("DefaultWheelType");

	assert_eq!(default.as_deref(), Some("wheels_b"));

	let types: Vec<String> = data
		.children_named("CompatibleWheels")
		.filter_map(|element| element.attr_value("Type"))
		.collect();

	assert_eq!(types, ["wheels_b", "wheels_c"]);

	// Удаление текущего DefaultWheelType запрещено.
	let view = document.clone();
	let request = WheelsRequest {
		remove: vec!["wheels_b".to_owned()],
		..WheelsRequest::default()
	};

	assert!(matches!(
		set_wheels(&mut document, &view, &files, &request),
		Err(SocketError::DefaultWheelRemoval { .. })
	));

	// Несуществующий набор колёс отвергается.
	let request = WheelsRequest {
		add: vec!["wheels_missing".to_owned()],
		..WheelsRequest::default()
	};

	assert!(matches!(
		set_wheels(&mut document, &view, &files, &request),
		Err(SocketError::FileMissing { .. })
	));
}

#[test]
fn wheel_entry_добавляет_элемент_и_идемпотентен() {
	let game = game();
	let files = game.files();
	let path = game.path("trucks", "ank_mk38");
	let mut document = files.read_document(&path).expect("трак");
	let view = document.clone();
	let entry = WheelEntry {
		r#type: "wheel_rear".to_owned(),
		pos: Some("(0; -1; 0)".to_owned()),
		right_side: Some(true),
		location: Some("rear".to_owned()),
		suspension_height: Some(0.15),
		..WheelEntry::default()
	};
	let request = WheelsRequest {
		entry: Some(entry),
		..WheelsRequest::default()
	};
	let result = set_wheels(&mut document, &view, &files, &request).expect("колесо");

	assert!(result.changed);

	let count = resolve(&document, "/Truck/TruckData/Wheels")
		.expect("Wheels")
		.children_named("Wheel")
		.count();

	assert_eq!(count, 2, "добавлен второй элемент Wheel");

	let added = resolve(&document, "/Truck/TruckData/Wheels")
		.expect("Wheels")
		.children_named("Wheel")
		.find(|wheel| wheel.attr_value("Type").as_deref() == Some("wheel_rear"))
		.expect("добавленный элемент")
		.clone();

	assert_eq!(added.attr_value("Pos").as_deref(), Some("(0; -1; 0)"));
	assert_eq!(added.attr_value("RightSide").as_deref(), Some("true"));
	assert_eq!(added.attr_value("Location").as_deref(), Some("rear"));
	assert_eq!(
		added.attr_value("SuspensionHeight").as_deref(),
		Some("0.15")
	);

	// Повторное добавление того же элемента ничего не меняет.
	let view = document.clone();
	let result = set_wheels(&mut document, &view, &files, &request).expect("повтор");

	assert!(!result.changed, "wheelEntry идемпотентен");
}

#[test]
fn install_addon_добавляет_тип_и_идемпотентен() {
	let game = game();
	let files = game.files();
	let path = game.path("trucks", "ank_mk38");
	let mut document = files.read_document(&path).expect("трак");
	let view = document.clone();
	let addon = addon_file("fuel_tank_extra", Some("FuelTank"));
	let result = install_addon(&mut document, &view, &addon, None).expect("установка");

	assert!(result.changed);
	assert_eq!(result.install_type, "FuelTank");
	assert_eq!(result.reference, "addonSockets[0].sockets[0]");
	assert!(result.names.contains(&"FuelTank".to_owned()));
	assert!(result.names.contains(&"BumperSocket".to_owned()));

	let socket = resolve(&document, "/Truck/GameData/AddonSockets[0]/Socket[0]").expect("сокет");

	assert!(names(socket, "Names").contains(&"FuelTank".to_owned()));

	let view = document.clone();
	let again = install_addon(&mut document, &view, &addon, None).expect("повтор");

	assert!(!again.changed, "установка идемпотентна");
	assert_eq!(again.names, result.names);
}

#[test]
fn install_addon_выбирает_сокет_и_проверяет_тип() {
	let game = game();
	let files = game.files();
	let path = game.path("trucks", "ank_mk38");
	let mut document = files.read_document(&path).expect("трак");
	let view = document.clone();

	// Тип уже принимается первым сокетом: аддон считается установленным.
	let installed = addon_file("other_addon", Some("OtherSocket"));
	let result = install_addon(&mut document, &view, &installed, None).expect("установлен");

	assert!(!result.changed);
	assert_eq!(result.reference, "addonSockets[0].sockets[0]");

	// Явный сокет получает тип, даже если раньше его не принимал.
	let result = install_addon(
		&mut document,
		&view,
		&installed,
		Some("addonSockets[0].sockets[1]"),
	)
	.expect("явный сокет");

	assert!(result.changed);
	assert_eq!(result.reference, "addonSockets[0].sockets[1]");
	assert!(result.names.contains(&"OtherSocket".to_owned()));

	// Неизвестный ref отвергается со списком существующих.
	let error = install_addon(
		&mut document,
		&view,
		&installed,
		Some("addonSockets[9].sockets[0]"),
	)
	.expect_err("чужой сокет");

	assert!(matches!(error, SocketError::SocketNotFound { .. }));

	// Аддон без InstallSocket не устанавливается.
	let no_socket = addon_file("fuel_tank_extra", None);

	assert!(matches!(
		install_addon(&mut document, &view, &no_socket, None),
		Err(SocketError::AddonWithoutSocket { .. })
	));
}

#[test]
fn унаследованный_сокет_материализуется_при_установке_аддона() {
	let game = TestGame::new("sockets-addon-parent");
	game.write(
		"trucks",
		"parent_truck",
		r#"<Truck>
	<TruckData />
	<GameData>
		<AddonSockets>
			<Socket Names="BumperSocket, OtherSocket" Offset="(0; 0; 0)" />
		</AddonSockets>
	</GameData>
</Truck>"#,
	);
	game.write(
		"trucks",
		"child_truck",
		"<_parent File=\"parent_truck\" />\r\n<Truck><TruckData /></Truck>",
	);

	let (_, mut documents, doc_id) = open_truck(&game, "child_truck");
	let addon = addon_file("fuel_tank_extra", Some("FuelTank"));
	let result = edit_with(&mut documents, &doc_id, |tree, view| {
		install_addon(tree, view, &addon, None)
	})
	.expect("сценарий");

	assert!(result.changed);
	assert!(
		result.names.contains(&"FuelTank".to_owned()),
		"новый тип добавлен в Names"
	);

	let document = documents.get(&doc_id).expect("документ");
	let socket = resolve(
		document.document(),
		"/Truck/GameData/AddonSockets[0]/Socket[0]",
	)
	.expect("ветка материализована");

	assert!(
		names(socket, "Names").contains(&"BumperSocket".to_owned()),
		"имена родителя сохранены"
	);
	assert!(
		names(socket, "Names").contains(&"OtherSocket".to_owned()),
		"список Names записан полностью"
	);
	assert!(names(socket, "Names").contains(&"FuelTank".to_owned()));
}

#[test]
fn uninstall_addon_убирает_тип_и_идемпотентен() {
	let game = game();
	let files = game.files();
	let path = game.path("trucks", "ank_mk38");
	let mut document = files.read_document(&path).expect("трак");
	let view = document.clone();
	let addon = addon_file("fuel_tank_extra", Some("FuelTank"));
	install_addon(
		&mut document,
		&view,
		&addon,
		Some("addonSockets[0].sockets[1]"),
	)
	.expect("установка");

	let view = document.clone();
	let removed = uninstall_addon(&mut document, &view, &addon).expect("снятие");

	assert!(removed.changed);
	assert_eq!(removed.removed_from, ["addonSockets[0].sockets[1]"]);

	let socket = resolve(&document, "/Truck/GameData/AddonSockets[0]/Socket[1]").expect("сокет");

	assert!(!names(socket, "Names").contains(&"FuelTank".to_owned()));
	assert_eq!(
		socket.attr_value("NamesBlock").as_deref(),
		Some("BumperSocket"),
		"блокировка снята"
	);

	let view = document.clone();
	let again = uninstall_addon(&mut document, &view, &addon).expect("повтор");

	assert!(!again.changed, "снятие идемпотентно");
	assert!(again.removed_from.is_empty());
}

#[test]
fn доступный_каталог_даёт_характеристики_и_названия() {
	let game = game();
	let files = game.files();
	let texts = GameTexts::default();

	let engines = available(&files, &texts, AvailableKind::Engines, None, None);
	let names: Vec<&str> = engines.iter().map(|item| item.name.as_str()).collect();

	assert_eq!(names, ["engine_new", "engine_old"]);
	assert_eq!(engines[0].kind, "engine");
	assert_eq!(engines[0].torque, Some(150_000));
	assert_eq!(engines[0].price, Some(200));

	let filtered = available(&files, &texts, AvailableKind::Engines, None, Some("new"));

	assert_eq!(
		filtered
			.iter()
			.map(|item| item.name.as_str())
			.collect::<Vec<_>>(),
		["engine_new"]
	);

	let wheels = available(&files, &texts, AvailableKind::Wheels, None, None);
	let wheels_a = wheels
		.iter()
		.find(|item| item.name == "wheels_a")
		.expect("набор колёс");

	assert_eq!(wheels_a.radius, Some(0.55));
	assert_eq!(wheels_a.width, Some(0.4));
	assert_eq!(wheels_a.price, Some(50));

	let addons = available(
		&files,
		&texts,
		AvailableKind::Addons,
		Some("ank_mk38"),
		None,
	);
	let fuel = addons
		.iter()
		.find(|item| item.name == "fuel_tank_extra")
		.expect("аддон");

	assert_eq!(fuel.install_type.as_deref(), Some("BumperSocket"));
	assert_eq!(fuel.price, Some(1500));
	assert_eq!(fuel.ui_name.as_deref(), Some("UI_FUEL_TANK"));
	assert_eq!(fuel.installed, Some(true));

	// Трака можно указать человеческим названием: файл находится по UiName.
	let mut texts = texts;

	texts
		.main
		.insert("UI_ANK".to_owned(), "ANK MK38 Civilian".to_owned());

	let by_title = available(
		&files,
		&texts,
		AvailableKind::Addons,
		Some("ANK MK38 Civilian"),
		None,
	);

	assert_eq!(by_title.len(), addons.len());
}

#[test]
fn резолвер_находит_трак_и_аддон() {
	let game = game();
	let files = game.files();
	let mut texts = GameTexts::default();

	texts
		.main
		.insert("UI_ANK".to_owned(), "ANK MK38 Civilian".to_owned());

	let exact = resolve_vehicle(&files, &texts, "ank_mk38", None).expect("точное имя");

	assert_eq!(exact.name, "ank_mk38");

	// Название из переводов (регистр и слова не важны).
	let by_title = resolve_vehicle(&files, &texts, "ank mk38 civilian", None).expect("название");

	assert_eq!(by_title.name, "ank_mk38");

	// Ближайшее имя подсказывается при промахе.
	match resolve_vehicle(&files, &texts, "ank_mk39", None).expect_err("нет трака") {
		SocketError::VehicleNotFound { valid, .. } => {
			assert!(valid.contains(&"ank_mk38".to_owned()));
		}
		other => panic!("ожидалась VehicleNotFound, получено {other:?}"),
	}

	let addon = resolve_addon(&files, &texts, "ank_mk38", "fuel tank", None).expect("аддон");

	assert_eq!(addon.name, "fuel_tank_extra");
	assert_eq!(addon.install_type.as_deref(), Some("BumperSocket"));
}

/// Трак мода: совместимые наборы из другого мода — со ссылкой и смещением.
const TRUCK_WITH_REFERENCES: &str = r#"<Truck>
	<TruckData>
		<Wheels DefaultWheelType="wheels_a">
			<Wheel Type="wheel_front" Pos="(0; 1; 0)" />
		</Wheels>
		<CompatibleWheels Scale="0.65" Type="wheels_a" />
		<CompatibleWheels Scale="0.65" Type="wheels_mrb_hvy_kaz/3280471" OffsetZ="0" RearOffsetZ="0" />
		<CompatibleWheels Scale="0.65" Type="wheels_mrb_hvy_wide/3280471" OffsetZ="0" RearOffsetZ="0" />
		<CompatibleWheels Scale="0.65" Type="wheels_mrb_Superheavy_mud_monster/3280471" OffsetZ="0.18" RearOffsetZ="0.18" />
		<CompatibleWheels Scale="0.65" Type="wheels_quasi_mud_monster/3280471" OffsetZ="0.18" RearOffsetZ="0.18" />
	</TruckData>
</Truck>"#;

/// Правка списка колёс не теряет прочих атрибутов `<CompatibleWheels>`.
///
/// Ссылка на набор колёс из другого мода (`<файл>/<id>`) и смещение колеса
/// (`OffsetZ`, `RearOffsetZ`) живут только в этих элементах: элемент,
/// собранный из пары «тип + скейл», записывает четыре колеса неправильно.
#[test]
fn правка_колёс_сохраняет_атрибуты_совместимых_наборов() {
	let game = TestGame::new("sockets-wheels-attributes");

	game.write("trucks", "mod_truck", TRUCK_WITH_REFERENCES);
	game.write(
		"wheels",
		"wheels_b",
		"<TruckWheels Radius=\"0.6\" Width=\"0.45\" />",
	);

	let files = game.files();
	let path = game.path("trucks", "mod_truck");
	let mut document = files.read_document(&path).expect("трак");
	let view = document.clone();
	let request = WheelsRequest {
		add: vec!["wheels_b".to_owned()],
		..WheelsRequest::default()
	};

	set_wheels(&mut document, &view, &files, &request).expect("колёса");

	let data = resolve(&document, "/Truck/TruckData").expect("TruckData");
	let wheels: Vec<(String, String, String)> = data
		.children_named("CompatibleWheels")
		.map(|element| {
			(
				element.attr_value("Type").unwrap_or_default(),
				element.attr_value("OffsetZ").unwrap_or_default(),
				element.attr_value("RearOffsetZ").unwrap_or_default(),
			)
		})
		.collect();

	assert_eq!(
		wheels,
		[
			("wheels_a".to_owned(), String::new(), String::new()),
			(
				"wheels_mrb_hvy_kaz/3280471".to_owned(),
				"0".to_owned(),
				"0".to_owned()
			),
			(
				"wheels_mrb_hvy_wide/3280471".to_owned(),
				"0".to_owned(),
				"0".to_owned()
			),
			(
				"wheels_mrb_Superheavy_mud_monster/3280471".to_owned(),
				"0.18".to_owned(),
				"0.18".to_owned()
			),
			(
				"wheels_quasi_mud_monster/3280471".to_owned(),
				"0.18".to_owned(),
				"0.18".to_owned()
			),
			("wheels_b".to_owned(), String::new(), String::new()),
		]
	);

	// Снятие ссылки сравнивает значение буквально (с идентификатором мода),
	// а прочие элементы остаются нетронутыми.
	let view = document.clone();
	let request = WheelsRequest {
		remove: vec!["wheels_mrb_hvy_wide/3280471".to_owned()],
		..WheelsRequest::default()
	};

	set_wheels(&mut document, &view, &files, &request).expect("снятие");

	let data = resolve(&document, "/Truck/TruckData").expect("TruckData");
	let wheels: Vec<(String, String, String)> = data
		.children_named("CompatibleWheels")
		.map(|element| {
			(
				element.attr_value("Type").unwrap_or_default(),
				element.attr_value("OffsetZ").unwrap_or_default(),
				element.attr_value("RearOffsetZ").unwrap_or_default(),
			)
		})
		.collect();

	assert_eq!(
		wheels,
		[
			("wheels_a".to_owned(), String::new(), String::new()),
			(
				"wheels_mrb_hvy_kaz/3280471".to_owned(),
				"0".to_owned(),
				"0".to_owned()
			),
			(
				"wheels_mrb_Superheavy_mud_monster/3280471".to_owned(),
				"0.18".to_owned(),
				"0.18".to_owned()
			),
			(
				"wheels_quasi_mud_monster/3280471".to_owned(),
				"0.18".to_owned(),
				"0.18".to_owned()
			),
			("wheels_b".to_owned(), String::new(), String::new()),
		]
	);
}

#[test]
fn резолвер_различает_игру_и_мод() {
	let game = game();
	let mod_dir = game.root.join("mods/my_mod/classes/trucks");

	fs::create_dir_all(&mod_dir).expect("каталог мода");
	fs::write(mod_dir.join("ank_mk38.xml"), TRUCK).expect("трак мода");

	let files = game.files();
	let texts = GameTexts::default();
	let error = resolve_vehicle(&files, &texts, "ank_mk38", None).expect_err("неоднозначно");

	match error {
		SocketError::VehicleAmbiguous { ref valid, .. } => {
			assert_eq!(valid.len(), 2);
			assert!(valid.iter().any(|address| address.contains("my_mod")));
		}
		other => panic!("ожидалась VehicleAmbiguous, получено {other:?}"),
	}

	let mod_truck = resolve_vehicle(&files, &texts, "ank_mk38", Some("my_mod")).expect("мод");

	assert_eq!(mod_truck.mod_name.as_deref(), Some("my_mod"));
}
