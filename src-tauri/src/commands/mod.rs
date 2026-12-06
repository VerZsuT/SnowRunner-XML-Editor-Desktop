//! Команды Tauri: единственный вход webview в Rust-ядро.

use std::sync::{Mutex, MutexGuard, PoisonError};

use tauri::Wry;
use tauri_specta::{Commands, collect_commands};

pub mod ai;
pub mod app;
pub mod archive;
pub mod config;
pub mod documents;
pub mod epf;
pub mod game;
pub mod legacy;
pub mod library;
pub mod mods;
pub mod operations;
pub mod paths;
pub mod recovery;
pub mod system;
pub mod texts;
pub mod update;

/// Один писатель для тяжёлых операций с архивами и распакованными каталогами.
///
/// Команды запускаются в `spawn_blocking` независимо друг от друга; без этого
/// замка сохранение документа и обновление архива из меню могли бы
/// одновременно писать один `.pak` или временный файл.
static ARCHIVE_LOCK: Mutex<()> = Mutex::new(());

/// Захватывает замок архивных операций.
pub fn archive_guard() -> MutexGuard<'static, ()> {
	ARCHIVE_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Все команды приложения.
pub fn collect() -> Commands<Wry> {
	collect_commands![
		ai::ai_status,
		ai::ai_enter,
		ai::ai_exit,
		ai::ai_setup,
		ai::ai_deny,
		ai::ai_revoke,
		ai::ai_approve,
		app::restart_app,
		app::quit_app,
		app::reset_to_defaults,
		app::uninstall_app,
		paths::paths,
		paths::switch_data_mode,
		paths::game_data_ready,
		config::config,
		config::save_config,
		archive::find_initial,
		archive::archive_status,
		archive::refresh_archive,
		archive::unpack_initial,
		archive::update_archive,
		archive::backup_archive,
		archive::backups_list,
		archive::restore_backup,
		operations::cancel_operation,
		recovery::recovery_candidates,
		recovery::recovery_plan,
		recovery::recover_previous,
		recovery::discard_previous,
		legacy::legacy_scan,
		legacy::legacy_probe,
		legacy::legacy_import,
		library::list_favorites,
		library::toggle_favorite,
		library::list_edited,
		library::unmark_edited,
		mods::list_mods,
		mods::find_mods,
		mods::add_mod,
		mods::remove_mod,
		mods::sync_mods,
		mods::mod_preview,
		game::list_trucks,
		game::list_trailers,
		game::list_addons,
		texts::game_texts,
		documents::open_document,
		documents::open_addon_document,
		documents::document_info,
		documents::list_documents,
		documents::dirty_documents,
		documents::close_document,
		documents::document_truck,
		documents::document_engines,
		documents::document_gearboxes,
		documents::document_suspensions,
		documents::document_winches,
		documents::document_wheels,
		documents::document_wheel,
		documents::document_addon,
		documents::set_attr,
		documents::set_text,
		documents::add_element,
		documents::remove_element,
		documents::move_element,
		documents::set_crane,
		documents::set_trailer,
		documents::set_bandit_crane,
		documents::reset_actions,
		documents::save_document,
		documents::save_all_documents,
		documents::reset_document,
		documents::document_defaults,
		documents::reset_document_defaults,
		epf::scan_epf,
		epf::export_epf,
		epf::import_epf,
		epf::import_epf_many,
		epf::export_epf_many,
		system::open_url,
		system::open_path,
		system::open_folder,
		crate::watcher::watch_documents,
		update::check_update,
		update::download_update,
		update::run_installer
	]
}
