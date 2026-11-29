//! Тесты модуля `system`: командная строка отложенного запуска.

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
