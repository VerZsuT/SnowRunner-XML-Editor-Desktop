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

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use sxmle_domain::game::entities::Truck;
use sxmle_domain::xml::XmlDocument;

use crate::documents::{DocumentError, DocumentInfo, DocumentKind, Documents};
use crate::epf::{
	self, EpfDocument, EpfDocumentReport, EpfError, EpfScope, EpfVehicle, SelectorData,
};
use crate::game::GameFiles;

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
			let already = files
				.resolve(kind.folder(), &name)
				.as_deref()
				.is_some_and(|path| documents.is_open(path));
			let opened = if raw {
				documents.open_raw(files, kind, &name)
			} else {
				documents.open(files, kind, &name)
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

/// Сохранённая запись общего связанного документа.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedRecord {
	/// Ключ профиля авто, запись которого применена последней.
	pub vehicle: String,

	/// Дата записи, RFC 3339 UTC; None — самая старая.
	pub exported_at: Option<String>,
}

/// Учёт общих связанных документов на один пакет импорта.
///
/// Ключ — `docId`: сравнение идёт по фактическому документу, а не по имени,
/// поэтому один файл, открытый из двух авто, получает одну запись.
#[derive(Debug, Default)]
pub struct SharedTracker {
	/// Применённые записи по документам.
	entries: BTreeMap<String, SharedRecord>,
}

impl SharedTracker {
	/// Пустой учёт: первый пакет без конфликтов.
	pub fn new() -> Self {
		Self::default()
	}

	/// Можно ли применить запись: документ не встречался или дата новее.
	///
	/// None/невалидная дата считается самой старой, равные даты не новее:
	/// при равных/пустых датах побеждает первое выбранное авто.
	pub fn check(&self, doc_id: &str, exported_at: Option<&str>) -> bool {
		match self.entries.get(doc_id) {
			None => true,
			Some(current) => epf::is_newer(exported_at, current.exported_at.as_deref()),
		}
	}

	/// Запоминает победившую запись.
	///
	/// Возвращает true, если прежняя запись была и её перезаписала более свежая;
	/// вызывается при любом совпадении, даже если значения не изменились.
	pub fn record(&mut self, doc_id: &str, vehicle: &str, exported_at: Option<&str>) -> bool {
		let record = SharedRecord {
			vehicle: vehicle.to_owned(),
			exported_at: exported_at.map(str::to_owned),
		};

		self.entries.insert(doc_id.to_owned(), record).is_some()
	}

	/// Сколько документов уже встречалось.
	pub fn len(&self) -> usize {
		self.entries.len()
	}

	/// Учёт пуст.
	pub fn is_empty(&self) -> bool {
		self.entries.is_empty()
	}
}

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
/// Сначала точное совпадение вида и имени записи архива; иначе вид и имя,
/// если такой документ в графе ровно один. Неоднозначное имя пропускается:
/// угадывать файл нельзя.
fn find_target<'a>(targets: &'a [DocumentInfo], record: &EpfDocument) -> Option<&'a DocumentInfo> {
	if let Some(target) = targets
		.iter()
		.find(|target| target.kind == record.kind && target.archive_name == record.archive_name)
	{
		return Some(target);
	}

	let named: Vec<&DocumentInfo> = targets
		.iter()
		.filter(|target| target.kind == record.kind && target.name == record.name)
		.collect();

	match named.as_slice() {
		[target] => Some(target),
		_ => None,
	}
}

#[cfg(test)]
mod tests;
