//! Тесты модуля `wheel`: трение колеса.

use super::*;
use crate::xml::parse;

/// Трение из элемента WheelFriction.
fn friction(source: &str) -> BaseWheelFriction {
	let document = parse(source).unwrap();
	let element = document.element("WheelFriction").unwrap();

	BaseWheelFriction::read(&AttrReader::root(element, None))
}

#[test]
fn трение_с_дорогой_по_умолчанию_равно_трению_с_грунтом() {
	let default = friction("<WheelFriction />");

	assert_eq!(default.body_friction.value, None);
	assert_eq!(default.body_friction_asphalt.resolved(), Some(&1.0));

	let custom = friction(r#"<WheelFriction BodyFriction="0.6" />"#);

	assert_eq!(custom.body_friction_asphalt.value, None);
	assert_eq!(custom.body_friction_asphalt.resolved(), Some(&0.6));

	let explicit = friction(r#"<WheelFriction BodyFriction="0.6" BodyFrictionAsphalt="0.9" />"#);

	assert_eq!(explicit.body_friction_asphalt.value, Some(0.9));
}

#[test]
fn трение_с_грязью_допускает_ноль() {
	let value = friction("<WheelFriction />");
	let substance = value.substance_friction.descriptor.limit.unwrap();

	assert_eq!(substance.min, Some(0.0));
	assert_eq!(substance.max, Some(10.0));
	assert_eq!(value.body_friction.descriptor.limit.unwrap().min, Some(0.1));
}
