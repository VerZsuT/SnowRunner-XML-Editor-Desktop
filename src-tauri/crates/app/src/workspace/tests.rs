//! Тесты `Workspace`: сброс и владение конфигурацией.

use std::path::PathBuf;

use super::*;
use crate::action_baselines::ActionBaseline;
use crate::mods::ModEntry;
use crate::paths::DataMode;
use crate::test_support::temp_dir;

/// Пути программы во временном каталоге.
fn paths(root: PathBuf) -> Paths {
	Paths {
		root: root.clone(),
		data_root: root,
		mode: DataMode::Installed,
	}
}

/// Установленный мод для заполнения списка.
fn mod_entry() -> ModEntry {
	ModEntry {
		file_name: "sample.pak".to_owned(),
		name: "sample".to_owned(),
		path: "sample.pak".to_owned(),
		size: 0.0,
		crc32: None,
	}
}

#[test]
fn reset_перезагружает_хранилища() {
	let root = temp_dir("workspace-reset");
	let paths = paths(root);
	let workspace = Workspace::new(paths.clone(), Config::new("2.0.0", false));

	workspace
		.library()
		.toggle_favorite("ank_mk38")
		.expect("избранное");
	workspace.mods().store(mod_entry()).expect("список модов");
	workspace
		.baselines_mut()
		.remember("classes/trucks/ank_mk38.xml", ActionBaseline::default())
		.expect("снимок действий");

	assert!(!workspace.library().favorites().is_empty());
	assert_eq!(workspace.mods().entries().len(), 1);
	assert!(
		workspace
			.baselines()
			.get("classes/trucks/ank_mk38.xml")
			.is_some()
	);

	workspace.reset(false).expect("сброс");

	assert!(
		workspace.library().favorites().is_empty(),
		"избранное не перечитано"
	);
	assert!(
		workspace.mods().entries().is_empty(),
		"список модов не перечитан"
	);
	assert!(
		workspace
			.baselines()
			.get("classes/trucks/ank_mk38.xml")
			.is_none(),
		"снимки действий не перечитаны"
	);
	assert_eq!(workspace.config().version, "2.0.0");
	assert!(!paths.json("favorites").exists(), "файл избранного остался");
}

#[test]
fn config_возвращается_клоном() {
	let root = temp_dir("workspace-config");
	let workspace = Workspace::new(paths(root), Config::new("2.0.0", false));
	let baseline = workspace.config();
	let mut copy = baseline.clone();

	copy.initial_path = Some("changed.pak".to_owned());
	copy.lang = "CH".to_owned();

	assert_eq!(
		workspace.config(),
		baseline,
		"изменение клона не должно трогать состояние"
	);
}
