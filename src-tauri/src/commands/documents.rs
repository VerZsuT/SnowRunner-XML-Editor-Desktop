//! Команды реестра документов: открытие, чтение сущностей, мутации и сохранение.
//!
//! Документ открывается один раз и живёт в памяти Rust до закрытия: команды
//! адресуются идентификатором docId, а мутации — ещё и ожидаемой версией
//! revision, поэтому устаревшая правка не будет применена молча.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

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
use tauri::{AppHandle, Manager, State};

use crate::commands::archive::emit_state;
use crate::commands::game::files;
use crate::commands::operations::{OperationKind, ProgressThrottle, emit_progress};
use crate::defaults::{self, DefaultValue};
use crate::error::{AppResult, CommandError};
use crate::state::{AppState, OperationGuard};
use crate::watcher::WatcherState;

/// Элемент документа по имени.
fn element<'a>(document: &'a Document, name: &str) -> AppResult<&'a Element> {
	document.view().element(name).ok_or_else(|| {
		CommandError::not_found(format!("{}: элемент {name}", document.info().archive_name))
	})
}

/// Открывает документ игры и регистрирует его в реестре.
///
/// Разбор одного файла короткий, но чтение — ввод-вывод: команда исполняется в
/// пуле потоков Tauri (`#[tauri::command(async)]`), отдельный охранник
/// операции не нужен.
#[tauri::command(async)]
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
///
/// Чтение файла — ввод-вывод: команда исполняется в пуле потоков Tauri,
/// отдельный охранник операции не нужен.
#[tauri::command(async)]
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

/// Запрос сохранения: документы и признак пересборки архива без правок.
pub(crate) struct SaveRequest {
	/// Полный список затронутых документов: по нему выбираются архивы.
	pub documents: Vec<DocumentInfo>,

	/// Пересобрать архивы, даже если правок и записей нет.
	pub force_rebuild: bool,
}

/// Порт побочных эффектов сохранения: прогресс, состояние архива, записанные файлы.
///
/// Tauri реализует его событиями (этап 2 добавит watcher), тесты — записью
/// вызовов; сценарий [`SaveSession::run`] не знает `AppHandle`.
pub(crate) trait SaveUi: Send + Sync {
	/// Прогресс пересборки архива.
	fn progress(&self, kind: OperationKind, current: usize, total: usize);

	/// Новое состояние архива.
	fn archive_state(&self, state: ArchiveState);

	/// Документы записаны на диск: их пути и байты.
	fn documents_written(&self, paths: &[PathBuf], bytes: &[Vec<u8>]);
}

/// [`SaveUi`] для Tauri: события webview.
pub(crate) struct TauriSaveUi {
	/// Окно приложения.
	app: AppHandle,
}

impl TauriSaveUi {
	/// Порт событий окна приложения.
	pub(crate) fn new(app: AppHandle) -> Self {
		Self { app }
	}
}

impl SaveUi for TauriSaveUi {
	fn progress(&self, kind: OperationKind, current: usize, total: usize) {
		emit_progress(&self.app, kind, current, total, None);
	}

	fn archive_state(&self, state: ArchiveState) {
		emit_state(&self.app, state);
	}

	fn documents_written(&self, paths: &[PathBuf], bytes: &[Vec<u8>]) {
		// Сохранение запоминает размер и CRC32 записанных файлов: watcher
		// отбросит события о них по содержимому, а не по времени.
		self.app
			.state::<WatcherState>()
			.remember_written(paths, bytes);
	}
}

impl Drop for TauriSaveUi {
	fn drop(&mut self) {
		// `Arc<dyn SaveUi>` дропается после `update_archives` — и при ошибке
		// пересборки тоже, поэтому отпечатки снимаются на любом пути. Иначе
		// следующее внешнее изменение файла приняли бы за свою запись.
		if let Some(watcher) = self.app.try_state::<WatcherState>() {
			watcher.clear_written();
		}
	}
}

/// Сессия сохранения: владеет [`OperationGuard`].
///
/// Единственный вход сохранения: `begin` захватывает операцию, `adopt`
/// принимает уже занятую (`ImportEpf`), `run` выполняет сценарий. `run` не
/// потребляет сессию — охранник живёт до конца команды.
pub(crate) struct SaveSession {
	/// Охранник операции: держится ради `Drop`.
	#[allow(dead_code)]
	guard: OperationGuard,

	/// Вид операции для событий прогресса.
	kind: OperationKind,
}

impl SaveSession {
	/// Захватывает операцию; занята — `Conflict`.
	///
	/// Начало сохранения — единственное место захвата: `try_start` вызывается
	/// здесь, а не у каждого вызывающего, поэтому забыть охранник нельзя.
	pub(crate) fn begin(state: &AppState, kind: OperationKind) -> AppResult<Self> {
		let guard = state
			.operation()
			.try_start(kind)
			.ok_or_else(|| CommandError::conflict("другая операция уже выполняется"))?;

		Ok(Self { guard, kind })
	}

	/// Принимает уже занятую операцию другого вида (`ImportEpf`).
	pub(crate) fn adopt(guard: OperationGuard, kind: OperationKind) -> Self {
		Self { guard, kind }
	}

	/// Сохраняет документы и пересобирает их архивы.
	///
	/// Проверки архива, снимки журнала, запись документов, метка «изменён» и
	/// пересборка — здесь; вызывающий только передаёт список документов и порт
	/// событий. `force_rebuild` без правок и записей пересобирает каталог
	/// целиком, как прежний `save_all(force)`.
	pub(crate) async fn run(
		&self,
		ui: Arc<dyn SaveUi>,
		state: &AppState,
		request: SaveRequest,
	) -> AppResult<Vec<SaveResult>> {
		let SaveRequest {
			documents,
			force_rebuild,
		} = request;
		let kind = self.kind;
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
			if !force_rebuild {
				return Ok(Vec::new());
			}

			// Правок нет, но `force`: та же проверка архива и полная пересборка
			// каталога пустым списком изменений.
			ensure_initial_unchanged(state, &documents)?;
			ensure_archives_writable(state, &documents)?;
			update_archives(&ui, state, documents, Vec::new(), Vec::new(), kind).await?;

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

		// Сразу после записи: порт получает пути и байты документов — этап 2
		// отличит свою запись от внешней по содержимому, а не по времени.
		let written_paths: Vec<PathBuf> = saved
			.iter()
			.map(|document| PathBuf::from(&document.info.path))
			.collect();
		let written_bytes: Vec<Vec<u8>> = saved
			.iter()
			.map(|document| document.bytes.clone())
			.collect();

		ui.documents_written(&written_paths, &written_bytes);

		Phase::with("persist journal", || save_journal(state, &snapshots))?;
		Phase::with("persist edited", || mark_edited(state, &results))?;

		let pending_names: Vec<String> = pending
			.iter()
			.map(|entry| entry.archive_name.clone())
			.collect();

		update_archives(&ui, state, documents, saved, pending, kind).await?;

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
	let session = SaveSession::begin(&state, OperationKind::SaveDocuments)?;
	let saved = session
		.run(
			Arc::new(TauriSaveUi::new(app)),
			&state,
			SaveRequest {
				documents: vec![info],
				force_rebuild: false,
			},
		)
		.await?;

	saved
		.into_iter()
		.next()
		.ok_or_else(|| CommandError::conflict("документ не изменён: сохранять нечего"))
}

/// Сохраняет все изменённые документы и сразу обновляет их архивы.
///
/// `force` пересобирает архивы и без dirty-правок: так сброс сразу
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
	let session = SaveSession::begin(&state, OperationKind::SaveDocuments)?;
	// При force проверяются все открытые документы: архив пересобирается и без правок.
	let documents = if force {
		state.documents().list()
	} else {
		state.documents().dirty()
	};

	session
		.run(
			Arc::new(TauriSaveUi::new(app)),
			&state,
			SaveRequest {
				documents,
				force_rebuild: force,
			},
		)
		.await
}

/// Проверяет основной архив до записи файлов документов.
///
/// Модовые документы не блокируются сменой основного архива: у них свой `.pak`.
/// Видимость `pub(crate)` нужна пакетному импорту `.epf`: он проверяет отпечаток
/// **до** создания датированной копии, а не только внутри [`SaveSession::run`].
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
/// показал бы кнопку отмены, которой на этом этапе нет. События идут через порт
/// [`SaveUi`]: сценарий не знает `AppHandle`.
async fn update_archives(
	ui: &Arc<dyn SaveUi>,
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
	ui.progress(kind, 0, 0);

	let progress_ui = Arc::clone(ui);
	let archive = state.archive_arc();

	let updated = tauri::async_runtime::spawn_blocking(move || {
		let _guard = archive.guard();

		for target in targets {
			// Событие на каждую запись — это тысячи сообщений IPC: пропускаем
			// промежуточные, но последнее отправляем всегда.
			let mut throttle = ProgressThrottle::new();
			let mut progress = |current: usize, total: usize| {
				if per_record && throttle.should_emit(current, total) {
					progress_ui.progress(kind, current, total);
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

	ui.archive_state(updated);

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
	use std::sync::{Arc, Barrier, Mutex};

	use sxmle_app::action_baselines::Baselines;
	use sxmle_app::config::{Config, ConfigStore};
	use sxmle_app::game::{GameDirs, GameFiles};
	use sxmle_app::paths::{DataMode, Paths};

	use crate::error::ErrorCode;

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

	/// То, что `documents_written` передал: пути и байты.
	type Written = (Vec<PathBuf>, Vec<Vec<u8>>);

	/// Порт сохранения для тестов: запоминает события вместо webview.
	#[derive(Default)]
	struct RecordingUi {
		/// События прогресса: вид операции, обработано, всего.
		progress: Mutex<Vec<(OperationKind, usize, usize)>>,

		/// Состояния архива из `archive_state`.
		states: Mutex<Vec<ArchiveState>>,

		/// Пары «пути и байты» из `documents_written`.
		written: Mutex<Vec<Written>>,
	}

	impl SaveUi for RecordingUi {
		fn progress(&self, kind: OperationKind, current: usize, total: usize) {
			self.progress
				.lock()
				.expect("прогресс")
				.push((kind, current, total));
		}

		fn archive_state(&self, state: ArchiveState) {
			self.states.lock().expect("состояние").push(state);
		}

		fn documents_written(&self, paths: &[PathBuf], bytes: &[Vec<u8>]) {
			self.written
				.lock()
				.expect("записанные файлы")
				.push((paths.to_vec(), bytes.to_vec()));
		}
	}

	/// Пустой zip-архив: только EOCD, без записей.
	fn empty_zip() -> Vec<u8> {
		// Сигнатура EOCD, нулевые номера дисков, ноль записей, нулевые размер и
		// смещение central directory, пустой комментарий.
		let mut bytes = vec![0u8; 22];

		bytes[..4].copy_from_slice(&[0x50, 0x4b, 0x05, 0x06]);

		bytes
	}

	/// Конфигурация с выбранным архивом до создания состояния.
	fn write_config(dir: &Path, archive: &Path) {
		let config = Config {
			initial_path: Some(archive.to_string_lossy().into_owned()),
			..Config::default()
		};

		ConfigStore::new(dir.join("jsons/config.json"))
			.save(&config)
			.expect("конфигурация");
	}

	#[test]
	fn save_session_занимает_операцию() {
		let dir = temp_dir("save-session");
		let state = app_state(&dir);
		let session =
			SaveSession::begin(&state, OperationKind::SaveDocuments).expect("первый begin");
		let second = SaveSession::begin(&state, OperationKind::SaveDocuments);

		assert!(second.is_err(), "второй begin отклонён");
		assert_eq!(
			second.err().expect("ошибка").code,
			ErrorCode::Conflict,
			"второй begin получает Conflict"
		);

		drop(session);
		SaveSession::begin(&state, OperationKind::SaveDocuments).expect("после drop begin успешен");

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn save_session_adopt_не_берёт_второй_замок() {
		let dir = temp_dir("save-adopt");
		let state = app_state(&dir);
		let guard = state
			.operation()
			.try_start(OperationKind::ImportEpf)
			.expect("операция импорта занята");
		let session = SaveSession::adopt(guard, OperationKind::ImportEpf);

		assert_eq!(
			state.operation().kind(),
			Some(OperationKind::ImportEpf),
			"вид занятой операции сохранён"
		);
		assert_eq!(session.kind, OperationKind::ImportEpf);
		assert!(
			SaveSession::begin(&state, OperationKind::SaveDocuments).is_err(),
			"второй замок не берётся"
		);

		drop(session);
		assert_eq!(state.operation().kind(), None, "сессия отпустила операцию");
		SaveSession::begin(&state, OperationKind::SaveDocuments).expect("операция свободна");

		let _ = fs::remove_dir_all(&dir);
	}

	#[tokio::test]
	async fn save_ui_получает_пути_и_байты() {
		let dir = temp_dir("save-ui");
		let state = app_state(&dir);
		let info = open_truck(&state, &dir, ACTIONS);

		state
			.documents()
			.set_attr(&info.doc_id, 0, "/Truck", "TestAttribute", Some("1"))
			.expect("правка документа");
		let path = info.path.clone();
		let documents = state.documents().dirty();
		let session = SaveSession::begin(&state, OperationKind::SaveDocuments).expect("операция");
		let ui = Arc::new(RecordingUi::default());
		let saved = session
			.run(
				ui.clone(),
				&state,
				SaveRequest {
					documents,
					force_rebuild: false,
				},
			)
			.await
			.expect("сохранение");

		assert_eq!(saved.len(), 1);

		let written = ui.written.lock().expect("записанные файлы");

		assert_eq!(written.len(), 1);
		let (paths, bytes) = &written[0];

		assert_eq!(paths, &vec![PathBuf::from(&path)]);
		assert_eq!(bytes.len(), 1);
		assert!(!bytes[0].is_empty(), "байты документа переданы");
		assert_eq!(
			bytes[0],
			fs::read(&path).expect("файл на диске"),
			"переданы записанные байты"
		);
		assert!(
			ui.progress.lock().expect("прогресс").is_empty(),
			"архив не настроен: пересборки нет"
		);
		assert!(
			ui.states.lock().expect("состояние").is_empty(),
			"состояние архива не менялось"
		);
		assert_eq!(
			state.operation().kind(),
			Some(OperationKind::SaveDocuments),
			"run не потребляет сессию: охранник живёт дальше"
		);

		drop(session);
		assert_eq!(state.operation().kind(), None, "сессия отпустила операцию");

		let _ = fs::remove_dir_all(&dir);
	}

	#[tokio::test]
	async fn force_без_правок_пересобирает_архив() {
		let dir = temp_dir("save-force");
		let archive = dir.join("initial.pak");

		fs::write(&archive, empty_zip()).expect("пустой архив");
		// Полная пересборка собирает каталог целиком: одного файла достаточно.
		fs::create_dir_all(dir.join("mainTemp/classes")).expect("каталог mainTemp");
		fs::write(dir.join("mainTemp/classes/truck.xml"), ACTIONS).expect("файл каталога");
		write_config(&dir, &archive);

		let state = app_state(&dir);

		integrity::remember(&archive, &state.paths().archive_fingerprint()).expect("отпечаток");
		let info = open_truck(&state, &dir, ACTIONS);
		let session = SaveSession::begin(&state, OperationKind::SaveDocuments).expect("операция");
		let ui = Arc::new(RecordingUi::default());
		let saved = session
			.run(
				ui.clone(),
				&state,
				SaveRequest {
					documents: vec![info],
					force_rebuild: true,
				},
			)
			.await
			.expect("пересборка без правок");

		assert!(saved.is_empty(), "сохранять было нечего");
		assert!(
			!ui.progress.lock().expect("прогресс").is_empty(),
			"прогресс пересборки пришёл"
		);
		assert_eq!(
			ui.states.lock().expect("состояние").as_slice(),
			[ArchiveState::Ok],
			"архив пересобран"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn два_mcp_save_не_идут_одновременно() {
		let dir = temp_dir("save-mcp");
		let state = Arc::new(app_state(&dir));
		let barrier = Arc::new(Barrier::new(2));
		let mut handles = Vec::new();

		for _ in 0..2 {
			let state = Arc::clone(&state);
			let barrier = Arc::clone(&barrier);

			handles.push(std::thread::spawn(move || {
				let session = SaveSession::begin(&state, OperationKind::SaveDocuments);

				// Победитель держит сессию, пока второй вызов не сделает попытку.
				barrier.wait();

				session.map(|session| session.kind)
			}));
		}

		let results: Vec<_> = handles
			.into_iter()
			.map(|handle| handle.join().expect("поток"))
			.collect();
		let won: Vec<_> = results
			.iter()
			.filter_map(|result| result.as_ref().ok().copied())
			.collect();
		let failed = results.iter().filter(|result| result.is_err()).count();

		assert_eq!(
			won,
			vec![OperationKind::SaveDocuments],
			"операцию взял ровно один вызов"
		);
		assert_eq!(failed, 1, "второй вызов получил Conflict");
		SaveSession::begin(&state, OperationKind::SaveDocuments).expect("операция свободна");

		let _ = fs::remove_dir_all(&dir);
	}
}
