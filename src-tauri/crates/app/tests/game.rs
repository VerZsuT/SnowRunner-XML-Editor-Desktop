//! Тест доступа к файлам игры на фикстуре.
//!
//! Дерево игры даёт [`GameFixture`]: синтетическое из репозитория или локальное
//! `initialpak/`. Проверки используют имена файлов, которые есть в обоих
//! деревьях, поэтому тест выполняется и на машине с игрой, и без неё.

mod common;
mod fixture;

use std::fs;
use std::path::Path;

use fixture::GameFixture;
use sxmle_app::game::GameError;

#[test]
fn находит_траки_и_двигатели_фикстуры() {
	let fixture = GameFixture::new("game-vehicles");
	let files = fixture.files();
	let trucks = files.vehicle_files(false).unwrap();
	let trailers = files.vehicle_files(true).unwrap();

	assert!(!trucks.is_empty(), "основные траки не найдены");
	assert!(!trailers.is_empty(), "прицепы не найдены");
	assert!(
		trucks.iter().any(|file| file.dlc.is_some()),
		"трак из DLC не попал в список"
	);
	assert!(
		trucks
			.iter()
			.any(|file| file.name == "ank_mk38" && file.dlc.is_none())
	);
	assert!(
		!trucks
			.iter()
			.any(|file| file.name == "scout_trailer_flatbed_1"),
		"прицеп попал в список траков"
	);
	assert!(files.resolve("trucks", "missing_truck").is_none());

	assert!(
		trailers
			.iter()
			.any(|file| file.name == "scout_trailer_flatbed_1" && file.dlc.is_none())
	);
	assert!(!trailers.iter().any(|file| file.name == "ank_mk38"));
	assert!(
		trailers.iter().any(|file| file.dlc.is_some()),
		"прицеп из DLC не попал в список"
	);

	let truck = files.open_truck("ank_mk38").unwrap();
	let physics = truck
		.physics_model
		.as_ref()
		.expect("физическая модель")
		.body
		.as_ref()
		.expect("тело");

	assert_eq!(physics.mass.value, Some(6000));
	assert_eq!(
		physics.body.as_ref().and_then(|body| body.mass.value),
		Some(4000)
	);

	let data = truck.truck_data.unwrap();

	let ank = trucks
		.iter()
		.find(|file| file.name == "ank_mk38")
		.expect("трак фикстуры");

	assert_eq!(ank.truck_type.as_deref(), Some("OFFROAD"));
	assert_eq!(data.fuel_capacity.value, Some(200));
	assert_eq!(data.truck_type.value.as_deref(), Some("OFFROAD"));
	assert_eq!(
		data.back_steer_speed.descriptor.selector,
		"/Truck/TruckData"
	);

	let engines = files.open_engines("e_ru_truck_modern").unwrap();

	assert_eq!(engines.len(), 3);
	assert_eq!(engines[0].torque.value, Some(170_000));
	assert_eq!(engines[0].brakes_delay.value, Some(0.5));
	assert_eq!(
		engines[0].game_data.as_ref().unwrap().price.value,
		Some(3000)
	);

	match files.open_truck("missing_truck") {
		Err(GameError::NotFound(name)) => assert_eq!(name, "trucks/missing_truck.xml"),
		other => panic!("ожидалась NotFound, получено {other:?}"),
	}
}

#[test]
fn открывает_остальные_сущности_фикстуры() {
	let fixture = GameFixture::new("game-entities");
	let files = fixture.files();

	let gearboxes = files.open_gearboxes("gearboxes_scouts").unwrap();

	assert_eq!(gearboxes.len(), 4);
	assert_eq!(gearboxes[0].name.value.as_deref(), Some("g_scout_default"));
	assert_eq!(gearboxes[0].fuel_consumption.value, Some(1.8));

	let sets = files.open_suspensions("s_ank_mk38").unwrap();

	assert_eq!(
		sets[0].name.value.as_deref(),
		Some("ank_mk38_suspension_default")
	);
	assert_eq!(sets[0].suspensions.len(), 2);

	let winches = files.open_winches("winches_scouts").unwrap();

	assert!(!winches.is_empty());
	assert!(winches.iter().any(|winch| winch.length.value.is_some()));

	let wheels = files.open_wheels("wheels_superheavy_single").unwrap();

	assert!(!wheels.tires.is_empty());
	assert!(!wheels.rims.is_empty());

	let wheel = files.open_wheel("wheel_scout_trailer_front").unwrap();

	assert!(wheel.radius.value.is_some());

	let addon = files.open_addon("ank_mk38_sideboard_2").unwrap();
	let game_data = addon.game_data.as_ref().unwrap();

	assert_eq!(game_data.price.value, Some(4900));
	assert_eq!(
		game_data
			.install_socket
			.as_ref()
			.unwrap()
			.addon_type
			.value
			.as_deref(),
		Some("ankMk38FrameAddon")
	);
	assert_eq!(
		game_data.ui_desc.as_ref().unwrap().ui_name.value.as_deref(),
		Some("UI_ADDON_FRAME_SIDEBOARD_2_NAME")
	);
}

#[test]
fn перечисляет_аддоны_трака() {
	let fixture = GameFixture::new("game-addons");
	let files = fixture.files();
	let addons = files.addon_files("ank_mk38").unwrap();

	assert!(!addons.is_empty());
	assert!(addons.iter().all(|addon| addon.path.ends_with(".xml")));
	assert!(addons[0].installed, "установленные аддоны идут первыми");

	eprintln!("аддонов найдено: {}", addons.len());

	let sideboard = addons
		.iter()
		.find(|addon| addon.name == "ank_mk38_sideboard_2")
		.expect("аддон фикстуры");

	assert_eq!(sideboard.install_type.as_deref(), Some("ankMk38FrameAddon"));
	assert!(!sideboard.installed);

	let bumper = addons
		.iter()
		.find(|addon| addon.name == "ank_mk38_bumper_1")
		.expect("аддон тюнинга");

	assert_eq!(bumper.install_type.as_deref(), Some("AnkMk38Bumper"));
	assert!(bumper.installed);
	assert!(bumper.tuning);
	assert!(files.is_game_file(Path::new(&sideboard.path)));
	assert!(
		addons
			.iter()
			.any(|addon| addon.tuning && addon.name.starts_with("ank_mk38_"))
	);
	assert!(addons.iter().any(|addon| addon.dlc.is_some()));
	assert!(!addons.iter().any(|addon| addon.path.is_empty()));
}

#[test]
fn аддон_наследует_сокет_из_родителя() {
	let fixture = GameFixture::new("game-addon-inherit");
	let files = fixture.files();
	let addons = files.addon_files("ank_mk38").unwrap();
	let snorkel = addons
		.iter()
		.find(|addon| addon.name == "ank_mk38_snorkel_1")
		.expect("аддон фикстуры");

	assert_eq!(snorkel.install_type.as_deref(), Some("AnkMk38Snorkel"));
	assert!(snorkel.installed);

	let sideboard = addons
		.iter()
		.find(|addon| addon.name == "ank_mk38_sideboard_2")
		.expect("аддон фикстуры");

	assert!(!sideboard.installed);
}

#[test]
fn читает_название_и_иконку_из_региона_по_умолчанию() {
	let fixture = GameFixture::new("game-region").writable("game-region-writable");
	let trucks = fixture.media.join("classes/trucks");

	fs::write(
		trucks.join("plain_ui.xml"),
		r#"<Truck Type="Truck"><GameData><UiDesc UiName="UI_PLAIN" UiIcon328x458="plainIcon" /></GameData></Truck>"#,
	)
	.expect("файл без региона");
	fs::write(
		trucks.join("region_ui.xml"),
		r#"<Truck Type="Truck"><GameData><UiDesc UiName="UI_OLD" UiIcon328x458="oldIcon"><region:default UiName="UI_REGION" UiIcon328x458="regionIcon" /></UiDesc></GameData></Truck>"#,
	)
	.expect("файл с регионом");

	let files = fixture.files();
	let listed = files.vehicle_files(false).unwrap();

	let plain = listed
		.iter()
		.find(|file| file.name == "plain_ui")
		.expect("трак без региона в списке");

	assert_eq!(plain.ui_name.as_deref(), Some("UI_PLAIN"));
	assert_eq!(plain.ui_icon.as_deref(), Some("plainIcon"));

	let regional = listed
		.iter()
		.find(|file| file.name == "region_ui")
		.expect("трак с регионом в списке");

	assert_eq!(
		regional.ui_name.as_deref(),
		Some("UI_REGION"),
		"название читается из region:default, как в редакторе"
	);
	assert_eq!(regional.ui_icon.as_deref(), Some("regionIcon"));
}
