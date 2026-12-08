//! Команды импорта и экспорта параметров траков (`.epf`).
//!
//! Одиночные команды работают с открытым документом: пользователь может
//! экспортировать параметры до сохранения, а импорт в редакторе меняет только
//! память. Пакетные команды документ не открывают: Rust сам открывает основные
//! документы и их графы, применяет значения, закрывает их и одним сценарием
//! `SaveSession` пишет изменённые документы и пересобирает архивы.
//! Пакетный импорт перед записью делает датированную копию `initial.pak`, если
//! затронут основной архив; отмена доступна до бэкапа и записи.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use sxmle_app::backups;
use sxmle_app::documents::DocumentInfo;
use sxmle_app::epf::{
	self, EpfError, EpfExportItem, EpfExportManyReport, EpfExportReport, EpfFile, EpfImportItem,
	EpfImportManyReport, EpfImportReport, EpfScanReport, EpfScope,
};
use sxmle_app::game::GameFiles;
use sxmle_app::graph::{self, SharedTracker};
use sxmle_app::perf::{self, Phase};
use sxmle_app::save::{SaveReason, SaveRequest, SaveSession};
use tauri::{AppHandle, State};

use crate::commands::game::files;
use crate::commands::operations::{OperationKind, ProgressThrottle, emit_progress};
use crate::error::{AppResult, CommandError};
use crate::save_progress::run_save;
use crate::state::AppState;

/// Читает выбранные файлы `.epf` для списка импорта.
///
/// Документы не открываются: ошибка одного файла не прерывает остальные и
/// приходит в отчёте. Нужен модалке массового импорта. Разобранные файлы
/// запоминаются для `import_epf_many`: следующий шаг забирает их, если файл
/// не изменился с момента сканирования.
///
/// Чтение — ввод-вывод, поэтому команда исполняется в пуле потоков Tauri
/// (`#[tauri::command(async)]`), а не в главном. Занимает
/// `OperationKind::ScanEpf` только ради взаимного исключения с импортом:
/// скан и импорт делят `EpfScanCache`. Отмены и прогресса у операции нет.
#[tauri::command(async)]
#[specta::specta]
pub fn scan_epf(state: State<'_, AppState>, paths: Vec<String>) -> AppResult<EpfScanReport> {
	scan_epf_guarded(&state, paths)
}

/// Сканирование под захватом операции; вынесено из команды ради тестов без Tauri.
///
/// Занято — `conflict` (как у импорта): одновременный скан и импорт испортили
/// бы общий кэш разбора. Прогресс не эмитится: у хелпера нет `AppHandle`.
fn scan_epf_guarded(state: &AppState, paths: Vec<String>) -> AppResult<EpfScanReport> {
	let _guard = state
		.operation()
		.try_start(OperationKind::ScanEpf)
		.ok_or_else(|| CommandError::conflict("другая операция уже выполняется"))?;

	Ok(scan_files(state, paths))
}

/// Общая часть сканирования: разбор и кэш для пакетного импорта.
fn scan_files(state: &AppState, paths: Vec<String>) -> EpfScanReport {
	let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
	// Метаданные берутся до чтения: файл, изменившийся между шагами, кэш не отдаст.
	let metas: BTreeMap<PathBuf, _> = paths
		.iter()
		.filter_map(|path| epf::meta(path).map(|meta| (path.clone(), meta)))
		.collect();
	let mut parsed = Vec::new();

	let report = Phase::with("scan", || {
		epf::scan_with(&paths, |path, file| {
			if let Some(meta) = metas.get(path) {
				parsed.push((path.to_path_buf(), *meta, file.clone()));
			}
		})
	});

	let cache = state.epf_cache();

	cache.clear();

	for (path, meta, file) in parsed {
		cache.remember(&path, meta, &file);
	}

	perf::count("scan cached files", cache.len() as u64);

	report
}

/// Экспортирует профиль открытого автомобиля с графом в `.epf` 4.0.
///
/// Файл дополняется: чужие профили сохраняются, профиль этого автомобиля
/// заменяется выбранным составом. Пишутся только редактируемые поля.
/// Чтение и запись файла — ввод-вывод, поэтому команда исполняется в пуле
/// потоков Tauri. Занимает `OperationKind::ExportEpf` до записи: одиночный и
/// пакетный экспорт не идут одновременно (пакетный занимает тот же вид).
#[tauri::command(async)]
#[specta::specta]
pub fn export_epf(
	state: State<'_, AppState>,
	doc_id: String,
	path: String,
	scope: Option<EpfScope>,
) -> AppResult<EpfExportReport> {
	state.reject_if_ai()?;

	let _guard = state
		.operation()
		.try_start(OperationKind::ExportEpf)
		.ok_or_else(|| CommandError::conflict("другая операция уже выполняется"))?;
	let main = state.documents().get(&doc_id)?.info().clone();
	let files = files(&state, main.mod_name.clone());
	let mut documents = state.documents();

	Ok(documents.export_epf(&files, &doc_id, Path::new(&path), scope.unwrap_or_default())?)
}

/// Импортирует профиль открытого автомобиля с графом из файла `.epf`.
///
/// Применяется только профиль этого автомобиля; остальные профили файла
/// игнорируются. `save = true` (список) сразу пишет изменённые документы графа
/// и пересобирает архивы: бэкапа нет, поведение списка не меняется.
/// `save = false` (редактор) меняет только память — сохранение отдельной
/// командой.
#[tauri::command]
#[specta::specta]
pub async fn import_epf(
	app: AppHandle,
	state: State<'_, AppState>,
	doc_id: String,
	path: String,
	scope: Option<EpfScope>,
	save: Option<bool>,
) -> AppResult<EpfImportReport> {
	state.reject_if_ai()?;

	let scope = scope.unwrap_or_default();
	let save = save.unwrap_or(false);
	let main = state.documents().get(&doc_id)?.info().clone();
	let files = files(&state, main.mod_name.clone());
	let session: Option<Arc<SaveSession<AppState>>> = if save {
		Some(Arc::new(SaveSession::<AppState>::begin(
			&state,
			SaveReason::Save,
		)?))
	} else {
		None
	};

	let mut report = {
		let mut documents = state.documents();
		let mut shared = SharedTracker::new();

		documents.import_epf(&files, &doc_id, Path::new(&path), scope, &mut shared)?
	};

	if !save {
		return Ok(report);
	}

	// Сохраняются документы, изменённые импортом: `SaveSession::run` пишет
	// только грязные, а список задаёт архивы для пересборки.
	let affected: Vec<DocumentInfo> = report
		.documents
		.iter()
		.filter(|item| item.info.dirty)
		.map(|item| item.info.clone())
		.collect();
	let result = if let Some(session) = session {
		run_save(
			&app,
			&state,
			session,
			SaveRequest {
				documents: affected,
				force_rebuild: false,
			},
		)
		.await
		.map(|outcome| outcome.saved)
	} else {
		Ok(Vec::new())
	};

	// Граф применён в памяти: после записи или ошибки документы закрываются,
	// иначе несохранённые правки остались бы в реестре.
	{
		let mut documents = state.documents();

		if let Ok(document) = documents.get(&doc_id) {
			report.revision = document.info().revision;
		}

		for item in &mut report.documents {
			if let Ok(document) = documents.get(&item.info.doc_id) {
				item.info = document.info().clone();
			}

			item.info.dirty = false;
		}

		for item in &report.documents {
			let _ = documents.close(&item.info.doc_id, true);
		}
	}

	result?;
	report.dirty = false;

	Ok(report)
}

/// Пакетный импорт выбранных автомобилей с графом.
///
/// Одна блокировка операции и один сценарий записи на весь пакет: документы
/// применяются в памяти, при необходимости делается датированная копия
/// `initial.pak`, затем все изменённые документы пишутся и их архивы
/// пересобираются по одному разу. Отмена до бэкапа/записи закрывает документы
/// без сохранения; после старта бэкапа операция доводится до конца.
#[tauri::command]
#[specta::specta]
pub async fn import_epf_many(
	app: AppHandle,
	state: State<'_, AppState>,
	items: Vec<EpfImportItem>,
	scope: EpfScope,
) -> AppResult<EpfImportManyReport> {
	state.reject_if_ai()?;

	validate_many(&state, items.len(), scope)?;

	// Пакетный импорт уже занял операцию: сессия принимает её и живёт до
	// `close_all` и формирования отчёта.
	let session = Arc::new(SaveSession::<AppState>::adopt(
		state
			.operation()
			.try_start(OperationKind::ImportEpf)
			.ok_or_else(|| CommandError::conflict("другая операция уже выполняется"))?,
		SaveReason::ImportEpf,
	));
	let cancel = state.operation().flag();
	let total = items.len();
	let mut report = EpfImportManyReport::default();
	let mut shared = SharedTracker::new();
	let mut files_cache: BTreeMap<Option<String>, GameFiles> = BTreeMap::new();
	// Файл читается один раз на путь: один `.epf` может дать много автомобилей.
	let mut read_cache: BTreeMap<PathBuf, Result<EpfFile, String>> = BTreeMap::new();
	let mut applied_documents: Vec<DocumentInfo> = Vec::new();
	let mut throttle = ProgressThrottle::new();
	let apply_phase = Phase::start("import apply");

	for (index, item) in items.iter().enumerate() {
		if cancel.load(Ordering::SeqCst) {
			report.cancelled = true;

			break;
		}

		let files = files_cache
			.entry(item.mod_name.clone())
			.or_insert_with(|| files(&state, item.mod_name.clone()));
		let path = PathBuf::from(&item.path);

		if !read_cache.contains_key(&path) {
			// Разбор уже был при сканировании: забираем его, если файл не изменился.
			let loaded = match state.epf_cache().take(&path) {
				Some(file) => Ok(file),
				None => epf::read(&path).map_err(|error| error.to_string()),
			};

			read_cache.insert(path.clone(), loaded);
		}

		let file = match read_cache.get(&path) {
			Some(Ok(file)) => file,
			Some(Err(message)) => {
				report.errors.push(failure(&item.name, message));

				step(
					&mut throttle,
					&app,
					OperationKind::ImportEpf,
					index,
					total,
					&item.name,
				);

				continue;
			}
			// Запись добавлена выше: ветка недостижима, но без неё нужен `expect`.
			None => continue,
		};

		// Замок реестра отпускается до обработки результата: внутри веток
		// документы закрываются повторно. Без раздела «Связанные» вид основного
		// документа не нужен: `related_parts` читает его только для графа.
		let opened = {
			let mut documents = state.documents();

			if scope.related {
				documents.open(files, item.kind, &item.name)
			} else {
				documents.open_raw(files, item.kind, &item.name)
			}
		};
		let main = match opened {
			Ok(main) => main,
			Err(error) => {
				report.errors.push(failure(&item.name, error.to_string()));

				step(
					&mut throttle,
					&app,
					OperationKind::ImportEpf,
					index,
					total,
					&item.name,
				);

				continue;
			}
		};

		let Some(vehicle) = epf::find_item(file, &item.name, item.kind, item.mod_name.as_deref())
		else {
			close_document(&state, &main);
			report
				.errors
				.push(failure(&item.name, EpfError::Missing(item.name.clone())));

			step(
				&mut throttle,
				&app,
				OperationKind::ImportEpf,
				index,
				total,
				&item.name,
			);

			continue;
		};

		let applied = {
			let mut documents = state.documents();

			graph::apply_vehicle_batch(&mut documents, files, &main, vehicle, scope, &mut shared)
		};

		match applied {
			Ok(applied) => {
				if applied.reports.is_empty() {
					report.unchanged += 1;
				} else {
					report.imported += 1;
				}

				report.attributes += applied.attributes;
				report.actions += applied.actions;
				report.skipped += applied.skipped;
				report.related += applied.related;
				report.addons += applied.addons;
				report.missing_related += applied.missing_related;
				report.missing_addons += applied.missing_addons;
				report.shared += applied.shared;
				report.overridden += applied.overridden;
				applied_documents.extend(applied.documents);
			}
			Err(error) => {
				close_document(&state, &main);
				report.errors.push(failure(&item.name, error.to_string()));
			}
		}

		step(
			&mut throttle,
			&app,
			OperationKind::ImportEpf,
			index,
			total,
			&item.name,
		);
	}

	apply_phase.end();
	// Кэш сканирования израсходован: повторный импорт читает файлы заново.
	if !state.epf_cache().is_empty() {
		state.epf_cache().clear();
	}

	perf::count("import items", total as u64);
	perf::count("import applied", report.imported as u64);
	perf::count("import documents", applied_documents.len() as u64);

	if report.cancelled || cancel.load(Ordering::SeqCst) {
		report.cancelled = true;
		close_all(&state);

		return Ok(report);
	}

	// Общие связанные документы приходят из графов несколько раз: сохраняются
	// только изменённые, по одному разу.
	let mut seen = BTreeSet::new();
	let changed: Vec<DocumentInfo> = applied_documents
		.into_iter()
		.filter(|info| seen.insert(info.doc_id.clone()))
		.filter_map(|info| current_dirty(&state, &info.doc_id))
		.collect();

	if changed.is_empty() {
		close_all(&state);

		return Ok(report);
	}

	if let Err(error) = sxmle_app::save::ensure_initial_unchanged(state.workspace(), &changed) {
		close_all(&state);

		return Err(error.into());
	}

	// Отмена, пришедшая во время применения, ещё до бэкапа: ничего не пишем.
	if cancel.load(Ordering::SeqCst) {
		report.cancelled = true;
		close_all(&state);

		return Ok(report);
	}

	let mut backup = None;

	// Бэкап нужен, если затронут основной архив: модовые `.pak` пишутся без копии.
	if changed.iter().any(|info| info.mod_name.is_none())
		&& let Some(archive) = state.config().initial_path
	{
		emit_progress(&app, OperationKind::ImportEpf, 0, 0, None);

		let backup_phase = Phase::start("backup");
		let created = create_backup(&state, &archive).await;

		backup_phase.end();

		match created {
			Ok(name) => backup = Some(name),
			Err(error) => {
				close_all(&state);

				return Err(error);
			}
		}
	}

	let persist_phase = Phase::start("persist");
	let result = run_save(
		&app,
		&state,
		Arc::clone(&session),
		SaveRequest {
			documents: changed,
			force_rebuild: false,
		},
	)
	.await;

	persist_phase.end();
	// Сессия живёт до конца функции: замок операции отпускается после отчёта.
	close_all(&state);
	result?;
	report.backup = backup;

	Ok(report)
}

/// Пакетный экспорт выбранных автомобилей в один файл `.epf`.
///
/// Документы не закрываются между автомобилями: общие двигатели, коробки и
/// аддоны открываются один раз на пакет, а реестр закрывается одним `close_all`
/// на любом исходе. Файл пишется один раз в конце, поэтому отмена до записи не
/// оставляет частичного файла. Архив и документы не меняются.
#[tauri::command]
#[specta::specta]
pub async fn export_epf_many(
	app: AppHandle,
	state: State<'_, AppState>,
	path: String,
	items: Vec<EpfExportItem>,
	scope: EpfScope,
) -> AppResult<EpfExportManyReport> {
	state.reject_if_ai()?;

	validate_many(&state, items.len(), scope)?;

	let _guard = state
		.operation()
		.try_start(OperationKind::ExportEpf)
		.ok_or_else(|| CommandError::conflict("другая операция уже выполняется"))?;
	let cancel = state.operation().flag();
	let total = items.len();
	let mut report = EpfExportManyReport {
		path: path.clone(),
		..Default::default()
	};
	let mut vehicles = Vec::new();
	let mut files_cache: BTreeMap<Option<String>, GameFiles> = BTreeMap::new();
	let mut throttle = ProgressThrottle::new();
	let collect_phase = Phase::start("export collect");

	for (index, item) in items.iter().enumerate() {
		if cancel.load(Ordering::SeqCst) {
			report.cancelled = true;
			close_all(&state);

			return Ok(report);
		}

		let files = files_cache
			.entry(item.mod_name.clone())
			.or_insert_with(|| files(&state, item.mod_name.clone()));
		let opened = {
			let mut documents = state.documents();

			// Вид основного документа нужен только графу связанных.
			if scope.related {
				documents.open(files, item.kind, &item.name)
			} else {
				documents.open_raw(files, item.kind, &item.name)
			}
		};
		let main = match opened {
			Ok(main) => main,
			Err(error) => {
				report.errors.push(failure(&item.name, error.to_string()));

				step(
					&mut throttle,
					&app,
					OperationKind::ExportEpf,
					index,
					total,
					&item.name,
				);

				continue;
			}
		};
		let collected = {
			let mut documents = state.documents();

			graph::collect_vehicle_batch(&mut documents, files, &main, scope)
		};

		match collected {
			Ok(collected) => {
				let vehicle = collected.vehicle;

				report.exported += 1;
				report.selectors += vehicle.data.len() as u32;
				report.attributes += vehicle
					.data
					.values()
					.map(|values| values.len() as u32)
					.sum::<u32>();
				report.actions += vehicle.actions_data.len() as u32;
				report.related += vehicle.related.len() as u32;
				report.addons += vehicle.addons.len() as u32;
				report.missing_related += collected.missing_related;
				report.missing_addons += collected.missing_addons;
				vehicles.push(vehicle);
			}
			Err(error) => {
				report.errors.push(failure(&item.name, error.to_string()));
			}
		}

		step(
			&mut throttle,
			&app,
			OperationKind::ExportEpf,
			index,
			total,
			&item.name,
		);
	}

	collect_phase.end();

	let open_documents = state.documents().list().len();

	perf::count("export items", total as u64);
	perf::count("export vehicles", report.exported as u64);
	perf::count("export open documents", open_documents as u64);

	close_all(&state);

	// Нечего писать: либо все автомобили с ошибками, либо отмена пришла позже.
	if report.exported == 0 {
		return Ok(report);
	}

	if cancel.load(Ordering::SeqCst) {
		report.cancelled = true;

		return Ok(report);
	}

	let write_phase = Phase::start("export merge/write");
	let target = Path::new(&path);
	let mut file = epf::read_optional(target)?;

	for vehicle in vehicles {
		epf::merge(&mut file, vehicle, scope);
	}

	epf::write_file(target, &file)?;

	write_phase.end();

	Ok(report)
}

/// Проверяет аргументы пакетной команды и пустой реестр документов.
fn validate_many(state: &AppState, items: usize, scope: EpfScope) -> AppResult<()> {
	if items == 0 {
		return Err(CommandError::invalid_argument(
			"не выбран ни один автомобиль",
		));
	}

	if !scope.any() {
		return Err(EpfError::EmptyScope.into());
	}

	// Пакетная команда сама открывает и закрывает документы: чужой реестр
	// означал бы конфликт с редактором.
	if !state.documents().list().is_empty() {
		return Err(CommandError::conflict(
			"есть открытые документы: закройте их перед пакетным обменом",
		));
	}

	Ok(())
}

/// Ошибка отдельного автомобиля для отчёта пакетной команды.
fn failure(name: &str, error: impl std::fmt::Display) -> sxmle_app::epf::EpfImportFailure {
	sxmle_app::epf::EpfImportFailure {
		name: name.to_owned(),
		message: error.to_string(),
	}
}

/// Отправляет прогресс пакетной операции с ограничителем частоты.
fn step(
	throttle: &mut ProgressThrottle,
	app: &AppHandle,
	kind: OperationKind,
	index: usize,
	total: usize,
	name: &str,
) {
	if throttle.should_emit(index + 1, total) {
		emit_progress(app, kind, index + 1, total, Some(name));
	}
}

/// Текущие сведения об изменённом открытом документе.
fn current_dirty(state: &AppState, doc_id: &str) -> Option<DocumentInfo> {
	let documents = state.documents();
	let document = documents.get(doc_id).ok()?;

	document.info().dirty.then(|| document.info().clone())
}

/// Закрывает документ, отбрасывая правки в памяти.
fn close_document(state: &AppState, info: &DocumentInfo) {
	let mut documents = state.documents();

	let _ = documents.close(&info.doc_id, true);
}

/// Закрывает все открытые документы: пакетные команды владеют реестром.
fn close_all(state: &AppState) {
	let mut documents = state.documents();
	let ids: Vec<String> = documents
		.list()
		.into_iter()
		.map(|info| info.doc_id)
		.collect();

	for doc_id in ids {
		let _ = documents.close(&doc_id, true);
	}
}

/// Датированная копия `initial.pak` перед пакетной записью.
///
/// Под замком архивных операций: копия не должна пересечься с пересборкой.
/// После успешной копии удаляются старейшие сверх `backupLimit`.
async fn create_backup(state: &AppState, archive: &str) -> AppResult<String> {
	let source = PathBuf::from(archive);
	let folder = state.paths().backup_folder();
	let keep = usize::from(state.config().backup_limit);
	let archive_service = state.archive_arc();

	tauri::async_runtime::spawn_blocking(move || {
		let _guard = archive_service.guard();
		let backup = backups::create_now(&source, &folder)?;
		let (removed, failed) = backups::prune(&folder, keep);

		if !failed.is_empty() {
			eprintln!(
				"копия {} создана, старые копии удалить не удалось: {failed:?}",
				backup.name
			);
		} else if !removed.is_empty() {
			eprintln!("удалены старые копии архива: {removed:?}");
		}

		Ok::<_, backups::BackupError>(backup.name)
	})
	.await
	.map_err(CommandError::internal)?
	.map_err(CommandError::from)
}

#[cfg(test)]
mod tests {
	use std::fs;
	use std::path::Path;

	use sxmle_app::paths::{DataMode, Paths};

	use crate::error::ErrorCode;

	use super::*;

	/// Состояние приложения во временном каталоге.
	fn app_state(dir: &Path) -> AppState {
		AppState::new(Paths {
			root: dir.to_path_buf(),
			data_root: dir.to_path_buf(),
			mode: DataMode::Installed,
		})
	}

	/// Уникальный каталог теста.
	fn temp_dir(prefix: &str) -> PathBuf {
		let dir = std::env::temp_dir().join(format!("sxmle-epf-{prefix}-{}", std::process::id()));

		let _ = fs::remove_dir_all(&dir);
		fs::create_dir_all(&dir).expect("каталог теста");

		dir
	}

	#[test]
	fn пустой_состав_отвергается() {
		let error: CommandError = EpfError::EmptyScope.into();

		assert_eq!(error.code, ErrorCode::InvalidArgument);
		assert_eq!(error.message, "не выбран ни один набор данных .epf");
	}

	#[test]
	fn ошибка_документа_переносится_в_команду() {
		let error: CommandError = EpfError::Document("реестр документов".to_owned()).into();

		assert_eq!(error.code, ErrorCode::Internal);
	}

	#[test]
	fn пакетные_аргументы_проверяются_до_операции() {
		let dir = temp_dir("validate");
		let state = app_state(&dir);

		let empty_items =
			validate_many(&state, 0, EpfScope::default()).expect_err("нет автомобилей");

		assert_eq!(empty_items.code, ErrorCode::InvalidArgument);

		let empty_scope = validate_many(
			&state,
			1,
			EpfScope {
				main: false,
				related: false,
				addons: false,
				actions: false,
			},
		)
		.expect_err("пустой состав");

		assert_eq!(empty_scope.code, ErrorCode::InvalidArgument);
		assert!(
			validate_many(&state, 1, EpfScope::default()).is_ok(),
			"аргументы корректны"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn сканирование_читает_файл_и_не_открывает_документы() {
		let dir = temp_dir("scan");
		let path = dir.join("sample.epf");
		let state = app_state(&dir);

		fs::write(
			&path,
			r#"{"version":"4.0","vehicles":[{"info":{"name":"ank_mk38","isTrailer":false},"data":{"/Truck/TruckData":{"FuelCapacity":"200"}}}]}"#,
		)
		.expect("файл .epf");

		let report = scan_files(&state, vec![path.to_string_lossy().into_owned()]);

		assert_eq!(report.files.len(), 1);
		assert_eq!(report.files[0].version.as_deref(), Some("4.0"));
		assert_eq!(report.files[0].entries.len(), 1);
		assert_eq!(report.files[0].entries[0].name, "ank_mk38");
		assert_eq!(report.files[0].entries[0].attributes, 1);
		assert!(
			state.documents().list().is_empty(),
			"сканирование не открывает документы"
		);
		assert_eq!(state.epf_cache().len(), 1, "разобранный файл сохранён");

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn сканирование_заменяет_прежний_кэш() {
		let dir = temp_dir("scan-cache");
		let state = app_state(&dir);
		let first = dir.join("first.epf");
		let second = dir.join("second.epf");

		fs::write(&first, r#"{"version":"4.0","vehicles":[]}"#).expect("первый файл");
		fs::write(&second, r#"{"version":"4.0","vehicles":[]}"#).expect("второй файл");

		scan_files(&state, vec![first.to_string_lossy().into_owned()]);
		scan_files(&state, vec![second.to_string_lossy().into_owned()]);

		assert_eq!(
			state.epf_cache().len(),
			1,
			"новый скан не тащит прошлый выбор"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn scan_epf_во_время_импорта_возвращает_conflict() {
		let dir = temp_dir("scan-conflict-import");
		let state = app_state(&dir);
		let guard = state
			.operation()
			.try_start(OperationKind::ImportEpf)
			.expect("импорт занят");

		let error = scan_epf_guarded(&state, Vec::new()).expect_err("скан не начинается");

		assert_eq!(error.code, ErrorCode::Conflict);
		assert_eq!(state.operation().kind(), Some(OperationKind::ImportEpf));

		drop(guard);
		assert!(
			scan_epf_guarded(&state, Vec::new()).is_ok(),
			"после импорта скан свободен"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn импорт_во_время_скана_возвращает_conflict() {
		let dir = temp_dir("import-conflict-scan");
		let state = app_state(&dir);
		let _scan = state
			.operation()
			.try_start(OperationKind::ScanEpf)
			.expect("скан занят");

		assert!(
			state
				.operation()
				.try_start(OperationKind::ImportEpf)
				.is_none(),
			"импорт не начинается во время скана"
		);
		assert_eq!(state.operation().kind(), Some(OperationKind::ScanEpf));

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn scan_epf_не_отменяется_и_не_эмитит_прогресс() {
		let dir = temp_dir("scan-no-progress");
		let state = app_state(&dir);
		let _scan = state
			.operation()
			.try_start(OperationKind::ScanEpf)
			.expect("скан занят");

		assert!(!OperationKind::ScanEpf.cancellable(), "вид не отменяется");
		assert_eq!(state.operation().cancel(), None, "отменять нечего");
		assert!(
			!state.operation().flag().load(Ordering::SeqCst),
			"флаг отмены не выставлен"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn scan_epf_и_импорт_подряд_не_теряют_кэш() {
		let dir = temp_dir("scan-import-cache");
		let path = dir.join("sample.epf");
		let state = app_state(&dir);

		fs::write(
			&path,
			r#"{"version":"4.0","vehicles":[{"info":{"name":"ank_mk38","isTrailer":false},"data":{"/Truck/TruckData":{"FuelCapacity":"200"}}}]}"#,
		)
		.expect("файл .epf");

		let report =
			scan_epf_guarded(&state, vec![path.to_string_lossy().into_owned()]).expect("скан");

		assert_eq!(report.files.len(), 1);
		assert_eq!(state.epf_cache().len(), 1, "скан наполнил кэш");

		// Путь импорта забирает разобранный файл, пока тот не изменился.
		let file = state.epf_cache().take(&path).expect("файл из кэша скана");

		assert_eq!(file.version, "4.0");
		assert!(state.epf_cache().is_empty(), "запись израсходована");
		assert!(
			state
				.operation()
				.try_start(OperationKind::ImportEpf)
				.is_some(),
			"после скана операция свободна"
		);

		let _ = fs::remove_dir_all(&dir);
	}
}
