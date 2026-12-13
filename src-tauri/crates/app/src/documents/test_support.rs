//! Общие помощники тестов модуля `documents`: временный каталог игры.

use std::fs;
use std::path::{Path, PathBuf};

use super::{DocumentKind, Documents};
use crate::game::{GameDirs, GameFiles};

/// Документ трака с атрибутом, вложенным элементом и сокетом.
pub(crate) const TRUCK: &str = "<Truck>\r\n\t<TruckData FuelCapacity=\"200\" />\r\n\t<GameData>\r\n\t\t<WinchSocket Pos=\"(1; 2; 3)\" />\r\n\t</GameData>\r\n</Truck>\r\n";

/// Уникальный каталог теста с каталогами игры.
pub(crate) fn work_dir() -> PathBuf {
	let dir = crate::test_support::temp_dir("documents");
	fs::create_dir_all(dir.join("[media]/classes/trucks")).unwrap();
	fs::create_dir_all(dir.join("[media]/_templates")).unwrap();

	dir
}

/// Файлы игры поверх каталога теста.
pub(crate) fn files(dir: &Path) -> GameFiles {
	GameFiles::new(
		GameDirs {
			root: dir.to_path_buf(),
			classes: dir.join("[media]/classes"),
			templates: dir.join("[media]/_templates"),
			dlc: dir.join("[media]/_dlc"),
			mods: dir.join("mods"),
			mods_json: dir.join("jsons/mods.json"),
		},
		None,
	)
}

/// Записывает файл трака.
pub(crate) fn write_truck(dir: &Path, name: &str, source: &str) {
	fs::write(
		dir.join(format!("[media]/classes/trucks/{name}.xml")),
		source,
	)
	.unwrap();
}

/// Читает файл трака.
pub(crate) fn read_truck(dir: &Path, name: &str) -> String {
	fs::read_to_string(dir.join(format!("[media]/classes/trucks/{name}.xml"))).unwrap()
}

/// Открывает трак в новом реестре.
pub(crate) fn open_fresh(dir: &Path) -> Documents {
	let files = files(dir);
	let mut documents = Documents::new();

	documents
		.open(&files, DocumentKind::Truck, "truck")
		.unwrap();

	documents
}
