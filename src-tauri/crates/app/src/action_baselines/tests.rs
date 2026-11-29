//! Тесты модуля `action_baselines`: снимки действий траков.

use std::fs;

use super::*;

/// Уникальный каталог теста.
fn work_dir() -> PathBuf {
	crate::test_support::temp_dir("baselines")
}

#[test]
fn отсутствующий_файл_даёт_пустой_набор() {
	let dir = work_dir();
	let baselines = Baselines::load(dir.join("action-baselines.json"));

	assert!(baselines.get("[media]\\classes\\trucks\\ank.xml").is_none());

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn remember_не_перезаписывает_существующий_снимок() {
	let dir = work_dir();
	let path = dir.join("action-baselines.json");
	let mut baselines = Baselines::load(&path);
	let first = ActionBaseline {
		crane_ru: true,
		..ActionBaseline::default()
	};
	let second = ActionBaseline {
		crane_us: true,
		..ActionBaseline::default()
	};

	assert!(baselines.remember("truck", first).unwrap());
	assert!(!baselines.remember("truck", second).unwrap());
	assert_eq!(baselines.get("truck"), Some(first));
	assert_eq!(
		Baselines::load(&path).get("truck"),
		Some(first),
		"снимок попал в файл"
	);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn remove_и_clear_сохраняют_файл() {
	let dir = work_dir();
	let path = dir.join("action-baselines.json");
	let mut baselines = Baselines::load(&path);

	assert!(!baselines.remove("missing").unwrap());
	assert!(!path.exists(), "без изменений файл не создаётся");

	baselines
		.remember("first", ActionBaseline::default())
		.unwrap();
	assert!(baselines.remove("first").unwrap());
	assert!(path.is_file());
	assert!(Baselines::load(&path).get("first").is_none());

	baselines
		.remember("second", ActionBaseline::default())
		.unwrap();
	assert_eq!(baselines.clear().unwrap(), 1);
	assert!(path.is_file());
	assert!(Baselines::load(&path).get("second").is_none());

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn битый_json_читается_как_пустой() {
	let dir = work_dir();
	let path = dir.join("action-baselines.json");

	fs::write(&path, "{ это не json").unwrap();

	assert!(Baselines::load(&path).get("truck").is_none());

	let _ = fs::remove_dir_all(&dir);
}
