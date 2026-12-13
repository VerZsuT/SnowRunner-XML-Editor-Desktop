//! Команды действий траков: краны, прицепы и «Банан бандита», их сброс.
//!
//! Вынесены из `documents.rs`, чтобы файл реестра документов оставался тонким
//! адаптером, а не хранилищем всех команд документа. Перед первой правкой
//! действия команда запоминает базовое состояние (`action-baselines.json`), а
//! сброс берёт исходные сокеты из выгрузки игры — так возврат возможен даже
//! после перезапуска программы.

use sxmle_app::actions::{Crane, Trailer};
use sxmle_app::documents::{ActionResetReport, MutationResult};
use tauri::State;

use crate::defaults;
use crate::error::{AppResult, CommandError};
use crate::state::AppState;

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

/// Возвращает краны, прицепы и «Банан бандита» к состоянию до первой правки.
#[tauri::command]
#[specta::specta]
pub fn reset_actions(state: State<'_, AppState>, doc_id: String) -> AppResult<ActionResetReport> {
	state.reject_if_ai()?;

	reset_actions_for(&state, &doc_id)
}

#[cfg(test)]
mod tests {
	use std::fs;
	use std::path::{Path, PathBuf};

	use sxmle_app::action_baselines::Baselines;
	use sxmle_app::documents::{DocumentInfo, DocumentKind};
	use sxmle_app::game::{GameDirs, GameFiles};
	use sxmle_app::paths::{DataMode, Paths};

	use super::*;

	/// Трак с краном RU и обычным прицепом.
	const ACTIONS: &str = "<Truck><GameData><AddonSockets>\
<Socket Names=\"MinicraneRU\"/>\
<Socket Names=\"Trailer\"/>\
</AddonSockets></GameData></Truck>";

	/// Уникальный каталог теста.
	fn temp_dir(prefix: &str) -> PathBuf {
		let dir =
			std::env::temp_dir().join(format!("sxmle-actions-{prefix}-{}", std::process::id()));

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
				mods_json: dir.join("jsons/mods.json"),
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
