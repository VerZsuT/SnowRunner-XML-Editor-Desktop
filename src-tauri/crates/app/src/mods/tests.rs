//! Тесты модуля `mods`: список модов и распаковка.

use super::*;

/// Уникальный каталог теста.
fn work_dir() -> PathBuf {
	crate::test_support::temp_dir("mods")
}

/// Запись мода.
fn entry(name: &str, path: &str) -> ModEntry {
	ModEntry {
		file_name: format!("{name}.pak"),
		name: name.to_owned(),
		title: None,
		path: path.to_owned(),
		size: 1.0,
		crc32: None,
	}
}

#[test]
fn готовит_имя_каталога() {
	assert_eq!(sanitize_name("My Mod.pak"), "my-mod.pak");
	assert_eq!(sanitize_name("A<>B  C"), "ab--c");
	assert_eq!(sanitize_name("..a..b.."), "a.b");
	assert_eq!(sanitize_name("   "), "mod");
	assert_eq!(sanitize_name("CON"), "_con");
	assert_eq!(sanitize_name("CON.pak"), "_con.pak");
	assert_eq!(sanitize_name("LPT1.dir"), "_lpt1.dir");
	assert_eq!(sanitize_name("My:Mod*?"), "mymod");
}

#[test]
fn отклоняет_имя_мода_с_путём() {
	let dir = work_dir();
	let mut mods = Mods::load(dir.join("mods.json"));
	let mut entry = entry("mod", "D:/mods/mod.pak");

	assert!(sanitize_name("mod") == entry.name);

	entry.name = "../escape".to_owned();
	assert!(matches!(mods.store(entry), Err(ModsError::InvalidName(_))));

	let target = dir.join("modsTemp");
	let pak = dir.join("mod.pak");

	fs::write(&pak, b"pak").unwrap();
	assert!(matches!(
		unpack(&pak, &target, "../escape"),
		Err(ModsError::InvalidName(_))
	));
	assert!(!dir.join("escape").exists());

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn хранит_и_удаляет_моды() {
	let dir = work_dir();
	let path = dir.join("jsons/mods.json");
	let mut mods = Mods::load(&path);

	mods.store(entry("my_mod", "D:/mods/my_mod.pak")).unwrap();
	mods.store(entry("other", "D:/mods/other.pak")).unwrap();

	let reopened = Mods::load(&path);

	assert_eq!(reopened.entries().len(), 2);
	assert_eq!(reopened.entries()[0].name, "my_mod");

	assert!(mods.remove("my_mod").unwrap());
	assert!(!mods.remove("my_mod").unwrap());
	assert_eq!(Mods::load(&path).entries().len(), 1);
}

#[test]
fn убирает_пропавшие_файлы() {
	let dir = work_dir();
	let pak = dir.join("mod.pak");

	fs::write(&pak, b"pak").unwrap();

	let mut mods = Mods::load(dir.join("mods.json"));

	mods.store(entry("mod", &pak.to_string_lossy())).unwrap();
	mods.store(entry("missing", "D:/mods/missing.pak")).unwrap();
	mods.retain_existing().unwrap();

	assert_eq!(mods.entries().len(), 1);
	assert_eq!(mods.entries()[0].name, "mod");
}

#[test]
fn находит_pak_в_каталоге_и_подкаталогах() {
	let dir = work_dir();

	fs::create_dir_all(dir.join("nested")).unwrap();
	fs::write(dir.join("a.pak"), b"pak").unwrap();
	fs::write(dir.join("nested/b.PAK"), b"pak").unwrap();
	fs::write(dir.join("note.txt"), b"text").unwrap();

	let found = find_candidates_in(&dir);

	assert_eq!(
		found
			.iter()
			.map(|item| item.name.as_str())
			.collect::<Vec<_>>(),
		["a", "b"]
	);
	assert!(
		found
			.iter()
			.all(|item| item.path.to_ascii_lowercase().ends_with(".pak"))
	);

	let _ = fs::remove_dir_all(&dir);
}

/// Собрать `.pak` мода: пустой архив плюс записи добавлением.
fn write_mod_pak(path: &Path, files: &[(&str, &[u8])]) {
	let mut data = Vec::new();

	data.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
	data.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
	data.extend_from_slice(&0_u32.to_le_bytes());
	data.extend_from_slice(&0_u32.to_le_bytes());
	data.extend_from_slice(&[0, 0]);
	fs::write(path, data).unwrap();

	let appended = files
		.iter()
		.map(|(name, content)| ((*name).to_owned(), content.to_vec()))
		.collect();

	sxmle_storage::zip::update(
		path,
		&sxmle_storage::zip::ArchiveUpdate {
			changed: Vec::new(),
			appended,
			removed: Vec::new(),
		},
		|_, _| {},
	)
	.unwrap();
}

#[test]
fn битый_pak_не_удаляет_распакованный_мод() {
	let dir = work_dir();
	let target = dir.join("modsTemp");
	let unpacked = target.join("mod");

	fs::create_dir_all(unpacked.join("classes")).unwrap();
	fs::write(unpacked.join("classes/keep.xml"), b"keep").unwrap();

	let broken = dir.join("broken.pak");

	fs::write(&broken, b"not a zip archive").unwrap();

	assert!(matches!(
		unpack(&broken, &target, "mod"),
		Err(ModsError::Archive(_))
	));
	assert_eq!(
		fs::read(unpacked.join("classes/keep.xml")).unwrap(),
		b"keep"
	);
	assert!(!target.join(".mod.unpack").exists(), "остался staging");
	assert!(!target.join(".mod.old").exists(), "остался прежний каталог");

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn распаковка_заменяет_мод_целиком() {
	let dir = work_dir();
	let target = dir.join("modsTemp");
	let unpacked = target.join("mod");

	fs::create_dir_all(&unpacked).unwrap();
	fs::write(unpacked.join("stale.txt"), b"stale").unwrap();

	let pak = dir.join("mod.pak");

	write_mod_pak(
		&pak,
		&[
			("classes\\truck.xml", b"<Truck />"),
			("texts\\t.xml", b"<Texts />"),
		],
	);

	let size = unpack(&pak, &target, "mod").unwrap();

	assert_eq!(size, fs::metadata(&pak).unwrap().len() as f64);
	assert_eq!(
		fs::read(unpacked.join("classes/truck.xml")).unwrap(),
		b"<Truck />"
	);
	assert!(!unpacked.join("stale.txt").exists(), "старый файл остался");
	assert!(!target.join(".mod.unpack").exists(), "остался staging");
	assert!(!target.join(".mod.old").exists(), "остался прежний каталог");

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn битый_список_даёт_пустой() {
	let dir = work_dir();

	fs::write(dir.join("mods.json"), "{").unwrap();

	assert!(Mods::load(dir.join("mods.json")).entries().is_empty());
}

/// Запись мода по пути к готовому `.pak`.
fn pak_entry(pak: &Path, name: &str) -> ModEntry {
	let size = fs::metadata(pak).unwrap().len() as f64;

	ModEntry {
		file_name: format!("{name}.pak"),
		name: name.to_owned(),
		title: None,
		path: pak.to_string_lossy().into_owned(),
		size,
		crc32: None,
	}
}

#[test]
fn sync_rebuilds_only_when_crc_or_size_changes() {
	let dir = work_dir();
	let target = dir.join("modsTemp");
	let pak = dir.join("mod.pak");

	write_mod_pak(&pak, &[("classes\\truck.xml", b"AAAA")]);

	let (synced, cancelled) = sync(
		std::slice::from_ref(&pak_entry(&pak, "mod")),
		&target,
		|| false,
		|_, _, _| {},
	);

	assert!(!cancelled);
	assert_eq!(synced.len(), 1);
	assert_eq!(
		fs::read(target.join("mod/classes/truck.xml")).unwrap(),
		b"AAAA"
	);
	let crc = synced[0].crc32.expect("CRC записан при распаковке");

	// Тот же `.pak`: каталог не пересобирается, лишний файл остаётся.
	fs::write(target.join("mod/stale.txt"), b"stale").unwrap();

	let (again, cancelled) = sync(&synced, &target, || false, |_, _, _| {});

	assert!(!cancelled);
	assert_eq!(again[0].crc32, Some(crc));
	assert!(
		target.join("mod/stale.txt").exists(),
		"неизменённый мод не пересобирается"
	);

	// Другой `.pak` того же размера: проверка по размеру его не видит.
	let size_before = fs::metadata(&pak).unwrap().len();
	write_mod_pak(&pak, &[("classes\\truck.xml", b"BBBB")]);
	assert_eq!(fs::metadata(&pak).unwrap().len(), size_before);

	let (rebuilt, cancelled) = sync(&again, &target, || false, |_, _, _| {});

	assert!(!cancelled);
	assert_ne!(rebuilt[0].crc32, Some(crc), "CRC изменился");
	assert_eq!(
		fs::read(target.join("mod/classes/truck.xml")).unwrap(),
		b"BBBB"
	);
	assert!(
		!target.join("mod/stale.txt").exists(),
		"изменённый мод пересобран целиком"
	);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sync_writes_crc_for_old_entry_without_it() {
	let dir = work_dir();
	let target = dir.join("modsTemp");
	let pak = dir.join("mod.pak");

	write_mod_pak(&pak, &[("classes\\truck.xml", b"AAAA")]);

	// Старый mods.json: размер совпадает, CRC нет — нужна одна пересборка.
	assert!(!target.join("mod").is_dir());
	unpack(&pak, &target, "mod").unwrap();
	fs::write(target.join("mod/stale.txt"), b"stale").unwrap();

	let old = pak_entry(&pak, "mod");
	let (synced, cancelled) = sync(std::slice::from_ref(&old), &target, || false, |_, _, _| {});

	assert!(!cancelled);
	assert!(synced[0].crc32.is_some(), "CRC записан после пересборки");
	assert!(
		!target.join("mod/stale.txt").exists(),
		"запись без CRC пересобирается один раз"
	);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sync_cancels_between_mods() {
	let dir = work_dir();
	let target = dir.join("modsTemp");
	let first = dir.join("first.pak");
	let second = dir.join("second.pak");

	write_mod_pak(&first, &[("classes\\a.xml", b"A")]);
	write_mod_pak(&second, &[("classes\\b.xml", b"B")]);

	let entries = vec![pak_entry(&first, "first"), pak_entry(&second, "second")];
	let mut calls = 0usize;
	let mut progress = Vec::new();
	let (synced, cancelled) = sync(
		&entries,
		&target,
		|| {
			calls += 1;

			calls > 1
		},
		|done, total, name| progress.push((done, total, name.to_owned())),
	);

	assert!(cancelled, "отмена должна вернуть true");
	assert_eq!(synced.len(), 2, "список модов сохраняется целиком");
	assert!(target.join("first/classes/a.xml").is_file());
	assert!(
		!target.join("second").exists(),
		"мод после отмены не распаковывается"
	);
	assert_eq!(
		progress,
		vec![(1, 2, "first".to_owned())],
		"прогресс содержит имя мода"
	);

	let _ = fs::remove_dir_all(&dir);
}

/// Каталог `ui/textures` распакованного мода.
fn preview_textures(root: &Path, name: &str) -> PathBuf {
	root.join(name).join("ui").join("textures")
}

#[test]
fn читает_png_превью_мода() {
	let dir = work_dir();
	let root = dir.join("modsTemp");
	let textures = preview_textures(&root, "my_mod");
	let bytes = b"\x89PNG\r\n\x1a\nimage".to_vec();

	fs::create_dir_all(&textures).unwrap();
	fs::write(textures.join("ShopImgModScout.png"), &bytes).unwrap();

	assert_eq!(
		preview(&root, "my_mod", "ShopImgModScout").unwrap(),
		Some(bytes.clone())
	);
	assert_eq!(
		preview(&root, "my_mod", "shopimgmodscout").unwrap(),
		Some(bytes.clone()),
		"регистр имени не важен"
	);
	assert_eq!(
		preview(&root, "my_mod", "ShopImgModScout.png").unwrap(),
		Some(bytes.clone()),
		"расширение в значении XML отбрасывается"
	);
	assert_eq!(
		preview(&root, "my_mod", "ShopImgModScout.PNG").unwrap(),
		Some(bytes),
		"расширение в другом регистре"
	);
	assert_eq!(preview(&root, "other", "ShopImgModScout").unwrap(), None);
	assert_eq!(preview(&root, "my_mod", "missing").unwrap(), None);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn отклоняет_опасные_имена_превью() {
	let dir = work_dir();
	let root = dir.join("modsTemp");
	let textures = preview_textures(&root, "my_mod");

	fs::create_dir_all(&textures).unwrap();
	fs::write(textures.join("image.png"), b"png").unwrap();

	for texture in [
		"",
		".",
		"..",
		"../secret",
		"C:secret",
		"a/b",
		"a\\b",
		"foo\0bar",
	] {
		assert_eq!(
			preview(&root, "my_mod", texture).unwrap(),
			None,
			"имя {texture:?} не должно читаться"
		);
	}

	assert_eq!(
		preview(&root, "../escape", "image").unwrap(),
		None,
		"имя мода с путём не читается"
	);
	assert_eq!(
		preview(&root, "", "image").unwrap(),
		None,
		"пустое имя мода не читается"
	);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn превью_только_png() {
	let dir = work_dir();
	let root = dir.join("modsTemp");
	let textures = preview_textures(&root, "my_mod");

	fs::create_dir_all(&textures).unwrap();
	fs::write(textures.join("image.dds"), b"dds").unwrap();
	fs::write(textures.join("image.tga"), b"tga").unwrap();

	assert_eq!(preview(&root, "my_mod", "image").unwrap(), None);
	assert_eq!(preview(&root, "my_mod", "image.dds").unwrap(), None);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn слишком_большое_превью_не_читается() {
	let dir = work_dir();
	let root = dir.join("modsTemp");
	let textures = preview_textures(&root, "my_mod");

	fs::create_dir_all(&textures).unwrap();
	fs::write(
		textures.join("big.png"),
		vec![0_u8; MAX_PREVIEW_BYTES as usize + 1],
	)
	.unwrap();

	assert_eq!(preview(&root, "my_mod", "big").unwrap(), None);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn читает_название_из_modio_json() {
	let dir = work_dir();
	let pak = dir.join("1765360/pc.pak");

	fs::create_dir_all(pak.parent().unwrap()).unwrap();
	fs::write(&pak, b"pak").unwrap();

	assert_eq!(read_title(&pak), None, "без modio.json названия нет");

	fs::write(
		pak.parent().unwrap().join("modio.json"),
		br#"{"id":1765360,"name":"  KAMAZ 65201  "}"#,
	)
	.unwrap();
	assert_eq!(read_title(&pak).as_deref(), Some("KAMAZ 65201"));

	// Пустое `name` заменяется слагом `name_id`.
	fs::write(
		pak.parent().unwrap().join("modio.json"),
		br#"{"id":1765360,"name":"","name_id":"kamaz65115"}"#,
	)
	.unwrap();
	assert_eq!(read_title(&pak).as_deref(), Some("kamaz65115"));

	fs::write(pak.parent().unwrap().join("modio.json"), b"{").unwrap();
	assert_eq!(read_title(&pak), None, "битый JSON не ломает список");

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn имя_каталога_мода_уникально_для_pc_pak() {
	let dir = work_dir();
	let first = dir.join(".modio/mods/1765360/pc.pak");
	let second = dir.join(".modio/mods/176593/pc.pak");

	fs::create_dir_all(first.parent().unwrap()).unwrap();
	fs::create_dir_all(second.parent().unwrap()).unwrap();
	fs::write(&first, b"pak").unwrap();
	fs::write(&second, b"pak").unwrap();

	assert_eq!(
		entry_name(&first, Some("KAMAZ 65201"), &[], &[]),
		"kamaz-65201"
	);

	let existing = vec![entry("kamaz-65201", &first.to_string_lossy())];

	assert_eq!(
		entry_name(&first, Some("KAMAZ 65201"), &existing, &[]),
		"kamaz-65201",
		"повторное добавление того же файла сохраняет имя"
	);
	assert_eq!(
		entry_name(&second, Some("KAMAZ 65201"), &existing, &[]),
		"kamaz-65201-2",
		"занятое название получает суффикс"
	);
	assert_eq!(
		entry_name(&first, None, &[], &[]),
		"1765360",
		"pc.pak из каталога mod.io получает номер"
	);
	assert_eq!(entry_name(&second, None, &[], &[]), "176593");
}

#[test]
fn имя_каталога_без_номера_мода_остаётся_именем_файла() {
	let dir = work_dir();
	let pak = dir.join("downloads/pc.pak");

	fs::create_dir_all(pak.parent().unwrap()).unwrap();
	fs::write(&pak, b"pak").unwrap();

	assert_eq!(
		entry_name(&pak, None, &[], &[]),
		"pc",
		"вне .modio номер каталога не используется"
	);

	let existing = vec![entry("pc", &pak.to_string_lossy())];
	let another = dir.join("other/pc.pak");

	fs::create_dir_all(another.parent().unwrap()).unwrap();
	fs::write(&another, b"pak").unwrap();
	assert_eq!(entry_name(&another, None, &existing, &[]), "pc-2");
}

#[test]
fn идентификатор_мода_берётся_только_из_modio() {
	let dir = work_dir();
	let outside = dir.join("12345/pc.pak");
	let inside = dir.join(".modio/mods/3280471/pc.pak");

	assert_eq!(
		entry("mod", &outside.to_string_lossy()).resource_id(),
		None,
		"числовой каталог вне .modio не идентификатор"
	);
	assert_eq!(
		entry("mod", &inside.to_string_lossy()).resource_id(),
		Some("3280471")
	);

	// Регистр каталогов mod.io не важен: Windows его не различает.
	let upper = dir.join(".MODIO/MODS/1765360/pc.pak");

	assert_eq!(
		entry("mod", &upper.to_string_lossy()).resource_id(),
		Some("1765360")
	);
}

#[test]
fn занятый_каталог_без_записи_даёт_суффикс() {
	let dir = work_dir();
	let pak = dir.join(".modio/mods/1765360/pc.pak");

	fs::create_dir_all(pak.parent().unwrap()).unwrap();
	fs::write(&pak, b"pak").unwrap();

	let dirs = vec!["kamaz-65201".to_owned()];

	assert_eq!(
		entry_name(&pak, Some("KAMAZ 65201"), &[], &dirs),
		"kamaz-65201-2",
		"каталог без записи в mods.json не перезаписывается"
	);
	assert_eq!(
		entry_name(&pak, Some("KAMAZ 65201"), &[], &["KAMAZ-65201".to_owned()]),
		"kamaz-65201-2",
		"регистр имени каталога не важен"
	);
}

#[test]
fn имена_каталогов_сортируются() {
	let dir = work_dir();

	assert!(
		dir_names(&dir.join("missing")).is_empty(),
		"нет каталога — пусто"
	);

	fs::create_dir_all(dir.join("modsTemp/b")).unwrap();
	fs::create_dir_all(dir.join("modsTemp/a")).unwrap();
	fs::write(dir.join("modsTemp/file.txt"), b"text").unwrap();

	assert_eq!(
		dir_names(&dir.join("modsTemp")),
		vec!["a".to_owned(), "b".to_owned()]
	);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn кандидаты_сортируются_по_названию_мода() {
	let dir = work_dir();
	let first = dir.join("100/pc.pak");
	let second = dir.join("200/pc.pak");
	let plain = dir.join("300/truck.pak");

	for pak in [&first, &second, &plain] {
		fs::create_dir_all(pak.parent().unwrap()).unwrap();
		fs::write(pak, b"pak").unwrap();
	}

	fs::write(
		first.parent().unwrap().join("modio.json"),
		br#"{"name":"Zeta"}"#,
	)
	.unwrap();
	fs::write(
		second.parent().unwrap().join("modio.json"),
		br#"{"name":"Alpha"}"#,
	)
	.unwrap();

	let found = find_candidates_in(&dir);

	assert_eq!(
		found
			.iter()
			.map(|item| item.title.as_deref().unwrap_or(&item.name))
			.collect::<Vec<_>>(),
		["Alpha", "truck", "Zeta"],
		"порядок по названию, а не по одинаковому pc.pak"
	);
	assert_eq!(found[0].title.as_deref(), Some("Alpha"));

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn загрузка_читает_название_старой_записи() {
	let dir = work_dir();
	let pak = dir.join("1765360/pc.pak");
	let jsons = dir.join("jsons/mods.json");

	fs::create_dir_all(pak.parent().unwrap()).unwrap();
	fs::write(&pak, b"pak").unwrap();
	fs::write(
		pak.parent().unwrap().join("modio.json"),
		br#"{"name":"KAMAZ 65201"}"#,
	)
	.unwrap();
	fs::create_dir_all(jsons.parent().unwrap()).unwrap();
	fs::write(
		&jsons,
		serde_json::to_vec(&vec![entry("pc", &pak.to_string_lossy())]).unwrap(),
	)
	.unwrap();

	let mods = Mods::load(&jsons);

	assert_eq!(
		mods.entries()[0].title.as_deref(),
		Some("KAMAZ 65201"),
		"подпись доступна до синхронизации"
	);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sync_добавляет_название_моду() {
	let dir = work_dir();
	let target = dir.join("modsTemp");
	let pak = dir.join("1765360/pc.pak");

	fs::create_dir_all(pak.parent().unwrap()).unwrap();
	fs::write(
		pak.parent().unwrap().join("modio.json"),
		br#"{"name":"KAMAZ 65201"}"#,
	)
	.unwrap();
	write_mod_pak(&pak, &[("classes\\truck.xml", b"<Truck />")]);

	let old = pak_entry(&pak, "1765360");
	let (synced, cancelled) = sync(std::slice::from_ref(&old), &target, || false, |_, _, _| {});

	assert!(!cancelled);
	assert_eq!(synced[0].title.as_deref(), Some("KAMAZ 65201"));

	let _ = fs::remove_dir_all(&dir);
}
