//! Интеграционные тесты переноса данных 1.4.0.
//!
//! Тесты повторяют шаги команды `legacy_import` без Tauri: чтение, конфигурация,
//! бэкапы, списки и моды. Фикстура строится `Workspace::new`; `test_support` из
//! библиотеки недоступен (он `pub(crate)`), поэтому каталоги свои.

use std::fs;
use std::path::{Path, PathBuf};

use sxmle_app::config::{Config, ConfigStore};
use sxmle_app::legacy;
use sxmle_app::lists::Library;
use sxmle_app::mods::Mods;
use sxmle_app::recovery::{self, RecoveryCandidateState, RecoveryChanges};

/// Записывает файл, создавая родительские каталоги.
fn write(path: &Path, content: &[u8]) {
	if let Some(parent) = path.parent() {
		fs::create_dir_all(parent).unwrap();
	}

	fs::write(path, content).unwrap();
}

/// Читает json-файл.
fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> T {
	serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

/// Временный каталог теста: установка 1.4.0 и каталог данных 2.0.0.
struct Workspace {
	/// Корень теста.
	root: PathBuf,

	/// Каталог приложения 1.4.0 (`resources\\app`).
	source: PathBuf,

	/// Каталог данных 2.0.0.
	data: PathBuf,

	/// Архив `initial.pak`, на который смотрит конфигурация 1.4.0.
	archive: PathBuf,
}

impl Workspace {
	/// Готовит данные 1.4.0 и пустой каталог данных 2.0.0.
	fn new(name: &str) -> Self {
		let root =
			std::env::temp_dir().join(format!("sxmle-legacy-it-{}-{name}", std::process::id()));
		let _ = fs::remove_dir_all(&root);

		let source = root.join("resources").join("app");
		let data = root.join("data");
		let archive = root.join("game").join("initial.pak");
		let jsons = source.join("jsons");

		write(&archive, b"archive");

		let config = serde_json::json!({
			"version": "1.4.0",
			"buildType": "prod",
			"lang": "RU",
			"initialPath": archive.to_string_lossy(),
			"checkUpdates": false,
			"useMods": true,
			"openWhatsNew": false,
			"advancedMode": true,
			"optimizeUnpack": true
		});

		write(
			&jsons.join("config.json"),
			&serde_json::to_vec_pretty(&config).unwrap(),
		);
		write(
			&jsons.join("favorites.json"),
			br#"{ "version": "1.0", "data": ["ank_mk38", "voron_ae"] }"#,
		);
		write(
			&jsons.join("edited.json"),
			br#"{
				"version": "1.0",
				"data": [
					{ "name": "ank_mk38", "isTrailer": false, "dlc": null, "mod": null },
					{ "name": "trailer_flatbed", "isTrailer": true }
				]
			}"#,
		);
		write(
			&jsons.join("mods.json"),
			br#"{
				"version": "1.0",
				"data": [
					{ "fileName": "MyMod.pak", "name": "MyMod", "path": "D:\\Mods\\MyMod.pak" }
				]
			}"#,
		);
		write(&source.join("backups").join("initial.pak"), b"initial");
		write(
			&source
				.join("backups")
				.join("initial_2026-01-01_10-00-00.pak"),
			b"dated",
		);
		write(
			&source.join("backups/previous_initial/[media]/classes/trucks/ank_mk38.xml"),
			b"<Truck><TruckData FuelCapacity=\"100\"/></Truck>",
		);

		Self {
			root,
			source,
			data,
			archive,
		}
	}

	/// Конфигурация 2.0.0 с диска.
	fn config(&self) -> Config {
		ConfigStore::new(self.data.join("jsons/config.json")).load(Config::default())
	}

	/// Списки 2.0.0 с диска.
	fn library(&self) -> Library {
		Library::load(
			self.data.join("jsons/favorites.json"),
			self.data.join("jsons/edited.json"),
			self.data.join("jsons/edited-documents.json"),
		)
	}
}

impl Drop for Workspace {
	fn drop(&mut self) {
		let _ = fs::remove_dir_all(&self.root);
	}
}

/// Отчёт тестового импорта: те же шаги, что у команды `legacy_import`.
#[derive(Debug, Default)]
struct ImportReport {
	/// Настройки применены.
	config: bool,

	/// Сколько избранного добавлено.
	favorites: usize,

	/// Сколько изменённых добавлено.
	edited: usize,

	/// Сколько модов добавлено.
	mods: usize,

	/// Имена скопированных бэкапов.
	backups: Vec<String>,

	/// Скопирован `previous_initial`.
	previous_initial: bool,

	/// Пропущенные пункты.
	skipped: Vec<String>,

	/// Ошибки чтения и копирования.
	errors: Vec<String>,

	/// Итоговый путь к архиву.
	initial_path: Option<String>,
}

/// Повторяет шаги команды импорта: конфигурация, бэкапы, списки и моды.
fn import(workspace: &Workspace) -> ImportReport {
	let data = legacy::read(&workspace.source).expect("данные 1.4.0");
	let mut report = ImportReport::default();

	for (name, from) in &data.backups {
		let target = workspace.data.join("backups").join(name);

		match legacy::copy_backup(from, &target) {
			Ok(true) => report.backups.push(name.clone()),
			Ok(false) => report.skipped.push(name.clone()),
			Err(error) => report.errors.push(error.to_string()),
		}
	}

	if let Some(previous) = &data.previous_initial {
		let target = workspace.data.join("backups/previous_initial");

		if target.exists() {
			report.skipped.push("previous_initial".to_owned());
		} else {
			match legacy::copy_dir(previous, &target) {
				Ok(_) => report.previous_initial = true,
				Err(error) => report.errors.push(error.to_string()),
			}
		}
	}

	let archive_exists = data
		.config
		.initial_path
		.as_deref()
		.map(|value| Path::new(value).is_file())
		.unwrap_or(false);
	let store = ConfigStore::new(workspace.data.join("jsons/config.json"));
	let current = store.load(Config::default());
	let next = legacy::apply_config(&current, &data.config, archive_exists);

	report.config = next != current;

	let actual = if report.config {
		store.save(&next).expect("конфигурация записана");

		next
	} else {
		current
	};

	report.initial_path = actual.initial_path.clone();

	let mut library = workspace.library();
	let merged = library
		.merge_legacy(&data.favorites, &data.edited)
		.expect("списки слиты");

	report.favorites = merged.favorites;
	report.edited = merged.edited;

	let mut mods = Mods::load(workspace.data.join("jsons/mods.json"));
	let (added, skipped) = mods.merge(data.mods).expect("моды слиты");

	report.mods = added;
	report.skipped.extend(skipped);
	report.errors.extend(data.errors);

	report
}

#[test]
fn импорт_в_пустой_каталог() {
	let workspace = Workspace::new("empty");
	let report = import(&workspace);

	assert!(report.config, "настройки перенесены");
	assert_eq!(report.favorites, 2);
	assert_eq!(report.edited, 2);
	assert_eq!(report.mods, 1);
	assert_eq!(
		report.backups,
		["initial.pak", "initial_2026-01-01_10-00-00.pak"]
	);
	assert!(report.previous_initial, "previous_initial скопирован");
	assert!(report.errors.is_empty(), "ошибок нет: {:?}", report.errors);
	assert!(
		report.skipped.is_empty(),
		"пропусков нет: {:?}",
		report.skipped
	);

	let config = workspace.config();

	assert_eq!(config.lang, "RU");
	assert_eq!(
		config.initial_path.as_deref(),
		workspace.archive.to_str(),
		"путь к архиву 1.4.0"
	);
	assert!(!config.check_updates);
	assert!(config.use_mods);
	assert!(config.advanced_mode);
	assert!(config.open_whats_new, "«Что нового» всегда включается");

	let jsons = workspace.data.join("jsons");
	let favorites: Vec<String> = read_json(&jsons.join("favorites.json"));

	assert_eq!(favorites, ["ank_mk38", "voron_ae"]);

	let edited: Vec<sxmle_app::lists::EditedFile> = read_json(&jsons.join("edited.json"));

	assert_eq!(edited.len(), 2);
	assert!(edited[1].is_trailer);

	let mods: Vec<sxmle_app::mods::ModEntry> = read_json(&jsons.join("mods.json"));

	assert_eq!(mods.len(), 1);
	assert_eq!(mods[0].name, "MyMod");
	assert_eq!(mods[0].size, 0.0, "size переносится нулём");

	let backups = workspace.data.join("backups");

	assert_eq!(fs::read(backups.join("initial.pak")).unwrap(), b"initial");
	assert_eq!(
		fs::read(backups.join("initial_2026-01-01_10-00-00.pak")).unwrap(),
		b"dated"
	);
	assert!(
		backups
			.join("previous_initial/[media]/classes/trucks/ank_mk38.xml")
			.is_file(),
		"previous_initial скопирован целиком"
	);
}

#[test]
fn импорт_в_непустой_каталог_не_перезаписывает() {
	let workspace = Workspace::new("busy");
	let jsons = workspace.data.join("jsons");
	let current = Config {
		lang: "EN".to_owned(),
		initial_path: Some("D:\\Custom\\initial.pak".to_owned()),
		..Config::default()
	};
	write(&jsons.join("favorites.json"), br#"["existing"]"#);
	write(&jsons.join("edited.json"), br#"[{"name": "existing"}]"#);
	write(
		&jsons.join("mods.json"),
		br#"[{"fileName": "existing.pak", "name": "existing", "path": "D:/existing.pak", "size": 7}]"#,
	);
	write(
		&jsons.join("config.json"),
		&serde_json::to_vec_pretty(&current).unwrap(),
	);
	write(&workspace.data.join("backups").join("initial.pak"), b"old");
	fs::create_dir_all(workspace.data.join("backups/previous_initial")).unwrap();

	let report = import(&workspace);

	assert!(!report.config, "настроенная 2.0.0 не меняет настройки");
	assert_eq!(workspace.config(), current);
	assert_eq!(report.backups, ["initial_2026-01-01_10-00-00.pak"]);
	assert!(report.skipped.contains(&"initial.pak".to_owned()));
	assert!(report.skipped.contains(&"previous_initial".to_owned()));

	let favorites: Vec<String> = read_json(&jsons.join("favorites.json"));

	assert_eq!(favorites, ["existing", "ank_mk38", "voron_ae"]);
	assert_eq!(
		fs::read(workspace.data.join("backups/initial.pak")).unwrap(),
		b"old"
	);

	let edited: Vec<sxmle_app::lists::EditedFile> = read_json(&jsons.join("edited.json"));

	assert_eq!(edited.len(), 3);
	assert_eq!(
		edited[0].name, "existing",
		"существующая запись не переставлена"
	);

	let mods: Vec<sxmle_app::mods::ModEntry> = read_json(&jsons.join("mods.json"));

	assert_eq!(mods.len(), 2);
	assert_eq!(mods[0].name, "existing");
	assert_eq!(mods[0].size, 7.0);
}

#[test]
fn повторный_импорт_без_дублей() {
	let workspace = Workspace::new("repeat");

	import(&workspace);

	let second = import(&workspace);

	assert_eq!(second.favorites, 0);
	assert_eq!(second.edited, 0);
	assert_eq!(second.mods, 0);
	assert!(second.backups.is_empty());
	assert!(!second.previous_initial);
	assert!(!second.config, "настройки уже применены");
	assert!(second.errors.is_empty());

	let jsons = workspace.data.join("jsons");
	let favorites: Vec<String> = read_json(&jsons.join("favorites.json"));
	let edited: Vec<sxmle_app::lists::EditedFile> = read_json(&jsons.join("edited.json"));
	let mods: Vec<sxmle_app::mods::ModEntry> = read_json(&jsons.join("mods.json"));

	assert_eq!(favorites.len(), 2);
	assert_eq!(edited.len(), 2);
	assert_eq!(mods.len(), 1);
	assert_eq!(
		fs::read_dir(workspace.data.join("backups"))
			.unwrap()
			.flatten()
			.filter(|entry| entry.path().is_file())
			.count(),
		2,
		"бэкапы не размножились"
	);
}

#[test]
fn previous_initial_виден_восстановлению() {
	let workspace = Workspace::new("recovery");
	let data = legacy::read(&workspace.source).expect("данные 1.4.0");

	let import = import(&workspace);

	assert!(import.previous_initial);
	assert_eq!(data.edited.len(), 2);

	// Новая распаковка игры отличается от старой: восстановление видит кандидата.
	write(
		&workspace
			.data
			.join("mainTemp/[media]/classes/trucks/ank_mk38.xml"),
		b"<Truck><TruckData FuelCapacity=\"110\"/></Truck>",
	);

	let library = workspace.library();
	let changes = RecoveryChanges {
		edited: library.edited(),
		documents: library.documents(),
	};
	let candidates = recovery::candidates(
		&changes,
		&workspace.data.join("backups/previous_initial"),
		&workspace.data.join("mainTemp"),
	);

	assert_eq!(
		candidates.files.len(),
		1,
		"previous_initial виден восстановлению"
	);
	assert_eq!(candidates.files[0].name, "ank_mk38");
	assert_eq!(candidates.files[0].state, RecoveryCandidateState::Ready);
}

#[test]
fn отсутствующий_архив_оставляет_конфигурацию_без_initial_path() {
	let workspace = Workspace::new("missing");

	fs::remove_file(&workspace.archive).unwrap();

	let report = import(&workspace);

	assert_eq!(report.initial_path, None);
	assert_eq!(workspace.config().initial_path, None);
	assert_eq!(report.errors, Vec::<String>::new());
}

#[test]
fn битый_config_json_не_прерывает_импорт() {
	let workspace = Workspace::new("broken-config");

	write(&workspace.source.join("jsons/config.json"), b"{");

	let report = import(&workspace);

	assert!(
		report
			.errors
			.iter()
			.any(|error| error.contains("config.json")),
		"ошибка конфигурации в отчёте: {:?}",
		report.errors
	);
	assert_eq!(report.favorites, 2, "списки прочитаны");
	assert_eq!(report.edited, 2);
	assert_eq!(report.mods, 1);
	assert_eq!(
		report.initial_path, None,
		"битая конфигурация не задаёт путь"
	);
	assert_eq!(workspace.config().lang, Config::default().lang);
}

#[test]
fn импорт_из_каталога_данных_2_0_0_отвергается() {
	let workspace = Workspace::new("self");
	let data_root = workspace.root.join("data");

	fs::create_dir_all(data_root.join("jsons")).unwrap();

	// Проверка команды: каталог данных 2.0.0 внутри установки 1.4.0 или равен ей.
	assert!(
		legacy::is_own_data(&workspace.root, &data_root),
		"данные 2.0.0 внутри установки 1.4.0 — импорт в себя"
	);
	assert!(legacy::is_own_data(&data_root, &data_root), "совпадение");
	assert!(
		!legacy::is_own_data(&workspace.source, &data_root),
		"каталог приложения не содержит данные 2.0.0"
	);
}
