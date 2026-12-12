//! Сбор профиля автомобиля: основной файл, связанные документы и аддоны.

use std::collections::BTreeMap;

use crate::documents::types::{DocumentInfo, DocumentKind};
use crate::epf::{self, EpfDocument, EpfError, EpfScope, EpfVehicle, SelectorData};
use crate::game::GameFiles;

use super::super::Documents;
use super::{is_vehicle, open_graph_with};

/// Результат сбора профиля автомобиля.
pub struct CollectedVehicle {
	/// Профиль с основным файлом и выбранными частями графа.
	pub vehicle: EpfVehicle,

	/// Сколько связанных документов не удалось открыть.
	pub missing_related: u32,

	/// Сколько аддонов не удалось открыть.
	pub missing_addons: u32,
}

/// Профиль автомобиля с графом; открытые документы закрываются.
///
/// Закрываются только документы, открытые самим сбором: уже открытые в
/// редакторе остаются в памяти. `exportedAt` ставится профилю и каждой
/// собранной записи `related`/`addons`.
pub fn collect_vehicle(
	documents: &mut Documents,
	files: &GameFiles,
	main: &DocumentInfo,
	scope: EpfScope,
) -> Result<CollectedVehicle, EpfError> {
	collect_vehicle_with(documents, files, main, scope, true, false)
}

/// Batch-вариант [`collect_vehicle`]: граф не закрывается между автомобилями.
///
/// Общие двигатели, коробки, подвески и аддоны открываются один раз на пакет
/// экспорта; команда закрывает все документы одним `close_all` на любом исходе.
pub fn collect_vehicle_batch(
	documents: &mut Documents,
	files: &GameFiles,
	main: &DocumentInfo,
	scope: EpfScope,
) -> Result<CollectedVehicle, EpfError> {
	collect_vehicle_with(documents, files, main, scope, true, true)
}

/// Общая часть сбора профиля.
fn collect_vehicle_with(
	documents: &mut Documents,
	files: &GameFiles,
	main: &DocumentInfo,
	scope: EpfScope,
	raw: bool,
	keep_open: bool,
) -> Result<CollectedVehicle, EpfError> {
	if !scope.any() {
		return Err(EpfError::EmptyScope);
	}

	if !is_vehicle(main.kind) {
		return Err(EpfError::NotVehicle);
	}

	let now = epf::now_rfc3339();
	let mut data = SelectorData::new();
	let mut actions_data = BTreeMap::new();

	if scope.main {
		data = epf::collect_fields(documents.get(&main.doc_id)?.document(), main.kind);
	}

	if scope.actions {
		actions_data = epf::collect_actions(
			documents.get(&main.doc_id)?.document(),
			main.kind,
			&main.name,
		);
	}

	let mut related = Vec::new();
	let mut addons = Vec::new();
	let mut missing_related = 0;
	let mut missing_addons = 0;

	if scope.related || scope.addons {
		let graph = open_graph_with(documents, files, main, scope.related, scope.addons, raw)?;

		if scope.related {
			for info in &graph.related {
				let record = collect_record(documents, info, &now)?;

				if record.data.is_empty() {
					continue;
				}

				related.push(record);
			}
		}

		if scope.addons {
			for info in &graph.addons {
				let record = collect_record(documents, info, &now)?;

				if record.data.is_empty() {
					continue;
				}

				addons.push(record);
			}
		}

		for (kind, _) in &graph.missing {
			if *kind == DocumentKind::Addon {
				missing_addons += 1;
			} else {
				missing_related += 1;
			}
		}

		if !keep_open {
			for doc_id in &graph.opened {
				let _ = documents.close(doc_id, true);
			}
		}
	}

	Ok(CollectedVehicle {
		vehicle: EpfVehicle {
			info: epf::info_for(main),
			exported_at: Some(now),
			data,
			actions_data,
			related,
			addons,
		},
		missing_related,
		missing_addons,
	})
}

/// Запись связанного документа/аддона с редактируемыми полями.
fn collect_record(
	documents: &Documents,
	info: &DocumentInfo,
	now: &str,
) -> Result<EpfDocument, EpfError> {
	let data = epf::collect_fields(documents.get(&info.doc_id)?.document(), info.kind);

	Ok(EpfDocument {
		kind: info.kind,
		name: info.name.clone(),
		dlc: info.dlc.clone(),
		mod_name: info.mod_name.clone(),
		archive_name: info.archive_name.clone(),
		exported_at: Some(now.to_owned()),
		data,
	})
}
