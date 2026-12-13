//! Запуск программы от имени администратора.
//!
//! `initial.pak` лежит в каталоге игры, и запись в него может требовать прав
//! администратора. При запуске GUI программа просит UAC, если это включено в
//! настройках (по умолчанию включено), и продолжает работу без прав, если
//! пользователь отказался. При включённом MCP-сервере автоподъём пропускается:
//! редактор и клиент ИИ должны работать с одинаковыми правами.
//!
//! Манифест остаётся `asInvoker`: мост MCP (`--mcp`) запускается агентом без
//! UAC, и диалог прав разорвал бы его stdio.

use sxmle_app::config::{Config, ConfigStore};

/// Аргумент ожидания прежнего процесса: `--elevated-from <pid>`.
const WAIT_PARENT_ARG: &str = "--elevated-from";

#[cfg(windows)]
mod platform;

/// Запущен ли редактор с правами администратора.
pub fn is_elevated() -> bool {
	#[cfg(windows)]
	{
		platform::is_elevated()
	}

	#[cfg(not(windows))]
	{
		false
	}
}

/// Просит UAC и запускает копию программы.
///
/// `true` — копия стартовала, текущему процессу пора выйти; `false` —
/// пользователь отклонил UAC, копия уже с правами или запуск не удался.
pub fn relaunch_elevated() -> bool {
	#[cfg(windows)]
	{
		platform::relaunch_elevated()
	}

	#[cfg(not(windows))]
	{
		false
	}
}

/// Готовит запуск GUI: поднимает права или ждёт выхода прежнего экземпляра.
///
/// Вызывается из `main` до инициализации Tauri. Отказ от UAC не закрывает
/// программу: она работает без прав, а ошибка доступа к архиву показывается
/// при сохранении. Ожидание нужно перезапуску из настроек: без него новый
/// экземпляр увидел бы старый и закрылся как второй.
pub fn prepare() {
	let args: Vec<String> = std::env::args().collect();

	if let Some(pid) = elevated_from(&args) {
		#[cfg(windows)]
		platform::wait_for_process(pid);

		return;
	}

	// `tauri dev` не должен спрашивать UAC при каждом перезапуске.
	if cfg!(debug_assertions) || is_elevated() {
		return;
	}

	let config =
		ConfigStore::new(sxmle_app::paths::paths_from_env().json("config")).load(Config::default());

	if !should_elevate(&config) {
		return;
	}

	if relaunch_elevated() {
		std::process::exit(0);
	}
}

/// Идентификатор прежнего процесса из аргументов командной строки.
fn elevated_from(args: &[String]) -> Option<u32> {
	let index = args.iter().position(|arg| arg == WAIT_PARENT_ARG)?;

	args.get(index + 1)?.parse().ok()
}

/// Нужен ли автоподъём прав по настройкам.
///
/// Режим MCP требует одинаковых прав у редактора и клиента ИИ: редактор,
/// поднятый через UAC, не пустил бы клиент без прав к каналу. Поэтому при
/// включённом MCP автоподъём отключается — права можно дать вручную, запустив
/// и редактор, и клиент от администратора.
fn should_elevate(config: &Config) -> bool {
	config.run_as_admin && !config.ai_mcp
}

#[cfg(test)]
mod tests {
	use super::*;

	/// Аргументы процесса.
	fn args(rest: &[&str]) -> Vec<String> {
		std::iter::once("SnowRunnerXMLEditor.exe".to_owned())
			.chain(rest.iter().map(|arg| (*arg).to_owned()))
			.collect()
	}

	#[test]
	fn pid_родителя_читается_из_аргументов() {
		assert_eq!(
			elevated_from(&args(&["--elevated-from", "42"])),
			Some(42),
			"перезапуск ждёт прежний процесс"
		);
	}

	#[test]
	fn без_аргумента_ожидания_нет() {
		assert_eq!(elevated_from(&args(&[])), None);
		assert_eq!(elevated_from(&args(&["--mcp"])), None);
	}

	#[test]
	fn битый_pid_игнорируется() {
		assert_eq!(elevated_from(&args(&["--elevated-from"])), None);
		assert_eq!(elevated_from(&args(&["--elevated-from", "abc"])), None);
	}

	#[test]
	fn автоподъём_учитывает_настройки() {
		assert!(
			should_elevate(&Config::default()),
			"по умолчанию права нужны"
		);

		assert!(!should_elevate(&Config {
			run_as_admin: false,
			..Config::default()
		}));

		assert!(
			!should_elevate(&Config {
				ai_mcp: true,
				..Config::default()
			}),
			"режим MCP требует одинаковых прав у редактора и клиента"
		);
	}
}
