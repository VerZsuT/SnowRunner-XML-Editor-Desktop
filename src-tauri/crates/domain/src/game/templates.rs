//! Шаблоны `_templates`: значения атрибутов по умолчанию.
//!
//! Модель игры читает атрибут элемента, а если его нет — ищет значение
//! в шаблоне `_templates` (с учётом `_template` у элемента и его предков).
//! Шаблоны цепочки документов `_parent` и подключённые по `Include` файлы
//! сливаются в одно дерево: определения ребёнка главнее, локальные главнее
//! подключённых.

use std::sync::Arc;

use crate::xml::{Element, Node, XmlDocument, parse_bytes};

/// Имя тега шаблонов.
pub const TEMPLATES_TAG: &str = "_templates";

/// Атрибут ссылки на шаблон.
pub const TEMPLATE_ATTR: &str = "_template";

/// Атрибут подключения файла шаблонов.
pub const INCLUDE_ATTR: &str = "Include";

/// Предел вложенности `_template`/`Include`: защита от циклов.
const MAX_DEPTH: usize = 16;

/// Найденный элемент шаблона вместе с его родителем.
#[derive(Debug, Clone, Copy)]
struct Found<'a> {
	/// Элемент шаблона.
	element: &'a Element,
	/// Родитель элемента в дереве шаблонов.
	parent: Option<&'a Element>,
}

/// Слитые шаблоны документов и подключённых файлов.
#[derive(Debug, Clone)]
pub struct Templates {
	/// Единый элемент `_templates`.
	element: Element,
}

impl Templates {
	/// Разбирает шаблоны документа и подключённые по `Include` файлы.
	///
	/// `load` получает имя файла без расширения и возвращает его содержимое.
	pub fn from_document(
		document: &XmlDocument,
		load: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
	) -> Option<Self> {
		Self::from_documents(std::slice::from_ref(document), load)
	}

	/// Разбирает шаблоны цепочки документов: `_parent` от дальнего предка до ребёнка.
	pub fn from_documents(
		documents: &[XmlDocument],
		load: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
	) -> Option<Self> {
		Self::from_documents_with(documents, &mut |name| {
			let source = load(name)?;

			parse_bytes(&source).ok().map(Arc::new)
		})
	}

	/// Разбирает шаблоны цепочки, где `load` возвращает уже разобранный файл.
	///
	/// Нужен приложениям с кэшем разбора: список аддонов и траков строит вид
	/// на каждый файл, и общий файл `_templates` не должен разбираться заново.
	pub fn from_documents_with(
		documents: &[XmlDocument],
		load: &mut dyn FnMut(&str) -> Option<Arc<XmlDocument>>,
	) -> Option<Self> {
		let mut element = Element::new(TEMPLATES_TAG);
		let mut loaded = Vec::new();
		let mut found = false;

		// Подключения — в порядке цепочки от ребёнка к предку.
		for document in documents.iter().rev() {
			let Some(templates) = document.element(TEMPLATES_TAG) else {
				continue;
			};

			found = true;

			if let Some(name) = include_name(templates) {
				merge_include(&mut element, name, load, &mut loaded, 0);
			}
		}

		// Локальные определения — от предка к ребёнку: побеждает последнее.
		for document in documents {
			if let Some(templates) = document.element(TEMPLATES_TAG) {
				merge_templates(&mut element, templates);
			}
		}

		found.then_some(Self { element })
	}

	/// Элемент шаблона по имени контейнера и имени определения.
	pub fn template_node(&self, tag: &str, name: &str) -> Option<&Element> {
		self.select_path(&[tag, name]).map(|found| found.element)
	}

	/// Значение атрибута из шаблона для элемента.
	///
	/// `ancestors` — предки элемента от корня к родителю.
	pub fn get_value(
		&self,
		ancestors: &[&Element],
		element: &Element,
		attr: &str,
	) -> Option<String> {
		let mut chain: Vec<&Element> = ancestors.to_vec();

		chain.push(element);

		for index in (0..chain.len()).rev() {
			let target = chain[index];
			let Some(name) = target
				.attr(TEMPLATE_ATTR)
				.map(str::trim)
				.filter(|name| !name.is_empty())
			else {
				continue;
			};
			let mut path = vec![target.name.as_str(), name];

			if index + 1 < chain.len() {
				path.push(element.name.as_str());
			}

			if let Some(found) = self.select_path(&path)
				&& let Some(value) = self.read_template(element, &found, attr, 0)
			{
				return Some(value);
			}

			return None;
		}

		None
	}

	/// Значение атрибута по найденному шаблону.
	fn read_template(
		&self,
		element: &Element,
		found: &Found<'_>,
		attr: &str,
		depth: usize,
	) -> Option<String> {
		if depth > MAX_DEPTH {
			return None;
		}

		if found
			.parent
			.is_some_and(|parent| parent.name == element.name)
		{
			if let Some(value) = found.element.attr_value(attr) {
				return Some(value);
			}

			return self.extra(element, found.element, attr, depth);
		}

		if let Some(child) = find_descendant(found.element, &element.name)
			&& let Some(value) = child.attr_value(attr)
			&& !value.is_empty()
		{
			return Some(value);
		}

		self.extra(element, found.element, attr, depth)
	}

	/// Переходит к шаблону, на который ссылается найденный шаблон.
	fn extra(
		&self,
		element: &Element,
		template: &Element,
		attr: &str,
		depth: usize,
	) -> Option<String> {
		let name = template
			.attr(TEMPLATE_ATTR)
			.map(str::trim)
			.filter(|name| !name.is_empty())?;
		let found = self.select_path(&[template.name.as_str(), name])?;

		self.read_template(element, &found, attr, depth + 1)
	}

	/// Ищет в шаблонах потомка по цепочке имён тегов.
	fn select_path(&self, path: &[&str]) -> Option<Found<'_>> {
		let (first, rest) = path.split_first()?;
		let (element, parent) = find_descendant_with_parent(&self.element, first)?;

		if rest.is_empty() {
			return Some(Found {
				element,
				parent: Some(parent),
			});
		}

		select_chain(element, rest)
	}
}

/// Имя подключаемого файла шаблонов: без пути и служебных компонентов.
fn is_include_name(name: &str) -> bool {
	!name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':', '\0'])
}

/// Имя файла из атрибута `Include`, если оно допустимо.
fn include_name(templates: &Element) -> Option<&str> {
	templates
		.attr(INCLUDE_ATTR)
		.map(str::trim)
		.filter(|name| is_include_name(name))
}

/// Подключает файл шаблонов и его собственные подключения.
fn merge_include(
	target: &mut Element,
	name: &str,
	load: &mut dyn FnMut(&str) -> Option<Arc<XmlDocument>>,
	loaded: &mut Vec<String>,
	depth: usize,
) {
	if depth > MAX_DEPTH || loaded.iter().any(|loaded_name| loaded_name == name) {
		return;
	}

	loaded.push(name.to_owned());

	let Some(document) = load(name) else {
		return;
	};
	let Some(templates) = document.element(TEMPLATES_TAG) else {
		return;
	};

	if let Some(inner) = include_name(templates) {
		let inner = inner.to_owned();

		merge_include(target, &inner, load, loaded, depth + 1);
	}

	merge_templates(target, templates);
}

/// Сливает контейнеры шаблонов по имени тега.
fn merge_templates(target: &mut Element, source: &Element) {
	for node in &source.children {
		let Node::Element(container) = node else {
			continue;
		};

		match find_child_mut(target, &container.name) {
			Some(existing) => merge_container(existing, container),
			None => push_child(target, container.clone()),
		}
	}
}

/// Сливает определения внутри контейнера по имени тега: побеждает последнее.
fn merge_container(target: &mut Element, source: &Element) {
	for node in &source.children {
		let Node::Element(definition) = node else {
			continue;
		};

		match find_child_mut(target, &definition.name) {
			Some(existing) => *existing = definition.clone(),
			None => push_child(target, definition.clone()),
		}
	}
}

/// Дочерний элемент по имени для изменения.
fn find_child_mut<'a>(element: &'a mut Element, name: &str) -> Option<&'a mut Element> {
	element.children.iter_mut().find_map(|node| match node {
		Node::Element(child) if child.name == name => Some(child),
		_ => None,
	})
}

/// Добавляет дочерний элемент.
fn push_child(element: &mut Element, child: Element) {
	element.self_closing = false;
	element.children.push(Node::Element(child));
}

/// Ищет потомка по цепочке имён тегов.
fn select_chain<'a>(root: &'a Element, path: &[&str]) -> Option<Found<'a>> {
	let (first, rest) = path.split_first()?;
	let (element, parent) = find_descendant_with_parent(root, first)?;

	if rest.is_empty() {
		return Some(Found {
			element,
			parent: Some(parent),
		});
	}

	select_chain(element, rest)
}

/// Ищет первого потомка с указанным именем вместе с родителем.
fn find_descendant_with_parent<'a>(
	root: &'a Element,
	name: &str,
) -> Option<(&'a Element, &'a Element)> {
	for node in &root.children {
		let Node::Element(child) = node else {
			continue;
		};

		if child.name == name {
			return Some((child, root));
		}

		if let Some(found) = find_descendant_with_parent(child, name) {
			return Some(found);
		}
	}

	None
}

/// Ищет первого потомка с указанным именем.
fn find_descendant<'a>(root: &'a Element, name: &str) -> Option<&'a Element> {
	find_descendant_with_parent(root, name).map(|(element, _)| element)
}

#[cfg(test)]
mod tests;
