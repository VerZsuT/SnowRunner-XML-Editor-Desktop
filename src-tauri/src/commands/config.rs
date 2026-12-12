//! Команды конфигурации программы.

use crate::error::AppResult;
use crate::state::AppState;
use sxmle_app::config::Config;
use tauri::State;

/// Текущая конфигурация программы.
#[tauri::command]
#[specta::specta]
pub fn config(state: State<'_, AppState>) -> AppResult<Config> {
	Ok(state.config())
}

/// Сохраняет конфигурацию и возвращает её после проверки.
#[tauri::command]
#[specta::specta]
pub fn save_config(state: State<'_, AppState>, config: Config) -> AppResult<Config> {
	state.reject_if_ai()?;

	let before = state.config();
	let saved = state.save_config(config)?;

	// Смена `initialPath` или `useMods` меняет источники индекса имён и архива,
	// поэтому увеличивает ревизию файлов игры: кэши перестроятся сами.
	if before.initial_path != saved.initial_path || before.use_mods != saved.use_mods {
		state.bump_game_revision();
	}

	Ok(saved)
}
