//! Общие типы реестра документов: вид документа, DTO, ошибки и учёт общих
//! связанных документов.
//!
//! Модуль лежит в основании `documents`: его импортируют сценарии `defaults`,
//! `epf`, `graph`, `editable`, `lists` и `changes`. Зависимость наружу —
//! [`EpfError`]: он стоит в варианте [`DocumentError::Epf`], в учёте
//! [`SharedTracker`] и в переводе ошибки [`DocumentError`] → [`EpfError`].

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use specta::Type;
use sxmle_domain::xml::{SelectorError, XmlError};
use thiserror::Error;

use crate::actions::ActionError;
use crate::epf::{EpfError, is_newer};
use crate::game::GameError;

/// Вид документа игры: определяет каталог внутри classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum DocumentKind {
	/// Трак.
	Truck,

	/// Прицеп.
	Trailer,

	/// Файл двигателей.
	Engines,

	/// Файл коробок передач.
	Gearboxes,

	/// Файл наборов подвесок.
	Suspensions,

	/// Файл лебёдок.
	Winches,

	/// Файл набора шин и дисков.
	Wheels,

	/// Файл одиночного колеса.
	Wheel,

	/// Аддон.
	Addon,
}

impl DocumentKind {
	/// Папка внутри classes.
	pub const fn folder(self) -> &'static str {
		match self {
			Self::Truck => "trucks",
			Self::Trailer => "trucks/trailers",
			Self::Engines => "engines",
			Self::Gearboxes => "gearboxes",
			Self::Suspensions => "suspensions",
			Self::Winches => "winches",
			Self::Wheels | Self::Wheel => "wheels",
			Self::Addon => "trucks/addons",
		}
	}
}

/// Сведения об открытом документе.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DocumentInfo {
	/// Идентификатор открытого документа.
	pub doc_id: String,

	/// Вид документа.
	pub kind: DocumentKind,

	/// Имя файла без расширения.
	pub name: String,

	/// Путь файла на диске.
	pub path: String,

	/// Имя записи архива, в которую файл попадает при сохранении.
	pub archive_name: String,

	/// DLC, из которого взят файл.
	pub dlc: Option<String>,

	/// Мод, из которого взят файл.
	pub mod_name: Option<String>,

	/// Версия документа: увеличивается каждой успешной мутацией и сбросом.
	pub revision: u32,

	/// Есть несохранённые правки.
	pub dirty: bool,
}

/// Сохранённая запись общего связанного документа.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedRecord {
	/// Ключ профиля авто, запись которого применена последней.
	pub vehicle: String,

	/// Дата записи, RFC 3339 UTC; None — самая старая.
	pub exported_at: Option<String>,
}

/// Учёт общих связанных документов на один пакет импорта.
///
/// Ключ — `docId`: сравнение идёт по фактическому документу, а не по имени,
/// поэтому один файл, открытый из двух авто, получает одну запись.
#[derive(Debug, Default)]
pub struct SharedTracker {
	/// Применённые записи по документам.
	entries: BTreeMap<String, SharedRecord>,
}

impl SharedTracker {
	/// Пустой учёт: первый пакет без конфликтов.
	pub fn new() -> Self {
		Self::default()
	}

	/// Можно ли применить запись: документ не встречался или дата новее.
	///
	/// None/невалидная дата считается самой старой, равные даты не новее:
	/// при равных/пустых датах побеждает первое выбранное авто.
	pub fn check(&self, doc_id: &str, exported_at: Option<&str>) -> bool {
		match self.entries.get(doc_id) {
			None => true,
			Some(current) => is_newer(exported_at, current.exported_at.as_deref()),
		}
	}

	/// Запоминает победившую запись.
	///
	/// Возвращает true, если прежняя запись была и её перезаписала более свежая;
	/// вызывается при любом совпадении, даже если значения не изменились.
	pub fn record(&mut self, doc_id: &str, vehicle: &str, exported_at: Option<&str>) -> bool {
		let record = SharedRecord {
			vehicle: vehicle.to_owned(),
			exported_at: exported_at.map(str::to_owned),
		};

		self.entries.insert(doc_id.to_owned(), record).is_some()
	}

	/// Сколько документов уже встречалось.
	pub fn len(&self) -> usize {
		self.entries.len()
	}

	/// Учёт пуст.
	pub fn is_empty(&self) -> bool {
		self.entries.is_empty()
	}
}

/// Результат мутации.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MutationResult {
	/// Документ, к которому применена мутация.
	pub doc_id: String,

	/// Новая версия документа.
	pub revision: u32,

	/// Путь затронутого элемента (для добавления и перемещения — новый).
	pub selector: String,

	/// Значение поля после мутации, если оно скалярное.
	pub value: Option<String>,

	/// Есть несохранённые правки: после мутации всегда true.
	pub dirty: bool,
}

/// Результат сброса параметров документа к значениям игры.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DefaultsReport {
	/// Документ, к которому применён сброс.
	pub doc_id: String,

	/// Версия документа после сброса: растёт только при изменениях.
	pub revision: u32,

	/// Есть несохранённые правки после сброса.
	pub dirty: bool,

	/// Сколько атрибутов записано новым значением.
	pub changed: u32,

	/// Сколько значений выгрузки относится к файлу; 0 — умолчаний нет.
	pub total: u32,

	/// Выгрузка v2 содержит файл: только тогда допустимо снять метку «изменён».
	pub authoritative: bool,
}

/// Результат сохранения документа.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SaveResult {
	/// Сохранённый документ.
	pub doc_id: String,

	/// Путь файла на диске.
	pub path: String,

	/// Сколько байт записано.
	pub bytes: f64,

	/// Версия документа на момент сохранения.
	pub revision: u32,
}

/// Сохранённый документ вместе с записанными байтами.
///
/// Байты нужны сценарию сохранения: обновление архива берёт их напрямую, а не
/// перечитывает только что записанный файл и не считает его CRC.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedDocument {
	/// Сведения о документе после сохранения (`dirty` уже снят).
	pub info: DocumentInfo,

	/// Записанные байты.
	pub bytes: Vec<u8>,
}

impl SavedDocument {
	/// Результат сохранения для интерфейса.
	pub fn result(&self) -> SaveResult {
		SaveResult {
			doc_id: self.info.doc_id.clone(),
			path: self.info.path.clone(),
			bytes: self.bytes.len() as f64,
			revision: self.info.revision,
		}
	}
}

/// Итог сброса действий к снимку.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ActionResetReport {
	/// Документ, к которому применён сброс.
	pub doc_id: String,

	/// Версия документа после сброса: растёт только при изменениях.
	pub revision: u32,

	/// Есть несохранённые правки после сброса.
	pub dirty: bool,

	/// Сколько переключателей изменено.
	pub changed: u32,

	/// Что не удалось вернуть (нет сокета, несовместимая версия файла).
	pub skipped: Vec<String>,

	/// Снимок существует: иначе сбрасывать действия не к чему.
	pub has_baseline: bool,
}

/// Ошибка работы с документами.
#[derive(Debug, Error)]
pub enum DocumentError {
	/// Документ с таким идентификатором не открыт.
	#[error("документ не открыт: {0}")]
	NotFound(String),

	/// Документ изменён и не сохранён: закрытие без force запрещено.
	#[error("документ изменён и не сохранён: {0}")]
	Dirty(String),

	/// Ожидаемая версия документа не совпадает с текущей.
	#[error("версия документа {doc_id} устарела: ожидалась {expected}, текущая {actual}")]
	StaleRevision {
		/// Документ.
		doc_id: String,
		/// Ожидаемая версия.
		expected: u32,
		/// Текущая версия.
		actual: u32,
	},

	/// Ошибка пути узла.
	#[error(transparent)]
	Selector(#[from] SelectorError),

	/// Ошибка записи XML.
	#[error(transparent)]
	Xml(#[from] XmlError),

	/// Файл не записан.
	#[error("ошибка записи файла {}: {source}", path.display())]
	Write {
		/// Путь файла.
		path: PathBuf,
		/// Ошибка ввода-вывода.
		#[source]
		source: io::Error,
	},

	/// Ошибка чтения файла игры.
	#[error(transparent)]
	Game(#[from] GameError),

	/// Действие с аддонами не применимо к документу.
	#[error(transparent)]
	Action(#[from] ActionError),

	/// Ошибка обмена параметрами `.epf`.
	#[error(transparent)]
	Epf(#[from] EpfError),
}

impl From<DocumentError> for EpfError {
	fn from(error: DocumentError) -> Self {
		Self::Document(error.to_string())
	}
}
