//! Системные операции: открытие ссылок, файлов и проводника.

use std::fs;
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

	/// Путь не существует: открывать нечего.
	#[error("путь не найден: {0}")]
	NotFound(PathBuf),

	/// Каталог данных не создан.
	#[error("не удалось создать каталог {path}: {source}")]
	Create {
		/// Путь, который создавали.
		path: PathBuf,

		/// Ошибка файловой системы.
		#[source]
		source: io::Error,
	},

	/// Программа или файл не запущены.
	#[error("не удалось открыть {path}: {source}")]
	Spawn {
		/// Путь, который открывали.
		path: PathBuf,

		/// Ошибка запуска.
		#[source]
		source: io::Error,
	},

	/// Оболочка Windows не открыла путь.
	#[error("не удалось открыть {path}: {reason}")]
	Shell {
		/// Путь, который открывали.
		path: PathBuf,

		/// Причина отказа оболочки.
		reason: &'static str,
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
///
/// Файл открывает приложение, назначенное в системе, каталог — проводник.
/// Путь передаётся оболочке Windows (`ShellExecuteW`): `explorer.exe` с путём
/// в аргументах принимает часть пути после прямого слэша за свой ключ
/// и вместо файла показывает «Документы».
pub fn open_path(path: &Path) -> Result<(), SystemError> {
	if !path.exists() {
		return Err(SystemError::NotFound(path.to_path_buf()));
	}

	shell_open(path)
}

/// Открывает каталог в проводнике, создавая его при необходимости.
///
/// В первоначальной настройке каталогов `mainTemp` и `backups` ещё нет:
/// без создания проводник вместо них открыл бы «Документы».
pub fn open_folder(path: &Path) -> Result<(), SystemError> {
	create_folder(path)?;

	open_path(path)
}

/// Создаёт каталог вместе с родительскими.
fn create_folder(path: &Path) -> Result<(), SystemError> {
	fs::create_dir_all(path).map_err(|source| SystemError::Create {
		path: path.to_path_buf(),
		source,
	})
}

/// Показывает файл в проводнике.
pub fn show_in_folder(path: &Path) -> Result<(), SystemError> {
	// Explorer понимает /select только с кавычками вокруг пути: иначе каталог
	// с пробелом (например, «SnowRunner XML Editor») откроется неверно.
	let argument = format!("/select,\"{}\"", path.display());

	spawn("explorer.exe", &[argument.as_str()], path)
}

/// Открывает путь оболочкой Windows программой по умолчанию.
#[cfg(windows)]
fn shell_open(path: &Path) -> Result<(), SystemError> {
	use std::os::windows::ffi::OsStrExt;
	use std::ptr;
	use windows_sys::Win32::UI::Shell::ShellExecuteW;
	use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

	let path = windows_path(path);
	let file: Vec<u16> = path
		.as_os_str()
		.encode_wide()
		.chain(std::iter::once(0))
		.collect();
	let operation: Vec<u16> = "open\0".encode_utf16().collect();
	// SAFETY: строки завершены нулём и живут до вызова; окна у программы нет,
	// поэтому родительское окно не передаётся.
	let result = unsafe {
		ShellExecuteW(
			ptr::null_mut(),
			operation.as_ptr(),
			file.as_ptr(),
			ptr::null(),
			ptr::null(),
			SW_SHOWNORMAL,
		)
	};
	let code = result as isize;

	if code <= 32 {
		return Err(SystemError::Shell {
			path,
			reason: shell_reason(code),
		});
	}

	Ok(())
}

/// Открывает путь программой по умолчанию на остальных системах.
#[cfg(not(windows))]
fn shell_open(path: &Path) -> Result<(), SystemError> {
	let value = path.to_string_lossy();

	spawn("xdg-open", &[value.as_ref()], path)
}

/// Путь с разделителями Windows.
///
/// Пути документов собираются из имён записей zip (`[media]/classes`,
/// `trucks/trailers`) и потому содержат прямые слэши: файловая система их
/// принимает, оболочка — нет.
#[cfg(windows)]
fn windows_path(path: &Path) -> PathBuf {
	PathBuf::from(path.to_string_lossy().replace('/', "\\"))
}

/// Понятная причина отказа оболочки Windows по коду `ShellExecuteW`.
#[cfg(windows)]
fn shell_reason(code: isize) -> &'static str {
	match code {
		0 | 8 => "не хватает памяти",
		2 => "файл не найден",
		3 => "путь не найден",
		5 => "доступ запрещён",
		31 => "для этого типа файлов нет программы по умолчанию",
		_ => "оболочка Windows отказала в запуске",
	}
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
