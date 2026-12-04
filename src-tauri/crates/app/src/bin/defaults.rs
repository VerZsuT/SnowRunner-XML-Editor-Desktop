//! Генератор выгрузки значений по умолчанию из чистого архива игры.
//!
//! Офлайн-утилита, в поставку не входит. Использование:
//! `cargo run --manifest-path src-tauri/Cargo.toml -p sxmle-app --bin defaults -- \
//!   --archive initialpak/initial_original_latest.pak --out src-tauri/assets/defaults.json.gz`

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use flate2::{Compression, GzBuilder};
use sxmle_app::defaults::generate::{self, Build};

/// Подсказка по аргументам.
const USAGE: &str = "использование: defaults --archive <initial.pak> --out <defaults.json.gz>";

fn main() -> ExitCode {
	match run() {
		Ok(()) => ExitCode::SUCCESS,
		Err(error) => {
			eprintln!("ошибка: {error}");

			ExitCode::FAILURE
		}
	}
}

/// Собирает выгрузку, сжимает её и записывает.
fn run() -> Result<(), String> {
	let args = Args::parse(std::env::args().skip(1))?;
	let build = generate::build(&args.archive).map_err(|error| error.to_string())?;
	let json = build.to_json().map_err(|error| error.to_string())?;
	let gzip = compress(&json).map_err(|error| format!("не удалось сжать выгрузку: {error}"))?;

	if let Some(parent) = args.out.parent()
		&& !parent.as_os_str().is_empty()
	{
		fs::create_dir_all(parent)
			.map_err(|error| format!("не удалось создать {}: {error}", parent.display()))?;
	}

	sxmle_storage::fs::write_atomic(&args.out, &gzip)
		.map_err(|error| format!("не удалось записать {}: {error}", args.out.display()))?;

	report(&build, &gzip);

	Ok(())
}

/// Сжимает JSON в gzip с `mtime = 0`: байты не зависят от времени сборки.
fn compress(json: &[u8]) -> std::io::Result<Vec<u8>> {
	let mut encoder = GzBuilder::new()
		.mtime(0)
		.write(Vec::new(), Compression::best());

	encoder.write_all(json)?;

	encoder.finish()
}

/// Печатает отчёт о сборке: состав, источник, предупреждения о правилах.
fn report(build: &Build, gzip: &[u8]) {
	let meta = build.store.meta();

	println!(
		"файлов: {}, значений: {}, базовых действий: {}",
		meta.files, meta.fields, meta.actions
	);
	println!(
		"источник: {} ({} байт, {} записей, CRC32 центрального каталога 0x{:08X})",
		meta.source_name, meta.source_size, meta.source_entries, meta.source_central_crc
	);
	println!("выгрузка: {} байт gzip", gzip.len());

	for (kind, stats) in &build.kinds {
		println!("{kind}: {} файлов / {} значений", stats.files, stats.fields);
	}

	println!("пропущено одиночных колёс: {}", build.skipped_wheels);

	for rule in &build.rules_without_values {
		eprintln!("предупреждение: правило без значений: {rule}");
	}
}

/// Разобранные аргументы командной строки.
struct Args {
	/// Исходный чистый архив игры.
	archive: PathBuf,
	/// Куда записать сжатую выгрузку.
	out: PathBuf,
}

impl Args {
	/// Разбирает аргументы; других параметров нет.
	fn parse(args: impl Iterator<Item = String>) -> Result<Self, String> {
		let mut archive = None;
		let mut out = None;
		let mut iter = args;

		while let Some(arg) = iter.next() {
			match arg.as_str() {
				"--archive" => archive = Some(value(&mut iter, "--archive")?),
				"--out" => out = Some(value(&mut iter, "--out")?),
				"--help" | "-h" => {
					println!("{USAGE}");

					std::process::exit(0);
				}
				other => return Err(format!("неизвестный параметр {other}\n{USAGE}")),
			}
		}

		Ok(Self {
			archive: archive.ok_or_else(|| format!("не указан --archive\n{USAGE}"))?,
			out: out.ok_or_else(|| format!("не указан --out\n{USAGE}"))?,
		})
	}
}

/// Значение параметра после флага.
fn value(iter: &mut impl Iterator<Item = String>, flag: &str) -> Result<PathBuf, String> {
	iter.next()
		.map(PathBuf::from)
		.ok_or_else(|| format!("у параметра {flag} нет значения"))
}
