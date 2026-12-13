//! Реестр документов: открытие, список, сохранение, сброс с диска и обмен `.epf`.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sxmle_domain::xml::{Element, FormatPolicy, XmlDocument, parse_bytes};

use super::graph::{self, SharedTracker};
use super::types::{DocumentError, DocumentInfo, DocumentKind, SaveResult, SavedDocument};
use super::{Document, Documents};
use crate::epf::{self, EpfError, EpfExportReport, EpfImportReport, EpfScope};
use crate::game::{GameError, GameFiles};
use crate::perf::Phase;

/// Кэш разобранных файлов шаблонов _templates.
#[derive(Debug, Default)]
pub struct TemplateCache {
	/// Каталог шаблонов, которым принадлежит кэш.
	dir: PathBuf,
	/// Разобранные файлы; None — файла нет.
	items: HashMap<String, Option<Arc<XmlDocument>>>,
}

impl TemplateCache {
	/// Пустой кэш.
	pub fn new() -> Self {
		Self::default()
	}

	/// Задаёт каталог шаблонов; при смене каталога кэш сбрасывается.
	pub fn set_dir(&mut self, dir: &Path) {
		if self.dir != dir {
			self.dir = dir.to_path_buf();
			self.items.clear();
		}
	}

	/// Разобранный файл шаблонов по имени без расширения.
	pub fn document(&mut self, name: &str) -> Option<Arc<XmlDocument>> {
		if let Some(cached) = self.items.get(name) {
			return cached.clone();
		}

		let document = fs::read(self.dir.join(format!("{name}.xml")))
			.ok()
			.and_then(|bytes| parse_bytes(&bytes).ok())
			.map(Arc::new);
		let value = document.clone();

		self.items.insert(name.to_owned(), document);

		value
	}
}

impl Documents {
	/// Очищает реестр и кэш шаблонов.
	///
	/// Нужен после перечитывания архива: webview перезагружается, а Rust-реестр
	/// живёт дальше и иначе вернул бы старые деревья по тем же путям.
	pub fn clear(&mut self) {
		self.items.clear();
		self.paths.clear();
		self.templates = TemplateCache::new();
	}

	/// Открыт ли документ по точному пути файла.
	pub fn is_open(&self, path: &Path) -> bool {
		self.paths.contains_key(path)
	}

	/// Открывает документ по виду и имени файла без расширения.
	///
	/// Повторное открытие того же файла возвращает уже открытый документ:
	/// правки в памяти не теряются.
	pub fn open(
		&mut self,
		files: &GameFiles,
		kind: DocumentKind,
		name: &str,
	) -> Result<DocumentInfo, DocumentError> {
		let path = files
			.resolve(kind.folder(), name)
			.ok_or_else(|| GameError::NotFound(format!("{}/{name}.xml", kind.folder())))?;
		let name = Self::file_stem(&path, kind, name)?;

		self.register(files, kind, &name, &path, true)
	}

	/// Открывает документ без эффективного вида: для batch-сценариев обмена.
	///
	/// Вид (предки и шаблоны) не читается и не строится: импорт и экспорт
	/// работают по реальному дереву. Закрывать такие документы нужно до того,
	/// как их покажет редактор.
	pub fn open_raw(
		&mut self,
		files: &GameFiles,
		kind: DocumentKind,
		name: &str,
	) -> Result<DocumentInfo, DocumentError> {
		let path = files
			.resolve(kind.folder(), name)
			.ok_or_else(|| GameError::NotFound(format!("{}/{name}.xml", kind.folder())))?;
		let name = Self::file_stem(&path, kind, name)?;

		self.register(files, kind, &name, &path, false)
	}

	/// Имя файла по пути для регистрации документа.
	fn file_stem(path: &Path, kind: DocumentKind, source: &str) -> Result<String, DocumentError> {
		path.file_stem()
			.and_then(|stem| stem.to_str())
			.map(str::to_owned)
			.ok_or_else(|| GameError::NotFound(format!("{}/{source}.xml", kind.folder())).into())
	}

	/// Открывает документ по пути внутри распакованных данных игры.
	///
	/// Путь приходит из списка аддонов: файлы лежат не только в trucks/addons,
	/// но и в <трак>_tuning, DLC и модах. Открыть можно только файл игры.
	pub fn open_at(
		&mut self,
		files: &GameFiles,
		kind: DocumentKind,
		path: &Path,
	) -> Result<DocumentInfo, DocumentError> {
		self.open_at_with(files, kind, path, true)
	}

	/// Вариант [`Documents::open_at`] без эффективного вида для batch-сценариев.
	pub fn open_at_raw(
		&mut self,
		files: &GameFiles,
		kind: DocumentKind,
		path: &Path,
	) -> Result<DocumentInfo, DocumentError> {
		self.open_at_with(files, kind, path, false)
	}

	/// Общая часть открытия по пути.
	fn open_at_with(
		&mut self,
		files: &GameFiles,
		kind: DocumentKind,
		path: &Path,
		build_view: bool,
	) -> Result<DocumentInfo, DocumentError> {
		if !files.is_game_file(path) {
			return Err(GameError::NotFound(path.display().to_string()).into());
		}

		let name = path
			.file_stem()
			.and_then(|stem| stem.to_str())
			.ok_or_else(|| GameError::NotFound(path.display().to_string()))?;

		self.register(files, kind, name, path, build_view)
	}

	/// Регистрирует документ; повторное открытие возвращает прежнюю запись.
	fn register(
		&mut self,
		files: &GameFiles,
		kind: DocumentKind,
		name: &str,
		path: &Path,
		build_view: bool,
	) -> Result<DocumentInfo, DocumentError> {
		if let Some(doc_id) = self.paths.get(path)
			&& let Some(existing) = self.items.get(doc_id)
		{
			return Ok(existing.info.clone());
		}

		let document = files.read_document(path)?;
		let (dlc, mod_name) = files.source_of(path);
		let info = DocumentInfo {
			doc_id: self.new_id(),
			kind,
			name: name.to_owned(),
			path: path.to_string_lossy().into_owned(),
			archive_name: files.archive_name(path),
			dlc,
			mod_name,
			revision: 0,
			dirty: false,
		};
		let mut entry = Document {
			info: info.clone(),
			document,
			view: XmlDocument::new(Element::new("_view")),
			view_built: false,
			parent_view: None,
			templates: None,
		};

		if build_view {
			self.templates.set_dir(&files.dirs.templates);

			let cache = &mut self.templates;

			entry.reload_view(files, path, cache);
		}

		self.paths.insert(path.to_path_buf(), info.doc_id.clone());
		self.items.insert(info.doc_id.clone(), entry);

		Ok(info)
	}

	/// Документ по идентификатору.
	pub fn get(&self, doc_id: &str) -> Result<&Document, DocumentError> {
		self.items
			.get(doc_id)
			.ok_or_else(|| DocumentError::NotFound(doc_id.to_owned()))
	}

	/// Открытые документы в порядке идентификаторов.
	pub fn list(&self) -> Vec<DocumentInfo> {
		let mut items: Vec<DocumentInfo> = self
			.items
			.values()
			.map(|document| document.info.clone())
			.collect();

		items.sort_by(|left, right| left.doc_id.cmp(&right.doc_id));

		items
	}

	/// Документы с несохранёнными правками.
	pub fn dirty(&self) -> Vec<DocumentInfo> {
		let mut items: Vec<DocumentInfo> = self
			.items
			.values()
			.filter(|document| document.info.dirty)
			.map(|document| document.info.clone())
			.collect();

		items.sort_by(|left, right| left.doc_id.cmp(&right.doc_id));

		items
	}

	/// Закрывает документ; изменённый документ закрывается только с force.
	pub fn close(&mut self, doc_id: &str, force: bool) -> Result<bool, DocumentError> {
		let dirty = self
			.items
			.get(doc_id)
			.ok_or_else(|| DocumentError::NotFound(doc_id.to_owned()))?
			.info
			.dirty;

		if dirty && !force {
			return Err(DocumentError::Dirty(doc_id.to_owned()));
		}

		if let Some(document) = self.items.remove(doc_id) {
			self.paths.remove(Path::new(&document.info.path));
		}

		Ok(true)
	}

	/// Сохраняет документ в форматированном виде в исходной кодировке.
	pub fn save(&mut self, doc_id: &str) -> Result<SaveResult, DocumentError> {
		Ok(self.save_with_bytes(doc_id)?.result())
	}

	/// Сохраняет документ и возвращает записанные байты для пересборки архива.
	pub fn save_with_bytes(&mut self, doc_id: &str) -> Result<SavedDocument, DocumentError> {
		let document = self
			.items
			.get_mut(doc_id)
			.ok_or_else(|| DocumentError::NotFound(doc_id.to_owned()))?;
		let bytes = Phase::with("save serialize", || {
			document
				.document
				.to_bytes_formatted(&FormatPolicy::default())
		})?;
		let path = PathBuf::from(&document.info.path);

		sxmle_storage::fs::write_atomic(&path, &bytes).map_err(|source| DocumentError::Write {
			path: path.clone(),
			source,
		})?;
		document.info.dirty = false;

		Ok(SavedDocument {
			info: document.info.clone(),
			bytes,
		})
	}

	/// Сохраняет все изменённые документы.
	pub fn save_all(&mut self) -> Result<Vec<SaveResult>, DocumentError> {
		let mut ids: Vec<String> = self
			.items
			.values()
			.filter(|document| document.info.dirty)
			.map(|document| document.info.doc_id.clone())
			.collect();

		ids.sort();

		let mut saved = Vec::with_capacity(ids.len());

		for id in ids {
			saved.push(self.save(&id)?);
		}

		Ok(saved)
	}

	/// Читает документ заново с диска, отбрасывая правки в памяти.
	pub fn reset(
		&mut self,
		doc_id: &str,
		files: &GameFiles,
	) -> Result<DocumentInfo, DocumentError> {
		let build_view = self.get(doc_id)?.view_built;
		let path = PathBuf::from(&self.get(doc_id)?.info.path);
		let document = files.read_document(&path)?;

		if build_view {
			self.templates.set_dir(&files.dirs.templates);

			let cache = &mut self.templates;
			let result = self
				.items
				.get_mut(doc_id)
				.ok_or_else(|| DocumentError::NotFound(doc_id.to_owned()))?;

			result.document = document;
			result.reload_view(files, &path, cache);
			result.info.dirty = false;
			result.info.revision += 1;

			return Ok(result.info.clone());
		}

		let result = self
			.items
			.get_mut(doc_id)
			.ok_or_else(|| DocumentError::NotFound(doc_id.to_owned()))?;

		result.document = document;
		result.view = XmlDocument::new(Element::new("_view"));
		result.view_built = false;
		result.parent_view = None;
		result.templates = None;
		result.info.dirty = false;
		result.info.revision += 1;

		Ok(result.info.clone())
	}

	/// Новый идентификатор документа.
	fn new_id(&mut self) -> String {
		self.next_id += 1;

		format!("doc-{}", self.next_id)
	}
}

impl Documents {
	/// Экспортирует профиль документа вместе со связанными документами и
	/// установленными аддонами в файл `.epf` 4.0.
	///
	/// Файл дополняется: чужие профили сохраняются, профиль этого автомобиля
	/// заменяется выбранным составом. Пишутся только редактируемые поля.
	pub fn export_epf(
		&mut self,
		files: &GameFiles,
		doc_id: &str,
		path: &Path,
		scope: EpfScope,
	) -> Result<EpfExportReport, DocumentError> {
		ensure_vehicle(self.get(doc_id)?)?;

		let main = self.get(doc_id)?.info().clone();
		let graph::CollectedVehicle {
			vehicle,
			missing_related,
			missing_addons,
		} = graph::collect_vehicle(self, files, &main, scope)?;
		let selectors = vehicle.data.len() as u32;
		let attributes = vehicle
			.data
			.values()
			.map(|values| values.len() as u32)
			.sum();
		let actions = vehicle.actions_data.len() as u32;
		let related = vehicle.related.len() as u32;
		let addons = vehicle.addons.len() as u32;
		let mut file = epf::read_optional(path)?;

		epf::merge(&mut file, vehicle, scope);
		epf::write_file(path, &file)?;

		Ok(EpfExportReport {
			path: path.to_string_lossy().into_owned(),
			selectors,
			attributes,
			actions,
			related,
			addons,
			missing_related,
			missing_addons,
		})
	}

	/// Импортирует профиль документа из файла `.epf` в память.
	///
	/// Применяется только профиль этого автомобиля из всего файла. Граф
	/// меняется, если выбран его раздел и в профиле есть записи; файлы на диск
	/// не пишутся — сохранение остаётся отдельной командой.
	pub fn import_epf(
		&mut self,
		files: &GameFiles,
		doc_id: &str,
		path: &Path,
		scope: EpfScope,
		shared: &mut SharedTracker,
	) -> Result<EpfImportReport, DocumentError> {
		ensure_vehicle(self.get(doc_id)?)?;

		let main = self.get(doc_id)?.info().clone();
		let file = epf::read(path)?;
		let info = epf::info_for(&main);
		let vehicle = file
			.vehicles
			.iter()
			.find(|vehicle| vehicle.info == info)
			.ok_or_else(|| EpfError::Missing(epf::entry_key(&info)))?;
		let applied = graph::apply_vehicle(self, files, &main, vehicle, scope, shared)?;
		let changed: BTreeMap<&str, &epf::EpfDocumentReport> = applied
			.reports
			.iter()
			.map(|report| (report.info.doc_id.as_str(), report))
			.collect();
		// В отчёте — все документы графа: слой команд закрывает их и решает,
		// какие сохранять; изменённые отличаются ненулевыми счётчиками.
		let documents = applied
			.documents
			.iter()
			.map(|info| {
				let (attributes, actions) = changed
					.get(info.doc_id.as_str())
					.map_or((0, 0), |report| (report.attributes, report.actions));

				epf::EpfDocumentReport {
					info: info.clone(),
					attributes,
					actions,
				}
			})
			.collect();

		Ok(EpfImportReport {
			path: path.to_string_lossy().into_owned(),
			attributes: applied.attributes,
			actions: applied.actions,
			skipped: applied.skipped,
			related: applied.related,
			addons: applied.addons,
			missing_related: applied.missing_related,
			missing_addons: applied.missing_addons,
			shared: applied.shared,
			overridden: applied.overridden,
			revision: applied.revision,
			dirty: applied.dirty,
			documents,
		})
	}
}

/// Документ должен быть файлом трака или прицепа.
fn ensure_vehicle(document: &Document) -> Result<(), DocumentError> {
	if matches!(
		document.info.kind,
		DocumentKind::Truck | DocumentKind::Trailer
	) {
		Ok(())
	} else {
		Err(DocumentError::Epf(EpfError::NotVehicle))
	}
}

#[cfg(test)]
mod tests;
