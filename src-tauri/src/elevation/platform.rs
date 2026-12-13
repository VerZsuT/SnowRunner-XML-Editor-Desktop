//! Windows: проверка прав, UAC и ожидание прежнего процесса.

use std::ffi::{OsStr, c_void};
use std::mem;
use std::os::windows::ffi::OsStrExt;
use std::ptr;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{
	GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::Threading::{
	GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
	FindWindowW, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND, MessageBoxW, SW_SHOWNORMAL,
};

/// Сколько ждать выхода родителя перед запуском после подъёма прав.
const PARENT_WAIT_MS: u32 = 10_000;

/// Значение `ShellExecuteW`, начиная с которого запуск считается успешным.
const SHELL_SUCCESS: isize = 32;

/// Запущен ли процесс с повышенными правами.
///
/// `TokenElevation` отражает именно повышение токена, а не членство в группе
/// администраторов: при включённом UAC обычный запуск администратора даёт
/// `false` и требует повторного запуска через `runas`.
pub fn is_elevated() -> bool {
	unsafe {
		let mut token: HANDLE = ptr::null_mut();

		if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
			return false;
		}

		let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
		let mut returned = 0_u32;
		let ok = GetTokenInformation(
			token,
			TokenElevation,
			&mut elevation as *mut _ as *mut c_void,
			mem::size_of::<TOKEN_ELEVATION>() as u32,
			&mut returned,
		);

		let _ = CloseHandle(token);

		ok != 0 && elevation.TokenIsElevated != 0
	}
}

/// Просит UAC и запускает копию программы с `--elevated-from <pid>`.
///
/// Отказ от UAC — не ошибка: возвращается `false`, и программа продолжает
/// работу без прав.
pub fn relaunch_elevated() -> bool {
	let Ok(exe) = std::env::current_exe() else {
		return false;
	};
	let parameters = format!("--elevated-from {}", std::process::id());
	let verb = wide(OsStr::new("runas"));
	let file = wide(exe.as_os_str());
	let parameters = wide(OsStr::new(&parameters));
	let result = unsafe {
		ShellExecuteW(
			ptr::null_mut(),
			verb.as_ptr(),
			file.as_ptr(),
			parameters.as_ptr(),
			ptr::null(),
			SW_SHOWNORMAL,
		)
	};

	// Ошибка ShellExecuteW или отказ от UAC — запуск не состоялся.
	(result as isize) > SHELL_SUCCESS
}

/// Ждёт выхода процесса `pid`.
///
/// Новый экземпляр стартует только после выхода прежнего: иначе плагин
/// единственного экземпляра принял бы его за второй и закрыл.
pub fn wait_for_process(pid: u32) {
	unsafe {
		let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);

		// Процесс уже завершился — ждать нечего.
		if handle.is_null() {
			return;
		}

		let _ = WaitForSingleObject(handle, PARENT_WAIT_MS);
		let _ = CloseHandle(handle);
	}
}

/// Работает ли уже экземпляр программы: окно плагина одного экземпляра.
///
/// Имена задаёт `tauri-plugin-single-instance` (2.5, windows.rs): класс окна
/// `<идентификатор>-sic`, имя `<идентификатор>-siw`. Окно только находится:
/// активировать его из процесса без прав нельзя (UIPI не пропускает сообщения
/// и `SetForegroundWindow` через уровни целостности).
pub fn instance_running(identifier: &str) -> bool {
	let class = wide(OsStr::new(&format!("{identifier}-sic")));
	let name = wide(OsStr::new(&format!("{identifier}-siw")));

	unsafe { !FindWindowW(class.as_ptr(), name.as_ptr()).is_null() }
}

/// Сообщает, что программа уже запущена.
pub fn warn_already_running(text: &str, title: &str) {
	let text = wide(OsStr::new(text));
	let title = wide(OsStr::new(title));

	unsafe {
		MessageBoxW(
			ptr::null_mut(),
			text.as_ptr(),
			title.as_ptr(),
			MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND,
		);
	}
}

/// Строка UTF-16 с завершающим нулём.
fn wide(value: &OsStr) -> Vec<u16> {
	value.encode_wide().chain(std::iter::once(0)).collect()
}
