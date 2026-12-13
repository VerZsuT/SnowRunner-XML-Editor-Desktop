//! Общие помощники тестов: временные каталоги и синтетические zip-архивы.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::game::{GameDirs, GameFiles};

/// Уникальный пустой каталог теста; повторный запуск очищает его.
pub(crate) fn temp_dir(prefix: &str) -> PathBuf {
	static COUNTER: AtomicU64 = AtomicU64::new(0);
	let id = COUNTER.fetch_add(1, Ordering::Relaxed);
	let dir = std::env::temp_dir().join(format!("sxmle-{prefix}-{}-{id}", std::process::id()));

	let _ = fs::remove_dir_all(&dir);
	fs::create_dir_all(&dir).unwrap();

	dir
}

/// Временное дерево игры для юнит-тестов сценариев `.epf` и графа.
pub(crate) struct TestGame {
	/// Корень дерева: от него считаются имена записей архива.
	pub(crate) root: PathBuf,
}

impl TestGame {
	/// Пустое дерево с каталогами игры.
	pub(crate) fn new(prefix: &str) -> Self {
		let root = temp_dir(prefix);

		fs::create_dir_all(root.join("[media]/classes/trucks")).unwrap();
		fs::create_dir_all(root.join("[media]/_templates")).unwrap();
		fs::create_dir_all(root.join("mods")).unwrap();

		Self { root }
	}

	/// Файлы игры поверх дерева.
	pub(crate) fn files(&self) -> GameFiles {
		GameFiles::new(self.dirs(), None)
	}

	/// Файлы игры с активным модом: его файлы ищутся раньше основной игры.
	pub(crate) fn files_in(&self, mod_name: &str) -> GameFiles {
		GameFiles::new(self.dirs(), Some(mod_name.to_owned()))
	}

	/// Каталоги игры поверх дерева.
	fn dirs(&self) -> GameDirs {
		GameDirs {
			root: self.root.clone(),
			classes: self.root.join("[media]/classes"),
			templates: self.root.join("[media]/_templates"),
			dlc: self.root.join("[media]/_dlc"),
			mods: self.root.join("mods"),
			mods_json: self.root.join("jsons/mods.json"),
		}
	}

	/// Путь XML-файла внутри `[media]/classes`.
	pub(crate) fn path(&self, folder: &str, name: &str) -> PathBuf {
		self.root
			.join("[media]/classes")
			.join(folder)
			.join(format!("{name}.xml"))
	}

	/// Пишет XML-файл внутри `[media]/classes`.
	pub(crate) fn write(&self, folder: &str, name: &str, source: &str) {
		let path = self.path(folder, name);

		if let Some(parent) = path.parent() {
			fs::create_dir_all(parent).unwrap();
		}

		fs::write(path, source).unwrap();
	}
}

/// Записать little-endian u16.
fn put_u16(buffer: &mut Vec<u8>, value: u16) {
	buffer.extend_from_slice(&value.to_le_bytes());
}

/// Записать little-endian u32.
fn put_u32(buffer: &mut Vec<u8>, value: u32) {
	buffer.extend_from_slice(&value.to_le_bytes());
}

/// Собрать минимальный zip-архив с записями stored (метод 0).
///
/// Нужен тестам, которым важен отпечаток архива, а фикстура `initial.pak`
/// в CI отсутствует.
pub(crate) fn build_stored_zip(path: &Path, files: &[(&str, &[u8])]) {
	let mut data = Vec::new();
	let mut central = Vec::new();

	for (name, content) in files {
		let offset = data.len() as u32;
		let crc = crc32fast::hash(content);
		let size = content.len() as u32;
		let name_bytes = name.as_bytes();
		let name_length = name_bytes.len() as u16;

		put_u32(&mut data, 0x0403_4b50);
		put_u16(&mut data, 10);
		put_u16(&mut data, 0);
		put_u16(&mut data, 0);
		put_u16(&mut data, 0);
		put_u16(&mut data, 0);
		put_u32(&mut data, crc);
		put_u32(&mut data, size);
		put_u32(&mut data, size);
		put_u16(&mut data, name_length);
		put_u16(&mut data, 0);
		data.extend_from_slice(name_bytes);
		data.extend_from_slice(content);

		put_u32(&mut central, 0x0201_4b50);
		put_u16(&mut central, 0x031e);
		put_u16(&mut central, 10);
		put_u16(&mut central, 0);
		put_u16(&mut central, 0);
		put_u16(&mut central, 0);
		put_u16(&mut central, 0);
		put_u32(&mut central, crc);
		put_u32(&mut central, size);
		put_u32(&mut central, size);
		put_u16(&mut central, name_length);
		put_u16(&mut central, 0);
		put_u16(&mut central, 0);
		put_u16(&mut central, 0);
		put_u16(&mut central, 0);
		put_u32(&mut central, 0);
		put_u32(&mut central, offset);
		central.extend_from_slice(name_bytes);
	}

	let cd_offset = data.len() as u32;
	let cd_size = central.len() as u32;

	data.extend_from_slice(&central);
	put_u32(&mut data, 0x0605_4b50);
	put_u16(&mut data, 0);
	put_u16(&mut data, 0);
	put_u16(&mut data, files.len() as u16);
	put_u16(&mut data, files.len() as u16);
	put_u32(&mut data, cd_size);
	put_u32(&mut data, cd_offset);
	put_u16(&mut data, 0);
	fs::write(path, data).expect("синтетический архив");
}
