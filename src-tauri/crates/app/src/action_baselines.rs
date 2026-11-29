//! Снимки действий траков: краны, прицепы и «Банан бандита».
//!
//! Значения полей выгрузка игры знает, а действия — нет: у трака бывает один
//! кран, оба или ни одного, поэтому снять «второй кран» наугад нельзя. Перед
//! первой правкой действия запоминается снимок пяти переключателей, и сброс
//! возвращает именно его. Снимки живут в `jsons/action-baselines.json` и
//! ключуются именем записи архива: файл относится к конкретной версии игры,
//! после распаковки нового архива снимки очищаются.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;
use thiserror::Error;

/// Исходное состояние переключателей трака.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ActionBaseline {
	/// Установлен кран RU.
	pub crane_ru: bool,

	/// Установлен кран US.
	pub crane_us: bool,

	/// Установлен прицеп для скаута.
	pub trailer_scout: bool,

	/// Установлен обычный прицеп.
	pub trailer_truck: bool,

	/// Установлен «Банан бандита».
	pub bandit: bool,
}

/// Ошибка снимков действий.
#[derive(Debug, Error)]
pub enum BaselinesError {
	/// Файл снимков не записан.
	#[error("ошибка записи снимков действий {path}: {source}")]
	Write {
		/// Путь файла.
		path: PathBuf,

		/// Ошибка ввода-вывода.
		#[source]
		source: io::Error,
	},

	/// Снимки не сериализованы.
	#[error("ошибка сериализации снимков действий: {0}")]
	Serialize(#[from] serde_json::Error),
}

/// Снимки действий по имени записи архива.
#[derive(Debug)]
pub struct Baselines {
	/// Файл снимков.
	path: PathBuf,

	/// Снимки по имени записи архива.
	items: BTreeMap<String, ActionBaseline>,
}

impl Baselines {
	/// Читает файл; отсутствующий или битый файл даёт пустой набор.
	pub fn load(path: impl Into<PathBuf>) -> Self {
		let path = path.into();
		let items = read_json(&path).unwrap_or_default();

		Self { path, items }
	}

	/// Снимок файла.
	pub fn get(&self, archive_name: &str) -> Option<ActionBaseline> {
		self.items.get(archive_name).copied()
	}

	/// Запоминает снимок, если его ещё нет; true — запись добавлена.
	///
	/// Существующий снимок не перезаписывается: исходным считается состояние
	/// до самой первой правки, а не до текущей.
	pub fn remember(
		&mut self,
		archive_name: &str,
		baseline: ActionBaseline,
	) -> Result<bool, BaselinesError> {
		if self.items.contains_key(archive_name) {
			return Ok(false);
		}

		self.items.insert(archive_name.to_owned(), baseline);
		self.save()?;

		Ok(true)
	}

	/// Удаляет снимок; false — записи не было.
	pub fn remove(&mut self, archive_name: &str) -> Result<bool, BaselinesError> {
		if self.items.remove(archive_name).is_none() {
			return Ok(false);
		}

		self.save()?;

		Ok(true)
	}

	/// Удаляет все снимки: после распаковки нового архива игры.
	pub fn clear(&mut self) -> Result<usize, BaselinesError> {
		let removed = self.items.len();

		// Файл перезаписывается даже при пустом наборе: так битый файл
		// заменяется корректным пустым, а не остаётся на диске.
		self.items.clear();
		self.save()?;

		Ok(removed)
	}

	/// Записывает снимки атомарно.
	fn save(&self) -> Result<(), BaselinesError> {
		let bytes = serde_json::to_vec_pretty(&self.items)?;

		if let Some(parent) = self.path.parent() {
			fs::create_dir_all(parent).map_err(|source| BaselinesError::Write {
				path: self.path.clone(),
				source,
			})?;
		}

		sxmle_storage::fs::write_atomic(&self.path, &bytes).map_err(|source| {
			BaselinesError::Write {
				path: self.path.clone(),
				source,
			}
		})
	}
}

/// Читает json-снимки; None при отсутствии или ошибке разбора.
fn read_json(path: &Path) -> Option<BTreeMap<String, ActionBaseline>> {
	let source = fs::read(path).ok()?;

	serde_json::from_slice(&source).ok()
}

#[cfg(test)]
mod tests;
