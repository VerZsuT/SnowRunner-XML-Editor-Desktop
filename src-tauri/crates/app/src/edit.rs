//! Общая правка дерева документа: замена XML и её проверки в одном месте.
//!
//! Проверки полного доступа к XML (предел размера, `expectHash`, неизменность
//! корня) раньше жили в MCP-адаптере. Теперь это сценарий `sxmle-app`, чтобы
//! Tauri и MCP валидировали одинаково и разбирали присланный XML один раз:
//! [`replace_tree`] возвращает уже проверенное дерево (для `dryRun` — как
//! предпросмотр), а применяет его [`Documents::write_tree`].

use sxmle_domain::xml::{XmlDocument, XmlError};

use crate::documents::{
	DocumentError, DocumentInfo, Documents, WRITE_TEXT_LIMIT, WriteTextError, WrittenText,
	document_hash, parse_replacement,
};

/// Запрос замены реального дерева документа.
#[derive(Debug, Clone, Copy)]
pub struct ReplaceRequest<'a> {
	/// Документ, чьё дерево заменяется.
	pub doc_id: &'a str,

	/// Присланный XML в UTF-8.
	pub xml: &'a str,

	/// Ожидаемый хеш дерева; `None` — сравнение не выполняется.
	pub expect_hash: Option<&'a str>,

	/// Только проверить и разобрать: документ не меняется.
	pub dry_run: bool,
}

/// Итог проверки и (без `dryRun`) замены реального дерева.
#[derive(Debug)]
pub struct ReplaceOutcome {
	/// Сведения о документе: после замены, при `dryRun` — исходные.
	pub info: DocumentInfo,

	/// Реальное дерево до правки.
	pub before: XmlDocument,

	/// Проверенное присланное дерево.
	pub parsed: XmlDocument,

	/// Хеш дерева до правки (значение `expectHash` для повтора).
	pub previous_hash: String,

	/// Дерево изменилось.
	pub changed: bool,

	/// Результат замены; `None` при `dryRun`.
	pub written: Option<WrittenText>,
}

impl ReplaceOutcome {
	/// Хеш проверенного присланного дерева.
	pub fn parsed_hash(&self) -> String {
		document_hash(&self.parsed)
	}
}

/// Ошибка замены реального дерева.
#[derive(Debug, thiserror::Error)]
pub enum ReplaceError {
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

	/// Хеш дерева не совпал с ожидаемым: документ не тронут.
	#[error("хеш файла не совпал с expectHash: ожидался {expected}, текущий {current}")]
	StaleHash {
		/// Текущий хеш дерева.
		current: String,

		/// Ожидаемый хеш из запроса.
		expected: String,
	},
}

impl From<WriteTextError> for ReplaceError {
	fn from(error: WriteTextError) -> Self {
		match error {
			WriteTextError::Document(error) => Self::Document(error),
			WriteTextError::TooLarge { size, limit } => Self::TooLarge { size, limit },
			WriteTextError::Xml(error) => Self::Xml(error),
			WriteTextError::RootChanged { expected, actual } => {
				Self::RootChanged { expected, actual }
			}
		}
	}
}

/// Проверяет предел размера присланного XML.
///
/// Вынесено отдельно: адаптеры проверяют размер до разрешения адреса
/// документа, чтобы порядок ошибок остался прежним.
pub fn check_write_size(xml: &str) -> Result<(), ReplaceError> {
	let size = xml.len() as u64;

	if size > WRITE_TEXT_LIMIT {
		return Err(ReplaceError::TooLarge {
			size,
			limit: WRITE_TEXT_LIMIT,
		});
	}

	Ok(())
}

/// Проверяет и применяет замену реального дерева документа.
///
/// Порядок: предел размера, `expectHash`, разбор присланного XML и неизменность
/// корня (это делает [`parse_replacement`]). При `dry_run` документ не
/// меняется: результат — предпросмотр. Без `dry_run` дерево применяется
/// [`Documents::write_tree`] — разбор выполняется один раз.
pub fn replace_tree(
	documents: &mut Documents,
	request: &ReplaceRequest<'_>,
) -> Result<ReplaceOutcome, ReplaceError> {
	check_write_size(request.xml)?;

	let (info, previous_hash, before) = {
		let document = documents.get(request.doc_id)?;

		(
			document.info().clone(),
			document.hash(),
			document.document().clone(),
		)
	};

	if let Some(expected) = request.expect_hash
		&& !expected.eq_ignore_ascii_case(&previous_hash)
	{
		return Err(ReplaceError::StaleHash {
			current: previous_hash,
			expected: expected.to_owned(),
		});
	}

	let parsed = parse_replacement(&before, request.xml)?;
	let changed = parsed != before;

	if request.dry_run {
		return Ok(ReplaceOutcome {
			info,
			before,
			parsed,
			previous_hash,
			changed,
			written: None,
		});
	}

	let written = documents.write_tree(request.doc_id, parsed.clone())?;
	let info = documents.get(request.doc_id)?.info().clone();

	Ok(ReplaceOutcome {
		info,
		before,
		parsed,
		previous_hash,
		changed,
		written: Some(written),
	})
}

#[cfg(test)]
mod tests;
