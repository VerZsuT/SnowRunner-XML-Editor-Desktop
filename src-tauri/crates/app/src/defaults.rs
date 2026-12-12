//! Выгрузка значений по умолчанию: формат v3, загрузка и поиск по файлу.
//!
//! Выгрузка собирается генератором (`defaults::generate`) из чистого архива
//! последней версии игры и встраивается в бинарник. Ключ файла — точное имя
//! записи архива (`DocumentInfo::archive_name`), селекторы — канонические пути
//! модели: индекс `[0]` не пишется. Версия игры в формате не хранится.
//!
//! Кроме значений полей выгрузка хранит базовое состояние действий трака
//! (краны, прицепы и «Банан бандита»): у трака бывает один кран, оба или ни
//! одного, поэтому по одним значениям полей это состояние не восстановить.

pub mod generate;

use std::collections::BTreeMap;
use std::io::Read;

use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use specta::Type;
use thiserror::Error;

use crate::action_baselines::ActionBaseline;
use crate::documents::types::DocumentInfo;

/// Версия формата выгрузки, которую читает загрузчик.
pub const SCHEMA_VERSION: u32 = 3;

/// Значения одного файла: селектор → имя атрибута → значение.
pub type FileDefaults = BTreeMap<String, BTreeMap<String, String>>;

/// Значение по умолчанию для поля документа.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DefaultValue {
	/// Стабильный путь элемента.
	pub selector: String,
	/// Имя XML-атрибута.
	pub name: String,
	/// Значение атрибута.
	pub value: String,
}

impl DefaultValue {
	/// Значение по умолчанию поля.
	pub fn new(
		selector: impl Into<String>,
		name: impl Into<String>,
		value: impl Into<String>,
	) -> Self {
		Self {
			selector: selector.into(),
			name: name.into(),
			value: value.into(),
		}
	}
}

/// Метаданные выгрузки: отпечаток источника и контрольные суммы состава.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
	/// Версия формата; загрузчик принимает только [SCHEMA_VERSION].
	pub schema_version: u32,
	/// Секунды UNIX на момент сборки.
	pub generated_at_unix: u64,
	/// Имя исходного файла архива.
	pub source_name: String,
	/// Размер исходного архива в байтах.
	pub source_size: u64,
	/// CRC32 записей central directory исходного архива.
	pub source_central_crc: u32,
	/// Число записей в исходном архиве.
	pub source_entries: u64,
	/// Сколько файлов в выгрузке.
	pub files: u64,
	/// Сколько значений в выгрузке.
	pub fields: u64,
	/// Сколько траков получило базовое состояние действий.
	pub actions: u64,
}

/// Выгрузка целиком: метаданные, значения файлов и базовые действия траков.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Store {
	/// Метаданные сборки.
	meta: Meta,
	/// Значения файлов.
	files: BTreeMap<String, FileDefaults>,
	/// Базовое состояние действий по имени записи архива.
	actions: BTreeMap<String, ActionBaseline>,
}

impl Store {
	/// Новая выгрузка из готовых частей; нужна генератору.
	pub fn new(
		meta: Meta,
		files: BTreeMap<String, FileDefaults>,
		actions: BTreeMap<String, ActionBaseline>,
	) -> Self {
		Self {
			meta,
			files,
			actions,
		}
	}

	/// Читает выгрузку из сжатого ассета и проверяет формат.
	pub fn from_gz(bytes: &[u8]) -> Result<Self, DefaultsError> {
		let mut decoder = GzDecoder::new(bytes);
		let mut json = Vec::new();

		decoder.read_to_end(&mut json)?;

		Self::from_json(&json)
	}

	/// Читает выгрузку из JSON и проверяет формат.
	pub fn from_json(bytes: &[u8]) -> Result<Self, DefaultsError> {
		let store: Self = serde_json::from_slice(bytes)?;

		store.validate()?;

		Ok(store)
	}

	/// Метаданные выгрузки.
	pub fn meta(&self) -> &Meta {
		&self.meta
	}

	/// Все файлы выгрузки по `archive_name`.
	pub fn files(&self) -> &BTreeMap<String, FileDefaults> {
		&self.files
	}

	/// Базовые действия всех траков по `archive_name`.
	pub fn actions(&self) -> &BTreeMap<String, ActionBaseline> {
		&self.actions
	}

	/// Базовое состояние действий трака; `None` — файла нет в выгрузке.
	pub fn action(&self, info: &DocumentInfo) -> Option<ActionBaseline> {
		self.actions.get(&info.archive_name).copied()
	}

	/// Есть ли файл документа в выгрузке.
	pub fn contains(&self, info: &DocumentInfo) -> bool {
		self.files.contains_key(&info.archive_name)
	}

	/// Значения файла документа; пустая карта — файла в выгрузке нет.
	pub fn attributes(&self, info: &DocumentInfo) -> FileDefaults {
		self.files
			.get(&info.archive_name)
			.cloned()
			.unwrap_or_default()
	}

	/// Значения файла документа плоским списком.
	pub fn values(&self, info: &DocumentInfo) -> Vec<DefaultValue> {
		let Some(file) = self.files.get(&info.archive_name) else {
			return Vec::new();
		};

		file.iter()
			.flat_map(|(selector, attributes)| {
				attributes
					.iter()
					.map(|(name, value)| DefaultValue::new(selector.clone(), name, value))
			})
			.collect()
	}

	/// Компактный JSON выгрузки.
	pub fn to_json(&self) -> Result<Vec<u8>, DefaultsError> {
		serde_json::to_vec(self).map_err(DefaultsError::Json)
	}

	/// Проверяет версию формата и контрольные суммы состава.
	fn validate(&self) -> Result<(), DefaultsError> {
		if self.meta.schema_version != SCHEMA_VERSION {
			return Err(DefaultsError::SchemaVersion(self.meta.schema_version));
		}

		let files = self.files.len() as u64;
		let fields: u64 = self
			.files
			.values()
			.map(|file| {
				file.values()
					.map(|attributes| attributes.len() as u64)
					.sum::<u64>()
			})
			.sum();
		let actions = self.actions.len() as u64;

		if files != self.meta.files || fields != self.meta.fields || actions != self.meta.actions {
			return Err(DefaultsError::Counts {
				files,
				meta_files: self.meta.files,
				fields,
				meta_fields: self.meta.fields,
				actions,
				meta_actions: self.meta.actions,
			});
		}

		Ok(())
	}
}

/// Ошибка загрузки выгрузки.
#[derive(Debug, Error)]
pub enum DefaultsError {
	/// Сжатый ассет не распаковался.
	#[error("не удалось распаковать выгрузку: {0}")]
	Gzip(#[from] std::io::Error),

	/// JSON выгрузки не разобрался или не записался.
	#[error("не удалось разобрать выгрузку: {0}")]
	Json(#[from] serde_json::Error),

	/// Версия формата не поддерживается.
	#[error("неподдерживаемая версия формата выгрузки: {0}; ожидалась версия 2")]
	SchemaVersion(u32),

	/// Число файлов или значений не совпало с метаданными.
	#[error(
		"состав выгрузки не совпал с метаданными: файлов {files} из {meta_files}, значений {fields} из {meta_fields}, действий {actions} из {meta_actions}"
	)]
	Counts {
		/// Фактическое число файлов.
		files: u64,
		/// Число файлов из метаданных.
		meta_files: u64,
		/// Фактическое число значений.
		fields: u64,
		/// Число значений из метаданных.
		meta_fields: u64,
		/// Фактическое число траков с действиями.
		actions: u64,
		/// Число траков с действиями из метаданных.
		meta_actions: u64,
	},
}

#[cfg(test)]
mod tests;
