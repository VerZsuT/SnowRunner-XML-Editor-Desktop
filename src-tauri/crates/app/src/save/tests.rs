//! Тесты сценария сохранения: без Tauri, на временном [`Workspace`].
//!
//! [`TestGate`] подменяет захват операции, [`RecordingProgress`] — порт
//! событий. `initial.pak` не нужен: архивы синтетические (пустой zip или
//! собранный помощником [`empty_zip`]), как в остальных тестах `sxmle-app`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use sxmle_storage::zip::{ArchiveUpdate, ZipArchive};

use crate::changes::FieldMap;
use crate::config::Config;
use crate::documents::{DocumentInfo, DocumentKind, PendingEntry};
use crate::game::{GameDirs, GameFiles};
use crate::integrity::{self, ArchiveState};
use crate::locks::ArchiveService;
use crate::mods::ModEntry;
use crate::paths::{DataMode, Paths};
use crate::test_support::temp_dir;
use crate::workspace::Workspace;

use super::*;

/// Трак с действиями: вид с правилами журнала полей.
const ACTIONS: &str = "<Truck><GameData><AddonSockets>\
<Socket Names=\"MinicraneRU\"/>\
<Socket Names=\"Trailer\"/>\
</AddonSockets></GameData></Truck>";

/// Сколько ждать сигнала между потоками.
const WAIT: Duration = Duration::from_secs(10);

/// Сведения о документе для журнала.
fn info(kind: DocumentKind, name: &str) -> DocumentInfo {
	DocumentInfo {
		doc_id: "doc-1".to_owned(),
		kind,
		name: name.to_owned(),
		path: String::new(),
		archive_name: format!("[media]\\classes\\{name}.xml"),
		dlc: None,
		mod_name: None,
		revision: 1,
		dirty: true,
	}
}

/// Снимок полей с одним значением.
fn map(attribute: &str, value: Option<&str>) -> FieldMap {
	[(
		("/Truck/TruckData".to_owned(), attribute.to_owned()),
		value.map(str::to_owned),
	)]
	.into_iter()
	.collect::<BTreeMap<_, _>>()
}

/// Временное `Workspace` с необязательным основным архивом.
fn workspace(root: &Path, initial: Option<&Path>) -> Workspace {
	let paths = Paths {
		root: root.to_path_buf(),
		data_root: root.to_path_buf(),
		mode: DataMode::Installed,
	};
	let config = Config {
		initial_path: initial.map(|path| path.to_string_lossy().into_owned()),
		..Config::default()
	};

	Workspace::new(paths, config)
}

/// Файлы игры поверх каталогов временного `Workspace`.
fn game_files(workspace: &Workspace) -> GameFiles {
	let dirs = GameDirs::from_paths(workspace.paths());

	fs::create_dir_all(dirs.classes.join("trucks")).expect("каталог траков");
	fs::create_dir_all(&dirs.templates).expect("каталог шаблонов");

	GameFiles::new(dirs, None)
}

/// Записывает и открывает трак с действиями.
fn open_truck(workspace: &Workspace, source: &str) -> DocumentInfo {
	let files = game_files(workspace);

	fs::write(files.dirs.classes.join("trucks/truck.xml"), source).expect("файл трака");

	workspace
		.documents()
		.open(&files, DocumentKind::Truck, "truck")
		.expect("документ открыт")
}

/// Ставит атрибут корня документа с актуальной версией.
fn set_attribute(workspace: &Workspace, info: &DocumentInfo, value: &str) {
	let revision = workspace
		.documents()
		.get(&info.doc_id)
		.expect("документ открыт")
		.info()
		.revision;

	workspace
		.documents()
		.set_attr(
			&info.doc_id,
			revision,
			"/Truck",
			"TestAttribute",
			Some(value),
		)
		.expect("правка документа");
}

/// Запоминает отпечаток архива — как после распаковки.
fn remember(workspace: &Workspace, archive: &Path) {
	integrity::remember(archive, &workspace.paths().archive_fingerprint()).expect("отпечаток");
}

/// Один сценарий сохранения с поддельным портом событий.
fn save(
	gate: &TestGate,
	workspace: &Workspace,
	archive: &ArchiveService,
	documents: Vec<DocumentInfo>,
) -> SaveOutcome {
	let session = SaveSession::begin(gate, SaveReason::Save).expect("операция");

	session
		.run(
			Arc::new(RecordingProgress::default()),
			workspace,
			archive,
			SaveRequest {
				documents,
				force_rebuild: false,
			},
		)
		.expect("сохранение")
}

/// Порт событий как трейт-объект: сам поддельный порт остаётся доступен тесту.
fn progress_arc(recorder: &Arc<RecordingProgress>) -> Arc<dyn SaveProgress> {
	let concrete: Arc<RecordingProgress> = Arc::clone(recorder);

	concrete
}

/// Пустой zip-архив: только EOCD, без записей.
fn empty_zip() -> Vec<u8> {
	// Сигнатура EOCD, нулевые номера дисков, ноль записей, нулевые размер и
	// смещение central directory, пустой комментарий.
	let mut bytes = vec![0u8; 22];

	bytes[..4].copy_from_slice(&[0x50, 0x4b, 0x05, 0x06]);

	bytes
}

/// Поддельный захват операции: помнит занятость и причины сохранения.
#[derive(Default)]
struct TestGate {
	/// Операция занята.
	taken: Arc<Mutex<bool>>,

	/// Причины успешных захватов.
	reasons: Mutex<Vec<SaveReason>>,
}

/// Охранник [`TestGate`]: снимает занятость при `Drop`.
struct TestGuard {
	/// Флаг занятости того же захвата.
	taken: Arc<Mutex<bool>>,
}

impl Drop for TestGuard {
	fn drop(&mut self) {
		*self.taken.lock().expect("флаг операции") = false;
	}
}

impl SaveGate for TestGate {
	type Guard = TestGuard;

	fn try_start(&self, reason: SaveReason) -> Option<Self::Guard> {
		let mut taken = self.taken.lock().expect("флаг операции");

		if *taken {
			return None;
		}

		*taken = true;
		self.reasons.lock().expect("причины").push(reason);

		Some(TestGuard {
			taken: Arc::clone(&self.taken),
		})
	}
}

/// То, что `documents_written` передал: пути и байты.
type Written = (Vec<PathBuf>, Vec<Vec<u8>>);

/// Проба «чтение во время сохранения»: сигнал о готовности и ответ читателя.
struct Probe {
	/// Сигнал читающему потоку, что сценарий дошёл до пересборки.
	started: mpsc::Sender<()>,

	/// Ответ читателя: сколько документов он увидел.
	done: mpsc::Receiver<usize>,
}

/// Порт сохранения для тестов: запоминает события вместо webview.
#[derive(Default)]
struct RecordingProgress {
	/// События прогресса: причина, обработано, всего.
	progress: Mutex<Vec<(SaveReason, usize, usize)>>,

	/// Состояния архива из `archive_state`.
	states: Mutex<Vec<ArchiveState>>,

	/// Пары «пути и байты» из `documents_written`.
	written: Mutex<Vec<Written>>,

	/// Проба «чтение во время сохранения»; забирается первым `0/0`.
	probe: Mutex<Option<Probe>>,

	/// Сколько документов увидел читающий поток во время сохранения.
	read_during_save: Mutex<Vec<usize>>,
}

impl RecordingProgress {
	/// Порт с пробой: первый `progress(reason, 0, 0)` сигналит читающему
	/// потоку и ждёт его ответа.
	fn with_probe(started: mpsc::Sender<()>, done: mpsc::Receiver<usize>) -> Self {
		Self {
			probe: Mutex::new(Some(Probe { started, done })),
			..Self::default()
		}
	}
}

impl SaveProgress for RecordingProgress {
	fn progress(&self, reason: SaveReason, current: usize, total: usize) {
		self.progress
			.lock()
			.expect("прогресс")
			.push((reason, current, total));

		if current != 0 || total != 0 {
			return;
		}

		let probe = self.probe.lock().expect("проба").take();

		if let Some(probe) = probe {
			probe.started.send(()).expect("сигнал читателю");
			let count = probe.done.recv_timeout(WAIT).expect("ответ читателя");

			self.read_during_save.lock().expect("чтение").push(count);
		}
	}

	fn archive_state(&self, state: ArchiveState) {
		self.states.lock().expect("состояние").push(state);
	}

	fn documents_written(&self, paths: &[PathBuf], bytes: &[Vec<u8>]) {
		self.written
			.lock()
			.expect("записанные файлы")
			.push((paths.to_vec(), bytes.to_vec()));
	}
}

#[test]
fn журнал_запоминает_правку_двигателя_трака_и_аддона() {
	for kind in [
		DocumentKind::Engines,
		DocumentKind::Truck,
		DocumentKind::Addon,
	] {
		let disk = map("FuelCapacity", Some("100"));
		let tree = map("FuelCapacity", Some("120"));
		let merged =
			merge_snapshot(&info(kind, "a"), Some(&disk), &tree, None).expect("вид с правилами");

		assert_eq!(merged.fields.len(), 1);
		assert_eq!(merged.fields[0].base.as_deref(), Some("100"));
		assert_eq!(merged.fields[0].value.as_deref(), Some("120"));
	}
}

#[test]
fn вид_без_правил_не_пишется_в_журнал() {
	let disk = map("FuelCapacity", Some("100"));
	let tree = map("FuelCapacity", Some("120"));

	assert!(merge_snapshot(&info(DocumentKind::Wheel, "w"), Some(&disk), &tree, None).is_none());
}

#[test]
fn нечитаемый_старый_файл_не_меняет_журнал() {
	let tree = map("FuelCapacity", Some("120"));

	assert!(
		merge_snapshot(&info(DocumentKind::Truck, "a"), None, &tree, None).is_none(),
		"без снимка диска запись журнала остаётся прежней"
	);
}

#[test]
fn save_session_занимает_операцию() {
	let gate = TestGate::default();
	let session = SaveSession::begin(&gate, SaveReason::Save).expect("первый begin");
	let second = SaveSession::begin(&gate, SaveReason::Save);

	assert!(
		matches!(second, Err(SaveError::Busy)),
		"второй begin отклонён"
	);
	assert_eq!(session.reason(), SaveReason::Save);

	drop(session);
	SaveSession::begin(&gate, SaveReason::Save).expect("после drop begin успешен");
}

#[test]
fn save_session_adopt_не_берёт_второй_замок() {
	let gate = TestGate::default();
	let guard = gate
		.try_start(SaveReason::ImportEpf)
		.expect("операция импорта занята");
	let session = SaveSession::<TestGate>::adopt(guard, SaveReason::ImportEpf);

	assert_eq!(
		gate.reasons.lock().expect("причины").as_slice(),
		[SaveReason::ImportEpf],
		"вид занятой операции сохранён"
	);
	assert_eq!(session.reason(), SaveReason::ImportEpf);
	assert!(
		matches!(
			SaveSession::begin(&gate, SaveReason::Save),
			Err(SaveError::Busy)
		),
		"второй замок не берётся"
	);

	drop(session);
	SaveSession::begin(&gate, SaveReason::Save).expect("операция свободна");
}

#[test]
fn save_progress_получает_пути_и_байты() {
	let dir = temp_dir("save-progress");
	let workspace = workspace(&dir, None);
	let info = open_truck(&workspace, ACTIONS);

	set_attribute(&workspace, &info, "1");

	let documents = workspace.documents().dirty();
	let gate = TestGate::default();
	let archive = ArchiveService::new();
	let progress = Arc::new(RecordingProgress::default());
	let session = SaveSession::begin(&gate, SaveReason::Save).expect("операция");
	let outcome = session
		.run(
			progress_arc(&progress),
			&workspace,
			&archive,
			SaveRequest {
				documents,
				force_rebuild: false,
			},
		)
		.expect("сохранение");

	assert_eq!(outcome.saved.len(), 1);
	assert!(outcome.archives.is_empty(), "архив не настроен");
	assert!(outcome.pending_saved.is_empty());

	let written = progress.written.lock().expect("записанные файлы");

	assert_eq!(written.len(), 1);
	let (paths, bytes) = &written[0];

	assert_eq!(paths, &vec![PathBuf::from(&info.path)]);
	assert_eq!(bytes.len(), 1);
	assert!(!bytes[0].is_empty(), "байты документа переданы");
	assert_eq!(
		bytes[0],
		fs::read(&info.path).expect("файл на диске"),
		"переданы записанные байты"
	);
	assert!(
		progress.progress.lock().expect("прогресс").is_empty(),
		"архив не настроен: пересборки нет"
	);
	assert!(
		progress.states.lock().expect("состояние").is_empty(),
		"состояние архива не менялось"
	);
	assert_eq!(
		session.reason(),
		SaveReason::Save,
		"run не потребляет сессию: охранник живёт дальше"
	);

	drop(session);

	assert!(
		SaveSession::begin(&gate, SaveReason::Save).is_ok(),
		"сессия отпустила операцию"
	);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn force_без_правок_пересобирает_архив() {
	let dir = temp_dir("save-force");
	let archive = dir.join("initial.pak");

	fs::write(&archive, empty_zip()).expect("пустой архив");

	let workspace = workspace(&dir, Some(&archive));

	remember(&workspace, &archive);

	// Полная пересборка собирает каталог целиком: открытый трак лежит в mainTemp.
	let info = open_truck(&workspace, ACTIONS);
	let gate = TestGate::default();
	let progress = Arc::new(RecordingProgress::default());
	let session = SaveSession::begin(&gate, SaveReason::Save).expect("операция");
	let outcome = session
		.run(
			progress_arc(&progress),
			&workspace,
			&ArchiveService::new(),
			SaveRequest {
				documents: vec![info],
				force_rebuild: true,
			},
		)
		.expect("пересборка без правок");

	assert!(outcome.saved.is_empty(), "сохранять было нечего");
	assert!(
		!progress.progress.lock().expect("прогресс").is_empty(),
		"прогресс пересборки пришёл"
	);
	assert_eq!(
		progress.states.lock().expect("состояние").as_slice(),
		[ArchiveState::Ok],
		"архив пересобран"
	);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn два_mcp_save_не_идут_одновременно() {
	let gate = Arc::new(TestGate::default());
	let barrier = Arc::new(Barrier::new(2));
	let mut handles = Vec::new();

	for _ in 0..2 {
		let gate = Arc::clone(&gate);
		let barrier = Arc::clone(&barrier);

		handles.push(thread::spawn(move || {
			let session = SaveSession::begin(gate.as_ref(), SaveReason::Save);

			// Победитель держит сессию, пока второй вызов не сделает попытку.
			barrier.wait();

			session.map(|session| session.reason())
		}));
	}

	let results: Vec<_> = handles
		.into_iter()
		.map(|handle| handle.join().expect("поток"))
		.collect();
	let won: Vec<_> = results
		.iter()
		.filter_map(|result| result.as_ref().ok().copied())
		.collect();
	let failed = results.iter().filter(|result| result.is_err()).count();

	assert_eq!(
		won,
		vec![SaveReason::Save],
		"операцию взял ровно один вызов"
	);
	assert_eq!(failed, 1, "второй вызов получил Busy");
	SaveSession::begin(gate.as_ref(), SaveReason::Save).expect("операция свободна");
}

#[test]
fn save_идемпотентен() {
	let dir = temp_dir("save-idempotent");
	let workspace = workspace(&dir, None);
	let info = open_truck(&workspace, ACTIONS);

	set_attribute(&workspace, &info, "1");

	let gate = TestGate::default();
	let archive = ArchiveService::new();
	let documents = workspace.documents().dirty();
	let first = save(&gate, &workspace, &archive, documents.clone());
	let written = fs::read(&info.path).expect("файл на диске");
	let second = save(&gate, &workspace, &archive, documents);

	assert_eq!(first.saved.len(), 1);
	assert!(
		second.saved.is_empty(),
		"повторное сохранение: писать нечего"
	);
	assert_eq!(
		fs::read(&info.path).expect("файл на диске"),
		written,
		"байты файла не изменились"
	);
	assert!(
		workspace.documents().dirty().is_empty(),
		"несохранённых правок не осталось"
	);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn save_после_ошибки_архива_оставляет_dirty() {
	let dir = temp_dir("save-archive-error");
	let archive = dir.join("initial.pak");

	fs::write(&archive, empty_zip()).expect("пустой архив");

	let workspace = workspace(&dir, Some(&archive));

	remember(&workspace, &archive);

	let info = open_truck(&workspace, ACTIONS);

	set_attribute(&workspace, &info, "1");

	// Порча архива после отпечатка: проверка до записи останавливает сценарий.
	fs::write(&archive, b"not a zip").expect("порча архива");

	let gate = TestGate::default();
	let error = SaveSession::begin(&gate, SaveReason::Save)
		.expect("операция")
		.run(
			Arc::new(RecordingProgress::default()),
			&workspace,
			&ArchiveService::new(),
			SaveRequest {
				documents: vec![info.clone()],
				force_rebuild: false,
			},
		)
		.expect_err("сохранение должно упасть до записи");

	assert!(
		matches!(error, SaveError::Archive(_)),
		"ошибка архива: {error}"
	);
	assert!(
		workspace
			.documents()
			.get(&info.doc_id)
			.expect("документ открыт")
			.info()
			.dirty,
		"dirty остался: файл не записан"
	);
	assert_eq!(
		fs::read(&info.path).expect("файл документа"),
		ACTIONS.as_bytes(),
		"файл на диске не изменился"
	);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pending_записи_уходят_в_основной_архив() {
	let dir = temp_dir("save-pending");
	let archive = dir.join("initial.pak");

	fs::write(&archive, empty_zip()).expect("пустой архив");

	let workspace = workspace(&dir, Some(&archive));

	remember(&workspace, &archive);

	let name = "[media]\\_templates\\trucks.xml";
	let bytes = b"<Truck FuelCapacity=\"200\"/>".to_vec();

	workspace
		.documents()
		.pending_mut()
		.add(PendingEntry::new(name, bytes.clone(), "utf-8"));

	let gate = TestGate::default();
	let outcome = save(&gate, &workspace, &ArchiveService::new(), Vec::new());

	assert_eq!(outcome.pending_saved, vec![name.to_owned()], "итог очереди");
	assert_eq!(outcome.archives, vec![archive.clone()], "пересобран архив");
	assert!(outcome.saved.is_empty(), "документов не было");
	assert!(
		workspace.documents().pending().is_empty(),
		"очередь очищена после пересборки"
	);

	let zip = ZipArchive::open(&archive).expect("архив после пересборки");
	let entry = zip.entry(name).expect("запись в архиве");
	let stored = zip.read(entry).expect("байты записи");

	assert_eq!(stored, bytes);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mcp_read_во_время_mcp_save_не_ждёт_архив() {
	let dir = temp_dir("save-read");
	let archive = dir.join("initial.pak");

	fs::write(&archive, empty_zip()).expect("пустой архив");

	let workspace = Arc::new(workspace(&dir, Some(&archive)));

	remember(&workspace, &archive);

	let info = open_truck(&workspace, ACTIONS);

	set_attribute(&workspace, &info, "1");

	let gate = TestGate::default();
	let (started, started_rx) = mpsc::channel();
	let (done, done_rx) = mpsc::channel();
	let reader_workspace = Arc::clone(&workspace);
	let reader = thread::spawn(move || {
		started_rx.recv_timeout(WAIT).expect("сигнал сохранения");

		let documents = reader_workspace.documents();
		let open = documents.list();

		done.send(open.len()).expect("ответ сохранению");
	});

	// Проба блокирует `0/0` под архивным замком, пока читатель не ответит:
	// тест не зависит от скорости диска и порядка планировщика.
	let progress = Arc::new(RecordingProgress::with_probe(started, done_rx));
	let session = SaveSession::begin(&gate, SaveReason::Save).expect("операция");
	let outcome = session
		.run(
			progress_arc(&progress),
			workspace.as_ref(),
			&ArchiveService::new(),
			SaveRequest {
				documents: vec![info],
				force_rebuild: false,
			},
		)
		.expect("сохранение");

	reader.join().expect("поток чтения");

	assert_eq!(outcome.saved.len(), 1);
	assert_eq!(
		progress.read_during_save.lock().expect("чтение").as_slice(),
		[1],
		"MCP-чтение увидело документ, пока сценарий держал архив"
	);

	let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mcp_и_ui_используют_один_сценарий_последовательно() {
	let dir = temp_dir("save-adapters");
	let workspace = workspace(&dir, None);
	let info = open_truck(&workspace, ACTIONS);
	let gate = TestGate::default();
	let archive = ArchiveService::new();

	set_attribute(&workspace, &info, "1");
	let first = save(&gate, &workspace, &archive, vec![info.clone()]);

	set_attribute(&workspace, &info, "2");
	let second = save(&gate, &workspace, &archive, vec![info.clone()]);

	assert_eq!(first.saved.len(), 1);
	assert_eq!(second.saved.len(), 1);
	assert_eq!(
		first.saved[0].path, second.saved[0].path,
		"оба вызова сохранили тот же файл"
	);
	assert_eq!(
		second.saved[0].revision,
		first.saved[0].revision + 1,
		"версия растёт от правки, а не от способа вызова"
	);
	assert_eq!(
		gate.reasons.lock().expect("причины").as_slice(),
		[SaveReason::Save, SaveReason::Save],
		"оба адаптера идут одним сценарием с одной причиной"
	);
	assert!(first.archives.is_empty() && second.archives.is_empty());

	let _ = fs::remove_dir_all(&dir);
}

/// Собирает `.pak` из записей: пустой архив плюс добавление записей.
fn write_pak(path: &Path, files: &[(&str, &[u8])]) {
	if let Some(parent) = path.parent() {
		fs::create_dir_all(parent).expect("каталог архива");
	}

	fs::write(path, empty_zip()).expect("пустой архив");

	let appended = files
		.iter()
		.map(|(name, content)| ((*name).to_owned(), content.to_vec()))
		.collect();
	let update = ArchiveUpdate {
		appended,
		..ArchiveUpdate::default()
	};

	sxmle_storage::zip::update(path, &update, |_, _| {}).expect("записи архива");
}

/// Сохранение пересобирает только архивы изменённых документов.
///
/// Чистый документ чужого мода может попасть в `documents` явно (`docIds`
/// MCP): его `.pak` не должен пересобираться из `modsTemp`, иначе внешне
/// обновлённый мод затирается без отпечатка.
#[test]
fn сохранение_не_пересобирает_архив_чистого_документа_чужого_мода() {
	let dir = temp_dir("save-clean-mod");
	let workspace = workspace(&dir, None);
	let paths = workspace.paths();

	fs::create_dir_all(paths.templates()).expect("каталог шаблонов");

	let truck = "<Truck><TruckData /></Truck>";
	let mut mods = Vec::new();

	for (mod_name, id, file) in [("mod-a", "111", "a"), ("mod-b", "222", "b")] {
		let pak = dir.join(".modio/mods").join(id).join("pc.pak");
		let entry = format!("classes/trucks/{file}.xml");

		write_pak(&pak, &[(&entry, truck.as_bytes())]);

		let size = fs::metadata(&pak).expect("размер архива").len();

		workspace
			.mods()
			.store(ModEntry {
				file_name: "pc.pak".to_owned(),
				name: mod_name.to_owned(),
				title: None,
				path: pak.to_string_lossy().into_owned(),
				size: size as f64,
				crc32: None,
			})
			.expect("запись `mods.json`");

		let document = paths
			.mods_temp()
			.join(mod_name)
			.join("classes/trucks")
			.join(format!("{file}.xml"));

		fs::create_dir_all(document.parent().expect("каталог файла")).expect("каталог мода");
		fs::write(&document, truck).expect("файл мода");

		let files = GameFiles::new(GameDirs::from_paths(paths), Some(mod_name.to_owned()));
		let info = workspace
			.documents()
			.open_at(&files, DocumentKind::Truck, &document)
			.expect("документ мода");

		mods.push((pak, info));
	}

	let (pak_a, info_a) = &mods[0];
	let (pak_b, info_b) = &mods[1];
	let other_before = fs::read(pak_b).expect("архив второго мода до сохранения");

	set_attribute(&workspace, info_a, "1");

	let gate = TestGate::default();
	let outcome = save(
		&gate,
		&workspace,
		&ArchiveService::new(),
		vec![info_a.clone(), info_b.clone()],
	);

	assert_eq!(
		outcome.archives,
		vec![pak_a.clone()],
		"пересобран только архив изменённого мода"
	);
	assert_eq!(
		fs::read(pak_b).expect("архив второго мода после сохранения"),
		other_before,
		"архив чистого документа не тронут"
	);
	assert_eq!(outcome.saved.len(), 1, "сохранён один документ");

	let _ = fs::remove_dir_all(&dir);
}
