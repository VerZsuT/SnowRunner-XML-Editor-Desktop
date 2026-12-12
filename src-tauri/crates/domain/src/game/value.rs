//! Значения полей: разбор строк XML и единый формат записи.
//!
//! Разбор повторяет `AttrValue` из текущей модели: числа разбираются как
//! `Number.parseInt`/`Number.parseFloat` (по префиксу), логическое значение —
//! строго строка `true`.
//!
//! [`FieldValue`] — типизированное значение поля, которое приходит из Tauri и
//! MCP. В XML попадает строка, поэтому формат значения задан в одном месте —
//! [`format`]: интерфейс и MCP не преобразуют значения сами.

use serde::{Deserialize, Serialize};
use specta::Type;

use super::position::Position;

/// Значение поля документа: то, что интерфейс и MCP передают на запись.
///
/// В XML значение всегда попадает строкой: функция `format` приводит его к
/// тексту атрибута, `Null` удаляет атрибут.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", tag = "kind", content = "value")]
pub enum FieldValue {
	/// Готовая строка атрибута; не разбирается и не переформатируется.
	String(String),

	/// Число: записывается как `String(number)`.
	Number(f64),

	/// Логическое значение: записывается как `true`/`false`.
	Bool(bool),

	/// Список строк: записывается через запятую без пробелов.
	List(Vec<String>),

	/// Позиция с координатами `(x; y; z)`.
	Position(Position),

	/// Атрибут нужно удалить.
	Null,
}

/// Приводит типизированное значение к тексту атрибута.
///
/// `None` означает «удалить атрибут». Формат совпадает с историческим
/// `formatValue` интерфейса: числа — `String(number)`, `bool` — `true`/`false`,
/// список — через запятую, позиция — `(x; y; z)`.
pub fn format(value: &FieldValue) -> Option<String> {
	match value {
		FieldValue::String(value) => Some(value.clone()),
		FieldValue::Number(value) => Some(value.to_string()),
		FieldValue::Bool(value) => Some(value.to_string()),
		FieldValue::List(values) => Some(values.join(",")),
		FieldValue::Position(value) => Some(value.format()),
		FieldValue::Null => None,
	}
}

/// Разбирает целое по префиксу строки, как `Number.parseInt`.
pub fn parse_integer(value: &str) -> Option<i64> {
	let text = value.trim_start();
	let bytes = text.as_bytes();
	let mut index = 0;

	if matches!(bytes.first(), Some(&b'+' | &b'-')) {
		index = 1;
	}

	let digits = index;

	while bytes.get(index).is_some_and(u8::is_ascii_digit) {
		index += 1;
	}

	if index == digits {
		return None;
	}

	text[..index].parse::<i64>().ok()
}

/// Разбирает число с плавающей точкой по префиксу строки, как `Number.parseFloat`.
pub fn parse_float(value: &str) -> Option<f64> {
	let text = value.trim_start();
	let bytes = text.as_bytes();
	let mut index = 0;

	if matches!(bytes.first(), Some(&b'+' | &b'-')) {
		index = 1;
	}

	let mut digits = 0;

	while bytes.get(index).is_some_and(u8::is_ascii_digit) {
		index += 1;
		digits += 1;
	}

	if bytes.get(index) == Some(&b'.') {
		index += 1;

		while bytes.get(index).is_some_and(u8::is_ascii_digit) {
			index += 1;
			digits += 1;
		}
	}

	if digits == 0 {
		return None;
	}

	if matches!(bytes.get(index), Some(&b'e' | &b'E')) {
		let exponent = index;

		index += 1;

		if matches!(bytes.get(index), Some(&b'+' | &b'-')) {
			index += 1;
		}

		let exponent_digits = index;

		while bytes.get(index).is_some_and(u8::is_ascii_digit) {
			index += 1;
		}

		if index == exponent_digits {
			index = exponent;
		}
	}

	text[..index].parse::<f64>().ok()
}

/// Разбирает логическое значение так же, как модель: только строгое `true`.
pub fn parse_boolean(value: &str) -> bool {
	value == "true"
}

/// Разбирает список строк через запятую (`First, Second`).
///
/// Пустые значения отбрасываются, пустой хвост после последней запятой — тоже.
pub fn parse_list(value: &str) -> Vec<String> {
	let mut items: Vec<String> = value
		.split(',')
		.map(|item| item.trim().to_owned())
		.collect();

	if items.last().is_some_and(String::is_empty) {
		items.pop();
	}

	items.retain(|item| !item.is_empty());

	items
}

#[cfg(test)]
mod tests;
