//! Сценарий сохранения документов и архивов.
//!
//! [`SaveSession`] — единственный вход сохранения (план 15, R2): `begin`
//! захватывает операцию через [`SaveGate`], `adopt` принимает уже занятую
//! (`ImportEpf`), `run` выполняет сценарий и не потребляет сессию — охранник
//! живёт до конца команды адаптера. Забыть захват нельзя: тело сохранения
//! приватно и доступно только из `run`.
//!
//! Сценарий не знает Tauri: побочные эффекты (прогресс, состояние архива,
//! записанные файлы) идут через порт [`SaveProgress`], а эксклюзив архивных
//! операций — [`ArchiveService`]. Поэтому UI и MCP используют один и тот же
//! код, а тесты обходятся без webview и окна приложения.
//!
//! Замки берутся по фазам (R5), а не на весь сценарий: снимок журнала и список
//! «грязных» документов — под `documents`, запись файлов — под `documents`,
//! журнал — под `library`, пересборка `.pak` — только под архивным замком и на
//! собственных данных. Пока идёт пересборка, MCP-чтение документов не ждёт
//! архив: `Workspace::documents` свободен.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sxmle_domain::xml::parse_bytes;
use thiserror::Error;

use crate::archive::{self, ArchiveChange};
use crate::changes::{self, FieldMap};
use crate::documents::{
	self, Document, DocumentInfo, DocumentKind, Documents, PendingEntry, SaveResult, SavedDocument,
};
use crate::editable;
use crate::integrity::{self, ArchiveState};
use crate::lists::{self, EditedDocument, EditedFile};
use crate::locks::ArchiveService;
use crate::perf::{self, Phase};
use crate::workspace::Workspace;

/// Текст ошибки «архив занят игрой».
///
/// Совпадает с текстом команды сохранения этапа 1: интерфейс и агент завязаны
/// на него, поэтому формулировка живёт в одном месте сценария.
const ARCHIVE_LOCKED: &str =
	"SnowRunner запущен — закройте игру: изменения сохранятся в архив после закрытия";

/// Причина сохранения.
///
/// Вид задаёт правило прогресса: `ImportEpf` не шлёт поштучный прогресс (на
/// этом этапе у импорта нет отмены), остальные виды идут по записям архива.
/// Адаптер по нему же выбирает событие `operation-progress`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveReason {
	/// Обычное сохранение: UI, MCP `sxmle_save` и ускорители.
	Save,

	/// Пакетный импорт `.epf` с последующим сохранением графа.
	ImportEpf,

	/// Сохранение при выходе из режима AI.
	ExitAi,
}

/// Запрос сохранения: документы и признак пересборки архива без правок.
pub struct SaveRequest {
	/// Полный список затронутых документов: по нему выбираются архивы.
	pub documents: Vec<DocumentInfo>,

	/// Пересобрать архивы, даже если правок и записей нет.
	pub force_rebuild: bool,
}

/// Итог сохранения.
#[derive(Debug, Default)]
pub struct SaveOutcome {
	/// Сохранённые документы.
	pub saved: Vec<SaveResult>,

	/// Пути пересобранных архивов.
	pub archives: Vec<PathBuf>,

	/// Имена записей архива, ушедших в пересборку из очереди `pending`.
	pub pending_saved: Vec<String>,
}

/// Порт побочных эффектов сохранения: прогресс, состояние архива, записанные файлы.
///
/// Tauri реализует его событиями и watcher, тесты — записью вызовов; сценарий
/// [`SaveSession::run`] не знает окна приложения. Поштучные события `progress`
/// сценарий уже ограничивает по частоте, адаптеру фильтровать не нужно.
pub trait SaveProgress: Send + Sync {
	/// Прогресс пересборки архива.
	fn progress(&self, reason: SaveReason, current: usize, total: usize);

	/// Новое состояние архива.
	fn archive_state(&self, state: ArchiveState);

	/// Документы записаны на диск: их пути и байты.
	///
	/// Нужен watcher'у: он отличит свою запись от внешней по содержимому
	/// (CRC32 и размер), а не по времени.
	fn documents_written(&self, paths: &[PathBuf], bytes: &[Vec<u8>]);
}

/// Захват операции сохранения.
///
/// Tauri-адаптер делегирует его контролю операций (и по причине выбирает вид
/// операции); тесты — поддельный счётчик. `Guard` живёт, пока жива
/// [`SaveSession`], и отпускает операцию при `Drop`, в том числе при ошибке.
pub trait SaveGate: Send + Sync {
	/// Охранник занятой операции.
	type Guard: Send + Sync;

	/// Занимает операцию; `None` — уже идёт другая операция.
	fn try_start(&self, reason: SaveReason) -> Option<Self::Guard>;
}

/// Сессия сохранения: владеет охранником операции.
///
/// `begin` захватывает операцию, `adopt` принимает уже занятую (`ImportEpf`),
/// `run` выполняет сценарий. `run` не потребляет сессию — охранник живёт до
/// конца команды адаптера (важно для `import_epf_many` и `ai_exit`).
pub struct SaveSession<G: SaveGate> {
	/// Охранник операции: держится ради `Drop`.
	#[allow(dead_code)]
	guard: G::Guard,

	/// Причина сохранения для прогресса и маппинга события адаптером.
	reason: SaveReason,
}

impl<G: SaveGate> SaveSession<G> {
	/// Захватывает операцию; занята — [`SaveError::Busy`].
	///
	/// Начало сохранения — единственное место захвата: `try_start` вызывается
	/// здесь, а не у каждого вызывающего, поэтому забыть охранник нельзя.
	pub fn begin(gate: &G, reason: SaveReason) -> Result<Self, SaveError> {
		let guard = gate.try_start(reason).ok_or(SaveError::Busy)?;

		Ok(Self { guard, reason })
	}

	/// Принимает уже занятую операцию другого вида (`ImportEpf`).
	pub fn adopt(guard: G::Guard, reason: SaveReason) -> Self {
		Self { guard, reason }
	}

	/// Причина сохранения.
	pub fn reason(&self) -> SaveReason {
		self.reason
	}

	/// Сохраняет документы и пересобирает их архивы.
	///
	/// Проверки архива, снимки журнала, запись документов, метка «изменён» и
	/// пересборка — здесь; вызывающий только передаёт список документов и порт
	/// событий. `force_rebuild` без правок и записей пересобирает каталог
	/// целиком, как прежний `save_all(force)`.
	pub fn run(
		&self,
		progress: Arc<dyn SaveProgress>,
		workspace: &Workspace,
		archive: &ArchiveService,
		request: SaveRequest,
	) -> Result<SaveOutcome, SaveError> {
		let SaveRequest {
			documents,
			force_rebuild,
		} = request;
		let reason = self.reason;

		// Снимок очереди и фильтр «грязных» документов — короткая фаза под
		// `documents`; дальше замок отпускается, и чтение MCP не сериализуется
		// с проверками и пересборкой.
		let (pending, dirty) = {
			let open = workspace.documents();
			let pending = open.pending().list();
			let dirty: Vec<DocumentInfo> = documents
				.iter()
				.filter_map(|info| {
					let document = open.get(&info.doc_id).ok()?;

					document.info().dirty.then(|| document.info().clone())
				})
				.collect();

			(pending, dirty)
		};

		if dirty.is_empty() && pending.is_empty() {
			if !force_rebuild {
				return Ok(SaveOutcome::default());
			}

			// Правок нет, но `force`: та же проверка архива и полная пересборка
			// каталога пустым списком изменений.
			ensure_initial_unchanged(workspace, &documents)?;
			ensure_archives_writable(workspace, &documents)?;
			update_archives(
				&progress,
				workspace,
				archive,
				documents,
				Vec::new(),
				Vec::new(),
				reason,
			)?;

			return Ok(SaveOutcome::default());
		}

		// Проверка отпечатка до записи: в изменившийся архив писать нельзя.
		// Проверяются и пересобираются только изменённые документы: явно
		// перечисленный в `docIds` чистый документ чужого мода не должен
		// пересобирать свой `.pak` из `modsTemp` (у модов нет отпечатка).
		ensure_initial_unchanged(workspace, &dirty)?;

		// Архив, занятый игрой, не пересобирается: файлы не пишутся, `dirty` остаётся.
		ensure_archives_writable(workspace, &dirty)?;

		// `pending`-записи всегда идут в основной архив: он проверяется и тогда,
		// когда сохраняются только записи архива без документов.
		if !pending.is_empty() {
			let Some(path) = workspace.config().initial_path else {
				return Err(SaveError::NoArchive);
			};
			let initial = Path::new(&path);

			integrity::require_unchanged(initial, &workspace.paths().archive_fingerprint())?;

			if initial.is_file() && !crate::archive::writable(initial) {
				return Err(SaveError::ArchiveLocked(ARCHIVE_LOCKED));
			}
		}

		// Снимок старого файла читается до записи: иначе на диске уже новое дерево.
		let snapshots = Phase::with("persist snapshots", || snapshots(workspace, &dirty));

		// Запись документов и пометки «изменён» — одна фаза под `documents`:
		// второй замок для того же реестра не берётся.
		let (saved, edited) = {
			let mut open = workspace.documents();
			let mut saved = Vec::with_capacity(dirty.len());
			let _phase = Phase::start("persist save docs");

			for info in &dirty {
				saved.push(open.save_with_bytes(&info.doc_id)?);
			}

			let edited = edited_files(&open, &saved)?;

			(saved, edited)
		};
		let results: Vec<SaveResult> = saved.iter().map(SavedDocument::result).collect();

		// Сразу после записи, вне замков: порт получает пути и байты документов —
		// watcher отличит свою запись от внешней по содержимому, а не по времени.
		let written_paths: Vec<PathBuf> = saved
			.iter()
			.map(|document| PathBuf::from(&document.info.path))
			.collect();
		let written_bytes: Vec<Vec<u8>> = saved
			.iter()
			.map(|document| document.bytes.clone())
			.collect();

		progress.documents_written(&written_paths, &written_bytes);

		Phase::with("persist journal", || save_journal(workspace, &snapshots))?;

		// Пометки «изменён» пишутся в списки: `library` берётся без `documents`,
		// как требует иерархия замков.
		workspace.library().mark_edited_many(edited)?;

		let pending_names: Vec<String> = pending
			.iter()
			.map(|entry| entry.archive_name.clone())
			.collect();

		let archives =
			update_archives(&progress, workspace, archive, dirty, saved, pending, reason)?;

		// Очередь очищается только после успешной пересборки: при ошибке
		// несохранённая правка остаётся и может быть сохранена после исправления.
		if !pending_names.is_empty() {
			let mut open = workspace.documents();

			for name in &pending_names {
				open.pending_mut().take(name);
			}
		}

		Ok(SaveOutcome {
			saved: results,
			archives,
			pending_saved: pending_names,
		})
	}
}

/// Ошибка сценария сохранения.
#[derive(Debug, Error)]
pub enum SaveError {
	/// Другая операция уже выполняется.
	#[error("другая операция уже выполняется")]
	Busy,

	/// Основной архив не выбран: несохранённые записи архива сохранить некуда.
	#[error("архив не выбран: несохранённые записи архива сохранить некуда")]
	NoArchive,

	/// Мод из списка документов не найден.
	#[error("мод не найден: {0}")]
	NotFound(String),

	/// Архив занят игрой.
	#[error("{0}")]
	ArchiveLocked(&'static str),

	/// Ошибка работы с архивом.
	#[error(transparent)]
	Archive(#[from] archive::ArchiveError),

	/// Ошибка работы с документами.
	#[error(transparent)]
	Document(#[from] documents::DocumentError),

	/// Ошибка записи пользовательских списков.
	#[error(transparent)]
	Library(#[from] lists::LibraryError),

	/// Ошибка ввода-вывода.
	#[error(transparent)]
	Io(#[from] std::io::Error),
}

/// Проверяет основной архив до записи файлов документов.
///
/// Модовые документы не блокируются сменой основного архива: у них свой `.pak`.
/// Публичная функция нужна пакетному импорту `.epf`: он проверяет отпечаток
/// **до** создания датированной копии, а не только внутри [`SaveSession::run`].
pub fn ensure_initial_unchanged(
	workspace: &Workspace,
	documents: &[DocumentInfo],
) -> Result<(), SaveError> {
	if documents.iter().all(|document| document.mod_name.is_some()) {
		return Ok(());
	}

	let Some(archive) = workspace.config().initial_path else {
		return Ok(());
	};

	integrity::require_unchanged(
		Path::new(&archive),
		&workspace.paths().archive_fingerprint(),
	)?;

	Ok(())
}

/// Проверяет, что архивы не заняты игрой, до записи файлов документов.
///
/// Проба — эвристика (план 14, §4.6): окончательная атомарная замена всё равно
/// может не пройти, но типичный случай «SnowRunner запущен» ловится до записи.
fn ensure_archives_writable(
	workspace: &Workspace,
	documents: &[DocumentInfo],
) -> Result<(), SaveError> {
	for target in archive_targets(workspace, documents)? {
		if target.archive.is_file() && !crate::archive::writable(&target.archive) {
			return Err(SaveError::ArchiveLocked(ARCHIVE_LOCKED));
		}
	}

	Ok(())
}

/// Цель обновления архива после сохранения документов.
struct ArchiveTarget {
	/// Файл архива.
	archive: PathBuf,

	/// Каталог с файлами для пересборки.
	dir: PathBuf,

	/// Цель — основной архив игры.
	main: bool,

	/// Мод цели; None — основной архив.
	mod_name: Option<String>,
}

/// Архивы, которые нужно обновить после сохранения документов.
fn archive_targets(
	workspace: &Workspace,
	documents: &[DocumentInfo],
) -> Result<Vec<ArchiveTarget>, SaveError> {
	let config = workspace.config();
	let mods = workspace.mods();
	let mut seen = BTreeSet::new();
	let mut targets = Vec::new();

	for document in documents {
		if !seen.insert(document.mod_name.clone()) {
			continue;
		}

		match &document.mod_name {
			Some(name) => {
				let entry = mods
					.entries()
					.iter()
					.find(|entry| entry.name == *name)
					.ok_or_else(|| SaveError::NotFound(format!("мод не найден: {name}")))?;

				targets.push(ArchiveTarget {
					archive: PathBuf::from(&entry.path),
					dir: workspace.paths().mods_temp().join(name),
					main: false,
					mod_name: Some(name.clone()),
				});
			}
			None => {
				let Some(path) = &config.initial_path else {
					continue;
				};

				targets.push(ArchiveTarget {
					archive: PathBuf::from(path),
					dir: workspace.paths().main_temp(),
					main: true,
					mod_name: None,
				});
			}
		}
	}

	Ok(targets)
}

/// Пересобирает архивы из распакованных каталогов.
///
/// Изменения сценария сохранения группируются по цели: для каждого архива
/// пересобираются только изменённые записи, без обхода `mainTemp` и CRC всего
/// дерева. Пустой список изменений (например, `save_all(force)` без правок)
/// остаётся полной пересборкой из каталога.
///
/// `pending` — несохранённые записи архива (`sxmle_write_entry`): их байты
/// добавляются в пересборку основного архива вместе с документами, поэтому
/// сохранение документов и записей — один `persist`. Если документов нет,
/// основной архив всё равно пересобирается только этими записями.
///
/// Пересборка синхронная и идёт только под [`ArchiveService::guard`] на уже
/// собранных данных (`targets`, `changes`, `store`, `main`): ни один замок
/// `Workspace` не держится, поэтому MCP-чтение документов не ждёт `.pak`.
/// Возвращает пути пересобранных архивов.
fn update_archives(
	progress: &Arc<dyn SaveProgress>,
	workspace: &Workspace,
	archive: &ArchiveService,
	documents: Vec<DocumentInfo>,
	saved: Vec<SavedDocument>,
	pending: Vec<PendingEntry>,
	reason: SaveReason,
) -> Result<Vec<PathBuf>, SaveError> {
	let mut targets = archive_targets(workspace, &documents)?;

	if targets.is_empty() && pending.is_empty() {
		return Ok(Vec::new());
	}

	// Записи архива пишутся только в основной архив: цель добавляется и тогда,
	// когда документов для сохранения нет.
	if !pending.is_empty() && !targets.iter().any(|target| target.main) {
		let Some(path) = workspace.config().initial_path else {
			return Err(SaveError::NoArchive);
		};

		targets.push(ArchiveTarget {
			archive: PathBuf::from(path),
			dir: workspace.paths().main_temp(),
			main: true,
			mod_name: None,
		});
	}

	// Изменения по цели: байты документов уже в памяти, повторное чтение
	// файлов и CRC всего каталога не нужны.
	let mut changes: BTreeMap<Option<String>, Vec<ArchiveChange>> = BTreeMap::new();

	for document in saved {
		changes
			.entry(document.info.mod_name.clone())
			.or_default()
			.push(ArchiveChange {
				name: document.info.archive_name.clone(),
				bytes: document.bytes,
			});
	}

	if !pending.is_empty() {
		let main_changes = changes.entry(None).or_default();

		for entry in pending {
			main_changes.push(ArchiveChange {
				name: entry.archive_name,
				bytes: entry.bytes,
			});
		}
	}

	let store = workspace.paths().archive_fingerprint();
	let main = workspace.config().initial_path.map(PathBuf::from);
	let updated_main = targets.iter().any(|target| target.main);
	let per_record = reason != SaveReason::ImportEpf;

	perf::count(
		"persist archive changes",
		changes.values().map(Vec::len).sum::<usize>() as u64,
	);

	let mut archives = Vec::with_capacity(targets.len());
	let updated = {
		// Всё, что нужно пересборке, уже собрано в owned-значения: замки
		// `Workspace` отпущены, держится только архивный.
		let _guard = archive.guard();

		// Перед сборкой: `0/0` — объём неизвестен, интерфейс показывает
		// «Сборка архива…». Поштучный прогресс импорту `.epf` не нужен: на
		// этом этапе у него нет кнопки отмены.
		progress.progress(reason, 0, 0);

		for target in targets {
			// Событие на каждую запись — это тысячи сообщений IPC: пропускаем
			// промежуточные, но последнее отправляем всегда.
			let mut throttle = ProgressThrottle::new();
			let mut emit = |current: usize, total: usize| {
				if per_record && throttle.should_emit(current, total) {
					progress.progress(reason, current, total);
				}
			};
			let target_changes = changes.remove(&target.mod_name).unwrap_or_default();

			if target_changes.is_empty() {
				if target.main {
					archive::update_checked(&target.archive, &target.dir, &store, &mut emit)?;
				} else {
					archive::update_from_dir(&target.archive, &target.dir, &mut emit)?;
				}
			} else if target.main {
				archive::update_changed_checked(
					&target.archive,
					&target_changes,
					&store,
					&mut emit,
				)?;
			} else {
				archive::update_changed(&target.archive, &target_changes, &mut emit)?;
			}

			archives.push(target.archive);
		}

		// Сохранение мода не трогает основной архив: сообщаем его настоящее
		// состояние, иначе UI снял бы режим чтения с изменившегося `initial.pak`.
		if updated_main {
			ArchiveState::Ok
		} else {
			integrity::check(main.as_deref(), &store).state
		}
	};

	progress.archive_state(updated);

	Ok(archives)
}

/// Интервал событий прогресса пересборки: не чаще десяти раз в секунду.
///
/// Tauri-слой ограничивает так же свои события, но сценарий не знает Tauri,
/// поэтому политика частоты живёт здесь: порт получает уже прореженный поток.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// Ограничитель частоты событий прогресса.
///
/// Пропускает первое событие, затем не чаще интервала, а последнее событие
/// (`current >= total`) отправляет всегда: интерфейс должен увидеть
/// завершение, даже если оно пришло раньше интервала.
#[derive(Debug)]
struct ProgressThrottle {
	/// Минимальный промежуток между событиями.
	interval: Duration,

	/// Время последнего отправленного события.
	last: Option<Instant>,
}

impl ProgressThrottle {
	/// Новый ограничитель с интервалом [`PROGRESS_INTERVAL`].
	fn new() -> Self {
		Self {
			interval: PROGRESS_INTERVAL,
			last: None,
		}
	}

	/// Можно ли отправлять событие сейчас.
	fn should_emit(&mut self, current: usize, total: usize) -> bool {
		// `total == 0` — объём неизвестен: такие события не считаются завершением.
		let finished = total > 0 && current >= total;
		let elapsed = self.last.is_none_or(|last| last.elapsed() >= self.interval);

		if !finished && !elapsed {
			return false;
		}

		self.last = Some(Instant::now());

		true
	}
}

impl Default for ProgressThrottle {
	fn default() -> Self {
		Self::new()
	}
}

/// Поля документа до и после сохранения — для журнала истории полей.
struct JournalSnapshot {
	/// Сведения о документе.
	info: DocumentInfo,

	/// Поля файла на диске; None — старый файл не прочитан.
	disk: Option<FieldMap>,

	/// Поля сохраняемого дерева.
	tree: FieldMap,
}

/// Снимок документа; None — у вида нет правил полей.
fn snapshot(document: &Document) -> Option<JournalSnapshot> {
	let info = document.info().clone();

	editable::rules(info.kind)?;

	let tree = changes::collect_fields(info.kind, document.document());
	let disk = std::fs::read(&info.path)
		.ok()
		.and_then(|bytes| parse_bytes(&bytes).ok())
		.map(|document| changes::collect_fields(info.kind, &document));

	Some(JournalSnapshot { info, disk, tree })
}

/// Снимки документов перед сохранением: чтение старого файла идёт под `documents`.
fn snapshots(workspace: &Workspace, documents: &[DocumentInfo]) -> Vec<JournalSnapshot> {
	let open = workspace.documents();

	documents
		.iter()
		.filter_map(|info| open.get(&info.doc_id).ok().and_then(snapshot))
		.collect()
}

/// Обновление записи журнала после сохранения.
///
/// Виды без правил (одиночное колесо) и документы, у которых старый файл не
/// прочитан, журнал не трогают: старая история остаётся как была.
fn merge_snapshot(
	info: &DocumentInfo,
	disk: Option<&FieldMap>,
	tree: &FieldMap,
	current: Option<&EditedDocument>,
) -> Option<EditedDocument> {
	editable::rules(info.kind)?;

	Some(changes::merge_saved(info, disk?, tree, current))
}

/// Записывает обновлённые записи журнала одним пакетом.
///
/// `merge_snapshot` видит актуальную запись: заменённую ранее в этом же пакете
/// или прочитанную из журнала. Файл журнала пишется один раз на пакет, а не на
/// каждый документ.
fn save_journal(workspace: &Workspace, snapshots: &[JournalSnapshot]) -> Result<(), SaveError> {
	let mut library = workspace.library();
	let mut replaced: BTreeMap<(Option<String>, String), EditedDocument> = BTreeMap::new();
	let mut updates = Vec::new();

	for snapshot in snapshots {
		let key = (
			snapshot.info.mod_name.as_deref().map(str::to_lowercase),
			snapshot.info.archive_name.to_lowercase(),
		);
		let current = replaced.get(&key).or_else(|| {
			library.document(
				&snapshot.info.archive_name,
				snapshot.info.mod_name.as_deref(),
			)
		});

		if let Some(document) = merge_snapshot(
			&snapshot.info,
			snapshot.disk.as_ref(),
			&snapshot.tree,
			current,
		) {
			replaced.insert(key, document.clone());
			updates.push(document);
		}
	}

	drop(replaced);

	library.replace_documents(updates)?;

	Ok(())
}

/// Пометки «изменён» для сохранённых траков и прицепов.
///
/// Читается под тем же замком `documents`, что и запись файлов: отдельный
/// захват того же вида нарушил бы иерархию замков.
fn edited_files(
	documents: &Documents,
	saved: &[SavedDocument],
) -> Result<Vec<EditedFile>, SaveError> {
	let mut entries = Vec::new();

	for document in saved {
		let info = documents.get(&document.info.doc_id)?.info();

		if !matches!(info.kind, DocumentKind::Truck | DocumentKind::Trailer) {
			continue;
		}

		entries.push(EditedFile {
			name: info.name.clone(),
			is_trailer: info.kind == DocumentKind::Trailer,
			dlc: info.dlc.clone(),
			mod_name: info.mod_name.clone(),
		});
	}

	Ok(entries)
}

#[cfg(test)]
mod tests;
