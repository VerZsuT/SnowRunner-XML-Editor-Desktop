//! Применение профиля автомобиля: основной файл, связанные документы и аддоны.

use sxmle_domain::xml::XmlDocument;

use crate::documents::types::{DocumentInfo, DocumentKind};
use crate::epf::{
	self, EpfDocument, EpfDocumentReport, EpfError, EpfScope, EpfVehicle, SelectorData,
};
use crate::game::GameFiles;

use super::super::Documents;
use super::{SharedTracker, is_vehicle, open_graph_with};

/// Итог применения одного профиля.
pub struct AppliedVehicle {
	/// Основной документ после импорта.
	pub main: DocumentInfo,

	/// Все затронутые/открытые документы графа, включая основной.
	pub documents: Vec<DocumentInfo>,

	/// Изменённые документы для синхронизации сессий редактора.
	pub reports: Vec<EpfDocumentReport>,

	/// Сколько редактируемых атрибутов применено во всём графе.
	pub attributes: u32,

	/// Сколько действий применено.
	pub actions: u32,

	/// Сколько значений пропущено.
	pub skipped: u32,

	/// Сколько записей связанных документов применено.
	pub related: u32,

	/// Сколько записей аддонов применено.
	pub addons: u32,

	/// Сколько связанных документов не найдено у цели.
	pub missing_related: u32,

	/// Сколько аддонов не найдено у цели.
	pub missing_addons: u32,

	/// Сколько записей пропущено из-за даты.
	pub shared: u32,

	/// Сколько записей применено повторно более свежей датой.
	pub overridden: u32,

	/// Версия основного документа.
	pub revision: u32,

	/// Есть несохранённые правки основного документа.
	pub dirty: bool,
}

/// Применяет профиль к автомобилю в памяти.
///
/// Основной файл меняется выбранными разделами; граф открывается только если
/// выбран его раздел и в профиле есть записи. Невыбранный раздел не трогается.
/// Документы не закрываются: это делает слой команд.
pub fn apply_vehicle(
	documents: &mut Documents,
	files: &GameFiles,
	main: &DocumentInfo,
	vehicle: &EpfVehicle,
	scope: EpfScope,
	shared: &mut SharedTracker,
) -> Result<AppliedVehicle, EpfError> {
	apply_vehicle_with(documents, files, main, vehicle, scope, shared, false)
}

/// Batch-вариант [`apply_vehicle`]: связанные и аддон-документы применяются
/// без пересборки эффективного вида.
///
/// Документы не закрываются — их закрывает команда пакетного импорта.
pub fn apply_vehicle_batch(
	documents: &mut Documents,
	files: &GameFiles,
	main: &DocumentInfo,
	vehicle: &EpfVehicle,
	scope: EpfScope,
	shared: &mut SharedTracker,
) -> Result<AppliedVehicle, EpfError> {
	apply_vehicle_with(documents, files, main, vehicle, scope, shared, true)
}

/// Общая часть применения профиля.
#[allow(clippy::too_many_arguments)]
fn apply_vehicle_with(
	documents: &mut Documents,
	files: &GameFiles,
	main: &DocumentInfo,
	vehicle: &EpfVehicle,
	scope: EpfScope,
	shared: &mut SharedTracker,
	raw: bool,
) -> Result<AppliedVehicle, EpfError> {
	if !scope.any() {
		return Err(EpfError::EmptyScope);
	}

	if !is_vehicle(main.kind) {
		return Err(EpfError::NotVehicle);
	}

	let vehicle_key = epf::entry_key(&vehicle.info);
	let mut attributes = 0_u32;
	let mut actions = 0_u32;
	let mut skipped = 0_u32;
	let mut related = 0_u32;
	let mut addons = 0_u32;
	let mut missing_related = 0_u32;
	let mut missing_addons = 0_u32;
	let mut shared_count = 0_u32;
	let mut overridden = 0_u32;
	let mut reports = Vec::new();
	let mut main_attributes = 0_u32;
	let mut main_actions = 0_u32;

	if scope.main || scope.actions {
		let mut main_skipped = 0_u32;
		let apply = |tree: &mut XmlDocument| {
			if scope.main {
				let (applied, count) = epf::apply_fields(tree, main.kind, &vehicle.data);

				main_attributes = applied;
				main_skipped = count;
			}

			if scope.actions {
				main_actions =
					epf::apply_actions(tree, main.kind, &main.name, Some(&vehicle.actions_data));
			}

			main_attributes + main_actions
		};

		// Одна правка на документ: версия растёт один раз за импорт. У batch-
		// документа без раздела «Связанные» вид не нужен и не пересобирается.
		if raw && !scope.related {
			documents.edit_raw(&main.doc_id, apply)?;
		} else {
			documents.edit(&main.doc_id, apply)?;
		}

		attributes += main_attributes;
		actions += main_actions;
		skipped += main_skipped;
	}

	if main_attributes > 0 || main_actions > 0 {
		reports.push(EpfDocumentReport {
			info: documents.get(&main.doc_id)?.info().clone(),
			attributes: main_attributes,
			actions: main_actions,
		});
	}

	let mut graph_documents = Vec::new();
	let related_flag = scope.related && !vehicle.related.is_empty();
	let addons_flag = scope.addons && !vehicle.addons.is_empty();

	if related_flag || addons_flag {
		let graph = open_graph_with(documents, files, main, related_flag, addons_flag, raw)?;

		if scope.related {
			for record in &vehicle.related {
				let Some(target) = find_target(&graph.related, record) else {
					missing_related += 1;

					continue;
				};

				if !shared.check(&target.doc_id, record.exported_at.as_deref()) {
					shared_count += 1;

					continue;
				}

				if shared.record(&target.doc_id, &vehicle_key, record.exported_at.as_deref()) {
					overridden += 1;
				}

				let (applied, count) =
					apply_data(documents, &target.doc_id, target.kind, &record.data, raw)?;

				attributes += applied;
				skipped += count;
				related += 1;

				if applied > 0 {
					reports.push(EpfDocumentReport {
						info: documents.get(&target.doc_id)?.info().clone(),
						attributes: applied,
						actions: 0,
					});
				}
			}
		}

		if scope.addons {
			for record in &vehicle.addons {
				let Some(target) = find_target(&graph.addons, record) else {
					missing_addons += 1;

					continue;
				};

				if !shared.check(&target.doc_id, record.exported_at.as_deref()) {
					shared_count += 1;

					continue;
				}

				if shared.record(&target.doc_id, &vehicle_key, record.exported_at.as_deref()) {
					overridden += 1;
				}

				let (applied, count) =
					apply_data(documents, &target.doc_id, target.kind, &record.data, raw)?;

				attributes += applied;
				skipped += count;
				addons += 1;

				if applied > 0 {
					reports.push(EpfDocumentReport {
						info: documents.get(&target.doc_id)?.info().clone(),
						attributes: applied,
						actions: 0,
					});
				}
			}
		}

		graph_documents = graph.all().cloned().collect();
	}

	let main_info = documents.get(&main.doc_id)?.info().clone();
	let mut documents_list = Vec::with_capacity(1 + graph_documents.len());

	documents_list.push(main_info.clone());

	for info in graph_documents {
		if info.doc_id == main_info.doc_id {
			continue;
		}

		documents_list.push(documents.get(&info.doc_id)?.info().clone());
	}

	Ok(AppliedVehicle {
		revision: main_info.revision,
		dirty: main_info.dirty,
		main: main_info,
		documents: documents_list,
		reports,
		attributes,
		actions,
		skipped,
		related,
		addons,
		missing_related,
		missing_addons,
		shared: shared_count,
		overridden,
	})
}

/// Применяет атрибуты одного документа и возвращает (применено, пропущено).
fn apply_data(
	documents: &mut Documents,
	doc_id: &str,
	kind: DocumentKind,
	data: &SelectorData,
	raw: bool,
) -> Result<(u32, u32), EpfError> {
	let mut skipped = 0_u32;
	let apply = |tree: &mut XmlDocument| {
		let (applied, count) = epf::apply_fields(tree, kind, data);

		skipped = count;

		applied
	};
	let applied = if raw {
		documents.edit_raw(doc_id, apply)?
	} else {
		documents.edit(doc_id, apply)?
	};

	Ok((applied, skipped))
}

/// Находит документ цели для записи профиля.
///
/// Сначала точное совпадение вида, имени записи архива и мода; иначе вид и имя
/// записи, вид и имя файла с модом — только если кандидат ровно один. Несколько
/// кандидатов пропускаются: у файлов разных модов один и тот же относительный
/// путь (`classes\wheels\w.xml`), и без мода запись ушла бы не в тот файл.
pub(super) fn find_target<'a>(
	targets: &'a [DocumentInfo],
	record: &EpfDocument,
) -> Option<&'a DocumentInfo> {
	if let Some(target) = targets.iter().find(|target| {
		target.kind == record.kind
			&& target.archive_name == record.archive_name
			&& target.mod_name == record.mod_name
	}) {
		return Some(target);
	}

	// Уровни без мода — только для старых профилей: у записи с `mod` совпадение
	// по пути с документом другого мода означало бы чужой файл.
	if record.mod_name.is_none()
		&& let Some(target) = unique(targets.iter().filter(|target| {
			target.kind == record.kind && target.archive_name == record.archive_name
		})) {
		return Some(target);
	}

	if let Some(target) = unique(targets.iter().filter(|target| {
		target.kind == record.kind
			&& target.name == record.name
			&& target.mod_name == record.mod_name
	})) {
		return Some(target);
	}

	if record.mod_name.is_none() {
		return unique(
			targets
				.iter()
				.filter(|target| target.kind == record.kind && target.name == record.name),
		);
	}

	None
}

/// Единственный кандидат; несколько — не угадываем.
fn unique<'a>(mut items: impl Iterator<Item = &'a DocumentInfo>) -> Option<&'a DocumentInfo> {
	let first = items.next()?;

	items.next().is_none().then_some(first)
}
