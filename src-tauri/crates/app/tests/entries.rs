//! Тесты сценариев записей `initial.pak` (план 14, §4.14, §11.8–9).
//!
//! Работают на синтетическом zip: фикстура `initialpak/` локальная и в CI
//! отсутствует. Проверяются список central directory, извлечение по требованию,
//! чтение/запись текста, безопасность путей и сохранение очереди записей.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::build_stored_zip;
use sxmle_app::archive::{self, ArchiveChange};
use sxmle_app::documents::{PendingEntries, hash_bytes};
use sxmle_app::entries::{self, EntryError};
use sxmle_app::integrity::{self, ArchiveState};
use sxmle_storage::zip::ZipArchive;

/// Шаблон `_templates` с изменяемым содержимым.
const TEMPLATE: &str = "[media]\\_templates\\trucks.xml";

/// Документ редактора.
const DOCUMENT: &str = "[media]\\classes\\trucks\\ank_mk38.xml";

/// Строки игры в UTF-16LE с BOM.
const STRINGS: &str = "[strings]\\strings_english.str";

/// Рабочий каталог теста.
fn work_dir(name: &str) -> PathBuf {
	let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
	let _ = fs::remove_dir_all(&dir);
	fs::create_dir_all(&dir).expect("рабочий каталог");

	dir
}

/// Каталог распаковки внутри рабочего каталога.
fn main_temp(dir: &Path) -> PathBuf {
	let path = dir.join("mainTemp");
	fs::create_dir_all(&path).expect("mainTemp");

	path
}

/// UTF-16LE с BOM, как файлы строк игры.
fn utf16le(text: &str) -> Vec<u8> {
	let mut bytes = vec![0xFF, 0xFE];

	for unit in text.encode_utf16() {
		bytes.extend_from_slice(&unit.to_le_bytes());
	}

	bytes
}

/// Путь файла записи в `mainTemp` в написании central directory.
fn disk_path(main_temp: &Path, name: &str) -> PathBuf {
	main_temp.join(name)
}

#[test]
fn список_отдаёт_записи_central_directory() {
	let dir = work_dir("entries-list");
	let archive = dir.join("initial.pak");

	build_stored_zip(
		&archive,
		&[
			(TEMPLATE, b"<Truck/>"),
			(DOCUMENT, b"<Truck/>"),
			(STRINGS, b"\xFF\xFE"),
		],
	);

	let entries = entries::list(&archive).expect("список");

	assert_eq!(entries.len(), 3);

	let template = entries::find(&entries, "[MEDIA]/_TEMPLATES/TRUCKS.XML").expect("шаблон");
	assert!(template.managed, "шаблон в списке распаковки");
	assert!(!template.is_document(), "_templates требует подтверждения");
	assert_eq!(template.size, 8);
	assert_eq!(template.method, 0);

	assert!(
		entries::find(&entries, "ank_mk38.xml").is_none(),
		"запись адресуется полным именем, без догадок"
	);

	let document = entries::find(&entries, DOCUMENT).expect("документ");
	assert!(document.is_document(), "трак — документ редактора");
	assert!(document.managed);
}

#[test]
fn чтение_извлекает_запись_по_требованию() {
	let dir = work_dir("entries-extract");
	let archive = dir.join("initial.pak");
	let main_temp = main_temp(&dir);

	build_stored_zip(
		&archive,
		&[
			(TEMPLATE, b"<Truck FuelCapacity=\"200\"/>"),
			(STRINGS, &utf16le("key \"value\"\r\n")),
		],
	);

	let read = entries::read(
		&archive,
		"[media]\\_templates\\trucks.xml",
		&main_temp,
		None,
	)
	.expect("запись прочитана");

	assert_eq!(read.name, TEMPLATE);
	assert_eq!(read.text, "<Truck FuelCapacity=\"200\"/>");
	assert_eq!(read.encoding, "utf-8");
	assert_eq!(read.hash, hash_bytes(b"<Truck FuelCapacity=\"200\"/>"));
	assert_eq!(read.size, 27);
	assert!(
		disk_path(&main_temp, TEMPLATE).is_file(),
		"запись извлечена в mainTemp"
	);

	// Строки игры читаются как UTF-16LE, BOM в текст не попадает.
	let strings = entries::read(&archive, STRINGS, &main_temp, None).expect("строки");
	assert_eq!(strings.text, "key \"value\"\r\n");
	assert_eq!(strings.encoding, "utf-16le");
	assert_eq!(strings.hash, hash_bytes(&utf16le("key \"value\"\r\n")));
}

#[test]
fn существующий_файл_в_main_temp_не_перезаписывается() {
	let dir = work_dir("entries-keep");
	let archive = dir.join("initial.pak");
	let main_temp = main_temp(&dir);

	build_stored_zip(&archive, &[(TEMPLATE, b"<Truck/>")]);

	let path = disk_path(&main_temp, TEMPLATE);
	fs::create_dir_all(path.parent().expect("каталог")).expect("каталог");
	fs::write(&path, b"<Truck Changed=\"1\"/>").expect("правка в mainTemp");

	let read = entries::read(&archive, TEMPLATE, &main_temp, None).expect("прочитано из mainTemp");

	assert_eq!(read.text, "<Truck Changed=\"1\"/>");
}

#[test]
fn бинарная_запись_отвергается() {
	let dir = work_dir("entries-binary");
	let archive = dir.join("initial.pak");
	let main_temp = main_temp(&dir);
	let mut pending = PendingEntries::new();

	build_stored_zip(&archive, &[("textures\\a.dds", &[0, 1, 2, 3, 4])]);

	let error =
		entries::read(&archive, "textures\\a.dds", &main_temp, None).expect_err("бинарная запись");

	assert!(matches!(error, EntryError::Binary { .. }));

	let error = entries::write(
		&archive,
		"textures\\a.dds",
		&main_temp,
		&mut pending,
		"not a texture",
		None,
	)
	.expect_err("бинарная запись не пишется");

	assert!(matches!(error, EntryError::Binary { .. }));
	assert!(pending.is_empty());
}

#[test]
fn большая_запись_отвергается_до_чтения() {
	let dir = work_dir("entries-large");
	let archive = dir.join("initial.pak");
	let main_temp = main_temp(&dir);
	let big = vec![b'a'; entries::READ_LIMIT as usize + 1];

	build_stored_zip(&archive, &[("big.txt", &big)]);

	let error =
		entries::read(&archive, "big.txt", &main_temp, None).expect_err("запись больше 128 КиБ");

	assert!(matches!(error, EntryError::TooLargeRead { .. }));
}

#[test]
fn запись_кодируется_в_исходную_кодировку_и_попадает_в_очередь() {
	let dir = work_dir("entries-write");
	let archive = dir.join("initial.pak");
	let main_temp = main_temp(&dir);
	let mut pending = PendingEntries::new();

	build_stored_zip(&archive, &[(TEMPLATE, b"<Truck/>")]);

	let written = entries::write(
		&archive,
		TEMPLATE,
		&main_temp,
		&mut pending,
		"<Truck FuelCapacity=\"300\"/>",
		None,
	)
	.expect("запись");

	assert!(written.changed);
	assert_eq!(written.name, TEMPLATE);
	assert_eq!(written.encoding, "utf-8");
	assert_eq!(written.size, 27);
	assert!(pending.contains(TEMPLATE), "несохранённая запись в очереди");

	let queued = pending.get(TEMPLATE).expect("запись очереди");
	assert_eq!(queued.bytes, b"<Truck FuelCapacity=\"300\"/>");
	assert_eq!(queued.hash, written.hash);

	let on_disk = fs::read(disk_path(&main_temp, TEMPLATE)).expect("файл mainTemp");
	assert_eq!(on_disk, queued.bytes);

	// Идемпотентность: тот же текст не меняет файл.
	let again = entries::write(
		&archive,
		TEMPLATE,
		&main_temp,
		&mut pending,
		"<Truck FuelCapacity=\"300\"/>",
		None,
	)
	.expect("повторная запись");

	assert!(!again.changed);

	// expectHash: несовпадение — конфликт без записи.
	let error = entries::write(
		&archive,
		TEMPLATE,
		&main_temp,
		&mut pending,
		"<Truck/>",
		Some("00000000"),
	)
	.expect_err("хеш не совпал");

	assert!(matches!(error, EntryError::HashMismatch { .. }));
	assert_eq!(
		fs::read(disk_path(&main_temp, TEMPLATE)).expect("файл mainTemp"),
		b"<Truck FuelCapacity=\"300\"/>",
		"после конфликта файл не изменился"
	);
}

#[test]
fn dry_run_проверяет_но_не_пишет_main_temp_и_очередь() {
	let dir = work_dir("entries-dry-run");
	let archive = dir.join("initial.pak");
	let main_temp = main_temp(&dir);
	let current_hash = hash_bytes(b"<Truck/>");

	build_stored_zip(&archive, &[(TEMPLATE, b"<Truck/>")]);

	let written = entries::dry_run(
		&archive,
		TEMPLATE,
		&main_temp,
		&PendingEntries::new(),
		"<Truck FuelCapacity=\"300\"/>",
		None,
	)
	.expect("проверка без записи");

	assert!(written.changed);
	assert_eq!(written.size, 27);
	assert!(
		!disk_path(&main_temp, TEMPLATE).exists(),
		"dryRun не извлекает запись в mainTemp"
	);

	// expectHash проверяется и в dryRun.
	assert!(
		entries::dry_run(
			&archive,
			TEMPLATE,
			&main_temp,
			&PendingEntries::new(),
			"<Truck FuelCapacity=\"300\"/>",
			Some(&current_hash),
		)
		.is_ok()
	);

	let error = entries::dry_run(
		&archive,
		TEMPLATE,
		&main_temp,
		&PendingEntries::new(),
		"<Truck/>",
		Some("00000000"),
	)
	.expect_err("хеш не совпал");

	assert!(matches!(error, EntryError::HashMismatch { .. }));

	// Существующий файл mainTemp тоже не меняется.
	let path = disk_path(&main_temp, TEMPLATE);
	fs::create_dir_all(path.parent().expect("каталог")).expect("каталог");
	fs::write(&path, b"<Truck Changed=\"1\"/>").expect("файл mainTemp");

	let written = entries::dry_run(
		&archive,
		TEMPLATE,
		&main_temp,
		&PendingEntries::new(),
		"<Truck/>",
		None,
	)
	.expect("проверка поверх mainTemp");

	assert!(written.changed);
	assert_eq!(
		fs::read(&path).expect("файл mainTemp"),
		b"<Truck Changed=\"1\"/>",
		"dryRun не пишет файл"
	);
}

#[test]
fn строки_пишутся_в_utf16le_с_сохранением_bom() {
	let dir = work_dir("entries-strings");
	let archive = dir.join("initial.pak");
	let main_temp = main_temp(&dir);
	let mut pending = PendingEntries::new();

	build_stored_zip(&archive, &[(STRINGS, &utf16le("key \"old\"\r\n"))]);

	let written = entries::write(
		&archive,
		STRINGS,
		&main_temp,
		&mut pending,
		"key \"new\"\r\n",
		None,
	)
	.expect("запись строк");

	assert_eq!(written.encoding, "utf-16le");
	assert_eq!(
		fs::read(disk_path(&main_temp, STRINGS)).expect("файл"),
		utf16le("key \"new\"\r\n"),
		"BOM и все строки сохранены"
	);

	let read = entries::read(&archive, STRINGS, &main_temp, None).expect("прочитано");

	assert_eq!(read.text, "key \"new\"\r\n");
}

#[test]
fn битый_str_и_битый_xml_отвергаются() {
	let dir = work_dir("entries-invalid");
	let archive = dir.join("initial.pak");
	let main_temp = main_temp(&dir);
	let mut pending = PendingEntries::new();

	build_stored_zip(
		&archive,
		&[
			(STRINGS, &utf16le("key \"value\"\r\n")),
			(TEMPLATE, b"<Truck/>"),
		],
	);

	let error = entries::write(
		&archive,
		STRINGS,
		&main_temp,
		&mut pending,
		"no quotes",
		None,
	)
	.expect_err("битые строки");
	assert!(matches!(error, EntryError::InvalidText { .. }));

	let error = entries::write(
		&archive,
		TEMPLATE,
		&main_temp,
		&mut pending,
		"<Truck>",
		None,
	)
	.expect_err("битый XML");
	assert!(matches!(error, EntryError::InvalidXml { .. }));

	let error = entries::write(
		&archive,
		TEMPLATE,
		&main_temp,
		&mut pending,
		"not xml",
		None,
	)
	.expect_err("это не XML");
	assert!(matches!(error, EntryError::InvalidXml { .. }));
}

#[test]
fn опасные_имена_отвергаются_до_обращения_к_архиву() {
	let dir = work_dir("entries-paths");
	let archive = dir.join("initial.pak");
	let main_temp = main_temp(&dir);

	build_stored_zip(&archive, &[(TEMPLATE, b"<Truck/>")]);

	for name in [
		"..\\..\\evil.xml",
		"C:\\Windows\\evil.xml",
		"\\\\server\\share\\evil.xml",
		"[media]\\_templates\\..\\evil.xml",
		"[media]\\_templates\\evil.xml ",
		"[media]\\_templates\\CON.xml",
	] {
		let error = entries::read(&archive, name, &main_temp, None)
			.expect_err("опасное имя должно быть отклонено");

		assert!(
			matches!(error, EntryError::InvalidName { .. }),
			"имя {name:?}: {error:?}"
		);
	}

	// Несуществующая запись — notFound, а не путь.
	let error = entries::read(
		&archive,
		"[media]\\_templates\\missing.xml",
		&main_temp,
		None,
	)
	.expect_err("запись не найдена");

	assert!(matches!(error, EntryError::NotFound { .. }));
}

#[cfg(windows)]
#[test]
fn символическая_ссылка_в_maintemp_отвергается() {
	use std::os::windows::fs::symlink_dir;

	let dir = work_dir("entries-symlink");
	let archive = dir.join("initial.pak");
	let main_temp = main_temp(&dir);
	let outside = dir.join("outside");
	fs::create_dir_all(&outside).expect("внешний каталог");

	build_stored_zip(&archive, &[(TEMPLATE, b"<Truck/>")]);

	// Создание ссылки требует прав (developer mode/администратор). Если прав
	// нет, тест не падает: среда без ссылок не проверяет эту ветку.
	if symlink_dir(&outside, main_temp.join("[media]")).is_err() {
		eprintln!("символические ссылки недоступны: ветка не проверена");

		return;
	}

	let error = entries::read(&archive, TEMPLATE, &main_temp, None)
		.expect_err("ссылка должна быть отвергнута");

	assert!(matches!(error, EntryError::Symlink { .. }), "{error:?}");
}

#[test]
fn документы_без_разрешения_а_шаблоны_нет() {
	let dir = work_dir("entries-access");
	let archive = dir.join("initial.pak");
	let main_temp = main_temp(&dir);

	build_stored_zip(
		&archive,
		&[(TEMPLATE, b"<Truck/>"), (DOCUMENT, b"<Truck/>")],
	);

	let list = entries::list(&archive).expect("список");

	assert!(
		entries::find(&list, DOCUMENT)
			.expect("документ")
			.is_document(),
		"документ редактора не требует подтверждения"
	);
	assert!(
		!entries::find(&list, TEMPLATE)
			.expect("шаблон")
			.is_document(),
		"_templates требует подтверждения"
	);

	// Сценарий чтения не проверяет разрешения: это делает mcp-слой.
	assert!(entries::read(&archive, DOCUMENT, &main_temp, None).is_ok());
}

#[test]
fn сохранение_включает_запись_и_обновляет_отпечаток() {
	let dir = work_dir("entries-save");
	let archive = dir.join("initial.pak");
	let main_temp = main_temp(&dir);
	let store = dir.join("archive.json");
	let mut pending = PendingEntries::new();

	build_stored_zip(&archive, &[(TEMPLATE, b"<Truck FuelCapacity=\"200\"/>")]);
	integrity::remember(&archive, &store).expect("отпечаток до правки");

	let written = entries::write(
		&archive,
		TEMPLATE,
		&main_temp,
		&mut pending,
		"<Truck FuelCapacity=\"300\"/>",
		None,
	)
	.expect("запись");
	let before = integrity::compute(&archive).expect("отпечаток");

	// Сценарий `SaveSession`: байты pending добавляются в пересборку.
	let changes: Vec<ArchiveChange> = pending
		.list()
		.into_iter()
		.map(|entry| ArchiveChange {
			name: entry.archive_name,
			bytes: entry.bytes,
		})
		.collect();
	let updated =
		archive::update_changed_checked(&archive, &changes, &store, |_, _| {}).expect("пересборка");

	assert_eq!(updated.changed, vec![TEMPLATE.to_owned()]);

	let zip = ZipArchive::open(&archive).expect("архив после пересборки");
	let meta = zip.entry(TEMPLATE).expect("запись в архиве");
	let bytes = zip.read(meta).expect("байты записи");

	assert_eq!(bytes, b"<Truck FuelCapacity=\"300\"/>");
	assert_eq!(bytes.len() as u64, written.size);

	let after = integrity::compute(&archive).expect("отпечаток после");
	assert_ne!(
		before.central_crc, after.central_crc,
		"central directory изменился"
	);
	assert_eq!(
		integrity::check(Some(&archive), &store).state,
		ArchiveState::Ok,
		"отпечаток обновлён после сохранения"
	);

	// Очередь очищается после успешного сохранения (как в `SaveSession::run`).
	for name in pending.names() {
		pending.take(&name);
	}

	assert!(pending.is_empty());
}

/// Текст записи в архиве.
fn archive_text(archive: &Path, name: &str) -> String {
	let zip = ZipArchive::open(archive).expect("архив");
	let meta = zip.entry(name).expect("запись в архиве");

	String::from_utf8(zip.read(meta).expect("байты записи")).expect("utf-8")
}

#[test]
fn запись_отменённой_правки_возвращается_к_архиву() {
	let dir = work_dir("entries-discard");
	let archive = dir.join("initial.pak");
	let main_temp = main_temp(&dir);
	let mut pending = PendingEntries::new();

	build_stored_zip(&archive, &[(TEMPLATE, b"<Truck FuelCapacity=\"200\"/>")]);

	entries::write(
		&archive,
		TEMPLATE,
		&main_temp,
		&mut pending,
		"<Truck FuelCapacity=\"300\"/>",
		None,
	)
	.expect("запись");
	assert_eq!(
		fs::read(disk_path(&main_temp, TEMPLATE)).expect("файл mainTemp"),
		b"<Truck FuelCapacity=\"300\"/>"
	);

	let report = entries::discard_pending(&mut pending, Some(&main_temp), None);

	assert_eq!(report.discarded, 1);
	assert_eq!(report.restored, vec![TEMPLATE.to_owned()]);
	assert!(report.leftover.is_empty(), "восстановление удалось");
	assert!(pending.is_empty());
	assert_eq!(
		fs::read(disk_path(&main_temp, TEMPLATE)).expect("файл mainTemp"),
		b"<Truck FuelCapacity=\"200\"/>",
		"файл снова равен архивному"
	);

	let read = entries::read(&archive, TEMPLATE, &main_temp, None).expect("чтение после отмены");

	assert_eq!(read.text, "<Truck FuelCapacity=\"200\"/>");
	assert_eq!(read.hash, hash_bytes(b"<Truck FuelCapacity=\"200\"/>"));
}

#[test]
fn отмена_не_меняет_архив_при_полной_пересборке() {
	let dir = work_dir("entries-discard-rebuild");
	let archive = dir.join("initial.pak");
	let main_temp = main_temp(&dir);
	let mut pending = PendingEntries::new();

	build_stored_zip(&archive, &[(TEMPLATE, b"<Truck FuelCapacity=\"200\"/>")]);

	entries::write(
		&archive,
		TEMPLATE,
		&main_temp,
		&mut pending,
		"<Truck FuelCapacity=\"300\"/>",
		None,
	)
	.expect("запись");
	entries::discard_pending(&mut pending, Some(&main_temp), None);

	let updated = archive::update_from_dir(&archive, &main_temp, |_, _| {})
		.expect("полная пересборка не находит изменений");

	assert!(
		updated.changed.is_empty(),
		"отменённая правка не попала в архив"
	);
	assert!(updated.added.is_empty());
	assert_eq!(
		archive_text(&archive, TEMPLATE),
		"<Truck FuelCapacity=\"200\"/>"
	);
}

#[test]
fn отмена_по_имени_не_трогает_другие_записи() {
	let dir = work_dir("entries-discard-one");
	let archive = dir.join("initial.pak");
	let main_temp = main_temp(&dir);
	let mut pending = PendingEntries::new();

	build_stored_zip(
		&archive,
		&[
			(TEMPLATE, b"<Truck/>"),
			(DOCUMENT, b"<Truck Type=\"Truck\"/>"),
		],
	);

	entries::write(
		&archive,
		TEMPLATE,
		&main_temp,
		&mut pending,
		"<Truck A=\"1\"/>",
		None,
	)
	.expect("правка шаблона");
	entries::write(
		&archive,
		DOCUMENT,
		&main_temp,
		&mut pending,
		"<Truck Type=\"Truck\" Price=\"5\"/>",
		None,
	)
	.expect("правка документа");

	let report =
		entries::discard_pending(&mut pending, Some(&main_temp), Some(&[TEMPLATE.to_owned()]));

	assert_eq!(report.discarded, 1);
	assert_eq!(report.restored, vec![TEMPLATE.to_owned()]);
	assert_eq!(
		fs::read(disk_path(&main_temp, TEMPLATE)).expect("файл шаблона"),
		b"<Truck/>",
		"отменённая запись вернулась к архиву"
	);
	assert_eq!(
		fs::read(disk_path(&main_temp, DOCUMENT)).expect("файл документа"),
		b"<Truck Type=\"Truck\" Price=\"5\"/>",
		"другая запись не тронута"
	);
	assert!(
		pending.contains(DOCUMENT),
		"другая запись осталась в очереди"
	);
}

#[test]
fn повторная_правка_отменяется_к_архиву_а_не_к_предыдущей() {
	let dir = work_dir("entries-discard-repeat");
	let archive = dir.join("initial.pak");
	let main_temp = main_temp(&dir);
	let mut pending = PendingEntries::new();

	build_stored_zip(&archive, &[(TEMPLATE, b"<Truck FuelCapacity=\"200\"/>")]);

	entries::write(
		&archive,
		TEMPLATE,
		&main_temp,
		&mut pending,
		"<Truck FuelCapacity=\"300\"/>",
		None,
	)
	.expect("первая правка");
	entries::write(
		&archive,
		TEMPLATE,
		&main_temp,
		&mut pending,
		"<Truck FuelCapacity=\"400\"/>",
		None,
	)
	.expect("вторая правка");

	let report = entries::discard_pending(&mut pending, Some(&main_temp), None);

	assert_eq!(report.restored, vec![TEMPLATE.to_owned()]);
	assert_eq!(
		fs::read(disk_path(&main_temp, TEMPLATE)).expect("файл mainTemp"),
		b"<Truck FuelCapacity=\"200\"/>",
		"исходные байты — архив, а не первая несохранённая правка"
	);
}

#[test]
fn запись_без_original_просто_удаляется_из_очереди() {
	let dir = work_dir("entries-discard-plain");
	let archive = dir.join("initial.pak");
	let main_temp = main_temp(&dir);
	let mut pending = PendingEntries::new();

	build_stored_zip(&archive, &[(TEMPLATE, b"<Truck/>")]);
	pending.add(sxmle_app::documents::PendingEntry::new(
		TEMPLATE,
		b"<Truck A=\"1\"/>".to_vec(),
		"utf-8",
	));

	let report = entries::discard_pending(&mut pending, Some(&main_temp), None);

	assert_eq!(report.discarded, 1);
	assert!(report.restored.is_empty(), "восстанавливать нечего");
	assert!(report.leftover.is_empty());
	assert!(pending.is_empty());
	assert!(
		!disk_path(&main_temp, TEMPLATE).exists(),
		"файл не создавался"
	);
}
