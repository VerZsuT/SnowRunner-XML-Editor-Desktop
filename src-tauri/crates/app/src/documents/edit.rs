//! Мутации документа: атрибуты, текст, элементы, действия и умолчания.

use sxmle_domain::game::value::{self, FieldValue};
use sxmle_domain::xml::{
	SelectorError, XmlDocument, add_element as xml_add_element, ensure_path,
	move_element as xml_move_element, remove_element as xml_remove_element, resolve, resolve_mut,
	set_attr as xml_set_attr, set_text as xml_set_text,
};

use super::types::{ActionResetReport, DefaultsReport, DocumentError, MutationResult};
use super::{Document, Documents};
use crate::action_baselines::ActionBaseline;
use crate::actions::{self, ActionError, Crane, Trailer};
use crate::defaults::FileDefaults;

impl Document {
	/// Учитывает мутацию: версия, признак правок и результат.
	pub(super) fn mutated(&mut self, selector: &str, value: Option<String>) -> MutationResult {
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
	pub(super) fn action_result(&mut self, changed: bool, selector: &str) -> MutationResult {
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

impl Documents {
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

#[cfg(test)]
mod tests;
