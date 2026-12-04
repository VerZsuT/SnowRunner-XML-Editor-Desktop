//! Тесты генератора выгрузки значений по умолчанию.

use std::fs;
use std::path::{Path, PathBuf};

use super::*;
use crate::test_support::{build_stored_zip, temp_dir};

/// Трак с блоком шаблонов и без редактируемых атрибутов.
const TRUCK_WITH_TEMPLATES: &str = concat!(
	r#"<Truck>"#,
	"\r\n",
	r#"	<TruckData FuelCapacity="200" Responsiveness="1.5" Unknown="x" />"#,
	"\r\n",
	r#"</Truck>"#,
	"\r\n",
	r#"<_templates>"#,
	"\r\n",
	r#"	<Truck>"#,
	"\r\n",
	r#"		<TruckData FuelCapacity="999" />"#,
	"\r\n",
	"	</Truck>\r\n",
	r#"</_templates>"#,
	"\r\n"
);

/// Пустой трак: редактируемых полей нет.
const EMPTY_TRUCK: &str = r#"<Truck><TruckData Unknown="x" /></Truck>"#;

/// Набор двигателей: повторяющийся элемент с индексом.
const ENGINES: &str = r#"<EngineVariants>
	<Engine Torque="70000" FuelConsumption="4" Unknown="x" />
	<Engine Torque="80000" />
</EngineVariants>"#;

/// Набор колёс: вид wheels.
const WHEELS: &str = r#"<TruckWheels>
	<TruckTire BodyFriction="1.2" />
</TruckWheels>"#;

/// Одиночное колесо: у вида wheel правил нет.
const SINGLE_WHEEL: &str = r#"<TruckWheel BodyFriction="1.2" />"#;

/// Архив с записями в каталоге теста.
fn archive(dir: &Path, files: &[(&str, &[u8])]) -> PathBuf {
	let path = dir.join("initial.pak");

	build_stored_zip(&path, files);

	path
}

#[test]
fn классифицирует_записи_архива() {
	assert_eq!(
		classify(r"[media]\classes\trucks\ank_mk38.xml"),
		Some(DocumentKind::Truck)
	);
	assert_eq!(
		classify("[MEDIA]\\Classes\\Trucks\\Ank_MK38.XML"),
		Some(DocumentKind::Truck)
	);
	assert_eq!(
		classify(r"[media]\classes\trucks\trailers\flatbed.xml"),
		Some(DocumentKind::Trailer)
	);
	assert_eq!(
		classify(r"[media]\classes\trucks\addons\fuel.xml"),
		Some(DocumentKind::Addon)
	);
	assert_eq!(
		classify(r"[media]\classes\trucks\ank_mk38_tuning\crane.xml"),
		Some(DocumentKind::Addon)
	);
	assert_eq!(
		classify(r"[media]\classes\trucks\ank_mk38_tuning\deep\crane.xml"),
		Some(DocumentKind::Addon)
	);
	assert_eq!(
		classify(r"[media]\_dlc\dlc_19\classes\engines\engines.xml"),
		Some(DocumentKind::Engines)
	);
	assert_eq!(
		classify(r"[media]\_dlc\dlc_10\classes\trucks\addons\fuel.xml"),
		Some(DocumentKind::Addon)
	);
	assert_eq!(
		classify(r"[media]\classes\wheels\wheels_medium.xml"),
		Some(DocumentKind::Wheels)
	);
	assert_eq!(
		classify(r"[media]\classes\winches\winches.xml"),
		Some(DocumentKind::Winches)
	);
	assert_eq!(classify(r"[media]\classes\trucks\cargo\logs.xml"), None);
	assert_eq!(classify(r"[media]\_templates\truck.xml"), None);
	assert_eq!(classify(r"[media]\classes\trucks\ank_mk38.txt"), None);
	assert_eq!(
		classify(r"[media]\classes\gearboxes\deep\gearboxes.xml"),
		None
	);
	assert_eq!(classify("readme.txt"), None);
	assert_eq!(classify(r"classes\trucks\ank_mk38.xml"), None);
}

#[test]
fn отказывает_на_маркере_старого_редактора() {
	let dir = temp_dir("defaults-generate-edited");

	for marker in [EDITED_MARKER, "edited.json"] {
		let path = archive(
			&dir,
			&[
				(marker, b""),
				("[media]\\classes\\trucks\\a.xml", b"<Truck/>"),
			],
		);

		assert!(matches!(build(&path), Err(GenerateError::Edited(_))));
	}

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn собирает_редактируемые_атрибуты_и_канонические_пути() {
	let dir = temp_dir("defaults-generate-values");
	let path = archive(
		&dir,
		&[
			(
				r"[media]\classes\trucks\ank_mk38.xml",
				TRUCK_WITH_TEMPLATES.as_bytes(),
			),
			(r"[media]\classes\engines\engines.xml", ENGINES.as_bytes()),
			(
				r"[media]\classes\wheels\wheels_medium.xml",
				WHEELS.as_bytes(),
			),
			(
				r"[media]\classes\wheels\single_wheel.xml",
				SINGLE_WHEEL.as_bytes(),
			),
			(
				r"[media]\classes\trucks\empty_truck.xml",
				EMPTY_TRUCK.as_bytes(),
			),
		],
	);

	let built = build(&path).unwrap();
	let files = built.store.files();

	let truck = files.get(r"[media]\classes\trucks\ank_mk38.xml").unwrap();
	let truck_data = truck.get("/Truck/TruckData").unwrap();

	assert_eq!(
		truck_data.get("FuelCapacity").map(String::as_str),
		Some("200")
	);
	assert_eq!(
		truck_data.get("Responsiveness").map(String::as_str),
		Some("1.5")
	);
	assert!(
		!truck_data.contains_key("Unknown"),
		"служебный атрибут не попал"
	);

	let engines = files.get(r"[media]\classes\engines\engines.xml").unwrap();

	assert_eq!(
		engines
			.get("/EngineVariants/Engine")
			.and_then(|values| values.get("Torque"))
			.map(String::as_str),
		Some("70000"),
		"индекс [0] не пишется"
	);
	assert_eq!(
		engines
			.get("/EngineVariants/Engine[1]")
			.and_then(|values| values.get("Torque"))
			.map(String::as_str),
		Some("80000")
	);

	let wheels = files
		.get(r"[media]\classes\wheels\wheels_medium.xml")
		.unwrap();

	assert_eq!(
		wheels
			.get("/TruckWheels/TruckTire")
			.and_then(|values| values.get("BodyFriction"))
			.map(String::as_str),
		Some("1.2")
	);
	assert!(
		!files.contains_key(r"[media]\classes\wheels\single_wheel.xml"),
		"одиночное колесо пропущено"
	);
	assert!(
		!files.contains_key(r"[media]\classes\trucks\empty_truck.xml"),
		"файл без значений пропущен"
	);
	assert_eq!(built.skipped_wheels, 1);
	assert_eq!(built.kinds["wheels"].files, 1);
	assert_eq!(built.kinds["wheels"].fields, 1);
	assert_eq!(built.store.meta().files, files.len() as u64);
	assert_eq!(built.store.meta().actions, 2);
	assert!(
		built
			.store
			.actions()
			.contains_key(r"[media]\classes\trucks\empty_truck.xml"),
		"действия записаны и для трака без редактируемых значений"
	);
	assert!(
		!built
			.store
			.actions()
			.contains_key(r"[media]\classes\engines\engines.xml"),
		"двигатели в базовые действия не попадают"
	);
	assert_eq!(
		built.store.meta().source_size,
		fs::metadata(&path).unwrap().len()
	);
	assert_eq!(built.store.meta().source_entries, 5);
	assert!(!built.rules_without_values.is_empty());

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ошибка_разбора_файла_подлежащего_обработке_не_пропускается() {
	let dir = temp_dir("defaults-generate-broken");
	let path = archive(
		&dir,
		&[(
			r"[media]\classes\trucks\broken.xml",
			b"<Truck><TruckData FuelCapacity=\"200\" />",
		)],
	);

	match build(&path) {
		Err(GenerateError::Xml { name, .. }) => {
			assert_eq!(name, r"[media]\classes\trucks\broken.xml");
		}
		other => panic!("ожидалась ошибка разбора, получено {other:?}"),
	}

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn архив_без_подходящих_файлов_даёт_ошибку() {
	let dir = temp_dir("defaults-generate-empty");
	let path = archive(
		&dir,
		&[
			("readme.txt", b"nothing"),
			("[media]\\_templates\\t.xml", b"<T/>"),
		],
	);

	assert!(matches!(build(&path), Err(GenerateError::NoFiles)));

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn отсутствующий_архив_даёт_ошибку() {
	let dir = temp_dir("defaults-generate-missing");

	assert!(matches!(
		build(&dir.join("missing.pak")),
		Err(GenerateError::ArchiveNotFound { .. })
	));

	let _ = fs::remove_dir_all(&dir);
}
