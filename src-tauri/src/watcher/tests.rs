//! Тесты watcher: изменение файла доходит до колбэка, пустой список выключает.

use std::fs;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::*;

/// Уникальный временный каталог теста.
fn work_dir() -> PathBuf {
	let id = SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.map(|duration| duration.as_nanos())
		.unwrap_or(0);
	let dir = std::env::temp_dir().join(format!("sxmle-watcher-{}-{id}", std::process::id()));

	let _ = fs::remove_dir_all(&dir);
	fs::create_dir_all(&dir).expect("временный каталог");

	dir
}

#[test]
fn watcher_сообщает_об_изменении_и_выключается() {
	let dir = work_dir();
	let file = dir.join("doc.xml");

	fs::write(&file, b"<Truck />").expect("файл записан");

	let watcher = WatcherState::default();
	let (sender, receiver) = mpsc::channel();

	watcher
		.watch(vec![file.clone()], move |paths| {
			let _ = sender.send(paths);
		})
		.expect("watcher запущен");

	// Даём watcher встать на наблюдение: событие, пришедшее раньше, теряется.
	thread::sleep(Duration::from_millis(300));
	fs::write(&file, b"<Truck changed=\"1\" />").expect("файл изменён");

	let paths = receiver
		.recv_timeout(Duration::from_secs(5))
		.expect("изменение должно дойти до колбэка");

	assert_eq!(paths.len(), 1);
	assert!(
		paths[0].ends_with("doc.xml"),
		"неожиданный путь: {}",
		paths[0]
	);

	// Выключение: пустой список снимает наблюдателя.
	watcher.watch(Vec::new(), |_| {}).expect("watcher выключен");
	while receiver.try_recv().is_ok() {}

	thread::sleep(Duration::from_millis(200));
	fs::write(&file, b"<Truck />").expect("файл изменён после выключения");

	assert!(
		receiver.recv_timeout(Duration::from_millis(1_500)).is_err(),
		"после выключения события не приходят"
	);

	let _ = fs::remove_dir_all(&dir);
}

/// Запоминает байты как свою запись файла.
fn remember(watcher: &WatcherState, path: &Path, bytes: &[u8]) {
	let path = path.to_path_buf();

	watcher.remember_written(std::slice::from_ref(&path), &[bytes.to_vec()]);
}

/// Проверяет событие по отпечатку, как это делает колбэк watcher.
fn own_write(watcher: &WatcherState, path: &Path) -> bool {
	take_own_write(&watcher.writes, path)
}

#[test]
fn path_key_нормализует_регистр_и_слэши() {
	assert_eq!(
		path_key(Path::new("C:\\Data\\MainTemp\\Doc.XML")),
		path_key(Path::new("c:/data/maintemp/doc.xml"))
	);
}

#[test]
fn своя_запись_отбрасывается() {
	let dir = work_dir();
	let file = dir.join("doc.xml");
	let bytes = b"<Truck />";

	fs::write(&file, bytes).expect("файл записан");

	let watcher = WatcherState::default();

	remember(&watcher, &file, bytes);

	// Содержимое на диске совпало с отпечатком: событие своё и подавлено.
	assert!(own_write(&watcher, &file));

	// Отпечаток одноразовый: после проверки его уже нет.
	assert!(!own_write(&watcher, &file));

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn изменение_после_штампа_доставляется() {
	let dir = work_dir();
	let file = dir.join("doc.xml");

	fs::write(&file, b"<Truck />").expect("файл записан");

	let watcher = WatcherState::default();

	remember(&watcher, &file, b"<Truck />");

	// Файл изменили ещё раз: размер и CRC32 уже не те, событие внешнее.
	fs::write(&file, b"<Truck changed=\"1\" />").expect("файл изменён");

	assert!(!own_write(&watcher, &file));

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn crc_совпал_при_другом_mtime() {
	let dir = work_dir();
	let file = dir.join("doc.xml");
	let bytes = b"<Truck />";

	fs::write(&file, bytes).expect("файл записан");

	let watcher = WatcherState::default();

	remember(&watcher, &file, bytes);

	// Перезапись теми же байтами меняет время изменения, но не содержимое:
	// событие о такой записи — своё, и время в проверке не участвует.
	let changed_at = UNIX_EPOCH + Duration::from_secs(1_000_000);

	fs::File::options()
		.write(true)
		.open(&file)
		.expect("файл открыт")
		.set_modified(changed_at)
		.expect("время изменения");

	assert!(own_write(&watcher, &file));

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn удалённый_после_штампа_файл_доставляется() {
	let dir = work_dir();
	let file = dir.join("doc.xml");

	fs::write(&file, b"<Truck />").expect("файл записан");

	let watcher = WatcherState::default();

	remember(&watcher, &file, b"<Truck />");
	fs::remove_file(&file).expect("файл удалён");

	// Файла нет — прочитать и сравнить нечего: событие доставляется.
	assert!(!own_write(&watcher, &file));

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn clear_written_снимает_подавление() {
	let dir = work_dir();
	let file = dir.join("doc.xml");
	let bytes = b"<Truck />";

	fs::write(&file, bytes).expect("файл записан");

	let watcher = WatcherState::default();

	remember(&watcher, &file, bytes);
	watcher.clear_written();

	// Пересборка закончилась: свои записи больше не подавляются.
	assert!(!own_write(&watcher, &file));

	let _ = fs::remove_dir_all(&dir);
}
