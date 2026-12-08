//! Состояние приложения, доступное командам Tauri.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::commands::operations::OperationKind;
use crate::error::{AppResult, CommandError};
use crate::mcp::ai::AiState;
use sxmle_app::action_baselines::Baselines;
use sxmle_app::config::{Config, ConfigError, ConfigStore};
use sxmle_app::documents::Documents;
use sxmle_app::epf::{EpfFile, EpfMeta, meta as epf_meta};
use sxmle_app::lists::Library;
use sxmle_app::locks::{ArchiveService, TrackedGuard};
use sxmle_app::mods::Mods;
use sxmle_app::paths::{Paths, PathsContext};
use sxmle_app::save::{SaveGate, SaveReason};
use sxmle_app::search::NameIndex;
use sxmle_app::texts::GameTexts;
use sxmle_app::workspace::Workspace;
use tauri::{AppHandle, Manager};

/// Управление длительными операциями.
///
/// Одновременно идёт не более одной операции: команда занимает управление,
/// отпускает его через [OperationGuard], а отмена выставляет флаг, который
/// сценарий проверяет между файлами.
#[derive(Debug, Default, Clone)]
pub struct OperationControl {
	/// Общие данные контроля и выданных охранников.
	inner: Arc<OperationInner>,
}

/// Данные, общие для управления и охранника.
#[derive(Debug, Default)]
struct OperationInner {
	/// Вид идущей операции.
	running: Mutex<Option<OperationKind>>,

	/// Запрошена отмена.
	cancel: Arc<AtomicBool>,
}

/// Занятое управление: освобождается при Drop, в том числе при ошибке и панике.
pub struct OperationGuard {
	/// Общие данные управления.
	inner: Arc<OperationInner>,
}

impl OperationControl {
	/// Занимает управление; None — операция уже идёт.
	pub fn try_start(&self, kind: OperationKind) -> Option<OperationGuard> {
		let mut running = self
			.inner
			.running
			.lock()
			.unwrap_or_else(PoisonError::into_inner);

		if running.is_some() {
			return None;
		}

		self.inner.cancel.store(false, Ordering::SeqCst);
		*running = Some(kind);

		Some(OperationGuard {
			inner: Arc::clone(&self.inner),
		})
	}

	/// Вид идущей операции.
	pub fn kind(&self) -> Option<OperationKind> {
		*self
			.inner
			.running
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
	}

	/// Запрашивает отмену; None — операции нет или она не отменяемая.
	pub fn cancel(&self) -> Option<OperationKind> {
		let running = self
			.inner
			.running
			.lock()
			.unwrap_or_else(PoisonError::into_inner);
		let kind = (*running)?;

		if !kind.cancellable() {
			return None;
		}

		self.inner.cancel.store(true, Ordering::SeqCst);

		Some(kind)
	}

	/// Флаг для сценария: проверяется между файлами.
	pub fn flag(&self) -> Arc<AtomicBool> {
		Arc::clone(&self.inner.cancel)
	}
}

impl Drop for OperationGuard {
	fn drop(&mut self) {
		self.inner.cancel.store(false, Ordering::SeqCst);
		*self
			.inner
			.running
			.lock()
			.unwrap_or_else(PoisonError::into_inner) = None;
	}
}

impl std::fmt::Debug for OperationGuard {
	fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		formatter
			.debug_struct("OperationGuard")
			.field("running", &self.inner.running)
			.finish()
	}
}

/// Вид операции, под которым сценарий сохранения занимает управление.
///
/// Причина сохранения — понятие `sxmle-app`, а вид операции — Tauri-слоя и
/// контракта событий, поэтому перевод живёт в адаптере.
fn operation_kind(reason: SaveReason) -> OperationKind {
	match reason {
		SaveReason::Save | SaveReason::ExitAi => OperationKind::SaveDocuments,
		SaveReason::ImportEpf => OperationKind::ImportEpf,
	}
}

/// Захват операции для сценария сохранения (`sxmle-app`).
///
/// `SaveSession::begin` вызывает `try_start`, поэтому сохранить документы мимо
/// занятия операции нельзя. Захват — тот же `OperationControl`, что у остальных
/// длительных операций: второй вход получает `None` и превращается в
/// `SaveError::Busy`.
impl SaveGate for AppState {
	type Guard = OperationGuard;

	fn try_start(&self, reason: SaveReason) -> Option<OperationGuard> {
		self.operation().try_start(operation_kind(reason))
	}
}

/// Предельное число файлов в кэше разбора `.epf`.
const EPF_CACHE_FILES: usize = 16;

/// Предельный суммарный размер файлов в кэше разбора `.epf`.
const EPF_CACHE_BYTES: u64 = 128 * 1024 * 1024;

/// Разобранный файл `.epf`, ожидающий пакетного импорта.
#[derive(Debug)]
struct CachedEpf {
	/// Путь файла.
	path: PathBuf,

	/// Метаданные на момент чтения: по ним проверяется актуальность.
	meta: EpfMeta,

	/// Разобранный файл.
	file: EpfFile,
}

/// Кэш разбора `.epf` между `scan_epf` и `import_epf_many`.
///
/// Список импорта читает и разбирает выбранные файлы, а импорт забирает их
/// отсюда, если файл не изменился с момента сканирования. Ошибки чтения не
/// кэшируются, после импорта кэш очищается; новые `scan_epf` начинают заново.
#[derive(Debug, Default)]
pub struct EpfScanCache {
	/// Файлы в порядке добавления: старые вытесняются первыми.
	items: Mutex<Vec<CachedEpf>>,
}

impl EpfScanCache {
	/// Сколько файлов в кэше.
	pub fn len(&self) -> usize {
		self.items
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.len()
	}

	/// Кэш пуст.
	pub fn is_empty(&self) -> bool {
		self.len() == 0
	}

	/// Запоминает разобранный файл вместе с метаданными до чтения.
	pub fn remember(&self, path: &Path, meta: EpfMeta, file: &EpfFile) {
		let mut items = self.items.lock().unwrap_or_else(PoisonError::into_inner);

		items.retain(|item| item.path != path);
		items.push(CachedEpf {
			path: path.to_path_buf(),
			meta,
			file: file.clone(),
		});

		while items.len() > EPF_CACHE_FILES {
			items.remove(0);
		}

		// Ограничение по памяти: крупный файл не должен вытеснять всё остальное.
		while items.len() > 1
			&& items.iter().map(|item| item.meta.len).sum::<u64>() > EPF_CACHE_BYTES
		{
			items.remove(0);
		}
	}

	/// Забирает файл, если он не изменился с момента сканирования.
	///
	/// Запись удаляется в любом случае: повторный импорт прочитает файл заново.
	pub fn take(&self, path: &Path) -> Option<EpfFile> {
		let current = epf_meta(path)?;
		let mut items = self.items.lock().unwrap_or_else(PoisonError::into_inner);
		let index = items.iter().position(|item| item.path == path)?;
		let item = items.remove(index);

		(item.meta == current).then_some(item.file)
	}

	/// Очищает кэш.
	pub fn clear(&self) {
		self.items
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.clear();
	}
}

/// Служебные сервисы приложения: операция, архив и режим AI.
///
/// Не данные, а механизмы исполнения: `OperationControl` не даёт запустить две
/// длительные операции, `ArchiveService` сериализует тяжёлые операции с
/// архивами, `AiState` хранит право записи и сессии MCP.
pub struct Services {
	/// Управление длительными операциями.
	operation: OperationControl,

	/// Замок архивных операций.
	archive: Arc<ArchiveService>,

	/// Состояние режима AI и MCP.
	ai: AiState,
}

/// Кэши, перестраиваемые после смены файлов игры.
///
/// Это не данные программы, а производные снимки: их можно сбросить и
/// построить заново, тогда как `Workspace` хранит сведения пользователя.
#[derive(Debug, Default)]
pub struct Caches {
	/// Игровые переводы по языку.
	texts: GameTextsCache,

	/// Индекс имён файлов игры.
	names: NameIndexCache,

	/// Разобранные `.epf` между сканированием и пакетным импортом.
	epf: EpfScanCache,
}

/// Состояние приложения.
///
/// Делится на три части: [`Workspace`] (данные: пути, конфигурация, документы,
/// списки и снимки действий), [`Services`] (операция, архив, AI) и [`Caches`].
/// Публичные геттеры делегируют владельцу, поэтому прежние команды не знают о
/// разделении. `Workspace` и `ArchiveService` лежат в `Arc`: их клонируют в
/// `spawn_blocking`-замыкания, которым нужен `'static`.
pub struct AppState {
	/// Данные программы.
	workspace: Arc<Workspace>,

	/// Служебные сервисы.
	services: Services,

	/// Кэши производных данных.
	caches: Caches,
}

/// Кэш игровых переводов по языку.
///
/// Загрузка читает `strings_<язык>.str` игры и моды; кэш сбрасывается после
/// распаковки, перечитывания, восстановления архива и синхронизации модов.
#[derive(Debug, Default)]
pub struct GameTextsCache {
	texts: Mutex<HashMap<String, Arc<GameTexts>>>,
}

impl GameTextsCache {
	/// Переводы языка; ключ — `EN`/`RU`/`DE`/`CH`.
	pub fn get(&self, strings: &Path, mods: &Path, lang: &str) -> Arc<GameTexts> {
		let key = lang.to_ascii_uppercase();
		let mut cache = self.texts.lock().unwrap_or_else(PoisonError::into_inner);

		if let Some(texts) = cache.get(&key) {
			return Arc::clone(texts);
		}

		let texts = Arc::new(GameTexts::load(strings, mods, &key));

		cache.insert(key, Arc::clone(&texts));

		texts
	}

	/// Сбрасывает кэш: файлы строк могли измениться.
	pub fn clear(&self) {
		self.texts
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.clear();
	}
}

/// Кэш индекса имён файлов игры (план 14, §4.18).
///
/// Индекс строится сценарием `sxmle_app::search` при первом поиске и живёт до
/// распаковки, перечитывания, восстановления архива и `sync_mods`.
#[derive(Debug, Default)]
pub struct NameIndexCache {
	index: Mutex<Option<Arc<NameIndex>>>,
}

impl NameIndexCache {
	/// Текущий индекс, если он построен.
	pub fn get(&self) -> Option<Arc<NameIndex>> {
		self.index
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.clone()
	}

	/// Берёт индекс из кэша или строит его один раз.
	pub fn get_or_build(&self, build: impl FnOnce() -> NameIndex) -> Arc<NameIndex> {
		let mut slot = self.index.lock().unwrap_or_else(PoisonError::into_inner);

		if let Some(index) = slot.as_ref() {
			return Arc::clone(index);
		}

		let index = Arc::new(build());
		*slot = Some(Arc::clone(&index));

		index
	}

	/// Заменяет индекс (например, после сохранения одного документа).
	pub fn set(&self, index: NameIndex) -> Arc<NameIndex> {
		let mut slot = self.index.lock().unwrap_or_else(PoisonError::into_inner);
		let index = Arc::new(index);

		*slot = Some(Arc::clone(&index));

		index
	}

	/// Сбрасывает индекс.
	pub fn clear(&self) {
		*self.index.lock().unwrap_or_else(PoisonError::into_inner) = None;
	}
}

impl AppState {
	/// Создаёт состояние по путям и читает конфигурацию.
	pub fn new(paths: Paths) -> Self {
		let config = load_config(&paths);

		Self {
			workspace: Arc::new(Workspace::new(paths, config)),
			services: Services {
				operation: OperationControl::default(),
				archive: Arc::new(ArchiveService::new()),
				ai: AiState::new(),
			},
			caches: Caches::default(),
		}
	}

	/// Данные программы: пути, конфигурация, документы и пользовательские списки.
	pub fn workspace(&self) -> &Workspace {
		&self.workspace
	}

	/// Те же данные для `spawn_blocking`-замыканий: `Arc` живёт в `'static`.
	pub fn workspace_arc(&self) -> Arc<Workspace> {
		Arc::clone(&self.workspace)
	}

	/// Замок архивных операций.
	pub fn archive(&self) -> &ArchiveService {
		&self.services.archive
	}

	/// Замок архивных операций для `spawn_blocking`-замыканий.
	pub fn archive_arc(&self) -> Arc<ArchiveService> {
		Arc::clone(&self.services.archive)
	}

	/// Пути программы.
	pub fn paths(&self) -> &Paths {
		self.workspace.paths()
	}

	/// Текущая конфигурация.
	pub fn config(&self) -> Config {
		self.workspace.config()
	}

	/// Сохраняет конфигурацию: версия и тип сборки остаются от текущей.
	pub fn save_config(&self, next: Config) -> Result<Config, ConfigError> {
		self.workspace.save_config(next)
	}

	/// Избранное и изменённые файлы.
	pub fn library(&self) -> TrackedGuard<'_, Library> {
		self.workspace.library()
	}

	/// Установленные модификации.
	pub fn mods(&self) -> TrackedGuard<'_, Mods> {
		self.workspace.mods()
	}

	/// Реестр открытых документов.
	pub fn documents(&self) -> TrackedGuard<'_, Documents> {
		self.workspace.documents()
	}

	/// Снимки действий траков.
	pub fn baselines(&self) -> TrackedGuard<'_, Baselines> {
		self.workspace.baselines()
	}

	/// Снимки действий для замены набора (сброс программы).
	pub fn baselines_mut(&self) -> TrackedGuard<'_, Baselines> {
		self.workspace.baselines_mut()
	}

	/// Очищает снимки действий: и память, и файл.
	///
	/// Нужно после распаковки, перечитывания и восстановления архива, а также
	/// после импорта 1.4.0: снимки относятся к прежней версии файлов игры.
	pub fn clear_baselines(&self) -> AppResult<()> {
		self.workspace.clear_baselines().map_err(CommandError::io)?;

		Ok(())
	}

	/// Управление длительными операциями.
	pub fn operation(&self) -> &OperationControl {
		&self.services.operation
	}

	/// Кэш разобранных `.epf` между сканированием и пакетным импортом.
	pub fn epf_cache(&self) -> &EpfScanCache {
		&self.caches.epf
	}

	/// Состояние режима AI и MCP.
	pub fn ai(&self) -> &AiState {
		&self.services.ai
	}

	/// Игровые переводы языка: `EN`/`RU`/`DE`/`CH` (или `en`/`ru`/…).
	pub fn game_texts(&self, lang: &str) -> Arc<GameTexts> {
		let paths = self.workspace.paths();

		self.caches
			.texts
			.get(&paths.strings(), &paths.mods_temp(), lang)
	}

	/// Кэш индекса имён файлов игры.
	pub fn names(&self) -> &NameIndexCache {
		&self.caches.names
	}

	/// Сбрасывает кэши переводов и индекса имён после смены файлов игры.
	pub fn invalidate_game_caches(&self) {
		self.caches.texts.clear();
		self.caches.names.clear();
	}

	/// Отклоняет мутирующую команду интерфейса в активном режиме AI.
	///
	/// Оверлей — только UX; настоящая блокировка живёт в Rust. Читающие команды
	/// (списки, статус, документы на чтение) гвард не получают.
	pub fn reject_if_ai(&self) -> AppResult<()> {
		if self.ai().is_active() {
			return Err(CommandError::ai_mode_active(
				"режим AI активен: интерфейс заблокирован, выключите режим в меню AI",
			));
		}

		Ok(())
	}

	/// Возвращает программу к первоначальному состоянию.
	///
	/// Удаляет распакованные данные игры, бэкапы, избранное, правки и моды,
	/// затем записывает стандартную конфигурацию — как при первом запуске.
	pub fn reset(&self) -> AppResult<()> {
		self.workspace.reset(tauri::is_dev())?;
		self.caches.epf.clear();
		self.invalidate_game_caches();

		Ok(())
	}

	/// Запускает фоновую задачу автовыхода по бездействию (план 14, §8.8).
	///
	/// Раз в минуту проверяет `last_call`; после 30 минут без вызовов режим
	/// снимается тем же сценарием, что `ai_exit(saveDirty=false)`.
	pub fn spawn_idle_watch(app: AppHandle) {
		tauri::async_runtime::spawn(async move {
			loop {
				tokio::time::sleep(std::time::Duration::from_secs(60)).await;

				// Во время длительной операции автовыход ждёт: документы и архив
				// заняты, а `exit_mode` сам её не прервёт.
				let due = {
					let state = app.state::<AppState>();

					state.ai().is_active()
						&& state.ai().should_auto_exit()
						&& state.operation().kind().is_none()
				};

				if !due {
					continue;
				}

				// Тот же сценарий, что у команды: правки агента отбрасываются,
				// разрешения снимаются, реестр документов очищается, архив
				// перечитывается и интерфейс получает событие.
				let state = app.state::<AppState>();

				match crate::commands::ai::exit_mode(&app, &state, false).await {
					Ok(report) => eprintln!(
						"режим AI выключен по бездействию: отменено документов — {}",
						report.discarded
					),
					Err(error) => {
						eprintln!("не удалось выключить режим AI по бездействию: {error}")
					}
				}
			}
		});
	}
}

/// Читает конфигурацию из каталога данных.
fn load_config(paths: &Paths) -> Config {
	ConfigStore::new(paths.json("config"))
		.load(Config::new(env!("CARGO_PKG_VERSION"), tauri::is_dev()))
}

/// Строит контекст путей по окружению Tauri.
pub fn paths_context(app: &AppHandle) -> AppResult<PathsContext> {
	Ok(PathsContext {
		resource_dir: app.path().resource_dir()?,
		exe_path: std::env::current_exe()?,
		roaming_dir: app.path().data_dir()?,
		is_dev: tauri::is_dev(),
	})
}

/// Строит пути программы по окружению Tauri.
pub fn resolve_paths(app: &AppHandle) -> AppResult<Paths> {
	let context = paths_context(app)?;

	Ok(Paths::resolve(&context, |path| path.is_file()))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn второй_старт_отклоняется() {
		let control = OperationControl::default();
		let _guard = control
			.try_start(OperationKind::Unpack)
			.expect("первый старт");

		assert!(control.try_start(OperationKind::Refresh).is_none());
		assert_eq!(control.kind(), Some(OperationKind::Unpack));
	}

	#[test]
	fn drop_освобождает_управление() {
		let control = OperationControl::default();

		{
			let _guard = control.try_start(OperationKind::Unpack).expect("старт");
		}

		assert_eq!(control.kind(), None);
		assert!(control.try_start(OperationKind::Refresh).is_some());
	}

	#[test]
	fn отмена_недоступна_для_неотменяемых() {
		for kind in [
			OperationKind::UpdateArchive,
			OperationKind::SaveDocuments,
			OperationKind::Restore,
			OperationKind::ScanEpf,
		] {
			let control = OperationControl::default();
			let _guard = control.try_start(kind).expect("старт");

			assert!(control.cancel().is_none(), "{kind:?} не отменяется");
			assert!(!control.flag().load(Ordering::SeqCst));
		}
	}

	#[test]
	fn отмена_ставит_флаг_и_возвращает_вид() {
		for kind in [
			OperationKind::Unpack,
			OperationKind::Refresh,
			OperationKind::SyncMods,
			OperationKind::Recovery,
			OperationKind::LegacyImport,
			OperationKind::ImportEpf,
			OperationKind::ExportEpf,
		] {
			let control = OperationControl::default();
			let _guard = control.try_start(kind).expect("старт");

			assert_eq!(control.cancel(), Some(kind));
			assert!(control.flag().load(Ordering::SeqCst));
		}
	}

	#[test]
	fn флаг_сбрасывается_при_старте_и_освобождении() {
		let control = OperationControl::default();
		let flag = control.flag();
		let guard = control.try_start(OperationKind::Unpack).expect("старт");

		assert_eq!(control.cancel(), Some(OperationKind::Unpack));
		assert!(flag.load(Ordering::SeqCst));

		drop(guard);
		assert!(!flag.load(Ordering::SeqCst), "освобождение сбрасывает флаг");

		let _second = control
			.try_start(OperationKind::SyncMods)
			.expect("второй старт");

		assert!(!flag.load(Ordering::SeqCst));
	}

	/// Временный файл `.epf` для тестов кэша.
	fn epf_file(content: &[u8]) -> PathBuf {
		use std::sync::atomic::AtomicU64;

		static COUNTER: AtomicU64 = AtomicU64::new(0);
		let id = COUNTER.fetch_add(1, Ordering::Relaxed);
		let path =
			std::env::temp_dir().join(format!("sxmle-epf-cache-{}-{id}.epf", std::process::id()));

		std::fs::write(&path, content).expect("файл .epf");

		path
	}

	/// Разобранный файл `.epf`.
	fn parsed() -> EpfFile {
		EpfFile {
			version: "4.0".to_owned(),
			vehicles: Vec::new(),
		}
	}

	#[test]
	fn кэш_отдаёт_разобранный_файл_пока_он_не_изменён() {
		let path = epf_file(b"{}");
		let cache = EpfScanCache::default();
		let meta = epf_meta(&path).expect("метаданные");
		let file = parsed();

		cache.remember(&path, meta, &file);

		assert_eq!(cache.len(), 1);
		assert_eq!(cache.take(&path), Some(file));
		assert!(cache.is_empty(), "запись забрана");

		let _ = std::fs::remove_file(&path);
	}

	#[test]
	fn кэш_не_отдаёт_изменённый_файл() {
		let path = epf_file(b"{}");
		let cache = EpfScanCache::default();
		let meta = epf_meta(&path).expect("метаданные");

		cache.remember(&path, meta, &parsed());
		std::fs::write(&path, b"{\"version\":\"4.0\",\"vehicles\":[]}").expect("правка файла");

		assert_eq!(cache.take(&path), None, "метаданные не совпали");
		assert!(cache.is_empty(), "устаревшая запись удалена");

		let _ = std::fs::remove_file(&path);
	}

	#[test]
	fn кэш_очищается_и_не_хранит_ошибки() {
		let path = epf_file(b"{}");
		let cache = EpfScanCache::default();
		let meta = epf_meta(&path).expect("метаданные");

		cache.remember(&path, meta, &parsed());
		cache.clear();

		assert!(cache.is_empty());

		let missing = std::env::temp_dir().join("sxmle-epf-cache-missing.epf");

		assert!(
			epf_meta(&missing).is_none(),
			"файла нет — кэшировать нечего"
		);
		assert!(cache.take(&missing).is_none());

		let _ = std::fs::remove_file(&path);
	}
}
