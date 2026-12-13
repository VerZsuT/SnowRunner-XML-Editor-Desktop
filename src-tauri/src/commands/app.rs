//! Команды жизненного цикла приложения.

use std::path::{Path, PathBuf};

use crate::error::{AppResult, CommandError};
use crate::state::{AppState, OperationControl};
use tauri::{AppHandle, Manager, State};

/// Перезапускает программу: нужно после смены режима хранения данных.
#[tauri::command]
#[specta::specta]
pub fn restart_app(app: AppHandle) -> AppResult<()> {
	app.restart();
}

/// Закрывает программу.
#[tauri::command]
#[specta::specta]
pub fn quit_app(app: AppHandle) -> AppResult<()> {
	app.exit(0);

	Ok(())
}

/// Запущен ли редактор с правами администратора.
#[tauri::command]
#[specta::specta]
pub fn is_elevated() -> AppResult<bool> {
	Ok(crate::elevation::is_elevated())
}

/// Запускает копию редактора с правами администратора.
///
/// `true` — копия стартовала, текущему окну пора закрыться: копия ждёт
/// выхода процесса, чтобы не стать вторым экземпляром. `false` — пользователь
/// отклонил UAC или программа уже запущена с правами.
///
/// Во время длительной операции перезапуск отклоняется: копия стартует
/// отдельным процессом, а прежний должен выйти, не оставив недописанный архив.
#[tauri::command]
#[specta::specta]
pub fn relaunch_as_admin(state: State<'_, AppState>) -> AppResult<bool> {
	ensure_operation_idle(state.operation())?;

	if crate::elevation::is_elevated() {
		return Ok(false);
	}

	Ok(crate::elevation::relaunch_elevated())
}

/// Сбрасывает программу к первоначальному состоянию и перезапускает её.
#[tauri::command]
#[specta::specta]
pub fn reset_to_defaults(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
	state.reject_if_ai()?;

	// Не удаляем каталоги, пока фоновая команда пишет архив.
	let _guard = state.archive().guard();

	state.reset()?;
	app.restart();
}

/// Проверяет, что длительная операция не идёт.
///
/// Деинсталлятор удаляет файлы программы: если под ним работает пересборка
/// архива, удаление провалится или повредит данные.
fn ensure_operation_idle(operation: &OperationControl) -> AppResult<()> {
	if operation.kind().is_some() {
		return Err(CommandError::conflict("дождитесь окончания операции"));
	}

	Ok(())
}

/// Путь деинсталлятора рядом с программой.
///
/// Портативная сборка `uninstall.exe` не содержит: для неё команда возвращает
/// `notFound`.
fn uninstaller_path(exe: &Path) -> AppResult<PathBuf> {
	let folder = exe
		.parent()
		.ok_or_else(|| CommandError::internal("не найден каталог программы"))?;
	let uninstaller = folder.join("uninstall.exe");

	if !uninstaller.is_file() {
		return Err(CommandError::not_found(format!(
			"деинсталлятор не найден: {}",
			uninstaller.display()
		)));
	}

	Ok(uninstaller)
}

/// Запускает деинсталлятор программы и закрывает её.
///
/// Деинсталлятор стартует отложенно, отдельным процессом: окно скрывается,
/// редактор выходит, и только после этого начинается удаление. Иначе NSIS
/// видит работающий процесс и не может удалить занятые файлы.
#[tauri::command]
#[specta::specta]
pub fn uninstall_app(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
	state.reject_if_ai()?;

	ensure_operation_idle(state.operation())?;

	let exe = std::env::current_exe().map_err(CommandError::io)?;
	let uninstaller = uninstaller_path(&exe)?;

	if let Some(window) = app.get_webview_window("general") {
		let _ = window.hide();
	}

	sxmle_app::system::run_after_exit(&uninstaller)?;

	// Выход гарантирован, даже если цикл событий Tauri занят.
	std::process::exit(0)
}

#[cfg(test)]
mod tests {
	use crate::commands::operations::OperationKind;
	use crate::error::ErrorCode;

	use super::*;

	#[test]
	fn без_деинсталлятора_ошибка_not_found() {
		let exe = std::env::temp_dir()
			.join("sxmle-uninstall-missing")
			.join("SnowRunnerXMLEditor.exe");
		let error = uninstaller_path(&exe).unwrap_err();

		assert_eq!(error.code, ErrorCode::NotFound);
	}

	#[test]
	fn идущая_операция_запрещает_удаление() {
		let operation = OperationControl::default();

		assert!(ensure_operation_idle(&operation).is_ok());

		let _guard = operation
			.try_start(OperationKind::Unpack)
			.expect("операция занята");
		let error = ensure_operation_idle(&operation).unwrap_err();

		assert_eq!(error.code, ErrorCode::Conflict);
	}
}
