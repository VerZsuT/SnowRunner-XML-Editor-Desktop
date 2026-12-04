//! Системные операции: открытие ссылок, файлов и проводника.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use thiserror::Error;

/// Задержка перед запуском файла после выхода процесса.
///
/// `ping -n 3` — примерно две секунды: за это время редактор успевает
/// завершиться, и деинсталлятор не видит работающий процесс.
const EXIT_DELAY: &str = "ping -n 3 127.0.0.1 >nul";

/// Ошибка системной операции.
#[derive(Debug, Error)]
pub enum SystemError {
	/// Ссылка использует неподдерживаемую схему.
	#[error("неподдерживаемый адрес: {0}")]
	InvalidUrl(String),

	/// Программа или файл не запущены.
	#[error("не удалось открыть {path}: {source}")]
	Spawn {
		/// Путь, который открывали.
		path: PathBuf,

		/// Ошибка запуска.
		#[source]
		source: io::Error,
	},
}

/// Открывает ссылку в браузере по умолчанию.
pub fn open_url(url: &str) -> Result<(), SystemError> {
	if !(url.starts_with("https://") || url.starts_with("http://")) {
		return Err(SystemError::InvalidUrl(url.to_owned()));
	}

	spawn("explorer.exe", &[url], Path::new(url))
}

/// Открывает файл или каталог программой по умолчанию.
pub fn open_path(path: &Path) -> Result<(), SystemError> {
	let value = path.to_string_lossy();

	spawn("explorer.exe", &[value.as_ref()], path)
}

/// Показывает файл в проводнике.
pub fn show_in_folder(path: &Path) -> Result<(), SystemError> {
	// Explorer понимает /select только с кавычками вокруг пути: иначе каталог
	// с пробелом (например, «SnowRunner XML Editor») откроется неверно.
	let argument = format!("/select,\"{}\"", path.display());

	spawn("explorer.exe", &[argument.as_str()], path)
}

/// Запускает исполняемый файл.
pub fn run_file(path: &Path) -> Result<(), SystemError> {
	Command::new(path)
		.spawn()
		.map(|_| ())
		.map_err(|source| SystemError::Spawn {
			path: path.to_path_buf(),
			source,
		})
}

/// Запускает файл после завершения текущего процесса.
///
/// На Windows используется отдельный `cmd.exe`, который ждёт несколько секунд
/// (процесс успевает выйти), затем запускает программу и закрывается. Так
/// деинсталлятор не видит работающий редактор и не блокируется им.
pub fn run_after_exit(path: &Path) -> Result<(), SystemError> {
	#[cfg(windows)]
	{
		use std::os::windows::process::CommandExt;

		// Флаги из `Win32::System::Threading`: `CREATE_NO_WINDOW` даёт консоль
		// без окна, `CREATE_BREAKAWAY_FROM_JOB` отвязывает процесс от job
		// редактора, поэтому он переживает выход. `DETACHED_PROCESS` добавлять
		// нельзя: вместе с ним Windows игнорирует `CREATE_NO_WINDOW`, и `ping`
		// создаёт себе новую консоль — видимое окно терминала.
		const CREATE_NO_WINDOW: u32 = 0x0800_0000;
		const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

		Command::new("cmd.exe")
			// Строка передаётся целиком: `cmd.exe` сам разбирает `/C` и кавычки,
			// а стандартное экранирование аргументов добавило бы лишние `\"`.
			.raw_arg(format!("/C {}", delayed_command(path)))
			.creation_flags(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB)
			.spawn()
			.map(|_| ())
			.map_err(|source| SystemError::Spawn {
				path: path.to_path_buf(),
				source,
			})
	}

	#[cfg(not(windows))]
	{
		// Вне Windows отложенного запуска нет: файл просто открывается.
		run_file(path)
	}
}

/// Командная строка отложенного запуска файла.
///
/// Путь заключается в кавычки: иначе `cmd.exe` разобьёт путь с пробелом на
/// несколько аргументов и запустит не то, что нужно.
fn delayed_command(path: &Path) -> String {
	format!("{EXIT_DELAY} & start \"\" \"{}\"", path.display())
}

/// Запускает программу с аргументами.
fn spawn(program: &str, arguments: &[&str], path: &Path) -> Result<(), SystemError> {
	Command::new(program)
		.args(arguments)
		.spawn()
		.map(|_| ())
		.map_err(|source| SystemError::Spawn {
			path: path.to_path_buf(),
			source,
		})
}

#[cfg(test)]
mod tests;
