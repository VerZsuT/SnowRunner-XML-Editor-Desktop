//! Выгрузка значений по умолчанию: формат v2, загрузка и поиск по файлу.
//!
//! Выгрузка собирается генератором (`defaults::generate`) из чистого архива
//! последней версии игры и встраивается в бинарник. Ключ файла — точное имя
//! записи архива (`DocumentInfo::archive_name`), селекторы — канонические пути
//! модели: индекс `[0]` не пишется. Версия игры в формате не хранится.

pub mod generate;

use std::collections::BTreeMap;
use std::io::Read;

use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use specta::Type;
use thiserror::Error;

use crate::documents::DocumentInfo;

/// Версия формата выгрузки, которую читает загрузчик.
pub const SCHEMA_VERSION: u32 = 2;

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
}

/// Выгрузка целиком: метаданные и значения файлов по `archive_name`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Store {
	/// Метаданные сборки.
	meta: Meta,
	/// Значения файлов.
	files: BTreeMap<String, FileDefaults>,
}

impl Store {
	/// Новая выгрузка из готовых частей; нужна генератору.
	pub fn new(meta: Meta, files: BTreeMap<String, FileDefaults>) -> Self {
		Self { meta, files }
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

		if files != self.meta.files || fields != self.meta.fields {
			return Err(DefaultsError::Counts {
				files,
				meta_files: self.meta.files,
				fields,
				meta_fields: self.meta.fields,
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
		"состав выгрузки не совпал с метаданными: файлов {files} из {meta_files}, значений {fields} из {meta_fields}"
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
	},
}

#[cfg(test)]
mod tests;
