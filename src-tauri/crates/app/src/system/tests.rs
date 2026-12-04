//! Тесты модуля `system`: открытие путей и командная строка отложенного запуска.

use std::path::Path;

use super::*;

#[test]
fn путь_с_пробелами_и_юникодом_экранируется() {
	let path = Path::new(r"C:\Program Files\Снегопад XML\uninstall.exe");
	let command = delayed_command(path);

	assert_eq!(
		command,
		r#"ping -n 3 127.0.0.1 >nul & start "" "C:\Program Files\Снегопад XML\uninstall.exe""#
	);
	assert!(
		command.contains(&format!("\"{}\"", path.display())),
		"путь в кавычках: {command}"
	);
}

#[test]
fn без_кавычек_путь_с_пробелом_не_годится() {
	let path = Path::new(r"C:\Program Files\SnowRunner XML Editor\uninstall.exe");
	let command = delayed_command(path);
	let unquoted = format!("{EXIT_DELAY} & start \"\" {}", path.display());

	assert_ne!(command, unquoted, "путь без кавычек не годится");
	assert!(
		command.contains(&format!("\"{}\"", path.display())),
		"экранированный путь: {command}"
	);
}

#[test]
fn запуск_отложен_после_выхода() {
	let command = delayed_command(Path::new(r"C:\SnowRunner XML Editor\uninstall.exe"));

	assert!(
		command.starts_with(EXIT_DELAY),
		"сначала ожидание выхода процесса: {command}"
	);
	assert!(
		command.contains("start \"\""),
		"затем отдельный запуск: {command}"
	);
}

#[test]
fn отсутствующий_путь_не_открывается() {
	let dir = crate::test_support::temp_dir("system");
	let missing = dir.join("нет-файла.xml");

	assert!(
		matches!(open_path(&missing), Err(SystemError::NotFound(path)) if path == missing),
		"отсутствующий файл — ошибка, а не открытие «Документов»"
	);
}

#[test]
fn открываемый_каталог_создаётся() {
	let dir = crate::test_support::temp_dir("system");
	let folder = dir.join("backups").join("nested");

	create_folder(&folder).expect("каталог создан");

	assert!(folder.is_dir());
}

#[cfg(windows)]
#[test]
fn прямые_слэши_заменяются_на_обратные() {
	// Так выглядит путь документа, собранный из имён записей zip.
	let path = Path::new(r"C:\AppData\mainTemp\[media]/classes/trucks/ank_mk38.xml");
	let normalized = windows_path(path);

	assert_eq!(
		normalized.to_string_lossy(),
		r"C:\AppData\mainTemp\[media]\classes\trucks\ank_mk38.xml"
	);
}

#[cfg(windows)]
#[test]
fn причины_отказа_оболочки_различаются() {
	assert_eq!(shell_reason(2), "файл не найден");
	assert_eq!(shell_reason(5), "доступ запрещён");
	assert_eq!(
		shell_reason(31),
		"для этого типа файлов нет программы по умолчанию"
	);
	assert_eq!(shell_reason(0), "не хватает памяти");
	assert!(!shell_reason(1234).is_empty());
}
