//! Команды игровых переводов.

use sxmle_app::texts::GameTexts;
use tauri::State;

use crate::state::AppState;

/// Игровые переводы языка интерфейса: строки игры и распакованных модов.
///
/// Загрузка читает файлы строк, поэтому команда исполняется в пуле потоков
/// Tauri (`#[tauri::command(async)]`), а не в главном. Результат кэшируется в
/// `AppState`: повторный вызов того же языка файлы не перечитывает, а при
/// росте `GameRevision` (распаковка, перечитывание, восстановление архива,
/// синхронизация модов, правка строк) кэш перестраивается.
#[tauri::command(async)]
#[specta::specta]
pub fn game_texts(state: State<'_, AppState>, lang: String) -> GameTexts {
	(*state.game_texts(&lang)).clone()
}

#[cfg(test)]
mod tests {
	use std::fs;
	use std::path::{Path, PathBuf};
	use std::sync::{Arc, Barrier};
	use std::thread;

	use sxmle_app::paths::{DataMode, Paths};

	use super::*;

	/// Уникальный каталог теста.
	fn temp_dir(prefix: &str) -> PathBuf {
		let dir = std::env::temp_dir().join(format!("sxmle-texts-{prefix}-{}", std::process::id()));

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

	/// Строки игры `KEY "Значение"` в UTF-16LE, как файлы игры.
	fn write_strings(dir: &Path, lang: &str, key: &str, value: &str) {
		let strings = dir.join("mainTemp/[strings]");
		let text = format!("{key} \"{value}\"\r\n");
		let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();

		fs::create_dir_all(&strings).expect("каталог строк");
		fs::write(strings.join(format!("strings_{lang}.str")), bytes).expect("файл строк");
	}

	#[test]
	fn game_texts_параллельно_грузит_язык_один_раз() {
		let dir = temp_dir("parallel");
		let state = app_state(&dir);

		write_strings(&dir, "english", "KEY", "Значение");

		let barrier = Barrier::new(2);

		// Оба потока ждут друг друга и входят в кэш одновременно: второй
		// обязан получить тот же `Arc`, а не загрузить язык заново.
		let (first, second) = thread::scope(|scope| {
			let handles: Vec<_> = (0..2)
				.map(|_| {
					scope.spawn(|| {
						barrier.wait();

						state.game_texts("EN")
					})
				})
				.collect();

			let mut texts = handles
				.into_iter()
				.map(|handle| handle.join().expect("поток загрузки"));
			let first = texts.next().expect("первый поток");

			(first, texts.next().expect("второй поток"))
		});

		assert!(
			Arc::ptr_eq(&first, &second),
			"язык загружен один раз: оба вызова вернули один Arc"
		);
		assert_eq!(first.get("KEY", None), Some("Значение"));

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn game_texts_отдаёт_кэш_и_после_сброса_читает_заново() {
		let dir = temp_dir("invalidate");
		let state = app_state(&dir);

		write_strings(&dir, "english", "KEY", "Первое");

		let first = state.game_texts("EN");

		assert_eq!(first.get("KEY", None), Some("Первое"));

		state.bump_game_revision();
		write_strings(&dir, "english", "KEY", "Второе");

		let second = state.game_texts("EN");

		assert!(!Arc::ptr_eq(&first, &second), "кэш сброшен");
		assert_eq!(second.get("KEY", None), Some("Второе"));

		let _ = fs::remove_dir_all(&dir);
	}
}
