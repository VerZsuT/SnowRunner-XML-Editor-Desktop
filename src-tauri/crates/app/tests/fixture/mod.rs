//! Синтетическая фикстура игры: дерево XML и собранный из него `initial.pak`.
//!
//! Дерево `tests/fixture/game/` закоммичено и написано вручную: формат тегов и
//! атрибутов совпадает с игрой, но файлы не являются копией игры. Из дерева
//! собирается zip-архив методом stored, чтобы тесты распаковки и пересборки
//! выполнялись и без локальной `initialpak/`.
//!
//! Если локальная `initialpak/` есть, [`GameFixture::new`] берёт её — как раньше.
//! Переменная окружения [`SYNTHETIC_ENV`] заставляет всегда использовать
//! синтетическое дерево: так на машине с игрой проверяется путь CI.
//!
//! Тесты, которым нужно писать файлы, берут копию через [`GameFixture::writable`]:
//! оригинал фикстуры не меняется.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use sxmle_app::game::{GameDirs, GameFiles};

use crate::common::build_stored_zip;

/// Переменная окружения, включающая синтетическую фикстуру на машине с игрой.
pub const SYNTHETIC_ENV: &str = "SXMLE_SYNTHETIC_FIXTURE";

/// Дерево игры и архив, собранные во временном каталоге.
pub struct GameFixture {
	/// Корень дерева: от него считаются имена записей архива.
	pub root: PathBuf,
	/// Каталог `[media]`.
	pub media: PathBuf,
	/// Путь к собранному или локальному `initial.pak`.
	pub archive: PathBuf,
	/// Каталог `[strings]`.
	pub strings: PathBuf,
}

impl GameFixture {
	/// Готовит дерево и архив.
	///
	/// Синтетическое дерево копируется в `CARGO_TARGET_TMPDIR/<name>` и
	/// собирается в `initial.pak`. Если локальная `initialpak/` есть и обход не
	/// запрошен, берутся её дерево и архив: копия не нужна, тесты только читают.
	pub fn new(name: &str) -> Self {
		if let Some(real) = real_fixture().filter(|_| !synthetic_forced()) {
			return Self {
				root: real.clone(),
				media: real.join("[media]"),
				archive: real.join("initial.pak"),
				strings: real.join("[strings]"),
			};
		}

		let dir = work_dir(name);

		copy_dir(&committed_tree(), &dir).expect("копия синтетического дерева");

		let archive = dir.join("initial.pak");

		build_archive(&dir, &archive);

		Self {
			media: dir.join("[media]"),
			strings: dir.join("[strings]"),
			root: dir,
			archive,
		}
	}

	/// Копия дерева во временном каталоге для тестов, которые пишут.
	///
	/// Копируются `classes/trucks` (прицепы, аддоны, тюнинг) и `_templates`:
	/// этого хватает документам. Строки и архив общие с исходной фикстурой, их
	/// тесты документов только читают.
	pub fn writable(&self, name: &str) -> Self {
		let dir = work_dir(name);
		let media = dir.join("[media]");

		copy_dir(
			&self.media.join("classes/trucks"),
			&media.join("classes/trucks"),
		)
		.expect("копия траков фикстуры");
		copy_dir(&self.media.join("_templates"), &media.join("_templates"))
			.expect("копия шаблонов фикстуры");

		Self {
			media,
			strings: self.strings.clone(),
			archive: self.archive.clone(),
			root: dir,
		}
	}

	/// Синтетическая фикстура из закоммиченного дерева, даже если локальная
	/// `initialpak/` есть: тестам с точным содержимым графа нужен CI-путь.
	pub fn synthetic(name: &str) -> Self {
		let dir = work_dir(name);

		copy_dir(&committed_tree(), &dir).expect("копия синтетического дерева");

		let archive = dir.join("initial.pak");

		build_archive(&dir, &archive);

		Self {
			media: dir.join("[media]"),
			strings: dir.join("[strings]"),
			root: dir,
			archive,
		}
	}

	/// Полная копия дерева, пригодная для записи и открытия графа.
	///
	/// Копируются все `[media]` и `[strings]`, архив собирается рядом с копией:
	/// тесты не соревнуются за один файл и видят только свои правки.
	pub fn writable_all(&self, name: &str) -> Self {
		let dir = work_dir(name);

		copy_dir(&self.media, &dir.join("[media]")).expect("копия медиа фикстуры");
		copy_dir(&self.strings, &dir.join("[strings]")).expect("копия строк фикстуры");

		let archive = dir.parent().unwrap_or(&dir).join(format!("{name}.pak"));

		build_archive(&dir, &archive);

		Self {
			media: dir.join("[media]"),
			strings: dir.join("[strings]"),
			root: dir,
			archive,
		}
	}

	/// Каталоги и реестр файлов игры.
	pub fn files(&self) -> GameFiles {
		GameFiles::new(
			GameDirs {
				root: self.root.clone(),
				classes: self.media.join("classes"),
				templates: self.media.join("_templates"),
				dlc: self.media.join("_dlc"),
				mods: self.root.join("mods"),
				mods_json: self.root.join("jsons/mods.json"),
			},
			None,
		)
	}
}

/// Каталог закоммиченного синтетического дерева игры.
fn committed_tree() -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture/game")
}

/// Корень локальной фикстуры `initialpak/`, если она распакована и есть архив.
fn real_fixture() -> Option<PathBuf> {
	let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../initialpak");

	(root.join("initial.pak").is_file() && root.join("[media]/classes").is_dir()).then_some(root)
}

/// Запрошен ли принудительный синтетический путь переменной окружения.
fn synthetic_forced() -> bool {
	std::env::var(SYNTHETIC_ENV).is_ok_and(|value| {
		let value = value.trim();

		value == "1" || value.eq_ignore_ascii_case("true")
	})
}

/// Создаёт пустой рабочий каталог фикстуры.
fn work_dir(name: &str) -> PathBuf {
	let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
	let _ = fs::remove_dir_all(&dir);
	fs::create_dir_all(&dir).expect("рабочий каталог фикстуры");

	dir
}

/// Рекурсивно копирует каталог.
fn copy_dir(source: &Path, target: &Path) -> std::io::Result<()> {
	fs::create_dir_all(target)?;

	for entry in fs::read_dir(source)? {
		let entry = entry?;
		let path = entry.path();
		let destination = target.join(entry.file_name());

		if path.is_dir() {
			copy_dir(&path, &destination)?;
		} else {
			fs::copy(&path, &destination)?;
		}
	}

	Ok(())
}

/// Собирает `initial.pak` из всех файлов дерева методом stored.
fn build_archive(root: &Path, archive: &Path) {
	let mut files = Vec::new();

	collect_files(root, root, &mut files).expect("обход синтетического дерева");
	files.sort_by(|left, right| left.0.cmp(&right.0));

	let entries: Vec<(String, Vec<u8>)> = files
		.into_iter()
		.map(|(name, path)| {
			let bytes = fs::read(&path).expect("файл синтетического дерева");

			(name, bytes)
		})
		.collect();
	let refs: Vec<(&str, &[u8])> = entries
		.iter()
		.map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
		.collect();

	build_stored_zip(archive, &refs);
}

/// Собирает файлы дерева: имя записи архива и путь на диске.
fn collect_files(
	root: &Path,
	dir: &Path,
	files: &mut Vec<(String, PathBuf)>,
) -> std::io::Result<()> {
	for entry in fs::read_dir(dir)? {
		let entry = entry?;
		let path = entry.path();

		if path.is_dir() {
			collect_files(root, &path, files)?;

			continue;
		}

		if !path.is_file() {
			continue;
		}

		let relative = path.strip_prefix(root).map_err(std::io::Error::other)?;
		let name = relative
			.components()
			.map(|component| component.as_os_str().to_string_lossy().into_owned())
			.collect::<Vec<_>>()
			.join("\\");

		files.push((name, path));
	}

	Ok(())
}
