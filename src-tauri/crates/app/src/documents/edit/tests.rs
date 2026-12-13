//! Тесты мутаций документа: атрибуты, элементы, умолчания, действия, поля.

use std::collections::BTreeMap;
use std::fs;

use sxmle_domain::game::position::Position;

use super::*;
use crate::documents::DocumentKind;
use crate::documents::test_support::{TRUCK, files, open_fresh, work_dir, write_truck};

#[test]
fn повторная_запись_того_же_значения_не_меняет_версию() {
	let dir = work_dir();
	write_truck(&dir, "truck", TRUCK);

	let files = files(&dir);
	let mut documents = Documents::new();
	documents
		.open(&files, DocumentKind::Truck, "truck")
		.unwrap();

	let same = documents
		.set_attr("doc-1", 0, "/Truck/TruckData", "FuelCapacity", Some("200"))
		.unwrap();

	assert_eq!(same.revision, 0);
	assert!(!same.dirty);

	let changed = documents
		.set_attr("doc-1", 0, "/Truck/TruckData", "FuelCapacity", Some("300"))
		.unwrap();

	assert_eq!(changed.revision, 1);
	assert!(changed.dirty);

	let again = documents
		.set_attr("doc-1", 1, "/Truck/TruckData", "FuelCapacity", Some("300"))
		.unwrap();

	assert_eq!(again.revision, 1);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn значения_по_умолчанию_не_помечают_документ_без_изменений() {
	let dir = work_dir();
	write_truck(&dir, "truck", TRUCK);

	let files = files(&dir);
	let mut documents = Documents::new();
	documents
		.open(&files, DocumentKind::Truck, "truck")
		.unwrap();

	let same = BTreeMap::from([(
		"/Truck/TruckData".to_owned(),
		BTreeMap::from([("FuelCapacity".to_owned(), "200".to_owned())]),
	)]);
	let result = documents.apply_defaults("doc-1", &same, true).unwrap();

	assert_eq!(result.revision, 0);
	assert!(!result.dirty);
	assert_eq!(result.changed, 0);
	assert_eq!(result.total, 1);
	assert!(result.authoritative);

	let changed = BTreeMap::from([(
		"/Truck/TruckData".to_owned(),
		BTreeMap::from([("FuelCapacity".to_owned(), "300".to_owned())]),
	)]);
	let result = documents.apply_defaults("doc-1", &changed, true).unwrap();

	assert_eq!(result.revision, 1);
	assert!(result.dirty);
	assert_eq!(result.changed, 1);
	assert_eq!(result.total, 1);

	let result = documents.apply_defaults("doc-1", &changed, true).unwrap();

	assert_eq!(result.revision, 1);
	assert!(result.dirty);
	assert_eq!(result.changed, 0, "повторный сброс идемпотентен");

	let missing = documents
		.apply_defaults("doc-1", &BTreeMap::new(), false)
		.unwrap();

	assert_eq!(missing.total, 0);
	assert_eq!(missing.changed, 0);
	assert!(!missing.authoritative);
	assert_eq!(missing.revision, 1, "версия без изменений не растёт");

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn обновляет_версию_и_отклоняет_устаревшую() {
	let dir = work_dir();
	write_truck(&dir, "truck", TRUCK);

	let files = files(&dir);
	let mut documents = Documents::new();
	let info = documents
		.open(&files, DocumentKind::Truck, "truck")
		.unwrap();
	let result = documents
		.set_attr(
			&info.doc_id,
			0,
			"/Truck/TruckData",
			"FuelCapacity",
			Some("350"),
		)
		.unwrap();

	assert_eq!(result.revision, 1);
	assert_eq!(result.value.as_deref(), Some("350"));
	assert!(result.dirty);

	match documents.set_attr(&info.doc_id, 0, "/Truck/TruckData", "FuelCapacity", None) {
		Err(DocumentError::StaleRevision {
			expected: 0,
			actual: 1,
			..
		}) => {}
		other => panic!("ожидалась устаревшая версия, получено {other:?}"),
	}

	let document = documents.get(&info.doc_id).unwrap().document();
	let element = sxmle_domain::xml::resolve(document, "/Truck/TruckData").unwrap();

	assert_eq!(element.attr_value("FuelCapacity").as_deref(), Some("350"));
	assert_eq!(documents.get(&info.doc_id).unwrap().info().revision, 1);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn добавляет_переставляет_и_удаляет_элементы() {
	let dir = work_dir();
	write_truck(&dir, "truck", TRUCK);

	let files = files(&dir);
	let mut documents = Documents::new();
	let info = documents
		.open(&files, DocumentKind::Truck, "truck")
		.unwrap();

	let added = documents
		.add_element(&info.doc_id, 0, "/Truck/GameData", "WinchSocket", None)
		.unwrap();

	assert_eq!(added.selector, "/Truck/GameData/WinchSocket[1]");
	assert_eq!(added.revision, 1);

	let moved = documents
		.move_element(&info.doc_id, 1, &added.selector, 0)
		.unwrap();

	assert_eq!(moved.selector, "/Truck/GameData/WinchSocket[0]");

	documents
		.set_text(&info.doc_id, 2, "/Truck/TruckData", "A & B")
		.unwrap();
	documents
		.remove_element(&info.doc_id, 3, &moved.selector)
		.unwrap();

	let document = documents.get(&info.doc_id).unwrap().document();

	assert_eq!(
		sxmle_domain::xml::resolve(document, "/Truck/TruckData")
			.unwrap()
			.text_value(),
		"A & B"
	);
	assert!(sxmle_domain::xml::resolve(document, "/Truck/GameData/WinchSocket[1]").is_err());
	assert_eq!(documents.get(&info.doc_id).unwrap().info().revision, 4);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn действия_крана_меняют_версию_только_при_изменении() {
	let dir = work_dir();
	write_truck(
		&dir,
		"truck",
		"<Truck><GameData><AddonSockets><Socket Names=\"MinicraneRU\" NamesBlock=\"FrameAddon\" /></AddonSockets></GameData></Truck>",
	);

	let files = files(&dir);
	let mut documents = Documents::new();
	let info = documents
		.open(&files, DocumentKind::Truck, "truck")
		.unwrap();
	let result = documents
		.set_crane(&info.doc_id, 0, Crane::Us, true)
		.unwrap();

	assert_eq!(result.revision, 1);
	assert!(result.dirty);

	let again = documents
		.set_crane(&info.doc_id, 1, Crane::Us, true)
		.unwrap();

	assert_eq!(again.revision, 1);
	assert!(again.dirty);

	let document = documents.get(&info.doc_id).unwrap().document();
	let socket =
		sxmle_domain::xml::resolve(document, "/Truck/GameData/AddonSockets/Socket").unwrap();

	assert_eq!(
		socket.attr_value("Names").as_deref(),
		Some("MinicraneRU, MinicraneUS")
	);

	let _ = fs::remove_dir_all(&dir);
}

/// Трак с краном RU, обычным прицепом и прицепом скаута.
const ACTIONS: &str = "<Truck><GameData><AddonSockets>\
<Socket Names=\"MinicraneRU\" NamesBlock=\"FrameAddon\"/>\
<Socket Names=\"FrameAddon\" NamesBlock=\"MinicraneRU\"/>\
<Socket Names=\"Trailer\" NamesBlock=\"FrameAddon\"/>\
<Socket Names=\"ScautTrailer\" NamesBlock=\"Trailer\"/>\
</AddonSockets></GameData></Truck>";

#[test]
fn сброс_действий_возвращает_снимок_и_считает_изменения() {
	let dir = work_dir();
	write_truck(&dir, "truck", ACTIONS);

	let files = files(&dir);
	let mut documents = Documents::new();
	let info = documents
		.open(&files, DocumentKind::Truck, "truck")
		.unwrap();
	let baseline = documents.action_baseline(&info.doc_id).unwrap();

	assert_eq!(
		baseline,
		ActionBaseline {
			crane_ru: true,
			crane_us: false,
			trailer_scout: true,
			trailer_truck: true,
			bandit: false,
		}
	);

	// Правки после снимка: второй кран и снятый прицеп скаута.
	documents
		.set_crane(&info.doc_id, 0, Crane::Us, true)
		.unwrap();
	documents
		.set_trailer(&info.doc_id, 1, Trailer::Scout, false)
		.unwrap();

	let report = documents.reset_actions(&info.doc_id, &baseline).unwrap();

	assert!(report.has_baseline);
	assert!(report.skipped.is_empty());
	assert_eq!(report.changed, 2, "снят второй кран и возвращён прицеп");
	assert_eq!(report.revision, 3);
	assert!(report.dirty);

	let document = documents.get(&info.doc_id).unwrap().document();

	assert!(actions::has_crane(document, Crane::Ru));
	assert!(!actions::has_crane(document, Crane::Us), "второй кран снят");
	assert!(actions::has_trailer(document, Trailer::Scout));

	let again = documents.reset_actions(&info.doc_id, &baseline).unwrap();

	assert_eq!(again.doc_id, info.doc_id);
	assert_eq!(again.changed, 0, "повторный сброс идемпотентен");
	assert_eq!(again.revision, 3, "версия без изменений не растёт");

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn сброс_действий_пропускает_отсутствующий_сокет() {
	let dir = work_dir();
	write_truck(
		&dir,
		"truck",
		"<Truck><GameData><AddonSockets><Socket Names=\"MinicraneUS\"/></AddonSockets></GameData></Truck>",
	);

	let files = files(&dir);
	let mut documents = Documents::new();
	let info = documents
		.open(&files, DocumentKind::Truck, "truck")
		.unwrap();
	let baseline = documents.action_baseline(&info.doc_id).unwrap();

	assert!(baseline.crane_us);

	documents
		.set_crane(&info.doc_id, 0, Crane::Us, false)
		.unwrap();

	let report = documents.reset_actions(&info.doc_id, &baseline).unwrap();

	assert!(report.has_baseline);
	assert_eq!(report.changed, 0);
	assert_eq!(report.skipped, ["MinicraneRU"], "имя отсутствующего сокета");
	assert_eq!(report.revision, 1, "без изменений версия не растёт");
	assert!(report.dirty, "правка до сброса осталась");

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn raw_документ_не_строит_вид_и_редактируется_без_него() {
	let dir = work_dir();
	write_truck(&dir, "truck", TRUCK);

	let files = files(&dir);
	let mut documents = Documents::new();
	let info = documents
		.open_raw(&files, DocumentKind::Truck, "truck")
		.unwrap();

	assert!(
		!documents.get(&info.doc_id).unwrap().view_built(),
		"вид не построен"
	);
	assert!(
		documents.get(&info.doc_id).unwrap().templates().is_none(),
		"шаблоны batch-документу не нужны"
	);

	let changed = documents
		.edit_raw(&info.doc_id, |tree| {
			resolve_mut(tree, "/Truck/TruckData")
				.map(|element| {
					element.set_attr_value("FuelCapacity", "210");
					1
				})
				.unwrap_or(0)
		})
		.unwrap();

	assert_eq!(changed, 1);
	assert!(
		!documents.get(&info.doc_id).unwrap().view_built(),
		"правка не строит вид"
	);

	let document = documents.get(&info.doc_id).unwrap();
	let element = resolve(document.document(), "/Truck/TruckData").unwrap();

	assert_eq!(element.attr_value("FuelCapacity").as_deref(), Some("210"));
	assert!(document.info().dirty);

	let saved = documents.save_with_bytes(&info.doc_id).unwrap();

	assert!(
		String::from_utf8_lossy(&saved.bytes).contains("FuelCapacity=\"210\""),
		"байты сохранения содержат правку"
	);
	assert_eq!(saved.info.doc_id, info.doc_id);
	assert!(!documents.get(&info.doc_id).unwrap().info().dirty);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn правка_raw_пересобирает_вид_открытого_документа() {
	let dir = work_dir();
	write_truck(&dir, "truck", TRUCK);

	let files = files(&dir);
	let mut documents = Documents::new();
	let info = documents
		.open(&files, DocumentKind::Truck, "truck")
		.unwrap();

	assert!(documents.get(&info.doc_id).unwrap().view_built());

	documents
		.edit_raw(&info.doc_id, |tree| {
			resolve_mut(tree, "/Truck/TruckData")
				.map(|element| {
					element.set_attr_value("FuelCapacity", "210");
					1
				})
				.unwrap_or(0)
		})
		.unwrap();

	let document = documents.get(&info.doc_id).unwrap();
	let view = resolve(document.view(), "/Truck/TruckData").unwrap();

	assert_eq!(
		view.attr_value("FuelCapacity").as_deref(),
		Some("210"),
		"вид открытого документа обновлён"
	);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn set_field_даёт_тот_же_xml_что_set_attr() {
	// Векторы формата значения: типизированное значение → текст атрибута.
	let vectors: [(FieldValue, &str); 6] = [
		(FieldValue::String("300".to_owned()), "300"),
		(FieldValue::Number(210.0), "210"),
		(FieldValue::Number(-0.25), "-0.25"),
		(FieldValue::Bool(true), "true"),
		(
			FieldValue::List(vec!["RU".to_owned(), "US".to_owned()]),
			"RU,US",
		),
		(
			FieldValue::Position(Position::new(1.5, 2.0, -3.0)),
			"(1.5; 2; -3)",
		),
	];

	for (value, expected) in vectors {
		let dir = work_dir();
		write_truck(&dir, "truck", TRUCK);

		let mut via_field = open_fresh(&dir);
		let result = via_field
			.set_field("doc-1", 0, "/Truck/TruckData", "FuelCapacity", &value)
			.unwrap();

		assert_eq!(
			result.value.as_deref(),
			Some(expected),
			"значение {value:?}"
		);

		let mut via_attr = open_fresh(&dir);
		via_attr
			.set_attr(
				"doc-1",
				0,
				"/Truck/TruckData",
				"FuelCapacity",
				Some(expected),
			)
			.unwrap();

		assert_eq!(
			via_field.get("doc-1").unwrap().document().to_xml(),
			via_attr.get("doc-1").unwrap().document().to_xml(),
			"XML совпадает для {value:?}"
		);

		let _ = fs::remove_dir_all(&dir);
	}
}

#[test]
fn set_field_удаляет_атрибут_и_не_меняет_версию_повтором() {
	let dir = work_dir();
	write_truck(&dir, "truck", TRUCK);

	let mut documents = open_fresh(&dir);
	let same = documents
		.set_field(
			"doc-1",
			0,
			"/Truck/TruckData",
			"FuelCapacity",
			&FieldValue::String("200".to_owned()),
		)
		.unwrap();

	assert_eq!(same.revision, 0, "совпавшее значение — не мутация");
	assert!(!same.dirty);

	let removed = documents
		.set_field(
			"doc-1",
			0,
			"/Truck/TruckData",
			"FuelCapacity",
			&FieldValue::Null,
		)
		.unwrap();

	assert_eq!(removed.revision, 1);
	assert_eq!(removed.value, None);
	assert!(removed.dirty);

	let element = resolve(
		documents.get("doc-1").unwrap().document(),
		"/Truck/TruckData",
	)
	.unwrap();

	assert_eq!(element.attr_value("FuelCapacity"), None, "атрибут удалён");

	let _ = fs::remove_dir_all(&dir);
}

/// Траки модов ссылаются на чужие наборы колёс и задают смещение колеса.
const TRUCK_WITH_REFERENCES: &str = r#"<Truck>
	<TruckData>
		<Wheels DefaultWheelType="wheels_a">
			<Wheel Type="wheel_front" Pos="(0; 1; 0)" />
		</Wheels>
		<CompatibleWheels Scale="0.65" Type="wheels_mrb_hvy_kaz/3280471" OffsetZ="0" RearOffsetZ="0" />
		<CompatibleWheels Scale="0.65" Type="wheels_quasi_mud_monster/3280471" OffsetZ="0.18" RearOffsetZ="0.18" />
	</TruckData>
</Truck>"#;

/// Правка `Scale` из интерфейса меняет один атрибут своего элемента.
///
/// Интерфейс шлёт `set_field` с селектором набора (`CompatibleWheels[1]`), а не
/// пересобирает список: ссылка `<файл>/<id>` и смещения соседей остаются.
#[test]
fn правка_scale_не_теряет_атрибуты_совместимых_наборов() {
	let dir = work_dir();
	write_truck(&dir, "truck", TRUCK_WITH_REFERENCES);

	let mut documents = open_fresh(&dir);
	documents
		.set_field(
			"doc-1",
			0,
			"/Truck/TruckData/CompatibleWheels[1]",
			"Scale",
			&FieldValue::Number(0.7),
		)
		.unwrap();

	let data = resolve(
		documents.get("doc-1").unwrap().document(),
		"/Truck/TruckData",
	)
	.unwrap();

	let wheels: Vec<(String, String, String, String)> = data
		.children_named("CompatibleWheels")
		.map(|element| {
			(
				element.attr_value("Type").unwrap_or_default(),
				element.attr_value("Scale").unwrap_or_default(),
				element.attr_value("OffsetZ").unwrap_or_default(),
				element.attr_value("RearOffsetZ").unwrap_or_default(),
			)
		})
		.collect();

	assert_eq!(
		wheels,
		[
			(
				"wheels_mrb_hvy_kaz/3280471".to_owned(),
				"0.65".to_owned(),
				"0".to_owned(),
				"0".to_owned()
			),
			(
				"wheels_quasi_mud_monster/3280471".to_owned(),
				"0.7".to_owned(),
				"0.18".to_owned(),
				"0.18".to_owned()
			),
		]
	);

	let _ = fs::remove_dir_all(&dir);
}
