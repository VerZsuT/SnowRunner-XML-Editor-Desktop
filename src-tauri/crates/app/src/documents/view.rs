//! Эффективный вид документа: значения `_parent` и развёрнутые `_templates`.

use std::path::Path;

use sxmle_domain::game::entities::Truck;
use sxmle_domain::game::inherit;
use sxmle_domain::game::templates::Templates;

use super::registry::TemplateCache;
use super::{Document, DocumentError, Documents};
use crate::game::{GameError, GameFiles};

impl Document {
	/// Пересобирает эффективный вид: слияние предков, затем шаблоны цепочки.
	pub(super) fn reload_view(
		&mut self,
		files: &GameFiles,
		path: &Path,
		cache: &mut TemplateCache,
	) {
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
	pub(super) fn rebuild_view(&mut self) {
		self.view = match &self.parent_view {
			Some(parent) => inherit::merge_one(parent, &self.document),
			None => self.document.clone(),
		};

		if let Some(templates) = &self.templates {
			inherit::expand_templates(&mut self.view, templates);
		}
	}
}

impl Documents {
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
}
