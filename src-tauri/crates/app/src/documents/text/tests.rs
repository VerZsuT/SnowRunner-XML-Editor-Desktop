//! Тесты текста реального дерева и замены дерева (`sxmle_read_file`/`write_file`).

use std::fs;
use std::path::{Path, PathBuf};

use sxmle_domain::xml::{DocumentEncoding, resolve};

use super::*;
use crate::documents::DocumentKind;
use crate::game::{GameDirs, GameFiles};
use crate::paths::{DataMode, Paths};

/// Файл трака для тестов полного доступа.
const TRUCK: &str = "<Truck>\r\n\t<TruckData FuelCapacity=\"200\" />\r\n</Truck>\r\n";

/// Каталог теста с каталогами игры.
fn work_dir(prefix: &str) -> PathBuf {
	let dir = crate::test_support::temp_dir(prefix);

	fs::create_dir_all(dir.join("mainTemp/[media]/classes/trucks")).unwrap();
	fs::create_dir_all(dir.join("mainTemp/[media]/_templates")).unwrap();

	dir
}

/// Файлы игры во временном каталоге.
fn files(dir: &Path) -> GameFiles {
	GameFiles::new(GameDirs::from_paths(&paths(dir)), None)
}

/// Пути программы во временном каталоге.
fn paths(dir: &Path) -> Paths {
	Paths {
		root: dir.to_path_buf(),
		data_root: dir.to_path_buf(),
		mode: DataMode::Installed,
	}
}

/// Путь файла трака.
fn truck_path(dir: &Path, name: &str) -> PathBuf {
	dir.join(format!("mainTemp/[media]/classes/trucks/{name}.xml"))
}

/// Открывает документ трака и возвращает его идентификатор.
fn open_truck(documents: &mut Documents, dir: &Path, name: &str) -> String {
	documents
		.open(&files(dir), DocumentKind::Truck, name)
		.unwrap()
		.doc_id
}

#[test]
fn read_text_возвращает_дерево_и_метаданные() {
	let dir = work_dir("mcp-read-text");
	let path = truck_path(&dir, "truck");

	fs::write(&path, TRUCK).unwrap();

	let mut documents = Documents::new();
	let doc_id = open_truck(&mut documents, &dir, "truck");
	let text = documents.read_text(&doc_id).unwrap();

	assert_eq!(text.encoding, "utf-8");
	assert!(!text.bom);
	assert_eq!(text.xml, TRUCK, "текст — точное дерево файла");
	assert_eq!(text.bytes, TRUCK.len() as u64);
	assert_eq!(text.lines, 3, "строк без пустой после последнего перевода");
	assert_eq!(text.hash, documents.hash(&doc_id).unwrap());

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn read_text_читает_кодировку_и_bom() {
	let dir = work_dir("mcp-read-encoding");
	let path = truck_path(&dir, "truck");
	let mut utf16: Vec<u8> = vec![0xFF, 0xFE];

	for unit in TRUCK.encode_utf16() {
		utf16.extend_from_slice(&unit.to_le_bytes());
	}

	fs::write(&path, &utf16).unwrap();

	let mut documents = Documents::new();
	let doc_id = open_truck(&mut documents, &dir, "truck");
	let text = documents.read_text(&doc_id).unwrap();

	assert_eq!(text.encoding, "utf-16le");
	assert!(text.bom);
	assert_eq!(text.xml, TRUCK);
	assert!(text.bytes > TRUCK.len() as u64);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn write_text_меняет_дерево_и_не_пишет_файл() {
	let dir = work_dir("mcp-write-text");
	let path = truck_path(&dir, "truck");

	fs::write(&path, TRUCK).unwrap();

	let mut documents = Documents::new();
	let doc_id = open_truck(&mut documents, &dir, "truck");
	let before_hash = documents.hash(&doc_id).unwrap();
	let changed_xml = TRUCK.replace("200", "300");
	let written = documents.write_text(&doc_id, &changed_xml).unwrap();

	assert!(written.changed);
	assert_eq!(written.revision, 1);
	assert!(written.dirty);
	assert_eq!(written.root, "Truck");
	assert_ne!(written.hash, before_hash, "хеш изменился");
	assert_eq!(
		fs::read_to_string(&path).unwrap(),
		TRUCK,
		"файл на диске не изменён"
	);

	let document = documents.get(&doc_id).unwrap();
	let element = resolve(document.document(), "/Truck/TruckData").unwrap();

	assert_eq!(element.attr_value("FuelCapacity").as_deref(), Some("300"));

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn write_text_идемпотентен() {
	let dir = work_dir("mcp-write-idempotent");
	let path = truck_path(&dir, "truck");

	fs::write(&path, TRUCK).unwrap();

	let mut documents = Documents::new();
	let doc_id = open_truck(&mut documents, &dir, "truck");
	let written = documents.write_text(&doc_id, TRUCK).unwrap();

	assert!(!written.changed);
	assert_eq!(written.revision, 0);
	assert!(!written.dirty);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn write_text_отклоняет_битый_xml_и_смену_корня() {
	let dir = work_dir("mcp-write-invalid");
	let path = truck_path(&dir, "truck");

	fs::write(&path, TRUCK).unwrap();

	let mut documents = Documents::new();
	let doc_id = open_truck(&mut documents, &dir, "truck");

	match documents.write_text(&doc_id, "<Truck><TruckData></Truck>") {
		Err(WriteTextError::Xml(_)) => {}
		other => panic!("ожидалась ошибка разбора, получено {other:?}"),
	}

	match documents.write_text(&doc_id, "<Trailer>\r\n</Trailer>\r\n") {
		Err(WriteTextError::RootChanged { expected, actual }) => {
			assert_eq!(expected, "Truck");
			assert_eq!(actual, "Trailer");
		}
		other => panic!("ожидалась смена корня, получено {other:?}"),
	}

	assert_eq!(
		documents.read_text(&doc_id).unwrap().xml,
		TRUCK,
		"дерево не изменилось"
	);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn write_text_проверяет_предел_размера() {
	let dir = work_dir("mcp-write-limit");
	let path = truck_path(&dir, "truck");

	fs::write(&path, TRUCK).unwrap();

	let mut documents = Documents::new();
	let doc_id = open_truck(&mut documents, &dir, "truck");
	let huge = format!("<Truck>{}</Truck>", " ".repeat(WRITE_TEXT_LIMIT as usize));

	match documents.write_text(&doc_id, &huge) {
		Err(WriteTextError::TooLarge { size, limit }) => {
			assert!(size > limit);
			assert_eq!(limit, WRITE_TEXT_LIMIT);
		}
		other => panic!("ожидался предел записи, получено {other:?}"),
	}

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn write_text_сохраняет_кодировку_bom_и_объявление() {
	let dir = work_dir("mcp-write-save-encoding");

	// UTF-8 с BOM: BOM пишется обратно.
	let bom_path = truck_path(&dir, "bom");
	let mut bom_bytes = Vec::from([0xEF_u8, 0xBB, 0xBF]);

	bom_bytes.extend_from_slice(TRUCK.as_bytes());
	fs::write(&bom_path, &bom_bytes).unwrap();

	let mut documents = Documents::new();
	let bom_doc = open_truck(&mut documents, &dir, "bom");

	assert!(documents.read_text(&bom_doc).unwrap().bom);
	documents
		.write_text(&bom_doc, &TRUCK.replace("200", "410"))
		.unwrap();

	let saved = documents.save_with_bytes(&bom_doc).unwrap();

	assert!(
		saved.bytes.starts_with(&[0xEF, 0xBB, 0xBF]),
		"BOM сохранён при записи"
	);
	assert!(
		String::from_utf8(saved.bytes.clone())
			.unwrap()
			.contains("FuelCapacity=\"410\"")
	);

	// UTF-16LE с BOM: агент присылает UTF-8 без BOM — файл пишется в UTF-16LE.
	let utf16_path = truck_path(&dir, "utf16");
	let mut utf16: Vec<u8> = vec![0xFF, 0xFE];

	for unit in TRUCK.encode_utf16() {
		utf16.extend_from_slice(&unit.to_le_bytes());
	}

	fs::write(&utf16_path, &utf16).unwrap();

	let mut documents = Documents::new();
	let utf16_doc = open_truck(&mut documents, &dir, "utf16");
	let text = documents.read_text(&utf16_doc).unwrap();

	assert_eq!(text.encoding, "utf-16le");
	documents
		.write_text(
			&utf16_doc,
			"<Truck>\r\n\t<TruckData FuelCapacity=\"350\" />\r\n</Truck>\r\n",
		)
		.unwrap();

	let saved = documents.save_with_bytes(&utf16_doc).unwrap();

	assert!(
		saved.bytes.starts_with(&[0xFF, 0xFE]),
		"BOM UTF-16 сохранён"
	);

	let decoded = DocumentEncoding::Utf16Le.decode(&saved.bytes).unwrap();

	assert!(
		decoded.contains("FuelCapacity=\"350\""),
		"кодировка сохранена: {decoded}"
	);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn parse_replacement_сохраняет_объявление_для_фрагмента() {
	let current = parse("<?xml version=\"1.0\"?>\r\n<Truck />\r\n").unwrap();
	let parsed = parse_replacement(&current, "<Truck />").unwrap();

	assert!(parsed.declaration.is_some(), "объявление восстановлено");
}
