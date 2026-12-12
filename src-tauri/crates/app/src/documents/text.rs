//! Текст реального дерева документа, хеши и замена дерева (полный доступ MCP).

use sxmle_domain::xml::{XmlDocument, XmlError, parse};
use thiserror::Error;

use super::types::DocumentError;
use super::{Document, Documents};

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

impl Documents {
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
}

#[cfg(test)]
mod tests;
