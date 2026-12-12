//! Реестр открытых документов: docId, revision, «грязные» правки и сохранение.
//!
//! Правки живут в памяти Rust (план, §7.5): каждый документ помнит версию
//! revision и признак dirty, мутации принимают ожидаемую версию и отклоняются
//! при расхождении, а на диск документ попадает только по команде сохранения —
//! в форматированном виде и в своей кодировке.
//!
//! Файлы шаблонов _templates читаются через TemplateCache: один файл за время
//! жизни реестра читается один раз, отсутствие файла тоже кэшируется.
//!
//! Модули: `types` (DTO и ошибки), `registry` (открытие, сохранение, `.epf`),
//! `edit` (мутации), `text` (текст и хеши), `pending` (очередь записей
//! архива), `view` (эффективный вид) и `graph` (граф автомобиля: связанные
//! документы, сбор и применение профиля `.epf`). Направление зависимостей — в
//! `docs/backend.md`.

pub(crate) mod edit;
pub mod graph;
pub(crate) mod pending;
pub(crate) mod registry;
pub(crate) mod text;
pub mod types;
pub(crate) mod view;

#[cfg(test)]
pub(crate) mod test_support;

use std::collections::HashMap;
use std::path::PathBuf;

use sxmle_domain::game::templates::Templates;
use sxmle_domain::xml::XmlDocument;

pub use pending::{PendingEntries, PendingEntry};
pub use registry::TemplateCache;
pub use text::{
	DocumentText, WRITE_TEXT_LIMIT, WriteTextError, WrittenText, document_hash, hash_bytes,
	parse_replacement, text_hash, xml_text,
};
pub use types::{
	ActionResetReport, DefaultsReport, DocumentError, DocumentInfo, DocumentKind, MutationResult,
	SaveResult, SavedDocument,
};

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

	/// Изменяемый документ с проверкой ожидаемой версии.
	pub(super) fn document_mut(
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
}
