//! Наследование `_parent` и разворачивание шаблонов `_template`.
//!
//! Файлы игры наследуют дерево от другого файла: `<_parent File="name" />`
//! (документация «Integration of Trucks and Addons», §5.6). Модель читает
//! эффективный вид — слияние цепочки предков и развёрнутые шаблоны; на диск
//! всегда пишется реальное дерево. Одноимённые теги сливаются по индексу.

use std::collections::{HashMap, HashSet};

use crate::game::templates::{TEMPLATE_ATTR, TEMPLATES_TAG, Templates};
use crate::xml::{Attribute, Element, Node, XmlDocument, parse_bytes};

/// Имя элемента, задающего родительский файл.
pub const PARENT_TAG: &str = "_parent";

/// Атрибут имени родительского файла.
pub const PARENT_FILE_ATTR: &str = "File";

/// Атрибут «не наследовать» у элемента.
pub const NO_INHERIT_ATTR: &str = "_noinherit";

/// Атрибут «удалить унаследованный тег».
pub const INHERIT_REMOVE_ATTR: &str = "_inheritRemove";

/// Предел вложенности `_parent` и `_template`: защита от циклов.
const MAX_DEPTH: usize = 16;

/// Цепочка документов: дальний предок первым, сам документ последним.
///
/// `_parent` ищется только среди элементов верхнего уровня; берётся первый.
/// `load` получает имя файла без расширения. Отсутствующий или нечитаемый
/// предок обрывает цепочку без ошибки: документ открывается без наследования.
pub fn chain(
	document: &XmlDocument,
	load: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Vec<XmlDocument> {
	let mut documents = vec![document.clone()];
	let mut loaded: HashSet<String> = HashSet::new();
	let mut current = document.clone();

	while documents.len() < MAX_DEPTH {
		let Some(name) = parent_name(&current) else {
			break;
		};

		if !loaded.insert(name.clone()) {
			break;
		}

		let Some(source) = load(&name) else {
			break;
		};
		let Ok(parent) = parse_bytes(&source) else {
			break;
		};

		// Взаимные `_parent` двух файлов дают цепочку из двух документов, а не цикл.
		if documents.contains(&parent) {
			break;
		}

		documents.push(parent.clone());
		current = parent;
	}

	documents.reverse();

	documents
}

/// Сливает документы цепочки в один (без узлов `_templates` и `_parent`).
pub fn merge_all(documents: &[XmlDocument]) -> Option<XmlDocument> {
	let mut result = None;

	for document in documents {
		result = Some(merge_documents(result.as_ref(), document));
	}

	result
}

/// Сливает предка и документ: значения документа побеждают.
pub fn merge_one(base: &XmlDocument, over: &XmlDocument) -> XmlDocument {
	merge_documents(Some(base), over)
}

/// Сливает элементы: значения `over` побеждают, дети базы идут первыми.
///
/// `_inheritRemove="true"` у `over` удаляет унаследованный тег;
/// `_noinherit="true"` отбрасывает базу целиком.
pub fn merge_element(base: Option<&Element>, over: &Element) -> Option<Element> {
	if is_true(over, INHERIT_REMOVE_ATTR) {
		return None;
	}

	let base = base.filter(|_| !is_true(over, NO_INHERIT_ATTR));
	let mut attributes: Vec<Attribute> = Vec::new();

	if let Some(base) = base {
		attributes.extend(
			base.attributes
				.iter()
				.filter(|attribute| !is_meta_attribute(&attribute.name))
				.cloned(),
		);
	}

	for attribute in &over.attributes {
		if is_meta_attribute(&attribute.name) {
			continue;
		}

		match attributes
			.iter_mut()
			.find(|existing| existing.name == attribute.name)
		{
			Some(existing) => *existing = attribute.clone(),
			None => attributes.push(attribute.clone()),
		}
	}

	let base_children = base.map(element_children).unwrap_or_default();
	let over_children = element_children(over);
	let mut children = Vec::new();

	// Дети базы сохраняют порядок: i-й ребёнок over с тем же именем
	// накладывается на i-го ребёнка базы, остальные дети over идут после.
	let mut over_positions: HashMap<&str, Vec<usize>> = HashMap::new();

	for (position, child) in over_children.iter().enumerate() {
		over_positions
			.entry(child.name.as_str())
			.or_default()
			.push(position);
	}

	let mut counters: HashMap<&str, usize> = HashMap::new();
	let mut paired = vec![false; over_children.len()];

	for base_child in &base_children {
		let counter = counters.entry(base_child.name.as_str()).or_default();
		let index = *counter;

		*counter += 1;

		let position = over_positions
			.get(base_child.name.as_str())
			.and_then(|positions| positions.get(index))
			.copied();
		let merged = match position {
			Some(position) => {
				paired[position] = true;

				merge_element(Some(base_child), over_children[position])
			}
			None => merge_element(None, base_child),
		};

		if let Some(merged) = merged {
			children.push(merged);
		}
	}

	for (position, over_child) in over_children.iter().enumerate() {
		if paired[position] {
			continue;
		}

		if let Some(merged) = merge_element(None, over_child) {
			children.push(merged);
		}
	}

	let self_closing = children.is_empty() && over.self_closing;

	Some(Element {
		name: over.name.clone(),
		attributes,
		children: children.into_iter().map(Node::Element).collect(),
		self_closing,
		tail_spacing: over.tail_spacing.clone(),
		end_spacing: over.end_spacing.clone(),
	})
}

/// Разворачивает `_template` в готовом виде: шаблонные атрибуты и дети
/// становятся явными, `_template`/`_noinherit`/`_inheritRemove` из вида удаляются.
pub fn expand_templates(document: &mut XmlDocument, templates: &Templates) {
	expand_element(&mut document.root, templates, 0);

	for node in &mut document.epilog {
		if let Node::Element(element) = node {
			expand_element(element, templates, 0);
		}
	}
}

/// Разворачивает шаблон у элемента и рекурсивно у его детей.
fn expand_element(element: &mut Element, templates: &Templates, depth: usize) {
	if depth > MAX_DEPTH {
		return;
	}

	let name = element
		.attr(TEMPLATE_ATTR)
		.map(str::trim)
		.filter(|name| !name.is_empty())
		.map(str::to_owned);

	if let Some(name) = name
		&& let Some(template) = templates.template_node(&element.name, &name)
	{
		let mut base = template.clone();

		expand_element(&mut base, templates, depth + 1);

		let merged = if is_true(element, NO_INHERIT_ATTR) {
			merge_element(None, element)
		} else {
			merge_element(Some(&base), element)
		};

		if let Some(mut merged) = merged {
			merged.remove_attr(TEMPLATE_ATTR);
			*element = merged;
		}
	}

	// Служебные атрибуты в виде не нужны: они уже учтены слиянием.
	element.remove_attr(NO_INHERIT_ATTR);
	element.remove_attr(INHERIT_REMOVE_ATTR);

	for node in &mut element.children {
		if let Node::Element(child) = node {
			expand_element(child, templates, depth);
		}
	}
}

/// Сливает документы: элементы верхнего уровня совпадают по имени и индексу.
fn merge_documents(base: Option<&XmlDocument>, over: &XmlDocument) -> XmlDocument {
	let base_elements: Vec<&Element> = base
		.map(|base| {
			base.elements()
				.filter(|element| !is_meta_tag(&element.name))
				.collect()
		})
		.unwrap_or_default();
	let over_elements: Vec<&Element> = over
		.elements()
		.filter(|element| !is_meta_tag(&element.name))
		.collect();
	let mut base_positions: HashMap<&str, Vec<usize>> = HashMap::new();

	for (position, element) in base_elements.iter().enumerate() {
		base_positions
			.entry(element.name.as_str())
			.or_default()
			.push(position);
	}

	let mut counters: HashMap<&str, usize> = HashMap::new();
	let mut paired = vec![false; base_elements.len()];
	let mut elements = Vec::new();

	for over_element in &over_elements {
		let counter = counters.entry(over_element.name.as_str()).or_default();
		let index = *counter;

		*counter += 1;

		let base_element = base_positions
			.get(over_element.name.as_str())
			.and_then(|positions| positions.get(index))
			.copied()
			.map(|position| {
				paired[position] = true;

				base_elements[position]
			});

		if let Some(merged) = merge_element(base_element, over_element) {
			elements.push(merged);
		}
	}

	for (position, base_element) in base_elements.iter().enumerate() {
		if paired[position] {
			continue;
		}

		if let Some(merged) = merge_element(None, base_element) {
			elements.push(merged);
		}
	}

	let mut elements = elements.into_iter();
	let Some(root) = elements.next() else {
		// Документ без собственных элементов: вид совпадает с документом.
		return over.clone();
	};

	let mut result = over.clone();

	result.root = root;
	result.epilog = elements.map(Node::Element).collect();

	result
}

/// Имя файла предка: пустое и с путём игнорируется.
fn parent_name(document: &XmlDocument) -> Option<String> {
	let parent = document
		.elements()
		.find(|element| element.name == PARENT_TAG)?;
	let name = parent.attr(PARENT_FILE_ATTR)?.trim();

	is_file_name(name).then(|| name.to_owned())
}

/// Имя файла без пути и служебных компонентов.
fn is_file_name(name: &str) -> bool {
	!name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':', '\0'])
}

/// Дочерние элементы в порядке документа.
fn element_children(element: &Element) -> Vec<&Element> {
	element
		.children
		.iter()
		.filter_map(|node| match node {
			Node::Element(child) => Some(child),
			_ => None,
		})
		.collect()
}

/// Логический атрибут равен `true`.
fn is_true(element: &Element, name: &str) -> bool {
	element
		.attr(name)
		.is_some_and(|value| value.trim() == "true")
}

/// Служебный атрибут наследования: в вид не переносится.
fn is_meta_attribute(name: &str) -> bool {
	matches!(name, NO_INHERIT_ATTR | INHERIT_REMOVE_ATTR)
}

/// Служебный элемент: в вид не попадает.
fn is_meta_tag(name: &str) -> bool {
	matches!(name, PARENT_TAG | TEMPLATES_TAG)
}

#[cfg(test)]
mod tests;
