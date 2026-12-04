//! Сборка выгрузки значений по умолчанию из чистого архива игры.
//!
//! Генератор — офлайн-утилита: он читает original `initial.pak`, классифицирует
//! записи по видам документов, собирает поля редактора по правилам
//! `sxmle_domain::game::editable` и отдаёт готовую выгрузку формата v2.
//! Версия игры не учитывается: выгрузка собирается из последней доступной.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use sxmle_domain::game::editable;
use sxmle_domain::xml::{XmlDocument, XmlError, parse_bytes};
use sxmle_storage::zip::{ZipArchive, ZipError};
use thiserror::Error;

use super::{FileDefaults, Meta, SCHEMA_VERSION, Store};
use crate::action_baselines::ActionBaseline;
use crate::archive::{ArchiveError, EDITED_MARKER};
use crate::documents::DocumentKind;
use crate::editable::rules;
use crate::integrity;

/// Виды документов, которые попадают в выгрузку.
const KINDS: [DocumentKind; 8] = [
	DocumentKind::Truck,
	DocumentKind::Trailer,
	DocumentKind::Addon,
	DocumentKind::Engines,
	DocumentKind::Gearboxes,
	DocumentKind::Suspensions,
	DocumentKind::Wheels,
	DocumentKind::Winches,
];

/// Число файлов и значений одного вида.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KindStats {
	/// Сколько файлов вида попало в выгрузку.
	pub files: u64,
	/// Сколько значений вида попало в выгрузку.
	pub fields: u64,
}

/// Итоги сборки выгрузки.
#[derive(Debug, Clone)]
pub struct Build {
	/// Готовая выгрузка.
	pub store: Store,
	/// Состав по видам документов.
	pub kinds: BTreeMap<&'static str, KindStats>,
	/// Сколько файлов одиночных колёс пропущено.
	pub skipped_wheels: u64,
	/// Правила, для которых во всём архиве не нашлось ни одного значения.
	pub rules_without_values: Vec<String>,
}

impl Build {
	/// Компактный JSON выгрузки: только `meta` и `files`.
	pub fn to_json(&self) -> Result<Vec<u8>, GenerateError> {
		self.store.to_json().map_err(GenerateError::Defaults)
	}
}

/// Ошибка сборки выгрузки.
#[derive(Debug, Error)]
pub enum GenerateError {
	/// Архив не найден.
	#[error("архив не найден: {}", path.display())]
	ArchiveNotFound {
		/// Путь архива.
		path: PathBuf,
	},

	/// Архив не читается как zip.
	#[error(transparent)]
	Zip(#[from] ZipError),

	/// Архив пересобран редактором 1.x: это не чистый оригинал.
	#[error("в архиве есть маркер старого редактора: {0}; нужен чистый оригинал")]
	Edited(String),

	/// Отпечаток исходного архива не посчитан.
	#[error(transparent)]
	Archive(#[from] ArchiveError),

	/// Запись архива не прочитана.
	#[error("ошибка чтения записи {name}: {source}")]
	Entry {
		/// Имя записи.
		name: String,
		/// Ошибка zip-слоя.
		#[source]
		source: ZipError,
	},

	/// XML файла, подлежащего обработке, не разобрался.
	#[error("ошибка разбора XML {name}: {source}")]
	Xml {
		/// Имя записи.
		name: String,
		/// Ошибка разбора.
		#[source]
		source: XmlError,
	},

	/// В архиве нет ни одного файла с редактируемыми параметрами.
	#[error("в архиве не найдено файлов с редактируемыми параметрами")]
	NoFiles,

	/// В архиве нет ни одного значения.
	#[error("в архиве не найдено значений редактируемых параметров")]
	NoValues,

	/// Системное время недоступно.
	#[error("системное время недоступно: {0}")]
	Time(String),

	/// Готовая выгрузка не сериализовалась.
	#[error(transparent)]
	Defaults(#[from] super::DefaultsError),
}

/// Собирает выгрузку из архива игры.
pub fn build(archive: &Path) -> Result<Build, GenerateError> {
	if !archive.is_file() {
		return Err(GenerateError::ArchiveNotFound {
			path: archive.to_path_buf(),
		});
	}

	let zip = ZipArchive::open(archive)?;

	if let Some(marker) = edited_marker(zip.entries().iter().map(|entry| entry.name.as_str())) {
		return Err(GenerateError::Edited(marker.to_owned()));
	}

	let fingerprint = integrity::compute(archive)?;
	let mut files: BTreeMap<String, FileDefaults> = BTreeMap::new();
	let mut baselines: BTreeMap<String, ActionBaseline> = BTreeMap::new();
	let mut kinds: BTreeMap<&'static str, KindStats> = BTreeMap::new();
	let mut usage: BTreeMap<&'static str, Vec<bool>> = KINDS
		.iter()
		.map(|kind| (kind_name(*kind), vec![false; rule_count(*kind)]))
		.collect();
	let mut skipped_wheels = 0_u64;

	for entry in zip.entries() {
		if entry.is_directory() {
			continue;
		}

		let Some(kind) = classify(&entry.name) else {
			continue;
		};

		let bytes = zip.read(entry).map_err(|source| GenerateError::Entry {
			name: entry.name.clone(),
			source,
		})?;
		let document = parse_bytes(&bytes).map_err(|source| GenerateError::Xml {
			name: entry.name.clone(),
			source,
		})?;

		if !has_expected_root(kind, &document) {
			if kind == DocumentKind::Wheels {
				skipped_wheels += 1;
			}

			continue;
		}

		// Действия трака не выражаются значениями полей: у трака бывает один
		// кран, оба или ни одного. Базовое состояние запоминается отдельно,
		// в том числе для файла без редактируемых значений.
		if kind == DocumentKind::Truck {
			baselines.insert(entry.name.clone(), crate::actions::baseline(&document));
		}

		let Some(rules) = rules(kind) else {
			continue;
		};
		let name = kind_name(kind);
		let mut file = FileDefaults::new();

		for value in editable::collect(&document, rules) {
			let Some(text) = value.value else {
				continue;
			};

			if text.is_empty() {
				continue;
			}

			if let Some(index) = rules.iter().position(|rule| {
				rule.attribute == value.attribute && rule.path.matches(&value.selector)
			}) && let Some(seen) = usage.get_mut(name)
			{
				seen[index] = true;
			}

			file.entry(value.selector)
				.or_default()
				.insert(value.attribute, text);
		}

		if file.is_empty() {
			continue;
		}

		let fields: u64 = file
			.values()
			.map(|attributes| attributes.len() as u64)
			.sum();
		let stats = kinds.entry(name).or_default();

		stats.files += 1;
		stats.fields += fields;
		files.insert(entry.name.clone(), file);
	}

	if files.is_empty() {
		return Err(GenerateError::NoFiles);
	}

	let fields = files
		.values()
		.map(|file| {
			file.values()
				.map(|attributes| attributes.len() as u64)
				.sum::<u64>()
		})
		.sum::<u64>();

	if fields == 0 {
		return Err(GenerateError::NoValues);
	}

	let meta = Meta {
		schema_version: SCHEMA_VERSION,
		generated_at_unix: generated_at()?,
		source_name: archive
			.file_name()
			.and_then(|name| name.to_str())
			.unwrap_or_default()
			.to_owned(),
		source_size: fingerprint.size,
		source_central_crc: fingerprint.central_crc,
		source_entries: zip.entries().len() as u64,
		files: files.len() as u64,
		fields,
		actions: baselines.len() as u64,
	};

	Ok(Build {
		store: Store::new(meta, files, baselines),
		kinds,
		skipped_wheels,
		rules_without_values: unused_rules(&usage),
	})
}

/// Вид записи архива по её пути; `None` — запись не обрабатывается.
fn classify(name: &str) -> Option<DocumentKind> {
	let normalized = name.replace('/', "\\").to_lowercase();
	let segments: Vec<&str> = normalized
		.split('\\')
		.filter(|segment| !segment.is_empty())
		.collect();

	if segments.first() != Some(&"[media]") {
		return None;
	}

	if segments.contains(&"_templates") {
		return None;
	}

	let classes = match segments.get(1) {
		Some(&"classes") => segments.get(2..)?,
		Some(&"_dlc") => match segments.get(3) {
			Some(&"classes") => segments.get(4..)?,
			_ => return None,
		},
		_ => return None,
	};

	if classes.len() < 2 || !classes.last()?.ends_with(".xml") {
		return None;
	}

	let folder = classes[0];

	match folder {
		"trucks" => {
			if classes.len() == 2 {
				return Some(DocumentKind::Truck);
			}

			if classes[1] == "trailers" {
				return Some(DocumentKind::Trailer);
			}

			if classes[1] == "addons"
				|| classes[1..]
					.iter()
					.any(|segment| segment.ends_with("_tuning"))
			{
				return Some(DocumentKind::Addon);
			}

			None
		}
		"engines" if classes.len() == 2 => Some(DocumentKind::Engines),
		"gearboxes" if classes.len() == 2 => Some(DocumentKind::Gearboxes),
		"suspensions" if classes.len() == 2 => Some(DocumentKind::Suspensions),
		"winches" if classes.len() == 2 => Some(DocumentKind::Winches),
		"wheels" if classes.len() == 2 => Some(DocumentKind::Wheels),
		_ => None,
	}
}

/// Ожидаемый корневой элемент вида; для видов с правилами `any` не проверяется.
fn has_expected_root(kind: DocumentKind, document: &XmlDocument) -> bool {
	match kind {
		DocumentKind::Truck | DocumentKind::Trailer => document.element("Truck").is_some(),
		DocumentKind::Addon => document.element("TruckAddon").is_some(),
		DocumentKind::Wheels => document.element("TruckWheels").is_some(),
		_ => true,
	}
}

/// Имя записи старого маркера, если он есть в архиве.
fn edited_marker<'a>(names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
	names.into_iter().find(|name| {
		name.eq_ignore_ascii_case(EDITED_MARKER) || name.eq_ignore_ascii_case("edited.json")
	})
}

/// Русское имя вида для отчёта.
fn kind_name(kind: DocumentKind) -> &'static str {
	match kind {
		DocumentKind::Truck => "truck",
		DocumentKind::Trailer => "trailer",
		DocumentKind::Addon => "addon",
		DocumentKind::Engines => "engines",
		DocumentKind::Gearboxes => "gearboxes",
		DocumentKind::Suspensions => "suspensions",
		DocumentKind::Wheels => "wheels",
		DocumentKind::Winches => "winches",
		DocumentKind::Wheel => "wheel",
	}
}

/// Число правил вида.
fn rule_count(kind: DocumentKind) -> usize {
	rules(kind).map_or(0, |rules| rules.len())
}

/// Правила, не давшие ни одного значения во всём архиве.
fn unused_rules(usage: &BTreeMap<&'static str, Vec<bool>>) -> Vec<String> {
	let mut result = Vec::new();

	for kind in KINDS {
		let Some(rules) = rules(kind) else {
			continue;
		};
		let Some(seen) = usage.get(kind_name(kind)) else {
			continue;
		};

		for (index, rule) in rules.iter().enumerate() {
			if !seen.get(index).copied().unwrap_or(false) {
				result.push(format!(
					"{}: {} ({})",
					kind_name(kind),
					rule.attribute,
					rule.label
				));
			}
		}
	}

	result
}

/// Секунды UNIX на момент сборки.
fn generated_at() -> Result<u64, GenerateError> {
	SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.map(|duration| duration.as_secs())
		.map_err(|error| GenerateError::Time(error.to_string()))
}

#[cfg(test)]
mod tests;
