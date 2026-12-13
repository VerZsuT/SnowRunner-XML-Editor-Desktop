//! Тест генератора выгрузки значений по умолчанию на фикстуре initialpak/.
//!
//! Каталог initialpak/ не хранится в репозитории, поэтому при его отсутствии
//! или отсутствии чистого архива тесты пропускаются (как и остальные фикстурные
//! тесты). Локально тест защищает от устаревшего ассета: логическая выгрузка из
//! архива сравнивается с закоммиченным defaults.json.gz.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use sxmle_app::defaults::generate;
use sxmle_app::defaults::{SCHEMA_VERSION, Store};
use sxmle_app::documents::{DocumentKind, Documents};
use sxmle_app::game::{GameDirs, GameFiles};
use sxmle_domain::game::entities::TruckAddon;
use sxmle_domain::xml::{parse_bytes, resolve};
use sxmle_storage::zip::ZipArchive;

/// Виды выгрузки с числом файлов.
const KINDS: [&str; 8] = [
	"addon",
	"engines",
	"gearboxes",
	"suspensions",
	"trailer",
	"truck",
	"wheels",
	"winches",
];

/// Путь к чистому архиву фикстуры.
fn archive() -> Option<PathBuf> {
	let path = Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../../../initialpak/initial_original_latest.pak");

	path.is_file().then_some(path)
}

/// Путь к закоммиченному ассету.
fn asset() -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/defaults.json.gz")
}

/// Записи архива под каталогом classes/wheels (база и DLC).
fn wheel_entries(archive: &ZipArchive) -> Vec<String> {
	archive
		.entries()
		.iter()
		.filter(|entry| {
			let name = entry.name.replace('/', "\\").to_lowercase();

			name.contains("\\classes\\wheels\\") && name.ends_with(".xml")
		})
		.map(|entry| entry.name.clone())
		.collect()
}

#[test]
fn собирает_выгрузку_из_чистого_архива() {
	let Some(path) = archive() else {
		eprintln!("фикстура initialpak/ отсутствует: тест пропущен");

		return;
	};
	let built = generate::build(&path).unwrap();
	let meta = built.store.meta();

	assert_eq!(meta.schema_version, SCHEMA_VERSION);
	assert_eq!(meta.source_size, fs::metadata(&path).unwrap().len());
	assert!(meta.source_entries > 0);
	assert!(meta.files > 0);
	assert!(meta.fields > 0);
	assert!(meta.actions > 0);
	assert_eq!(meta.files, built.store.files().len() as u64);
	assert_eq!(meta.actions, built.store.actions().len() as u64);
	assert_eq!(
		meta.fields,
		built
			.store
			.files()
			.values()
			.map(|file| file.values().map(|values| values.len() as u64).sum::<u64>())
			.sum::<u64>()
	);

	for kind in KINDS {
		let stats = built.kinds.get(kind).unwrap_or_else(|| {
			panic!("вид {kind} отсутствует в выгрузке");
		});

		assert!(stats.files > 0, "вид {kind} пуст");
		assert!(stats.fields > 0, "вид {kind} без значений");
	}

	let dlc = built
		.store
		.files()
		.keys()
		.filter(|name| name.to_lowercase().contains("\\_dlc\\"))
		.count();

	assert!(dlc > 0, "DLC в выгрузку не попали");
}

#[test]
fn селекторы_разрешаются_и_совпадают_с_атрибутами() {
	let Some(path) = archive() else {
		eprintln!("фикстура initialpak/ отсутствует: тест пропущен");

		return;
	};
	let store = Store::from_gz(&fs::read(asset()).unwrap()).unwrap();
	let archive = ZipArchive::open(&path).unwrap();

	for (name, file) in store.files() {
		let entry = archive
			.entry(name)
			.unwrap_or_else(|| panic!("записи {name} нет в архиве"));
		let document = parse_bytes(&archive.read(entry).unwrap()).unwrap();

		for (selector, attributes) in file {
			let element = resolve(&document, selector)
				.unwrap_or_else(|error| panic!("{name}: селектор {selector} не разрешён: {error}"));

			for (attribute, value) in attributes {
				assert_eq!(
					element.attr_value(attribute).as_deref(),
					Some(value.as_str()),
					"{name}: {selector}: {attribute}"
				);
			}
		}
	}
}

#[test]
fn сброс_аддона_из_архива_берёт_базовое_значение() {
	let Some(path) = archive() else {
		eprintln!("фикстура initialpak/ отсутствует: тест пропущен");

		return;
	};
	let archive = ZipArchive::open(&path).unwrap();
	let name = r"[media]\classes\trucks\ank_mk38_tuning\ank_mk38_beacon_1.xml";
	let Some(entry) = archive.entry(name) else {
		eprintln!("в архиве нет {name}: тест пропущен");

		return;
	};
	let source = String::from_utf8(archive.read(entry).unwrap()).unwrap();

	assert!(
		source.contains("RepairsCapacity=\"2\""),
		"базовое значение аддона"
	);

	// В памяти значение изменено: сброс должен вернуть его из выгрузки.
	let edited = source.replace("RepairsCapacity=\"2\"", "RepairsCapacity=\"5\"");
	let dir = std::env::temp_dir().join(format!("sxmle-defaults-addon-{}", std::process::id()));
	let file = dir
		.join("[media]")
		.join("classes")
		.join("trucks")
		.join("ank_mk38_tuning")
		.join("ank_mk38_beacon_1.xml");

	let _ = fs::remove_dir_all(&dir);
	fs::create_dir_all(file.parent().unwrap()).unwrap();
	fs::write(&file, edited).unwrap();

	let files = GameFiles::new(
		GameDirs {
			root: dir.clone(),
			classes: dir.join("[media]/classes"),
			templates: dir.join("[media]/_templates"),
			dlc: dir.join("[media]/_dlc"),
			mods: dir.join("mods"),
			mods_json: dir.join("jsons/mods.json"),
		},
		None,
	);
	let mut documents = Documents::new();
	let info = documents
		.open_at(&files, DocumentKind::Addon, &file)
		.unwrap();
	let store = Store::from_gz(&fs::read(asset()).unwrap()).unwrap();
	let values = store.attributes(&info);

	assert_eq!(
		values
			.get("/TruckAddon/TruckData")
			.and_then(|attributes| attributes.get("RepairsCapacity"))
			.map(String::as_str),
		Some("2"),
		"значение аддона есть в выгрузке"
	);

	let report = documents
		.apply_defaults(&info.doc_id, &values, true)
		.unwrap();

	assert_eq!(report.changed, 1);
	assert_eq!(
		resolve(
			documents.get(&info.doc_id).unwrap().document(),
			"/TruckAddon/TruckData"
		)
		.unwrap()
		.attr_value("RepairsCapacity")
		.as_deref(),
		Some("2")
	);
	let view = documents.get(&info.doc_id).unwrap().view();
	let addon = TruckAddon::from_document(view, None).expect("модель аддона");

	assert_eq!(
		addon
			.truck_data
			.and_then(|data| data.repairs_capacity.value),
		Some(2),
		"модель после сброса показывает базовое значение"
	);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn выгрузка_совпадает_с_закоммиченным_ассетом() {
	let Some(path) = archive() else {
		eprintln!("фикстура initialpak/ отсутствует: тест пропущен");

		return;
	};
	let built = generate::build(&path).unwrap();
	let committed = Store::from_gz(&fs::read(asset()).unwrap()).unwrap();

	assert_eq!(
		built.store.files(),
		committed.files(),
		"ассет устарел: перегенерируйте defaults.json.gz"
	);
	assert_eq!(
		built.store.actions(),
		committed.actions(),
		"базовые действия в ассете устарели: перегенерируйте defaults.json.gz"
	);

	let expected = built.store.meta();
	let actual = committed.meta();

	assert_eq!(actual.schema_version, expected.schema_version);
	assert_eq!(actual.source_name, expected.source_name);
	assert_eq!(actual.source_size, expected.source_size);
	assert_eq!(actual.source_central_crc, expected.source_central_crc);
	assert_eq!(actual.source_entries, expected.source_entries);
	assert_eq!(actual.files, expected.files);
	assert_eq!(actual.fields, expected.fields);
	assert_eq!(actual.actions, expected.actions);
}

#[test]
fn одиночные_колёса_и_cargo_не_попадают_в_выгрузку() {
	let Some(path) = archive() else {
		eprintln!("фикстура initialpak/ отсутствует: тест пропущен");

		return;
	};
	let built = generate::build(&path).unwrap();
	let archive = ZipArchive::open(&path).unwrap();

	for name in wheel_entries(&archive) {
		let entry = archive.entry(&name).unwrap();
		let document = parse_bytes(&archive.read(entry).unwrap()).unwrap();

		if document.element("TruckWheels").is_none() {
			assert!(
				!built.store.files().contains_key(&name),
				"одиночное колесо {name} попало в выгрузку"
			);
		}
	}

	for entry in archive.entries() {
		let name = entry.name.to_lowercase();

		if name.contains("\\trucks\\cargo\\") {
			assert!(
				!built
					.store
					.files()
					.keys()
					.any(|key| key.to_lowercase() == name),
				"cargo {} попало в выгрузку",
				entry.name
			);
		}
	}
}

#[test]
fn выгрузка_детерминирована_без_учёта_даты() {
	let Some(path) = archive() else {
		eprintln!("фикстура initialpak/ отсутствует: тест пропущен");

		return;
	};
	let first = generate::build(&path).unwrap();
	let second = generate::build(&path).unwrap();

	assert_eq!(first.store.files(), second.store.files());
	assert_eq!(first.store.actions(), second.store.actions());

	let mut kinds: BTreeMap<&str, (u64, u64)> = BTreeMap::new();

	for (kind, stats) in &first.kinds {
		kinds.insert(kind, (stats.files, stats.fields));
	}

	let mut again: BTreeMap<&str, (u64, u64)> = BTreeMap::new();

	for (kind, stats) in &second.kinds {
		again.insert(kind, (stats.files, stats.fields));
	}

	assert_eq!(kinds, again);
}
