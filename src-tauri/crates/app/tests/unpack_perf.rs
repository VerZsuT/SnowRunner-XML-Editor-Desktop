//! Замер распаковки локальной фикстуры `initial.pak`.
//!
//! Тест игнорируемый: полная распаковка дерева игры занимает секунды и нужна
//! только для сравнения «до/после» правок zip-слоя. Запуск:
//!
//! ```powershell
//! cargo test --manifest-path src-tauri/Cargo.toml -p sxmle-app --test unpack_perf -- --ignored --nocapture
//! ```
//!
//! Печатает длительность фаз сценария распаковки: открытие архива, извлечение,
//! отпечаток, подмена каталога, а также число извлечённых файлов и байт.
//! Без локальной `initialpak/` тест печатает причину и завершается успешно.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sxmle_app::archive::{self, UnpackList};
use sxmle_app::integrity;
use sxmle_storage::zip::ZipArchive;

/// Путь к локальной фикстуре.
fn fixture() -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../initialpak/initial.pak")
}

/// Пустой рабочий каталог замера.
fn work_dir(name: &str) -> PathBuf {
	let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
	let _ = fs::remove_dir_all(&dir);
	fs::create_dir_all(&dir).expect("рабочий каталог замера");

	dir
}

/// Соседний каталог с суффиксом, как у промежуточного каталога распаковки.
fn sibling(dest: &Path, kind: &str) -> PathBuf {
	let mut name = dest.as_os_str().to_os_string();

	name.push(format!(".{kind}-{}", std::process::id()));

	PathBuf::from(name)
}

/// Длительность в миллисекундах с десятыми.
fn ms(duration: Duration) -> f64 {
	duration.as_secs_f64() * 1000.0
}

/// Доля фазы в общем времени.
fn share(part: Duration, total: Duration) -> f64 {
	if total.is_zero() {
		return 0.0;
	}

	part.as_secs_f64() / total.as_secs_f64() * 100.0
}

/// Путь распаковки записи: так же, как в zip-слое.
fn entry_path(dest: &Path, name: &str) -> PathBuf {
	name.split(['\\', '/'])
		.filter(|part| !part.is_empty() && *part != ".")
		.fold(dest.to_path_buf(), |path, part| path.join(part))
}

/// Полный сценарий распаковки с замером фаз.
#[test]
#[ignore = "долгий замер на локальной фикстуре initial.pak"]
fn замер_распаковки_initial_pak() {
	let fixture = fixture();

	if !fixture.is_file() {
		eprintln!("фикстура {} отсутствует, замер пропущен", fixture.display());

		return;
	}

	let root = work_dir("unpack-perf");
	let dest = root.join("mainTemp");
	let store = root.join("jsons/archive.json");
	let list = UnpackList::main();

	// Открытие архива: EOCD, central directory и проверка локальных заголовков.
	let started = Instant::now();
	let archive = ZipArchive::open(&fixture).expect("фикстура должна открываться");
	let open = started.elapsed();
	let entries = archive.entries().len();
	// Справочно: стоимость отбора записей (`UnpackList::matches`) — порог плана 10%.
	let started = Instant::now();
	let selected = archive
		.entries()
		.iter()
		.filter(|entry| list.matches(&entry.name))
		.count();
	let select = started.elapsed();
	let expected = archive
		.entries()
		.iter()
		.filter(|entry| !entry.is_directory() && list.matches(&entry.name))
		.count();

	// Извлечение в промежуточный каталог: так же, как в `unpack_fresh`.
	let staging = sibling(&dest, "new");
	let mut progress_calls = 0usize;
	let started = Instant::now();
	let report = archive
		.extract_selected(
			|entry| list.matches(&entry.name),
			&staging,
			|| false,
			|_, _| progress_calls += 1,
		)
		.expect("распаковка должна проходить");
	let extract = started.elapsed();

	// Отпечаток архива после успешной распаковки.
	let started = Instant::now();
	integrity::remember(&fixture, &store).expect("отпечаток архива");
	let fingerprint = started.elapsed();

	// Подмена каталога данных: промежуточный каталог становится основным.
	let trash = sibling(&dest, "old");
	let started = Instant::now();
	let leftover = archive::replace_dir(&dest, &staging, &trash, false).expect("подмена каталога");
	let replace = started.elapsed();

	// Справочно: кэш созданных каталогов создаёт только уникальные каталоги.
	// Раньше `create_dir_all` вызывался для каждого файла.
	let parents: Vec<PathBuf> = archive
		.entries()
		.iter()
		.filter(|entry| !entry.is_directory() && list.matches(&entry.name))
		.filter_map(|entry| {
			entry_path(&dest, &entry.name)
				.parent()
				.map(Path::to_path_buf)
		})
		.collect();
	let unique_dirs = parents.iter().collect::<HashSet<_>>().len();

	let total = open + extract + fingerprint + replace;

	assert_eq!(
		report.files, expected,
		"извлечены не все записи из списка распаковки"
	);
	assert_eq!(expected, 10_483, "неожиданное число файлов фикстуры");
	assert!(leftover.is_none(), "остался прежний каталог: {leftover:?}");

	drop(archive);

	println!("замер распаковки: {}", fixture.display());
	println!("  записей в архиве: {entries}");
	println!("  записей в списке распаковки: {selected}");
	println!("  файлов по списку: {}", report.files);
	println!("  байт распаковано: {}", report.bytes);
	println!("  вызовов прогресса (без ограничителя): {progress_calls}");
	println!(
		"  открытие архива: {:.1} мс ({:.1}%)",
		ms(open),
		share(open, total)
	);
	println!(
		"  отбор записей (справочно): {:.1} мс ({:.1}%)",
		ms(select),
		share(select, total)
	);
	println!(
		"  извлечение: {:.1} мс ({:.1}%)",
		ms(extract),
		share(extract, total)
	);
	println!(
		"  уникальных каталогов: {unique_dirs} (create_dir_all вместо {} вызовов)",
		report.files
	);
	println!(
		"  отпечаток: {:.1} мс ({:.1}%)",
		ms(fingerprint),
		share(fingerprint, total)
	);
	println!(
		"  подмена каталога: {:.1} мс ({:.1}%)",
		ms(replace),
		share(replace, total)
	);
	println!("  всего: {:.1} мс", ms(total));
	println!(
		"  событий прогресса при интервале 100 мс: ≈ {}",
		1 + total.as_millis() / 100
	);

	let _ = fs::remove_dir_all(&root);
}
