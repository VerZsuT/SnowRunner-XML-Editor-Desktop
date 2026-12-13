#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
	// Мост MCP: MCP-клиент запускает этот же exe по stdio (план 14, §4.2).
	if std::env::args().any(|arg| arg == "--mcp") {
		std::process::exit(sxmle::mcp::bridge::run());
	}

	// Запуск от администратора — до Tauri: при отказе UAC программа работает
	// без прав, а не закрывается.
	sxmle::elevation::prepare();

	sxmle::run(tauri::generate_context!())
}
