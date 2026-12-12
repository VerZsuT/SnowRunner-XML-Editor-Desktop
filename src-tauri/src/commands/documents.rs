//! Команды реестра документов: открытие, чтение сущностей, мутации и сохранение.
//!
//! Документ открывается один раз и живёт в памяти Rust до закрытия: команды
//! адресуются идентификатором docId, а мутации — ещё и ожидаемой версией
//! revision, поэтому устаревшая правка не будет применена молча.
//!
//! Действия траков (краны, прицепы, «Банан бандита» и их сброс) живут в
//! `commands/actions.rs`: у них своя пара снимков, а этот файл остаётся тонким
//! адаптером реестра. Сохранение — сценарий `sxmle_app::save::SaveSession`:
//! [`save_document`] и [`save_all_documents`] только занимают операцию и уводят
//! `run` в пул потоков через [`run_save`].

use std::path::Path;
use std::sync::Arc;

use sxmle_app::documents::{
	DefaultsReport, Document, DocumentInfo, DocumentKind, MutationResult, SaveResult,
};
use sxmle_app::save::{SaveReason, SaveRequest, SaveSession};
use sxmle_domain::game::entities::{
	Engine, Gearbox, SuspensionSet, Truck, TruckAddon, Wheel, Wheels, Winch,
};
use sxmle_domain::game::value::FieldValue;
use sxmle_domain::xml::Element;
use tauri::{AppHandle, State};

use crate::commands::game::files;
use crate::defaults::{self, DefaultValue};
use crate::error::{AppResult, CommandError};
use crate::save_progress::run_save;
use crate::state::AppState;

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

/// Устанавливает типизированное значение атрибута: единый формат записи.
///
/// В отличие от `set_attr` интерфейс передаёт не строку, а значение: число,
/// `bool`, список, позицию или `null` (удалить атрибут). Формат задан в
/// `sxmle_domain::game::value::format` — тот же, что у MCP-инструментов.
#[tauri::command]
#[specta::specta]
pub fn set_field(
	state: State<'_, AppState>,
	doc_id: String,
	revision: u32,
	selector: String,
	attribute: String,
	value: FieldValue,
) -> AppResult<MutationResult> {
	state.reject_if_ai()?;

	let mut documents = state.documents();

	Ok(documents.set_field(&doc_id, revision, &selector, &attribute, &value)?)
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

/// Сохраняет документ на диск и сразу обновляет его архив.
//
// Захват операции — в `SaveSession::begin`, сценарий — в `SaveSession::run`
// (в пуле потоков через `run_save`); адаптер только разбирает аргументы и
// переводит ошибки. Строка doc-комментария выше входит в `bindings.ts`, поэтому
// она оставлена прежней: контракт IPC не менялся.
#[tauri::command]
#[specta::specta]
pub async fn save_document(
	app: AppHandle,
	state: State<'_, AppState>,
	doc_id: String,
) -> AppResult<SaveResult> {
	state.reject_if_ai()?;

	let info = state.documents().get(&doc_id)?.info().clone();
	let session: Arc<SaveSession<AppState>> =
		Arc::new(SaveSession::<AppState>::begin(&state, SaveReason::Save)?);
	let outcome = run_save(
		&app,
		&state,
		session,
		SaveRequest {
			documents: vec![info],
			force_rebuild: false,
		},
	)
	.await?;

	outcome
		.saved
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
	let session: Arc<SaveSession<AppState>> =
		Arc::new(SaveSession::<AppState>::begin(&state, SaveReason::Save)?);
	// При force проверяются все открытые документы: архив пересобирается и без правок.
	let documents = if force {
		state.documents().list()
	} else {
		state.documents().dirty()
	};
	let outcome = run_save(
		&app,
		&state,
		session,
		SaveRequest {
			documents,
			force_rebuild: force,
		},
	)
	.await?;

	Ok(outcome.saved)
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
