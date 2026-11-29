//! Датированные копии архива в каталоге `backups`.
//!
//! «Бэкап» создаёт `initial_<локальное время>.pak` и не перезаписывает
//! `initial.pak` (копию 1.4.0 или старой 2.0.0). Хранятся последние
//! `config.backup_limit` датированных копий: старейшие удаляются после
//! успешного создания новой. Модуль не знает о Tauri: это чистый сценарий.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use chrono::{DateTime, Local};
use thiserror::Error;

use crate::archive::{self, ArchiveError};

/// Копия архива в каталоге `backups`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
	/// Имя файла копии.
	pub name: String,

	/// Полный путь к копии.
	pub path: PathBuf,

	/// Размер файла в байтах.
	pub size: u64,

	/// Время изменения в миллисекундах UNIX.
	pub modified_ms: u64,

	/// Датированная копия (`initial_<штамп>.pak`); `false` — `initial.pak`.
	pub dated: bool,
}

/// Ошибка работы с копиями.
#[derive(Debug, Error)]
pub enum BackupError {
	/// Ошибка архива или файловой системы.
	#[error(transparent)]
	Archive(#[from] ArchiveError),

	/// Файла копии нет в каталоге.
	#[error("файл копии {name} отсутствует")]
	Missing {
		/// Имя копии.
		name: String,
	},

	/// Имя не является именем копии.
	#[error("некорректное имя копии: {name}")]
	InvalidName {
		/// Переданное имя.
		name: String,
	},
}

/// Штамп локального времени: `2026-11-29_15-30-02`.
pub fn stamp(at: DateTime<Local>) -> String {
	at.format("%Y-%m-%d_%H-%M-%S").to_string()
}

/// Создаёт датированную копию; при совпадении секунды добавляет `-2`, `-3`, …
pub fn create(source: &Path, folder: &Path, at: DateTime<Local>) -> Result<Backup, BackupError> {
	let base = stamp(at);
	let mut name = format!("initial_{base}.pak");
	let mut counter = 2_u32;

	while folder.join(&name).exists() {
		if counter > 10_000 {
			return Err(BackupError::InvalidName { name });
		}

		name = format!("initial_{base}-{counter}.pak");
		counter += 1;
	}

	let path = folder.join(&name);
	let size = archive::backup_file(source, &path)?;

	Ok(Backup {
		name,
		size,
		modified_ms: modified_ms_of(&path),
		path,
		dated: true,
	})
}

/// Создаёт датированную копию с текущим локальным временем.
pub fn create_now(source: &Path, folder: &Path) -> Result<Backup, BackupError> {
	create(source, folder, Local::now())
}

/// Копии в каталоге: `initial.pak` и `initial_*.pak`, новые сверху.
///
/// Чужие файлы и каталоги игнорируются; сортировка — по времени изменения
/// по убыванию, `initial.pak` всегда последним.
pub fn list(folder: &Path) -> Vec<Backup> {
	let Ok(entries) = fs::read_dir(folder) else {
		return Vec::new();
	};

	let mut result: Vec<Backup> = entries
		.flatten()
		.filter_map(|entry| {
			let path = entry.path();

			if !path.is_file() {
				return None;
			}

			let name = entry.file_name().to_str()?.to_owned();

			if !is_backup_name(&name) {
				return None;
			}

			let metadata = entry.metadata().ok()?;

			Some(Backup {
				dated: !name.eq_ignore_ascii_case("initial.pak"),
				name,
				size: metadata.len(),
				modified_ms: modified_ms(&metadata),
				path,
			})
		})
		.collect();

	result.sort_by(|left, right| {
		right
			.dated
			.cmp(&left.dated)
			.then_with(|| right.modified_ms.cmp(&left.modified_ms))
			.then_with(|| right.name.cmp(&left.name))
	});

	result
}

/// Копия по имени: проверяет имя и наличие файла.
pub fn find(folder: &Path, name: &str) -> Result<Backup, BackupError> {
	if !is_backup_name(name) {
		return Err(BackupError::InvalidName {
			name: name.to_owned(),
		});
	}

	let path = folder.join(name);

	if !path.is_file() {
		return Err(BackupError::Missing {
			name: name.to_owned(),
		});
	}

	let metadata =
		fs::metadata(&path).map_err(|source| BackupError::Archive(ArchiveError::Io(source)))?;

	Ok(Backup {
		dated: !name.eq_ignore_ascii_case("initial.pak"),
		name: name.to_owned(),
		size: metadata.len(),
		modified_ms: modified_ms(&metadata),
		path,
	})
}

/// Проверяет структуру копии до замены архива: читается central directory.
pub fn validate(backup: &Backup) -> Result<(), BackupError> {
	sxmle_storage::zip::read_entries(&backup.path)
		.map(|_| ())
		.map_err(|error| BackupError::Archive(ArchiveError::from(error)))
}

/// Удаляет старейшие датированные копии сверх `keep`; `initial.pak` не трогает.
///
/// Возвращает удалённые пути и пути, которые удалить не удалось. `keep`
/// меньше единицы считается единицей: последнюю копию не удаляем.
pub fn prune(folder: &Path, keep: usize) -> (Vec<PathBuf>, Vec<PathBuf>) {
	let keep = keep.max(1);
	let dated: Vec<Backup> = list(folder).into_iter().filter(|copy| copy.dated).collect();
	let mut removed = Vec::new();
	let mut failed = Vec::new();

	for backup in dated.into_iter().skip(keep) {
		match fs::remove_file(&backup.path) {
			Ok(()) => removed.push(backup.path),
			Err(_) => failed.push(backup.path),
		}
	}

	(removed, failed)
}

/// Имя пригодно для восстановления: `initial.pak` или `initial_*.pak`, без путей.
pub fn is_backup_name(name: &str) -> bool {
	if name.is_empty() || name.contains(['/', '\\', ':', '\0']) || name.contains("..") {
		return false;
	}

	let lower = name.to_ascii_lowercase();

	lower.starts_with("initial") && lower.ends_with(".pak")
}

/// Время изменения файла в миллисекундах UNIX.
fn modified_ms_of(path: &Path) -> u64 {
	fs::metadata(path)
		.map(|metadata| modified_ms(&metadata))
		.unwrap_or(0)
}

/// Время изменения метаданных в миллисекундах UNIX.
fn modified_ms(metadata: &fs::Metadata) -> u64 {
	metadata
		.modified()
		.ok()
		.and_then(|time| time.duration_since(UNIX_EPOCH).ok())
		.map(|duration| {
			duration
				.as_secs()
				.saturating_mul(1_000)
				.saturating_add(u64::from(duration.subsec_millis()))
		})
		.unwrap_or(0)
}

#[cfg(test)]
mod tests;
