//! Тесты модуля `truck_data`: колесо трака и запасы.

use super::*;
use crate::game::entities::truck::TruckData;
use crate::xml::parse;

/// Колесо из элемента Wheel.
fn wheel(source: &str) -> TruckWheel {
	let document = parse(source).unwrap();
	let element = document.element("Wheel").unwrap();

	TruckWheel::read(&AttrReader::root(element, None))
}

#[test]
fn читает_правую_сторону_колеса() {
	let right = wheel(r#"<Wheel RightSide="true" RightSize="false" Pos="(1; 2; 3)" />"#);

	assert_eq!(right.right_side.value, Some(true));

	let plain = wheel(r#"<Wheel RightSize="true" />"#);

	assert_eq!(
		plain.right_side.value, None,
		"атрибут RightSize не читается"
	);
	assert_eq!(plain.right_side.default_value, Some(false));
}

#[test]
fn положение_колеса_только_спереди_или_сзади() {
	let wheel = wheel("<Wheel />");

	assert_eq!(WHEEL_LOCATIONS, ["front", "rear"]);
	assert_eq!(wheel.location.value, None);
	assert_eq!(wheel.location.default_value.as_deref(), Some("front"));
	assert_eq!(
		wheel.location.descriptor.options.clone().unwrap(),
		WHEEL_LOCATIONS.map(str::to_owned)
	);
}

#[test]
fn запасы_трака_без_верхней_границы() {
	let document = parse(r#"<TruckData FuelCapacity="100" />"#).unwrap();
	let element = document.element("TruckData").unwrap();
	let data = TruckData::read(&AttrReader::root(element, None));
	let limit = data.fuel_capacity.descriptor.limit.unwrap();

	assert_eq!(limit.min, Some(0.0));
	assert_eq!(limit.max, None);
	assert!(limit.fixed);
	assert_eq!(
		data.wheel_repairs_capacity.descriptor.limit.unwrap().max,
		None
	);
}
