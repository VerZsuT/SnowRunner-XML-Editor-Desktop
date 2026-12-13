//! Тесты модуля `game`: файлы игры, DLC и моды.

use std::fs;
use std::sync::OnceLock;

use crate::test_support::{TestGame, temp_dir};

use super::*;

/// Каталоги-заглушки.
fn dirs() -> GameDirs {
	GameDirs {
		root: PathBuf::from("game"),
		classes: PathBuf::from("game/classes"),
		templates: PathBuf::from("game/_templates"),
		dlc: PathBuf::from("game/_dlc"),
		mods: PathBuf::from("game/mods"),
		mods_json: PathBuf::from("game/jsons/mods.json"),
	}
}

/// Контекст-заглушка: тесты не должны знать о кэшах внутри `GameFiles`.
fn stub(dirs: GameDirs, dlcs: Vec<String>, mod_name: Option<String>) -> GameFiles {
	GameFiles {
		dirs,
		dlcs,
		mod_name,
		mod_ids: OnceLock::new(),
		addon_catalog: OnceLock::new(),
		game_roots: OnceLock::new(),
	}
}

#[test]
fn кандидаты_идут_по_приоритету() {
	let files = stub(
		dirs(),
		vec!["dlc_1".to_owned(), "dlc_2".to_owned()],
		Some("my_mod".to_owned()),
	);
	let candidates = files.candidates("trucks", "ank_mk38");

	assert_eq!(
		candidates,
		[
			PathBuf::from("game/_dlc/dlc_2/classes/trucks/ank_mk38.xml"),
			PathBuf::from("game/_dlc/dlc_1/classes/trucks/ank_mk38.xml"),
			PathBuf::from("game/mods/my_mod/classes/trucks/ank_mk38.xml"),
			PathBuf::from("game/classes/trucks/ank_mk38.xml"),
		]
	);
}

#[test]
fn источник_определяется_по_каталогу() {
	let files = stub(dirs(), vec!["dlc_1".to_owned()], Some("my_mod".to_owned()));

	assert_eq!(
		files.source_of(Path::new("game/_dlc/dlc_1/classes/trucks/t.xml")),
		(Some("dlc_1".to_owned()), None)
	);
	assert_eq!(
		files.source_of(Path::new("game/classes/trucks/t.xml")),
		(None, None)
	);
}

#[test]
fn отклоняет_путь_вместо_имени_файла() {
	let files = stub(dirs(), Vec::new(), None);

	assert!(files.candidates("trucks", "../outside").is_empty());
	assert!(files.candidates("trucks", "dir/truck").is_empty());
	assert!(files.candidates("trucks", r"dir\truck").is_empty());
	assert!(files.candidates("trucks", "C:truck").is_empty());
	assert!(files.candidates("trucks", "").is_empty());
	assert!(files.candidates("trucks", "..").is_empty());
	assert!(files.addon_files("../outside").unwrap().is_empty());

	let files = GameFiles {
		mod_name: Some("../outside".to_owned()),
		..files
	};

	assert!(files.candidates("trucks", "truck").is_empty());
}

#[test]
fn без_мода_кандидаты_короче() {
	let files = stub(dirs(), Vec::new(), None);

	assert_eq!(
		files.candidates("engines", "e_us_truck_old"),
		[PathBuf::from("game/classes/engines/e_us_truck_old.xml")]
	);
}

#[test]
fn ссылка_на_файл_мода_ищется_по_идентификатору() {
	let game = TestGame::new("game-mod-reference");
	let mod_dir = game.root.join("mods/mrb-wheels/classes/wheels");
	let mod_file = mod_dir.join("wheels_mrb.xml");

	fs::create_dir_all(&mod_dir).expect("каталог мода");
	fs::write(&mod_file, "<TruckWheels />").expect("файл колёс мода");
	fs::create_dir_all(game.root.join("jsons")).expect("каталог jsons");
	fs::write(
		game.root.join("jsons/mods.json"),
		concat!(
			r#"[{"fileName":"pc.pak","name":"mrb-wheels","#,
			r#""path":"C:/Mods/.modio/mods/3280471/pc.pak"}]"#,
		),
	)
	.expect("mods.json");

	let files = game.files();

	assert_eq!(
		files.resolve("wheels", "wheels_mrb/3280471"),
		Some(mod_file),
		"файл берётся из каталога мода с этим идентификатором"
	);
	assert_eq!(
		files.resolve("wheels", "wheels_mrb"),
		None,
		"без суффикса файл чужого мода не виден"
	);
	assert_eq!(
		files.resolve("wheels", "wheels_mrb/999999"),
		None,
		"неустановленный мод не резолвится"
	);
}

#[test]
fn числовой_каталог_без_записи_в_mods_json_не_идентифицируется() {
	let game = TestGame::new("game-mod-id-directory");
	let mod_dir = game.root.join("mods/12345/classes/engines");
	let mod_file = mod_dir.join("e_mod.xml");

	fs::create_dir_all(&mod_dir).expect("каталог мода");
	fs::write(&mod_file, "<EngineVariants />").expect("файл двигателей");

	let files = game.files();

	assert_eq!(
		files.resolve("engines", "e_mod/12345"),
		None,
		"числовой каталог без записи в mods.json не резолвится"
	);
	assert_eq!(files.mod_id_of("12345"), None);
}

#[test]
fn ссылка_на_мод_не_пропускает_путь() {
	let game = TestGame::new("game-mod-reference-path");
	let files = game.files();

	for value in ["../e/1", "e/..", "e/1/2", "e\\1", "e:1"] {
		assert!(
			files.candidates("engines", value).is_empty(),
			"значение {value} не должно резолвиться"
		);
	}

	assert!(super::is_mod_reference("e/1"));
	assert!(super::is_mod_reference("e_mod/12345"));
	assert!(!super::is_mod_reference("e"), "обычное имя — не ссылка");
	assert!(!super::is_mod_reference("e/1/2"));
}

#[test]
fn папка_класса_считается_от_каталога_classes() {
	let files = stub(dirs(), Vec::new(), None);

	for (path, folder) in [
		(
			"game/classes/trucks/addons/addon.xml",
			Some("trucks/addons"),
		),
		(
			"game/classes/trucks/ank_mk38_tuning/part.xml",
			Some("trucks/ank_mk38_tuning"),
		),
		(
			"game/_dlc/dlc_1/classes/trucks/addons/addon.xml",
			Some("trucks/addons"),
		),
		("game/mods/my_mod/classes/wheels/wheels.xml", Some("wheels")),
		("game/classes/addon.xml", None),
		("game/_templates/trucks.xml", None),
	] {
		assert_eq!(
			files.class_folder(Path::new(path)).as_deref(),
			folder,
			"путь {path}"
		);
	}
}

/// Трак с сокетами аддонов: один сокет и сокет с двумя типами.
const TRUCK_WITH_SOCKETS: &str = r#"<Truck>
	<GameData>
		<AddonSockets DefaultAddon="bumper_default">
			<Socket Names="BumperSocket" Offset="(0; 0; 0)" />
			<Socket Names="SharedSocket, OtherSocket" Offset="(0; 0; 0)" />
		</AddonSockets>
	</GameData>
</Truck>"#;

/// Трак без сокетов аддонов.
const TRUCK_WITHOUT_SOCKETS: &str = "<Truck><GameData /></Truck>";

/// Аддон, устанавливаемый в сокет указанного типа.
fn addon_source(install_type: &str) -> String {
	format!(
		r#"<TruckAddon>
	<GameData>
		<UiDesc UiName="UI_{install_type}" />
		<InstallSocket Type="{install_type}" />
	</GameData>
</TruckAddon>"#
	)
}

/// Аддон без блока InstallSocket: неустановленный.
const ADDON_WITHOUT_SOCKET: &str = r#"<TruckAddon>
	<GameData>
		<UiDesc UiName="UI_SPARE" />
	</GameData>
</TruckAddon>"#;

/// Синтетическое дерево: траки, общие аддоны, тюнинг и DLC.
fn addon_game() -> TestGame {
	let game = TestGame::new("game-addon-catalog");

	game.write("trucks", "truck_a", TRUCK_WITH_SOCKETS);
	game.write("trucks", "truck_b", TRUCK_WITH_SOCKETS);
	game.write("trucks", "truck_plain", TRUCK_WITHOUT_SOCKETS);

	// Общие аддоны: один ставится в сокет трака, другой — нет.
	game.write(
		"trucks/addons",
		"shared_addon",
		&addon_source("BumperSocket"),
	);
	game.write("trucks/addons", "spare_addon", ADDON_WITHOUT_SOCKET);

	// Тюнинг своего трака и чужого с тем же типом сокета: чужой в список
	// трака не попадает, даже когда тип сокета совпадает.
	game.write(
		"trucks/truck_a_tuning",
		"bumper",
		&addon_source("SharedSocket"),
	);
	game.write(
		"trucks/truck_b_tuning",
		"bumper_foreign",
		&addon_source("BumperSocket"),
	);

	// Файл с корнем не TruckAddon и битый XML пропускаются.
	game.write("trucks/addons", "not_addon", "<Truck />");

	let broken = game.path("trucks/addons", "broken");
	fs::write(broken, "<TruckAddon").expect("битый XML");

	// DLC: в каталог попадают только пути addons или <трак>_tuning.
	let dlc_addons = game.root.join("[media]/_dlc/dlc_1/classes/trucks/addons");
	fs::create_dir_all(&dlc_addons).expect("каталог DLC");
	fs::write(
		dlc_addons.join("dlc_addon.xml"),
		addon_source("OtherSocket"),
	)
	.expect("аддон DLC");
	let dlc_misc = game.root.join("[media]/_dlc/dlc_1/classes/trucks/misc");
	fs::create_dir_all(&dlc_misc).expect("посторонний каталог DLC");
	fs::write(dlc_misc.join("dlc_misc.xml"), addon_source("OtherSocket"))
		.expect("аддон DLC вне каталогов аддонов");

	game
}

/// Контекст с активным модом: `GameFiles::new` читает список DLC и модов.
fn files_with_mod(game: &TestGame, mod_name: Option<&str>) -> GameFiles {
	GameFiles::new(
		GameDirs {
			root: game.root.clone(),
			classes: game.root.join("[media]/classes"),
			templates: game.root.join("[media]/_templates"),
			dlc: game.root.join("[media]/_dlc"),
			mods: game.root.join("mods"),
			mods_json: game.root.join("jsons/mods.json"),
		},
		mod_name.map(str::to_owned),
	)
}

/// Имена аддонов по порядку.
fn names(addons: &[AddonFile]) -> Vec<&str> {
	addons.iter().map(|addon| addon.name.as_str()).collect()
}

#[test]
fn addon_files_возвращает_прежний_порядок_и_признаки() {
	let game = addon_game();
	let files = game.files();
	let addons = files.addon_files("truck_a").expect("список аддонов");

	assert_eq!(
		names(&addons),
		["bumper", "dlc_addon", "shared_addon", "spare_addon"],
		"установленные, тюнинг, имя; чужие и не-аддоны не входят"
	);
	assert!(addons[0].installed);
	assert!(addons[0].tuning, "тюнинг трака идёт первым");
	assert_eq!(addons[0].install_type.as_deref(), Some("SharedSocket"));
	assert_eq!(addons[1].dlc.as_deref(), Some("dlc_1"));
	assert!(addons[1].installed);
	assert_eq!(addons[2].install_type.as_deref(), Some("BumperSocket"));
	assert!(!addons[3].installed, "без InstallSocket аддон неустановлен");
	assert_eq!(addons[3].install_type, None);
	assert!(addons.iter().all(|addon| addon.path.ends_with(".xml")));
	assert!(addons.iter().all(|addon| !addon.archive_name.is_empty()));
	assert!(
		!addons.iter().any(|addon| addon.name == "bumper_foreign"),
		"тюнинг чужого трака не входит в список"
	);
	assert!(!addons.iter().any(|addon| addon.name == "dlc_misc"));
	assert!(!addons.iter().any(|addon| addon.name == "not_addon"));
	assert!(!addons.iter().any(|addon| addon.name == "broken"));
}

#[test]
fn installed_addon_files_возвращает_только_установленные() {
	let game = addon_game();
	let files = game.files();
	let truck = files.open_truck("truck_a").expect("трак");
	let installed = GameFiles::installed_addon_types(&truck);

	assert_eq!(
		installed,
		["BumperSocket", "SharedSocket", "OtherSocket"],
		"типы сокетов берутся из модели трака"
	);

	let addons = files.installed_addon_files("truck_a", &installed);

	assert_eq!(names(&addons), ["bumper", "dlc_addon", "shared_addon"]);
	assert!(addons.iter().all(|addon| addon.installed));
	assert!(
		!addons.iter().any(|addon| addon.name == "spare_addon"),
		"неустановленный аддон не попадает в список"
	);
}

#[test]
fn чужой_тюнинг_не_попадает_в_установленные() {
	let game = addon_game();
	let files = game.files();
	let truck_a = files.open_truck("truck_a").expect("трак");
	let truck_b = files.open_truck("truck_b").expect("трак");
	let installed_a = GameFiles::installed_addon_types(&truck_a);
	let installed_b = GameFiles::installed_addon_types(&truck_b);

	assert!(installed_a.contains(&"BumperSocket".to_owned()));
	assert_eq!(installed_b, installed_a);

	// Тип сокета совпадает у обоих траков, но чужой тюнинг в граф не входит.
	let addons_a = files.installed_addon_files("truck_a", &installed_a);
	let addons_b = files.installed_addon_files("truck_b", &installed_b);

	assert!(!names(&addons_a).contains(&"bumper_foreign"));
	assert!(names(&addons_b).contains(&"bumper_foreign"));
}

#[test]
fn трак_без_сокетов_не_видит_установленных_аддонов() {
	let game = addon_game();
	let files = game.files();
	let truck = files.open_truck("truck_plain").expect("трак");

	assert!(GameFiles::installed_addon_types(&truck).is_empty());
	assert!(files.installed_addon_files("truck_plain", &[]).is_empty());

	let addons = files.addon_files("truck_plain").expect("список аддонов");

	assert_eq!(
		names(&addons),
		["dlc_addon", "shared_addon", "spare_addon"],
		"интерфейс по-прежнему видит неустановленные аддоны"
	);
	assert!(addons.iter().all(|addon| !addon.installed));
}

#[test]
fn каталог_не_меняется_в_контексте_и_обновляется_в_новом() {
	let game = addon_game();
	let files = game.files();
	let first = files.addon_files("truck_a").expect("список аддонов");

	// Файл появился после первого обхода: кэш контекста его не видит.
	game.write("trucks/addons", "late_addon", &addon_source("BumperSocket"));

	let second = files.addon_files("truck_a").expect("список аддонов");

	assert_eq!(first, second, "каталог строится один раз на контекст");
	assert!(!names(&first).contains(&"late_addon"));

	let fresh = files_with_mod(&game, None);
	let updated = fresh.addon_files("truck_a").expect("список аддонов");

	assert!(
		names(&updated).contains(&"late_addon"),
		"новый контекст видит изменения дерева"
	);
}

#[test]
fn мод_попадает_в_каталог_аддонов() {
	let game = addon_game();
	let mod_addons = game.root.join("mods/my_mod/classes/trucks/addons");
	fs::create_dir_all(&mod_addons).expect("каталог мода");
	fs::write(
		mod_addons.join("mod_addon.xml"),
		addon_source("SharedSocket"),
	)
	.expect("аддон мода");

	let files = files_with_mod(&game, Some("my_mod"));
	let addons = files.addon_files("truck_a").expect("список аддонов");
	let addon = addons
		.iter()
		.find(|addon| addon.name == "mod_addon")
		.expect("аддон мода в каталоге");

	assert_eq!(addon.mod_name.as_deref(), Some("my_mod"));
	assert!(addon.installed, "аддон мода ставится в сокет трака");
}

#[test]
fn is_game_file_принимает_файлы_игры_и_отклоняет_чужие() {
	let game = addon_game();
	let files = game.files();
	let inside = game.path("trucks/addons", "shared_addon");
	let outside = temp_dir("game-outside");

	fs::write(outside.join("addon.xml"), "<TruckAddon />").expect("файл вне игры");

	assert!(files.is_game_file(&inside));
	assert!(files.is_game_file(&game.root.join("mods")));
	assert!(
		files.is_game_file(
			&game
				.root
				.join("[media]/_dlc/dlc_1/classes/trucks/addons/dlc_addon.xml")
		)
	);
	assert!(!files.is_game_file(&outside.join("addon.xml")));
	assert!(!files.is_game_file(&outside.join("missing.xml")));
}

/// Каноническое имя записи учитывает `..` и срезает префикс мода.
#[test]
fn каноническое_имя_записи_учитывает_переходы_и_моды() {
	let game = addon_game();
	let files = game.files();
	// `..` в пути не меняет файл, но текстовый префикс обманул бы `archive_name`.
	let tricky = game
		.root
		.join("[media]/classes/trucks/../trucks/truck_a.xml");

	assert_eq!(
		files.canonical_archive_name(&tricky).as_deref(),
		Some("[media]\\classes\\trucks\\truck_a.xml")
	);

	let outside = temp_dir("game-canonical-outside");
	let outside_file = outside.join("truck.xml");

	fs::write(&outside_file, "<Truck />").expect("файл вне игры");
	assert_eq!(files.canonical_archive_name(&outside_file), None);
	assert_eq!(
		files.canonical_archive_name(&outside.join("missing.xml")),
		None,
		"несуществующий путь не канонизируется"
	);

	let mod_file = game.root.join("mods/my_mod/classes/trucks/mod_truck.xml");

	fs::create_dir_all(mod_file.parent().expect("каталог мода")).expect("каталог мода");
	fs::write(&mod_file, "<Truck />").expect("трак мода");

	let mod_files = files_with_mod(&game, None);
	let name = mod_files
		.canonical_archive_name(&mod_file)
		.expect("файл мода внутри данных");

	assert_eq!(name, "classes\\trucks\\mod_truck.xml");
	assert!(!name.contains("mods"), "префикс мода срезан");
}
