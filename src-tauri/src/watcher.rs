//! Наблюдение за файлами открытых документов.
//!
//! Внешний редактор может изменить файл, пока окно открыто: watcher сообщает
//! webview пути изменённых файлов, а интерфейс перечитывает модели.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;

use crate::error::{AppResult, CommandError};

/// Изменённые файлы открытых документов.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct DocumentsChanged {
	/// Пути изменённых файлов.
	pub paths: Vec<String>,
}

/// Отпечаток своего записанного файла: размер и CRC32 содержимого.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteStamp {
	/// Длина файла в байтах.
	pub len: u64,

	/// CRC32 содержимого файла.
	pub crc32: u32,
}

/// Ключ пути для сравнения своих записей.
///
/// Windows не различает регистр и слэши, а watcher и сохранение могут отдать
/// один и тот же файл по-разному, поэтому ключ — как `pathKey` в интерфейсе:
/// обратные слэши заменяются прямыми, строка приводится к нижнему регистру.
fn path_key(path: &Path) -> PathBuf {
	PathBuf::from(path.to_string_lossy().replace('\\', "/").to_lowercase())
}

/// Проверяет, что событие относится к своей записи, и снимает отпечаток.
///
/// Сравниваются размер и CRC32 файла на диске: время изменения не участвует,
/// поэтому медленная запись и долгая пересборка архива ложных событий не дают.
///
/// Отпечаток снимается в любом случае: он описывает одну запись. Если файл
/// совпал, событие своё и подавляется; если не совпал или не читается — на
/// диске уже другое содержимое, события по нему внешние, а хранить несовпавший
/// отпечаток незачем: он лишь заставлял бы читать и хэшировать файл на каждое
/// следующее событие. Второе событие той же записи после снятия отпечатка
/// дойдёт до интерфейса, но документ к этому моменту уже чистый — перечитывание
/// безвредно.
fn take_own_write(writes: &Mutex<HashMap<PathBuf, WriteStamp>>, path: &Path) -> bool {
	let stamp = writes
		.lock()
		.unwrap_or_else(|error| error.into_inner())
		.remove(&path_key(path));

	let Some(stamp) = stamp else {
		return false;
	};

	let Ok(bytes) = std::fs::read(path) else {
		return false;
	};

	stamp.len == bytes.len() as u64 && stamp.crc32 == crc32fast::hash(&bytes)
}

/// Один watcher на окно: набор наблюдаемых файлов заменяется при открытии редактора.
#[derive(Default)]
pub struct WatcherState {
	inner: Mutex<Option<RecommendedWatcher>>,
	watched: Arc<Mutex<HashSet<PathBuf>>>,
	pending: Arc<Mutex<HashSet<PathBuf>>>,
	scheduled: Arc<AtomicBool>,
	/// Отпечатки своих записей: watcher отбрасывает события о них по содержимому.
	writes: Arc<Mutex<HashMap<PathBuf, WriteStamp>>>,
}

impl WatcherState {
	/// Запоминает записанные документы: размер и CRC32 считаются из переданных
	/// байтов, без чтения диска.
	pub fn remember_written(&self, paths: &[PathBuf], bytes: &[Vec<u8>]) {
		let mut writes = self
			.writes
			.lock()
			.unwrap_or_else(|error| error.into_inner());

		for (path, bytes) in paths.iter().zip(bytes) {
			writes.insert(
				path_key(path),
				WriteStamp {
					len: bytes.len() as u64,
					crc32: crc32fast::hash(bytes),
				},
			);
		}
	}

	/// Снимает все отпечатки: пересборка архива закончилась (или сорвалась),
	/// своих записей больше не ждём.
	pub fn clear_written(&self) {
		self.writes
			.lock()
			.unwrap_or_else(|error| error.into_inner())
			.clear();
	}

	/// Выключает наблюдение: пустой набор путей освобождает watcher.
	///
	/// Нужно на входе в режим AI и во время операций, которые сами пишут файлы
	/// документов: иначе интерфейс получил бы события о собственных записях.
	pub fn stop(&self) -> Result<(), notify::Error> {
		self.watch(Vec::new(), |_| {})
	}

	/// Наблюдает за файлами; пустой список выключает watcher.
	///
	/// `on_change` вызывается из потока watcher после debounce, когда события
	/// утихли: один вызов на пачку изменений.
	pub fn watch(
		&self,
		paths: Vec<PathBuf>,
		on_change: impl Fn(Vec<String>) + Send + Sync + 'static,
	) -> Result<(), notify::Error> {
		*self.inner.lock().unwrap_or_else(|error| error.into_inner()) = None;
		self.pending
			.lock()
			.unwrap_or_else(|error| error.into_inner())
			.clear();
		self.scheduled.store(false, Ordering::SeqCst);

		{
			let mut watched = self
				.watched
				.lock()
				.unwrap_or_else(|error| error.into_inner());

			watched.clear();
			watched.extend(paths.iter().cloned());
		}

		if paths.is_empty() {
			return Ok(());
		}

		let watched = Arc::clone(&self.watched);
		let writes = Arc::clone(&self.writes);
		let pending = Arc::clone(&self.pending);
		let scheduled = Arc::clone(&self.scheduled);
		let on_change: Arc<dyn Fn(Vec<String>) + Send + Sync> = Arc::new(on_change);
		let mut watcher =
			notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
				let Ok(event) = result else {
					return;
				};

				if !matches!(
					event.kind,
					EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
				) {
					return;
				}

				let changed = {
					let watched = watched.lock().unwrap_or_else(|error| error.into_inner());

					event
						.paths
						.into_iter()
						.filter(|path| watched.contains(path))
						.collect::<Vec<_>>()
				};

				// Свои записи отбрасываются по содержимому: файл читается и
				// хэшируется только для путей из `writes`, то есть документов,
				// записанных сохранением; чужие события не читают диск вовсе.
				let changed = changed
					.into_iter()
					.filter(|path| !take_own_write(&writes, path))
					.collect::<Vec<_>>();

				if changed.is_empty() {
					return;
				}

				pending
					.lock()
					.unwrap_or_else(|error| error.into_inner())
					.extend(changed);

				if scheduled.swap(true, Ordering::SeqCst) {
					return;
				}

				let pending = Arc::clone(&pending);
				let scheduled = Arc::clone(&scheduled);
				let on_change = Arc::clone(&on_change);

				thread::spawn(move || {
					thread::sleep(Duration::from_millis(150));

					// Снимаем флаг до чтения набора: событие между drain и сбросом
					// флага иначе осталось бы в pending без нового пробуждения.
					scheduled.store(false, Ordering::SeqCst);

					let paths = {
						let mut pending = pending.lock().unwrap_or_else(|error| error.into_inner());

						pending.drain().collect::<Vec<_>>()
					};

					if paths.is_empty() {
						return;
					}

					on_change(
						paths
							.into_iter()
							.map(|path| path.to_string_lossy().into_owned())
							.collect(),
					);
				});
			})?;

		let folders = paths
			.iter()
			.filter_map(|path| path.parent().map(PathBuf::from))
			.collect::<BTreeSet<_>>();

		for folder in folders {
			watcher.watch(&folder, RecursiveMode::NonRecursive)?;
		}

		*self.inner.lock().unwrap_or_else(|error| error.into_inner()) = Some(watcher);

		Ok(())
	}
}

/// Наблюдает за файлами открытых документов.
#[tauri::command]
#[specta::specta]
pub fn watch_documents(
	app: AppHandle,
	watcher: State<'_, WatcherState>,
	paths: Vec<String>,
) -> AppResult<()> {
	watcher
		.watch(
			paths.into_iter().map(PathBuf::from).collect(),
			move |paths| {
				let _ = DocumentsChanged { paths }.emit(&app);
			},
		)
		.map_err(CommandError::internal)
}

#[cfg(test)]
mod tests;
