//! Интеграционный тест: правка документа из неактивного мода пишется в его
//! `.pak`, а не в основной `initial.pak`.
//!
//! Трак основного архива ссылается на файл чужого мода (`wheels_mod/3280471`).
//! Граф открывает этот файл по ссылке, документ правится и сохраняется; сценарий
//! [`SaveSession::run`] обязан пересобрать только архив мода, потому что
//! `mod_name` документа — имя мода из `mods.json`.
//!
//! Тест самодостаточен: `initial.pak` не нужен, оба архива синтетические, а
//! идентификатор мода берётся из пути `.modio/mods/<id>` записи `mods.json`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sxmle_app::config::Config;
use sxmle_app::documents::DocumentKind;
use sxmle_app::game::{GameDirs, GameFiles};
use sxmle_app::graph::open_graph;
use sxmle_app::integrity::ArchiveState;
use sxmle_app::locks::ArchiveService;
use sxmle_app::paths::{DataMode, Paths};
use sxmle_app::save::{SaveGate, SaveProgress, SaveReason, SaveRequest, SaveSession};
use sxmle_app::workspace::Workspace;
use sxmle_storage::zip::ZipArchive;

/// Идентификатор мода на mod.io: имя каталога `.modio/mods/<id>`.
const MOD_ID: &str = "3280471";

/// Имя каталога распакованного мода в `modsTemp`; оно же `name` в `mods.json`.
const MOD_NAME: &str = "mrb-wheels";

/// Имя записи архива, в которую попадает сохранённый файл мода.
///
/// Мод (и игра с ним) хранит записи с прямыми слэшами, а редактор адресует файл
/// именем `classes\wheels\wheels_mod.xml`: тест проверяет, что правка заменяет
/// запись под её именем, а не дописывает дубль с обратными слэшами.
const MOD_ENTRY: &str = "classes/wheels/wheels_mod.xml";

/// Трак основного архива со ссылкой на файл неактивного мода.
const TRUCK: &str = r#"<Truck>
	<TruckData>
		<CompatibleWheels Type="wheels_mod/3280471" Scale="1.0" />
	</TruckData>
</Truck>"#;

/// Файл колёс мода — документ, который тест правит и сохраняет.
const MOD_WHEELS: &str = r#"<TruckWheels>
	<TruckTires>
		<TruckTire Name="tire_mod" />
	</TruckTires>
</TruckWheels>"#;

/// Атрибут, который тест ставит перед сохранением.
const MARKER: &str = "mod-save-marker";

/// Уникальный каталог теста: pid и имя теста в пути, повторный запуск чистит.
fn temp_dir(name: &str) -> PathBuf {
	let dir = std::env::temp_dir().join(format!("sxmle-mod-save-{}-{name}", std::process::id()));

	let _ = fs::remove_dir_all(&dir);
	fs::create_dir_all(&dir).expect("временный каталог");

	dir
}

/// Собирает `.pak` из записей: пустой архив плюс добавление записей.
///
/// Повторяет помощник тестов `mods`: EOCD без записей плюс
/// [`sxmle_storage::zip::update`], поэтому архив читается тем же zip-слоем.
fn write_pak(path: &Path, files: &[(&str, &[u8])]) {
	if let Some(parent) = path.parent() {
		fs::create_dir_all(parent).expect("каталог архива");
	}

	// Пустой архив: сигнатура EOCD, нулевые номера дисков, ноль записей,
	// нулевые размер и смещение central directory, пустой комментарий.
	let mut data = Vec::new();

	data.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
	data.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
	data.extend_from_slice(&0_u32.to_le_bytes());
	data.extend_from_slice(&0_u32.to_le_bytes());
	data.extend_from_slice(&[0, 0]);
	fs::write(path, data).expect("пустой архив");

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
	.expect("записи архива");
}

/// Поддельный захват операции сохранения: всегда свободна.
struct TestGate;

impl SaveGate for TestGate {
	type Guard = ();

	fn try_start(&self, _reason: SaveReason) -> Option<Self::Guard> {
		Some(())
	}
}

/// Порт событий сохранения: тесту сценарий важен, а события интерфейса — нет.
struct SilentProgress;

impl SaveProgress for SilentProgress {
	fn progress(&self, _reason: SaveReason, _current: usize, _total: usize) {}

	fn archive_state(&self, _state: ArchiveState) {}

	fn documents_written(&self, _paths: &[PathBuf], _bytes: &[Vec<u8>]) {}
}

#[test]
fn правка_документа_мода_сохраняется_в_pak_мода() {
	let root = temp_dir("mod-pak");
	let paths = Paths {
		root: root.clone(),
		data_root: root.clone(),
		mode: DataMode::Installed,
	};
	let dirs = GameDirs::from_paths(&paths);
	let files = GameFiles::new(dirs, None);

	// Основной архив: его байты после сохранения мода не должны измениться.
	let main_pak = root.join("initial.pak");

	write_pak(&main_pak, &[("readme.txt", b"archive")]);

	let main_before = fs::read(&main_pak).expect("основной архив до сохранения");

	// Трак основного архива и пустой каталог шаблонов для построения вида.
	let truck = files.dirs.classes.join("trucks/truck_mod.xml");

	fs::create_dir_all(truck.parent().expect("каталог траков")).expect("каталог траков");
	fs::write(&truck, TRUCK).expect("файл трака");
	fs::create_dir_all(&files.dirs.templates).expect("каталог шаблонов");

	// Распакованный мод в `modsTemp` и его `.pak` в каталоге mod.io.
	let mod_file = files
		.dirs
		.mods
		.join(MOD_NAME)
		.join("classes/wheels/wheels_mod.xml");
	let mod_pak = root.join(".modio/mods").join(MOD_ID).join("pc.pak");

	fs::create_dir_all(mod_file.parent().expect("каталог колёс")).expect("каталог колёс");
	fs::write(&mod_file, MOD_WHEELS).expect("файл мода");
	// `.pak` уже испорчен прежней записью: тот же путь есть и с обратными
	// слэшами, и игра читает запись с прямыми. Сохранение должно заменить её и
	// удалить дубль.
	write_pak(
		&mod_pak,
		&[
			(MOD_ENTRY, MOD_WHEELS.as_bytes()),
			("classes\\wheels\\wheels_mod.xml", b"stale"),
		],
	);

	// `mods.json`: идентификатор мода читается только из пути `.modio/mods/<id>`.
	let size = fs::metadata(&mod_pak).expect("размер `.pak` мода").len();
	let mod_pak_path = mod_pak.to_string_lossy().into_owned();
	let mods_json = serde_json::json!([{
		"fileName": "pc.pak",
		"name": MOD_NAME,
		"path": mod_pak_path,
		"size": size,
	}]);

	fs::create_dir_all(files.dirs.mods_json.parent().expect("каталог jsons"))
		.expect("каталог jsons");
	fs::write(
		&files.dirs.mods_json,
		serde_json::to_vec(&mods_json).expect("mods.json"),
	)
	.expect("mods.json");

	let config = Config {
		initial_path: Some(main_pak.to_string_lossy().into_owned()),
		..Config::default()
	};
	let workspace = Workspace::new(paths, config);

	// Трак открывается, граф находит документ чужого мода по ссылке `<файл>/<id>`.
	let info = {
		let mut documents = workspace.documents();
		let main = documents
			.open(&files, DocumentKind::Truck, "truck_mod")
			.expect("трак открыт");
		let graph = open_graph(&mut documents, &files, &main, true, false).expect("граф трака");

		assert!(graph.missing.is_empty(), "ссылка на мод открылась");

		graph
			.related
			.into_iter()
			.find(|related| related.mod_name.as_deref() == Some(MOD_NAME))
			.expect("документ мода в графе")
	};

	assert_eq!(info.kind, DocumentKind::Wheels);
	assert_eq!(
		info.archive_name, "classes\\wheels\\wheels_mod.xml",
		"документ адресуется именем с обратными слэшами, архив хранит запись с прямыми"
	);

	// Правка документа мода: произвольный атрибут корня файла колёс.
	let changed = workspace
		.documents()
		.edit(&info.doc_id, |document| {
			let Some(root) = document.element_mut("TruckWheels") else {
				return 0;
			};

			root.set_attr("TestAttribute", MARKER);

			1
		})
		.expect("правка документа мода");

	assert_eq!(changed, 1, "атрибут записан в реальное дерево");

	let session = SaveSession::begin(&TestGate, SaveReason::Save).expect("операция сохранения");
	let outcome = session
		.run(
			Arc::new(SilentProgress),
			&workspace,
			&ArchiveService::new(),
			SaveRequest {
				documents: vec![info.clone()],
				force_rebuild: false,
			},
		)
		.expect("сохранение документа мода");

	// Пересобран ровно архив мода и передан в итоге.
	assert_eq!(
		outcome.archives,
		vec![mod_pak.clone()],
		"пересобран архив мода"
	);
	assert_eq!(outcome.saved.len(), 1, "сохранён один документ");
	assert_eq!(outcome.saved[0].path, info.path);
	assert!(outcome.pending_saved.is_empty());
	assert!(
		workspace.documents().dirty().is_empty(),
		"несохранённых правок не осталось"
	);

	// Основной `initial.pak` не тронут: байты до и после совпадают.
	assert_eq!(
		fs::read(&main_pak).expect("основной архив после сохранения"),
		main_before,
		"основной initial.pak не изменился"
	);

	// Файл мода записан на диск с правкой и попал в `.pak` мода теми же байтами.
	let written = fs::read(&mod_file).expect("файл мода на диске");

	assert!(
		String::from_utf8_lossy(&written).contains(MARKER),
		"правка попала в распакованный файл мода"
	);

	let archive = ZipArchive::open(&mod_pak).expect("архив мода");
	assert_eq!(
		archive.entries().len(),
		1,
		"правка не должна дописывать дубль записи"
	);
	let entry = archive
		.entry(MOD_ENTRY)
		.expect("запись файла мода в архиве");
	let archived = archive.read(entry).expect("байты записи архива мода");

	assert_eq!(archived, written, "в `.pak` мода записаны байты файла");
	assert!(
		String::from_utf8_lossy(&archived).contains(MARKER),
		"правка есть в архиве мода"
	);

	let _ = fs::remove_dir_all(&root);
}
