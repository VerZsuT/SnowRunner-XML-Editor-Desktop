//! Тесты загрузчика выгрузки значений по умолчанию.

use std::collections::BTreeMap;
use std::io::Write;

use flate2::Compression;
use flate2::write::GzEncoder;

use super::*;
use crate::action_baselines::ActionBaseline;
use crate::documents::{DocumentInfo, DocumentKind};

/// Метаданные выгрузки с заданным составом.
fn meta(files: u64, fields: u64, actions: u64) -> Meta {
	Meta {
		schema_version: SCHEMA_VERSION,
		generated_at_unix: 1,
		source_name: "initial_original_latest.pak".to_owned(),
		source_size: 2,
		source_central_crc: 3,
		source_entries: 4,
		files,
		fields,
		actions,
	}
}

/// Выгрузка с одним файлом, одним значением и действиями трака.
fn store() -> Store {
	let file = BTreeMap::from([(
		"/Truck/TruckData".to_owned(),
		BTreeMap::from([("FuelCapacity".to_owned(), "200".to_owned())]),
	)]);
	let actions = BTreeMap::from([(
		"[media]\\classes\\trucks\\ank_mk38.xml".to_owned(),
		ActionBaseline {
			crane_ru: true,
			trailer_scout: true,
			..ActionBaseline::default()
		},
	)]);

	Store::new(
		meta(1, 1, 1),
		BTreeMap::from([("[media]\\classes\\trucks\\ank_mk38.xml".to_owned(), file)]),
		actions,
	)
}

/// Сведения о документе с заданным именем записи архива.
fn info(archive_name: &str) -> DocumentInfo {
	DocumentInfo {
		doc_id: "doc-1".to_owned(),
		kind: DocumentKind::Truck,
		name: "ank_mk38".to_owned(),
		path: String::new(),
		archive_name: archive_name.to_owned(),
		dlc: None,
		mod_name: None,
		revision: 0,
		dirty: false,
	}
}

/// Сжимает байты gzip-ом.
fn gz(bytes: &[u8]) -> Vec<u8> {
	let mut encoder = GzEncoder::new(Vec::new(), Compression::default());

	encoder.write_all(bytes).unwrap();

	encoder.finish().unwrap()
}

#[test]
fn читает_выгрузку_v3_из_gzip() {
	let json = store().to_json().unwrap();
	let loaded = Store::from_gz(&gz(&json)).unwrap();

	assert_eq!(loaded.meta().files, 1);
	assert_eq!(loaded.meta().fields, 1);
	assert_eq!(loaded.meta().actions, 1);
	assert_eq!(
		loaded.meta().source_name,
		"initial_original_latest.pak".to_owned()
	);

	let document = info("[media]\\classes\\trucks\\ank_mk38.xml");
	let attributes = loaded.attributes(&document);

	assert_eq!(
		attributes
			.get("/Truck/TruckData")
			.and_then(|values| values.get("FuelCapacity"))
			.map(String::as_str),
		Some("200")
	);
	assert!(loaded.contains(&document));
	assert_eq!(
		loaded.values(&document),
		vec![DefaultValue::new("/Truck/TruckData", "FuelCapacity", "200")]
	);
	assert_eq!(
		loaded.action(&document),
		Some(ActionBaseline {
			crane_ru: true,
			trailer_scout: true,
			..ActionBaseline::default()
		})
	);
}

#[test]
fn формат_json_содержит_метаданные_и_файлы() {
	let json = store().to_json().unwrap();
	let value: serde_json::Value = serde_json::from_slice(&json).unwrap();

	assert_eq!(value["meta"]["schemaVersion"], 3);
	assert_eq!(value["meta"]["sourceCentralCrc"], 3);
	assert_eq!(value["meta"]["actions"], 1);
	assert!(value["files"]["[media]\\classes\\trucks\\ank_mk38.xml"].is_object());
	assert!(
		value["actions"]["[media]\\classes\\trucks\\ank_mk38.xml"]["craneRu"].as_bool()
			== Some(true)
	);
}

#[test]
fn отклоняет_чужую_версию_формата() {
	let json = r#"{"meta":{"schemaVersion":2,"generatedAtUnix":1,"sourceName":"x","sourceSize":0,"sourceCentralCrc":0,"sourceEntries":0,"files":0,"fields":0,"actions":0},"files":{},"actions":{}}"#;

	match Store::from_json(json.as_bytes()) {
		Err(DefaultsError::SchemaVersion(2)) => {}
		other => panic!("ожидалась ошибка версии, получено {other:?}"),
	}
}

#[test]
fn отклоняет_битый_gzip() {
	assert!(matches!(
		Store::from_gz(b"not a gzip"),
		Err(DefaultsError::Gzip(_))
	));
}

#[test]
fn отклоняет_битый_json() {
	assert!(matches!(
		Store::from_json(b"{"),
		Err(DefaultsError::Json(_))
	));
}

#[test]
fn отклоняет_несовпадение_числа_файлов() {
	let mut store = store();
	let meta = store.meta.clone();
	store.meta = Meta { files: 5, ..meta };

	match store.validate() {
		Err(DefaultsError::Counts { files: 1, .. }) => {}
		other => panic!("ожидалась ошибка состава, получено {other:?}"),
	}
}

#[test]
fn отклоняет_несовпадение_числа_значений() {
	let mut store = store();
	let meta = store.meta.clone();
	store.meta = Meta { fields: 5, ..meta };

	match store.validate() {
		Err(DefaultsError::Counts { fields: 1, .. }) => {}
		other => panic!("ожидалась ошибка состава, получено {other:?}"),
	}
}

#[test]
fn отклоняет_несовпадение_числа_действий() {
	let mut store = store();
	let meta = store.meta.clone();
	store.meta = Meta { actions: 5, ..meta };

	match store.validate() {
		Err(DefaultsError::Counts {
			actions: 1,
			meta_actions: 5,
			..
		}) => {}
		other => panic!("ожидалась ошибка состава, получено {other:?}"),
	}
}

#[test]
fn модовый_файл_и_отсутствующий_файл_дают_пустую_карту() {
	let loaded = store();
	// Файл мода лежит в архиве мода без префикса `[media]`.
	let mut mod_file = info("classes\\trucks\\ank_mk38.xml");
	mod_file.mod_name = Some("my_mod".to_owned());

	assert!(!loaded.contains(&mod_file));
	assert!(loaded.attributes(&mod_file).is_empty());
	assert!(loaded.values(&mod_file).is_empty());
	assert_eq!(loaded.action(&mod_file), None);

	let missing = info("[media]\\classes\\trucks\\no_such_file.xml");

	assert!(!loaded.contains(&missing));
	assert!(loaded.attributes(&missing).is_empty());
	assert_eq!(loaded.action(&missing), None);
}
