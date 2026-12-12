//! Реестр открытых документов: docId, revision, «грязные» правки и сохранение.
//!
//! Правки живут в памяти Rust (план, §7.5): каждый документ помнит версию
//! revision и признак dirty, мутации принимают ожидаемую версию и отклоняются
//! при расхождении, а на диск документ попадает только по команде сохранения —
//! в форматированном виде и в своей кодировке.
//!
//! Файлы шаблонов _templates читаются через TemplateCache: один файл за время
//! жизни реестра читается один раз, отсутствие файла тоже кэшируется.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use specta::Type;
use sxmle_domain::game::entities::Truck;
use sxmle_domain::game::inherit;
use sxmle_domain::game::templates::Templates;
use sxmle_domain::game::value::{self, FieldValue};
use sxmle_domain::xml::{
	Element, FormatPolicy, SelectorError, XmlDocument, XmlError, add_element as xml_add_element,
	ensure_path, move_element as xml_move_element, parse, parse_bytes,
	remove_element as xml_remove_element, resolve, resolve_mut, set_attr as xml_set_attr,
	set_text as xml_set_text,
};
use thiserror::Error;

use crate::action_baselines::ActionBaseline;
use crate::actions::{self, ActionError, Crane, Trailer};
use crate::defaults::FileDefaults;
use crate::epf::{self, EpfError, EpfExportReport, EpfImportReport, EpfScope};
use crate::game::{GameError, GameFiles};
use crate::graph::{self, SharedTracker};
use crate::perf::Phase;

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

/// Кэш разобранных файлов шаблонов _templates.
#[derive(Debug, Default)]
pub struct TemplateCache {
	/// Каталог шаблонов, которым принадлежит кэш.
	dir: PathBuf,
	/// Разобранные файлы; None — файла нет.
	items: HashMap<String, Option<Arc<XmlDocument>>>,
}

impl TemplateCache {
	/// Пустой кэш.
	pub fn new() -> Self {
		Self::default()
	}

	/// Задаёт каталог шаблонов; при смене каталога кэш сбрасывается.
	pub fn set_dir(&mut self, dir: &Path) {
		if self.dir != dir {
			self.dir = dir.to_path_buf();
			self.items.clear();
		}
	}

	/// Разобранный файл шаблонов по имени без расширения.
	pub fn document(&mut self, name: &str) -> Option<Arc<XmlDocument>> {
		if let Some(cached) = self.items.get(name) {
			return cached.clone();
		}

		let document = fs::read(self.dir.join(format!("{name}.xml")))
			.ok()
			.and_then(|bytes| parse_bytes(&bytes).ok())
			.map(Arc::new);
		let value = document.clone();

		self.items.insert(name.to_owned(), document);

		value
	}
}

/// Открытый документ: реальное дерево, эффективный вид, шаблоны и сведения.
#[derive(Debug)]
pub struct Document {
	/// Сведения о документе.
	info: DocumentInfo,
	/// Реальное дерево: оно сохраняется на диск и попадает в журнал.
	document: XmlDocument,
	/// Эффективный вид: предки `_parent` и развёрнутые шаблоны (только для чтения).
	view: XmlDocument,
	/// Эффективный вид построен; false — batch-документ без вида.
	view_built: bool,
	/// Слитые предки `_parent`: из них строится вид после каждой правки.
	parent_view: Option<XmlDocument>,
	/// Шаблоны `_templates` цепочки документов вместе с подключёнными файлами.
	templates: Option<Templates>,
}

impl Document {
	/// Сведения о документе.
	pub fn info(&self) -> &DocumentInfo {
		&self.info
	}

	/// Реальное дерево документа.
	pub fn document(&self) -> &XmlDocument {
		&self.document
	}

	/// Эффективный вид документа: унаследованные значения и шаблоны.
	///
	/// У batch-документов вид не строится: обращение к нему — ошибка
	/// разработчика (в debug ассертится, в release вернёт пустой вид).
	pub fn view(&self) -> &XmlDocument {
		debug_assert!(
			self.view_built,
			"{}: эффективный вид не построен (batch-документ)",
			self.info.archive_name
		);

		&self.view
	}

	/// Построен ли эффективный вид.
	pub fn view_built(&self) -> bool {
		self.view_built
	}

	/// Шаблоны документа.
	pub fn templates(&self) -> Option<&Templates> {
		self.templates.as_ref()
	}

	/// Пересобирает эффективный вид: слияние предков, затем шаблоны цепочки.
	fn reload_view(&mut self, files: &GameFiles, path: &Path, cache: &mut TemplateCache) {
		let chain = files.chain(path, &self.document);

		self.parent_view = if chain.len() > 1 {
			inherit::merge_all(&chain[..chain.len() - 1])
		} else {
			None
		};
		cache.set_dir(&files.dirs.templates);
		self.templates = Templates::from_documents_with(&chain, &mut |name| cache.document(name));
		self.view_built = true;
		self.rebuild_view();
	}

	/// Пересобирает вид после правки реального дерева.
	fn rebuild_view(&mut self) {
		self.view = match &self.parent_view {
			Some(parent) => inherit::merge_one(parent, &self.document),
			None => self.document.clone(),
		};

		if let Some(templates) = &self.templates {
			inherit::expand_templates(&mut self.view, templates);
		}
	}

	/// Учитывает мутацию: версия, признак правок и результат.
	fn mutated(&mut self, selector: &str, value: Option<String>) -> MutationResult {
		self.info.revision += 1;
		self.info.dirty = true;

		MutationResult {
			doc_id: self.info.doc_id.clone(),
			revision: self.info.revision,
			selector: selector.to_owned(),
			value,
			dirty: true,
		}
	}

	/// Результат действия: версия растёт только при изменении документа.
	fn action_result(&mut self, changed: bool, selector: &str) -> MutationResult {
		if changed {
			return self.mutated(selector, None);
		}

		MutationResult {
			doc_id: self.info.doc_id.clone(),
			revision: self.info.revision,
			selector: selector.to_owned(),
			value: None,
			dirty: self.info.dirty,
		}
	}
}

/// Реестр открытых документов.
#[derive(Debug, Default)]
pub struct Documents {
	/// Открытые документы по идентификатору.
	items: HashMap<String, Document>,
	/// Индекс открытых путей: путь файла на диске -> doc_id.
	paths: HashMap<PathBuf, String>,
	/// Кэш шаблонов.
	templates: TemplateCache,
	/// Несохранённые записи архива (`sxmle_write_entry`): живут рядом с
	/// документами и попадают в пересборку архива при сохранении.
	pending: PendingEntries,
	/// Счётчик идентификаторов.
	next_id: u64,
}

impl Documents {
	/// Пустой реестр.
	pub fn new() -> Self {
		Self::default()
	}

	/// Очищает реестр и кэш шаблонов.
	///
	/// Нужен после перечитывания архива: webview перезагружается, а Rust-реестр
	/// живёт дальше и иначе вернул бы старые деревья по тем же путям.
	pub fn clear(&mut self) {
		self.items.clear();
		self.paths.clear();
		self.templates = TemplateCache::new();
	}

	/// Открыт ли документ по точному пути файла.
	pub fn is_open(&self, path: &Path) -> bool {
		self.paths.contains_key(path)
	}

	/// Открывает документ по виду и имени файла без расширения.
	///
	/// Повторное открытие того же файла возвращает уже открытый документ:
	/// правки в памяти не теряются.
	pub fn open(
		&mut self,
		files: &GameFiles,
		kind: DocumentKind,
		name: &str,
	) -> Result<DocumentInfo, DocumentError> {
		let path = files
			.resolve(kind.folder(), name)
			.ok_or_else(|| GameError::NotFound(format!("{}/{name}.xml", kind.folder())))?;

		self.register(files, kind, name, &path, true)
	}

	/// Открывает документ без эффективного вида: для batch-сценариев обмена.
	///
	/// Вид (предки и шаблоны) не читается и не строится: импорт и экспорт
	/// работают по реальному дереву. Закрывать такие документы нужно до того,
	/// как их покажет редактор.
	pub fn open_raw(
		&mut self,
		files: &GameFiles,
		kind: DocumentKind,
		name: &str,
	) -> Result<DocumentInfo, DocumentError> {
		let path = files
			.resolve(kind.folder(), name)
			.ok_or_else(|| GameError::NotFound(format!("{}/{name}.xml", kind.folder())))?;

		self.register(files, kind, name, &path, false)
	}

	/// Открывает документ по пути внутри распакованных данных игры.
	///
	/// Путь приходит из списка аддонов: файлы лежат не только в trucks/addons,
	/// но и в <трак>_tuning, DLC и модах. Открыть можно только файл игры.
	pub fn open_at(
		&mut self,
		files: &GameFiles,
		kind: DocumentKind,
		path: &Path,
	) -> Result<DocumentInfo, DocumentError> {
		self.open_at_with(files, kind, path, true)
	}

	/// Вариант [`Documents::open_at`] без эффективного вида для batch-сценариев.
	pub fn open_at_raw(
		&mut self,
		files: &GameFiles,
		kind: DocumentKind,
		path: &Path,
	) -> Result<DocumentInfo, DocumentError> {
		self.open_at_with(files, kind, path, false)
	}

	/// Общая часть открытия по пути.
	fn open_at_with(
		&mut self,
		files: &GameFiles,
		kind: DocumentKind,
		path: &Path,
		build_view: bool,
	) -> Result<DocumentInfo, DocumentError> {
		if !files.is_game_file(path) {
			return Err(GameError::NotFound(path.display().to_string()).into());
		}

		let name = path
			.file_stem()
			.and_then(|stem| stem.to_str())
			.ok_or_else(|| GameError::NotFound(path.display().to_string()))?;

		self.register(files, kind, name, path, build_view)
	}

	/// Регистрирует документ; повторное открытие возвращает прежнюю запись.
	fn register(
		&mut self,
		files: &GameFiles,
		kind: DocumentKind,
		name: &str,
		path: &Path,
		build_view: bool,
	) -> Result<DocumentInfo, DocumentError> {
		if let Some(doc_id) = self.paths.get(path)
			&& let Some(existing) = self.items.get(doc_id)
		{
			return Ok(existing.info.clone());
		}

		let document = files.read_document(path)?;
		let (dlc, mod_name) = files.source_of(path);
		let info = DocumentInfo {
			doc_id: self.new_id(),
			kind,
			name: name.to_owned(),
			path: path.to_string_lossy().into_owned(),
			archive_name: files.archive_name(path),
			dlc,
			mod_name,
			revision: 0,
			dirty: false,
		};
		let mut entry = Document {
			info: info.clone(),
			document,
			view: XmlDocument::new(Element::new("_view")),
			view_built: false,
			parent_view: None,
			templates: None,
		};

		if build_view {
			self.templates.set_dir(&files.dirs.templates);

			let cache = &mut self.templates;

			entry.reload_view(files, path, cache);
		}

		self.paths.insert(path.to_path_buf(), info.doc_id.clone());
		self.items.insert(info.doc_id.clone(), entry);

		Ok(info)
	}

	/// Документ по идентификатору.
	pub fn get(&self, doc_id: &str) -> Result<&Document, DocumentError> {
		self.items
			.get(doc_id)
			.ok_or_else(|| DocumentError::NotFound(doc_id.to_owned()))
	}

	/// Модель трака из эффективного вида документа.
	///
	/// Читается вид, а не реальное дерево: таблица показывает унаследованные
	/// по `_parent` и шаблонам значения.
	pub fn truck(&self, doc_id: &str) -> Result<Truck, DocumentError> {
		let document = self.get(doc_id)?;
		let element = document.view().element("Truck").ok_or_else(|| {
			GameError::NotFound(format!("{}: элемент Truck", document.info().archive_name))
		})?;

		Ok(Truck::read(element, document.templates()))
	}

	/// Открытые документы в порядке идентификаторов.
	pub fn list(&self) -> Vec<DocumentInfo> {
		let mut items: Vec<DocumentInfo> = self
			.items
			.values()
			.map(|document| document.info.clone())
			.collect();

		items.sort_by(|left, right| left.doc_id.cmp(&right.doc_id));

		items
	}

	/// Документы с несохранёнными правками.
	pub fn dirty(&self) -> Vec<DocumentInfo> {
		let mut items: Vec<DocumentInfo> = self
			.items
			.values()
			.filter(|document| document.info.dirty)
			.map(|document| document.info.clone())
			.collect();

		items.sort_by(|left, right| left.doc_id.cmp(&right.doc_id));

		items
	}

	/// Закрывает документ; изменённый документ закрывается только с force.
	pub fn close(&mut self, doc_id: &str, force: bool) -> Result<bool, DocumentError> {
		let dirty = self
			.items
			.get(doc_id)
			.ok_or_else(|| DocumentError::NotFound(doc_id.to_owned()))?
			.info
			.dirty;

		if dirty && !force {
			return Err(DocumentError::Dirty(doc_id.to_owned()));
		}

		if let Some(document) = self.items.remove(doc_id) {
			self.paths.remove(Path::new(&document.info.path));
		}

		Ok(true)
	}

	/// Устанавливает атрибут; value равное None удаляет атрибут.
	pub fn set_attr(
		&mut self,
		doc_id: &str,
		revision: u32,
		selector: &str,
		name: &str,
		value: Option<&str>,
	) -> Result<MutationResult, DocumentError> {
		let document = self.document_mut(doc_id, revision)?;
		let current = current_value(document, selector, name)?;

		if current.as_deref() == value {
			return Ok(document.action_result(false, selector));
		}

		// Унаследованный путь есть только в виде: ветка создаётся в открытом файле.
		match xml_set_attr(&mut document.document, selector, name, value) {
			Ok(()) => {}
			Err(SelectorError::NotFound(_)) => {
				resolve(document.view(), selector)?;
				ensure_path(&mut document.document, selector)?;
				xml_set_attr(&mut document.document, selector, name, value)?;
			}
			Err(error) => return Err(error.into()),
		}

		document.rebuild_view();

		Ok(document.mutated(selector, value.map(str::to_owned)))
	}

	/// Устанавливает типизированное значение атрибута.
	///
	/// Единственный формат значения задан [`value::format`]: команда
	/// `set_field` и MCP-инструмент `sxmle_set_fields` идут этим путём, поэтому
	/// одинаковые значения дают одинаковый XML. `FieldValue::Null` удаляет
	/// атрибут, совпавшее значение не увеличивает версию.
	pub fn set_field(
		&mut self,
		doc_id: &str,
		revision: u32,
		selector: &str,
		attribute: &str,
		value: &FieldValue,
	) -> Result<MutationResult, DocumentError> {
		let formatted = value::format(value);

		self.set_attr(doc_id, revision, selector, attribute, formatted.as_deref())
	}

	/// Применяет изменение к дереву; ненулевой результат увеличивает версию и ставит dirty.
	///
	/// Нужен сценариям, которые меняют сразу несколько полей (восстановление после
	/// обновления игры) и не должны дублировать правила `mutated`.
	pub fn edit(
		&mut self,
		doc_id: &str,
		apply: impl FnOnce(&mut XmlDocument) -> u32,
	) -> Result<u32, DocumentError> {
		let document = self
			.items
			.get_mut(doc_id)
			.ok_or_else(|| DocumentError::NotFound(doc_id.to_owned()))?;
		let changed = apply(&mut document.document);

		if changed > 0 {
			document.rebuild_view();
			document.mutated("/", None);
		}

		Ok(changed)
	}

	/// Применяет изменение без пересборки вида: для batch-документов обмена.
	///
	/// Если документ уже открыт с видом (редактор успел его показать), вид
	/// пересобирается как у [`Documents::edit`]: иначе таблица увидела бы
	/// устаревшие значения. У raw-документа пересборка не выполняется.
	pub fn edit_raw(
		&mut self,
		doc_id: &str,
		apply: impl FnOnce(&mut XmlDocument) -> u32,
	) -> Result<u32, DocumentError> {
		let document = self
			.items
			.get_mut(doc_id)
			.ok_or_else(|| DocumentError::NotFound(doc_id.to_owned()))?;
		let rebuild = document.view_built;
		let changed = apply(&mut document.document);

		if changed > 0 {
			if rebuild {
				document.rebuild_view();
			}

			document.mutated("/", None);
		}

		Ok(changed)
	}

	/// Применяет значения игры ко всем найденным путям.
	///
	/// Отсутствующие элементы пропускаются: выгрузка содержит селекторы для
	/// полного набора игровых файлов, а конкретный документ может быть короче.
	/// `total` считает значения выгрузки, относящиеся к файлу, `changed` — реально
	/// записанные; версия растёт и `dirty` ставится только при изменениях.
	pub fn apply_defaults(
		&mut self,
		doc_id: &str,
		defaults: &FileDefaults,
		authoritative: bool,
	) -> Result<DefaultsReport, DocumentError> {
		let document = self
			.items
			.get_mut(doc_id)
			.ok_or_else(|| DocumentError::NotFound(doc_id.to_owned()))?;
		let mut changed = 0_u32;
		let mut total = 0_u32;

		for (selector, attributes) in defaults {
			total += attributes.len() as u32;

			let Ok(element) = resolve_mut(&mut document.document, selector) else {
				continue;
			};

			for (name, value) in attributes {
				if element.attr_value(name).as_deref() != Some(value.as_str()) {
					element.set_attr_value(name, value);
					changed += 1;
				}
			}
		}

		if changed > 0 {
			document.rebuild_view();
			document.mutated("/", None);
		}

		Ok(DefaultsReport {
			doc_id: document.info.doc_id.clone(),
			revision: document.info.revision,
			dirty: document.info.dirty,
			changed,
			total,
			authoritative,
		})
	}

	/// Заменяет текст элемента.
	pub fn set_text(
		&mut self,
		doc_id: &str,
		revision: u32,
		selector: &str,
		text: &str,
	) -> Result<MutationResult, DocumentError> {
		let document = self.document_mut(doc_id, revision)?;
		let current = current_text(document, selector)?;

		if current == text {
			return Ok(document.action_result(false, selector));
		}

		match xml_set_text(&mut document.document, selector, text) {
			Ok(()) => {}
			Err(SelectorError::NotFound(_)) => {
				resolve(document.view(), selector)?;
				ensure_path(&mut document.document, selector)?;
				xml_set_text(&mut document.document, selector, text)?;
			}
			Err(error) => return Err(error.into()),
		}

		document.rebuild_view();

		Ok(document.mutated(selector, Some(text.to_owned())))
	}

	/// Добавляет дочерний элемент и возвращает путь нового элемента.
	pub fn add_element(
		&mut self,
		doc_id: &str,
		revision: u32,
		parent: &str,
		name: &str,
		index: Option<usize>,
	) -> Result<MutationResult, DocumentError> {
		let document = self.document_mut(doc_id, revision)?;
		let selector = match xml_add_element(&mut document.document, parent, name, index) {
			Ok(selector) => selector,
			Err(SelectorError::NotFound(_)) => {
				resolve(document.view(), parent)?;
				ensure_path(&mut document.document, parent)?;

				xml_add_element(&mut document.document, parent, name, index)?
			}
			Err(error) => return Err(error.into()),
		};

		document.rebuild_view();

		Ok(document.mutated(&selector, None))
	}

	/// Удаляет элемент по пути.
	pub fn remove_element(
		&mut self,
		doc_id: &str,
		revision: u32,
		selector: &str,
	) -> Result<MutationResult, DocumentError> {
		let document = self.document_mut(doc_id, revision)?;

		xml_remove_element(&mut document.document, selector)?;
		document.rebuild_view();

		Ok(document.mutated(selector, None))
	}

	/// Переставляет элемент в списке одноимённых соседей.
	pub fn move_element(
		&mut self,
		doc_id: &str,
		revision: u32,
		selector: &str,
		to: usize,
	) -> Result<MutationResult, DocumentError> {
		let document = self.document_mut(doc_id, revision)?;
		let selector = xml_move_element(&mut document.document, selector, to)?;

		document.rebuild_view();

		Ok(document.mutated(&selector, None))
	}

	/// Добавляет или убирает кран трака.
	pub fn set_crane(
		&mut self,
		doc_id: &str,
		revision: u32,
		crane: Crane,
		enabled: bool,
	) -> Result<MutationResult, DocumentError> {
		let document = self.document_mut(doc_id, revision)?;
		let changed = actions::set_crane(&mut document.document, crane, enabled)?;

		if changed {
			document.rebuild_view();
		}

		Ok(document.action_result(changed, "/Truck/GameData"))
	}

	/// Добавляет или убирает прицеп трака.
	pub fn set_trailer(
		&mut self,
		doc_id: &str,
		revision: u32,
		trailer: Trailer,
		enabled: bool,
	) -> Result<MutationResult, DocumentError> {
		let document = self.document_mut(doc_id, revision)?;
		let changed = actions::set_trailer(&mut document.document, trailer, enabled)?;

		if changed {
			document.rebuild_view();
		}

		Ok(document.action_result(changed, "/Truck/GameData"))
	}

	/// Добавляет или убирает кран «Банан бандита».
	pub fn set_bandit_crane(
		&mut self,
		doc_id: &str,
		revision: u32,
		enabled: bool,
	) -> Result<MutationResult, DocumentError> {
		let document = self.document_mut(doc_id, revision)?;
		let changed = actions::set_bandit_crane(&mut document.document, enabled)?;

		if changed {
			document.rebuild_view();
		}

		Ok(document.action_result(changed, "/Truck/GameData"))
	}

	/// Снимок действий документа.
	pub fn action_baseline(&self, doc_id: &str) -> Result<ActionBaseline, DocumentError> {
		Ok(actions::baseline(self.get(doc_id)?.document()))
	}

	/// Возвращает действия к снимку; версия растёт один раз.
	///
	/// Отсутствие сокета не прерывает сброс: имя попадает в `skipped`, остальные
	/// переключатели обрабатываются, а снимок остаётся для повтора. Остальные
	/// ошибки действий возвращаются как есть.
	pub fn reset_actions(
		&mut self,
		doc_id: &str,
		baseline: &ActionBaseline,
	) -> Result<ActionResetReport, DocumentError> {
		let document = self
			.items
			.get_mut(doc_id)
			.ok_or_else(|| DocumentError::NotFound(doc_id.to_owned()))?;
		let current = actions::baseline(&document.document);
		let mut changed = 0_u32;
		let mut skipped = Vec::new();

		let mut report_action = |result: Result<bool, ActionError>| -> Result<(), DocumentError> {
			match result {
				Ok(true) => changed += 1,
				Ok(false) => {}
				Err(ActionError::SocketNotFound(socket)) => skipped.push(socket.to_owned()),
				Err(error) => return Err(DocumentError::Action(error)),
			}

			Ok(())
		};

		if current.crane_ru != baseline.crane_ru {
			report_action(actions::set_crane(
				&mut document.document,
				Crane::Ru,
				baseline.crane_ru,
			))?;
		}

		if current.crane_us != baseline.crane_us {
			report_action(actions::set_crane(
				&mut document.document,
				Crane::Us,
				baseline.crane_us,
			))?;
		}

		if current.trailer_scout != baseline.trailer_scout {
			report_action(actions::set_trailer(
				&mut document.document,
				Trailer::Scout,
				baseline.trailer_scout,
			))?;
		}

		if current.trailer_truck != baseline.trailer_truck {
			report_action(actions::set_trailer(
				&mut document.document,
				Trailer::Truck,
				baseline.trailer_truck,
			))?;
		}

		if current.bandit != baseline.bandit {
			report_action(actions::set_bandit_crane(
				&mut document.document,
				baseline.bandit,
			))?;
		}

		if changed > 0 {
			document.rebuild_view();
			document.mutated("/", None);
		}

		Ok(ActionResetReport {
			doc_id: document.info.doc_id.clone(),
			revision: document.info.revision,
			dirty: document.info.dirty,
			changed,
			skipped,
			has_baseline: true,
		})
	}

	/// Экспортирует профиль документа вместе со связанными документами и
	/// установленными аддонами в файл `.epf` 4.0.
	///
	/// Файл дополняется: чужие профили сохраняются, профиль этого автомобиля
	/// заменяется выбранным составом. Пишутся только редактируемые поля.
	pub fn export_epf(
		&mut self,
		files: &GameFiles,
		doc_id: &str,
		path: &Path,
		scope: EpfScope,
	) -> Result<EpfExportReport, DocumentError> {
		ensure_vehicle(self.get(doc_id)?)?;

		let main = self.get(doc_id)?.info().clone();
		let graph::CollectedVehicle {
			vehicle,
			missing_related,
			missing_addons,
		} = graph::collect_vehicle(self, files, &main, scope)?;
		let selectors = vehicle.data.len() as u32;
		let attributes = vehicle
			.data
			.values()
			.map(|values| values.len() as u32)
			.sum();
		let actions = vehicle.actions_data.len() as u32;
		let related = vehicle.related.len() as u32;
		let addons = vehicle.addons.len() as u32;
		let mut file = epf::read_optional(path)?;

		epf::merge(&mut file, vehicle, scope);
		epf::write_file(path, &file)?;

		Ok(EpfExportReport {
			path: path.to_string_lossy().into_owned(),
			selectors,
			attributes,
			actions,
			related,
			addons,
			missing_related,
			missing_addons,
		})
	}

	/// Импортирует профиль документа из файла `.epf` в память.
	///
	/// Применяется только профиль этого автомобиля из всего файла. Граф
	/// меняется, если выбран его раздел и в профиле есть записи; файлы на диск
	/// не пишутся — сохранение остаётся отдельной командой.
	pub fn import_epf(
		&mut self,
		files: &GameFiles,
		doc_id: &str,
		path: &Path,
		scope: EpfScope,
		shared: &mut SharedTracker,
	) -> Result<EpfImportReport, DocumentError> {
		ensure_vehicle(self.get(doc_id)?)?;

		let main = self.get(doc_id)?.info().clone();
		let file = epf::read(path)?;
		let info = epf::info_for(&main);
		let vehicle = file
			.vehicles
			.iter()
			.find(|vehicle| vehicle.info == info)
			.ok_or_else(|| EpfError::Missing(epf::entry_key(&info)))?;
		let applied = graph::apply_vehicle(self, files, &main, vehicle, scope, shared)?;
		let changed: BTreeMap<&str, &epf::EpfDocumentReport> = applied
			.reports
			.iter()
			.map(|report| (report.info.doc_id.as_str(), report))
			.collect();
		// В отчёте — все документы графа: слой команд закрывает их и решает,
		// какие сохранять; изменённые отличаются ненулевыми счётчиками.
		let documents = applied
			.documents
			.iter()
			.map(|info| {
				let (attributes, actions) = changed
					.get(info.doc_id.as_str())
					.map_or((0, 0), |report| (report.attributes, report.actions));

				epf::EpfDocumentReport {
					info: info.clone(),
					attributes,
					actions,
				}
			})
			.collect();

		Ok(EpfImportReport {
			path: path.to_string_lossy().into_owned(),
			attributes: applied.attributes,
			actions: applied.actions,
			skipped: applied.skipped,
			related: applied.related,
			addons: applied.addons,
			missing_related: applied.missing_related,
			missing_addons: applied.missing_addons,
			shared: applied.shared,
			overridden: applied.overridden,
			revision: applied.revision,
			dirty: applied.dirty,
			documents,
		})
	}

	/// Сохраняет документ в форматированном виде в исходной кодировке.
	pub fn save(&mut self, doc_id: &str) -> Result<SaveResult, DocumentError> {
		Ok(self.save_with_bytes(doc_id)?.result())
	}

	/// Сохраняет документ и возвращает записанные байты для пересборки архива.
	pub fn save_with_bytes(&mut self, doc_id: &str) -> Result<SavedDocument, DocumentError> {
		let document = self
			.items
			.get_mut(doc_id)
			.ok_or_else(|| DocumentError::NotFound(doc_id.to_owned()))?;
		let bytes = Phase::with("save serialize", || {
			document
				.document
				.to_bytes_formatted(&FormatPolicy::default())
		})?;
		let path = PathBuf::from(&document.info.path);

		sxmle_storage::fs::write_atomic(&path, &bytes).map_err(|source| DocumentError::Write {
			path: path.clone(),
			source,
		})?;
		document.info.dirty = false;

		Ok(SavedDocument {
			info: document.info.clone(),
			bytes,
		})
	}

	/// Сохраняет все изменённые документы.
	pub fn save_all(&mut self) -> Result<Vec<SaveResult>, DocumentError> {
		let mut ids: Vec<String> = self
			.items
			.values()
			.filter(|document| document.info.dirty)
			.map(|document| document.info.doc_id.clone())
			.collect();

		ids.sort();

		let mut saved = Vec::with_capacity(ids.len());

		for id in ids {
			saved.push(self.save(&id)?);
		}

		Ok(saved)
	}

	/// Читает документ заново с диска, отбрасывая правки в памяти.
	pub fn reset(
		&mut self,
		doc_id: &str,
		files: &GameFiles,
	) -> Result<DocumentInfo, DocumentError> {
		let build_view = self.get(doc_id)?.view_built;
		let path = PathBuf::from(&self.get(doc_id)?.info.path);
		let document = files.read_document(&path)?;

		if build_view {
			self.templates.set_dir(&files.dirs.templates);

			let cache = &mut self.templates;
			let result = self
				.items
				.get_mut(doc_id)
				.ok_or_else(|| DocumentError::NotFound(doc_id.to_owned()))?;

			result.document = document;
			result.reload_view(files, &path, cache);
			result.info.dirty = false;
			result.info.revision += 1;

			return Ok(result.info.clone());
		}

		let result = self
			.items
			.get_mut(doc_id)
			.ok_or_else(|| DocumentError::NotFound(doc_id.to_owned()))?;

		result.document = document;
		result.view = XmlDocument::new(Element::new("_view"));
		result.view_built = false;
		result.parent_view = None;
		result.templates = None;
		result.info.dirty = false;
		result.info.revision += 1;

		Ok(result.info.clone())
	}

	/// Изменяемый документ с проверкой ожидаемой версии.
	fn document_mut(
		&mut self,
		doc_id: &str,
		revision: u32,
	) -> Result<&mut Document, DocumentError> {
		let document = self
			.items
			.get_mut(doc_id)
			.ok_or_else(|| DocumentError::NotFound(doc_id.to_owned()))?;

		if document.info.revision != revision {
			return Err(DocumentError::StaleRevision {
				doc_id: doc_id.to_owned(),
				expected: revision,
				actual: document.info.revision,
			});
		}

		Ok(document)
	}

	/// Новый идентификатор документа.
	fn new_id(&mut self) -> String {
		self.next_id += 1;

		format!("doc-{}", self.next_id)
	}

	/// Текстовое представление реального дерева документа и метаданные файла.
	///
	/// Нужно полному доступу MCP (`sxmle_read_file`): текст в UTF-8, кодировка,
	/// BOM, размер в исходной кодировке и хеш дерева.
	pub fn read_text(&self, doc_id: &str) -> Result<DocumentText, DocumentError> {
		self.get(doc_id)?.text()
	}

	/// Хеш реального дерева документа (CRC32 его точного XML-текста).
	pub fn hash(&self, doc_id: &str) -> Result<String, DocumentError> {
		Ok(self.get(doc_id)?.hash())
	}

	/// Заменяет реальное дерево документа присланным XML (полный доступ MCP).
	///
	/// Файл на диск не пишется: правка живёт в памяти до сохранения. Кодировка,
	/// BOM и объявление исходного файла сохраняются, корневой элемент обязан
	/// остаться прежним. Совпавшее дерево не увеличивает версию и не ставит
	/// `dirty` — повторная запись того же XML идемпотентна.
	pub fn write_text(
		&mut self,
		doc_id: &str,
		xml_text: &str,
	) -> Result<WrittenText, WriteTextError> {
		let size = xml_text.len() as u64;

		if size > WRITE_TEXT_LIMIT {
			return Err(WriteTextError::TooLarge {
				size,
				limit: WRITE_TEXT_LIMIT,
			});
		}

		let parsed = {
			let document = self.get(doc_id)?;

			parse_replacement(&document.document, xml_text)?
		};

		self.write_tree(doc_id, parsed)
	}

	/// Заменяет реальное дерево уже разобранным деревом.
	///
	/// Проверки размера, корня и `expectHash` выполняет сценарий
	/// [`crate::edit::replace_tree`]; этот метод только применяет дерево к
	/// документу: пересобирает вид, увеличивает версию и ставит `dirty`.
	/// Вызывать напрямую можно только после `parse_replacement`.
	pub fn write_tree(
		&mut self,
		doc_id: &str,
		parsed: XmlDocument,
	) -> Result<WrittenText, WriteTextError> {
		let document = self
			.items
			.get_mut(doc_id)
			.ok_or_else(|| DocumentError::NotFound(doc_id.to_owned()))?;
		let root = parsed.root.name.clone();

		if parsed == document.document {
			return Ok(WrittenText {
				doc_id: document.info.doc_id.clone(),
				revision: document.info.revision,
				dirty: document.info.dirty,
				changed: false,
				hash: document_hash(&document.document),
				root,
			});
		}

		document.document = parsed;
		document.rebuild_view();
		document.info.revision += 1;
		document.info.dirty = true;

		Ok(WrittenText {
			doc_id: document.info.doc_id.clone(),
			revision: document.info.revision,
			dirty: document.info.dirty,
			changed: true,
			hash: document_hash(&document.document),
			root,
		})
	}

	/// Несохранённые записи архива.
	pub fn pending(&self) -> &PendingEntries {
		&self.pending
	}

	/// Несохранённые записи архива для изменения.
	pub fn pending_mut(&mut self) -> &mut PendingEntries {
		&mut self.pending
	}
}

/// Текущее значение атрибута: из реального дерева, иначе из эффективного вида.
fn current_value(
	document: &Document,
	selector: &str,
	name: &str,
) -> Result<Option<String>, DocumentError> {
	match resolve(document.document(), selector) {
		Ok(element) => Ok(element.attr_value(name)),
		Err(SelectorError::NotFound(_)) => Ok(resolve(document.view(), selector)?.attr_value(name)),
		Err(error) => Err(error.into()),
	}
}

/// Текущий текст элемента: из реального дерева, иначе из эффективного вида.
fn current_text(document: &Document, selector: &str) -> Result<String, DocumentError> {
	match resolve(document.document(), selector) {
		Ok(element) => Ok(element.text_value()),
		Err(SelectorError::NotFound(_)) => Ok(resolve(document.view(), selector)?.text_value()),
		Err(error) => Err(error.into()),
	}
}

/// Документ должен быть файлом трака или прицепа.
fn ensure_vehicle(document: &Document) -> Result<(), DocumentError> {
	if matches!(
		document.info.kind,
		DocumentKind::Truck | DocumentKind::Trailer
	) {
		Ok(())
	} else {
		Err(DocumentError::Epf(EpfError::NotVehicle))
	}
}

/// Предел размера XML, принимаемого полным доступом MCP (`sxmle_write_file`), байт.
///
/// Агент, который не прочитал файл целиком (ответ чтения — до 128 КиБ), не
/// должен перезаписывать огромный документ: предел защищает от случайной потери.
pub const WRITE_TEXT_LIMIT: u64 = 2 * 1024 * 1024;

/// Текстовое представление реального дерева документа и метаданные файла.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentText {
	/// Точный XML-текст в UTF-8 (включая BOM-символ, если он есть в файле).
	pub xml: String,

	/// Хеш дерева (см. [`document_hash`]).
	pub hash: String,

	/// Кодировка исходного файла (`utf-8`, `windows-1251`, …).
	pub encoding: String,

	/// В начале файла есть BOM.
	pub bom: bool,

	/// Размер файла в исходной кодировке при сохранении, байт.
	pub bytes: u64,

	/// Число строк XML-текста.
	pub lines: u64,
}

/// Итог замены реального дерева присланным XML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenText {
	/// Документ, дерево которого заменено.
	pub doc_id: String,

	/// Версия документа после замены; при совпавшем дереве не растёт.
	pub revision: u32,

	/// Есть несохранённые правки.
	pub dirty: bool,

	/// Дерево изменилось: false — присланный XML совпал с текущим.
	pub changed: bool,

	/// Хеш дерева после замены (для следующего `expectHash`).
	pub hash: String,

	/// Имя корневого элемента документа.
	pub root: String,
}

/// Ошибка замены реального дерева XML (`sxmle_write_file`).
#[derive(Debug, Error)]
pub enum WriteTextError {
	/// Документ не открыт.
	#[error(transparent)]
	Document(#[from] DocumentError),

	/// Присланный XML больше предела записи.
	#[error("присланный XML больше предела записи: {size} байт при пределе {limit}")]
	TooLarge {
		/// Размер присланного текста, байт.
		size: u64,

		/// Предел записи, байт.
		limit: u64,
	},

	/// Присланный XML не разбирается.
	#[error(transparent)]
	Xml(#[from] XmlError),

	/// Корневой элемент (элементы верхнего уровня) изменился.
	#[error("корневой элемент изменился: ожидался {expected}, получен {actual}")]
	RootChanged {
		/// Прежние элементы верхнего уровня.
		expected: String,

		/// Присланные элементы верхнего уровня.
		actual: String,
	},
}

/// CRC32 в виде восьми шестнадцатеричных цифр.
pub fn hash_bytes(bytes: &[u8]) -> String {
	format!("{:08x}", crc32fast::hash(bytes))
}

/// Хеш XML-текста в UTF-8.
///
/// Тем же хешем отвечает [`Document::hash`]: агент передаёт его в следующий
/// `expectHash`, поэтому чтение и запись считают одинаково.
pub fn text_hash(text: &str) -> String {
	hash_bytes(text.as_bytes())
}

/// Хеш реального дерева: CRC32 его точного XML-текста без BOM-символа.
///
/// Не зависит от кодировки файла: она сохраняется отдельно и на текст не влияет.
/// Тот же хеш возвращает [`DocumentText`] и [`Document::hash`].
pub fn document_hash(document: &XmlDocument) -> String {
	text_hash(&xml_text(document))
}

/// Точный XML-текст реального дерева без BOM-символа.
///
/// BOM — метаданные файла (`DocumentText::bom`): агент получает и присылает
/// обычный UTF-8-текст, а кодировка и BOM восстанавливаются при сохранении.
pub fn xml_text(document: &XmlDocument) -> String {
	let text = document.to_xml();

	match text.strip_prefix('\u{FEFF}') {
		Some(text) => text.to_owned(),
		None => text,
	}
}

/// Разбирает присланный XML и проверяет, что корень не изменился.
///
/// Возвращает дерево, готовое к замене: кодировка, BOM и объявление исходного
/// файла сохраняются (агент всегда присылает UTF-8-текст). Корневым считается
/// первый элемент верхнего уровня; для файлов-фрагментов проверяется и
/// последовательность элементов верхнего уровня (например `_templates` + `Truck`).
pub fn parse_replacement(
	current: &XmlDocument,
	xml_text: &str,
) -> Result<XmlDocument, WriteTextError> {
	let mut parsed = parse(xml_text)?;

	parsed.encoding = current.encoding;
	parsed.bom = current.bom;

	if parsed.declaration.is_none() {
		parsed.declaration.clone_from(&current.declaration);
	}

	let expected = top_level_names(current);
	let actual = top_level_names(&parsed);

	if expected != actual {
		return Err(WriteTextError::RootChanged {
			expected: expected.join(", "),
			actual: actual.join(", "),
		});
	}

	Ok(parsed)
}

/// Имена элементов верхнего уровня в порядке документа.
fn top_level_names(document: &XmlDocument) -> Vec<String> {
	document
		.elements()
		.map(|element| element.name.clone())
		.collect()
}

impl Document {
	/// Хеш реального дерева документа.
	pub fn hash(&self) -> String {
		document_hash(&self.document)
	}

	/// Текстовое представление реального дерева и метаданные файла.
	pub fn text(&self) -> Result<DocumentText, DocumentError> {
		let xml = xml_text(&self.document);
		let bytes = self.document.to_bytes()?;

		Ok(DocumentText {
			hash: text_hash(&xml),
			encoding: self.document.encoding.label().to_owned(),
			bom: self.document.bom,
			bytes: bytes.len() as u64,
			lines: xml.lines().count() as u64,
			xml,
		})
	}
}

/// Несохранённая запись архива: файл вне документов редактора (`sxmle_write_entry`).
///
/// Байты хранятся в кодировке записи: пересборка архива берёт их как есть, а
/// агент присылает UTF-8-текст. Хеш — CRC32 байтов, по нему `write_entry`
/// проверяет `expectHash`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingEntry {
	/// Имя записи архива в написании central directory.
	pub archive_name: String,

	/// Байты в кодировке записи.
	pub bytes: Vec<u8>,

	/// Кодировка записи (`utf-8`, `windows-1251`, …).
	pub encoding: String,

	/// CRC32 байтов, восемь шестнадцатеричных цифр.
	pub hash: String,
}

impl PendingEntry {
	/// Создаёт запись и считает хеш байтов.
	pub fn new(
		archive_name: impl Into<String>,
		bytes: Vec<u8>,
		encoding: impl Into<String>,
	) -> Self {
		let hash = hash_bytes(&bytes);

		Self {
			archive_name: archive_name.into(),
			bytes,
			encoding: encoding.into(),
			hash,
		}
	}
}

/// Очередь несохранённых записей архива.
///
/// Живёт в [`Documents`] рядом с открытыми документами: `sxmle_save` включает
/// её в одну пересборку архива с документами, выход из режима AI очищает.
/// Ключ — имя записи без учёта регистра (Windows), написание сохраняется как
/// в central directory.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PendingEntries {
	/// Записи по имени в нижнем регистре.
	items: BTreeMap<String, PendingEntry>,
}

impl PendingEntries {
	/// Пустая очередь.
	pub fn new() -> Self {
		Self::default()
	}

	/// Добавляет или заменяет запись с тем же именем (без учёта регистра).
	pub fn add(&mut self, entry: PendingEntry) {
		self.items.insert(entry.archive_name.to_lowercase(), entry);
	}

	/// Запись по имени; None — несохранённой записи с таким именем нет.
	pub fn get(&self, archive_name: &str) -> Option<&PendingEntry> {
		self.items.get(&archive_name.to_lowercase())
	}

	/// Есть ли несохранённая запись с таким именем.
	pub fn contains(&self, archive_name: &str) -> bool {
		self.items.contains_key(&archive_name.to_lowercase())
	}

	/// Все записи по возрастанию имени.
	pub fn list(&self) -> Vec<PendingEntry> {
		self.items.values().cloned().collect()
	}

	/// Имена всех записей в написании central directory.
	pub fn names(&self) -> Vec<String> {
		self.items
			.values()
			.map(|entry| entry.archive_name.clone())
			.collect()
	}

	/// Забирает запись из очереди.
	pub fn take(&mut self, archive_name: &str) -> Option<PendingEntry> {
		self.items.remove(&archive_name.to_lowercase())
	}

	/// Забирает все записи, очищая очередь.
	pub fn take_all(&mut self) -> Vec<PendingEntry> {
		std::mem::take(&mut self.items).into_values().collect()
	}

	/// Очищает очередь.
	pub fn clear(&mut self) {
		self.items.clear();
	}

	/// Сколько записей ждёт сохранения.
	pub fn count(&self) -> usize {
		self.items.len()
	}

	/// Очередь пуста.
	pub fn is_empty(&self) -> bool {
		self.items.is_empty()
	}
}

#[cfg(test)]
mod write_tests {
	use std::fs;
	use std::path::{Path, PathBuf};

	use sxmle_domain::xml::DocumentEncoding;

	use super::*;
	use crate::game::GameDirs;
	use crate::paths::{DataMode, Paths};

	/// Файл трака для тестов полного доступа.
	const TRUCK: &str = "<Truck>\r\n\t<TruckData FuelCapacity=\"200\" />\r\n</Truck>\r\n";

	/// Каталог теста с каталогами игры.
	fn work_dir(prefix: &str) -> PathBuf {
		let dir = crate::test_support::temp_dir(prefix);

		fs::create_dir_all(dir.join("mainTemp/[media]/classes/trucks")).unwrap();
		fs::create_dir_all(dir.join("mainTemp/[media]/_templates")).unwrap();

		dir
	}

	/// Файлы игры во временном каталоге.
	fn files(dir: &Path) -> GameFiles {
		GameFiles::new(GameDirs::from_paths(&paths(dir)), None)
	}

	/// Пути программы во временном каталоге.
	fn paths(dir: &Path) -> Paths {
		Paths {
			root: dir.to_path_buf(),
			data_root: dir.to_path_buf(),
			mode: DataMode::Installed,
		}
	}

	/// Путь файла трака.
	fn truck_path(dir: &Path, name: &str) -> PathBuf {
		dir.join(format!("mainTemp/[media]/classes/trucks/{name}.xml"))
	}

	/// Открывает документ трака и возвращает его идентификатор.
	fn open_truck(documents: &mut Documents, dir: &Path, name: &str) -> String {
		documents
			.open(&files(dir), DocumentKind::Truck, name)
			.unwrap()
			.doc_id
	}

	#[test]
	fn read_text_возвращает_дерево_и_метаданные() {
		let dir = work_dir("mcp-read-text");
		let path = truck_path(&dir, "truck");

		fs::write(&path, TRUCK).unwrap();

		let mut documents = Documents::new();
		let doc_id = open_truck(&mut documents, &dir, "truck");
		let text = documents.read_text(&doc_id).unwrap();

		assert_eq!(text.encoding, "utf-8");
		assert!(!text.bom);
		assert_eq!(text.xml, TRUCK, "текст — точное дерево файла");
		assert_eq!(text.bytes, TRUCK.len() as u64);
		assert_eq!(text.lines, 3, "строк без пустой после последнего перевода");
		assert_eq!(text.hash, documents.hash(&doc_id).unwrap());

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn read_text_читает_кодировку_и_bom() {
		let dir = work_dir("mcp-read-encoding");
		let path = truck_path(&dir, "truck");
		let mut utf16: Vec<u8> = vec![0xFF, 0xFE];

		for unit in TRUCK.encode_utf16() {
			utf16.extend_from_slice(&unit.to_le_bytes());
		}

		fs::write(&path, &utf16).unwrap();

		let mut documents = Documents::new();
		let doc_id = open_truck(&mut documents, &dir, "truck");
		let text = documents.read_text(&doc_id).unwrap();

		assert_eq!(text.encoding, "utf-16le");
		assert!(text.bom);
		assert_eq!(text.xml, TRUCK);
		assert!(text.bytes > TRUCK.len() as u64);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn write_text_меняет_дерево_и_не_пишет_файл() {
		let dir = work_dir("mcp-write-text");
		let path = truck_path(&dir, "truck");

		fs::write(&path, TRUCK).unwrap();

		let mut documents = Documents::new();
		let doc_id = open_truck(&mut documents, &dir, "truck");
		let before_hash = documents.hash(&doc_id).unwrap();
		let changed_xml = TRUCK.replace("200", "300");
		let written = documents.write_text(&doc_id, &changed_xml).unwrap();

		assert!(written.changed);
		assert_eq!(written.revision, 1);
		assert!(written.dirty);
		assert_eq!(written.root, "Truck");
		assert_ne!(written.hash, before_hash, "хеш изменился");
		assert_eq!(
			fs::read_to_string(&path).unwrap(),
			TRUCK,
			"файл на диске не изменён"
		);

		let document = documents.get(&doc_id).unwrap();
		let element = resolve(document.document(), "/Truck/TruckData").unwrap();

		assert_eq!(element.attr_value("FuelCapacity").as_deref(), Some("300"));

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn write_text_идемпотентен() {
		let dir = work_dir("mcp-write-idempotent");
		let path = truck_path(&dir, "truck");

		fs::write(&path, TRUCK).unwrap();

		let mut documents = Documents::new();
		let doc_id = open_truck(&mut documents, &dir, "truck");
		let written = documents.write_text(&doc_id, TRUCK).unwrap();

		assert!(!written.changed);
		assert_eq!(written.revision, 0);
		assert!(!written.dirty);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn write_text_отклоняет_битый_xml_и_смену_корня() {
		let dir = work_dir("mcp-write-invalid");
		let path = truck_path(&dir, "truck");

		fs::write(&path, TRUCK).unwrap();

		let mut documents = Documents::new();
		let doc_id = open_truck(&mut documents, &dir, "truck");

		match documents.write_text(&doc_id, "<Truck><TruckData></Truck>") {
			Err(WriteTextError::Xml(_)) => {}
			other => panic!("ожидалась ошибка разбора, получено {other:?}"),
		}

		match documents.write_text(&doc_id, "<Trailer>\r\n</Trailer>\r\n") {
			Err(WriteTextError::RootChanged { expected, actual }) => {
				assert_eq!(expected, "Truck");
				assert_eq!(actual, "Trailer");
			}
			other => panic!("ожидалась смена корня, получено {other:?}"),
		}

		assert_eq!(
			documents.read_text(&doc_id).unwrap().xml,
			TRUCK,
			"дерево не изменилось"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn write_text_проверяет_предел_размера() {
		let dir = work_dir("mcp-write-limit");
		let path = truck_path(&dir, "truck");

		fs::write(&path, TRUCK).unwrap();

		let mut documents = Documents::new();
		let doc_id = open_truck(&mut documents, &dir, "truck");
		let huge = format!("<Truck>{}</Truck>", " ".repeat(WRITE_TEXT_LIMIT as usize));

		match documents.write_text(&doc_id, &huge) {
			Err(WriteTextError::TooLarge { size, limit }) => {
				assert!(size > limit);
				assert_eq!(limit, WRITE_TEXT_LIMIT);
			}
			other => panic!("ожидался предел записи, получено {other:?}"),
		}

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn write_text_сохраняет_кодировку_bom_и_объявление() {
		let dir = work_dir("mcp-write-save-encoding");

		// UTF-8 с BOM: BOM пишется обратно.
		let bom_path = truck_path(&dir, "bom");
		let mut bom_bytes = Vec::from([0xEF_u8, 0xBB, 0xBF]);

		bom_bytes.extend_from_slice(TRUCK.as_bytes());
		fs::write(&bom_path, &bom_bytes).unwrap();

		let mut documents = Documents::new();
		let bom_doc = open_truck(&mut documents, &dir, "bom");

		assert!(documents.read_text(&bom_doc).unwrap().bom);
		documents
			.write_text(&bom_doc, &TRUCK.replace("200", "410"))
			.unwrap();

		let saved = documents.save_with_bytes(&bom_doc).unwrap();

		assert!(
			saved.bytes.starts_with(&[0xEF, 0xBB, 0xBF]),
			"BOM сохранён при записи"
		);
		assert!(
			String::from_utf8(saved.bytes.clone())
				.unwrap()
				.contains("FuelCapacity=\"410\"")
		);

		// UTF-16LE с BOM: агент присылает UTF-8 без BOM — файл пишется в UTF-16LE.
		let utf16_path = truck_path(&dir, "utf16");
		let mut utf16: Vec<u8> = vec![0xFF, 0xFE];

		for unit in TRUCK.encode_utf16() {
			utf16.extend_from_slice(&unit.to_le_bytes());
		}

		fs::write(&utf16_path, &utf16).unwrap();

		let mut documents = Documents::new();
		let utf16_doc = open_truck(&mut documents, &dir, "utf16");
		let text = documents.read_text(&utf16_doc).unwrap();

		assert_eq!(text.encoding, "utf-16le");
		documents
			.write_text(
				&utf16_doc,
				"<Truck>\r\n\t<TruckData FuelCapacity=\"350\" />\r\n</Truck>\r\n",
			)
			.unwrap();

		let saved = documents.save_with_bytes(&utf16_doc).unwrap();

		assert!(
			saved.bytes.starts_with(&[0xFF, 0xFE]),
			"BOM UTF-16 сохранён"
		);

		let decoded = DocumentEncoding::Utf16Le.decode(&saved.bytes).unwrap();

		assert!(
			decoded.contains("FuelCapacity=\"350\""),
			"кодировка сохранена: {decoded}"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn parse_replacement_сохраняет_объявление_для_фрагмента() {
		let current = parse("<?xml version=\"1.0\"?>\r\n<Truck />\r\n").unwrap();
		let parsed = parse_replacement(&current, "<Truck />").unwrap();

		assert!(parsed.declaration.is_some(), "объявление восстановлено");
	}

	#[test]
	fn pending_entries_добавляются_по_имени_без_учёта_регистра() {
		let mut pending = PendingEntries::new();

		assert!(pending.is_empty());
		assert_eq!(pending.count(), 0);

		let entry = PendingEntry::new(
			"[media]\\classes\\_templates\\trucks.xml",
			b"<_templates />".to_vec(),
			"utf-8",
		);
		let hash = entry.hash.clone();

		pending.add(entry);

		assert_eq!(pending.count(), 1);
		assert!(pending.contains("[MEDIA]\\CLASSES\\_TEMPLATES\\TRUCKS.XML"));
		assert_eq!(
			pending
				.get("[media]\\classes\\_templates\\trucks.xml")
				.unwrap()
				.hash,
			hash
		);
		assert_eq!(
			pending.names(),
			["[media]\\classes\\_templates\\trucks.xml"]
		);

		let taken = pending
			.take("[MEDIA]\\classes\\_templates\\trucks.xml")
			.unwrap();

		assert_eq!(taken.hash, hash);
		assert!(pending.is_empty());

		pending.add(PendingEntry::new("a.xml", b"1".to_vec(), "utf-8"));
		pending.add(PendingEntry::new("b.xml", b"2".to_vec(), "utf-8"));

		assert_eq!(pending.take_all().len(), 2);
		assert!(pending.is_empty());

		pending.add(PendingEntry::new("c.xml", b"3".to_vec(), "utf-8"));
		pending.clear();

		assert_eq!(pending.count(), 0);
	}

	#[test]
	fn документы_хранят_очередь_записей() {
		let mut documents = Documents::new();

		assert!(documents.pending().is_empty());
		documents
			.pending_mut()
			.add(PendingEntry::new("a.xml", b"1".to_vec(), "utf-8"));

		assert_eq!(documents.pending().count(), 1);
		assert!(documents.pending().contains("A.XML"));
	}
}

#[cfg(test)]
mod tests;
