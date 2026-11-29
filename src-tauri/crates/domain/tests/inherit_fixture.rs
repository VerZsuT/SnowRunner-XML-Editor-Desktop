//! Тест наследования \`_parent\` и разворачивания шаблонов на фикстуре игры.
//!
//! Каталог \`initialpak/\` не хранится в репозитории, поэтому при его отсутствии
//! тест пропускается с сообщением и не выполняет проверок.

use std::fs;
use std::path::{Path, PathBuf};

use sxmle_domain::game::inherit;
use sxmle_domain::game::templates::Templates;
use sxmle_domain::xml::{Element, XmlDocument, parse_bytes};

/// Каталог \`[media]\` фикстуры.
fn fixture_media() -> Option<PathBuf> {
	let media = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../initialpak/[media]");

	media.join("classes").is_dir().then_some(media)
}

/// Эффективный вид файла: предки \`_parent\` из его папки, затем шаблоны.
fn view(media: &Path, path: &Path) -> XmlDocument {
	let source = fs::read(path).expect("файл фикстуры");
	let document = parse_bytes(&source).expect("XML фикстуры");
	let folder = path.parent().expect("папка файла");
	let chain = inherit::chain(&document, &mut |name| {
		fs::read(folder.join(format!("{name}.xml"))).ok()
	});
	let templates = Templates::from_documents(&chain, &mut |name| {
		fs::read(media.join("_templates").join(format!("{name}.xml"))).ok()
	});
	// Без предка вид равен документу: служебные атрибуты шаблонов ещё нужны.
	let mut view = if chain.len() > 1 {
		inherit::merge_all(&chain).expect("вид фикстуры")
	} else {
		document
	};

	if let Some(templates) = templates {
		inherit::expand_templates(&mut view, &templates);
	}

	view
}

#[test]
fn наследует_truck_data_аддона() {
	let Some(media) = fixture_media() else {
		eprintln!("фикстура отсутствует, тест пропущен");

		return;
	};
	let view = view(
		&media,
		&media.join("classes/trucks/addons/dan_96320_frame_addon_kung.xml"),
	);
	let addon = view.element("TruckAddon").expect("TruckAddon");

	assert_eq!(
		addon.attr_value("IsChassisFullOcclusion").as_deref(),
		Some("true")
	);

	let data = addon.child("TruckData").expect("TruckData из предка");

	assert_eq!(data.attr_value("RepairsCapacity").as_deref(), Some("800"));
	assert_eq!(
		data.attr_value("WheelRepairsCapacity").as_deref(),
		Some("6")
	);
	assert_eq!(data.attr_value("FuelCapacity"), None);

	let model = addon.child("PhysicsModel").expect("PhysicsModel");

	assert_eq!(
		model.attr_value("Mesh").as_deref(),
		Some("trucks/addons/dan_96320_frame_addon_kung")
	);

	let game_data = addon.child("GameData").expect("GameData");

	assert_eq!(game_data.attr_value("Price").as_deref(), Some("5100"));
	assert_eq!(
		game_data
			.child("InstallSocket")
			.expect("свой InstallSocket")
			.attr_value("Type")
			.as_deref(),
		Some("FrameAddonKungDan96320")
	);
}

#[test]
fn noinherit_не_смешивает_install_socket() {
	let Some(media) = fixture_media() else {
		eprintln!("фикстура отсутствует, тест пропущен");

		return;
	};
	let view = view(
		&media,
		&media.join("classes/trucks/addons/minicrane_us_loadstar.xml"),
	);
	let addon = view.element("TruckAddon").expect("TruckAddon");
	let game_data = addon.child("GameData").expect("GameData");
	let socket = game_data.child("InstallSocket").expect("InstallSocket");

	assert_eq!(
		socket.attr_value("Type").as_deref(),
		Some("MinicraneLoadstar")
	);
	assert_eq!(socket.attr("_noinherit"), None);

	let ui_desc = game_data.child("UiDesc").expect("UiDesc из предка");

	assert_eq!(
		ui_desc.attr_value("UiName").as_deref(),
		Some("UI_ADDON_MINICRANE_1_NAME")
	);
}

#[test]
fn noinherit_на_physics_model_убирает_предка() {
	let Some(media) = fixture_media() else {
		eprintln!("фикстура отсутствует, тест пропущен");

		return;
	};
	let view = view(
		&media,
		&media.join("classes/trucks/addons/saddle_ank_mk38_high.xml"),
	);
	let model = view
		.element("TruckAddon")
		.expect("TruckAddon")
		.child("PhysicsModel")
		.expect("PhysicsModel");
	let bodies: Vec<&Element> = model.children_named("Body").collect();

	assert_eq!(bodies.len(), 1, "унаследованные тела не подмешаны");
	assert_eq!(bodies[0].attr_value("Mass").as_deref(), Some("40"));
	assert!(!bodies.iter().any(|body| matches!(
		body.attr_value("ModelFrame").as_deref(),
		Some("BoneMountR_cdt") | Some("BoneMountL_cdt")
	)));
}

#[test]
fn сливает_диски_по_индексу() {
	let Some(media) = fixture_media() else {
		eprintln!("фикстура отсутствует, тест пропущен");

		return;
	};
	let view = view(
		&media,
		&media.join("classes/wheels/wheels_superheavy_cat745_single.xml"),
	);
	let rims: Vec<&Element> = view
		.element("TruckWheels")
		.expect("TruckWheels")
		.child("TruckRims")
		.expect("TruckRims")
		.children_named("TruckRim")
		.collect();
	let names: Vec<String> = rims
		.iter()
		.map(|rim| rim.attr_value("Name").unwrap_or_default())
		.collect();

	assert_eq!(
		names,
		["rim_1", "rim_2", "rim_3", "rim_cat745", "JAT MSH II"]
	);

	let ui_name = rims[3]
		.child("GameData")
		.expect("GameData")
		.child("UiDesc")
		.expect("UiDesc")
		.attr_value("UiName");

	assert_eq!(ui_name.as_deref(), Some("UI_RIM_SUPERHEAVY_CAT745C_NAME"));
}

#[test]
fn читает_правую_сторону_колеса() {
	let Some(media) = fixture_media() else {
		eprintln!("фикстура отсутствует, тест пропущен");

		return;
	};
	let view = view(&media, &media.join("classes/trucks/ank_mk38.xml"));
	let wheels: Vec<&Element> = view
		.element("Truck")
		.expect("Truck")
		.child("TruckData")
		.expect("TruckData")
		.child("Wheels")
		.expect("Wheels")
		.children_named("Wheel")
		.collect();

	assert_eq!(wheels[0].attr_value("RightSide"), None);
	assert_eq!(wheels[1].attr_value("RightSide").as_deref(), Some("true"));
	assert_eq!(wheels[1].attr("_template"), None);
}

#[test]
fn шаблон_добавляет_атрибуты_и_удаляет_теги() {
	let Some(media) = fixture_media() else {
		eprintln!("фикстура отсутствует, тест пропущен");

		return;
	};

	let trailer_view = view(
		&media,
		&media.join("classes/trucks/trailers/scout_trailer_flatbed_1.xml"),
	);
	let constraint = trailer_view
		.element("Truck")
		.expect("Truck")
		.child("TruckData")
		.expect("TruckData")
		.child("Constraint")
		.expect("Constraint из шаблона");

	assert_eq!(constraint.attr_value("Type").as_deref(), Some("Ragdoll"));
	assert_eq!(
		constraint.attr_value("PlaneAxisLocal").as_deref(),
		Some("(0; 0; 1)")
	);
	assert_eq!(constraint.children_named("TwistMotor").count(), 0);

	let azov_view = view(&media, &media.join("classes/trucks/azov_5319.xml"));
	let sounds = azov_view
		.element("Truck")
		.expect("Truck")
		.child("TruckData")
		.expect("TruckData")
		.child("Sounds")
		.expect("Sounds из шаблона");
	let reverse: Vec<&Element> = sounds.children_named("Reverse").collect();

	assert_eq!(reverse.len(), 1, "унаследованный Reverse удалён");
	assert_eq!(
		reverse[0].attr_value("Sound").as_deref(),
		Some("trucks/azov_5319/azov_5319_reverse")
	);
	assert!(
		sounds.child("Honk").is_some(),
		"остальные дети шаблона есть"
	);
	assert!(sounds.child("Cockpit").is_some());

	let truck_view = view(&media, &media.join("classes/trucks/ank_mk38.xml"));
	let socket = truck_view
		.element("Truck")
		.expect("Truck")
		.child("GameData")
		.expect("GameData")
		.children_named("AddonSockets")
		.flat_map(|sockets| sockets.children_named("Socket"))
		.find(|socket| socket.attr_value("Names").as_deref() == Some("AnkMk38Snorkel"))
		.expect("сокет из шаблона");

	assert_eq!(socket.attr_value("Offset").as_deref(), Some("(0; 0; 0)"));

	let parent = socket.child("ExtraParent").expect("ExtraParent из шаблона");

	assert_eq!(
		parent.attr_value("Frame").as_deref(),
		Some("BoneChassis_cdt")
	);
}
