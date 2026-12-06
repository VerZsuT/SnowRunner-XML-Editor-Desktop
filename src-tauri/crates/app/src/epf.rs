//! Обмен параметрами автомобилей через файлы `.epf`.
//!
//! Формат 4.0 хранит профиль автомобиля целиком: основной файл, связанные
//! документы и установленные аддоны. Плюс 3.0 читается как профиль без графа:
//! только основной файл и действия. Экспорт всегда пишет 4.0 и только
//! редактируемые поля таблицы (`sxmle_domain::game::editable`).
//!
//! Правки живут в памяти Rust, поэтому обмен идёт с деревом документа, а не с
//! файлом игры: пользователю не нужно сохранять документ перед экспортом.
//! Сценарии с графом живут в [`crate::graph`], а этот модуль остаётся чистым
//! форматом: чтение, запись, миграция, слияние и сканирование.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;
use sxmle_domain::game::editable::FieldRule;
use sxmle_domain::xml::{XmlDocument, resolve_mut};
use thiserror::Error;

use crate::actions::{self, ActionError, Crane, Trailer};
use crate::documents::{DocumentError, DocumentInfo, DocumentKind};

/// Версия формата `.epf`, которую пишет программа.
pub const VERSION: &str = "4.0";

/// Версия прежнего формата `.epf`: только читается и при экспорте переводится в 4.0.
pub const LEGACY_VERSION: &str = "3.0";

/// Имя файла, для которого доступен кран «Банан бандита».
const BANDIT_TRUCK: &str = "zikz_605r";

/// Сведения о файле внутри `.epf`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpfInfo {
	/// Имя файла без расширения.
	pub name: String,

	/// Файл является прицепом.
	pub is_trailer: bool,

	/// DLC источника.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub dlc: Option<String>,

	/// Мод источника: в файле ключ `mod`.
	#[serde(default, rename = "mod", skip_serializing_if = "Option::is_none")]
	pub mod_name: Option<String>,
}

/// Атрибуты одного узла: имя атрибута и значение.
pub type AttributeData = BTreeMap<String, Value>;

/// Атрибуты документа: путь узла и его атрибуты.
pub type SelectorData = BTreeMap<String, AttributeData>;

/// Состав данных `.epf`, который переносится.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EpfScope {
	/// Значения основного файла.
	pub main: bool,

	/// Связанные документы: двигатели, коробки, подвески, лебёдки, колёса.
	pub related: bool,

	/// Установленные аддоны.
	pub addons: bool,

	/// Действия основного трака.
	pub actions: bool,
}

impl Default for EpfScope {
	fn default() -> Self {
		Self {
			main: true,
			related: true,
			addons: true,
			actions: true,
		}
	}
}

impl EpfScope {
	/// Есть что переносить.
	pub fn any(self) -> bool {
		self.main || self.related || self.addons || self.actions
	}
}

/// Профиль автомобиля: основной файл, связанные документы и аддоны.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpfVehicle {
	/// Сведения об основном файле.
	pub info: EpfInfo,

	/// Момент экспорта профиля, RFC 3339 UTC; None — 3.0/старый файл.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub exported_at: Option<String>,

	/// Редактируемые атрибуты основного файла.
	#[serde(default, skip_serializing_if = "SelectorData::is_empty")]
	pub data: SelectorData,

	/// Данные доп. действий по идентификатору действия.
	#[serde(
		default,
		rename = "actionsData",
		skip_serializing_if = "BTreeMap::is_empty"
	)]
	pub actions_data: BTreeMap<String, Value>,

	/// Связанные документы автомобиля.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub related: Vec<EpfDocument>,

	/// Установленные аддоны автомобиля.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub addons: Vec<EpfDocument>,
}

/// Связанный документ или аддон внутри профиля автомобиля.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpfDocument {
	/// `engines`/`gearboxes`/`suspensions`/`winches`/`wheels`/`addon`.
	pub kind: DocumentKind,

	/// Имя файла без расширения.
	pub name: String,

	/// DLC источника: хранится для диагностики и точного пути.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub dlc: Option<String>,

	/// Мод источника: в файле ключ `mod`.
	#[serde(default, rename = "mod", skip_serializing_if = "Option::is_none")]
	pub mod_name: Option<String>,

	/// Имя записи архива: точное сопоставление при импорте.
	pub archive_name: String,

	/// Момент экспорта записи, RFC 3339 UTC.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub exported_at: Option<String>,

	/// Редактируемые атрибуты документа.
	#[serde(default, skip_serializing_if = "SelectorData::is_empty")]
	pub data: SelectorData,
}

/// Файл `.epf` версии 4.0.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpfFile {
	/// Версия формата.
	pub version: String,

	/// Профили автомобилей.
	#[serde(default)]
	pub vehicles: Vec<EpfVehicle>,
}

/// Запись автомобиля внутри файла `.epf` для списка импорта/экспорта.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EpfScanEntry {
	/// Имя файла автомобиля без расширения.
	pub name: String,

	/// Файл является прицепом.
	pub is_trailer: bool,

	/// DLC источника.
	pub dlc: Option<String>,

	/// Мод источника.
	pub mod_name: Option<String>,

	/// Дата экспорта профиля, RFC 3339 UTC; None — 3.0/старый файл.
	pub exported_at: Option<String>,

	/// Сколько путей основного файла записано.
	pub selectors: u32,

	/// Сколько атрибутов основного файла записано.
	pub attributes: u32,

	/// Сколько блоков действий записано.
	pub actions: u32,

	/// Сколько записей связанных документов с данными.
	pub related: u32,

	/// Сколько записей аддонов с данными.
	pub addons: u32,
}

/// Прочитанный файл `.epf` вместе с записями.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EpfScanFile {
	/// Путь файла.
	pub path: String,

	/// Имя файла для показа в интерфейсе.
	pub name: String,

	/// Версия формата; None — файл не прочитан.
	pub version: Option<String>,

	/// Ошибка чтения файла: остальные файлы не прерываются.
	pub error: Option<String>,

	/// Записи автомобилей файла.
	pub entries: Vec<EpfScanEntry>,
}

/// Итог сканирования выбранных файлов `.epf`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EpfScanReport {
	/// Прочитанные файлы в порядке выбора.
	pub files: Vec<EpfScanFile>,
}

/// Затронутый документ: нужен редактору для синхронизации сессий.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EpfDocumentReport {
	/// Сведения о документе после импорта.
	pub info: DocumentInfo,

	/// Сколько редактируемых атрибутов записано.
	pub attributes: u32,

	/// Сколько действий записано.
	pub actions: u32,
}

/// Отчёт об экспорте параметров.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EpfExportReport {
	/// Путь файла `.epf`.
	pub path: String,

	/// Сколько узлов основного файла записано.
	pub selectors: u32,

	/// Сколько атрибутов основного файла записано.
	pub attributes: u32,

	/// Сколько блоков действий записано.
	pub actions: u32,

	/// Сколько записей связанных документов записано.
	pub related: u32,

	/// Сколько записей аддонов записано.
	pub addons: u32,

	/// Сколько связанных документов не удалось открыть.
	pub missing_related: u32,

	/// Сколько аддонов не удалось открыть.
	pub missing_addons: u32,
}

/// Отчёт об импорте одного профиля.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EpfImportReport {
	/// Путь файла `.epf`.
	pub path: String,

	/// Сколько редактируемых атрибутов применено.
	pub attributes: u32,

	/// Сколько действий применено.
	pub actions: u32,

	/// Сколько значений пропущено: нередактируемое, нет узла, не скаляр.
	pub skipped: u32,

	/// Сколько записей связанных документов применено.
	pub related: u32,

	/// Сколько записей аддонов применено.
	pub addons: u32,

	/// Сколько связанных документов не найдено у цели.
	pub missing_related: u32,

	/// Сколько аддонов не найдено у цели.
	pub missing_addons: u32,

	/// Сколько записей пропущено из-за более старой/равной даты.
	pub shared: u32,

	/// Сколько записей применено повторно более свежей датой.
	pub overridden: u32,

	/// Версия основного документа после импорта.
	pub revision: u32,

	/// Есть несохранённые правки.
	pub dirty: bool,

	/// Изменённые документы графа.
	pub documents: Vec<EpfDocumentReport>,
}

/// Неудачный автомобиль в пакетной операции.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EpfImportFailure {
	/// Имя автомобиля.
	pub name: String,

	/// Сообщение об ошибке.
	pub message: String,
}

/// Запись автомобиля для пакетного импорта.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EpfImportItem {
	/// Путь файла `.epf`.
	pub path: String,

	/// Имя автомобиля без расширения.
	pub name: String,

	/// Вид документа.
	pub kind: DocumentKind,

	/// Мод источника.
	pub mod_name: Option<String>,
}

/// Запись автомобиля для пакетного экспорта.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EpfExportItem {
	/// Имя автомобиля без расширения.
	pub name: String,

	/// Вид документа.
	pub kind: DocumentKind,

	/// Мод источника.
	pub mod_name: Option<String>,
}

/// Отчёт пакетного импорта.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EpfImportManyReport {
	/// Сколько автомобилей импортировано.
	pub imported: u32,

	/// Сколько автомобилей не дали изменений.
	pub unchanged: u32,

	/// Сколько редактируемых атрибутов применено.
	pub attributes: u32,

	/// Сколько действий применено.
	pub actions: u32,

	/// Сколько значений пропущено.
	pub skipped: u32,

	/// Сколько записей связанных документов применено.
	pub related: u32,

	/// Сколько записей аддонов применено.
	pub addons: u32,

	/// Сколько связанных документов не найдено.
	pub missing_related: u32,

	/// Сколько аддонов не найдено.
	pub missing_addons: u32,

	/// Сколько записей пропущено из-за даты.
	pub shared: u32,

	/// Сколько записей применено повторно более свежей датой.
	pub overridden: u32,

	/// Операция отменена.
	pub cancelled: bool,

	/// Имя созданной копии архива, если она понадобилась.
	pub backup: Option<String>,

	/// Ошибки отдельных автомобилей.
	pub errors: Vec<EpfImportFailure>,
}

/// Отчёт пакетного экспорта.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EpfExportManyReport {
	/// Путь файла `.epf`.
	pub path: String,

	/// Сколько автомобилей экспортировано.
	pub exported: u32,

	/// Сколько узлов основных файлов записано.
	pub selectors: u32,

	/// Сколько атрибутов основных файлов записано.
	pub attributes: u32,

	/// Сколько блоков действий записано.
	pub actions: u32,

	/// Сколько записей связанных документов записано.
	pub related: u32,

	/// Сколько записей аддонов записано.
	pub addons: u32,

	/// Сколько связанных документов не удалось открыть.
	pub missing_related: u32,

	/// Сколько аддонов не удалось открыть.
	pub missing_addons: u32,

	/// Операция отменена.
	pub cancelled: bool,

	/// Ошибки отдельных автомобилей.
	pub errors: Vec<EpfImportFailure>,
}

/// Ошибка обмена параметрами.
#[derive(Debug, Error)]
pub enum EpfError {
	/// Файл не прочитан.
	#[error("не удалось прочитать файл {}: {source}", path.display())]
	Read {
		/// Путь файла.
		path: PathBuf,
		/// Ошибка ввода-вывода.
		#[source]
		source: io::Error,
	},

	/// Файл не записан.
	#[error("не удалось записать файл {}: {source}", path.display())]
	Write {
		/// Путь файла.
		path: PathBuf,
		/// Ошибка ввода-вывода.
		#[source]
		source: io::Error,
	},

	/// Содержимое файла не является корректным JSON нужной формы.
	#[error("ошибка формата .epf: {0}")]
	Json(#[from] serde_json::Error),

	/// Версия файла не поддерживается.
	#[error("версия файла .epf {0} не поддерживается")]
	Version(String),

	/// В файле нет параметров для этого документа.
	#[error("в файле .epf нет параметров для {0}")]
	Missing(String),

	/// Документ не является файлом трака или прицепа.
	#[error("документ не является файлом трака или прицепа")]
	NotVehicle,

	/// Не выбран ни один набор данных `.epf`.
	#[error("не выбран ни один набор данных .epf")]
	EmptyScope,

	/// Действие с аддонами не применимо.
	#[error(transparent)]
	Action(#[from] ActionError),

	/// Ошибка реестра открытых документов.
	#[error("{0}")]
	Document(String),
}

impl From<DocumentError> for EpfError {
	fn from(error: DocumentError) -> Self {
		Self::Document(error.to_string())
	}
}

/// Ключ профиля автомобиля в 4.0: имя, вид, DLC и мод через `|`.
///
/// Пустые `dlc`/`mod` дают пустые части ключа; ключи 3.0 (`<имя>_<источник>`)
/// строятся отдельно при миграции.
pub fn entry_key(info: &EpfInfo) -> String {
	format!(
		"{}|{}|{}|{}",
		info.name,
		info.is_trailer,
		info.dlc.as_deref().unwrap_or_default(),
		info.mod_name.as_deref().unwrap_or_default(),
	)
}

/// Сведения о документе в виде записи `.epf`.
pub(crate) fn info_for(info: &DocumentInfo) -> EpfInfo {
	EpfInfo {
		name: info.name.clone(),
		is_trailer: info.kind == DocumentKind::Trailer,
		dlc: info.dlc.clone(),
		mod_name: info.mod_name.clone(),
	}
}

/// Находит профиль для записи списка импорта: имя, вид и мод.
///
/// `EpfImportItem` не хранит DLC, поэтому пакетный импорт сопоставляет профиль
/// без него; при двух одинаковых профилях из разных источников берётся первый.
pub fn find_item<'a>(
	file: &'a EpfFile,
	name: &str,
	kind: DocumentKind,
	mod_name: Option<&str>,
) -> Option<&'a EpfVehicle> {
	let is_trailer = match kind {
		DocumentKind::Truck => false,
		DocumentKind::Trailer => true,
		_ => return None,
	};

	file.vehicles.iter().find(|vehicle| {
		vehicle.info.name == name
			&& vehicle.info.is_trailer == is_trailer
			&& vehicle.info.mod_name.as_deref() == mod_name
	})
}

/// Текущий момент для `exportedAt`: RFC 3339 UTC, секунды.
pub fn now_rfc3339() -> String {
	chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Сравнение дат: None/невалидная — самая старая; равные — не новее.
pub fn is_newer(candidate: Option<&str>, current: Option<&str>) -> bool {
	match (parse_date(candidate), parse_date(current)) {
		// Нет/невалидная дата — самая старая, равные — не новее.
		(None, _) => false,
		(Some(_), None) => true,
		(Some(candidate), Some(current)) => candidate > current,
	}
}

/// Разобранная дата в UTC; None/невалидная — None.
fn parse_date(value: Option<&str>) -> Option<chrono::DateTime<chrono::Utc>> {
	let value = value?;

	chrono::DateTime::parse_from_rfc3339(value)
		.ok()
		.map(|date| date.with_timezone(&chrono::Utc))
}

/// Разрешено ли поле правилами вида документа.
pub fn allows(rules: &[FieldRule], selector: &str, attribute: &str) -> bool {
	rules
		.iter()
		.any(|rule| rule.attribute == attribute && rule.path.matches(selector))
}

/// Собирает редактируемые поля одного документа.
pub fn collect_fields(document: &XmlDocument, kind: DocumentKind) -> SelectorData {
	let Some(rules) = crate::editable::rules(kind) else {
		return SelectorData::new();
	};
	let mut data = SelectorData::new();

	for field in sxmle_domain::game::editable::collect(document, rules) {
		let Some(value) = field.value else {
			continue;
		};

		data.entry(field.selector)
			.or_default()
			.insert(field.attribute, Value::String(value));
	}

	data
}

/// Применяет `data` к документу; возвращает (применено, пропущено).
///
/// Нередактируемые правила вида документа пропускаются: импорт старого файла
/// не переносит скрытые поля. Отсутствующий узел и нескалярное значение тоже
/// считаются пропущенными; совпавшее значение правкой не считается.
pub fn apply_fields(
	document: &mut XmlDocument,
	kind: DocumentKind,
	data: &SelectorData,
) -> (u32, u32) {
	let Some(rules) = crate::editable::rules(kind) else {
		return (0, count_attributes(data));
	};
	let mut applied = 0_u32;
	let mut skipped = 0_u32;

	for (selector, values) in data {
		for (attribute, value) in values {
			if !allows(rules, selector, attribute) {
				skipped += 1;

				continue;
			}

			let Ok(element) = resolve_mut(document, selector) else {
				skipped += 1;

				continue;
			};
			let Some(value) = scalar(value) else {
				skipped += 1;

				continue;
			};

			// Совпадающее значение не считается правкой: импорт того же
			// файла не должен помечать документ изменённым.
			if element.attr_value(attribute).as_deref() != Some(value.as_str()) {
				element.set_attr_value(attribute, value);
				applied += 1;
			}
		}
	}

	(applied, skipped)
}

/// Читает файл `.epf` версии 4.0 или 3.0.
pub fn read(path: &Path) -> Result<EpfFile, EpfError> {
	read_with_version(path).map(|(_, file)| file)
}

/// Читает файл вместе с его исходной версией: нужно списку импорта, чтобы
/// показать предупреждение о 3.0.
fn read_with_version(path: &Path) -> Result<(String, EpfFile), EpfError> {
	let bytes = fs::read(path).map_err(|source| EpfError::Read {
		path: path.to_path_buf(),
		source,
	})?;
	let version = version_of(&bytes)?;
	let file = parse_file(&bytes, &version)?;

	Ok((version, file))
}

/// Читает существующий файл `.epf`; отсутствующий даёт пустой файл 4.0.
///
/// Файл неизвестной версии заменяется пустым 4.0: это старый формат, который
/// программа не обязана сохранять. Битый JSON — ошибка: молча терять файл
/// нельзя.
pub fn read_optional(path: &Path) -> Result<EpfFile, EpfError> {
	let bytes = match fs::read(path) {
		Ok(bytes) => bytes,
		Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(empty_file()),
		Err(source) => {
			return Err(EpfError::Read {
				path: path.to_path_buf(),
				source,
			});
		}
	};
	let version = version_of(&bytes)?;

	match parse_file(&bytes, &version) {
		Ok(file) => Ok(file),
		Err(EpfError::Version(_)) => Ok(empty_file()),
		Err(error) => Err(error),
	}
}

/// Пустой файл 4.0.
fn empty_file() -> EpfFile {
	EpfFile {
		version: VERSION.to_owned(),
		vehicles: Vec::new(),
	}
}

/// Пишет файл `.epf` атомарно.
pub fn write_file(path: &Path, file: &EpfFile) -> Result<(), EpfError> {
	let bytes = serde_json::to_vec_pretty(file)?;

	sxmle_storage::fs::write_atomic(path, &bytes).map_err(|source| EpfError::Write {
		path: path.to_path_buf(),
		source,
	})
}

/// Метаданные файла `.epf` для кэша разбора между сканированием и импортом.
///
/// Файл считается тем же, если совпали размер и время изменения: полного
/// хэша не считаем, повторное чтение всё равно дешевле разбора на больших
/// файлах, а кэш живёт не дольше одной операции обмена.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EpfMeta {
	/// Размер файла в байтах.
	pub len: u64,

	/// Время изменения файла.
	pub modified: Option<std::time::SystemTime>,
}

/// Метаданные файла `.epf`; None — файл не читается.
pub fn meta(path: &Path) -> Option<EpfMeta> {
	let metadata = fs::metadata(path).ok()?;

	Some(EpfMeta {
		len: metadata.len(),
		modified: metadata.modified().ok(),
	})
}

/// Читает файлы `.epf`; ошибка одного файла не прерывает остальные.
pub fn scan(paths: &[PathBuf]) -> EpfScanReport {
	scan_with(paths, |_, _| {})
}

/// Читает файлы `.epf` и отдаёт каждый успешно разобранный файл вызывающему.
///
/// Нужен кэшу между `scan_epf` и `import_epf_many`: список показывает записи,
/// а импорт забирает уже разобранные файлы, если они не изменились.
pub fn scan_with(paths: &[PathBuf], mut parsed: impl FnMut(&Path, &EpfFile)) -> EpfScanReport {
	let mut files = Vec::with_capacity(paths.len());

	for path in paths {
		let mut scanned = EpfScanFile {
			path: path.to_string_lossy().into_owned(),
			name: path
				.file_name()
				.map(|name| name.to_string_lossy().into_owned())
				.unwrap_or_else(|| path.to_string_lossy().into_owned()),
			version: None,
			error: None,
			entries: Vec::new(),
		};

		match read_with_version(path) {
			Ok((version, file)) => {
				scanned.version = Some(version);
				scanned.entries = scan_entries(&file);
				parsed(path, &file);
			}
			Err(EpfError::Version(version)) => {
				scanned.error = Some(format!("версия файла .epf {version} не поддерживается"));
				scanned.version = Some(version);
			}
			Err(error) => scanned.error = Some(error.to_string()),
		}

		files.push(scanned);
	}

	EpfScanReport { files }
}

/// Записи профилей без дублей по ключу.
fn scan_entries(file: &EpfFile) -> Vec<EpfScanEntry> {
	let mut entries = Vec::with_capacity(file.vehicles.len());
	let mut seen = BTreeSet::new();

	for vehicle in &file.vehicles {
		if !seen.insert(entry_key(&vehicle.info)) {
			continue;
		}

		entries.push(EpfScanEntry {
			name: vehicle.info.name.clone(),
			is_trailer: vehicle.info.is_trailer,
			dlc: vehicle.info.dlc.clone(),
			mod_name: vehicle.info.mod_name.clone(),
			exported_at: vehicle.exported_at.clone(),
			selectors: vehicle.data.len() as u32,
			attributes: count_attributes(&vehicle.data),
			actions: vehicle.actions_data.len() as u32,
			related: count_documents(&vehicle.related),
			addons: count_documents(&vehicle.addons),
		});
	}

	entries
}

/// Сколько записей связанных документов/аддонов содержат данные.
fn count_documents(records: &[EpfDocument]) -> u32 {
	records
		.iter()
		.filter(|record| !record.data.is_empty())
		.count() as u32
}

/// Сколько атрибутов во всех путях.
fn count_attributes(data: &SelectorData) -> u32 {
	data.values().map(|values| values.len() as u32).sum()
}

/// Обновляет профиль автомобиля выбранными разделами; чужие профили не трогает.
///
/// Для невыбранных разделов сохраняются прежние значения профиля (если он уже
/// был в файле): частичный экспорт не делает старые даты свежими. Дубликаты
/// ключа профиля схлопываются в один, порядок остальных не меняется.
pub fn merge(file: &mut EpfFile, mut vehicle: EpfVehicle, scope: EpfScope) {
	file.version = VERSION.to_owned();
	normalize_exported(&mut vehicle, scope);

	let key = entry_key(&vehicle.info);
	let mut position = None;
	let mut vehicles = Vec::with_capacity(file.vehicles.len() + 1);

	for existing in std::mem::take(&mut file.vehicles) {
		if entry_key(&existing.info) != key {
			vehicles.push(existing);
		} else if position.is_none() {
			position = Some(vehicles.len());
			vehicles.push(existing);
		}
	}

	if let Some(position) = position {
		let existing = std::mem::replace(&mut vehicles[position], vehicle);

		if !scope.main {
			vehicles[position].data = existing.data;
		}

		if !scope.related {
			vehicles[position].related = existing.related;
		}

		if !scope.addons {
			vehicles[position].addons = existing.addons;
		}

		if !scope.actions {
			vehicles[position].actions_data = existing.actions_data;
		}
	} else {
		vehicles.push(vehicle);
	}

	file.vehicles = vehicles;
}

/// Фильтрует разделы экспортируемого профиля правилами редактируемых полей.
fn normalize_exported(vehicle: &mut EpfVehicle, scope: EpfScope) {
	if scope.main {
		let kind = if vehicle.info.is_trailer {
			DocumentKind::Trailer
		} else {
			DocumentKind::Truck
		};

		normalize_data(&mut vehicle.data, kind);
	}

	if scope.related {
		normalize_documents(&mut vehicle.related);
	}

	if scope.addons {
		normalize_documents(&mut vehicle.addons);
	}
}

/// Оставляет записи с непустыми редактируемыми данными допустимого вида.
fn normalize_documents(records: &mut Vec<EpfDocument>) {
	records.retain_mut(|record| {
		if !is_graph_kind(record.kind) {
			return false;
		}

		normalize_data(&mut record.data, record.kind);

		!record.data.is_empty()
	});
}

/// Оставляет только разрешённые атрибуты; пустые пути удаляются.
fn normalize_data(data: &mut SelectorData, kind: DocumentKind) {
	let Some(rules) = crate::editable::rules(kind) else {
		data.clear();

		return;
	};

	data.retain(|selector, values| {
		values.retain(|attribute, _| allows(rules, selector, attribute));

		!values.is_empty()
	});
}

/// Вид документа допустим в графе профиля.
fn is_graph_kind(kind: DocumentKind) -> bool {
	matches!(
		kind,
		DocumentKind::Engines
			| DocumentKind::Gearboxes
			| DocumentKind::Suspensions
			| DocumentKind::Winches
			| DocumentKind::Wheels
			| DocumentKind::Addon
	)
}

/// Версия формата из JSON без полного разбора.
fn version_of(bytes: &[u8]) -> Result<String, EpfError> {
	#[derive(Deserialize)]
	struct VersionProbe {
		version: String,
	}

	Ok(serde_json::from_slice::<VersionProbe>(bytes)?.version)
}

/// Разбирает файл версии 4.0/3.0 и чистит недопустимые записи графа.
fn parse_file(bytes: &[u8], version: &str) -> Result<EpfFile, EpfError> {
	match version {
		VERSION => {
			let mut file: EpfFile = serde_json::from_slice(bytes)?;

			sanitize(&mut file);

			Ok(file)
		}
		LEGACY_VERSION => {
			let legacy: EpfFileV3 = serde_json::from_slice(bytes)?;

			Ok(migrate(legacy))
		}
		other => Err(EpfError::Version(other.to_owned())),
	}
}

/// Убирает из графа записи видов, которые в профиль не входят.
fn sanitize(file: &mut EpfFile) {
	for vehicle in &mut file.vehicles {
		vehicle.related.retain(|record| is_graph_kind(record.kind));
		vehicle.addons.retain(|record| is_graph_kind(record.kind));
	}
}

/// Файл 3.0: плоские ключи `data` и `actionsData`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpfFileV3 {
	/// Записи файлов.
	#[serde(default)]
	info: Vec<EpfInfo>,

	/// Атрибуты по ключу `<имя>_<источник>` и пути узла.
	#[serde(default)]
	data: BTreeMap<String, SelectorData>,

	/// Данные доп. действий по ключу и идентификатору действия.
	#[serde(default, rename = "actionsData")]
	actions_data: BTreeMap<String, BTreeMap<String, Value>>,
}

/// Переводит 3.0 в профили 4.0 без связанных документов и аддонов.
fn migrate(mut legacy: EpfFileV3) -> EpfFile {
	let mut vehicles = Vec::with_capacity(legacy.info.len());

	for info in legacy.info.drain(..) {
		let key = legacy_key(&info);
		let data = legacy.data.remove(&key).unwrap_or_default();
		let actions_data = legacy.actions_data.remove(&key).unwrap_or_default();

		vehicles.push(EpfVehicle {
			info,
			exported_at: None,
			data,
			actions_data,
			related: Vec::new(),
			addons: Vec::new(),
		});
	}

	EpfFile {
		version: VERSION.to_owned(),
		vehicles,
	}
}

/// Ключ записи 3.0: имя и источник (`dlc`/`mod`/`default`).
fn legacy_key(info: &EpfInfo) -> String {
	let source = info
		.dlc
		.as_deref()
		.filter(|value| !value.is_empty())
		.or(info.mod_name.as_deref().filter(|value| !value.is_empty()))
		.unwrap_or("default");

	format!("{}_{source}", info.name)
}

/// Доп. действия документа: прицепы, краны и «Банан бандита».
pub(crate) fn collect_actions(
	document: &XmlDocument,
	kind: DocumentKind,
	name: &str,
) -> BTreeMap<String, Value> {
	let mut actions_data = BTreeMap::new();

	if kind != DocumentKind::Truck {
		return actions_data;
	}

	let scout = actions::has_trailer(document, Trailer::Scout);
	let truck = actions::has_trailer(document, Trailer::Truck);

	if scout || truck {
		actions_data.insert(
			"trailers".to_owned(),
			serde_json::json!({ "hasScoutTrailer": scout, "hasTruckTrailer": truck }),
		);
	}

	let ru = actions::has_crane(document, Crane::Ru);
	let us = actions::has_crane(document, Crane::Us);

	if ru || us {
		actions_data.insert(
			"cranes".to_owned(),
			serde_json::json!({ "hasRUCrane": ru, "hasUSCrane": us }),
		);
	}

	if name == BANDIT_TRUCK {
		actions_data.insert(
			"bandit-crane".to_owned(),
			serde_json::json!({ "hasCrane": actions::has_bandit_crane(document) }),
		);
	}

	actions_data
}

/// Применяет доп. действия: только добавление недостающего.
pub(crate) fn apply_actions(
	document: &mut XmlDocument,
	kind: DocumentKind,
	name: &str,
	data: Option<&BTreeMap<String, Value>>,
) -> u32 {
	let Some(data) = data else {
		return 0;
	};

	if kind != DocumentKind::Truck {
		return 0;
	}

	let mut applied = 0;

	if let Some(trailers) = data.get("trailers") {
		if flag(trailers, "hasScoutTrailer")
			&& actions::set_trailer(document, Trailer::Scout, true).unwrap_or(false)
		{
			applied += 1;
		}

		if flag(trailers, "hasTruckTrailer")
			&& actions::set_trailer(document, Trailer::Truck, true).unwrap_or(false)
		{
			applied += 1;
		}
	}

	if let Some(cranes) = data.get("cranes") {
		if flag(cranes, "hasRUCrane")
			&& actions::set_crane(document, Crane::Ru, true).unwrap_or(false)
		{
			applied += 1;
		}

		if flag(cranes, "hasUSCrane")
			&& actions::set_crane(document, Crane::Us, true).unwrap_or(false)
		{
			applied += 1;
		}
	}

	if name == BANDIT_TRUCK
		&& let Some(bandit) = data.get("bandit-crane")
		&& flag(bandit, "hasCrane")
		&& actions::set_bandit_crane(document, true).unwrap_or(false)
	{
		applied += 1;
	}

	applied
}

/// Логическое поле действия.
fn flag(value: &Value, name: &str) -> bool {
	value.get(name).and_then(Value::as_bool).unwrap_or(false)
}

/// Скалярное значение атрибута: строка, число или логическое.
fn scalar(value: &Value) -> Option<String> {
	match value {
		Value::String(value) => Some(value.clone()),
		Value::Number(value) => Some(value.to_string()),
		Value::Bool(value) => Some(value.to_string()),
		_ => None,
	}
}

#[cfg(test)]
mod tests;
