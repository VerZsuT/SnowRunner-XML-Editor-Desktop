//! Тесты `Workspace`: сброс, владение конфигурацией и порядок блокировок.

use std::any::Any;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use super::*;
use crate::action_baselines::ActionBaseline;
use crate::documents::{DocumentInfo, DocumentKind};
use crate::game::{GameDirs, GameFiles};
use crate::lists::EditedDocument;
use crate::locks::ArchiveService;
use crate::mods::ModEntry;
use crate::paths::DataMode;
use crate::test_support::temp_dir;

/// Потоков в стресс-тесте порядка блокировок.
const STRESS_THREADS: usize = 8;

/// Итераций на поток: 8 × 1250 = 10 000 операций.
const STRESS_ITERATIONS: usize = 1_250;

/// Каждая N-я итерация пишет запись журнала (цепочка documents → library).
const STRESS_LIBRARY_EVERY: usize = 16;

/// Каждая N-я итерация сохраняет конфигурацию.
const STRESS_CONFIG_EVERY: usize = 32;

/// Общий предел ожидания потоков: при дедлоке тест падает по таймауту.
const STRESS_TIMEOUT: Duration = Duration::from_secs(60);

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
		title: None,
		path: "sample.pak".to_owned(),
		size: 0.0,
		crc32: None,
	}
}

/// Дерево игры для стресс-теста: траки в `mainTemp` и пустые шаблоны.
///
/// Тест работает без `initial.pak`: `Workspace` и `Documents` читают только
/// распакованные файлы, а `save_config` пишет json в каталог данных.
fn stress_files(root: &Path) -> GameFiles {
	let dirs = GameDirs::from_paths(&paths(root.to_path_buf()));
	let trucks = dirs.classes.join("trucks");

	fs::create_dir_all(&trucks).expect("каталог траков");
	fs::create_dir_all(&dirs.templates).expect("каталог шаблонов");

	for index in 0..STRESS_THREADS {
		fs::write(
			trucks.join(format!("truck{index}.xml")),
			format!("<Truck id=\"truck{index}\" />"),
		)
		.expect("файл трака");
	}

	GameFiles::new(dirs, None)
}

/// Один поток стресс-теста: цепочка `archive → documents → library` и конфиг.
///
/// Замок архива держится всю итерацию — так поток занимает весь путь, как
/// сценарий сохранения. Внутри берутся только более нижние замки, поэтому
/// проверка порядка в debug-сборке не должна срабатывать.
fn stress_worker(
	index: usize,
	doc_id: &str,
	workspace: &Workspace,
	archive: &ArchiveService,
	replacements: &AtomicUsize,
) -> Result<(), String> {
	for iteration in 0..STRESS_ITERATIONS {
		// Верхний замок: архив.
		let _archive = archive.guard();
		// Средний: реестр документов.
		let mut documents = workspace.documents();
		let revision = documents
			.get(doc_id)
			.map_err(|error| error.to_string())?
			.info()
			.revision;

		documents
			.set_attr(
				doc_id,
				revision,
				"/Truck",
				"id",
				Some(&format!("t{index}-{iteration}")),
			)
			.map_err(|error| error.to_string())?;

		let open = documents.list();

		if open.len() != STRESS_THREADS {
			return Err(format!(
				"в реестре {} документов вместо {STRESS_THREADS}",
				open.len()
			));
		}

		if !documents.dirty().iter().any(|info| info.doc_id == doc_id) {
			return Err(format!("документ {doc_id} не помечен изменённым"));
		}

		// Нижний замок: журнал правок пишется из-под документов.
		if iteration % STRESS_LIBRARY_EVERY == 0 {
			let name = format!("stress{index}-{iteration}");

			workspace
				.library()
				.replace_document(EditedDocument {
					kind: DocumentKind::Truck,
					name: name.clone(),
					archive_name: format!("[media]/classes/trucks/{name}.xml"),
					mod_name: None,
					fields: Vec::new(),
				})
				.map_err(|error| error.to_string())?;
			replacements.fetch_add(1, Ordering::SeqCst);
		}

		// Конфигурация вне иерархии: геттер отдаёт клон, мьютекс держится
		// только на время копирования и записи файла.
		if iteration % STRESS_CONFIG_EVERY == 0 {
			workspace
				.save_config(Config::default())
				.map_err(|error| error.to_string())?;
		}
	}

	Ok(())
}

/// Текст паники из `catch_unwind`.
fn panic_text(payload: Box<dyn Any + Send>) -> String {
	if let Some(message) = payload.downcast_ref::<&str>() {
		return (*message).to_owned();
	}

	if let Some(message) = payload.downcast_ref::<String>() {
		return message.clone();
	}

	"паника без сообщения".to_owned()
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
fn ревизия_растёт_при_сбросе() {
	let root = temp_dir("workspace-revision");
	let workspace = Workspace::new(paths(root), Config::new("2.0.0", false));
	let start = workspace.game_revision();
	let bumped = workspace.bump_game_revision();

	assert!(
		bumped > start,
		"bump увеличивает ревизию: {start:?} → {bumped:?}"
	);
	assert_eq!(
		workspace.game_revision(),
		bumped,
		"game_revision отдаёт последнее значение"
	);

	workspace.reset(false).expect("сброс");

	assert!(
		workspace.game_revision() > bumped,
		"reset увеличивает ревизию: {bumped:?} → {:?}",
		workspace.game_revision()
	);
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

#[test]
fn стресс_восемь_потоков_не_нарушают_порядок_замков() {
	let root = temp_dir("workspace-stress");
	let paths = paths(root.clone());
	let files = stress_files(&root);
	let workspace = Arc::new(Workspace::new(paths.clone(), Config::default()));
	let archive = Arc::new(ArchiveService::new());

	// Документы открываются до старта потоков, поток получает свой `doc_id`.
	let opened: Vec<DocumentInfo> = {
		let mut documents = workspace.documents();
		let mut infos = Vec::with_capacity(STRESS_THREADS);

		for index in 0..STRESS_THREADS {
			let info = documents
				.open(&files, DocumentKind::Truck, &format!("truck{index}"))
				.expect("открытие документа");
			infos.push(info);
		}

		infos
	};

	let replacements = Arc::new(AtomicUsize::new(0));
	let (sender, receiver) = mpsc::channel();

	for (index, info) in opened.into_iter().enumerate() {
		let doc_id = info.doc_id;
		let workspace = Arc::clone(&workspace);
		let archive = Arc::clone(&archive);
		let replacements = Arc::clone(&replacements);
		let sender = sender.clone();

		// Поток отцеплен: `JoinHandle` не сохраняется. При дедлоке main падает
		// по таймауту ниже, а не висит на `join`; при панике поток успевает
		// отправить сообщение через `catch_unwind`.
		thread::spawn(move || {
			let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
				stress_worker(index, &doc_id, &workspace, &archive, &replacements)
			}));
			let message = match outcome {
				Ok(Ok(())) => Ok(()),
				Ok(Err(error)) => Err(error),
				Err(payload) => Err(panic_text(payload)),
			};

			let _ = sender.send(message);
		});
	}

	drop(sender);

	let started = Instant::now();
	let mut failures = Vec::new();

	for _ in 0..STRESS_THREADS {
		let remaining = STRESS_TIMEOUT
			.checked_sub(started.elapsed())
			.unwrap_or(Duration::ZERO);

		match receiver.recv_timeout(remaining) {
			Ok(Ok(())) => {}
			Ok(Err(error)) => failures.push(error),
			Err(mpsc::RecvTimeoutError::Timeout) => panic!(
				"стресс-тест не уложился в {} с: вероятен дедлок",
				STRESS_TIMEOUT.as_secs()
			),
			Err(mpsc::RecvTimeoutError::Disconnected) => {
				panic!("канал стресс-теста закрылся: поток завершился без отчёта")
			}
		}
	}

	assert!(failures.is_empty(), "ошибки потоков: {failures:?}");

	// `replace_document` пишет журнал: число записей равно числу удачных замен.
	let journal = fs::read(paths.edited_documents()).expect("файл журнала");
	let records: Vec<EditedDocument> =
		serde_json::from_slice(&journal).expect("журнал: валидный JSON");
	let expected = replacements.load(Ordering::SeqCst);

	assert_eq!(records.len(), expected, "число записей журнала");

	let mut names: Vec<&str> = records
		.iter()
		.map(|record| record.archive_name.as_str())
		.collect();
	names.sort_unstable();
	names.dedup();

	assert_eq!(
		names.len(),
		records.len(),
		"в журнале есть дубли archive_name"
	);
}
