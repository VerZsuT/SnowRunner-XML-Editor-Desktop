//! Тесты модуля `value`: разбор значений атрибутов и формат записи.

use super::*;

#[test]
fn форматирует_строку_как_есть() {
	assert_eq!(
		format(&FieldValue::String("A & B".to_owned())).as_deref(),
		Some("A & B")
	);
	assert_eq!(
		format(&FieldValue::String(String::new())).as_deref(),
		Some("")
	);
}

#[test]
fn форматирует_числа() {
	assert_eq!(format(&FieldValue::Number(210.0)).as_deref(), Some("210"));
	assert_eq!(format(&FieldValue::Number(1.5)).as_deref(), Some("1.5"));
	assert_eq!(format(&FieldValue::Number(-0.25)).as_deref(), Some("-0.25"));
}

#[test]
fn форматирует_логическое() {
	assert_eq!(format(&FieldValue::Bool(true)).as_deref(), Some("true"));
	assert_eq!(format(&FieldValue::Bool(false)).as_deref(), Some("false"));
}

#[test]
fn форматирует_список() {
	let value = FieldValue::List(vec!["RU".to_owned(), "US".to_owned()]);

	assert_eq!(format(&value).as_deref(), Some("RU,US"));
	assert_eq!(format(&FieldValue::List(Vec::new())).as_deref(), Some(""));
}

#[test]
fn форматирует_позицию() {
	let position = Position::new(1.5, 2.0, -3.0);

	assert_eq!(
		format(&FieldValue::Position(position)).as_deref(),
		Some("(1.5; 2; -3)")
	);
}

#[test]
fn null_означает_удаление() {
	assert_eq!(format(&FieldValue::Null), None);
}

#[test]
fn формат_совпадает_с_примерами_интерфейса() {
	// Векторы повторяют `formatValue` из `src/api/fields.ts`: одинаковые
	// значения дают одинаковый XML.
	let vectors: [(FieldValue, &str); 6] = [
		(FieldValue::String("300".to_owned()), "300"),
		(FieldValue::Number(210.0), "210"),
		(FieldValue::Number(1.5), "1.5"),
		(FieldValue::Bool(true), "true"),
		(
			FieldValue::List(vec!["RU".to_owned(), "US".to_owned()]),
			"RU,US",
		),
		(
			FieldValue::Position(Position::new(1.5, 2.0, -3.0)),
			"(1.5; 2; -3)",
		),
	];

	for (value, expected) in vectors {
		assert_eq!(format(&value).as_deref(), Some(expected), "{value:?}");
	}
}

#[test]
fn разбирает_целые() {
	assert_eq!(parse_integer("42"), Some(42));
	assert_eq!(parse_integer(" -7"), Some(-7));
	assert_eq!(parse_integer("+3px"), Some(3));
	assert_eq!(parse_integer("3.9"), Some(3));
	assert_eq!(parse_integer("abc"), None);
	assert_eq!(parse_integer(""), None);
}

#[test]
fn разбирает_числа() {
	assert_eq!(parse_float("1.5"), Some(1.5));
	assert_eq!(parse_float("-0.25e-2"), Some(-0.0025));
	assert_eq!(parse_float(".5"), Some(0.5));
	assert_eq!(parse_float("2"), Some(2.0));
	assert_eq!(parse_float("2e"), Some(2.0));
	assert_eq!(parse_float("x"), None);
}

#[test]
fn разбирает_списки() {
	assert_eq!(parse_list("A, B ,C"), vec!["A", "B", "C"]);
	assert_eq!(parse_list("A,B,"), vec!["A", "B"]);
	assert!(parse_list("").is_empty());
}

#[test]
fn разбирает_логические() {
	assert!(parse_boolean("true"));
	assert!(!parse_boolean("True"));
	assert!(!parse_boolean("1"));
}
