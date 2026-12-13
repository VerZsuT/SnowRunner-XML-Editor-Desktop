//! Граф автомобиля: связанные документы по сокетам и установленные аддоны.
//!
//! Граф строится в одну сторону: от основного файла к его сокетам и аддонам.
//! Здесь живут сценарии обмена: [`collect_vehicle`] собирает профиль `.epf`,
//! [`apply_vehicle`] применяет профиль к открытым документам. Чистый формат
//! файла остаётся в [`crate::epf`].
//!
//! Общие связанные документы (двигатель, коробка, подвеска, лебёдка, колёса)
//! могут использоваться несколькими траками. [`SharedTracker`] на один пакет
//! импорта решает, чья запись свежее: более поздняя `exportedAt` перезаписывает
//! ранее применённую, старая/равная пропускается.
//!
//! Граф работает с `Documents` и поэтому живёт внутри `documents`
//! (план 15, §4.8): зависимости — `documents::graph → documents::types`,
//! `documents::graph → epf`, `types` ни от `graph`, ни от `documents` не зависит.
//! Публичный путь `sxmle_app::graph` сохраняет модуль-шим `crate::graph`.

mod apply;
mod collect;

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::path::Path;

use sxmle_domain::game::entities::Truck;

use super::Documents;
use super::types::{DocumentError, DocumentInfo, DocumentKind};
use crate::epf::EpfError;
use crate::game::{GameFiles, is_mod_reference};

pub use crate::documents::types::{SharedRecord, SharedTracker};
pub use apply::{AppliedVehicle, apply_vehicle, apply_vehicle_batch};
pub use collect::{CollectedVehicle, collect_vehicle, collect_vehicle_batch};

/// Открытые документы автомобиля.
pub struct VehicleGraph {
	/// Основной документ.
	pub main: DocumentInfo,

	/// Связанные документы: двигатели, коробки, подвески, лебёдки, колёса.
	pub related: Vec<DocumentInfo>,

	/// Установленные аддоны.
	pub addons: Vec<DocumentInfo>,

	/// Документы, которые трак упоминает, но открыть не удалось.
	pub missing: Vec<(DocumentKind, String)>,

	/// Документы, открытые именно этим построением графа.
	///
	/// Нужны, чтобы закрыть только их и не зависеть от `documents.list()`
	/// (клонирование и сортировка всего реестра на каждый автомобиль).
	pub opened: Vec<String>,
}

impl VehicleGraph {
	/// Все документы графа, включая основной.
	pub fn all(&self) -> impl Iterator<Item = &DocumentInfo> {
		std::iter::once(&self.main)
			.chain(self.related.iter())
			.chain(self.addons.iter())
	}
}

/// Открывает выбранные части графа: связанные документы и/или аддоны.
///
/// Повторно открытые документы возвращаются из реестра: правки в памяти не
/// теряются. Отсутствующий или нечитаемый файл пропускается и попадает в
/// [`VehicleGraph::missing`].
pub fn open_graph(
	documents: &mut Documents,
	files: &GameFiles,
	main: &DocumentInfo,
	related: bool,
	addons: bool,
) -> Result<VehicleGraph, DocumentError> {
	open_graph_with(documents, files, main, related, addons, false)
}

/// Вариант [`open_graph`] для batch-сценариев: связанные и аддоны открываются
/// без эффективного вида.
///
/// Вид не нужен импорту и экспорту, а его построение (предки и шаблоны) —
/// заметная доля времени массового обмена. Документы, открытые с видом раньше,
/// сохраняют его: пересборка вида выполняется при правке (`edit_raw`).
pub fn open_graph_batch(
	documents: &mut Documents,
	files: &GameFiles,
	main: &DocumentInfo,
	related: bool,
	addons: bool,
) -> Result<VehicleGraph, DocumentError> {
	open_graph_with(documents, files, main, related, addons, true)
}

/// Общая часть построения графа.
fn open_graph_with(
	documents: &mut Documents,
	files: &GameFiles,
	main: &DocumentInfo,
	related: bool,
	addons: bool,
	raw: bool,
) -> Result<VehicleGraph, DocumentError> {
	if !is_vehicle(main.kind) {
		return Err(DocumentError::Epf(EpfError::NotVehicle));
	}

	let mut graph = VehicleGraph {
		main: main.clone(),
		related: Vec::new(),
		addons: Vec::new(),
		missing: Vec::new(),
		opened: Vec::new(),
	};

	if related {
		for (kind, name) in related_parts(documents, main)? {
			let Some(path) = files.resolve(kind.folder(), &name) else {
				// Ссылка на файл неустановленного мода — не ошибка: игра такую
				// строку молча пропускает, поэтому в missing она не попадает.
				if !is_mod_reference(&name) {
					graph.missing.push((kind, name));
				}

				continue;
			};
			let already = documents.is_open(&path);
			let opened = if raw {
				documents.open_at_raw(files, kind, &path)
			} else {
				documents.open_at(files, kind, &path)
			};

			match opened {
				Ok(info) => {
					if !already {
						graph.opened.push(info.doc_id.clone());
					}

					graph.related.push(info);
				}
				Err(_) => graph.missing.push((kind, name)),
			}
		}
	}

	if addons {
		// Установленные типы читаются из реального дерева основного документа:
		// `addon_files` раньше открывал файл трака повторно.
		let installed = installed_types(documents, main);

		// Ранний выход: у трака без сокетов аддонов результат пуст, обходить
		// каталог незачем.
		if !installed.is_empty() {
			for addon in files.installed_addon_files(&main.name, &installed) {
				let path = Path::new(&addon.path);
				let already = documents.is_open(path);
				let opened = if raw {
					documents.open_at_raw(files, DocumentKind::Addon, path)
				} else {
					documents.open_at(files, DocumentKind::Addon, path)
				};

				match opened {
					Ok(info) => {
						if !already {
							graph.opened.push(info.doc_id.clone());
						}

						graph.addons.push(info);
					}
					Err(_) => graph.missing.push((DocumentKind::Addon, addon.name)),
				}
			}
		}
	}

	Ok(graph)
}

/// Типы сокетов установки из реального дерева документа.
///
/// Читается реальное дерево, а не эффективный вид: так признак `installed`
/// остаётся прежним (наследованные через `_parent` сокеты не учитываются).
fn installed_types(documents: &Documents, main: &DocumentInfo) -> Vec<String> {
	let Ok(document) = documents.get(&main.doc_id) else {
		return Vec::new();
	};
	let Some(element) = document.document().element("Truck") else {
		return Vec::new();
	};

	GameFiles::installed_addon_types(&Truck::read(element, document.templates()))
}

/// Имена связанных документов из сокетов и совместимых колёс.
///
/// Сокет берёт значение поля или значение по умолчанию, имена — через запятую.
/// Повторы `(вид, имя)` схлопываются: один документ открывается один раз.
fn related_parts(
	documents: &Documents,
	main: &DocumentInfo,
) -> Result<Vec<(DocumentKind, String)>, DocumentError> {
	let truck = documents.truck(&main.doc_id)?;
	let mut parts = Vec::new();
	let mut seen = BTreeSet::new();

	let Some(data) = truck.truck_data else {
		return Ok(parts);
	};
	let sockets = [
		(DocumentKind::Engines, data.engine_socket),
		(DocumentKind::Gearboxes, data.gearbox_socket),
		(DocumentKind::Suspensions, data.suspension_socket),
		(DocumentKind::Winches, data.winch_upgrade_socket),
	];

	for (kind, socket) in sockets {
		let Some(socket) = socket else {
			continue;
		};
		let Some(value) = socket.r#type.resolved() else {
			continue;
		};

		for name in split_names(value) {
			if seen.insert((kind, name.clone())) {
				parts.push((kind, name));
			}
		}
	}

	for wheels in &data.compatible_wheels {
		let Some(name) = wheels.r#type.resolved() else {
			continue;
		};

		if seen.insert((DocumentKind::Wheels, name.clone())) {
			parts.push((DocumentKind::Wheels, name.clone()));
		}
	}

	Ok(parts)
}

/// Имена из строки сокета через запятую.
fn split_names(value: &str) -> Vec<String> {
	value
		.split(',')
		.map(str::trim)
		.filter(|name| !name.is_empty())
		.map(str::to_owned)
		.collect()
}

/// Документ входит в список траков/прицепов.
fn is_vehicle(kind: DocumentKind) -> bool {
	matches!(kind, DocumentKind::Truck | DocumentKind::Trailer)
}
