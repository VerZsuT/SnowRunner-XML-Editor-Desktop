//! Тесты модуля `lists`: избранное и изменённые файлы.

use super::*;

/// Уникальный каталог теста.
fn work_dir() -> PathBuf {
	crate::test_support::temp_dir("library")
}

/// Хранилище во временном каталоге.
fn library(dir: &Path) -> Library {
	Library::load(
		dir.join("favorites.json"),
		dir.join("edited.json"),
		dir.join("edited-documents.json"),
	)
}

/// Запись журнала для трака.
fn document(name: &str, fields: Vec<EditedField>) -> EditedDocument {
	EditedDocument {
		kind: DocumentKind::Truck,
		name: name.to_owned(),
		archive_name: format!("[media]\\classes\\trucks\\{name}.xml"),
		mod_name: None,
		fields,
	}
}

#[test]
fn переключает_избранное_и_сохраняет_файл() {
	let dir = work_dir();
	let mut items = library(&dir);

	assert!(items.toggle_favorite("ank_mk38").unwrap());
	assert!(items.is_favorite("ank_mk38"));
	assert_eq!(items.favorites(), ["ank_mk38"]);

	let reopened = library(&dir);

	assert!(reopened.is_favorite("ank_mk38"));

	assert!(!items.toggle_favorite("ank_mk38").unwrap());
	assert!(!items.is_favorite("ank_mk38"));
	assert!(library(&dir).favorites().is_empty());
}

#[test]
fn помечает_изменённый_файл_один_раз() {
	let dir = work_dir();
	let mut items = library(&dir);
	let file = EditedFile {
		name: "ank_mk38".to_owned(),
		is_trailer: false,
		dlc: Some("dlc_1".to_owned()),
		mod_name: None,
	};

	assert!(items.mark_edited(file.clone()).unwrap());
	assert!(!items.mark_edited(file).unwrap());
	assert_eq!(items.edited().len(), 1);
	assert_eq!(library(&dir).edited().len(), 1);
}

#[test]
fn сохраняет_поля_в_прежнем_формате() {
	let dir = work_dir();
	let path = dir.join("edited.json");

	fs::write(&path, r#"[{"name":"t","isTrailer":true,"mod":"my_mod"}]"#).unwrap();

	let items = library(&dir);

	assert_eq!(
		items.edited(),
		[EditedFile {
			name: "t".to_owned(),
			is_trailer: true,
			dlc: None,
			mod_name: Some("my_mod".to_owned()),
		}]
	);

	fs::write(&path, r#"[{"name":"t2"}]"#).unwrap();

	let reopened = library(&dir);

	assert_eq!(reopened.edited().len(), 1);
	assert!(!reopened.edited()[0].is_trailer);
}

#[test]
fn битый_файл_даёт_пустой_список() {
	let dir = work_dir();

	fs::write(dir.join("favorites.json"), "{").unwrap();

	assert!(library(&dir).favorites().is_empty());
}

#[test]
fn снимает_пометку_изменённого_файла() {
	let dir = work_dir();
	let mut items = library(&dir);

	items
		.mark_edited(EditedFile {
			name: "t".to_owned(),
			is_trailer: false,
			dlc: None,
			mod_name: None,
		})
		.unwrap();

	assert!(items.unmark_edited("t").unwrap());
	assert!(!items.unmark_edited("t").unwrap());
	assert!(library(&dir).edited().is_empty());
}

#[test]
fn журнал_добавляет_и_читает_записи() {
	let dir = work_dir();
	let mut items = library(&dir);
	let entry = document(
		"ank_mk38",
		vec![EditedField {
			selector: "/Truck/TruckData".to_owned(),
			attribute: "FuelCapacity".to_owned(),
			base: Some("200".to_owned()),
			value: Some("300".to_owned()),
		}],
	);

	items.replace_document(entry.clone()).unwrap();

	assert_eq!(items.document(&entry.archive_name, None), Some(&entry));
	assert_eq!(
		items.document(&entry.archive_name.to_uppercase(), None),
		Some(&entry),
		"путь записи сравнивается без учёта регистра"
	);
	assert_eq!(library(&dir).documents(), [entry]);
}

#[test]
fn журнал_различает_моды_с_одинаковым_путём_записи() {
	// У файлов двух модов один и тот же относительный путь: без мода в ключе
	// вторая запись заменила бы первую.
	let dir = work_dir();
	let mut items = library(&dir);
	let mut first = document("ank_mk38", Vec::new());
	let mut second = document("ank_mk38", Vec::new());

	first.archive_name = "classes\\trucks\\ank_mk38.xml".to_owned();
	first.mod_name = Some("mod_a".to_owned());
	second.archive_name = first.archive_name.clone();
	second.mod_name = Some("mod_b".to_owned());

	items.replace_document(first.clone()).unwrap();
	items.replace_document(second.clone()).unwrap();

	assert_eq!(items.documents().len(), 2, "мод входит в ключ записи");
	assert_eq!(
		items.document(&first.archive_name, Some("mod_a")),
		Some(&first)
	);
	assert_eq!(
		items.document(&first.archive_name, Some("mod_b")),
		Some(&second)
	);
	assert_eq!(
		items.document(&first.archive_name, None),
		None,
		"записи игры с таким путём нет"
	);

	// Поле `mod` переживает запись и чтение файла журнала.
	let reopened = library(&dir);

	assert_eq!(reopened.documents().len(), 2);
	assert_eq!(
		reopened.document(&first.archive_name, Some("mod_b")),
		Some(&second)
	);
}

#[test]
fn журнал_заменяет_запись_по_пути_записи() {
	let dir = work_dir();
	let mut items = library(&dir);
	let first = document("ank_mk38", Vec::new());
	let mut second = first.clone();

	second.fields.push(EditedField {
		selector: "/Truck/TruckData".to_owned(),
		attribute: "Price".to_owned(),
		base: Some("1".to_owned()),
		value: Some("2".to_owned()),
	});
	second.archive_name = first.archive_name.to_uppercase();

	items.replace_document(first).unwrap();
	items.replace_document(second.clone()).unwrap();

	assert_eq!(items.documents().len(), 1);
	assert_eq!(items.documents()[0], second);
	assert_eq!(library(&dir).documents(), [second]);
}

#[test]
fn журнал_хранит_запись_с_пустыми_полями() {
	let dir = work_dir();
	let mut items = library(&dir);
	let entry = document("ank_mk38", Vec::new());

	items.replace_document(entry.clone()).unwrap();

	assert_eq!(library(&dir).documents(), [entry]);
}

#[test]
fn битый_журнал_даёт_пустой_список() {
	let dir = work_dir();

	fs::write(dir.join("edited-documents.json"), "{").unwrap();

	assert!(library(&dir).documents().is_empty());
}

/// Запись журнала с полем для проверки содержимого.
fn journal_document(name: &str, price: &str) -> EditedDocument {
	document(
		name,
		vec![EditedField {
			selector: "/Truck/TruckData".to_owned(),
			attribute: "Price".to_owned(),
			base: Some("1".to_owned()),
			value: Some(price.to_owned()),
		}],
	)
}

/// Изменённый файл для проверки пометки.
fn edited_file(name: &str) -> EditedFile {
	EditedFile {
		name: name.to_owned(),
		is_trailer: false,
		dlc: None,
		mod_name: None,
	}
}

#[test]
fn пакетная_замена_совпадает_с_последовательной() {
	let batch_dir = work_dir();
	let sequential_dir = work_dir();
	let mut batch = library(&batch_dir);
	let mut sequential = library(&sequential_dir);

	for entry in [
		document("ank_mk38", Vec::new()),
		document("ank_mk39", Vec::new()),
	] {
		batch.replace_document(entry.clone()).unwrap();
		sequential.replace_document(entry).unwrap();
	}

	let input = vec![
		journal_document("ank_mk38", "10"),
		journal_document("ank_mk40", "20"),
		journal_document("ank_mk41", "30"),
		journal_document("ank_mk42", "40"),
	];

	batch.replace_documents(input.clone()).unwrap();

	for entry in input {
		sequential.replace_document(entry).unwrap();
	}

	assert_eq!(batch.documents(), sequential.documents());
	assert_eq!(
		fs::read(batch_dir.join("edited-documents.json")).unwrap(),
		fs::read(sequential_dir.join("edited-documents.json")).unwrap()
	);
}

#[test]
fn пакетная_замена_дедуплицирует_пути_разного_регистра() {
	let dir = work_dir();
	let mut items = library(&dir);
	let existing = document("ank_mk38", Vec::new());

	items.replace_document(existing.clone()).unwrap();

	let mut first = journal_document("ank_mk38", "1");

	first.archive_name = existing.archive_name.to_uppercase();

	let mut second = journal_document("ank_mk38", "2");

	second.archive_name = "[MEDIA]\\Classes\\Trucks\\ank_mk38.XML".to_owned();

	items
		.replace_documents(vec![first, second.clone()])
		.unwrap();

	assert_eq!(items.documents(), [second.clone()]);
	assert_eq!(library(&dir).documents(), [second]);
}

#[test]
fn пакетная_пометка_дедуплицирует_имена() {
	let dir = work_dir();
	let mut items = library(&dir);

	items.mark_edited(edited_file("ank_mk38")).unwrap();

	let added = items
		.mark_edited_many(vec![
			edited_file("ank_mk38"),
			edited_file("ank_mk39"),
			edited_file("ank_mk39"),
			edited_file("ank_mk40"),
		])
		.unwrap();

	assert_eq!(added, 2);
	assert_eq!(
		items
			.edited()
			.iter()
			.map(|item| item.name.as_str())
			.collect::<Vec<_>>(),
		["ank_mk38", "ank_mk39", "ank_mk40"]
	);
	assert_eq!(library(&dir).edited().len(), 3);

	// Без новых пометок файл не переписывается.
	fs::remove_file(dir.join("edited.json")).unwrap();

	assert_eq!(
		items
			.mark_edited_many(vec![edited_file("ank_mk38")])
			.unwrap(),
		0
	);
	assert!(!dir.join("edited.json").exists());

	assert_eq!(items.mark_edited_many(Vec::new()).unwrap(), 0);
	assert!(!dir.join("edited.json").exists());
}

#[test]
fn ошибка_записи_журнала_сохраняет_старый_файл() {
	let dir = work_dir();
	let path = dir.join("edited-documents.json");
	let mut items = library(&dir);
	let old = journal_document("ank_mk38", "1");

	items.replace_document(old.clone()).unwrap();

	let before = fs::read(&path).unwrap();

	// Каталог на месте временного файла делает атомарную запись невозможной.
	let temporary = dir.join("edited-documents.json.tmp");

	fs::create_dir(&temporary).unwrap();

	let result = items.replace_document(journal_document("ank_mk39", "2"));

	assert!(matches!(result, Err(LibraryError::Write { .. })));
	assert_eq!(fs::read(&path).unwrap(), before);
	assert_eq!(library(&dir).documents(), [old]);

	fs::remove_dir(&temporary).unwrap();
}

#[test]
fn ошибка_записи_пометки_сохраняет_старый_файл() {
	let dir = work_dir();
	let path = dir.join("edited.json");
	let mut items = library(&dir);
	let old = edited_file("ank_mk38");

	items.mark_edited(old.clone()).unwrap();

	let before = fs::read(&path).unwrap();

	let temporary = dir.join("edited.json.tmp");

	fs::create_dir(&temporary).unwrap();

	let result = items.mark_edited_many(vec![edited_file("ank_mk39")]);

	assert!(matches!(result, Err(LibraryError::Write { .. })));
	assert_eq!(fs::read(&path).unwrap(), before);
	assert_eq!(library(&dir).edited(), [old]);

	fs::remove_dir(&temporary).unwrap();
}

#[test]
fn снятие_пометки_удаляет_запись_журнала() {
	let dir = work_dir();
	let mut items = library(&dir);
	let entry = document("ank_mk38", Vec::new());

	items
		.mark_edited(EditedFile {
			name: "ank_mk38".to_owned(),
			is_trailer: false,
			dlc: None,
			mod_name: None,
		})
		.unwrap();
	items.replace_document(entry).unwrap();
	items
		.mark_edited(EditedFile {
			name: "other".to_owned(),
			is_trailer: false,
			dlc: None,
			mod_name: None,
		})
		.unwrap();

	assert!(items.unmark_edited("ank_mk38").unwrap());
	assert!(items.documents().is_empty());
	assert!(library(&dir).documents().is_empty());
}
