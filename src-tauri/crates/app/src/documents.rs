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
use sxmle_domain::xml::{
	Element, FormatPolicy, SelectorError, XmlDocument, XmlError, add_element as xml_add_element,
	ensure_path, move_element as xml_move_element, parse_bytes,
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

#[cfg(test)]
mod tests;
