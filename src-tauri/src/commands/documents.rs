//! Команды реестра документов: открытие, чтение сущностей, мутации и сохранение.
//!
//! Документ открывается один раз и живёт в памяти Rust до закрытия: команды
//! адресуются идентификатором docId, а мутации — ещё и ожидаемой версией
//! revision, поэтому устаревшая правка не будет применена молча.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use sxmle_app::actions::{Crane, Trailer};
use sxmle_app::archive::{self, ArchiveChange};
use sxmle_app::changes::{self, FieldMap};
use sxmle_app::documents::{
	ActionResetReport, DefaultsReport, Document, DocumentInfo, DocumentKind, MutationResult,
	PendingEntry, SaveResult, SavedDocument,
};
use sxmle_app::editable;
use sxmle_app::integrity::{self, ArchiveState};
use sxmle_app::lists::{EditedDocument, EditedFile};
use sxmle_app::perf::{self, Phase};
use sxmle_domain::game::entities::{
	Engine, Gearbox, SuspensionSet, Truck, TruckAddon, Wheel, Wheels, Winch,
};
use sxmle_domain::xml::{Element, parse_bytes};
use tauri::{AppHandle, State};

use crate::commands::archive::emit_state;
use crate::commands::game::files;
use crate::commands::operations::{OperationKind, ProgressThrottle, emit_progress};
use crate::defaults::{self, DefaultValue};
use crate::error::{AppResult, CommandError};
use crate::state::AppState;

/// Элемент документа по имени.
fn element<'a>(document: &'a Document, name: &str) -> AppResult<&'a Element> {
	document.view().element(name).ok_or_else(|| {
		CommandError::not_found(format!("{}: элемент {name}", document.info().archive_name))
	})
}

/// Открывает документ игры и регистрирует его в реестре.
#[tauri::command]
#[specta::specta]
pub fn open_document(
	state: State<'_, AppState>,
	kind: DocumentKind,
	name: String,
	mod_name: Option<String>,
) -> AppResult<DocumentInfo> {
	state.reject_if_ai()?;

	let files = files(&state, mod_name);
	let mut documents = state.documents();

	Ok(documents.open(&files, kind, &name)?)
}

/// Открывает аддон по пути из списка аддонов.
#[tauri::command]
#[specta::specta]
pub fn open_addon_document(state: State<'_, AppState>, path: String) -> AppResult<DocumentInfo> {
	state.reject_if_ai()?;

	let files = files(&state, None);
	let mut documents = state.documents();

	Ok(documents.open_at(&files, DocumentKind::Addon, Path::new(&path))?)
}

/// Сведения об открытом документе.
#[tauri::command]
#[specta::specta]
pub fn document_info(state: State<'_, AppState>, doc_id: String) -> AppResult<DocumentInfo> {
	let documents = state.documents();

	Ok(documents.get(&doc_id)?.info().clone())
}

/// Открытые документы.
#[tauri::command]
#[specta::specta]
pub fn list_documents(state: State<'_, AppState>) -> Vec<DocumentInfo> {
	state.documents().list()
}

/// Документы с несохранёнными правками.
#[tauri::command]
#[specta::specta]
pub fn dirty_documents(state: State<'_, AppState>) -> Vec<DocumentInfo> {
	state.documents().dirty()
}

/// Закрывает документ; изменённый документ закрывается только с force.
#[tauri::command]
#[specta::specta]
pub fn close_document(
	state: State<'_, AppState>,
	doc_id: String,
	force: Option<bool>,
) -> AppResult<bool> {
	state.reject_if_ai()?;

	let mut documents = state.documents();

	Ok(documents.close(&doc_id, force.unwrap_or(false))?)
}

/// Модель трака из открытого документа.
#[tauri::command]
#[specta::specta]
pub fn document_truck(state: State<'_, AppState>, doc_id: String) -> AppResult<Truck> {
	let documents = state.documents();
	let document = documents.get(&doc_id)?;

	Ok(Truck::read(
		element(document, "Truck")?,
		document.templates(),
	))
}

/// Модели двигателей из открытого документа.
#[tauri::command]
#[specta::specta]
pub fn document_engines(state: State<'_, AppState>, doc_id: String) -> AppResult<Vec<Engine>> {
	let documents = state.documents();
	let document = documents.get(&doc_id)?;

	Ok(Engine::list(document.view(), document.templates()))
}

/// Модели коробок передач из открытого документа.
#[tauri::command]
#[specta::specta]
pub fn document_gearboxes(state: State<'_, AppState>, doc_id: String) -> AppResult<Vec<Gearbox>> {
	let documents = state.documents();
	let document = documents.get(&doc_id)?;

	Ok(Gearbox::list(document.view(), document.templates()))
}

/// Наборы подвесок из открытого документа.
#[tauri::command]
#[specta::specta]
pub fn document_suspensions(
	state: State<'_, AppState>,
	doc_id: String,
) -> AppResult<Vec<SuspensionSet>> {
	let documents = state.documents();
	let document = documents.get(&doc_id)?;

	Ok(SuspensionSet::list(document.view(), document.templates()))
}

/// Лебёдки из открытого документа.
#[tauri::command]
#[specta::specta]
pub fn document_winches(state: State<'_, AppState>, doc_id: String) -> AppResult<Vec<Winch>> {
	let documents = state.documents();
	let document = documents.get(&doc_id)?;

	Ok(Winch::list(document.view(), document.templates()))
}

/// Набор шин и дисков из открытого документа.
#[tauri::command]
#[specta::specta]
pub fn document_wheels(state: State<'_, AppState>, doc_id: String) -> AppResult<Wheels> {
	let documents = state.documents();
	let document = documents.get(&doc_id)?;

	Wheels::from_document(document.view(), document.templates())
		.ok_or_else(|| missing(document, "TruckWheels"))
}

/// Одиночное колесо из открытого документа.
#[tauri::command]
#[specta::specta]
pub fn document_wheel(state: State<'_, AppState>, doc_id: String) -> AppResult<Wheel> {
	let documents = state.documents();
	let document = documents.get(&doc_id)?;

	Wheel::from_document(document.view(), document.templates())
		.ok_or_else(|| missing(document, "TruckWheel"))
}

/// Аддон из открытого документа.
#[tauri::command]
#[specta::specta]
pub fn document_addon(state: State<'_, AppState>, doc_id: String) -> AppResult<TruckAddon> {
	let documents = state.documents();
	let document = documents.get(&doc_id)?;

	TruckAddon::from_document(document.view(), document.templates())
		.ok_or_else(|| missing(document, "TruckAddon"))
}

/// Устанавливает атрибут элемента; value равное None удаляет атрибут.
#[tauri::command]
#[specta::specta]
pub fn set_attr(
	state: State<'_, AppState>,
	doc_id: String,
	revision: u32,
	selector: String,
	name: String,
	value: Option<String>,
) -> AppResult<MutationResult> {
	state.reject_if_ai()?;

	let mut documents = state.documents();

	Ok(documents.set_attr(&doc_id, revision, &selector, &name, value.as_deref())?)
}

/// Заменяет текст элемента.
#[tauri::command]
#[specta::specta]
pub fn set_text(
	state: State<'_, AppState>,
	doc_id: String,
	revision: u32,
	selector: String,
	text: String,
) -> AppResult<MutationResult> {
	state.reject_if_ai()?;

	let mut documents = state.documents();

	Ok(documents.set_text(&doc_id, revision, &selector, &text)?)
}

/// Добавляет дочерний элемент; index — позиция среди одноимённых соседей.
#[tauri::command]
#[specta::specta]
pub fn add_element(
	state: State<'_, AppState>,
	doc_id: String,
	revision: u32,
	parent: String,
	name: String,
	index: Option<u32>,
) -> AppResult<MutationResult> {
	state.reject_if_ai()?;

	let mut documents = state.documents();
	let index = index.map(|value| value as usize);

	Ok(documents.add_element(&doc_id, revision, &parent, &name, index)?)
}

/// Удаляет элемент по пути.
#[tauri::command]
#[specta::specta]
pub fn remove_element(
	state: State<'_, AppState>,
	doc_id: String,
	revision: u32,
	selector: String,
) -> AppResult<MutationResult> {
	state.reject_if_ai()?;

	let mut documents = state.documents();

	Ok(documents.remove_element(&doc_id, revision, &selector)?)
}

/// Переставляет элемент в списке одноимённых соседей.
#[tauri::command]
#[specta::specta]
pub fn move_element(
	state: State<'_, AppState>,
	doc_id: String,
	revision: u32,
	selector: String,
	to: u32,
) -> AppResult<MutationResult> {
	state.reject_if_ai()?;

	let mut documents = state.documents();

	Ok(documents.move_element(&doc_id, revision, &selector, to as usize)?)
}

/// Запоминает состояние действий до первой правки; повторно не перезаписывает.
///
/// Снимок пишется до мутации: если файл снимков не записан, действие не
/// применяется — иначе сброс позже был бы невозможен, а пользователь об этом
/// не узнал бы.
fn remember_actions(state: &AppState, doc_id: &str) -> AppResult<()> {
	let (archive_name, baseline) = {
		let documents = state.documents();
		let archive_name = documents.get(doc_id)?.info().archive_name.clone();
		let baseline = documents.action_baseline(doc_id)?;

		(archive_name, baseline)
	};

	state
		.baselines()
		.remember(&archive_name, baseline)
		.map_err(CommandError::io)?;

	Ok(())
}

/// Добавляет или убирает кран трака.
#[tauri::command]
#[specta::specta]
pub fn set_crane(
	state: State<'_, AppState>,
	doc_id: String,
	revision: u32,
	crane: Crane,
	enabled: bool,
) -> AppResult<MutationResult> {
	state.reject_if_ai()?;

	remember_actions(&state, &doc_id)?;

	let mut documents = state.documents();

	Ok(documents.set_crane(&doc_id, revision, crane, enabled)?)
}

/// Добавляет или убирает прицеп трака.
#[tauri::command]
#[specta::specta]
pub fn set_trailer(
	state: State<'_, AppState>,
	doc_id: String,
	revision: u32,
	trailer: Trailer,
	enabled: bool,
) -> AppResult<MutationResult> {
	state.reject_if_ai()?;

	remember_actions(&state, &doc_id)?;

	let mut documents = state.documents();

	Ok(documents.set_trailer(&doc_id, revision, trailer, enabled)?)
}

/// Добавляет или убирает кран «Банан бандита».
#[tauri::command]
#[specta::specta]
pub fn set_bandit_crane(
	state: State<'_, AppState>,
	doc_id: String,
	revision: u32,
	enabled: bool,
) -> AppResult<MutationResult> {
	state.reject_if_ai()?;

	remember_actions(&state, &doc_id)?;

	let mut documents = state.documents();

	Ok(documents.set_bandit_crane(&doc_id, revision, enabled)?)
}

/// Общая часть команды сброса действий: базовое состояние и удаление снимка.
///
/// Сначала берётся базовое состояние из выгрузки игры: оно описывает исходные
/// сокеты любого трака основной игры и DLC, даже если пользователь ни разу не
/// менял действия в 2.0.0. Снимок `action-baselines.json` остаётся запасным
/// вариантом для модов и файлов, которых в выгрузке нет.
fn reset_actions_for(state: &AppState, doc_id: &str) -> AppResult<ActionResetReport> {
	let (archive_name, info) = {
		let documents = state.documents();
		let info = documents.get(doc_id)?.info().clone();

		(info.archive_name.clone(), info)
	};
	let baseline = defaults::action(&info).or_else(|| state.baselines().get(&archive_name));

	let Some(baseline) = baseline else {
		let documents = state.documents();
		let info = documents.get(doc_id)?.info();

		return Ok(ActionResetReport {
			doc_id: info.doc_id.clone(),
			revision: info.revision,
			dirty: info.dirty,
			changed: 0,
			skipped: Vec::new(),
			has_baseline: false,
		});
	};

	let report = {
		let mut documents = state.documents();

		documents.reset_actions(doc_id, &baseline)?
	};

	// Если что-то не удалось вернуть, снимок остаётся для повтора.
	if report.skipped.is_empty() {
		state
			.baselines()
			.remove(&archive_name)
			.map_err(CommandError::io)?;
	}

	Ok(report)
}

/// Возвращает краны, прицепы и «Банан бандита» к состоянию до первой правки.
#[tauri::command]
#[specta::specta]
pub fn reset_actions(state: State<'_, AppState>, doc_id: String) -> AppResult<ActionResetReport> {
	state.reject_if_ai()?;

	reset_actions_for(&state, &doc_id)
}

/// Сохраняет документ на диск и сразу обновляет его архив.
#[tauri::command]
#[specta::specta]
pub async fn save_document(
	app: AppHandle,
	state: State<'_, AppState>,
	doc_id: String,
) -> AppResult<SaveResult> {
	state.reject_if_ai()?;

	let info = state.documents().get(&doc_id)?.info().clone();
	let _guard = state
		.operation()
		.try_start(OperationKind::SaveDocuments)
		.ok_or_else(|| CommandError::conflict("другая операция уже выполняется"))?;
	let saved = persist_documents(&app, &state, vec![info], OperationKind::SaveDocuments).await?;

	saved
		.into_iter()
		.next()
		.ok_or_else(|| CommandError::conflict("документ не изменён: сохранять нечего"))
}

/// Сохраняет все изменённые документы и сразу обновляет их архивы.
///
/// `force` обновляет архив даже без dirty-правок: так сброс сразу
/// переносится в исходный `.pak`, не дожидаясь отдельного «Обновить архив».
#[tauri::command]
#[specta::specta]
pub async fn save_all_documents(
	app: AppHandle,
	state: State<'_, AppState>,
	force: Option<bool>,
) -> AppResult<Vec<SaveResult>> {
	state.reject_if_ai()?;

	let force = force.unwrap_or(false);
	let _guard = state
		.operation()
		.try_start(OperationKind::SaveDocuments)
		.ok_or_else(|| CommandError::conflict("другая операция уже выполняется"))?;
	// При force проверяются все открытые документы: архив пересобирается и без правок.
	let checked = if force {
		state.documents().list()
	} else {
		state.documents().dirty()
	};
	let saved =
		persist_documents(&app, &state, checked.clone(), OperationKind::SaveDocuments).await?;

	if saved.is_empty() && !force {
		return Ok(saved);
	}

	// Правок нет, но force: архив всё равно пересобирается.
	if force && saved.is_empty() {
		ensure_initial_unchanged(&state, &checked)?;
		ensure_archives_writable(&state, &checked)?;
		update_archives(
			&app,
			&state,
			checked,
			Vec::new(),
			Vec::new(),
			OperationKind::SaveDocuments,
		)
		.await?;
	}

	Ok(saved)
}

/// Сохраняет перечисленные документы одним сценарием: проверка архива, журнал
/// полей, запись изменённых, метка «изменён» и пересборка их архивов.
///
/// Сохраняются только изменённые документы из списка; `documents` — полный
/// список затронутых документов, по нему выбираются архивы для пересборки
/// (`save_all(force)` пересобирает архив и без правок). Импорт `.epf` передаёт
/// сюда изменённые документы графа, чтобы пересобрать каждый архив один раз.
pub(crate) async fn persist_documents(
	app: &AppHandle,
	state: &AppState,
	documents: Vec<DocumentInfo>,
	kind: OperationKind,
) -> AppResult<Vec<SaveResult>> {
	let pending = state.documents().pending().list();
	let dirty: Vec<DocumentInfo> = {
		let open = state.documents();

		documents
			.iter()
			.filter_map(|info| {
				let document = open.get(&info.doc_id).ok()?;

				document.info().dirty.then(|| document.info().clone())
			})
			.collect()
	};

	if dirty.is_empty() && pending.is_empty() {
		return Ok(Vec::new());
	}

	// Проверка отпечатка до записи: в изменившийся архив писать нельзя.
	ensure_initial_unchanged(state, &documents)?;

	// Архив, занятый игрой, не пересобирается: файлы не пишутся, `dirty` остаётся.
	ensure_archives_writable(state, &documents)?;

	// `pending`-записи всегда идут в основной архив: он проверяется и тогда,
	// когда сохраняются только записи архива без документов.
	if !pending.is_empty() {
		let Some(path) = state.config().initial_path else {
			return Err(CommandError::conflict(
				"архив не выбран: несохранённые записи архива сохранить некуда",
			));
		};
		let archive = Path::new(&path);

		integrity::require_unchanged(archive, &state.paths().archive_fingerprint())?;

		if archive.is_file() && !archive::writable(archive) {
			return Err(CommandError::archive_locked(
				"SnowRunner запущен — закройте игру: изменения сохранятся в архив после закрытия",
			));
		}
	}

	// Снимок старого файла читается до записи: иначе на диске уже новое дерево.
	let snapshots = Phase::with("persist snapshots", || snapshots(state, &dirty));
	let saved = {
		let mut open = state.documents();
		let mut saved = Vec::with_capacity(dirty.len());
		let _phase = Phase::start("persist save docs");

		for info in &dirty {
			saved.push(open.save_with_bytes(&info.doc_id)?);
		}

		saved
	};
	let results: Vec<SaveResult> = saved.iter().map(SavedDocument::result).collect();

	Phase::with("persist journal", || save_journal(state, &snapshots))?;
	Phase::with("persist edited", || mark_edited(state, &results))?;

	let pending_names: Vec<String> = pending
		.iter()
		.map(|entry| entry.archive_name.clone())
		.collect();

	update_archives(app, state, documents, saved, pending, kind).await?;

	// Очередь очищается только после успешной пересборки: при ошибке
	// несохранённая правка остаётся и может быть сохранена после исправления.
	if !pending_names.is_empty() {
		let mut open = state.documents();

		for name in pending_names {
			open.pending_mut().take(&name);
		}
	}

	Ok(results)
}

/// Проверяет основной архив до записи файлов документов.
///
/// Модовые документы не блокируются сменой основного архива: у них свой `.pak`.
pub(crate) fn ensure_initial_unchanged(
	state: &AppState,
	documents: &[DocumentInfo],
) -> AppResult<()> {
	if documents.iter().all(|document| document.mod_name.is_some()) {
		return Ok(());
	}

	let Some(archive) = state.config().initial_path else {
		return Ok(());
	};

	integrity::require_unchanged(Path::new(&archive), &state.paths().archive_fingerprint())?;

	Ok(())
}

/// Проверяет, что архивы не заняты игрой, до записи файлов документов.
///
/// Проба — эвристика (план 14, §4.6): окончательная атомарная замена всё равно
/// может не пройти, но типичный случай «SnowRunner запущен» ловится до записи.
fn ensure_archives_writable(state: &AppState, documents: &[DocumentInfo]) -> AppResult<()> {
	for target in archive_targets(state, documents)? {
		if target.archive.is_file() && !archive::writable(&target.archive) {
			return Err(CommandError::archive_locked(
				"SnowRunner запущен — закройте игру: изменения сохранятся в архив после закрытия",
			));
		}
	}

	Ok(())
}

/// Цель обновления архива после сохранения документов.
struct ArchiveTarget {
	/// Файл архива.
	archive: PathBuf,

	/// Каталог с файлами для пересборки.
	dir: PathBuf,

	/// Цель — основной архив игры.
	main: bool,

	/// Мод цели; None — основной архив.
	mod_name: Option<String>,
}

/// Архивы, которые нужно обновить после сохранения документов.
fn archive_targets(state: &AppState, documents: &[DocumentInfo]) -> AppResult<Vec<ArchiveTarget>> {
	let config = state.config();
	let mods = state.mods();
	let mut seen = BTreeSet::new();
	let mut targets = Vec::new();

	for document in documents {
		if !seen.insert(document.mod_name.clone()) {
			continue;
		}

		match &document.mod_name {
			Some(name) => {
				let entry = mods
					.entries()
					.iter()
					.find(|entry| entry.name == *name)
					.ok_or_else(|| CommandError::not_found(format!("мод не найден: {name}")))?;

				targets.push(ArchiveTarget {
					archive: PathBuf::from(&entry.path),
					dir: state.paths().mods_temp().join(name),
					main: false,
					mod_name: Some(name.clone()),
				});
			}
			None => {
				let Some(path) = &config.initial_path else {
					continue;
				};

				targets.push(ArchiveTarget {
					archive: PathBuf::from(path),
					dir: state.paths().main_temp(),
					main: true,
					mod_name: None,
				});
			}
		}
	}

	Ok(targets)
}

/// Пересобирает архивы из распакованных каталогов в фоне.
///
/// Изменения сценария сохранения группируются по цели: для каждого архива
/// пересобираются только изменённые записи, без обхода `mainTemp` и CRC всего
/// дерева. Пустой список изменений (например, `save_all(force)` без правок)
/// остаётся полной пересборкой из каталога.
///
/// `pending` — несохранённые записи архива (`sxmle_write_entry`): их байты
/// добавляются в пересборку основного архива вместе с документами, поэтому
/// сохранение документов и записей — один `persist`. Если документов нет,
/// основной архив всё равно пересобирается только этими записями.
///
/// Для `SaveDocuments` прогресс идёт по записям архива; для `ImportEpf`
/// поштучный прогресс не шлётся (только `0/0` перед сборкой), иначе интерфейс
/// показал бы кнопку отмены, которой на этом этапе нет.
async fn update_archives(
	app: &AppHandle,
	state: &AppState,
	documents: Vec<DocumentInfo>,
	saved: Vec<SavedDocument>,
	pending: Vec<PendingEntry>,
	kind: OperationKind,
) -> AppResult<()> {
	let mut targets = archive_targets(state, &documents)?;

	if targets.is_empty() && pending.is_empty() {
		return Ok(());
	}

	// Записи архива пишутся только в основной архив: цель добавляется и тогда,
	// когда документов для сохранения нет.
	if !pending.is_empty() && !targets.iter().any(|target| target.main) {
		let Some(path) = state.config().initial_path else {
			return Err(CommandError::conflict(
				"архив не выбран: несохранённые записи архива сохранить некуда",
			));
		};

		targets.push(ArchiveTarget {
			archive: PathBuf::from(path),
			dir: state.paths().main_temp(),
			main: true,
			mod_name: None,
		});
	}

	// Изменения по цели: байты документов уже в памяти, повторное чтение
	// файлов и CRC всего каталога не нужны.
	let mut changes: BTreeMap<Option<String>, Vec<ArchiveChange>> = BTreeMap::new();

	for document in saved {
		changes
			.entry(document.info.mod_name.clone())
			.or_default()
			.push(ArchiveChange {
				name: document.info.archive_name.clone(),
				bytes: document.bytes,
			});
	}

	if !pending.is_empty() {
		let main_changes = changes.entry(None).or_default();

		for entry in pending {
			main_changes.push(ArchiveChange {
				name: entry.archive_name,
				bytes: entry.bytes,
			});
		}
	}

	let store = state.paths().archive_fingerprint();
	let main = state.config().initial_path.map(PathBuf::from);
	let updated_main = targets.iter().any(|target| target.main);
	let per_record = kind == OperationKind::SaveDocuments;

	perf::count(
		"persist archive changes",
		changes.values().map(Vec::len).sum::<usize>() as u64,
	);

	// Пересборка архива не отменяется: интерфейс показывает «Сборка архива…».
	emit_progress(app, kind, 0, 0, None);

	let progress_app = app.clone();

	let updated = tauri::async_runtime::spawn_blocking(move || {
		let _guard = crate::commands::archive_guard();

		for target in targets {
			// Событие на каждую запись — это тысячи сообщений IPC: пропускаем
			// промежуточные, но последнее отправляем всегда.
			let mut throttle = ProgressThrottle::new();
			let mut progress = |current: usize, total: usize| {
				if per_record && throttle.should_emit(current, total) {
					emit_progress(&progress_app, kind, current, total, None);
				}
			};
			let target_changes = changes.remove(&target.mod_name).unwrap_or_default();

			if target_changes.is_empty() {
				if target.main {
					archive::update_checked(&target.archive, &target.dir, &store, &mut progress)?;
				} else {
					archive::update_from_dir(&target.archive, &target.dir, &mut progress)?;
				}
			} else if target.main {
				archive::update_changed_checked(
					&target.archive,
					&target_changes,
					&store,
					&mut progress,
				)?;
			} else {
				archive::update_changed(&target.archive, &target_changes, &mut progress)?;
			}
		}

		// Сохранение мода не трогает основной архив: сообщаем его настоящее состояние,
		// иначе UI снял бы режим чтения с изменившегося `initial.pak`.
		let state = if updated_main {
			ArchiveState::Ok
		} else {
			integrity::check(main.as_deref(), &store).state
		};

		Ok::<ArchiveState, archive::ArchiveError>(state)
	})
	.await
	.map_err(CommandError::internal)?
	.map_err(CommandError::from)?;

	emit_state(app, updated);

	Ok(())
}

/// Поля документа до и после сохранения — для журнала истории полей.
struct JournalSnapshot {
	/// Сведения о документе.
	info: DocumentInfo,

	/// Поля файла на диске; None — старый файл не прочитан.
	disk: Option<FieldMap>,

	/// Поля сохраняемого дерева.
	tree: FieldMap,
}

/// Снимок документа; None — у вида нет правил полей.
fn snapshot(document: &Document) -> Option<JournalSnapshot> {
	let info = document.info().clone();

	editable::rules(info.kind)?;

	let tree = changes::collect_fields(info.kind, document.document());
	let disk = std::fs::read(&info.path)
		.ok()
		.and_then(|bytes| parse_bytes(&bytes).ok())
		.map(|document| changes::collect_fields(info.kind, &document));

	Some(JournalSnapshot { info, disk, tree })
}

/// Снимки открытых документов перед сохранением.
fn snapshots(state: &AppState, documents: &[DocumentInfo]) -> Vec<JournalSnapshot> {
	let open = state.documents();

	documents
		.iter()
		.filter_map(|info| open.get(&info.doc_id).ok().and_then(snapshot))
		.collect()
}

/// Обновление записи журнала после сохранения.
///
/// Виды без правил (одиночное колесо) и документы, у которых старый файл не
/// прочитан, журнал не трогают: старая история остаётся как была.
fn merge_snapshot(
	info: &DocumentInfo,
	disk: Option<&FieldMap>,
	tree: &FieldMap,
	current: Option<&EditedDocument>,
) -> Option<EditedDocument> {
	editable::rules(info.kind)?;

	Some(changes::merge_saved(info, disk?, tree, current))
}

/// Записывает обновлённые записи журнала одним пакетом.
///
/// `merge_snapshot` видит актуальную запись: заменённую ранее в этом же пакете
/// или прочитанную из журнала. Файл журнала пишется один раз на пакет, а не на
/// каждый документ.
fn save_journal(state: &AppState, snapshots: &[JournalSnapshot]) -> AppResult<()> {
	let mut library = state.library();
	let mut replaced: BTreeMap<String, EditedDocument> = BTreeMap::new();
	let mut updates = Vec::new();

	for snapshot in snapshots {
		let key = snapshot.info.archive_name.to_lowercase();
		let current = replaced
			.get(&key)
			.or_else(|| library.document(&snapshot.info.archive_name));

		if let Some(document) = merge_snapshot(
			&snapshot.info,
			snapshot.disk.as_ref(),
			&snapshot.tree,
			current,
		) {
			replaced.insert(key, document.clone());
			updates.push(document);
		}
	}

	drop(replaced);

	library.replace_documents(updates)?;

	Ok(())
}

/// Помечает сохранённые траки и прицепы изменёнными.
fn mark_edited(state: &AppState, saved: &[SaveResult]) -> AppResult<()> {
	let documents = state.documents();
	let mut entries = Vec::new();

	for item in saved {
		let info = documents.get(&item.doc_id)?.info();

		if !matches!(info.kind, DocumentKind::Truck | DocumentKind::Trailer) {
			continue;
		}

		entries.push(EditedFile {
			name: info.name.clone(),
			is_trailer: info.kind == DocumentKind::Trailer,
			dlc: info.dlc.clone(),
			mod_name: info.mod_name.clone(),
		});
	}

	drop(documents);

	state.library().mark_edited_many(entries)?;

	Ok(())
}

/// Читает документ заново с диска, отбрасывая правки в памяти.
#[tauri::command]
#[specta::specta]
pub fn reset_document(state: State<'_, AppState>, doc_id: String) -> AppResult<DocumentInfo> {
	state.reject_if_ai()?;

	// Путь документа абсолютный, но шаблоны читаются из GameFiles: для файла
	// мода нужен контекст мода, иначе шаблоны возьмутся из основной игры.
	let mod_name = {
		let documents = state.documents();

		documents.get(&doc_id)?.info().mod_name.clone()
	};
	let files = files(&state, mod_name);
	let mut documents = state.documents();

	Ok(documents.reset(&doc_id, &files)?)
}

/// Значения по умолчанию полей открытого документа.
#[tauri::command]
#[specta::specta]
pub fn document_defaults(
	state: State<'_, AppState>,
	doc_id: String,
) -> AppResult<Vec<DefaultValue>> {
	let documents = state.documents();
	let document = documents.get(&doc_id)?;

	Ok(defaults::values(document.info()))
}

/// Сбрасывает поля документа к значениям игры из встроенной выгрузки.
#[tauri::command]
#[specta::specta]
pub fn reset_document_defaults(
	state: State<'_, AppState>,
	doc_id: String,
) -> AppResult<DefaultsReport> {
	state.reject_if_ai()?;

	let (values, authoritative) = {
		let documents = state.documents();
		let document = documents.get(&doc_id)?;

		(
			defaults::attributes(document.info()),
			defaults::authoritative(document.info()),
		)
	};
	let mut documents = state.documents();

	Ok(documents.apply_defaults(&doc_id, &values, authoritative)?)
}

/// Ошибка отсутствия корневого элемента документа.
fn missing(document: &Document, name: &str) -> CommandError {
	CommandError::not_found(format!("{}: элемент {name}", document.info().archive_name))
}

#[cfg(test)]
mod tests {
	use std::collections::BTreeMap;
	use std::fs;
	use std::path::{Path, PathBuf};

	use sxmle_app::action_baselines::Baselines;
	use sxmle_app::game::{GameDirs, GameFiles};
	use sxmle_app::paths::{DataMode, Paths};

	use super::*;

	/// Сведения о документе для журнала.
	fn info(kind: DocumentKind, name: &str) -> DocumentInfo {
		DocumentInfo {
			doc_id: "doc-1".to_owned(),
			kind,
			name: name.to_owned(),
			path: String::new(),
			archive_name: format!("[media]\\classes\\{name}.xml"),
			dlc: None,
			mod_name: None,
			revision: 1,
			dirty: true,
		}
	}

	/// Снимок полей с одним значением.
	fn map(attribute: &str, value: Option<&str>) -> FieldMap {
		[(
			("/Truck/TruckData".to_owned(), attribute.to_owned()),
			value.map(str::to_owned),
		)]
		.into_iter()
		.collect::<BTreeMap<_, _>>()
	}

	#[test]
	fn журнал_запоминает_правку_двигателя_трака_и_аддона() {
		for kind in [
			DocumentKind::Engines,
			DocumentKind::Truck,
			DocumentKind::Addon,
		] {
			let disk = map("FuelCapacity", Some("100"));
			let tree = map("FuelCapacity", Some("120"));
			let merged = merge_snapshot(&info(kind, "a"), Some(&disk), &tree, None)
				.expect("вид с правилами");

			assert_eq!(merged.fields.len(), 1);
			assert_eq!(merged.fields[0].base.as_deref(), Some("100"));
			assert_eq!(merged.fields[0].value.as_deref(), Some("120"));
		}
	}

	#[test]
	fn вид_без_правил_не_пишется_в_журнал() {
		let disk = map("FuelCapacity", Some("100"));
		let tree = map("FuelCapacity", Some("120"));

		assert!(
			merge_snapshot(&info(DocumentKind::Wheel, "w"), Some(&disk), &tree, None).is_none()
		);
	}

	#[test]
	fn нечитаемый_старый_файл_не_меняет_журнал() {
		let tree = map("FuelCapacity", Some("120"));

		assert!(
			merge_snapshot(&info(DocumentKind::Truck, "a"), None, &tree, None).is_none(),
			"без снимка диска запись журнала остаётся прежней"
		);
	}

	/// Трак с краном RU и обычным прицепом.
	const ACTIONS: &str = "<Truck><GameData><AddonSockets>\
<Socket Names=\"MinicraneRU\"/>\
<Socket Names=\"Trailer\"/>\
</AddonSockets></GameData></Truck>";

	/// Уникальный каталог теста.
	fn temp_dir(prefix: &str) -> PathBuf {
		let dir =
			std::env::temp_dir().join(format!("sxmle-command-{prefix}-{}", std::process::id()));

		let _ = fs::remove_dir_all(&dir);
		fs::create_dir_all(&dir).expect("каталог теста");

		dir
	}

	/// Состояние приложения во временном каталоге.
	fn app_state(dir: &Path) -> AppState {
		AppState::new(Paths {
			root: dir.to_path_buf(),
			data_root: dir.to_path_buf(),
			mode: DataMode::Installed,
		})
	}

	/// Файлы игры поверх каталога теста.
	fn game_files(dir: &Path) -> GameFiles {
		fs::create_dir_all(dir.join("[media]/classes/trucks")).expect("каталог траков");

		GameFiles::new(
			GameDirs {
				root: dir.to_path_buf(),
				classes: dir.join("[media]/classes"),
				templates: dir.join("[media]/_templates"),
				dlc: dir.join("[media]/_dlc"),
				mods: dir.join("mods"),
			},
			None,
		)
	}

	/// Записывает и открывает трак с действиями.
	fn open_truck(state: &AppState, dir: &Path, source: &str) -> DocumentInfo {
		let files = game_files(dir);

		fs::write(dir.join("[media]/classes/trucks/truck.xml"), source).expect("файл трака");

		state
			.documents()
			.open(&files, DocumentKind::Truck, "truck")
			.expect("документ открыт")
	}

	#[test]
	fn без_снимка_сброс_не_ошибка() {
		let dir = temp_dir("reset-empty");
		let state = app_state(&dir);
		let info = open_truck(&state, &dir, ACTIONS);

		let report = reset_actions_for(&state, &info.doc_id).unwrap();

		assert!(!report.has_baseline);
		assert_eq!(report.changed, 0);
		assert!(report.skipped.is_empty());
		assert_eq!(report.doc_id, info.doc_id);
		assert_eq!(report.revision, 0);
		assert!(!report.dirty);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn сброс_берёт_базовые_действия_из_выгрузки() {
		let dir = temp_dir("reset-export");
		let state = app_state(&dir);
		let files = game_files(&dir);

		fs::write(dir.join("[media]/classes/trucks/ank_mk38.xml"), ACTIONS).expect("файл трака");

		let info = state
			.documents()
			.open(&files, DocumentKind::Truck, "ank_mk38")
			.expect("документ открыт");
		let baseline = defaults::action(&info).expect("трак есть в выгрузке");
		let target = !baseline.crane_us;

		state
			.documents()
			.set_crane(&info.doc_id, 0, Crane::Us, target)
			.expect("кран изменён");

		let report = reset_actions_for(&state, &info.doc_id).expect("сброс");

		assert!(
			report.has_baseline,
			"база взята из выгрузки, а не из снимка"
		);
		assert!(
			report.changed >= 1,
			"действия вернулись к базовому состоянию"
		);
		assert!(report.skipped.is_empty());
		assert!(
			state.baselines().get(&info.archive_name).is_none(),
			"снимок не понадобился"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn первая_правка_создаёт_снимок_и_не_перезаписывает_его() {
		let dir = temp_dir("remember");
		let state = app_state(&dir);
		let info = open_truck(&state, &dir, ACTIONS);
		let archive_name = info.archive_name.clone();

		remember_actions(&state, &info.doc_id).unwrap();

		let saved = state.baselines().get(&archive_name).expect("снимок создан");

		assert!(saved.crane_ru, "снимок до мутации");
		assert!(!saved.crane_us);

		state
			.documents()
			.set_crane(&info.doc_id, 0, Crane::Us, true)
			.unwrap();
		remember_actions(&state, &info.doc_id).unwrap();

		assert_eq!(
			state.baselines().get(&archive_name),
			Some(saved),
			"снимок не перезаписан"
		);
		assert_eq!(
			Baselines::load(state.paths().action_baselines()).get(&archive_name),
			Some(saved),
			"снимок попал в файл"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn успешный_сброс_удаляет_снимок() {
		let dir = temp_dir("reset");
		let state = app_state(&dir);
		let info = open_truck(&state, &dir, ACTIONS);

		remember_actions(&state, &info.doc_id).unwrap();
		state
			.documents()
			.set_crane(&info.doc_id, 0, Crane::Us, true)
			.unwrap();

		let report = reset_actions_for(&state, &info.doc_id).unwrap();

		assert!(report.has_baseline);
		assert_eq!(report.changed, 1);
		assert!(report.skipped.is_empty());
		assert!(
			state.baselines().get(&info.archive_name).is_none(),
			"снимок удалён из памяти"
		);
		assert!(
			Baselines::load(state.paths().action_baselines())
				.get(&info.archive_name)
				.is_none(),
			"в файле записи нет"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn очистка_снимков_убирает_и_файл() {
		let dir = temp_dir("clear");
		let state = app_state(&dir);
		let info = open_truck(&state, &dir, ACTIONS);

		remember_actions(&state, &info.doc_id).unwrap();
		state.clear_baselines().unwrap();

		assert!(state.baselines().get(&info.archive_name).is_none());
		assert!(
			Baselines::load(state.paths().action_baselines())
				.get(&info.archive_name)
				.is_none()
		);

		let _ = fs::remove_dir_all(&dir);
	}
}
