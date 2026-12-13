//! Тесты сценариев работы с архивом: на синтетике и на фикстуре `initial.pak`.

mod common;
mod fixture;

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};

use common::build_stored_zip;
use fixture::GameFixture;
use sxmle_app::archive::{
	ArchiveChange, EDITED_MARKER, UnpackList, backup_file, find_initial, restore_backup, unpack,
	unpack_and_remember, update_changed, update_changed_checked, update_checked, update_from_dir,
};
use sxmle_app::integrity::{self, ArchiveState};
use sxmle_storage::zip::ZipArchive;

/// Создаёт пустой рабочий каталог для теста.
fn work_dir(name: &str) -> PathBuf {
	let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
	let _ = fs::remove_dir_all(&dir);
	fs::create_dir_all(&dir).expect("рабочий каталог");

	dir
}

#[test]
fn unpack_list_matches_prefixes_ignoring_case() {
	let list = UnpackList::main();

	assert_eq!(list.items().len(), 12);
	assert!(list.matches("[media]\\classes\\trucks\\truck.xml"));
	assert!(list.matches("[MEDIA]\\Classes\\Trucks\\truck.xml"));
	assert!(list.matches("[media]\\_dlc\\dlc_1\\classes\\trucks\\a.xml"));
	assert!(
		list.matches("[media]\\_dlc\\dlc_99\\classes\\trucks\\a.xml"),
		"каталог _dlc в списке целиком: файлы новой DLC попадают в распаковку"
	);
	assert!(
		list.matches("[media]/_dlc/dlc_99/classes/trucks/a.xml"),
		"архив с разделителем / сопоставляется так же, как с \\"
	);
	assert!(
		list.matches("[MEDIA]\\_DLC\\dlc_99\\classes\\trucks\\a.xml"),
		"регистр записи не важен"
	);
	assert!(
		list.matches("[media]\\_dlc/dlc_99/classes\\trucks/a.xml"),
		"смешанные разделители в записи допустимы"
	);
	assert!(
		!list.matches("[media]\\_dlc_extra\\dlc_99\\a.xml"),
		"пункт списка должен совпадать с целым компонентом пути"
	);
	assert!(
		!list.matches("edited"),
		"маркер 1.x не входит в список распаковки 2.0.0"
	);
	assert!(!list.matches("[media]\\classes\\trucks2\\truck.xml"));
	assert!(!list.matches("[media]\\classes\\trailers\\a.xml"));
	assert!(!list.matches("pak.load_list"));
	assert_eq!(UnpackList::mods().items().len(), 3);
}

#[test]
fn unpack_list_parses_crlf_and_comments() {
	let list =
		UnpackList::parse("; комментарий\r\n[Media]\\Classes\r\n\r\n  [Strings]\\A.str  \r\n");

	assert_eq!(
		list.items(),
		["[media]\\classes", "[strings]\\a.str"],
		"пункты нормализованы: нижний регистр и \\"
	);
	assert!(list.matches("[media]\\classes\\x.xml"));
	assert!(!list.matches("[media]\\class"));
}

#[test]
fn unpack_matches_slash_separated_archive_names() {
	let root = work_dir("archive-slash");
	let archive = root.join("initial.pak");
	let dest = root.join("mainTemp");

	build_stored_zip(
		&archive,
		&[
			("[media]/classes/trucks/a.xml", b"slash"),
			("[Media]/classes/engines/b.xml", b"mixed"),
		],
	);

	let report =
		unpack(&archive, &UnpackList::main(), &dest, || false, |_, _| {}).expect("распаковка");

	assert_eq!(
		report.files, 2,
		"записи архива с разделителем / должны попадать в список"
	);
	assert_eq!(
		fs::read(dest.join("[media]/classes/trucks/a.xml")).expect("файл трака"),
		b"slash"
	);
	assert_eq!(
		fs::read(dest.join("[Media]/classes/engines/b.xml")).expect("файл двигателя"),
		b"mixed"
	);

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn unpack_and_update_fixture() {
	let fixture = GameFixture::new("archive-roundtrip");
	let root = work_dir("archive-roundtrip-work");
	let archive_path = root.join("work.pak");
	let dest = root.join("mainTemp");
	let list = UnpackList::main();

	fs::copy(&fixture.archive, &archive_path).expect("копия архива");

	let source = ZipArchive::open(&fixture.archive).expect("исходный архив");
	let original_entries: Vec<String> = source
		.entries()
		.iter()
		.map(|entry| entry.name.clone())
		.collect();
	let expected: Vec<String> = source
		.entries()
		.iter()
		.filter(|entry| !entry.is_directory() && list.matches(&entry.name))
		.map(|entry| entry.name.clone())
		.collect();
	let original_compressed: Vec<(String, Vec<u8>)> = source
		.entries()
		.iter()
		.map(|entry| {
			(
				entry.name.clone(),
				source
					.read_compressed(entry)
					.expect("сжатые данные исходной записи"),
			)
		})
		.collect();

	let report = unpack(&archive_path, &list, &dest, || false, |_, _| {}).expect("распаковка");

	assert_eq!(
		report.files,
		expected.len(),
		"распакованы все записи дерева фикстуры"
	);
	assert!(report.files > 0, "архив фикстуры пуст");
	assert!(dest.join("[media]/classes/trucks").is_dir());
	assert!(dest.join("[strings]").is_dir());

	for name in &expected {
		assert!(
			entry_path(&dest, name).is_file(),
			"не распакована запись {name}"
		);
	}

	let truck = first_file(&dest.join("[media]/classes/trucks")).expect("файл трака");
	let content = fs::read_to_string(&truck).expect("чтение трака");
	fs::write(&truck, format!("{content}<!-- проверка -->\r\n")).expect("правка трака");

	drop(source);

	let result = update_from_dir(&archive_path, &dest, |_, _| {}).expect("обновление архива");

	assert_eq!(
		result.changed.len(),
		1,
		"пересобрано записей: {:?}",
		result.changed
	);
	assert!(
		result.added.is_empty(),
		"добавлено неожиданно: {:?}",
		result.added
	);

	let updated = ZipArchive::open(&archive_path).expect("обновлённый архив");
	let updated_names: Vec<String> = updated
		.entries()
		.iter()
		.map(|entry| entry.name.clone())
		.collect();

	assert_eq!(updated_names.len(), original_entries.len());
	assert!(
		!updated_names.iter().any(|name| name == EDITED_MARKER),
		"маркер 1.x не должен появляться в архиве"
	);
	assert_eq!(
		&updated_names[..original_entries.len()],
		original_entries.as_slice()
	);

	let changed_entry = updated
		.entry(&result.changed[0])
		.expect("изменённая запись");
	assert_eq!(
		changed_entry.uncompressed_size,
		fs::metadata(&truck).expect("метаданные").len()
	);

	for (name, before) in &original_compressed {
		if name == &result.changed[0] {
			continue;
		}

		let entry = updated.entry(name).expect("запись после обновления");
		let after = updated.read_compressed(entry).expect("сжатые данные");

		assert_eq!(before, &after, "запись {name} пересобрана");
	}

	drop(updated);

	// Повторное сохранение не должно падать и добавлять записи.
	let again =
		update_from_dir(&archive_path, &dest, |_, _| {}).expect("повторное обновление архива");

	assert!(again.changed.is_empty());
	assert!(again.added.is_empty());

	let reopened = ZipArchive::open(&archive_path).expect("архив после повторного обновления");

	assert_eq!(reopened.entries().len(), original_entries.len());

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn update_changed_заменяет_только_свои_записи() {
	let root = work_dir("archive-changed");
	let archive = root.join("initial.pak");
	let touched = "[media]\\classes\\trucks\\a.xml";
	let untouched = "[media]\\classes\\engines\\b.xml";

	build_stored_zip(&archive, &[(touched, b"old-a"), (untouched, b"old-b")]);

	let before = ZipArchive::open(&archive).expect("исходный архив");
	let untouched_before = before
		.read(before.entry(untouched).expect("запись двигателя"))
		.expect("чтение двигателя");

	drop(before);

	let changes = [ArchiveChange {
		name: touched.to_owned(),
		bytes: b"new-a".to_vec(),
	}];
	let result = update_changed(&archive, &changes, |_, _| {}).expect("обновление архива");

	assert_eq!(result.changed, [touched.to_owned()]);
	assert!(result.added.is_empty());

	let after = ZipArchive::open(&archive).expect("обновлённый архив");

	assert_eq!(
		after
			.read(after.entry(touched).expect("запись трака"))
			.expect("чтение трака"),
		b"new-a"
	);
	assert_eq!(
		after
			.read(after.entry(untouched).expect("запись двигателя"))
			.expect("чтение двигателя"),
		untouched_before,
		"неизменённая запись осталась прежней"
	);
	assert_eq!(after.entries().len(), 2, "число записей не изменилось");

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn update_changed_добавляет_новую_запись() {
	let root = work_dir("archive-changed-new");
	let archive = root.join("initial.pak");
	let existing = "[media]\\classes\\trucks\\a.xml";
	let added = "[media]\\classes\\trucks\\b.xml";

	build_stored_zip(&archive, &[(existing, b"old")]);

	let changes = [ArchiveChange {
		name: added.to_owned(),
		bytes: b"new".to_vec(),
	}];
	let result = update_changed(&archive, &changes, |_, _| {}).expect("обновление архива");

	assert!(result.changed.is_empty());
	assert_eq!(result.added, [added.to_owned()]);

	let after = ZipArchive::open(&archive).expect("обновлённый архив");

	assert_eq!(
		after
			.read(after.entry(added).expect("новая запись"))
			.expect("чтение новой записи"),
		b"new"
	);
	assert_eq!(
		after
			.read(after.entry(existing).expect("прежняя запись"))
			.expect("чтение прежней записи"),
		b"old"
	);

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn update_changed_учитывает_регистр_имени() {
	let root = work_dir("archive-changed-case");
	let archive = root.join("initial.pak");
	let canonical = "[Media]\\Classes\\Trucks\\A.xml";

	build_stored_zip(&archive, &[(canonical, b"old")]);

	let changes = [ArchiveChange {
		name: "[media]\\classes\\trucks\\a.xml".to_owned(),
		bytes: b"new".to_vec(),
	}];
	let result = update_changed(&archive, &changes, |_, _| {}).expect("обновление архива");

	assert_eq!(
		result.changed,
		[canonical.to_owned()],
		"отчёт содержит имя записи архива"
	);
	assert!(result.added.is_empty(), "запись не добавлена второй раз");

	let after = ZipArchive::open(&archive).expect("обновлённый архив");

	assert_eq!(after.entries().len(), 1);
	assert_eq!(
		after
			.read(after.entry(canonical).expect("запись"))
			.expect("чтение"),
		b"new"
	);

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn update_changed_заменяет_запись_мода_с_прямыми_слэшами() {
	// Мод хранит записи с `/`, а документ адресуется именем с `\`: совпадение
	// должно заменить запись под её точным именем, а не дописать вторую.
	let root = work_dir("archive-mod-slash");
	let archive = root.join("mod.pak");
	let entry = "classes/wheels/wheels_mod.xml";

	build_stored_zip(&archive, &[(entry, b"old"), ("texts/strings.str", b"text")]);

	let changes = [ArchiveChange {
		name: "classes\\wheels\\wheels_mod.xml".to_owned(),
		bytes: b"new".to_vec(),
	}];
	let result = update_changed(&archive, &changes, |_, _| {}).expect("обновление архива мода");

	assert_eq!(
		result.changed,
		[entry.to_owned()],
		"замена под именем архива"
	);
	assert!(
		result.added.is_empty(),
		"дубль с обратными слэшами не добавлен"
	);

	let after = ZipArchive::open(&archive).expect("обновлённый архив");

	assert_eq!(after.entries().len(), 2, "число записей не изменилось");
	assert_eq!(
		after
			.read(after.entry(entry).expect("запись мода"))
			.expect("чтение записи"),
		b"new"
	);

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn update_changed_удаляет_дубль_пути_с_другим_разделителем() {
	// Архив, испорченный прежней записью: одна и та же запись дважды. Игра
	// читает первую, поэтому правка заменяет её, а дубль удаляется.
	let root = work_dir("archive-mod-duplicate");
	let archive = root.join("mod.pak");
	let entry = "classes/wheels/wheels_mod.xml";

	build_stored_zip(
		&archive,
		&[
			(entry, b"old"),
			("classes\\wheels\\wheels_mod.xml", b"stale"),
		],
	);

	let changes = [ArchiveChange {
		name: "classes\\wheels\\wheels_mod.xml".to_owned(),
		bytes: b"new".to_vec(),
	}];
	let result = update_changed(&archive, &changes, |_, _| {}).expect("обновление архива мода");

	assert_eq!(result.changed, [entry.to_owned()]);
	assert!(result.added.is_empty());

	let after = ZipArchive::open(&archive).expect("обновлённый архив");
	let names: Vec<&str> = after
		.entries()
		.iter()
		.map(|entry| entry.name.as_str())
		.collect();

	assert_eq!(
		names,
		[entry],
		"дубль удалён, осталась запись с прямыми слэшами"
	);
	assert_eq!(
		after
			.read(after.entry(entry).expect("запись мода"))
			.expect("чтение записи"),
		b"new"
	);

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn update_changed_без_изменений_не_трогает_архив() {
	let root = work_dir("archive-changed-empty");
	let archive = root.join("initial.pak");

	build_stored_zip(&archive, &[("[media]\\classes\\trucks\\a.xml", b"old")]);

	let bytes_before = fs::read(&archive).expect("архив");
	let modified_before = fs::metadata(&archive)
		.expect("метаданные")
		.modified()
		.expect("время изменения");

	let result = update_changed(&archive, &[], |_, _| {}).expect("пустое обновление");

	assert!(result.changed.is_empty());
	assert!(result.added.is_empty());
	assert_eq!(fs::read(&archive).expect("архив"), bytes_before);

	let modified_after = fs::metadata(&archive)
		.expect("метаданные")
		.modified()
		.expect("время изменения");

	assert_eq!(modified_after, modified_before, "архив не пересобран");

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn update_changed_checked_проверяет_отпечаток() {
	let root = work_dir("archive-changed-checked");
	let archive = root.join("initial.pak");
	let dest = root.join("mainTemp");
	let store = root.join("jsons/archive.json");
	let list = UnpackList::main();
	let name = "[media]\\classes\\trucks\\a.xml";

	build_stored_zip(&archive, &[(name, b"first")]);
	unpack_and_remember(&archive, &list, &dest, None, &store, || false, |_, _| {})
		.expect("распаковка");

	build_stored_zip(&archive, &[(name, b"outside")]);

	let outside = fs::read(&archive).expect("подменённый архив");
	let changes = [ArchiveChange {
		name: name.to_owned(),
		bytes: b"new".to_vec(),
	}];

	assert!(
		update_changed_checked(&archive, &changes, &store, |_, _| {}).is_err(),
		"изменившийся архив не пересобирается"
	);
	assert_eq!(fs::read(&archive).expect("архив цел"), outside);

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn update_from_dir_остаётся_запасным_путём() {
	let root = work_dir("archive-changed-fallback");
	let archive = root.join("initial.pak");
	let dir = root.join("mainTemp");
	let name = "[media]\\classes\\trucks\\a.xml";

	build_stored_zip(&archive, &[(name, b"old")]);
	fs::create_dir_all(dir.join("[media]/classes/trucks")).expect("каталог файлов");
	fs::write(dir.join(name), b"new").expect("файл в mainTemp");
	// Посторонний файл каталога: полная пересборка его видит, обновление по
	// изменениям — нет.
	fs::write(dir.join("foreign.bin"), b"x").expect("посторонний файл");

	let result = update_from_dir(&archive, &dir, |_, _| {}).expect("полная пересборка");

	assert_eq!(result.changed, [name.to_owned()]);
	assert_eq!(result.added, ["foreign.bin".to_owned()]);

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn update_from_dir_чистит_дубли_и_пишет_новые_записи_в_стиле_мода() {
	let root = work_dir("archive-mod-dir");
	let archive = root.join("mod.pak");
	let dir = root.join("modsTemp/mod");
	let wheel = "classes/wheels/wheels_mod.xml";
	let truck = "classes/trucks/truck.xml";

	build_stored_zip(
		&archive,
		&[
			(wheel, b"old"),
			("classes\\wheels\\wheels_mod.xml", b"stale"),
			(truck, b"old-truck"),
		],
	);

	for folder in ["classes/wheels", "classes/trucks"] {
		fs::create_dir_all(dir.join(folder)).expect("каталог мода");
	}

	fs::write(dir.join(wheel), b"new").expect("файл колеса");
	fs::write(dir.join(truck), b"old-truck").expect("файл трака");
	fs::write(dir.join("classes/wheels/new_wheel.xml"), b"added").expect("новый файл");

	let result = update_from_dir(&archive, &dir, |_, _| {}).expect("пересборка мода");

	assert_eq!(result.changed, [wheel.to_owned()]);
	assert_eq!(
		result.added,
		["classes/wheels/new_wheel.xml".to_owned()],
		"новый файл мода получает прямые слэши"
	);

	let after = ZipArchive::open(&archive).expect("архив мода");
	let names: Vec<&str> = after
		.entries()
		.iter()
		.map(|entry| entry.name.as_str())
		.collect();

	assert_eq!(
		names,
		[wheel, truck, "classes/wheels/new_wheel.xml"],
		"дубль удалён, порядок прежних записей сохранён"
	);
	assert_eq!(
		after
			.read(after.entry(wheel).expect("колесо"))
			.expect("чтение"),
		b"new"
	);
	assert_eq!(
		after
			.read(after.entry(truck).expect("трак"))
			.expect("чтение"),
		b"old-truck"
	);

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn backup_restore_roundtrip() {
	let root = work_dir("archive-backup");
	let source = root.join("initial.pak");
	let backup = root.join("backups/initial.pak");
	let target = root.join("restored.pak");

	fs::write(&source, b"data").expect("исходный файл");

	assert_eq!(backup_file(&source, &backup).expect("бэкап"), 4);
	fs::write(&source, b"broken").expect("порча файла");
	assert_eq!(restore_backup(&backup, &target).expect("восстановление"), 4);
	assert_eq!(fs::read(&target).expect("чтение"), b"data");
	assert!(!target.with_file_name("restored.pak.tmp").exists());

	assert!(backup_file(&root.join("none.pak"), &backup).is_err());
	let _ = fs::remove_dir_all(&root);
}

#[test]
fn find_initial_ищет_архив_в_каталоге_игры() {
	let root = work_dir("archive-find");
	let client = root.join("SnowRunner/en_us/preload/paks/client");

	fs::create_dir_all(&client).expect("каталог игры");
	fs::write(client.join("initial.pak"), b"pak").expect("архив");

	assert_eq!(find_initial(&root), Some(client.join("initial.pak")));
	assert_eq!(find_initial(&client), Some(client.join("initial.pak")));
	assert_eq!(find_initial(&root.join("empty")), None);

	let _ = fs::remove_dir_all(&root);
}

/// Путь распакованной записи архива: разделители `/` и `\` равнозначны.
fn entry_path(root: &Path, name: &str) -> PathBuf {
	name.split(['\\', '/'])
		.filter(|part| !part.is_empty())
		.fold(root.to_path_buf(), |path, part| path.join(part))
}

/// Первый файл каталога (рекурсивно).
fn first_file(dir: &Path) -> Option<PathBuf> {
	for entry in fs::read_dir(dir).ok()? {
		let path = entry.ok()?.path();

		if path.is_dir() {
			if let Some(found) = first_file(&path) {
				return Some(found);
			}
		} else if path.is_file() {
			return Some(path);
		}
	}

	None
}

/// Остатки промежуточных каталогов рядом с целью.
fn has_staging(root: &Path) -> bool {
	let Ok(entries) = fs::read_dir(root) else {
		return false;
	};

	entries.flatten().any(|entry| {
		let name = entry.file_name().to_string_lossy().into_owned();

		name.contains(".new-") || name.contains(".old-")
	})
}

#[test]
fn unpack_and_remember_replaces_expanded_files() {
	let root = work_dir("archive-fresh");
	let archive = root.join("initial.pak");
	let dest = root.join("mainTemp");
	let store = root.join("jsons/archive.json");
	let list = UnpackList::main();

	build_stored_zip(
		&archive,
		&[
			("[media]\\classes\\trucks\\a.xml", b"first"),
			("[strings]\\strings_english.str", b""),
		],
	);
	let first = unpack_and_remember(&archive, &list, &dest, None, &store, || false, |_, _| {})
		.expect("первая распаковка");

	assert_eq!(first.report.files, 2);
	assert!(first.leftover.is_none());
	assert_eq!(
		fs::read(dest.join("[media]/classes/trucks/a.xml")).expect("файл первой версии"),
		b"first"
	);
	assert_eq!(
		integrity::check(Some(&archive), &store).state,
		ArchiveState::Ok
	);
	assert!(!has_staging(&root), "остался промежуточный каталог");

	build_stored_zip(&archive, &[("[media]\\classes\\trucks\\b.xml", b"second")]);
	unpack_and_remember(&archive, &list, &dest, None, &store, || false, |_, _| {})
		.expect("вторая распаковка");

	assert!(
		!dest.join("[media]/classes/trucks/a.xml").exists(),
		"файл прежнего архива остался в mainTemp"
	);
	assert_eq!(
		fs::read(dest.join("[media]/classes/trucks/b.xml")).expect("файл второй версии"),
		b"second"
	);
	assert_eq!(
		integrity::check(Some(&archive), &store).state,
		ArchiveState::Ok
	);
	assert!(!has_staging(&root), "остался промежуточный каталог");

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn unpack_cancel_keeps_destination_and_skips_fingerprint() {
	let root = work_dir("archive-cancel");
	let archive = root.join("initial.pak");
	let dest = root.join("mainTemp");
	let previous = root.join("backups/previous_initial");
	let store = root.join("jsons/archive.json");
	let list = UnpackList::main();

	build_stored_zip(&archive, &[("[media]\\classes\\trucks\\a.xml", b"old")]);
	unpack_and_remember(&archive, &list, &dest, None, &store, || false, |_, _| {})
		.expect("первая распаковка");

	let fingerprint = fs::read(&store).expect("отпечаток первой распаковки");
	build_stored_zip(
		&archive,
		&[
			("[media]\\classes\\trucks\\a.xml", b"new"),
			("[media]\\classes\\trucks\\b.xml", b"new-b"),
		],
	);

	let calls = Cell::new(0usize);
	let error = unpack_and_remember(
		&archive,
		&list,
		&dest,
		Some(&previous),
		&store,
		|| {
			calls.set(calls.get() + 1);

			calls.get() > 1
		},
		|_, _| {},
	)
	.expect_err("распаковка должна прерываться");

	assert!(matches!(error, sxmle_app::archive::ArchiveError::Cancelled));
	assert_eq!(
		fs::read(dest.join("[media]/classes/trucks/a.xml")).expect("файл прежней распаковки"),
		b"old",
		"mainTemp не должен меняться при отмене"
	);
	assert!(
		!dest.join("[media]/classes/trucks/b.xml").exists(),
		"новые файлы не попадают в mainTemp"
	);
	assert!(
		!previous.exists(),
		"previous_initial при отмене не создаётся"
	);
	assert_eq!(
		fs::read(&store).expect("отпечаток не тронут"),
		fingerprint,
		"отмена не пишет отпечаток"
	);
	assert!(!has_staging(&root), "остался промежуточный каталог");

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn unpack_fresh_keeps_previous_copy() {
	let root = work_dir("archive-previous");
	let archive = root.join("initial.pak");
	let dest = root.join("mainTemp");
	let previous = root.join("backups/previous_initial");
	let store = root.join("jsons/archive.json");
	let list = UnpackList::main();

	build_stored_zip(&archive, &[("[media]\\classes\\trucks\\a.xml", b"old")]);
	unpack_and_remember(&archive, &list, &dest, None, &store, || false, |_, _| {})
		.expect("первая распаковка");

	build_stored_zip(&archive, &[("[media]\\classes\\trucks\\b.xml", b"new")]);
	unpack_and_remember(
		&archive,
		&list,
		&dest,
		Some(&previous),
		&store,
		|| false,
		|_, _| {},
	)
	.expect("вторая распаковка");

	assert_eq!(
		fs::read(previous.join("[media]/classes/trucks/a.xml")).expect("старая копия"),
		b"old"
	);
	assert_eq!(
		fs::read(dest.join("[media]/classes/trucks/b.xml")).expect("новая распаковка"),
		b"new"
	);
	assert!(
		!dest.join("[media]/classes/trucks/a.xml").exists(),
		"старый файл попал в новый mainTemp"
	);

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn broken_archive_keeps_expanded_files() {
	let root = work_dir("archive-broken");
	let archive = root.join("initial.pak");
	let dest = root.join("mainTemp");
	let store = root.join("jsons/archive.json");
	let list = UnpackList::main();

	build_stored_zip(&archive, &[("[media]\\classes\\trucks\\a.xml", b"first")]);
	unpack_and_remember(&archive, &list, &dest, None, &store, || false, |_, _| {})
		.expect("распаковка");

	let before = fs::read(dest.join("[media]/classes/trucks/a.xml")).expect("прежний файл");
	fs::write(&archive, b"not a zip archive").expect("битый архив");

	assert!(
		unpack_and_remember(&archive, &list, &dest, None, &store, || false, |_, _| {}).is_err(),
		"битый архив должен отвергаться"
	);
	assert_eq!(
		fs::read(dest.join("[media]/classes/trucks/a.xml")).expect("файлы целы"),
		before
	);
	assert!(!has_staging(&root), "остался промежуточный каталог");

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn replacement_blocks_update_and_keeps_archive() {
	let root = work_dir("archive-replaced");
	let archive = root.join("initial.pak");
	let dest = root.join("mainTemp");
	let store = root.join("jsons/archive.json");
	let list = UnpackList::main();

	build_stored_zip(&archive, &[("[media]\\classes\\trucks\\a.xml", b"first")]);
	unpack_and_remember(&archive, &list, &dest, None, &store, || false, |_, _| {})
		.expect("распаковка");

	build_stored_zip(&archive, &[("[media]\\classes\\trucks\\a.xml", b"outside")]);
	let before = fs::read(&archive).expect("архив читается");

	assert!(matches!(
		integrity::require_unchanged(&archive, &store),
		Err(sxmle_app::archive::ArchiveError::Changed(_))
	));
	assert!(
		update_checked(&archive, &dest, &store, |_, _| {}).is_err(),
		"пересборка изменившегося архива запрещена"
	);
	assert_eq!(fs::read(&archive).expect("архив цел"), before);

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn update_checked_refreshes_fingerprint() {
	let root = work_dir("archive-update");
	let archive = root.join("initial.pak");
	let dest = root.join("mainTemp");
	let store = root.join("jsons/archive.json");
	let list = UnpackList::main();

	build_stored_zip(
		&archive,
		&[
			("[media]\\classes\\trucks\\a.xml", b"first"),
			(EDITED_MARKER, b""),
		],
	);
	unpack_and_remember(&archive, &list, &dest, None, &store, || false, |_, _| {})
		.expect("распаковка");

	let file = dest.join("[media]/classes/trucks/a.xml");
	fs::write(&file, b"edited").expect("правка файла");

	let result = update_checked(&archive, &dest, &store, |_, _| {}).expect("пересборка");
	assert_eq!(result.changed.len(), 1);
	assert_eq!(
		integrity::check(Some(&archive), &store).state,
		ArchiveState::Ok
	);
	assert!(
		integrity::require_unchanged(&archive, &store).is_ok(),
		"отпечаток пересобранного архива не принят"
	);

	let reopened = ZipArchive::open(&archive).expect("архив после пересборки");
	let markers = reopened
		.entries()
		.iter()
		.filter(|entry| entry.name == EDITED_MARKER)
		.count();

	assert_eq!(markers, 1, "старый маркер 1.x сохраняется как есть");
	assert!(
		integrity::check(Some(&archive), &store).marker_present,
		"маркер 1.x остаётся диагностикой"
	);

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn update_checked_reports_progress_for_each_entry() {
	let root = work_dir("archive-progress");
	let archive = root.join("initial.pak");
	let dest = root.join("mainTemp");
	let store = root.join("jsons/archive.json");
	let list = UnpackList::main();

	build_stored_zip(
		&archive,
		&[
			("[media]\\classes\\trucks\\a.xml", b"first"),
			("[media]\\classes\\engines\\b.xml", b"second"),
		],
	);
	unpack_and_remember(&archive, &list, &dest, None, &store, || false, |_, _| {})
		.expect("распаковка");
	fs::write(dest.join("[media]/classes/trucks/a.xml"), b"edited").expect("правка файла");

	let mut calls = Vec::new();
	update_checked(&archive, &dest, &store, |done, total| {
		calls.push((done, total));
	})
	.expect("пересборка");

	let total = calls
		.first()
		.map(|(_, total)| *total)
		.expect("прогресс не вызывался");

	assert!(total >= 2, "в архиве должно быть не меньше двух записей");
	assert_eq!(
		calls.len(),
		total,
		"прогресс вызывается для каждой записи архива"
	);
	assert_eq!(calls.first().copied(), Some((1, total)));
	assert_eq!(
		calls.last().copied(),
		Some((total, total)),
		"последний вызов прогресса — конец архива"
	);

	let _ = fs::remove_dir_all(&root);
}

#[test]
fn restore_backup_changes_or_keeps_state() {
	let root = work_dir("archive-restore");
	let archive = root.join("initial.pak");
	let backup = root.join("backups/initial.pak");
	let dest = root.join("mainTemp");
	let store = root.join("jsons/archive.json");
	let list = UnpackList::main();

	build_stored_zip(&archive, &[("[media]\\classes\\trucks\\a.xml", b"first")]);
	unpack_and_remember(&archive, &list, &dest, None, &store, || false, |_, _| {})
		.expect("распаковка");
	backup_file(&archive, &backup).expect("бэкап");

	let modified = fs::metadata(&archive)
		.expect("метаданные")
		.modified()
		.expect("время");
	restore_backup(&backup, &archive).expect("восстановление");
	// Копирование сохраняет содержимое, но не всегда время изменения файла.
	fs::File::options()
		.write(true)
		.open(&archive)
		.expect("архив открыт")
		.set_modified(modified)
		.expect("время восстановлено");
	assert_eq!(
		integrity::check(Some(&archive), &store).state,
		ArchiveState::Ok,
		"та же копия архива не должна требовать перечитывания"
	);

	build_stored_zip(&archive, &[("[media]\\classes\\trucks\\a.xml", b"other")]);
	backup_file(&archive, &backup).expect("новый бэкап");
	restore_backup(&backup, &archive).expect("восстановление другого архива");
	assert_eq!(
		integrity::check(Some(&archive), &store).state,
		ArchiveState::Changed
	);

	let _ = fs::remove_dir_all(&root);
}
