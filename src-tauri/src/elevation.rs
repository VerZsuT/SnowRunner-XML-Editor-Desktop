//! Запуск программы от имени администратора.
//!
//! `initial.pak` лежит в каталоге игры, и запись в него может требовать прав
//! администратора. GUI поднимает их при запуске всегда, когда это не выключено
//! настройкой `runAsAdmin` (по умолчанию включена): и в обычном режиме, и при
//! включённом MCP-сервере. Отказ UAC не закрывает программу — она работает без
//! прав, а ошибка доступа появляется при сохранении.
//!
//! Права обязаны совпадать у редактора и клиента ИИ: канал MCP создаётся с
//! уровнем целостности поднятого процесса, и клиент без прав к нему не
//! подключится. Поэтому мост `--mcp` не поднимает права (это разорвало бы
//! stdio) и подсказывает запустить клиент от администратора, если канал не
//! открылся.
//!
//! Манифест остаётся `asInvoker`: мост MCP запускается агентом без UAC.

use sxmle_app::config::{Config, ConfigStore};

/// Аргумент ожидания прежнего процесса: `--elevated-from <pid>`.
const WAIT_PARENT_ARG: &str = "--elevated-from";

/// `tauri.conf.json` этой сборки: из него берётся идентификатор приложения.
const TAURI_CONFIG: &str = include_str!("../tauri.conf.json");

/// Заголовок сообщения о уже запущенной программе.
const RUNNING_TITLE: &str = "SnowRunner XML Editor";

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

/// Поднимает ли программа права при следующем запуске.
///
/// Нужно мосту MCP: клиент без прав не подключится к поднятому редактору, и
/// лучше сказать об этом до запроса UAC и запуска окна.
pub fn auto_elevates() -> bool {
	should_elevate(&load_config())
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
		wait_for_parent(pid);

		return;
	}

	// `tauri dev` не должен спрашивать UAC при каждом перезапуске.
	if cfg!(debug_assertions) || is_elevated() {
		return;
	}

	let config = load_config();

	if !should_elevate(&config) {
		return;
	}

	// Работающий экземпляр поднятая копия не заменит: плагин одного экземпляра
	// находит первое окно и закрывает второй процесс. Поэтому UAC ради этого
	// не просим, а сообщаем, что программа уже открыта.
	#[cfg(windows)]
	if already_running(&config) {
		std::process::exit(0);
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
/// Режим MCP больше не отключает подъём: права у редактора и клиента ИИ
/// должны совпадать, поэтому клиент запускается от администратора так же, как
/// редактор. Отключить запрос UAC можно только настройкой `runAsAdmin`.
fn should_elevate(config: &Config) -> bool {
	config.run_as_admin
}

/// Конфигурация из каталога данных — без Tauri-контекста.
fn load_config() -> Config {
	ConfigStore::new(sxmle_app::paths::paths_from_env().json("config")).load(Config::default())
}

/// Идентификатор приложения: имена окон плагина одного экземпляра.
fn app_identifier() -> Option<String> {
	let config: serde_json::Value = serde_json::from_str(TAURI_CONFIG).ok()?;

	config.get("identifier")?.as_str().map(str::to_owned)
}

/// Ждёт выхода прежнего процесса: на других платформах ждать нечего.
#[cfg(windows)]
fn wait_for_parent(pid: u32) {
	platform::wait_for_process(pid);
}

/// Ждёт выхода прежнего процесса: на других платформах ждать нечего.
#[cfg(not(windows))]
fn wait_for_parent(_pid: u32) {}

/// Программа уже запущена: сообщение вместо запроса прав.
#[cfg(windows)]
fn already_running(config: &Config) -> bool {
	let Some(identifier) = app_identifier() else {
		return false;
	};

	if !platform::instance_running(&identifier) {
		return false;
	}

	platform::warn_already_running(already_running_text(&config.lang), RUNNING_TITLE);

	true
}

/// Текст сообщения о запущенной программе на языке интерфейса.
///
/// Сообщение показывается до инициализации Tauri, поэтому строки живут здесь, а
/// не в локализациях интерфейса. Неизвестный язык получает английский.
fn already_running_text(lang: &str) -> &'static str {
	match lang {
		"RU" => "Программа уже запущена. Переключитесь на открытое окно.",
		"DE" => "Das Programm läuft bereits. Wechseln Sie zum geöffneten Fenster.",
		"CH" => "程序已在运行。请切换到已打开的窗口。",
		_ => "The program is already running. Switch to the open window.",
	}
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
	fn автоподъём_зависит_только_от_настройки() {
		assert!(
			should_elevate(&Config::default()),
			"по умолчанию права нужны"
		);

		assert!(!should_elevate(&Config {
			run_as_admin: false,
			..Config::default()
		}));

		assert!(
			should_elevate(&Config {
				ai_mcp: true,
				..Config::default()
			}),
			"MCP-сервер не отменяет подъём прав: клиент запускается так же"
		);
	}

	#[test]
	fn идентификатор_берётся_из_конфигурации_tauri() {
		assert_eq!(
			app_identifier().as_deref(),
			Some("com.verzsut.snowrunner-xml-editor"),
			"имена окон плагина одного экземпляра строятся из идентификатора"
		);
	}

	#[test]
	fn сообщение_о_запущенной_программе_на_всех_языках() {
		for lang in ["RU", "EN", "DE", "CH"] {
			assert!(
				!already_running_text(lang).is_empty(),
				"нет текста для языка {lang}"
			);
		}

		assert_eq!(
			already_running_text("XX"),
			already_running_text("EN"),
			"неизвестный язык получает английский"
		);
	}
}
