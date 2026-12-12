//! Данные программы, которыми владеет состояние приложения.
//!
//! [`Workspace`] — это доменная часть `AppState`: пути, конфигурация, реестр
//! документов, избранное и изменённые файлы, список модов и снимки действий.
//! На каждое хранилище — свой мьютекс: конкурентные чтения не сериализуются,
//! а блокировка одного хранилища не задевает остальные. Геттеры отдают
//! [`TrackedGuard`]: в debug-сборке он проверяет порядок захвата
//! (`documents` → `baselines` → `library` → `mods`, см. [`crate::locks`]), а в
//! release ведёт себя как обычный `MutexGuard`.
//!
//! Модуль живёт в `sxmle-app`, потому что не знает Tauri: `Workspace::new`
//! принимает уже прочитанную конфигурацию, а `reset` — признак отладочной
//! сборки. Tauri-слой (`state.rs`) держит `Arc<Workspace>` и делегирует ему
//! прежние геттеры `AppState`. Замок архивных операций — отдельный сервис
//! [`crate::locks::ArchiveService`], он не входит в `Workspace`: это служебный
//! эксклюзив, а не данные.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::action_baselines::{Baselines, BaselinesError};
use crate::config::{Config, ConfigError, ConfigStore};
use crate::documents::Documents;
use crate::lists::Library;
use crate::locks::{LockKind, TrackedGuard};
use crate::mods::Mods;
use crate::paths::Paths;
use crate::reset::{self, ResetError};

/// Ревизия файлов игры и модов.
///
/// Растёт при каждой смене распакованных файлов игры, модов или архива:
/// распаковка, перечитывание, восстановление бэкапа, синхронизация модов,
/// импорт 1.4.0, правка `_templates`/`strings` и сброс программы. Кэши
/// (`GameTextsCache`, `NameIndexCache`) хранят ревизию своего снимка и
/// перестраиваются, когда она изменилась: забыть очистку нельзя.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct GameRevision(u64);

/// Данные программы: пути, конфигурация, документы и пользовательские списки.
pub struct Workspace {
	/// Пути программы.
	path: Paths,

	/// Текущая конфигурация.
	config: Mutex<Config>,

	/// Реестр открытых документов.
	documents: Mutex<Documents>,

	/// Избранное и изменённые файлы, журнал полей.
	library: Mutex<Library>,

	/// Установленные модификации.
	mods: Mutex<Mods>,

	/// Снимки действий траков.
	baselines: Mutex<Baselines>,

	/// Ревизия файлов игры и модов: кэши перестраиваются по ней.
	revision: AtomicU64,
}

impl Workspace {
	/// Создаёт хранилища по путям и уже прочитанной конфигурации.
	///
	/// Чтение конфигурации, версия программы и `tauri::is_dev()` остаются в
	/// Tauri-слое: `Workspace` не знает ни об окружении, ни о Tauri.
	pub fn new(paths: Paths, config: Config) -> Self {
		let library = Library::load(
			paths.json("favorites"),
			paths.json("edited"),
			paths.edited_documents(),
		);
		let mods = Mods::load(paths.json("mods"));
		let baselines = Baselines::load(paths.action_baselines());

		Self {
			path: paths,
			config: Mutex::new(config),
			documents: Mutex::new(Documents::new()),
			library: Mutex::new(library),
			mods: Mutex::new(mods),
			baselines: Mutex::new(baselines),
			revision: AtomicU64::new(0),
		}
	}

	/// Текущая ревизия файлов игры и модов.
	pub fn game_revision(&self) -> GameRevision {
		GameRevision(self.revision.load(Ordering::SeqCst))
	}

	/// Объявляет файлы игры или модов изменившимися и возвращает новую ревизию.
	///
	/// Вызывается в местах смены файлов: кэши производных данных сами заметят
	/// новую ревизию и перестроятся при следующем обращении.
	pub fn bump_game_revision(&self) -> GameRevision {
		GameRevision(self.revision.fetch_add(1, Ordering::SeqCst).wrapping_add(1))
	}

	/// Пути программы.
	pub fn paths(&self) -> &Paths {
		&self.path
	}

	/// Текущая конфигурация.
	pub fn config(&self) -> Config {
		self.config
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.clone()
	}

	/// Сохраняет конфигурацию: версия и тип сборки остаются от текущей.
	pub fn save_config(&self, next: Config) -> Result<Config, ConfigError> {
		let mut current = self.config.lock().unwrap_or_else(PoisonError::into_inner);
		let mut next = next;

		next.version.clone_from(&current.version);
		next.build_type.clone_from(&current.build_type);
		next.sanitize_lang();
		next.sanitize_backup_limit();

		ConfigStore::new(self.path.json("config")).save(&next)?;
		*current = next.clone();

		Ok(next)
	}

	/// Избранное и изменённые файлы.
	///
	/// Замок [`LockKind::Library`]: держа документы, его брать можно, а наоборот
	/// (списки → документы) — нет; порядок проверяет [`TrackedGuard`].
	pub fn library(&self) -> TrackedGuard<'_, Library> {
		TrackedGuard::new(
			LockKind::Library,
			self.library.lock().unwrap_or_else(PoisonError::into_inner),
		)
	}

	/// Установленные модификации.
	pub fn mods(&self) -> TrackedGuard<'_, Mods> {
		TrackedGuard::new(
			LockKind::Mods,
			self.mods.lock().unwrap_or_else(PoisonError::into_inner),
		)
	}

	/// Реестр открытых документов.
	pub fn documents(&self) -> TrackedGuard<'_, Documents> {
		TrackedGuard::new(
			LockKind::Documents,
			self.documents
				.lock()
				.unwrap_or_else(PoisonError::into_inner),
		)
	}

	/// Снимки действий траков.
	pub fn baselines(&self) -> TrackedGuard<'_, Baselines> {
		TrackedGuard::new(
			LockKind::Baselines,
			self.baselines
				.lock()
				.unwrap_or_else(PoisonError::into_inner),
		)
	}

	/// Снимки действий для замены набора (сброс программы).
	pub fn baselines_mut(&self) -> TrackedGuard<'_, Baselines> {
		TrackedGuard::new(
			LockKind::Baselines,
			self.baselines
				.lock()
				.unwrap_or_else(PoisonError::into_inner),
		)
	}

	/// Очищает снимки действий: и память, и файл.
	///
	/// Возвращает число удалённых снимков. Нужно после распаковки, перечитывания
	/// и восстановления архива, а также после импорта 1.4.0: снимки относятся к
	/// прежней версии файлов игры.
	pub fn clear_baselines(&self) -> Result<usize, BaselinesError> {
		self.baselines_mut().clear()
	}

	/// Возвращает программу к первоначальному состоянию.
	///
	/// Удаляет распакованные данные игры, бэкапы, избранное, правки и моды,
	/// затем записывает стандартную конфигурацию — как при первом запуске.
	/// Файлы игры удалены, поэтому ревизия растёт: кэши переводов и индекса
	/// имён перестроятся заново. Реестр документов не очищается: команда Tauri
	/// перезапускает программу, а прежнее поведение сохраняется.
	pub fn reset(&self, is_dev: bool) -> Result<(), ResetError> {
		let mut config = self.config.lock().unwrap_or_else(PoisonError::into_inner);
		let fresh = reset::reset(&self.path, &config.version, is_dev)?;

		*config = fresh;
		drop(config);

		*self.library() = Library::load(
			self.path.json("favorites"),
			self.path.json("edited"),
			self.path.edited_documents(),
		);
		*self.mods() = Mods::load(self.path.json("mods"));
		*self.baselines_mut() = Baselines::load(self.path.action_baselines());
		self.bump_game_revision();

		Ok(())
	}
}

#[cfg(test)]
mod tests;
