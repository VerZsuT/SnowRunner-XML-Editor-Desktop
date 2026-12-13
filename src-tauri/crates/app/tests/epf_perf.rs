//! Замер массового обмена `.epf` на локальной фикстуре (план 13, §4).
//!
//! Тест игнорируемый: идёт секунды и пишет копии архива в target/tmp. Запуск
//! в релизной сборке, как в §4.2:
//!
//! ```powershell
//! cargo test --manifest-path src-tauri/Cargo.toml -p sxmle-app --release --test epf_perf -- --ignored --nocapture
//! ```
//!
//! В одном прогоне сравниваются варианты, которые остались доступны:
//! последовательный журнал против пакетного, полная пересборка архива против
//! обновления по изменениям, обычный граф против raw-графа batch-сценария,
//! закрытие документов после каждого автомобиля против keep-open, каталог
//! аддонов на каждый трак против одного каталога. Абсолютные числа зависят от
//! машины; важна разница «до/после» в одинаковых условиях.
//!
//! Без локального `initialpak/` берётся синтетическая фикстура: замер
//! помечается как справочный.

mod common;
mod fixture;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use fixture::GameFixture;
use sxmle_app::archive::{self, ArchiveChange, UnpackList};
use sxmle_app::documents::{DocumentKind, Documents};
use sxmle_app::epf::EpfScope;
use sxmle_app::game::GameFiles;
use sxmle_app::graph;
use sxmle_app::lists::{EditedDocument, EditedField, Library};
use sxmle_storage::zip::ZipArchive;

/// Длительность в миллисекундах с десятыми.
fn ms(duration: Duration) -> f64 {
	duration.as_secs_f64() * 1000.0
}

/// Пустой рабочий каталог замера.
fn work_dir(name: &str) -> PathBuf {
	let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
	let _ = fs::remove_dir_all(&dir);
	fs::create_dir_all(&dir).expect("рабочий каталог замера");

	dir
}

/// Имена файлов траков основной игры.
fn truck_names(media: &Path) -> Vec<String> {
	let mut names: Vec<String> = fs::read_dir(media.join("classes/trucks"))
		.into_iter()
		.flatten()
		.flatten()
		.filter(|entry| entry.path().extension().is_some_and(|ext| ext == "xml"))
		.filter_map(|entry| entry.path().file_stem()?.to_str().map(str::to_owned))
		.collect();

	names.sort();

	names
}

/// Записи журнала: `count` траков по одному полю.
fn journal_entries(count: usize) -> Vec<EditedDocument> {
	(0..count)
		.map(|index| EditedDocument {
			kind: DocumentKind::Truck,
			name: format!("truck_{index}"),
			archive_name: format!("[media]\\classes\\trucks\\truck_{index}.xml"),
			mod_name: None,
			fields: vec![EditedField {
				selector: "/Truck/TruckData".to_owned(),
				attribute: "FuelCapacity".to_owned(),
				base: Some("100".to_owned()),
				value: Some("200".to_owned()),
			}],
		})
		.collect()
}

/// Файлы архива: столько-то документов будет изменено.
fn archive_changes(archive: &Path, count: usize) -> Vec<ArchiveChange> {
	let source = ZipArchive::open(archive).expect("архив фикстуры");

	source
		.entries()
		.iter()
		.filter(|entry| !entry.is_directory())
		.take(count)
		.map(|entry| ArchiveChange {
			name: entry.name.clone(),
			bytes: format!("<edited entry=\"{}\" />", entry.name).into_bytes(),
		})
		.collect()
}

/// Закрывает все открытые документы.
fn close_all(documents: &mut Documents) {
	for info in documents.list() {
		let _ = documents.close(&info.doc_id, true);
	}
}

/// Открывает основной документ трака.
fn open_truck(
	documents: &mut Documents,
	files: &GameFiles,
	name: &str,
) -> sxmle_app::documents::DocumentInfo {
	documents
		.open(files, DocumentKind::Truck, name)
		.expect("открытие трака")
}

/// Замер пакетного журнала против последовательного.
fn measure_journal(count: usize) {
	let root = work_dir("epf-perf-journal");
	let entries = journal_entries(count);
	let paths = |name: &str| {
		(
			root.join(format!("{name}/favorites.json")),
			root.join(format!("{name}/edited.json")),
			root.join(format!("{name}/edited-documents.json")),
		)
	};
	let (favorites, edited, documents) = paths("old");
	let mut old = Library::load(favorites, edited, documents);
	let started = Instant::now();

	for entry in entries.clone() {
		old.replace_document(entry)
			.expect("последовательная запись");
	}

	let old_ms = ms(started.elapsed());

	let (favorites, edited, documents) = paths("new");
	let mut new = Library::load(favorites, edited, documents);
	let started = Instant::now();

	new.replace_documents(entries.clone())
		.expect("пакетная запись");

	let new_ms = ms(started.elapsed());
	let old_json = fs::read(root.join("old/edited-documents.json")).expect("старый журнал");
	let new_json = fs::read(root.join("new/edited-documents.json")).expect("новый журнал");

	println!(
		"журнал, {count} документов: последовательно {old_ms:.1} мс, пакет {new_ms:.1} мс, JSON совпадает: {}",
		old_json == new_json
	);

	let _ = fs::remove_dir_all(&root);
}

/// Замер обновления архива: полный обход каталога против изменений.
fn measure_archive(fixture: &GameFixture, changed_count: usize) {
	let root = work_dir("epf-perf-archive");
	let dest = root.join("mainTemp");

	archive::unpack(
		&fixture.archive,
		&UnpackList::main(),
		&dest,
		|| false,
		|_, _| {},
	)
	.expect("распаковка фикстуры");

	let size = fs::metadata(&fixture.archive)
		.map(|meta| meta.len())
		.unwrap_or(0);
	let old_archive = root.join("old.pak");

	fs::copy(&fixture.archive, &old_archive).expect("копия архива для полного пути");

	let started = Instant::now();
	let old = archive::update_from_dir(&old_archive, &dest, |_, _| {}).expect("полная пересборка");
	let old_ms = ms(started.elapsed());

	let new_archive = root.join("new.pak");

	fs::copy(&fixture.archive, &new_archive).expect("копия архива для пути изменений");

	let changes = archive_changes(&fixture.archive, changed_count);
	let started = Instant::now();
	let new =
		archive::update_changed(&new_archive, &changes, |_, _| {}).expect("обновление изменений");
	let new_ms = ms(started.elapsed());

	println!(
		"архив {:.1} МБ, изменено {}: полный обход {old_ms:.1} мс (собрано {}, изменено {}), по изменениям {new_ms:.1} мс (собрано {}, изменено {}, добавлено {})",
		size as f64 / (1024.0 * 1024.0),
		changed_count,
		old.report.copied + old.report.recompressed,
		old.changed.len(),
		new.report.copied + new.report.recompressed,
		new.changed.len(),
		new.added.len()
	);

	let _ = fs::remove_dir_all(&root);
}

/// Замер открытия графа: обычный вид против raw для batch.
fn measure_graph_open(files: &GameFiles, names: &[String]) {
	let scope = (true, true);
	let started = Instant::now();

	for name in names {
		let mut documents = Documents::new();
		let main = open_truck(&mut documents, files, name);

		graph::open_graph(&mut documents, files, &main, scope.0, scope.1).expect("граф");
		close_all(&mut documents);
	}

	let normal_ms = ms(started.elapsed());
	let started = Instant::now();

	for name in names {
		let mut documents = Documents::new();
		let main = open_truck(&mut documents, files, name);

		graph::open_graph_batch(&mut documents, files, &main, scope.0, scope.1)
			.expect("batch-граф");
		close_all(&mut documents);
	}

	let raw_ms = ms(started.elapsed());

	println!(
		"граф {} траков (связанные + аддоны): с видом {normal_ms:.1} мс, raw {raw_ms:.1} мс",
		names.len()
	);
}

/// Замер экспорта: закрытие графа после каждого авто против keep-open.
fn measure_collect(files: &GameFiles, names: &[String]) {
	let scope = EpfScope::default();
	let started = Instant::now();

	for name in names {
		let mut documents = Documents::new();
		let main = open_truck(&mut documents, files, name);

		graph::collect_vehicle(&mut documents, files, &main, scope).expect("сбор");
		close_all(&mut documents);
	}

	let closing_ms = ms(started.elapsed());

	let mut documents = Documents::new();
	let started = Instant::now();

	for name in names {
		let main = open_truck(&mut documents, files, name);

		graph::collect_vehicle_batch(&mut documents, files, &main, scope).expect("batch-сбор");
	}

	let keep_open_ms = ms(started.elapsed());
	let open_documents = documents.list().len();

	close_all(&mut documents);

	println!(
		"экспорт {} траков: закрывать после каждого {closing_ms:.1} мс, keep-open {keep_open_ms:.1} мс (в реестре одновременно {open_documents})",
		names.len()
	);
}

/// Замер каталога аддонов: контекст на каждый трак против одного каталога.
fn measure_addon_catalog(fixture: &GameFixture, names: &[String]) {
	let started = Instant::now();

	for name in names {
		let files = fixture.files();

		let _ = files.addon_files(name).expect("аддоны трака");
	}

	let per_truck_ms = ms(started.elapsed());
	let files = fixture.files();
	let started = Instant::now();

	for name in names {
		let _ = files.addon_files(name).expect("аддоны трака");
	}

	let catalog_ms = ms(started.elapsed());

	println!(
		"каталог аддонов {} траков: контекст на трак {per_truck_ms:.1} мс, один каталог {catalog_ms:.1} мс",
		names.len()
	);
}

/// Полный сценарий замера.
#[test]
#[ignore = "долгий замер массового обмена .epf на локальной фикстуре"]
fn замер_массового_обмена() {
	let fixture = GameFixture::new("epf-perf");
	let media = fixture.media.clone();
	let names = truck_names(&media);

	if names.is_empty() {
		eprintln!("в фикстуре нет траков, замер пропущен");

		return;
	}

	let archive_size = fs::metadata(&fixture.archive)
		.map(|meta| meta.len())
		.unwrap_or(0);
	let expensive = archive_size > 10 * 1024 * 1024;

	println!("замер массового обмена .epf");
	println!(
		"  фикстура: {} (архив {:.1} МБ), траков: {}",
		fixture.root.display(),
		archive_size as f64 / (1024.0 * 1024.0),
		names.len()
	);
	println!("  трассировка фаз: cargo test ... --features perf-trace -- --ignored --nocapture");

	measure_journal(400);
	measure_archive(&fixture, 20);
	measure_graph_open(&fixture.files(), &names);
	measure_collect(&fixture.files(), &names);
	measure_addon_catalog(&fixture, &names);

	if !expensive {
		println!("  синтетическая фикстура: числа справочные");
	}

	let _ = fs::remove_dir_all(&fixture.root);
}
