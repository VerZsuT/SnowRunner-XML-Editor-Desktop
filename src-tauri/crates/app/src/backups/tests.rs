//! Тесты датированных копий: имена, создание, список и удаление старых.

use std::fs;
use std::path::Path;

use chrono::{DateTime, Local, TimeZone};

use super::*;

/// Локальное время для чистых тестов штампа.
fn at(year: i32, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> DateTime<Local> {
	Local
		.with_ymd_and_hms(year, month, day, hour, minute, second)
		.single()
		.expect("локальное время существует")
}

/// Уникальный каталог теста.
fn work_dir() -> PathBuf {
	crate::test_support::temp_dir("backups")
}

/// Создаёт копию архива с указанным содержимым.
fn make_archive(dir: &Path, bytes: &[u8]) -> PathBuf {
	let path = dir.join("initial.pak");

	fs::write(&path, bytes).expect("архив записан");

	path
}

#[test]
fn штамп_локального_времени() {
	assert_eq!(stamp(at(2026, 11, 29, 15, 30, 2)), "2026-11-29_15-30-02");
	assert_eq!(
		stamp(at(2026, 1, 2, 3, 4, 5)),
		"2026-01-02_03-04-05",
		"однозначные числа дополняются нулями"
	);
	assert_eq!(
		stamp(at(2026, 12, 31, 0, 0, 0)),
		"2026-12-31_00-00-00",
		"полночь"
	);
}

#[test]
fn создаёт_датированную_копию_с_теми_же_байтами() {
	let dir = work_dir();
	let folder = dir.join("backups");
	let source = make_archive(&dir, b"initial data");
	let before = fs::read(&source).expect("исходный архив");

	let copy = create(&source, &folder, at(2026, 11, 29, 15, 30, 2)).expect("копия создана");

	assert_eq!(copy.name, "initial_2026-11-29_15-30-02.pak");
	assert!(copy.dated);
	assert_eq!(copy.path, folder.join(&copy.name));
	assert_eq!(copy.size, b"initial data".len() as u64);
	assert_eq!(fs::read(&copy.path).expect("копия"), before);
	assert_eq!(fs::read(&source).expect("архив не изменён"), before);
	assert!(
		!folder.join("initial.pak").exists(),
		"initial.pak не перезаписывается"
	);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn вторая_копия_в_ту_же_секунду_получает_суффикс() {
	let dir = work_dir();
	let folder = dir.join("backups");
	let source = make_archive(&dir, b"data");
	let stamp = at(2026, 11, 29, 15, 30, 2);

	let first = create(&source, &folder, stamp).expect("первая копия");
	let second = create(&source, &folder, stamp).expect("вторая копия");
	let third = create(&source, &folder, stamp).expect("третья копия");

	assert_eq!(first.name, "initial_2026-11-29_15-30-02.pak");
	assert_eq!(second.name, "initial_2026-11-29_15-30-02-2.pak");
	assert_eq!(third.name, "initial_2026-11-29_15-30-02-3.pak");
	assert!(first.path.is_file() && second.path.is_file() && third.path.is_file());

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn список_содержит_копии_и_initial_последним() {
	let dir = work_dir();
	let folder = dir.join("backups");
	let source = make_archive(&dir, b"data");

	create(&source, &folder, at(2026, 11, 29, 10, 0, 0)).expect("копия 1");
	create(&source, &folder, at(2026, 11, 29, 11, 0, 0)).expect("копия 2");
	create(&source, &folder, at(2026, 11, 29, 12, 0, 0)).expect("копия 3");
	fs::copy(&source, folder.join("initial.pak")).expect("копия 1.4.0");
	fs::write(folder.join("notes.txt"), b"foreign").expect("чужой файл");
	fs::create_dir_all(folder.join("subdir")).expect("чужой каталог");

	let copies = list(&folder);
	let names: Vec<&str> = copies.iter().map(|copy| copy.name.as_str()).collect();

	assert_eq!(
		names,
		[
			"initial_2026-11-29_12-00-00.pak",
			"initial_2026-11-29_11-00-00.pak",
			"initial_2026-11-29_10-00-00.pak",
			"initial.pak",
		],
		"новые сверху, initial.pak последним"
	);
	assert!(copies.iter().filter(|copy| copy.dated).count() == 3);
	assert!(!copies.last().expect("список не пуст").dated);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn пустой_каталог_даёт_пустой_список() {
	let dir = work_dir();
	let folder = dir.join("backups");

	assert!(list(&folder).is_empty(), "каталога нет");
	fs::create_dir_all(&folder).expect("каталог создан");
	assert!(list(&folder).is_empty(), "каталог пуст");

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn удаляет_старейшие_сверх_лимита() {
	let dir = work_dir();
	let folder = dir.join("backups");
	let source = make_archive(&dir, b"data");

	let names: Vec<String> = (0..5)
		.map(|hour| {
			create(&source, &folder, at(2026, 11, 29, 10 + hour, 0, 0))
				.expect("копия")
				.name
		})
		.collect();

	fs::copy(&source, folder.join("initial.pak")).expect("копия 1.4.0");
	fs::write(folder.join("notes.txt"), b"foreign").expect("чужой файл");

	let (removed, failed) = prune(&folder, 3);

	assert_eq!(failed.len(), 0);
	assert_eq!(removed.len(), 2, "удалены две самые старые копии");
	assert_eq!(
		removed
			.iter()
			.map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
			.collect::<Vec<_>>(),
		vec![names[1].clone(), names[0].clone()]
	);
	assert!(
		folder.join("initial.pak").is_file(),
		"initial.pak не удаляется"
	);
	assert!(
		folder.join("notes.txt").is_file(),
		"чужие файлы не трогаются"
	);
	assert_eq!(
		list(&folder).iter().filter(|copy| copy.dated).count(),
		3,
		"осталось три датированные копии"
	);

	// Меньше лимита — удалять нечего; большой лимит тоже безопасен.
	assert_eq!(
		prune(&folder, 1).0.len(),
		2,
		"keep = 1 оставляет одну копию"
	);
	assert!(
		prune(&folder, 20).0.is_empty(),
		"keep = 20 ничего не удаляет"
	);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn проверяет_имя_копии() {
	for name in [
		"initial.pak",
		"initial_2026-01-01_10-00-00.pak",
		"INITIAL_2026-01-01_10-00-00.PAK",
	] {
		assert!(is_backup_name(name), "{name} — имя копии");
	}

	for name in [
		"",
		"..",
		"a/b.pak",
		"a\\b.pak",
		"C:x.pak",
		"initial.txt",
		"initial",
		"other.pak",
		"initial_dir.pak/..",
	] {
		assert!(!is_backup_name(name), "{name} — не имя копии");
	}
}

#[test]
fn находит_копию_по_имени() {
	let dir = work_dir();
	let folder = dir.join("backups");
	let source = make_archive(&dir, b"data");
	let copy = create(&source, &folder, at(2026, 11, 29, 15, 30, 2)).expect("копия");

	let found = find(&folder, &copy.name).expect("копия найдена");

	assert_eq!(found.path, copy.path);
	assert_eq!(found.size, copy.size);

	assert!(matches!(
		find(&folder, "../initial.pak"),
		Err(BackupError::InvalidName { .. })
	));
	assert!(matches!(
		find(&folder, "initial_2020-01-01_00-00-00.pak"),
		Err(BackupError::Missing { .. })
	));

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn проверяет_структуру_копии_до_замены() {
	let dir = work_dir();
	let folder = dir.join("backups");
	let source = dir.join("initial.pak");
	let good = folder.join("initial_2026-01-01_10-00-00.pak");
	let broken = folder.join("initial_2026-01-01_11-00-00.pak");

	fs::create_dir_all(&folder).expect("каталог копий");
	crate::test_support::build_stored_zip(&source, &[("[media]\\a.xml", b"a")]);
	fs::copy(&source, &good).expect("годная копия");
	fs::write(&broken, b"not a zip archive").expect("битая копия");

	assert!(validate(&find(&folder, "initial_2026-01-01_10-00-00.pak").unwrap()).is_ok());
	assert!(validate(&find(&folder, "initial_2026-01-01_11-00-00.pak").unwrap()).is_err());

	let _ = fs::remove_dir_all(&dir);
}
