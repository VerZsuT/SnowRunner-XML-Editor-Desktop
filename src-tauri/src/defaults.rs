//! Стандартные значения параметров из встроенной выгрузки игры.
//!
//! Выгрузка (формат v2) собирается генератором `sxmle-app::defaults::generate`
//! из чистого архива последней версии игры и встроена в бинарник сжатым JSON.
//! Распаковывается один раз при первом обращении. Битый или отсутствующий ассет
//! не роняет программу: значения не находятся, сброс возвращает `total = 0`,
//! а интерфейс показывает предупреждение вместо ложного успеха.

use std::sync::OnceLock;

use sxmle_app::action_baselines::ActionBaseline;
use sxmle_app::defaults::{FileDefaults, Store};
use sxmle_app::documents::DocumentInfo;

pub use sxmle_app::defaults::DefaultValue;

static STORE: OnceLock<Option<Store>> = OnceLock::new();

/// Значения по умолчанию открытого документа.
pub fn values(info: &DocumentInfo) -> Vec<DefaultValue> {
	store().map(|store| store.values(info)).unwrap_or_default()
}

/// Базовое состояние действий трака из выгрузки; `None` — файла нет.
pub fn action(info: &DocumentInfo) -> Option<ActionBaseline> {
	store().and_then(|store| store.action(info))
}

/// Значения по умолчанию открытого документа по путям текущей модели.
pub fn attributes(info: &DocumentInfo) -> FileDefaults {
	store()
		.map(|store| store.attributes(info))
		.unwrap_or_default()
}

/// Выгрузка v2 содержит файл документа: только тогда допустимо снять метку.
pub fn authoritative(info: &DocumentInfo) -> bool {
	store().is_some_and(|store| store.contains(info))
}

/// Загруженная выгрузка; `None` при ошибке формата или распаковки.
fn store() -> Option<&'static Store> {
	STORE.get_or_init(load).as_ref()
}

/// Читает и распаковывает встроенный ассет.
fn load() -> Option<Store> {
	Store::from_gz(include_bytes!("../assets/defaults.json.gz")).ok()
}
#[cfg(test)]
mod tests {
	use super::*;
	use sxmle_app::documents::DocumentKind;

	/// Сведения о документе с заданным именем записи архива.
	fn info(kind: DocumentKind, archive_name: &str) -> DocumentInfo {
		DocumentInfo {
			doc_id: "doc-1".to_owned(),
			kind,
			name: "file".to_owned(),
			path: String::new(),
			archive_name: archive_name.to_owned(),
			dlc: None,
			mod_name: None,
			revision: 0,
			dirty: false,
		}
	}

	#[test]
	fn выгрузка_v3_читается() {
		let store = store().expect("ассет v3 загружается");

		assert_eq!(store.meta().schema_version, 3);
		assert!(store.meta().files > 0);
		assert!(store.meta().fields > 0);
		assert!(store.meta().actions > 0);
	}

	#[test]
	fn значения_ищутся_по_имени_записи_архива() {
		let info = info(
			DocumentKind::Winches,
			r"[media]\classes\winches\winches_medium_trucks.xml",
		);
		let values = values(&info);

		assert!(values.iter().any(|value| {
			value.selector == "/WinchVariants/Winch"
				&& value.name == "Length"
				&& value.value == "14"
		}));
		assert!(!attributes(&info).is_empty());
		assert!(authoritative(&info));
	}

	#[test]
	fn модовый_файл_не_authoritative() {
		let info = info(DocumentKind::Truck, r"classes\trucks\ank_mk38.xml");

		assert!(values(&info).is_empty());
		assert!(attributes(&info).is_empty());
		assert!(!authoritative(&info));
		assert_eq!(action(&info), None);
	}

	#[test]
	fn базовые_действия_трака_есть_в_выгрузке() {
		let info = info(DocumentKind::Truck, r"[media]\classes\trucks\ank_mk38.xml");

		assert!(
			action(&info).is_some(),
			"для трака основной игры есть базовые действия"
		);
	}

	#[test]
	fn отсутствующий_файл_не_authoritative() {
		let info = info(
			DocumentKind::Truck,
			r"[media]\classes\trucks\no_such_file.xml",
		);

		assert!(values(&info).is_empty());
		assert!(!authoritative(&info));
	}
}
