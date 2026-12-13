//! Тесты реестра документов на фикстуре и обмена параметрами `.epf` с графом.
//!
//! Дерево игры даёт [`GameFixture`]: синтетическое из репозитория или локальное
//! `initialpak/`. Документы пишут на диск, поэтому тест берёт копию через
//! `GameFixture::writable`: оригинал фикстуры не меняется. Проверки графа
//! используют синтетическую фикстуру: им нужно точное содержимое файлов.

mod common;
mod fixture;

use std::fs;
use std::path::{Path, PathBuf};

use fixture::GameFixture;
use serde_json::Value;
use sxmle_app::documents::{DocumentError, DocumentInfo, DocumentKind, Documents};
use sxmle_app::epf::{self, EpfDocument, EpfScope, EpfVehicle, SelectorData};
use sxmle_app::game::{GameDirs, GameFiles};
use sxmle_app::graph::SharedTracker;
use sxmle_domain::game::entities::TruckAddon;
use sxmle_domain::xml::{SelectorError, resolve};
use sxmle_storage::zip::ZipArchive;

/// Второй трак: те же двигатель и установленный аддон, что у `ank_mk38`.
const TRUCK_B: &str = r#"<Truck>
	<TruckData FuelCapacity="50">
		<EngineSocket Type="e_ru_truck_modern" />
	</TruckData>
	<GameData Price="1">
		<AddonSockets>
			<Socket Names="AnkMk38Bumper" />
		</AddonSockets>
	</GameData>
</Truck>"#;

/// Второй трак только с двигателем: проверки общих документов.
const TRUCK_B_ENGINE: &str = r#"<Truck>
	<TruckData FuelCapacity="50">
		<EngineSocket Type="e_ru_truck_modern" />
	</TruckData>
	<GameData Price="1" />
</Truck>"#;

/// Рабочий каталог теста без фикстуры.
fn work_dir(name: &str) -> PathBuf {
	let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);

	let _ = fs::remove_dir_all(&dir);
	fs::create_dir_all(&dir).expect("рабочий каталог");

	dir
}

/// Файлы игры во временном каталоге.
fn files(root: &Path) -> GameFiles {
	GameFiles::new(
		GameDirs {
			root: root.to_path_buf(),
			classes: root.join("[media]/classes"),
			templates: root.join("[media]/_templates"),
			dlc: root.join("[media]/_dlc"),
			mods: root.join("mods"),
			mods_json: root.join("jsons/mods.json"),
		},
		None,
	)
}

/// Синтетическая фикстура с полной копией дерева и отдельным архивом.
fn synthetic(name: &str) -> GameFixture {
	GameFixture::synthetic(name).writable_all(&format!("{name}-work"))
}

/// Открытый основной документ.
fn open(
	fixture: &GameFixture,
	documents: &mut Documents,
	kind: DocumentKind,
	name: &str,
) -> DocumentInfo {
	documents
		.open(&fixture.files(), kind, name)
		.expect("открытие документа")
}

/// Пишет файл трака в копию фикстуры.
fn write_truck(fixture: &GameFixture, name: &str, source: &str) {
	fs::write(
		fixture.media.join(format!("classes/trucks/{name}.xml")),
		source,
	)
	.expect("файл трака");
}

/// Копирует аддон тюнинга в общий каталог: его видит любой трак.
///
/// `addon_files` ищет `<трак>_tuning` только у самого трака, поэтому чужой
/// тюнинг второму траку доступен лишь из `trucks/addons`.
fn install_addon_copy(fixture: &GameFixture, name: &str) {
	let source = fixture
		.media
		.join(format!("classes/trucks/ank_mk38_tuning/{name}.xml"));
	let target = fixture
		.media
		.join(format!("classes/trucks/addons/{name}.xml"));

	fs::copy(source, target).expect("копия аддона");
}

/// Читает файл `.epf`.
fn read_epf(path: &Path) -> epf::EpfFile {
	epf::read(path).expect("чтение .epf")
}

/// Изменяет значение связанного документа в профиле.
fn set_related_value(
	vehicle: &mut EpfVehicle,
	kind: DocumentKind,
	name: &str,
	selector: &str,
	attribute: &str,
	value: &str,
) {
	let record = vehicle
		.related
		.iter_mut()
		.find(|record| record.kind == kind && record.name == name)
		.expect("запись связанного документа");

	record
		.data
		.entry(selector.to_owned())
		.or_default()
		.insert(attribute.to_owned(), Value::String(value.to_owned()));
}

/// Изменяет значение аддона в профиле.
fn set_addon_value(
	vehicle: &mut EpfVehicle,
	name: &str,
	selector: &str,
	attribute: &str,
	value: &str,
) {
	let record = vehicle
		.addons
		.iter_mut()
		.find(|record| record.name == name)
		.expect("запись аддона");

	record
		.data
		.entry(selector.to_owned())
		.or_default()
		.insert(attribute.to_owned(), Value::String(value.to_owned()));
}

/// Значение атрибута реального дерева открытого документа.
fn attr_of(documents: &Documents, doc_id: &str, selector: &str, attribute: &str) -> Option<String> {
	let document = documents.get(doc_id).ok()?;

	resolve(document.document(), selector)
		.ok()?
		.attr_value(attribute)
}

/// Открытый документ вида с именем.
fn opened(documents: &Documents, kind: DocumentKind, name: &str) -> Option<DocumentInfo> {
	documents
		.list()
		.into_iter()
		.find(|info| info.kind == kind && info.name == name)
}

/// Значение атрибута документа вида с именем.
fn opened_attr(
	documents: &Documents,
	kind: DocumentKind,
	name: &str,
	selector: &str,
	attribute: &str,
) -> Option<String> {
	let info = opened(documents, kind, name)?;

	attr_of(documents, &info.doc_id, selector, attribute)
}

/// Итог пакетного импорта по общему двигателю.
struct SharedOutcome {
	/// Крутящий момент двигателя после импорта.
	torque: Option<String>,
	/// Сколько записей пропущено из-за даты.
	shared: u32,
	/// Сколько записей перезаписано более свежей датой.
	overridden: u32,
}

/// Импортирует два профиля с общим двигателем и разными датами.
fn shared_package(
	prefix: &str,
	a_date: Option<&str>,
	b_date: Option<&str>,
	a_torque: &str,
	b_torque: &str,
) -> SharedOutcome {
	let fixture = synthetic(prefix);

	write_truck(&fixture, "truck_b", TRUCK_B_ENGINE);

	let files = fixture.files();
	let mut documents = Documents::new();
	let a = open(&fixture, &mut documents, DocumentKind::Truck, "ank_mk38");
	let b = open(&fixture, &mut documents, DocumentKind::Truck, "truck_b");
	let path = fixture.root.join("package.epf");
	let scope = EpfScope::default();

	documents
		.export_epf(&files, &a.doc_id, &path, scope)
		.expect("экспорт A");
	documents
		.export_epf(&files, &b.doc_id, &path, scope)
		.expect("экспорт B");

	let mut file = read_epf(&path);

	for vehicle in &mut file.vehicles {
		let (date, torque) = if vehicle.info.name == "ank_mk38" {
			(a_date, a_torque)
		} else {
			(b_date, b_torque)
		};

		vehicle.exported_at = date.map(str::to_owned);

		let record = vehicle
			.related
			.iter_mut()
			.find(|record| {
				record.kind == DocumentKind::Engines && record.name == "e_ru_truck_modern"
			})
			.expect("запись двигателя");

		record.exported_at = date.map(str::to_owned);
		record
			.data
			.entry("/EngineVariants/Engine".to_owned())
			.or_default()
			.insert("Torque".to_owned(), Value::String(torque.to_owned()));
	}

	epf::write_file(&path, &file).expect("запись пакета");

	let mut shared = SharedTracker::new();

	documents
		.import_epf(&files, &a.doc_id, &path, scope, &mut shared)
		.expect("импорт A");
	let second = documents
		.import_epf(&files, &b.doc_id, &path, scope, &mut shared)
		.expect("импорт B");

	SharedOutcome {
		torque: opened_attr(
			&documents,
			DocumentKind::Engines,
			"e_ru_truck_modern",
			"/EngineVariants/Engine",
			"Torque",
		),
		shared: second.shared,
		overridden: second.overridden,
	}
}

#[test]
fn изменяет_и_сохраняет_трак_фикстуры() {
	let fixture = GameFixture::new("documents-save").writable("documents-save-work");
	let files = fixture.files();
	let mut documents = Documents::new();
	let info = documents
		.open(&files, DocumentKind::Truck, "ank_mk38")
		.expect("открытие трака фикстуры");

	assert_eq!(info.archive_name, "[media]\\classes\\trucks\\ank_mk38.xml");
	assert!(info.path.ends_with("ank_mk38.xml"));

	let path = PathBuf::from(&info.path);
	let original = fs::read_to_string(&path).expect("исходный файл");
	let result = documents
		.set_attr(
			&info.doc_id,
			info.revision,
			"/Truck/TruckData",
			"FuelCapacity",
			Some("210"),
		)
		.expect("правка атрибута");

	assert_eq!(result.value.as_deref(), Some("210"));
	assert!(
		documents
			.dirty()
			.iter()
			.any(|item| item.doc_id == info.doc_id)
	);

	let saved = documents.save(&info.doc_id).expect("сохранение трака");

	assert!(saved.bytes > 0.0);
	assert!(documents.dirty().is_empty());

	let text = fs::read_to_string(&path).expect("сохранённый файл");

	assert!(!text.is_empty());
	assert!(
		text.contains("FuelCapacity=\"210\""),
		"значение не записано"
	);
	assert!(text.matches("\r\n").count() > 1, "нет CRLF");
	assert!(
		!text.replace("\r\n", "").contains('\n'),
		"есть одиночный LF"
	);
	assert!(!original.is_empty());

	let reopened = files.read_document(&path).expect("повторное чтение");
	let element = resolve(&reopened, "/Truck/TruckData").expect("элемент TruckData");

	assert_eq!(element.attr_value("FuelCapacity").as_deref(), Some("210"));

	let mut documents = Documents::new();
	let info = documents
		.open(&files, DocumentKind::Truck, "ank_mk38")
		.expect("открытие сохранённого трака");

	assert_eq!(info.revision, 0);
	assert!(!info.dirty);
	assert!(info.archive_name.ends_with("ank_mk38.xml"));

	let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn сброс_возвращает_сохранённые_значения() {
	let fixture = GameFixture::new("documents-reset").writable("documents-reset-work");
	let files = fixture.files();
	let mut documents = Documents::new();
	let info = documents
		.open(&files, DocumentKind::Truck, "ank_mk38")
		.expect("открытие трака фикстуры");
	let path = PathBuf::from(&info.path);
	let original = fs::read_to_string(&path).expect("исходный файл");

	documents
		.set_attr(
			&info.doc_id,
			info.revision,
			"/Truck/TruckData",
			"FuelCapacity",
			Some("210"),
		)
		.expect("правка атрибута");
	documents.save(&info.doc_id).expect("сохранение трака");

	let reset = documents
		.reset(&info.doc_id, &files)
		.expect("сброс документа");

	assert!(!reset.dirty);
	assert_eq!(reset.revision, 2);

	let document = documents.get(&info.doc_id).expect("документ после сброса");
	let element = resolve(document.document(), "/Truck/TruckData").expect("элемент TruckData");

	assert_eq!(element.attr_value("FuelCapacity").as_deref(), Some("210"));

	fs::write(&path, &original).expect("возврат исходного файла");
	documents
		.reset(&info.doc_id, &files)
		.expect("сброс на исходный файл");

	let document = documents.get(&info.doc_id).expect("документ после сброса");
	let element = resolve(document.document(), "/Truck/TruckData").expect("элемент TruckData");

	assert_eq!(element.attr_value("FuelCapacity").as_deref(), Some("200"));

	let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn обменивается_параметрами_epf() {
	let fixture = GameFixture::new("documents-epf").writable("documents-epf-work");
	let files = fixture.files();
	let mut documents = Documents::new();
	let info = documents
		.open(&files, DocumentKind::Truck, "ank_mk38")
		.expect("открытие трака фикстуры");
	let path = fixture.root.join("ank_mk38.epf");
	let scope = EpfScope {
		main: true,
		related: false,
		addons: false,
		actions: false,
	};
	let exported = documents
		.export_epf(&files, &info.doc_id, &path, scope)
		.expect("экспорт параметров");

	assert!(!exported.path.is_empty());
	assert!(path.is_file());

	documents
		.set_attr(
			&info.doc_id,
			info.revision,
			"/Truck/TruckData",
			"FuelCapacity",
			Some("1"),
		)
		.expect("правка атрибута");

	let imported = documents
		.import_epf(
			&files,
			&info.doc_id,
			&path,
			scope,
			&mut SharedTracker::new(),
		)
		.expect("импорт параметров");

	// Импорт записывает только отличающиеся значения: изменён один FuelCapacity.
	assert_eq!(imported.attributes, 1);
	assert_eq!(imported.skipped, 0);
	assert!(imported.dirty);

	let document = documents.get(&info.doc_id).expect("документ после импорта");
	let element = resolve(document.document(), "/Truck/TruckData").expect("элемент TruckData");

	assert_eq!(element.attr_value("FuelCapacity").as_deref(), Some("200"));

	let _ = fs::remove_dir_all(&fixture.root);
}

/// Модель аддона из эффективного вида открытого документа.
fn addon(documents: &Documents, doc_id: &str) -> TruckAddon {
	let document = documents.get(doc_id).expect("открытый документ");

	TruckAddon::from_document(document.view(), document.templates()).expect("модель аддона")
}

#[test]
fn наследует_и_материализует_поля_аддона() {
	let fixture = GameFixture::new("documents-inherit").writable("documents-inherit-work");
	let files = fixture.files();
	let path = fixture
		.media
		.join("classes/trucks/addons/dan_96320_frame_addon_kung.xml");
	let parent_path = fixture
		.media
		.join("classes/trucks/addons/frame_addon_kung.xml");
	let parent_before = fs::read(&parent_path).expect("родительский файл");
	let mut documents = Documents::new();
	let info = documents
		.open_at(&files, DocumentKind::Addon, &path)
		.expect("открытие аддона");
	let inherited = addon(&documents, &info.doc_id);
	let data = inherited.truck_data.as_ref().expect("TruckData из предка");

	assert_eq!(data.repairs_capacity.value, Some(800));
	assert_eq!(data.wheel_repairs_capacity.value, Some(6));
	assert_eq!(data.fuel_capacity.value, None);

	let document = documents.get(&info.doc_id).expect("документ");
	assert!(
		resolve(document.document(), "/TruckAddon/TruckData").is_err(),
		"в исходном файле ветки ещё нет"
	);

	documents
		.set_attr(
			&info.doc_id,
			info.revision,
			"/TruckAddon/TruckData",
			"FuelCapacity",
			Some("300"),
		)
		.expect("правка унаследованного поля");

	let document = documents.get(&info.doc_id).expect("документ");
	let element =
		resolve(document.document(), "/TruckAddon/TruckData").expect("ветка в открытом файле");

	assert_eq!(element.attr_value("FuelCapacity").as_deref(), Some("300"));
	assert_eq!(
		element.attr_value("RepairsCapacity"),
		None,
		"остальные значения продолжают наследоваться"
	);
	assert_eq!(
		fs::read(&parent_path).expect("родительский файл"),
		parent_before,
		"предок не изменился"
	);

	let after = addon(&documents, &info.doc_id);
	let data = after.truck_data.as_ref().expect("TruckData");

	assert_eq!(data.fuel_capacity.value, Some(300));
	assert_eq!(data.repairs_capacity.value, Some(800));

	documents.save(&info.doc_id).expect("сохранение аддона");

	let text = fs::read_to_string(&path).expect("сохранённый файл");

	assert!(text.contains("TruckData"));
	assert!(text.contains("FuelCapacity=\"300\""));
	assert_eq!(
		fs::read(&parent_path).expect("родительский файл"),
		parent_before,
		"предок не записан"
	);

	let mut documents = Documents::new();
	let info = documents
		.open_at(&files, DocumentKind::Addon, &path)
		.expect("повторное открытие");
	let data = addon(&documents, &info.doc_id)
		.truck_data
		.expect("TruckData");

	assert_eq!(data.fuel_capacity.value, Some(300));
	assert_eq!(data.repairs_capacity.value, Some(800));

	let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn правка_несуществующего_пути_отклоняется() {
	let root = work_dir("documents-missing-path");

	fs::create_dir_all(root.join("[media]/classes/trucks")).expect("каталог траков");
	fs::create_dir_all(root.join("[media]/_templates")).expect("каталог шаблонов");
	fs::write(
		root.join("[media]/classes/trucks/truck.xml"),
		"<Truck>\r\n\t<GameData Price=\"1\" />\r\n</Truck>\r\n",
	)
	.expect("файл трака");

	let files = files(&root);
	let mut documents = Documents::new();
	let info = documents
		.open(&files, DocumentKind::Truck, "truck")
		.expect("открытие трака");
	let before = documents
		.get(&info.doc_id)
		.expect("документ")
		.document()
		.to_xml();

	match documents.set_attr(
		&info.doc_id,
		info.revision,
		"/Truck/Missing/Deep",
		"Attribute",
		Some("1"),
	) {
		Err(DocumentError::Selector(SelectorError::NotFound(_))) => {}
		other => panic!("ожидалась NotFound, получено {other:?}"),
	}

	let document = documents.get(&info.doc_id).expect("документ");

	assert_eq!(document.document().to_xml(), before, "дерево не изменилось");
	assert_eq!(document.info().revision, 0, "версия не растёт");

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn модель_трака_читается_из_вида() {
	let fixture = synthetic("documents-truck-view");
	let mut documents = Documents::new();
	let info = open(&fixture, &mut documents, DocumentKind::Truck, "ank_mk38");
	let truck = documents.truck(&info.doc_id).expect("модель трака");
	let data = truck.truck_data.expect("TruckData");

	assert_eq!(data.fuel_capacity.value, Some(200));
	assert_eq!(
		data.back_steer_speed.value,
		Some(0.025),
		"унаследовано из шаблона _templates"
	);

	let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn экспорт_включает_связанные_и_аддоны() {
	let fixture = synthetic("epf-graph-export");
	let files = fixture.files();
	let mut documents = Documents::new();
	let main = open(&fixture, &mut documents, DocumentKind::Truck, "ank_mk38");
	let path = fixture.root.join("vehicle.epf");
	let report = documents
		.export_epf(&files, &main.doc_id, &path, EpfScope::default())
		.expect("экспорт графа");

	assert!(report.related >= 4, "связанных: {}", report.related);
	assert!(report.addons >= 1, "аддонов: {}", report.addons);
	assert!(path.is_file());

	let file = read_epf(&path);

	assert_eq!(file.version, epf::VERSION);
	assert_eq!(file.vehicles.len(), 1);

	let vehicle = &file.vehicles[0];
	let related: Vec<(DocumentKind, &str)> = vehicle
		.related
		.iter()
		.map(|record| (record.kind, record.name.as_str()))
		.collect();

	for (kind, name) in [
		(DocumentKind::Engines, "e_ru_truck_modern"),
		(DocumentKind::Gearboxes, "gearboxes_scouts"),
		(DocumentKind::Suspensions, "s_ank_mk38"),
		(DocumentKind::Winches, "winches_scouts"),
		(DocumentKind::Wheels, "wheels_superheavy_single"),
	] {
		assert!(
			related.contains(&(kind, name)),
			"{name} нет в графе: {related:?}"
		);
	}

	let addons: Vec<&str> = vehicle
		.addons
		.iter()
		.map(|record| record.name.as_str())
		.collect();

	assert!(addons.contains(&"ank_mk38_bumper_1"));
	assert!(
		!addons.contains(&"ank_mk38_sideboard_2"),
		"неустановленный аддон не экспортируется"
	);
	assert!(
		vehicle
			.data
			.get("/Truck/TruckData")
			.is_some_and(|values| values.contains_key("FuelCapacity"))
	);
	assert!(
		!vehicle
			.data
			.values()
			.any(|values| values.contains_key("_template")),
		"служебные атрибуты не попали в data"
	);

	let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn импорт_применяет_связанные_и_аддоны() {
	let fixture = synthetic("epf-graph-import");

	write_truck(&fixture, "truck_b", TRUCK_B);

	let files = fixture.files();
	let mut documents = Documents::new();
	let main = open(&fixture, &mut documents, DocumentKind::Truck, "ank_mk38");
	let path = fixture.root.join("vehicle.epf");
	let scope = EpfScope::default();

	documents
		.export_epf(&files, &main.doc_id, &path, scope)
		.expect("экспорт графа");

	let mut file = read_epf(&path);
	let vehicle = &mut file.vehicles[0];

	vehicle.info.name = "truck_b".to_owned();
	set_related_value(
		vehicle,
		DocumentKind::Engines,
		"e_ru_truck_modern",
		"/EngineVariants/Engine",
		"Torque",
		"123456",
	);
	set_addon_value(
		vehicle,
		"ank_mk38_bumper_1",
		"/TruckAddon/TruckData",
		"RepairsCapacity",
		"900",
	);
	epf::write_file(&path, &file).expect("запись файла");

	install_addon_copy(&fixture, "ank_mk38_bumper_1");

	// Каталог аддонов кэшируется в GameFiles: после изменения дерева нужен
	// новый контекст, как в приложении (файлы создаются на команду).
	let files = fixture.files();
	let target = open(&fixture, &mut documents, DocumentKind::Truck, "truck_b");
	let report = documents
		.import_epf(
			&files,
			&target.doc_id,
			&path,
			scope,
			&mut SharedTracker::new(),
		)
		.expect("импорт графа");

	assert!(report.related >= 1, "связанных: {}", report.related);
	assert!(report.addons >= 1, "аддонов: {}", report.addons);
	assert_eq!(
		opened_attr(
			&documents,
			DocumentKind::Engines,
			"e_ru_truck_modern",
			"/EngineVariants/Engine",
			"Torque"
		)
		.as_deref(),
		Some("123456")
	);
	assert_eq!(
		opened_attr(
			&documents,
			DocumentKind::Addon,
			"ank_mk38_bumper_1",
			"/TruckAddon/TruckData",
			"RepairsCapacity"
		)
		.as_deref(),
		Some("900")
	);
	assert_eq!(
		attr_of(
			&documents,
			&target.doc_id,
			"/Truck/TruckData",
			"FuelCapacity"
		)
		.as_deref(),
		Some("200")
	);

	let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn экспорт_не_добавляет_чужие_профили() {
	let fixture = synthetic("epf-graph-only-a");

	write_truck(&fixture, "truck_b", TRUCK_B_ENGINE);

	let files = fixture.files();
	let mut documents = Documents::new();
	let main = open(&fixture, &mut documents, DocumentKind::Truck, "ank_mk38");
	let other = open(&fixture, &mut documents, DocumentKind::Truck, "truck_b");
	let path = fixture.root.join("a.epf");

	documents
		.export_epf(&files, &main.doc_id, &path, EpfScope::default())
		.expect("экспорт A");

	let file = read_epf(&path);

	assert_eq!(file.vehicles.len(), 1, "профиль B не добавлен");
	assert_eq!(file.vehicles[0].info.name, "ank_mk38");

	let engines = file.vehicles[0]
		.related
		.iter()
		.filter(|record| record.kind == DocumentKind::Engines)
		.count();

	assert_eq!(engines, 1, "общий двигатель — одна запись");
	assert_ne!(main.doc_id, other.doc_id);

	let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn импорт_применяет_только_выбранный_профиль() {
	let fixture = synthetic("epf-import-profile");

	write_truck(&fixture, "truck_b", TRUCK_B_ENGINE);

	let files = fixture.files();
	let mut documents = Documents::new();
	let a = open(&fixture, &mut documents, DocumentKind::Truck, "ank_mk38");
	let b = open(&fixture, &mut documents, DocumentKind::Truck, "truck_b");
	let path = fixture.root.join("both.epf");
	let scope = EpfScope::default();

	documents
		.export_epf(&files, &a.doc_id, &path, scope)
		.expect("экспорт A");
	documents
		.export_epf(&files, &b.doc_id, &path, scope)
		.expect("экспорт B");

	let mut file = read_epf(&path);

	assert_eq!(file.vehicles.len(), 2);

	for vehicle in &mut file.vehicles {
		if vehicle.info.name == "ank_mk38" {
			vehicle
				.data
				.entry("/Truck/TruckData".to_owned())
				.or_default()
				.insert("FuelCapacity".to_owned(), Value::String("201".to_owned()));
			set_related_value(
				vehicle,
				DocumentKind::Engines,
				"e_ru_truck_modern",
				"/EngineVariants/Engine",
				"Torque",
				"111111",
			);
		} else {
			vehicle
				.data
				.entry("/Truck/TruckData".to_owned())
				.or_default()
				.insert("FuelCapacity".to_owned(), Value::String("51".to_owned()));
			set_related_value(
				vehicle,
				DocumentKind::Engines,
				"e_ru_truck_modern",
				"/EngineVariants/Engine",
				"Torque",
				"222222",
			);
		}
	}

	epf::write_file(&path, &file).expect("запись файла");

	let b_before = documents
		.get(&b.doc_id)
		.expect("документ B")
		.document()
		.to_xml();
	let b_path = PathBuf::from(&b.path);
	let b_file_before = fs::read(&b_path).expect("файл B");

	let report = documents
		.import_epf(&files, &a.doc_id, &path, scope, &mut SharedTracker::new())
		.expect("импорт A");

	assert_eq!(
		attr_of(&documents, &a.doc_id, "/Truck/TruckData", "FuelCapacity").as_deref(),
		Some("201")
	);
	assert_eq!(
		opened_attr(
			&documents,
			DocumentKind::Engines,
			"e_ru_truck_modern",
			"/EngineVariants/Engine",
			"Torque"
		)
		.as_deref(),
		Some("111111"),
		"применён профиль A"
	);
	assert_eq!(
		documents
			.get(&b.doc_id)
			.expect("документ B")
			.document()
			.to_xml(),
		b_before,
		"основной файл B не изменён"
	);
	assert_eq!(fs::read(&b_path).expect("файл B"), b_file_before);
	assert!(report.related >= 1);

	let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn общий_двигатель_виден_другому_авто() {
	let fixture = synthetic("epf-shared-visible");

	write_truck(&fixture, "truck_b", TRUCK_B_ENGINE);

	let files = fixture.files();
	let mut documents = Documents::new();
	let a = open(&fixture, &mut documents, DocumentKind::Truck, "ank_mk38");
	let b = open(&fixture, &mut documents, DocumentKind::Truck, "truck_b");
	let path = fixture.root.join("a.epf");
	let scope = EpfScope::default();

	documents
		.export_epf(&files, &a.doc_id, &path, scope)
		.expect("экспорт A");

	let mut file = read_epf(&path);

	set_related_value(
		&mut file.vehicles[0],
		DocumentKind::Engines,
		"e_ru_truck_modern",
		"/EngineVariants/Engine",
		"Torque",
		"777777",
	);
	epf::write_file(&path, &file).expect("запись файла");

	documents
		.import_epf(&files, &a.doc_id, &path, scope, &mut SharedTracker::new())
		.expect("импорт A");

	let b_path = PathBuf::from(&b.path);
	let b_file_before = fs::read(&b_path).expect("файл B");
	let graph =
		sxmle_app::graph::open_graph(&mut documents, &files, &b, true, false).expect("граф B");

	assert!(
		graph
			.related
			.iter()
			.any(|info| info.name == "e_ru_truck_modern"),
		"B открывает тот же двигатель"
	);
	assert_eq!(
		opened_attr(
			&documents,
			DocumentKind::Engines,
			"e_ru_truck_modern",
			"/EngineVariants/Engine",
			"Torque"
		)
		.as_deref(),
		Some("777777"),
		"правка общего двигателя видна B"
	);
	assert_eq!(
		fs::read(&b_path).expect("файл B"),
		b_file_before,
		"файл B не тронут"
	);

	let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn связанный_ищется_по_имени_если_путь_другой() {
	let fixture = synthetic("epf-match-name");
	let files = fixture.files();
	let mut documents = Documents::new();
	let main = open(&fixture, &mut documents, DocumentKind::Truck, "ank_mk38");
	let path = fixture.root.join("a.epf");
	let scope = EpfScope::default();

	documents
		.export_epf(&files, &main.doc_id, &path, scope)
		.expect("экспорт A");

	let mut file = read_epf(&path);
	let record = file.vehicles[0]
		.related
		.iter_mut()
		.find(|record| record.kind == DocumentKind::Engines)
		.expect("запись двигателя");

	record.archive_name = "[media]\\classes\\engines\\other.xml".to_owned();
	record
		.data
		.entry("/EngineVariants/Engine".to_owned())
		.or_default()
		.insert("Torque".to_owned(), Value::String("654321".to_owned()));
	epf::write_file(&path, &file).expect("запись файла");

	let report = documents
		.import_epf(
			&files,
			&main.doc_id,
			&path,
			scope,
			&mut SharedTracker::new(),
		)
		.expect("импорт A");

	assert_eq!(
		opened_attr(
			&documents,
			DocumentKind::Engines,
			"e_ru_truck_modern",
			"/EngineVariants/Engine",
			"Torque"
		)
		.as_deref(),
		Some("654321"),
		"двигатель найден по уникальному имени"
	);
	assert!(report.related >= 1);

	let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn неоднозначное_имя_пропускается() {
	let fixture = synthetic("epf-ambiguous");
	let tuning = fixture
		.media
		.join("classes/trucks/ank_mk38_tuning/repair_kit.xml");
	let generic = fixture.media.join("classes/trucks/addons/repair_kit.xml");
	let addon = |capacity: u32| {
		format!(
			r#"<TruckAddon>
	<TruckData RepairsCapacity="{capacity}" />
	<GameData><InstallSocket Type="AnkMk38Bumper" /></GameData>
</TruckAddon>"#
		)
	};

	fs::write(&tuning, addon(1)).expect("аддон тюнинга");
	fs::write(&generic, addon(2)).expect("аддон addons");

	let files = fixture.files();
	let mut documents = Documents::new();
	let main = open(&fixture, &mut documents, DocumentKind::Truck, "ank_mk38");
	let path = fixture.root.join("a.epf");
	let scope = EpfScope::default();

	documents
		.export_epf(&files, &main.doc_id, &path, scope)
		.expect("экспорт A");

	let mut file = read_epf(&path);
	let duplicates: Vec<&mut EpfDocument> = file.vehicles[0]
		.addons
		.iter_mut()
		.filter(|record| record.name == "repair_kit")
		.collect();

	assert_eq!(duplicates.len(), 2, "оба аддона в графе");

	for record in duplicates {
		record.archive_name = "[media]\\classes\\trucks\\addons\\other.xml".to_owned();
	}

	epf::write_file(&path, &file).expect("запись файла");

	let report = documents
		.import_epf(
			&files,
			&main.doc_id,
			&path,
			scope,
			&mut SharedTracker::new(),
		)
		.expect("импорт A");

	assert_eq!(report.missing_addons, 2, "неоднозначное имя пропущено");
	assert_eq!(report.addons, 1, "остальные аддоны применены");

	let repair: Vec<DocumentInfo> = documents
		.list()
		.into_iter()
		.filter(|info| info.kind == DocumentKind::Addon && info.name == "repair_kit")
		.collect();

	assert_eq!(repair.len(), 2);

	for info in repair {
		assert_eq!(
			attr_of(
				&documents,
				&info.doc_id,
				"/TruckAddon/TruckData",
				"RepairsCapacity"
			)
			.as_deref(),
			Some(if info.path.contains("_tuning") {
				"1"
			} else {
				"2"
			}),
			"документ не тронут"
		);
	}

	let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn аддоны_только_установленные() {
	let fixture = synthetic("epf-addons-installed");
	let sideboard_path = fixture
		.media
		.join("classes/trucks/addons/ank_mk38_sideboard_2.xml");
	let sideboard_before = fs::read(&sideboard_path).expect("файл аддона");

	let files = fixture.files();
	let mut documents = Documents::new();
	let main = open(&fixture, &mut documents, DocumentKind::Truck, "ank_mk38");
	let path = fixture.root.join("a.epf");
	let scope = EpfScope::default();

	documents
		.export_epf(&files, &main.doc_id, &path, scope)
		.expect("экспорт A");

	let mut file = read_epf(&path);
	let exported: Vec<&str> = file.vehicles[0]
		.addons
		.iter()
		.map(|record| record.name.as_str())
		.collect();

	assert!(exported.contains(&"ank_mk38_bumper_1"));
	assert!(!exported.contains(&"ank_mk38_sideboard_2"));

	file.vehicles[0].addons.push(EpfDocument {
		kind: DocumentKind::Addon,
		name: "ank_mk38_sideboard_2".to_owned(),
		dlc: None,
		mod_name: None,
		archive_name: "[media]\\classes\\trucks\\addons\\ank_mk38_sideboard_2.xml".to_owned(),
		exported_at: Some("2026-12-06T12:00:00Z".to_owned()),
		data: SelectorData::from([(
			"/TruckAddon/TruckData".to_owned(),
			epf::AttributeData::from([(
				"FuelCapacity".to_owned(),
				Value::String("123".to_owned()),
			)]),
		)]),
	});
	epf::write_file(&path, &file).expect("запись файла");

	let report = documents
		.import_epf(
			&files,
			&main.doc_id,
			&path,
			scope,
			&mut SharedTracker::new(),
		)
		.expect("импорт A");

	assert_eq!(report.missing_addons, 1, "неустановленный аддон пропущен");
	assert!(
		opened(&documents, DocumentKind::Addon, "ank_mk38_sideboard_2").is_none(),
		"неустановленный аддон не открыт"
	);
	assert_eq!(
		fs::read(&sideboard_path).expect("файл аддона"),
		sideboard_before
	);

	let _ = fs::remove_dir_all(&fixture.root);
}

#[test]
fn общий_файл_свежий_экспорт_побеждает() {
	let outcome = shared_package(
		"epf-shared-newer",
		Some("2026-12-05T12:00:00Z"),
		Some("2026-12-06T12:00:00Z"),
		"111111",
		"222222",
	);

	assert_eq!(outcome.torque.as_deref(), Some("222222"));
	assert_eq!(outcome.overridden, 1);
	assert_eq!(outcome.shared, 0);
}

#[test]
fn общий_файл_старый_экспорт_пропускается() {
	let outcome = shared_package(
		"epf-shared-older",
		Some("2026-12-06T12:00:00Z"),
		Some("2026-12-05T12:00:00Z"),
		"111111",
		"222222",
	);

	assert_eq!(outcome.torque.as_deref(), Some("111111"));
	assert_eq!(outcome.shared, 1);
	assert_eq!(outcome.overridden, 0);
}

#[test]
fn равные_даты_и_без_даты_первое_авто() {
	let equal = shared_package(
		"epf-shared-equal",
		Some("2026-12-06T12:00:00Z"),
		Some("2026-12-06T12:00:00Z"),
		"111111",
		"222222",
	);

	assert_eq!(equal.torque.as_deref(), Some("111111"));
	assert_eq!(equal.shared, 1);

	let empty = shared_package("epf-shared-empty", None, None, "111111", "222222");

	assert_eq!(empty.torque.as_deref(), Some("111111"));
	assert_eq!(empty.shared, 1);
}

#[test]
fn импортирует_и_экспортирует_граф() {
	let fixture = synthetic("documents-graph");
	let files = fixture.files();
	let mut documents = Documents::new();
	let main = open(&fixture, &mut documents, DocumentKind::Truck, "ank_mk38");
	let path = fixture.root.join("graph.epf");
	let scope = EpfScope::default();

	documents
		.export_epf(&files, &main.doc_id, &path, scope)
		.expect("экспорт графа");

	let mut file = read_epf(&path);

	assert_eq!(file.version, epf::VERSION);
	assert_eq!(file.vehicles.len(), 1);

	file.vehicles[0].info.name = "truck_b".to_owned();
	set_related_value(
		&mut file.vehicles[0],
		DocumentKind::Engines,
		"e_ru_truck_modern",
		"/EngineVariants/Engine",
		"Torque",
		"190000",
	);
	set_addon_value(
		&mut file.vehicles[0],
		"ank_mk38_bumper_1",
		"/TruckAddon/TruckData",
		"RepairsCapacity",
		"900",
	);
	epf::write_file(&path, &file).expect("запись файла");

	write_truck(&fixture, "truck_b", TRUCK_B);
	install_addon_copy(&fixture, "ank_mk38_bumper_1");

	// Каталог аддонов кэшируется в GameFiles: после изменения дерева — новый
	// контекст, как в приложении (файлы создаются на команду).
	let files = fixture.files();
	let target = open(&fixture, &mut documents, DocumentKind::Truck, "truck_b");

	documents
		.import_epf(
			&files,
			&target.doc_id,
			&path,
			scope,
			&mut SharedTracker::new(),
		)
		.expect("импорт графа");

	let saved = documents.save_all().expect("сохранение графа");

	assert!(saved.len() >= 3, "сохранено документов: {}", saved.len());

	let target_path = PathBuf::from(&target.path);
	let truck = fs::read_to_string(&target_path).expect("файл трака");

	assert!(truck.contains("FuelCapacity=\"200\""));

	let engine_path = files
		.resolve("engines", "e_ru_truck_modern")
		.expect("файл двигателя");
	let engine = fs::read_to_string(&engine_path).expect("двигатель");

	assert!(engine.contains("Torque=\"190000\""));

	let addon_path = fixture
		.media
		.join("classes/trucks/addons/ank_mk38_bumper_1.xml");
	let addon = fs::read_to_string(&addon_path).expect("аддон");

	assert!(addon.contains("RepairsCapacity=\"900\""));

	// Архив пересобирается из копии mainTemp: изменённые файлы попадают в записи.
	sxmle_app::archive::update_from_dir(&fixture.archive, &fixture.root, |_, _| {})
		.expect("пересборка архива");

	let archive = ZipArchive::open(&fixture.archive).expect("открытие архива");
	let entry = |name: &str| -> Vec<u8> {
		let meta = archive
			.entries()
			.iter()
			.find(|entry| entry.name == name)
			.expect("запись архива");

		archive.read(meta).expect("чтение записи")
	};
	let target_entry = entry(&target.archive_name);

	assert!(
		String::from_utf8_lossy(&target_entry).contains("FuelCapacity=\"200\""),
		"архив содержит новый основной файл"
	);

	let _ = fs::remove_dir_all(&fixture.root);
}
