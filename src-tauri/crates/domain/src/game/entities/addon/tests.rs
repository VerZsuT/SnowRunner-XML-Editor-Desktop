//! Тесты модуля `addon`: границы запасов аддона.

use super::*;
use crate::xml::parse;

#[test]
fn запасы_аддона_ограничены_64000() {
	let document = parse(r#"<TruckData FuelCapacity="100" WaterCapacity="0" />"#).unwrap();
	let element = document.element("TruckData").unwrap();
	let data = AddonTruckData::read(&AttrReader::root(element, None), Some(64_000.0));

	for field in [
		&data.fuel_capacity,
		&data.water_capacity,
		&data.repairs_capacity,
		&data.wheel_repairs_capacity,
	] {
		let limit = field.descriptor.limit.unwrap();

		assert_eq!(limit.min, Some(0.0));
		assert_eq!(limit.max, Some(64_000.0));
		assert!(limit.fixed);
	}
}
