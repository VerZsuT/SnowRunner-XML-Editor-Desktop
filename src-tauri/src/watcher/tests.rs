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
