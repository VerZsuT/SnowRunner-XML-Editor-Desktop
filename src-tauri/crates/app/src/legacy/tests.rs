//! Тесты модуля `legacy`: чтение списков, probe/scan, конфигурация, копирование.

use super::*;

use crate::lists::Library;
use crate::mods::Mods;

/// Уникальный каталог теста.
fn work_dir() -> PathBuf {
	crate::test_support::temp_dir("legacy")
}

/// Записывает файл, создавая родительские каталоги.
fn write(path: &Path, content: &[u8]) {
	fs::create_dir_all(path.parent().unwrap()).unwrap();
	fs::write(path, content).unwrap();
}

/// Конфигурация 1.4.0 в каталоге `jsons`.
fn write_config(jsons: &Path, initial_path: Option<&Path>) {
	let config = serde_json::json!({
		"version": "1.4.0",
		"buildType": "prod",
		"lang": "RU",
		"initialPath": initial_path.map(|path| path.to_string_lossy().into_owned()),
		"checkUpdates": false,
		"useMods": true,
		"openWhatsNew": false,
		"advancedMode": true,
		"optimizeUnpack": true
	});
	let bytes = serde_json::to_vec_pretty(&config).unwrap();

	write(&jsons.join("config.json"), &bytes);
}

/// Избранное 1.4.0 в обёртке.
const FAVORITES: &str = r#"{ "version": "1.0", "data": ["ank_mk38", "voron_ae"] }"#;

/// Изменённые 1.4.0 в обёртке; у второй записи нет `dlc` и `mod`.
const EDITED: &str = r#"{
	"version": "1.0",
	"data": [
		{ "name": "ank_mk38", "isTrailer": false, "dlc": null, "mod": null },
		{ "name": "trailer_flatbed", "isTrailer": true }
	]
}"#;

/// Моды 1.4.0 в обёртке.
const MODS: &str = r#"{
	"version": "1.0",
	"data": [
		{ "fileName": "MyMod.pak", "name": "MyMod", "path": "D:\\Games\\SnowRunner\\MyMod.pak" }
	]
}"#;

/// Данные 1.4.0 в `resources/app`; возвращает каталог приложения.
fn legacy_dir(root: &Path) -> PathBuf {
	let app = root.join("resources").join("app");
	let jsons = app.join("jsons");
	let archive = root.join("game").join("initial.pak");

	write(&archive, b"archive");
	write_config(&jsons, Some(&archive));
	write(&jsons.join("favorites.json"), FAVORITES.as_bytes());
	write(&jsons.join("edited.json"), EDITED.as_bytes());
	write(&jsons.join("mods.json"), MODS.as_bytes());
	write(&app.join("backups").join("initial.pak"), b"initial");
	write(
		&app.join("backups").join("initial_2026-01-01_10-00-00.pak"),
		b"dated",
	);
	write(
		&app.join("backups/previous_initial/[media]/classes/trucks/ank_mk38.xml"),
		b"<Truck/>",
	);
	write(&root.join("unins000.exe"), b"uninstaller");

	app
}

/// Данные 1.4.0 в `resources/app/.vite/build` (установленная 1.4.0);
/// возвращает каталог данных.
fn legacy_vite_dir(root: &Path) -> PathBuf {
	let build = root
		.join("resources")
		.join("app")
		.join(".vite")
		.join("build");
	let jsons = build.join("jsons");
	let archive = root.join("game").join("initial.pak");

	write(&archive, b"archive");
	write_config(&jsons, Some(&archive));
	write(&jsons.join("favorites.json"), FAVORITES.as_bytes());
	write(&jsons.join("edited.json"), EDITED.as_bytes());
	write(&jsons.join("mods.json"), MODS.as_bytes());
	write(&build.join("backups").join("initial.pak"), b"initial");
	write(
		&build.join("backups/previous_initial/[media]/classes/trucks/ank_mk38.xml"),
		b"<Truck/>",
	);
	write(
		&build.join("mainTemp/[media]/classes/trucks/ank_mk38.xml"),
		b"<Truck/>",
	);
	write(&root.join("unins000.exe"), b"uninstaller");

	build
}

#[test]
fn читает_список_в_обёртке() {
	let dir = work_dir();
	let app = legacy_dir(&dir);
	let data = read(&app).expect("данные 1.4.0");

	assert_eq!(data.favorites, ["ank_mk38", "voron_ae"]);
	assert_eq!(data.edited.len(), 2);
	assert_eq!(data.edited[0].name, "ank_mk38");
	assert!(data.edited[1].is_trailer);
	assert_eq!(data.mods.len(), 1);
	assert_eq!(data.mods[0].name, "MyMod");
	assert_eq!(data.mods[0].size, 0.0);
	assert!(data.errors.is_empty());
	assert_eq!(data.backups.len(), 2);
	assert!(data.previous_initial.is_some());
}

#[test]
fn читает_голый_массив() {
	let dir = work_dir();
	let app = legacy_dir(&dir);

	write(&app.join("jsons/favorites.json"), br#"["a", "b"]"#);
	write(&app.join("jsons/edited.json"), br#"[{"name": "x"}]"#);

	let data = read(&app).expect("данные 1.4.0");

	assert_eq!(data.favorites, ["a", "b"]);
	assert_eq!(data.edited.len(), 1);
	assert_eq!(data.edited[0].name, "x");
}

#[test]
fn битый_json_не_отменяет_остальные() {
	let dir = work_dir();
	let app = legacy_dir(&dir);

	write(&app.join("jsons/favorites.json"), b"{");

	let data = read(&app).expect("импорт продолжается");

	assert_eq!(data.errors.len(), 1);
	assert!(data.errors[0].contains("favorites.json"));
	assert!(data.favorites.is_empty());
	assert_eq!(data.edited.len(), 2);
}

#[test]
fn нет_файла_списка_это_пустой_список() {
	let dir = work_dir();
	let app = legacy_dir(&dir);

	for name in ["favorites.json", "edited.json", "mods.json"] {
		fs::remove_file(app.join("jsons").join(name)).unwrap();
	}

	let data = read(&app).expect("данные 1.4.0");

	assert!(data.favorites.is_empty());
	assert!(data.edited.is_empty());
	assert!(data.mods.is_empty());
	assert!(data.errors.is_empty());
}

#[test]
fn слияние_избранного_без_дублей() {
	let dir = work_dir();
	let mut library = Library::load(
		dir.join("favorites.json"),
		dir.join("edited.json"),
		dir.join("edited-documents.json"),
	);

	library.toggle_favorite("ank_mk38").unwrap();

	let report = library
		.merge_legacy(&["ank_mk38".to_owned(), "voron_ae".to_owned()], &[])
		.expect("слияние");

	assert_eq!(report.favorites, 1);
	assert_eq!(report.edited, 0);
	assert_eq!(library.favorites(), ["ank_mk38", "voron_ae"]);
	assert_eq!(
		Library::load(
			dir.join("favorites.json"),
			dir.join("edited.json"),
			dir.join("edited-documents.json"),
		)
		.favorites(),
		["ank_mk38", "voron_ae"]
	);
}

#[test]
fn слияние_изменённых_по_имени() {
	let dir = work_dir();
	let mut library = Library::load(
		dir.join("favorites.json"),
		dir.join("edited.json"),
		dir.join("edited-documents.json"),
	);
	let existing = EditedFile {
		name: "ank_mk38".to_owned(),
		is_trailer: false,
		dlc: Some("dlc_1".to_owned()),
		mod_name: None,
	};

	library.mark_edited(existing.clone()).unwrap();

	let same_name = EditedFile {
		name: "ank_mk38".to_owned(),
		is_trailer: true,
		dlc: Some("dlc_2".to_owned()),
		mod_name: None,
	};
	let added = EditedFile {
		name: "voron_ae".to_owned(),
		is_trailer: false,
		dlc: None,
		mod_name: None,
	};
	let report = library
		.merge_legacy(&[], &[same_name, added.clone()])
		.expect("слияние");

	assert_eq!(report.edited, 1);
	assert_eq!(library.edited(), [existing, added]);
}

#[test]
fn слияние_модов_не_меняет_существующие() {
	let dir = work_dir();
	let mut mods = Mods::load(dir.join("mods.json"));

	mods.store(ModEntry {
		file_name: "a.pak".to_owned(),
		name: "a".to_owned(),
		title: None,
		path: "D:/a.pak".to_owned(),
		size: 5.0,
		crc32: None,
	})
	.unwrap();

	let (added, skipped) = mods
		.merge(vec![
			ModEntry {
				file_name: "a.pak".to_owned(),
				name: "a".to_owned(),
				title: None,
				path: "D:/other/a.pak".to_owned(),
				size: 1.0,
				crc32: None,
			},
			ModEntry {
				file_name: "b.pak".to_owned(),
				name: "b".to_owned(),
				title: None,
				path: "D:/b.pak".to_owned(),
				size: 0.0,
				crc32: None,
			},
		])
		.expect("слияние");

	assert_eq!(added, 1);
	assert!(skipped.is_empty());
	assert_eq!(mods.entries().len(), 2);
	assert_eq!(mods.entries()[0].path, "D:/a.pak");
	assert_eq!(mods.entries()[0].size, 5.0);
}

#[test]
fn невалидное_имя_мода_в_skipped() {
	let dir = work_dir();
	let mut mods = Mods::load(dir.join("mods.json"));

	let (added, skipped) = mods
		.merge(vec![
			ModEntry {
				file_name: "escape.pak".to_owned(),
				name: "../escape".to_owned(),
				title: None,
				path: "D:/escape.pak".to_owned(),
				size: 0.0,
				crc32: None,
			},
			ModEntry {
				file_name: "good.pak".to_owned(),
				name: "good".to_owned(),
				title: None,
				path: "D:/good.pak".to_owned(),
				size: 0.0,
				crc32: None,
			},
		])
		.expect("слияние");

	assert_eq!(added, 1);
	assert_eq!(skipped, ["../escape"]);
	assert!(mods.entries().iter().all(|entry| entry.name != "../escape"));
}

#[test]
fn настройки_не_перезаписываются_если_архив_задан() {
	let current = Config {
		lang: "EN".to_owned(),
		initial_path: Some("D:\\Games\\SnowRunner\\initial.pak".to_owned()),
		..Config::default()
	};

	let legacy = LegacyConfig {
		lang: Some("RU".to_owned()),
		initial_path: Some("D:\\Old\\initial.pak".to_owned()),
		check_updates: Some(false),
		use_mods: Some(false),
		advanced_mode: Some(true),
	};

	assert_eq!(apply_config(&current, &legacy, true), current);
}

#[test]
fn open_whats_new_включается() {
	let current = Config {
		open_whats_new: false,
		..Config::default()
	};
	let next = apply_config(&current, &LegacyConfig::default(), false);

	assert!(next.open_whats_new);
}

#[test]
fn несуществующий_архив_не_подставляется() {
	let current = Config::default();
	let legacy = LegacyConfig {
		initial_path: Some("D:\\Missing\\initial.pak".to_owned()),
		..LegacyConfig::default()
	};

	assert_eq!(apply_config(&current, &legacy, false).initial_path, None);
}

#[test]
fn язык_1_4_0_приводится_к_верхнему_регистру() {
	let current = Config::default();
	let legacy = LegacyConfig {
		lang: Some(" ru ".to_owned()),
		..LegacyConfig::default()
	};

	assert_eq!(apply_config(&current, &legacy, false).lang, "RU");
}

#[test]
fn неизвестный_язык_игнорируется() {
	let current = Config {
		lang: "DE".to_owned(),
		..Config::default()
	};
	let legacy = LegacyConfig {
		lang: Some("FR".to_owned()),
		..LegacyConfig::default()
	};

	assert_eq!(apply_config(&current, &legacy, false).lang, "DE");
}

#[test]
fn probe_принимает_корень_установки() {
	let dir = work_dir();
	let app = legacy_dir(&dir);
	let candidate = probe(&dir).expect("корень установки");

	assert_eq!(candidate.path, fs::canonicalize(&app).unwrap());
	assert_eq!(candidate.install_root, fs::canonicalize(&dir).unwrap());
	assert_eq!(candidate.kind, LegacyKind::Manual);
	assert_eq!(candidate.lang.as_deref(), Some("RU"));
	assert!(candidate.initial_path_exists);
	assert_eq!(candidate.favorites, 2);
	assert_eq!(candidate.edited, 2);
	assert_eq!(candidate.mods, 1);
	assert!(candidate.backup_initial);
	assert_eq!(candidate.backup_dated, 1);
	assert!(candidate.previous_initial);
}

#[test]
fn probe_принимает_resources_app() {
	let dir = work_dir();
	let app = legacy_dir(&dir);
	let candidate = probe(&app).expect("каталог приложения");

	assert_eq!(candidate.path, fs::canonicalize(&app).unwrap());
	assert_eq!(candidate.install_root, fs::canonicalize(&dir).unwrap());
}

#[test]
fn probe_принимает_каталог_приложения() {
	let dir = work_dir();
	let flat = dir.join("portable");

	write_config(&flat.join("jsons"), None);

	let candidate = probe(&flat).expect("данные прямо в каталоге");

	assert_eq!(candidate.path, fs::canonicalize(&flat).unwrap());
	assert_eq!(candidate.install_root, fs::canonicalize(&flat).unwrap());
	assert_eq!(candidate.kind, LegacyKind::Manual);
}

#[test]
fn probe_принимает_сборку_vite() {
	let dir = work_dir();
	let build = legacy_vite_dir(&dir);
	let candidate = probe(&dir).expect("установленная 1.4.0");

	assert_eq!(candidate.path, fs::canonicalize(&build).unwrap());
	assert_eq!(candidate.install_root, fs::canonicalize(&dir).unwrap());
	assert_eq!(candidate.lang.as_deref(), Some("RU"));
	assert!(candidate.initial_path_exists);
	assert_eq!(candidate.favorites, 2);
	assert_eq!(candidate.edited, 2);
	assert_eq!(candidate.mods, 1);
	assert!(candidate.backup_initial);
	assert!(candidate.previous_initial);
}

#[test]
fn probe_принимает_resources_app_сборки_vite() {
	let dir = work_dir();
	let build = legacy_vite_dir(&dir);
	let app = dir.join("resources").join("app");
	let candidate = probe(&app).expect("resources\\app");

	assert_eq!(candidate.path, fs::canonicalize(&build).unwrap());
	assert_eq!(candidate.install_root, fs::canonicalize(&dir).unwrap());
}

#[test]
fn probe_принимает_каталог_сборки_vite() {
	let dir = work_dir();
	let build = legacy_vite_dir(&dir);
	let candidate = probe(&build).expect(".vite\\build");

	assert_eq!(candidate.path, fs::canonicalize(&build).unwrap());
	assert_eq!(candidate.install_root, fs::canonicalize(&dir).unwrap());
}

#[test]
fn probe_принимает_каталог_jsons_сборки_vite() {
	let dir = work_dir();
	let build = legacy_vite_dir(&dir);
	let candidate = probe(&build.join("jsons")).expect("jsons");

	assert_eq!(candidate.path, fs::canonicalize(&build).unwrap());
	assert_eq!(candidate.install_root, fs::canonicalize(&dir).unwrap());
}

#[test]
fn читает_данные_сборки_vite() {
	let dir = work_dir();
	let build = legacy_vite_dir(&dir);
	let data = read(&build).expect("данные 1.4.0");

	assert_eq!(data.favorites, ["ank_mk38", "voron_ae"]);
	assert_eq!(data.edited.len(), 2);
	assert_eq!(data.mods.len(), 1);
	assert!(data.errors.is_empty());
	assert!(data.previous_initial.is_some());
}

#[test]
fn scan_находит_установленную_сборку_vite() {
	let dir = work_dir();
	let build = legacy_vite_dir(&dir);
	let roots = [ScanRoot {
		path: dir.clone(),
		kind: LegacyKind::Installed,
		nested: true,
	}];

	let candidates = scan(&roots);

	assert_eq!(candidates.len(), 1);
	assert_eq!(candidates[0].path, fs::canonicalize(&build).unwrap());
	assert_eq!(candidates[0].install_root, fs::canonicalize(&dir).unwrap());
}

#[test]
fn probe_отвергает_посторонний_каталог() {
	let dir = work_dir();
	let other = dir.join("other");

	write(&other.join("readme.txt"), b"not legacy");

	assert!(probe(&other).is_none());
	assert!(probe(&dir).is_none());
}

#[test]
fn scan_дедуплицирует_один_каталог() {
	let dir = work_dir();
	let app = legacy_dir(&dir);
	let roots = [
		ScanRoot {
			path: dir.clone(),
			kind: LegacyKind::Installed,
			nested: false,
		},
		ScanRoot {
			path: app.clone(),
			kind: LegacyKind::Portable,
			nested: false,
		},
	];

	let candidates = scan(&roots);

	assert_eq!(candidates.len(), 1);
	assert_eq!(candidates[0].kind, LegacyKind::Installed);
	assert_eq!(candidates[0].path, fs::canonicalize(&app).unwrap());
}

#[test]
fn copy_backup_не_перезаписывает() {
	let dir = work_dir();
	let source = dir.join("source.pak");
	let target = dir.join("backups/initial.pak");

	write(&source, b"new");
	write(&target, b"old");

	assert!(!copy_backup(&source, &target).expect("копия не нужна"));
	assert_eq!(fs::read(&target).unwrap(), b"old");
	assert!(!dir.join("backups/initial.pak.part").exists());
}

#[test]
fn copy_backup_чистит_part_при_ошибке() {
	let dir = work_dir();
	let source = dir.join("source");
	let target = dir.join("backups/initial.pak");

	fs::create_dir_all(&source).unwrap();
	write(&source.join("a.xml"), b"<a/>");

	assert!(copy_backup(&source, &target).is_err());
	assert!(!target.exists());
	assert!(!dir.join("backups/initial.pak.part").exists());
}

#[test]
fn копирование_каталога_отменяется_между_файлами() {
	let dir = work_dir();
	let source = dir.join("previous_initial");
	let target = dir.join("copy");

	write(&source.join("a.xml"), b"a");
	write(&source.join("b.xml"), b"b");
	write(&source.join("sub/c.xml"), b"c");

	let mut calls = 0usize;
	let mut progress = Vec::new();
	let (copied, cancelled) = copy_dir_with(
		&source,
		&target,
		|| {
			calls += 1;

			calls > 2
		},
		|done, total, path| {
			progress.push((
				done,
				total,
				path.file_name()
					.map(|name| name.to_string_lossy().into_owned()),
			))
		},
	)
	.expect("копирование");

	assert!(cancelled, "отмена должна вернуть признак");
	assert!(copied < 3, "скопировано файлов: {copied}");
	assert!(
		progress.iter().all(|(_, total, _)| *total == 3),
		"прогресс знает общее число файлов"
	);
	assert!(
		progress
			.iter()
			.any(|(done, _, name)| *done > 0 && name.is_some()),
		"прогресс приходит с именем скопированного файла"
	);
}
