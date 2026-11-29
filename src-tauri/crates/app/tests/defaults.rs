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
	assert_eq!(meta.files, built.store.files().len() as u64);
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

	let expected = built.store.meta();
	let actual = committed.meta();

	assert_eq!(actual.schema_version, expected.schema_version);
	assert_eq!(actual.source_name, expected.source_name);
	assert_eq!(actual.source_size, expected.source_size);
	assert_eq!(actual.source_central_crc, expected.source_central_crc);
	assert_eq!(actual.source_entries, expected.source_entries);
	assert_eq!(actual.files, expected.files);
	assert_eq!(actual.fields, expected.fields);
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
