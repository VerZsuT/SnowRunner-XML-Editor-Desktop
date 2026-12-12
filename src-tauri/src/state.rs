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
use sxmle_app::workspace::{GameRevision, Workspace};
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

/// Кэши, перестраиваемые по ревизии файлов игры.
///
/// Это не данные программы, а производные снимки: у каждого снимка записана
/// [`GameRevision`], при которой он построен, поэтому смену файлов игры не нужно
/// размечать списком вызовов очистки — кэш заметит новую ревизию сам.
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

/// Снимок переводов одной ревизии: загруженные языки.
#[derive(Debug, Default)]
struct TextsSnapshot {
	/// Ревизия файлов игры, на которой загружены переводы.
	revision: GameRevision,

	/// Переводы по ключу `EN`/`RU`/`DE`/`CH`.
	texts: HashMap<String, Arc<GameTexts>>,
}

/// Кэш игровых переводов по языку.
///
/// Снимок привязан к ревизии файлов игры: ревизия изменилась — старый снимок
/// выбрасывается целиком, и язык загружается заново. Загрузка читает
/// `strings_<язык>.str` игры и моды; `clear` нужен только при сбросе программы,
/// когда ревизия меняется без обращения к кэшу.
#[derive(Debug, Default)]
pub struct GameTextsCache {
	/// Снимок переводов, если он уже загружен.
	inner: Mutex<Option<TextsSnapshot>>,
}

impl GameTextsCache {
	/// Переводы языка на ревизии `revision`.
	pub fn get(
		&self,
		revision: GameRevision,
		strings: &Path,
		mods: &Path,
		lang: &str,
	) -> Arc<GameTexts> {
		let key = lang.to_ascii_uppercase();
		let mut cache = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
		let snapshot = cache.get_or_insert_with(TextsSnapshot::default);

		if snapshot.revision != revision {
			*snapshot = TextsSnapshot {
				revision,
				..TextsSnapshot::default()
			};
		}

		if let Some(texts) = snapshot.texts.get(&key) {
			return Arc::clone(texts);
		}

		let texts = Arc::new(GameTexts::load(strings, mods, &key));

		snapshot.texts.insert(key, Arc::clone(&texts));

		texts
	}

	/// Сбрасывает кэш: файлы строк могли измениться.
	///
	/// Вызывается только из сброса программы: остальные смены файлов игры
	/// увеличивают [`GameRevision`], и снимок устаревает сам.
	pub fn clear(&self) {
		*self.inner.lock().unwrap_or_else(PoisonError::into_inner) = None;
	}
}

/// Кэш индекса имён файлов игры (план 14, §4.18).
///
/// Индекс строится сценарием `sxmle_app::search` при первом поиске и хранит
/// ревизию постройки: после распаковки, перечитывания, восстановления архива,
/// `sync_mods` и правки шаблонов/строк ревизия растёт, и индекс перестраивается.
#[derive(Debug, Default)]
pub struct NameIndexCache {
	/// Ревизия снимка и сам индекс.
	index: Mutex<Option<(GameRevision, Arc<NameIndex>)>>,
}

impl NameIndexCache {
	/// Индекс, если он построен на этой ревизии.
	pub fn get(&self, revision: GameRevision) -> Option<Arc<NameIndex>> {
		self.index
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.as_ref()
			.filter(|(built, _)| *built == revision)
			.map(|(_, index)| Arc::clone(index))
	}

	/// Берёт индекс с ревизии `revision` или строит его один раз.
	pub fn get_or_build(
		&self,
		revision: GameRevision,
		build: impl FnOnce() -> NameIndex,
	) -> Arc<NameIndex> {
		let mut slot = self.index.lock().unwrap_or_else(PoisonError::into_inner);

		if let Some((built, index)) = slot.as_ref()
			&& *built == revision
		{
			return Arc::clone(index);
		}

		let index = Arc::new(build());
		*slot = Some((revision, Arc::clone(&index)));

		index
	}

	/// Заменяет индекс снимком, построенным на ревизии `revision`.
	pub fn set(&self, revision: GameRevision, index: NameIndex) -> Arc<NameIndex> {
		let mut slot = self.index.lock().unwrap_or_else(PoisonError::into_inner);
		let index = Arc::new(index);

		*slot = Some((revision, Arc::clone(&index)));

		index
	}

	/// Сбрасывает индекс.
	///
	/// Вызывается только из сброса программы: остальные смены файлов игры
	/// увеличивают [`GameRevision`], и снимок устаревает сам.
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

	/// Текущая ревизия файлов игры и модов.
	pub fn game_revision(&self) -> GameRevision {
		self.workspace.game_revision()
	}

	/// Объявляет файлы игры или модов изменившимися: кэши перестроятся сами.
	pub fn bump_game_revision(&self) -> GameRevision {
		self.workspace.bump_game_revision()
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
	///
	/// Снимок привязан к текущей ревизии файлов игры: после её роста язык
	/// загружается заново, без отдельного вызова очистки.
	pub fn game_texts(&self, lang: &str) -> Arc<GameTexts> {
		let paths = self.workspace.paths();

		self.caches.texts.get(
			self.game_revision(),
			&paths.strings(),
			&paths.mods_temp(),
			lang,
		)
	}

	/// Кэш индекса имён файлов игры.
	///
	/// Вызывающие передают ревизию (`state.game_revision()`): снимок другой
	/// ревизии не отдаётся, и индекс перестраивается.
	pub fn names(&self) -> &NameIndexCache {
		&self.caches.names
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
	/// `Workspace::reset` увеличивает ревизию; кэши переводов и индекса имён
	/// очищаются здесь явно — это единственное место, где `clear` кэшей игровых
	/// данных остаётся.
	pub fn reset(&self) -> AppResult<()> {
		self.workspace.reset(tauri::is_dev())?;
		self.caches.epf.clear();
		self.caches.texts.clear();
		self.caches.names.clear();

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
	use std::fs;
	use std::sync::atomic::AtomicUsize;

	use sxmle_app::paths::{DataMode, Paths};

	use super::*;

	/// Уникальный каталог теста.
	fn temp_dir(prefix: &str) -> PathBuf {
		let dir = std::env::temp_dir().join(format!("sxmle-state-{prefix}-{}", std::process::id()));

		let _ = fs::remove_dir_all(&dir);
		fs::create_dir_all(&dir).expect("каталог теста");

		dir
	}

	/// Состояние приложения во временном каталоге.
	fn app_state(prefix: &str) -> (AppState, PathBuf) {
		let dir = temp_dir(prefix);
		let state = AppState::new(Paths {
			root: dir.clone(),
			data_root: dir.clone(),
			mode: DataMode::Installed,
		});

		(state, dir)
	}

	/// Строки игры в UTF-16LE, как `strings_<язык>.str`.
	fn write_strings(dir: &Path, key: &str, value: &str) {
		let strings = dir.join("mainTemp/[strings]");
		let text = format!("{key} \"{value}\"\r\n");
		let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();

		fs::create_dir_all(&strings).expect("каталог строк");
		fs::write(strings.join("strings_english.str"), bytes).expect("файл строк");
	}

	#[test]
	fn кэш_имён_перестраивается_по_ревизии() {
		let (state, dir) = app_state("names-revision");
		let revision = state.game_revision();
		let builds = AtomicUsize::new(0);
		let build = || {
			builds.fetch_add(1, Ordering::SeqCst);

			NameIndex::default()
		};

		let first = state.names().get_or_build(revision, build);
		let same = state.names().get_or_build(revision, build);

		assert!(Arc::ptr_eq(&first, &same), "та же ревизия — тот же Arc");
		assert_eq!(builds.load(Ordering::SeqCst), 1, "повторно не строится");

		let next = state.bump_game_revision();

		assert!(
			state.names().get(next).is_none(),
			"снимок старой ревизии не отдаётся"
		);

		let rebuilt = state.names().get_or_build(next, build);

		assert!(
			!Arc::ptr_eq(&first, &rebuilt),
			"новая ревизия — новый индекс"
		);
		assert_eq!(
			builds.load(Ordering::SeqCst),
			2,
			"индекс построен второй раз"
		);

		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn кэш_переводов_перестраивается_по_ревизии() {
		let (state, dir) = app_state("texts-revision");

		write_strings(&dir, "KEY", "Первое");

		let first = state.game_texts("EN");

		assert_eq!(first.get("KEY", None), Some("Первое"));
		assert!(
			Arc::ptr_eq(&first, &state.game_texts("EN")),
			"та же ревизия — тот же Arc"
		);

		state.bump_game_revision();
		write_strings(&dir, "KEY", "Второе");

		let second = state.game_texts("EN");

		assert!(
			!Arc::ptr_eq(&first, &second),
			"новая ревизия — новый снимок"
		);
		assert_eq!(second.get("KEY", None), Some("Второе"));

		let _ = fs::remove_dir_all(&dir);
	}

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
