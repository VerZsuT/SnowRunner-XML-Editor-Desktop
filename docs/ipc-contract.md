# Контракт IPC

Webview общается с Rust только через команды Tauri и события. Контракт генерируется
из Rust в [bindings.ts](../src/api/bindings.ts); этот файл не редактируется руками.

## Как устроен вызов

```text
React → commands.setField(...) → invoke("set_field", {...})
      → #[tauri::command] в src-tauri/src/commands
      → app-сценарий → domain/storage
      → CommandResult<T> → call() → T или CommandFailure
```

* Имена Rust-команд — `snake_case`; в TS — `camelCase`.
* Аргументы Rust `snake_case` (`doc_id`, `mod_name`) в TS — `camelCase` (`docId`, `modName`).
* `Option<T>` в TS — `T | null`.
* Все DTO сериализуются в `camelCase`.

## Формат результата

В `specta_builder()` включён `ErrorHandlingMode::Result`. Команда, возвращающая
`AppResult<T>`, приходит в TS как:

```ts
type CommandResult<T> =
  | { status: 'ok', data: T }
  | { status: 'error', error: CommandError }
```

`call()` из [invoke.ts](../src/api/invoke.ts) разворачивает результат:

```ts
const info = await call(commands.openDocument('truck', 'ank_mk38', null))
```

Команды без `Result` (списки и словари, которые не могут отказать) возвращают значение напрямую:
`list_favorites`, `list_edited`, `list_mods`, `find_mods`, `game_texts`, `list_documents`,
`dirty_documents`, `cancel_operation`. Для них `call()` не нужен.

## Ошибки

`CommandError { code, message, path? }`; в TS — `CommandFailure` с полями `code`, `message`, `path`.

| `ErrorCode` | Когда | Реакция UI |
|---|---|---|
| `io` | файл не прочитан/не записан | показать сообщение и путь |
| `zip` | повреждённый или неподдерживаемый архив | предложить другой архив/бэкап |
| `archive` | сценарий архива: нет каталога, пустой каталог | проверить распаковку |
| `archiveChanged` | архив изменился или отпечаток неизвестен | показать окно «Перечитать архив» |
| `xml` | разбор/запись XML, кодировка | показать файл, не сохранять |
| `invalidArgument` | плохой путь, имя мода, версия `.epf`, пустой состав данных `.epf` | исправить ввод |
| `notFound` | нет документа, файла, элемента, сокета | обновить список |
| `conflict` | устаревшая `revision`, изменённый документ, занятая длительная операция, устаревший план восстановления | перечитать/подтвердить закрытие, дождаться окончания операции, перестроить план |
| `cancelled` | операция отменена пользователем во внутреннем сценарии архива | сообщение «Операция отменена», ничего не перечитывать |
| `aiModeActive` | мутирующая команда интерфейса вызвана в активном режиме AI | интерфейс заблокирован: работать командами MCP или выйти из режима |
| `archiveLocked` | архив занят игрой или другим процессом: `initial.pak` не открывается на запись | закрыть SnowRunner и повторить сохранение |
| `accessDenied` | нет разрешения на чтение/запись записи архива (MCP) | запросить доступ заново в меню AI |
| `update` | сеть, HTTP, версия, загрузка | повторить позже |
| `internal` | прочее | лог и сообщение |

Ошибки с путём содержат `path`; `Display` добавляет путь в текст.
Маппинг доменных ошибок — в [error.rs](../src-tauri/src/error.rs).
Отмена обычно не ошибка: `unpack_initial`/`refresh_archive`/`sync_mods`/`legacy_import`
возвращают `Ok` с `cancelled: true`. Код `cancelled` приходит, если отмена произошла
внутри архивного сценария и вышла как `ArchiveError::Cancelled` (раньше он превращался
во `internal`).

## Команды

### Приложение и пути

| Команда | Аргументы | Результат |
|---|---|---|
| `restart_app` | — | перезапуск |
| `quit_app` | — | закрытие программы (меню «Файл → Выход») |
| `is_elevated` | — | `bool`: запущена ли программа с правами администратора |
| `relaunch_as_admin` | — | `bool`: копия с правами стартовала; `false` — UAC отклонён или права уже есть; `conflict` во время длительной операции |
| `reset_to_defaults` | — | сброс к первоначальному состоянию и перезапуск (меню «Настройки → Сбросить») |
| `uninstall_app` | — | проверка операции, отложенный запуск `uninstall.exe` и выход (меню «Настройки → Удалить программу») |
| `paths` | — | `PathsDto` |
| `game_data_ready` | — | `bool`: распакованы ли файлы игры |
| `switch_data_mode` | `portable` | `SwitchModeDto`, нужен перезапуск |

`relaunch_as_admin` запускает копию с `--elevated-from <pid>` и возвращает `true`:
интерфейс закрывает текущее окно, а копия ждёт выхода процесса, чтобы плагин одного
экземпляра не принял её за второй запуск. Автоподъём прав при старте выполняет
`elevation::prepare` до инициализации Tauri: флаг `runAsAdmin` включён по умолчанию,
отказ UAC оставляет программу без прав, но не закрывает её. Подъём выполняется и при
включённом `Config.aiMcp`: клиент ИИ должен быть запущен с теми же правами, иначе канал
не пропустит его. Мост `--mcp` подъём прав не выполняет (клиент без UAC не получил бы
stdio): при расхождении прав он возвращает `appUnavailable` с подсказкой. Повторный
запуск при работающем экземпляре UAC не просит — программа сообщает, что уже запущена,
и выходит.

`uninstall_app` запускает `uninstall.exe` рядом с программой: отклоняет удаление, пока
идёт длительная операция (`conflict`), скрывает окно, запускает деинсталлятор отложенно
отдельным процессом (короткая задержка даёт редактору выйти) и завершает процесс.
Портативная сборка без `uninstall.exe` получает `notFound`, редактор остаётся открыт.

### Конфигурация

| Команда | Аргументы | Результат |
|---|---|---|
| `config` | — | `Config` |
| `save_config` | `config` | `Config` после проверки |

`save_config` сохраняет версию и тип сборки от текущего состояния, проверяет язык и
приводит `backupLimit` к диапазону 1–20. `Config.backupLimit` — сколько датированных
копий архива хранить (по умолчанию 3).

`Config.aiMcp` — «MCP-сервер для ИИ-агентов»: по умолчанию `false`, смена флага
применяется только после перезапуска программы (канал создаётся в `setup`). Старые
`config.json` читаются: поле с `serde(default)`.

`Config.runAsAdmin` — «Запускать от имени администратора»: по умолчанию `true`,
применяется при следующем запуске; от него же зависит подъём прав в режиме MCP. Старые
`config.json` без поля получают `true`.

### Архив

| Команда | Аргументы | Результат |
|---|---|---|
| `find_initial` | `folder` | путь к `initial.pak` или `null` |
| `archive_status` | — | `ArchiveStatusDto` |
| `refresh_archive` | — | `RefreshResultDto` |
| `unpack_initial` | `archivePath` | `UnpackResultDto` |
| `update_archive` | `archivePath`, `modName` | `UpdateResultDto` |
| `backup_archive` | `archivePath` | путь созданной датированной копии |
| `backups_list` | — | `BackupDto[]` |
| `restore_backup` | `archivePath`, `name` | `RestoreResultDto` |

Списки распаковки встроены в бинарник: `unpack-list.lst` для основного архива
(каталог `[media]\_dlc` взят целиком, поэтому новая DLC не требует правки списка) и
`unpack-mod-list.lst` для модов. Аргумента выбора списка у команды нет.
`modName` направляет обновление в `modsTemp/<mod>`.
`find_initial` перебирает типовой хвост пути `steamapps/common/SnowRunner/en_us/preload/paks/client`,
поэтому подходит корень установки, папка игры или `client`.

`archive_status` всегда `Ok`: состояние `ok`/`changed`/`unknown`, наличие
`backups/previous_initial`, число записей `edited.json` и `markerPresent` — наличие
старого маркера `edited` в архиве. Маркер 2.0.0 не пишет; `markerPresent` оставлен
только диагностикой старых архивов, ни одно решение от него не зависит.
Дополнительно `ArchiveStatusDto.writable` и `gameRunning` (оба считаются в том же
`spawn_blocking`): `writable` — проба открытия архива на запись без усечения (эвристика:
окончательная замена всё равно может не пройти), `gameRunning` — найден процесс
`SnowRunner.exe`. Пока игра запущена, сохранение вернёт `archiveLocked` до записи файлов,
а интерфейс показывает баннер.
`refresh_archive` перечитывает выбранный архив основным списком, уносит прежний
`mainTemp` в `previous_initial`, очищает реестр документов и пишет отпечаток.
`unpack_initial` делает то же без сохранения прежнего каталога; оба возвращают
`leftover` — каталог, который не удалось удалить, и `cancelled`: отмена между файлами
возвращает `Ok`, при этом `mainTemp`, `previous_initial` и отпечаток не меняются.

`update_archive` с `modName = null` пересобирает основной архив только при совпадении
отпечатка и записывает новый; для мода отпечаток не используется, а после успешной
пересборки запись `mods.json` получает новый `size`/`crc32`, чтобы `sync_mods` не
распаковала мод заново. Имена записей сравниваются без учёта регистра и разделителя
`/`/`\`, дубли одного пути с разными разделителями удаляются. Пересборка не
прерывается: отмена возможна только до её начала (`conflict`). Ошибка `archiveChanged`
означает, что архив изменился или его отпечатка нет: запись не выполнена.

`backup_archive` создаёт `backups/initial_<локальное время>.pak` и не трогает
`backups/initial.pak`; после успешного создания удаляются старейшие копии сверх
`config.backupLimit` (1–20, по умолчанию 3). `backups_list` всегда `Ok`: отсутствующий
каталог — пустой список. `restore_backup` проверяет имя и структуру копии, заменяет
`archive_path`, сразу перечитывает архив (`unpack_and_remember`) и пишет отпечаток `ok`;
`previous_initial` не создаётся и не удаляется. При непустом `documents().dirty()` —
`conflict`; отмены нет. DTO:

* `BackupDto { name, size, modifiedMs, dated }`: `dated = false` — `initial.pak`.
* `RestoreResultDto { name, files, bytes, durationMs }` — архив уже заменён и перечитан.

### Длительные операции

| Команда | Аргументы | Результат |
|---|---|---|
| `cancel_operation` | — | `boolean`: отмена запрошена; `false` — отменять нечего |

Все длительные сценарии занимают `OperationControl` до конца команды; повторный запуск
операции во время операции возвращает `conflict` («другая операция уже выполняется»).
I/O-команды (`scan_epf`, `export_epf`, `game_texts`, `open_document`,
`open_addon_document`, `find_mods`, `mod_preview`) исполняются вне главного потока
(`#[tauri::command(async)]`); это исполнение, а не контракт — сигнатуры, DTO и события
те же.
`OperationKind`: `unpack`, `refresh`, `updateArchive`, `saveDocuments`, `restore`,
`syncMods`, `recovery`, `legacyImport`, `importEpf`, `exportEpf`, `scanEpf`. Отмена между
файлами работает для `unpack`, `refresh`, `syncMods`, `recovery`, `legacyImport`; не
отменяются `updateArchive`, `saveDocuments`, `restore`, `scanEpf` — для них
`cancel_operation` возвращает `false`.
У `importEpf` и `exportEpf` отмена доступна до старта бэкапа/записи; если флаг выставлен
после него, команда доводит операцию до конца и возвращает `cancelled: false`.
`scanEpf` введён только для взаимного исключения с импортом: `scan_epf` и
`import_epf_many` делят кэш разбора `EpfScanCache`, поэтому скан во время импорта и
импорт во время скана возвращают `conflict`. Событий `operation-progress` для
`scanEpf` нет — окно прогресса не открывается.
Отдельной `cancel_recovery` больше нет: восстановление параметров отменяется тем же
`cancel_operation`.

Прерванная операция не превращается в ошибку: `unpack_initial` и `refresh_archive`
возвращают `Ok` с `cancelled: true` (распаковка и отпечаток прежние), `sync_mods` —
`SyncModsResultDto { mods, cancelled: true }` (уже синхронизированные моды остаются),
`legacy_import` — `LegacyReportDto.cancelled: true` (скопированное остаётся),
`recover_previous` — `RecoveryReport.cancelled`. Уже записанное не откатывается.

### Избранное и изменённые

| Команда | Аргументы | Результат |
|---|---|---|
| `list_favorites` | — | `string[]` |
| `toggle_favorite` | `name` | новое состояние |
| `list_edited` | — | `EditedFile[]` |
| `unmark_edited` | `name` | снята ли метка |

### Моды

| Команда | Аргументы | Результат |
|---|---|---|
| `list_mods` | — | `ModEntry[]` |
| `find_mods` | — | `ModCandidate[]` |
| `add_mod` | `path` | `ModEntry[]` |
| `remove_mod` | `name` | `ModEntry[]` |
| `sync_mods` | — | `SyncModsResultDto` |
| `mod_preview` | `modName`, `texture` | data URL PNG или `null` |

`add_mod` распаковывает `.pak` в `modsTemp/<имя>` и сохраняет запись. Имя каталога —
название из `modio.json` рядом с `.pak`, иначе имя файла; у `pc.pak` без названия
берётся номер каталога mod.io, а занятое имя получает суффикс `-2`. `modio.json`
(поля `name`, затем `name_id`) даёт `title` — подпись для интерфейса; прежние
`mods.json` без `title` получают его при загрузке и синхронизации. `find_mods`
возвращает `ModCandidate { name, title, path }` и сортирует по названию, а не по
одинаковому `pc`. `remove_mod` убирает запись и удаляет `modsTemp/<имя>`; `.pak`
пользователя остаётся, ошибка удаления каталога не превращается в ошибку команды
(попадает в журнал). `sync_mods` удаляет записи с пропавшими `.pak` и пересобирает
мод, если каталога нет, CRC32 central directory или размер `.pak` изменились.
`SyncModsResultDto { mods, cancelled }`; отмена между модами возвращает `Ok` с
`cancelled: true`.

`mod_preview(modName, texture)` читает PNG-иконку мода из
`modsTemp/<modName>/ui/textures` по значению `UiDesc/UiIcon328x458` (в `texture`
допускается имя без пути и расширение `.png`; регистр имени файла не важен) и возвращает
`data:image/png;base64,…` для `img-src`. `null` — картинки нет, имя некорректно или файл
больше 4 МиБ: карточка показывает заглушку. DDS/TGA не декодируются. Отдельного DTO нет;
CSP уже разрешает `data:` в `img-src`, поэтому webview не читает файлы сам.

### Игра

| Команда | Аргументы | Результат |
|---|---|---|
| `list_trucks` / `list_trailers` | — | `VehicleFile[]` |
| `list_addons` | `truck`, `modName` | `AddonFile[]` |
| `game_texts` | `lang` | `GameTexts` |

`truck` — имя файла без `.xml`; `modName` задаёт мод, из которого открыт трак.
Для чтения и редактирования используйте `open_document`/`document_*`.

`VehicleFile { name, path, archiveName, truckType, dlc, modName, uiName, uiIcon }`: `uiName` —
ключ перевода названия, `uiIcon` — имя PNG-иконки 328×458. Оба читаются из
`GameData/UiDesc`, а при наличии — из `UiDesc/region:default`, то есть из того же блока,
что и редактор. `uiIcon` используется карточками модов через `mod_preview`; для остальных
файлов поле не применяется.

### Документы

| Команда | Аргументы | Результат |
|---|---|---|
| `open_document` | `kind`, `name`, `modName` | `DocumentInfo` |
| `open_addon_document` | `path` | `DocumentInfo` |
| `document_info` | `docId` | `DocumentInfo` |
| `list_documents` | — | `DocumentInfo[]` |
| `dirty_documents` | — | `DocumentInfo[]` |
| `close_document` | `docId`, `force` | `boolean` |
| `document_truck` | `docId` | `Truck` |
| `document_engines` | `docId` | `Engine[]` |
| `document_gearboxes` | `docId` | `Gearbox[]` |
| `document_suspensions` | `docId` | `SuspensionSet[]` |
| `document_winches` | `docId` | `Winch[]` |
| `document_wheels` | `docId` | `Wheels` |
| `document_wheel` | `docId` | `Wheel` |
| `document_addon` | `docId` | `TruckAddon` |
| `set_field` | `docId`, `revision`, `selector`, `attribute`, `value` | `MutationResult` |
| `add_element` | `docId`, `revision`, `parent`, `name`, `index` | `MutationResult` |
| `remove_element` | `docId`, `revision`, `selector` | `MutationResult` |
| `move_element` | `docId`, `revision`, `selector`, `to` | `MutationResult` |
| `set_crane` | `docId`, `revision`, `crane`, `enabled` | `MutationResult` |
| `set_trailer` | `docId`, `revision`, `trailer`, `enabled` | `MutationResult` |
| `set_bandit_crane` | `docId`, `revision`, `enabled` | `MutationResult` |
| `reset_actions` | `docId` | `ActionResetReport` |
| `save_document` | `docId` | `SaveResult` |
| `save_all_documents` | `force?` | `SaveResult[]` |
| `reset_document` | `docId` | `DocumentInfo` (перечитать с диска) |
| `document_defaults` | `docId` | `DefaultValue[]` |
| `reset_document_defaults` | `docId` | `DefaultsReport` |
| `export_epf` | `docId`, `path`, `scope?` | `EpfExportReport` |
| `import_epf` | `docId`, `path`, `scope?`, `save?` | `EpfImportReport` |
| `watch_documents` | `paths` | — |

`DocumentKind`: `truck`, `trailer`, `engines`, `gearboxes`, `suspensions`, `winches`,
`wheels`, `wheel`, `addon`. `Crane`: `ru`, `us`. `Trailer`: `scout`, `truck`.
`open_document.name` — имя файла без расширения или ссылка `<файл>/<id>` на файл
установленного мода (см. `data-and-archive.md`, «Граф автомобиля»); у ссылки на
неустановленный мод команда возвращает `notFound`. В `DocumentInfo.name` возвращается
файл без расширения: у ссылки `<файл>/<id>` это `<файл>`, а не переданное значение.

`FieldValue` (`set_field`) — adjacent-tag DTO: `{kind:"string", value}`, `{kind:"number", value}`,
`{kind:"bool", value}`, `{kind:"list", value: string[]}`, `{kind:"position", value: {x, y, z}}`
или `{kind:"null"}`. Rust форматирует значение один раз (`value::format`) и вызывает
`Documents::set_attr`; `{kind:"null"}` удаляет атрибут.
Команд `set_attr`/`set_text` больше нет: точечная правка атрибута — только `set_field`,
внутренние методы `Documents::set_attr`/`set_text` живут в `sxmle-app`.
Сохранение идёт через `sxmle_app::save::SaveSession` (UI и MCP — равноправные адаптеры
одного сценария); публичные DTO, события, имена и сигнатуры команд при переносе не
менялись, поэтому `bindings.ts` остался совместимым — изменились только состав
`OperationKind` (`scanEpf`) и пара команд правки (`set_field` вместо
`set_attr`/`set_text`).

`value = null` в `set_field` не бывает: удаление атрибута — `{kind:"null"}`.
`index = null` в `add_element` добавляет в конец.
`force = null` в `close_document` трактуется как `false`.
`save_document` после записи пересобирает архив своего документа, `save_all_documents` —
архивы всех открытых документов (по `modName`): `initial.pak` или `.pak` мода.
`force = true` у `save_all_documents` пересобирает архивы и без изменений.

Если среди затрагиваемых документов есть документ основной игры, обе команды до записи
файлов проверяют отпечаток `initial.pak`: при `changed`/`unknown` возвращается
`archiveChanged`, документы и флаг `dirty` не меняются. Модовые документы не блокируются.

`document_defaults` отдаёт значения из встроенной выгрузки v3 для файла документа;
`reset_document_defaults` применяет их ко всем найденным путям за одну мутацию и возвращает
`DefaultsReport`:

| Поле | Значение |
|---|---|
| `docId` | документ, к которому применён сброс |
| `revision` | версия после сброса; растёт только при `changed > 0` |
| `dirty` | несохранённые правки; ставится только при `changed > 0` |
| `changed` | сколько атрибутов записано новым значением; совпавшие не считаются |
| `total` | сколько значений выгрузки относится к файлу; `0` — умолчаний нет |
| `authoritative` | выгрузка v3 содержит файл; только тогда снимается метка «изменён» |

Отсутствующие в документе пути пропускаются. `reset_document` по-прежнему отбрасывает
правки, перечитывая файл с диска.

`reset_actions` возвращает краны, прицепы и «Банан бандита» к базовому состоянию игры.
Сначала берётся запись `actions` выгрузки для `archive_name` (есть у каждого трака
основной игры и DLC); если её нет — снимок, который команды
`set_crane`/`set_trailer`/`set_bandit_crane` создают перед первой правкой действия
(`jsons/action-baselines.json`). Отчёт `ActionResetReport`:

| Поле | Значение |
|---|---|
| `docId` | документ, к которому применён сброс |
| `revision` | версия после сброса; растёт только при `changed > 0` |
| `dirty` | есть несохранённые правки после сброса |
| `changed` | сколько переключателей изменено; повторный сброс даёт `0` |
| `skipped` | что не удалось вернуть (нет сокета, несовместимая версия файла); ошибка не прерывает остальные переключатели |
| `hasBaseline` | базовое состояние есть (выгрузка или снимок); `false` — файла нет в выгрузке и снимка нет, `changed = 0`, это не ошибка |

Если `skipped` пуст, снимок удаляется; иначе остаётся для повтора. Снимки очищаются
после распаковки, перечитывания и восстановления архива, а также импорта 1.4.0: они
относятся к прежней версии файлов игры. Для модов и файлов вне выгрузки без снимка
`hasBaseline = false`.

### Обмен параметрами `.epf`

| Команда | Аргументы | Результат |
|---|---|---|
| `scan_epf` | `paths` | `EpfScanReport` |
| `import_epf` | `docId`, `path`, `scope?`, `save?` | `EpfImportReport` |
| `export_epf` | `docId`, `path`, `scope?` | `EpfExportReport` |
| `import_epf_many` | `items`, `scope` | `EpfImportManyReport` |
| `export_epf_many` | `path`, `items`, `scope` | `EpfExportManyReport` |

`scope` — состав данных `EpfScope { main, related, addons, actions }`; `null` у одиночных
команд означает все четыре набора включёнными. Все четыре сняты — ошибка `invalidArgument`
(«не выбран ни один набор данных .epf»), в интерфейсе кнопка подтверждения выключена.
`save = null` у `import_epf` трактуется как `false`: редактор применяет значения только
в памяти; `save = true` — список применяет граф и сразу пишет документы и архивы
(бэкапа нет, поведение списка не меняется). Формат `scan_epf` и пакетных команд —
`items` с путём и именем файла; одиночные `import_epf`/`export_epf` и `*_many` используют
общий сценарий графа, отдельной реализации нет.

`scan_epf` читает выбранные файлы, **не открывая документы**: ошибка одного файла не
прерывает остальные и приходит в `EpfScanFile.error` (записей у него нет). DTO:

* `EpfScanReport { files }`; `EpfScanFile { path, name, version, error, entries }`:
  `version` — прочитанная версия (`"4.0"`/`"3.0"`; у неподдерживаемой — её значение,
  у битого JSON — `null`), `error` — текст ошибки; у битого или неизвестного файла
  `entries` пуст;
* `EpfScanEntry { name, isTrailer, dlc, modName, exportedAt, selectors, attributes,
  actions, related, addons }` — запись профиля; у файла 3.0 `related = addons = 0`,
  `exportedAt = null`; дубликаты `info` схлопнуты по ключу.

`import_epf` применяет **только профиль выбранного автомобиля** и его граф, остальные
профили файла игнорируются; из старых файлов применяются только редактируемые поля.
`EpfImportReport`:

| Поле | Значение |
|---|---|
| `path` | путь `.epf` |
| `attributes` | применённых редактируемых значений |
| `actions` | добавленных действий |
| `skipped` | нередактируемых, отсутствующих и нескалярных значений |
| `related`, `addons` | применённых записей связанных документов и аддонов |
| `missingRelated`, `missingAddons` | записей, которых нет у цели или имя неоднозначно |
| `shared`, `overridden` | пропущенных по дате и повторно применённых более свежих записей (пакет) |
| `revision`, `dirty` | версия и несохранённые правки основного документа |
| `documents` | `EpfDocumentReport[]` — изменённые документы графа: редактор синхронизирует их сессии |

`EpfDocumentReport { info, attributes, actions }`. `import_epf_many` возвращает
`EpfImportManyReport`:

| Поле | Значение |
|---|---|
| `imported`, `unchanged` | применённых автомобилей и автомобилей без изменений |
| `attributes`, `actions`, `skipped`, `related`, `addons`, `missingRelated`, `missingAddons`, `shared`, `overridden` | агрегаты по применённым автомобилям |
| `cancelled` | отменён до записи: документы закрыты, на диске ничего не изменилось |
| `backup` | имя созданной копии `initial.pak` или `null` |
| `errors` | `EpfImportFailure { name, message }[]`; ошибка одного автомобиля не отменяет остальные |

`export_epf` пишет профиль одного автомобиля с графом в `.epf` 4.0; файл дополняется
записями выбранного автомобиля, чужие профили сохраняются. Команда занимает
`OperationKind::ExportEpf` — тот же вид, что пакетный `export_epf_many`, поэтому
одновременно они не идут (`conflict`). Отчёт `EpfExportReport`:
`path`, `selectors` (селекторов с редактируемыми полями), `attributes`, `actions`,
`related`/`addons` (записей с непустыми `data`), `missingRelated`/`missingAddons`
(связанных документов и аддонов, которые не удалось открыть). `export_epf_many`
возвращает `EpfExportManyReport { path, exported, selectors, attributes, actions, related,
addons, missingRelated, missingAddons, cancelled, errors }`; файл пишется один раз в конце.

`EpfImportItem { path, name, kind, modName }`, `EpfExportItem { name, kind, modName }`.
Модель файла `EpfVehicle`/`EpfDocument` (`sxmle-app::epf`) в IPC не передаётся; формат —
в [data-and-archive.md](data-and-archive.md).

При пакетном импорте, если выбранные автомобили целятся в один связанный файл,
сравниваются даты `exportedAt` записей: более свежая применяется повторно
(`overridden`), старая/равная/пустая пропускается (`shared`); при равных датах побеждает
первое выбранное авто. Ошибки: `invalidArgument` — неизвестная версия импортируемого
файла (у `import_epf`), пустой `scope` или пустой `items` у `*_many`; `notFound` — в файле
нет профиля выбранного автомобиля (`import_epf`); `conflict` — идёт другая длительная
операция или у `*_many` не пуст реестр документов; `archiveChanged` — архив изменился
до записи (документы не меняются).

### Восстановление после обновления игры

| Команда | Аргументы | Результат |
|---|---|---|
| `recovery_candidates` | — | `RecoveryCandidatesDto` |
| `recovery_plan` | — | `RecoveryPlan` |
| `recover_previous` | `decisions` | `RecoveryReport` |
| `discard_previous` | — | `boolean`: копия удалена |

`recovery_candidates` всегда `Ok`: нет `previous_initial` — пустой список. Возвращает
`{ files, mods }` без путей; `mods` — сколько модовых записей пропущено.
`RecoveryCandidateDto { kind, name, dlc, origin, state, history }`: `origin` — `edited`
(запись `edited.json`) или `saved` (запись журнала полей); `state` — `ready`,
`missingSource`, `missingTarget`; `history` — в журнале есть запись, даже с пустыми
`fields`.

`recovery_plan` ничего не пишет: проверяет отпечаток и читает старый и новый XML;
при изменившемся архиве возвращает `archiveChanged`.
`RecoveryPlan { files, conflicts, legacy }`; `RecoveryPlanFile { name, kind, origin,
state, mode, fields, actions, error }`; `mode` — `fields` (3-way по журналу) или
`legacy` («нет истории»); `fields[]` — `RecoveryPlanField { selector, label, attribute,
mine, game, state }`; `state` — `apply`, `same`, `conflict`, `missing`, `legacy`;
`mine`/`game` — значения, `null` — атрибута нет; `label` — ключ подписи; `actions` —
сколько действий будет добавлено траку.

`recover_previous` применяет решения пользователя. `RecoveryDecisions { fields, legacy }`;
`FieldDecision { file, field, keep }` — индексы файла и поля в плане, `keep` — `mine`
или `game`; `LegacyDecision { file, restore }` — решение по файлу без истории.
`RecoveryReport { files, restored, unchanged, skipped, failed, cancelled, rebuild,
rebuildError, journalError, previousPresent }`; `RecoveryFileReport { name, kind, origin,
state, outcome, fields, actions, skippedFields, error }`; `outcome` — `restored`,
`unchanged`, `skipped`, `failed`, `cancelled`; `rebuild` — `none`, `done`,
`archiveChanged`, `failed`.

Перед работой команда проверяет `dirty`-документы, `initialPath` и `previous_initial`,
занимает `OperationControl` с `OperationKind::Recovery` и выключает watcher. Отмена
запрашивается общим `cancel_operation` и работает только между файлами: применённое
сохраняется, копия остаётся; итог — `RecoveryReport.cancelled`.

Ошибки: `conflict` — другая операция уже идёт, есть `dirty`-документы или решения не
совпали с пересчитанным планом («план устарел»); `archiveChanged` — архив изменился
между планом и применением; `notFound` — нет `previous_initial`; `invalidArgument` —
архив не выбран.

### Импорт данных 1.4.0

| Команда | Аргументы | Результат |
|---|---|---|
| `legacy_scan` | — | `LegacyScanDto` |
| `legacy_probe` | `path` | `LegacyCandidateDto` или `null` |
| `legacy_import` | `path` | `LegacyReportDto` |

`legacy_scan` проверяет стандартные места (папка exe и её родитель, `Program Files`,
`Program Files (x86)`, `%LOCALAPPDATA%\Programs`, `InstallLocation` из реестра) и не
возвращает ошибку: пустой список значит «данных 1.4.0 нет». Внутри найденного каталога
данные ищутся в `resources\app\.vite\build` (установленная 1.4.0), в `resources\app`
(ранние сборки) и в самом каталоге. `legacy_probe` проверяет каталог, выбранный вручную
(корень установки, `resources\app`, `.vite\build` или `jsons`); `null` — это не данные
1.4.0. Реестр читается только: ключи `Uninstall` открываются с `KEY_READ` в 32- и
64-битном представлении, имя сравнивается без пробелов и регистра
(`SnowRunnerXMLEditor 1.4.0`), записи 2.0.0 пропускаются по `DisplayVersion`, ничего
не создаётся и не изменяется.

`legacy_import` переносит настройки, избранное, изменённые файлы, моды и бэкапы:

* архив не распаковывается и `initial.pak` не требуется: после импорта интерфейс идёт
  обычным путём `save_config` → `backup_archive` → `unpack_initial`;
* ошибка чтения отдельного файла 1.4.0 попадает в `errors` отчёта, а не в `Err`:
  остальные данные импортируются;
* повторный импорт не создаёт дублей и не перезаписывает существующие записи и бэкапы;
* настройки применяются, только если 2.0.0 ещё не настроена (пустой `initialPath`);
* импорт из каталога, совпадающего с данными 2.0.0, отклоняется `invalidArgument`;
* выполняется в `spawn_blocking` под `OperationKind::LegacyImport`; прогресс идёт
  событием `operation-progress` по копируемым файлам, отмена — общим `cancel_operation`
  между файлами: уже скопированное остаётся, отчёт возвращается с `cancelled: true`;
* копирование бэкапов идёт под `ArchiveService` (замок архивных операций из `Services`).

Ошибки: `notFound` — каталог не является данными 1.4.0; `io` — не прочитан каталог
или файл; `invalidArgument` — битый json 1.4.0 или каталог совпал с данными 2.0.0;
`conflict` — уже идёт другая длительная операция.

DTO:

* `LegacyScanDto { candidates }` — найденные каталоги, один каталог возвращается один раз.
* `LegacyCandidateDto { path, installRoot, kind, lang, initialPath, initialPathExists,
  favorites, edited, mods, backupInitial, backupDated, previousInitial }`: `path` —
  каталог данных 1.4.0 (у установленной 1.4.0 — `resources\app\.vite\build`),
  `installRoot` — корень установки, `kind` —
  вид кандидата, остальные поля — найденные данные и их наличие. `favorites`, `edited`
  и `mods` — число записей, `backupDated` — число датированных бэкапов. Пути
  показываются без префикса канонизации `\\?\`.
* `LegacyReportDto { config, favorites, edited, mods, backups, previousInitial, skipped,
  errors, initialPath, initialPathExists, cancelled }`: `config` — настройки применены;
  `backups` — имена скопированных файлов; `skipped` и `errors` — пропущенные пункты
  и ошибки; `initialPath` — итоговый путь из конфигурации 2.0.0; `cancelled` — импорт
  прерван пользователем.
* `LegacySkipDto { item, reason }` — пропущенный пункт или ошибка.
* `LegacyKind`: `installed`, `portable`, `manual`.

### Режим AI и MCP

| Команда | Аргументы | Результат |
|---|---|---|
| `ai_status` | — | `AiStatusDto` |
| `ai_enter` | — | `AiStatusDto` |
| `ai_exit` | `saveDirty` | `AiExitReportDto` |
| `ai_setup` | — | `AiSetupDto` |
| `ai_approve` | `remember?` | `AiStatusDto` |
| `ai_deny` | — | `AiStatusDto` |
| `ai_revoke` | `mode`, `archiveName` | `AiStatusDto` |

`ai_status` не читает архив (иначе опрос раз в секунду читал бы central directory):
он дешёвый и безопасный для опроса. Состояние архива приходит в `AiExitReportDto.archive`;
поля `writable`/`gameRunning` — в `ArchiveStatusDto` (`archive_status`). DTO:

* `AiStatusDto { mcpEnabled, active, since, backup, writeAccess, pending, grants, calls,
  sessions, dirty, openDocuments, operation, idleExitAt }`: `since`/`backup`/`idleExitAt` — RFC 3339 UTC
  или `null`; `calls` — последние 100 вызовов, новые первыми; `dirty` — `DocumentInfo[]`
  несохранённых документов; `openDocuments` — все открытые документы (интерфейс блокирует
  вход в режим AI при открытом редакторе); `writeAccess` совпадает с `active`;
  `operation` — идущая длительная операция (`OperationKind`) или `null`. Оверлей берёт из
  него признак сохранения: событие прогресса приходит только во время пересборки и о
  завершении не сообщает.
* `AiPendingDto { reason, at, client, kind, entries, mode }`: `kind` — `mode` (включение
  режима) или `archive` (доступ к записям архива); у `mode` поля `entries`/`mode` равны
  `null`, у `archive` — список записей (до 20; `["*"]` — все, только для чтения) и
  `read`/`write`.
* `AiGrantDto { mode, archiveName, since }`: `mode` — `read`/`write`; разрешения чтения
  бывают поимёнными (`archiveName` — имя записи) и общими (`*` — read-all).
* `AiCallDto { at, tool, target, ok, ms, code }`: `target` — имя документа, трака или
  записи архива; `code` — код ошибки, если вызов неуспешен.
* `AiSessionDto { client, version, connectedAt, lastCallAt }` — подключённый MCP-клиент.
* `AiSetupDto { exePath, args, dataRoot, archivePath, mcpEnabled }` — готовые данные для
  конфигурации клиента; `args` содержит `["--mcp"]`.
* `AiExitReportDto { saved, entriesSaved, discarded, backup, leftover, archive }`: `saved` —
  `SaveResult[]`; `leftover` — имена записей, чьи файлы не удалось вернуть к содержимому
  архива при отмене (обычно пусто); `archive` — состояние архива после выхода.

`ai_enter` — асинхронная транзакция. Проверяет предусловия и при нарушении возвращает
`conflict` с конкретной причиной: MCP выключен в настройках (для агента это код
`mcpDisabled`), идёт длительная операция (`operationBusy`), есть открытые или
несохранённые документы, архив не распакован, отпечаток не `ok`. Затем создаёт
датированный бэкап (`backups::create_now` + `prune`; ошибка бэкапа отменяет вход),
выключает watcher, очищает реестр документов, ставит флаг режима и возвращает
`AiStatusDto`. Запущенная игра вход не блокирует — она блокирует только сохранение в
архив (`archiveLocked`). Статус отдаёт `openDocuments`: интерфейс может держать кнопку
входа выключенной, не дожидаясь отказа `ai_enter`. Повторный `ai_enter` при активном
режиме продлевает автовыход (как кнопка «Продлить»).

`ai_exit(saveDirty)` занимает `OperationControl` на весь сценарий — в любой ветке, включая
«Отменить изменения» и автовыход, — и снимает флаг под охранником: пока идёт выход, ни одно
MCP-сохранение не начнётся, а пока идёт MCP-сохранение, выход получает `conflict`
(«дождитесь окончания операции»). Новые вызовы агента сразу получают `aiModeRequired`;
запоздавший вызов, уже ждавший замок, отклоняется по билету эпохи. При `saveDirty = true`
сохраняет несохранённые документы и `pending`-записи через `SaveSession` (отпечаток,
занятость архива, журнал, пересборка); ошибка возвращается в интерфейс, правки остаются
в памяти, режим уже выключен. Затем возвращает файлы отменённых `pending`-записей к
содержимому архива, очищает реестр и очередь, пересчитывает `archive_status`, отправляет
`archive-status-changed` и возвращает отчёт; имена, которые не удалось восстановить,
попадают в `leftover`.

`ai_approve(remember?)` — кнопка «Разрешить» в диалоге запроса доступа: принимает
ожидающий запрос решением `Granted` и будит ожидающий вызов. `remember = true` — галочка
«Больше не спрашивать»: для запроса на **чтение** архива дополнительно выдаётся read-all
(`["*"]`), для запроса на запись разрешения выдаются поимённо самим решением. Без
ожидающего запроса команда ничего не меняет и возвращает текущий статус. В интерфейсе
запрос **режима** подтверждается входом `ai_enter` (кнопка «Войти»), а `ai_approve`
обслуживает запросы к записям архива: на `mode`-запросе она только разбудила бы
ожидающий вызов, не включая режим.

`ai_deny` — кнопка «Отклонить»: ожидающий вызов получает `granted: false,
reason: "denied"`, следующий запрос возможен после паузы 10 с. `ai_revoke` отзывает
разрешение на записи архива: `mode = "read"` без имени снимает read-all и все разрешения
чтения, с `archiveName` — одну запись; `mode = "write"` с `archiveName` — одну запись,
без имени — все разрешения на запись. Отзыв разрешения на запись сразу отбрасывает
несохранённую `pending`-правку затронутых записей и возвращает её файл к содержимому
архива. Отзыв занимает операцию только как охранник: во время сохранения он возвращает
`conflict` («дождитесь окончания операции»), как и `sxmle_discard`.

Пока режим активен, мутирующие команды интерфейса возвращают `aiModeActive`: проверка
стоит в начале `open_document`, `open_addon_document`, `close_document`, `set_*`,
`add_element`/`remove_element`/`move_element`, `save_document`, `save_all_documents`,
`reset_*`, `backup_archive`, `restore_backup`, `unpack_initial`, `refresh_archive`,
`update_archive`, `import_epf*`, `export_epf*`, `recovery_*`, `discard_previous`,
`save_config`, `add_mod`, `remove_mod`, `sync_mods`, `legacy_import`, `reset_to_defaults`.
Блокировка живёт в Rust (`AppState::reject_if_ai`), оверлей — только UX.

`archiveLocked` возвращают `save_document`, `save_all_documents`, `restore_backup`,
`update_archive` и сохранение документов (`SaveSession`) — **до** записи файлов, чтобы `dirty` не снимался;
MCP-инструмент `sxmle_save` проверяет архив заранее и возвращает тот же код.

Событий у режима AI нет: интерфейс опрашивает `ai_status` раз в секунду всё время работы
программы — запрос доступа приходит от агента в любой момент, в том числе при закрытой
модалке; после собственных команд статус обновляется сразу. В сгенерированном
`bindings.ts` команды — `aiStatus`, `aiEnter`, `aiExit`, `aiSetup`, `aiApprove`, `aiDeny`,
`aiRevoke`.

Инструменты MCP — не Tauri-команды: их таблица и схемы живут в `src-tauri/src/mcp/tools`,
а в `bindings.ts` они не попадают. Мост `--mcp` общается с приложением по именованному
каналу, а не через IPC webview; сценарии `sxmle-app` вызываются исполнителем напрямую.
Если редактор закрыт, первый `tools/call` запускает его тем же exe без `--mcp` и ждёт
канал до 20 секунд. Описания инструментов и их аргументы — [architecture.md](architecture.md),
«MCP и режим AI» (перечень — план 14, §7).

`sxmle_set_fields` принимает типизированные значения полей: строку (сырой текст
атрибута), число, `bool`, массив строк, позицию `{x, y, z}` и `null`. MCP разбирает JSON
в `FieldValue` и вызывает тот же `Documents::set_field`, поэтому формат XML совпадает
с командой `set_field`; мусор в значении — `invalidArgument`. Проверки `sxmle_write_file`
(размер, `expectHash`, неизменность корня) — общий сценарий
`sxmle_app::edit::replace_tree`.

### Система и обновления

| Команда | Аргументы | Результат |
|---|---|---|
| `open_url` | `url` (только http/https) | — |
| `open_path` | `path` | — |
| `open_folder` | `path` | — |
| `check_update` | `force` | версия или `null` |
| `download_update` | `version`, `portable` | путь к файлу |
| `run_installer` | `path`, `portable` | закрывает приложение |

`open_path` открывает существующий файл или каталог программой по умолчанию через
оболочку Windows; каталог открывается в проводнике. Отсутствующий путь — ошибка
`notFound` (проводник вместо него показал бы «Документы»). `open_folder` открывает каталог
в проводнике и создаёт его, если тот ещё не создан: в первоначальной настройке каталогов
`mainTemp` и `backups` нет.

## События

| Событие | Payload | Когда |
|---|---|---|
| `update-progress` | `{ percent, downloaded, total }` | загрузка обновления |
| `archive-status-changed` | `{ state: 'ok' \| 'changed' \| 'unknown' }` | архив перечитан, пересобран или восстановлен из бэкапа |
| `operation-progress` | `{ operation: OperationKind, current, total, file: string \| null }` | идёт длительная операция; `total = 0` — объём неизвестен, `file = null` — пересборка архива |
| `documents-changed` | `{ paths: string[] }` | файл открытого документа изменён извне |

`operation-progress` заменяет прежний `recovery-progress`: `operation` называет вид
операции (`unpack`, `refresh`, `updateArchive`, `saveDocuments`, `restore`, `syncMods`,
`recovery`, `legacyImport`, `importEpf`, `exportEpf`), `file` — обрабатываемый файл или мод.
События ограничены частотой: первое проходит, промежуточные — не чаще одного раза в 100 мс,
последнее (`current >= total`) отправляется всегда. Счётчик `current / total`, `total = 0` —
«Сборка архива…» без процентов. Для сохранения документов `saveDocuments` приходит
с реальным `total > 0` — числом записей пересборки. Пакетный импорт сообщает прогресс
по автомобилям (`importEpf`), а перед бэкапом и записью отправляет `importEpf 0/0`:
окно прячет проценты и кнопку отмены и показывает «Сохранение документов и сборка
архива…»; поштучного прогресса пересборки у `importEpf` нет, чтобы `total > 0` не вернул
неуправляемую отмену. Пакетный экспорт сообщает прогресс по автомобилям. Подписка —
`onOperationProgress` в [operations.ts](../src/api/operations.ts). Отмена — командой
`cancel_operation` (для восстановления параметров обёртка `cancelRecovery` в
[recovery.ts](../src/api/recovery.ts) вызывает её же).

`percent` — 0–99 (100 не отправляется), `total` — `null`, если сервер не сообщил размер.
Подписка: `events.updateProgress.listen(...)` в [updates.ts](../src/api/updates.ts).
`archive-status-changed` отправляют `unpack_initial`, `refresh_archive`, `update_archive`,
`save_document`/`save_all_documents`, `restore_backup` и `recover_previous`.
После перечитывания и пересборки
основного архива состояние `ok`; `restore_backup` после успеха пишет отпечаток и сообщает
`ok`, а при ошибке после подмены — фактическое состояние; пересборка только мода —
фактическое состояние основного архива (режим чтения не снимается ложно). Подписка —
`onArchiveStatusChanged` в [archive.ts](../src/api/archive.ts).
`watch_documents` заменяет набор наблюдаемых файлов (пустой список выключает watcher);
событие `documents-changed` приходит после 150 мс тишины, чтобы не дублировать записи
одного сохранения. В `paths` события — путь файловой системы (`\`), а в `DocumentInfo.path`
путь собран из имени записи zip и может содержать прямой слэш после `[media]`: интерфейс
сравнивает их по ключу (`pathKey`), а не по строке. Подписка —
`events.documentsChanged.listen(...)` в [documents.ts](../src/api/documents.ts).
События объявляются в `specta_builder().events(collect_events![...])`.

## Генерация типов

```powershell
npm run typegen
```

Команда запускает `cargo run --features typegen --bin typegen` и пишет
`src/api/bindings.ts`. CI выполняет её и падает, если файл изменился:

```powershell
git diff --exit-code src/api/bindings.ts
```

Новые DTO нужно добавить в `specta_builder().typ::<T>()`, иначе тип не попадёт в bindings.

## Как добавить команду

1. Реализуйте сценарий в `sxmle-app` (или `domain`/`storage`) и верните `Result`.
2. Добавьте `#[tauri::command]` и `#[specta::specta]` в `src-tauri/src/commands/<группа>.rs`.
3. Зарегистрируйте функцию в `commands/mod.rs` (`collect_commands!`).
4. Добавьте DTO в `specta_builder().typ::<T>()`, если это новый тип.
5. Выполните `npm run typegen`.
6. Добавьте обёртку в `src/api/*`; для fallible-команды — через `call()`.
7. Напишите Rust-тест и, если есть UI, Vitest-тест.
8. Обновите этот документ; при изменении сценариев — [data-and-archive.md](data-and-archive.md).

Новая команда, которая пишет в основной архив, обязана проходить
`integrity::require_unchanged` (или `archive::update_checked`), иначе обновление игры
будет молча откатываться.

Не переименовывайте существующие команды без необходимости: это ломает совместимость
со старыми сборками и тестами.
