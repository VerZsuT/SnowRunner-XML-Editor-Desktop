# Rust-ядро

Ядро — Cargo-workspace из четырёх пакетов. Tauri-слой тонкий: команды принимают аргументы,
вызывают сценарий и сериализуют DTO. Вся работа с файлами, XML и zip — в библиотеках.

## Состав workspace

| Пакет | Роль | Зависит от |
|---|---|---|
| `sxmle-domain` | XML-дерево, форматирование, кодировки, селекторы; модель игры, поля, дескрипторы | `quick-xml`, `encoding_rs`, `serde`, `specta` |
| `sxmle-storage` | zip-архив игры, атомарная запись файлов | `flate2`, `crc32fast` |
| `sxmle-app` | Сценарии: пути, игра, документы и граф, архив, моды, тексты, EPF, обновления | `domain`, `storage`, `ureq` |
| `sxmle` | Tauri-команды, `AppState`, ошибки, `specta`, `typegen` | все три + `tauri` |

Правило: `domain` и `storage` не зависят друг от друга и от Tauri. Если логика нужна обоим —
она поднимается в `app` или остаётся в одном слое.

## XML-ядро (`sxmle-domain::xml`)

### Lossless-дерево

`XmlDocument` хранит разметку максимально близко к исходнику:

* порядок и кавычки атрибутов, пробелы внутри тегов;
* комментарии, CDATA, processing instructions, doctype;
* BOM, XML-декларацию и текст после корня;
* несколько корневых элементов: первый — `root`, остальные — `epilog`.
  Файлы игры часто являются фрагментами (`_templates` + `Truck`).

`to_xml()` возвращает документ байт-в-байт (для проверки «не трогали — не изменилось»).
`to_xml_formatted(policy)` — канонический вид; именно он используется при сохранении.

### Форматирование

`FormatPolicy::default()`:

* отступ — 2 пробела;
* перевод строки — CRLF;
* пустые элементы — `<tag />`;
* порядок атрибутов сохраняется, значения экранируются.

Сохранение всегда форматирует документ. Поэтому побайтовая идентичность после правки не гарантируется,
но XML остаётся валидным и игра его принимает.

### Кодировки

`DocumentEncoding` определяется по BOM и объявлению `<?xml version="1.0" encoding="..."?>`.
Поддерживаются UTF-8, UTF-8+BOM, UTF-16LE/BE и кодировки `encoding_rs`.
При сохранении кодировка, BOM и объявление сохраняются. Несовпадение BOM и объявления —
`XmlError::EncodingMismatch`; неизвестная кодировка — `UnsupportedEncoding`.

### Сущности

Известные сущности декодируются при чтении и заново экранируются при записи
(`&amp;`, `&lt;`, `&gt;`, `&quot;`). Одиночный `&` становится `&amp;`.
Неизвестные именованные сущности не раскрываются. DTD не валидируется.

### Селекторы

Стабильный путь узла — строка вида:

```text
/Truck/TruckData
/EngineVariants/Engine[0]
/GearboxVariants/Gearbox[2]/Gear[0]
```

Индекс считается среди одноимённых соседей. Путь разрешается от нескольких корней.
Мутации: `set_attr` (`None` удаляет атрибут), `set_text`, `add_element`, `remove_element`,
`move_element`. Ошибки: `Invalid`, `NotFound`, `Index`.

## Доменная модель игры

### Сущности

`crates/domain/src/game/entities/`:

| Сущность | Назначение |
|---|---|
| `Truck` | корень файла трака/прицепа: `TruckData`, `GameData`, физика, сокеты |
| `TruckData` | управляемость, топливо, колёса, лебёдка, совместимые наборы |
| `TruckGameData` | цена, разблокировка, UI, сокеты аддонов, краны |
| `Engine` | двигатель и его `GameData` |
| `Gearbox` / `Gear` | коробка, передачи, параметры |
| `SuspensionSet` / `Suspension` | набор подвесок и отдельная подвеска |
| `Winch` | лебёдка |
| `Wheels` / `Wheel` / `TruckTire` / `TruckRim` | наборы колёс и отдельные колёса |
| `TruckAddon` | аддон, его `TruckData`, `GameData`, `InstallSocket` |
| `PhysicsModel` / `PhysicsBody` | масса и центр масс, вложенные тела |

Списки читаются через `variant_readers`: элемент либо на верхнем уровне, либо внутри
`<X>Variants`. Это покрывает разные форматы файлов игры.

### Поля и дескрипторы

`Field<T>` — единица обмена с UI:

```rust
Field {
    value: Option<T>,          // из элемента или шаблона
    default_value: Option<T>,  // объявленный дефолт
    descriptor: AttrDescriptor,
}
```

`AttrDescriptor` — единственный источник правды о поле:

| Поле | Смысл |
|---|---|
| `name` | имя XML-атрибута |
| `selector` | путь элемента, который UI возвращает в мутацию |
| `attr_type` | `string`, `integer`, `float`, `boolean`, `stringArray`, `position` |
| `label`, `desc` | ключи локализации `модуль.поле` |
| `limit` | `min`, `max`, `fixed` (округление до целого) |
| `step` | шаг числового поля |
| `areas` | цветовые зоны |
| `options` | допустимые значения enum/множественного выбора |

UI не парсит `selector`: он передаёт его обратно в команду.

### Значения

Правила совпадают с исторической моделью:

* целое — `parseInt`-подобно: префикс цифр, знак, без мусора после;
* float — `parseFloat`-подобно, включая экспоненту;
* boolean — строго строка `true`;
* список — через запятую, элементы обрезаются, пустые отбрасываются;
* позиция — `(x; y; z)`, координаты через `;` или `,`.

При записи значения формат задан в одном месте — `game::value::format`:

| `FieldValue` | Текст атрибута |
|---|---|
| `String(строка)` | как есть, без разбора и переформатирования |
| `Number(f64)` | `String(number)`: `210`, `1.5`, `-0.25` |
| `Bool(bool)` | `true`/`false` |
| `List(Vec<String>)` | через запятую без пробелов |
| `Position(Position)` | `(x; y; z)` |
| `Null` | `None` — атрибут удаляется |

`FieldValue` — DTO Tauri-команды `set_field` и MCP-инструмента `sxmle_set_fields`
(adjacent-tag `{kind, value}`); оба адаптера приводят значение одним `format`,
поэтому одинаковый вход даёт одинаковый XML. `Documents::set_field` форматирует
значение и вызывает `set_attr`. Модуль `game::editable` использует для собранных
строк XML другое имя — `CollectedField`: это не DTO, а результат `collect`.

### Шаблоны `_templates`

`Templates` читает `_templates/<name>.xml`, поддерживает `Include`, цепочку `_template`
у элемента и предков, защиту от циклов (глубина 16). Если атрибута нет в элементе,
`AttrReader` берёт значение из шаблона; пустое значение считается отсутствующим.

## Хранилище (`sxmle-storage`)

### Zip

`ZipArchive` читает EOCD и central directory, затем потоково распаковывает записи.
Поддерживаются методы `stored` и `deflate`; проверяются CRC32 и размер.
Не поддерживаются (отказ при чтении): zip64, шифрование, другие методы. Архив с data descriptor
читается, но пересборка такого архива отклоняется до записи.

Обновление (`zip::update`):

1. читает central directory и сохраняет порядок записей;
2. изменённые файлы сжимает тем же методом, что был у записи;
3. неизменённые записи копирует сжатым потоком без пересжатия;
4. записи из `removed` исключает: так удаляются дубли одного пути с разными
   разделителями `/` и `\`, оставшиеся от прежних версий редактора;
5. новые записи добавляет в конец;
6. пишет новый central directory и EOCD;
7. синхронизирует временный файл и атомарно заменяет исходный.

Метаданные (метод, время DOS, версии, атрибуты, «сырые» имена с обратными слэшами)
сохраняются. Имена не нормализуются: сравнение `/` и `\` без учёта регистра,
замену записи под её именем из central directory и стиль новых записей делает
`sxmle-app::archive`.

### Файлы

`fs::write_atomic` пишет во временный `<path>.tmp`, делает `sync_all` и переименовывает.
При ошибке временный файл удаляется, целевой остаётся прежним.

### Распаковка `extract_selected`

`ZipArchive::extract_selected` отбирает записи фильтром и пишет их в целевой каталог.
Созданные каталоги запоминаются в `HashSet<PathBuf>`: `create_dir_all(dest)` вызывается
один раз до цикла, а для каждой записи — только если её родителя ещё нет в наборе.
На дереве игры это 617 вызовов вместо 10 483 (по одному на файл); состав файлов и байт
не меняется. Прогресс и отмена — прежние: колбэк вызывается после каждой записи,
`cancel` — перед ней.

## Сценарии (`sxmle-app`)

| Модуль | Ответственность |
|---|---|
| `paths` | режим данных, каталоги, json-файлы (включая `action-baselines.json`), URL сайта и релизов, смена режима |
| `action_baselines` | снимки пяти переключателей действий в `jsons/action-baselines.json` |
| `game` | `GameDirs`, `GameFiles`, приоритет DLC → мод → `classes`, ссылки `<файл>/<id>` на файлы модов (карта из `mods.json`), списки траков/прицепов/аддонов, кэш каталога аддонов (`OnceLock`), `UiDesc/region:default` и `ui_icon` для списков |
| `documents` | реестр `Documents` по модулям `documents/{types,registry,edit,text,pending,view,graph}`: `docId`, `revision`, `dirty`, индекс путей, raw-открытие без вида, сохранение/сброс, снимок действий и `reset_actions`, EPF-обёртки |
| `edit` | замена реального дерева XML: предел размера, `expectHash`, разбор и неизменность корня (`replace_tree`); общий сценарий адаптеров |
| `defaults` | выгрузка значений по умолчанию: формат v3 (значения полей и базовые действия траков), проверка метаданных и контрольных сумм, поиск по `archive_name` |
| `archive` | распаковка по спискам, обновление из каталога и по изменениям (`ArchiveChange`), атомарные бэкап и восстановление |
| `actions` | краны, прицепы, «Банан бандита»: правки сокетов и блокировок, снимок состояния |
| `epf` | формат `.epf` 4.0, чтение 3.0 и миграция, `collect_fields`/`apply_fields`, `merge`, `scan`/`scan_with`, `EpfScope` |
| `graph` | публичный путь `sxmle_app::graph` — тонкий шим; реализация в `documents::graph`: граф автомобиля, открытие связанных документов и установленных аддонов, `collect_vehicle`/`apply_vehicle` и batch-варианты, `SharedTracker` |
| `mods` | `mods.json` (`title` из `modio.json`), распаковка `.pak`, санитайзинг имён и уникальные каталоги (`entry_name`), синхронизация, PNG-превью из `ui/textures` |
| `texts` | `strings_<язык>.str` игры и модов, UTF-16LE |
| `lists` | избранное и изменённые файлы, атомарная запись, пакетные `replace_documents`/`mark_edited_many` |
| `perf` | no-op без фичи `perf-trace`: метки фаз массового обмена в stderr |
| `legacy` | поиск данных 1.4.0, чтение обёрнутых списков, слияние, перенос бэкапов |
| `reset` | сброс к первоначальному состоянию: удаление данных, бэкапов и json (включая снимки действий), новая конфигурация |
| `config` | `config.json`, дефолты, валидация языка |
| `updates` | сравнение версий, `version-info.json`, загрузка установщика/zip |
| `system` | открытие URL, файлов и каталогов программой по умолчанию через оболочку Windows, отложенный запуск после выхода (`run_after_exit`) |

Генератор выгрузки живёт в `sxmle-app` (`defaults::generate` и `bin/defaults.rs`): читает
чистый `initial.pak`, классифицирует записи по видам, собирает значения правилами
`editable::collect` и базовые действия траков, пишет `defaults.json.gz` формата v3.
Бин в поставку не входит; команда запуска — в [commands.md](commands.md).

### Списки файлов игры

`GameFiles::collect_vehicles` читает `GameData/UiDesc` и, если есть, `UiDesc/region:default`
(как редактор в `TruckTable`): из выбранного блока берутся `UiName` и `UiIcon328x458`.
В `VehicleFile` это поля `ui_name` и `ui_icon`; первое — ключ перевода названия,
второе — имя PNG-иконки 328×458 (для модов лежит в `ui/textures`, для остальных файлов
не используется). Без `region:default` читается сам `UiDesc`, поэтому имя в списке
совпадает с именем в редакторе.

### Реестр документов

`Documents` — `HashMap<docId, Document>`:

* открытие идемпотентно по пути: повторное открытие возвращает существующий документ;
* `docId` — `doc-1`, `doc-2`, ...;
* `revision` растёт при каждой успешной мутации и при сбросе с изменениями;
* `apply_defaults(doc_id, defaults, authoritative)` возвращает `DefaultsReport`: `total` —
  значения выгрузки для файла, `changed` — реально записанные; отсутствующие пути
  пропускаются, `revision` и `dirty` меняются только при `changed > 0`;
* `action_baseline(doc_id)` возвращает текущее состояние пяти переключателей из реального
  дерева (не эффективного вида);
* `reset_actions(doc_id, baseline)` возвращает действия к базовому состоянию и отдаёт
  `ActionResetReport { doc_id, revision, dirty, changed, skipped, has_baseline }`:
  отличающиеся переключатели правятся существующими `actions::set_*`, `revision` и `dirty`
  меняются один раз при `changed > 0`, `ActionError::SocketNotFound` попадает в `skipped`
  и не прерывает остальные;
* `dirty` ставится мутацией и снимается сохранением; `reset_document` перечитывает файл
  с диска, `reset_document_defaults` меняет значения в памяти; документ изменён только при `changed > 0`;
* `set_field(doc_id, revision, selector, attribute, &FieldValue)` — типизированная
  правка атрибута: форматирует значение `game::value::format` и вызывает `set_attr`.
  Этим путём идут Tauri-команда `set_field` и MCP `sxmle_set_fields`, поэтому формат
  значения у UI и MCP один; `set_attr`/`set_text` остаются внутренними методами;
* `write_text` проверяет предел размера и разбирает присланный XML
  (`parse_replacement`), `write_tree` применяет уже проверенное дерево; проверки
  `sxmle_write_file` (размер, `expectHash`, корень) живут в `sxmle_app::edit::replace_tree`;
* закрытие изменённого документа без `force` — ошибка `Conflict`;
* `open_at` принимает только путь внутри данных игры, DLC или мода;
* путь → `docId` хранится в индексе `HashMap<PathBuf, String>`: повторное открытие —
  O(1), `close`/`clear` обновляют и индекс, `is_open(путь)` отвечает без обхода реестра;
* `open_raw`/`open_at_raw` открывают документ **без** эффективного вида (предков и
  шаблонов): так работают связанные документы и аддоны массового обмена. `edit_raw`
  меняет реальное дерево и не пересобирает вид; если вид уже построен (документ открыт
  редактором), он пересобирается как у `edit`. `view()` у raw-документа — ошибка
  разработчика (debug assertion), `view_built()` показывает состояние.

Шаблоны кэшируются в `TemplateCache`: файл читается один раз, отсутствие тоже кэшируется,
смена каталога шаблонов сбрасывает кэш.

#### Модули `documents`

| Модуль | Содержимое |
|---|---|
| `types` | `DocumentKind` (с `folder()`), DTO (`DocumentInfo`, `MutationResult`, `DefaultsReport`, `SaveResult`, `SavedDocument`, `ActionResetReport`), `DocumentError`, учёт общих документов `SharedRecord`/`SharedTracker` и перевод `DocumentError` → `EpfError` |
| `pending` | `PendingEntry`, `PendingEntries` и доступ к ним из `Documents` |
| `registry` | `TemplateCache`, открытие/закрытие/список/`docId`, сохранение и сброс с диска, обмен профилями `export_epf`/`import_epf` |
| `edit` | мутации: атрибуты, текст, элементы, умолчания, действия, `current_value`/`current_text` |
| `text` | текст и хеши реального дерева, `WRITE_TEXT_LIMIT`, `read_text`/`hash`/`write_text`/`write_tree` |
| `view` | эффективный вид: `reload_view`/`rebuild_view` и `truck` |
| `graph` | граф автомобиля: `mod.rs` — `VehicleGraph`, `open_graph*` и связанные части, `collect.rs` — `collect_vehicle*`, `apply.rs` — `apply_vehicle*` |

Структуры `Document` и `Documents` с приватными полями остаются в `documents/mod.rs`:
соседние модули видят поля как потомки `documents`, снаружи — только методы. Публичные
пути `sxmle_app::documents::*` сохранены через `pub use`.

Направление зависимостей: `documents → {defaults, epf} → documents::types`;
`documents::graph` использует `epf` и `documents::types`, но не сам `documents`
как соседний модуль. DTO, `DocumentError`, `SharedRecord`/`SharedTracker` и перевод
`DocumentError` → `EpfError` живут в `types`; `types` импортируют `defaults`, `epf`,
`graph`, `editable`, `lists` и `changes`, а модули `documents` берут эти имена только
из `types`. Единственное исключение — вариант `DocumentError::Epf(EpfError)` и учёт
`SharedTracker`: `types` импортирует `epf::EpfError`/`epf::is_newer`.
Публичный путь `sxmle_app::graph` — тонкий шим (`pub use`) над `documents::graph`,
поэтому внешние импорты графа не меняются.

### Сохранение

`save` пишет `to_bytes_formatted(FormatPolicy::default())` в исходный путь документа
атомарной заменой; кодировка и BOM сохраняются. `save_with_bytes` делает то же и
возвращает `SavedDocument { info, bytes }`: сценарий сохранения передаёт байты в
пересборку архива и не перечитывает только что записанный файл. `save_all` сохраняет
только `dirty`-документы. Сам реестр архив не трогает: сценарий
`sxmle_app::save::SaveSession::run` после записи пересобирает `initial.pak` или
`.pak` мода по изменениям (`ArchiveChange`); при `force_rebuild = true` он обновляет
архивы и без правок — полной пересборкой каталога.

Журнал полей и метка «изменён» пишутся пакетно: `save_journal` собирает
`Vec<EditedDocument>` и вызывает `Library::replace_documents` один раз,
`mark_edited` — `Library::mark_edited_many`. Файл `edited-documents.json`/`edited.json`
не перезаписывается на каждый документ (это была квадратичная работа на больших пакетах).

### Граф автомобиля

Граф автомобиля живёт в `sxmle-app::documents::graph`: `mod.rs` — `VehicleGraph` и
открытие графа, `collect.rs` — сбор профиля, `apply.rs` — применение профиля.
Публичный путь `sxmle-app::graph` — тонкий шим, внешние импорты не меняются.
Граф открывает автомобиль целиком — основной файл, связанные документы по
сокетам и установленные аддоны; `epf` остаётся чистым форматом:

```rust
pub struct VehicleGraph {
    pub main: DocumentInfo,
    pub related: Vec<DocumentInfo>,
    pub addons: Vec<DocumentInfo>,
    /// Документы, которые трак упоминает, но открыть не удалось.
    pub missing: Vec<(DocumentKind, String)>,
    /// Документы, открытые именно этим построением графа.
    pub opened: Vec<String>,
}

pub fn open_graph(/* ... */) -> Result<VehicleGraph, DocumentError>;
pub fn open_graph_batch(/* ... */) -> Result<VehicleGraph, DocumentError>;
pub fn collect_vehicle(/* ... */) -> Result<CollectedVehicle, EpfError>;
pub fn collect_vehicle_batch(/* ... */) -> Result<CollectedVehicle, EpfError>;
pub fn apply_vehicle(/* ... */) -> Result<AppliedVehicle, EpfError>;
pub fn apply_vehicle_batch(/* ... */) -> Result<AppliedVehicle, EpfError>;
```

* `open_graph` ищет связанные так же, как редактор: `Type` сокетов `EngineSocket`,
  `GearboxSocket`, `SuspensionSocket`, `WinchUpgradeSocket` (значение поля или значение
  по умолчанию, имена через запятую) и `Type` каждого `CompatibleWheels`; одинаковые
  `(kind, name)` открываются один раз. Значение `<файл>/<id>` разрешается только в моде
  с этим идентификатором (`mods.json` → каталог `modsTemp`): файл открывается по пути,
  а не по имени. Ссылка на неустановленный мод молча пропускается и в `missing` не
  попадает — так же поступает игра. Аддоны — установленные из каталога
  `GameFiles::installed_addon_files`, через `Documents::open_at`; каталог аддонов
  строится один раз на `GameFiles`, а установленные типы берутся из реального дерева
  уже открытого трака (без повторного чтения файла). Признак `installed` прежний:
  наследованные через `_parent` сокеты не учитываются. Трак без сокетов аддонов
  каталог не открывает — ранний выход. Отсутствующий файл пропускается и попадает
  в `missing`; `related = false`/`addons = false` соответствующую часть не открывают.
* `open_graph_batch` — то же, но связанные документы и аддоны открываются без
  эффективного вида (`open_raw`/`open_at_raw`); `opened` позволяет закрыть только
  документы, открытые этим графом, без `documents.list()`.
* `collect_vehicle` собирает `EpfVehicle`: `data` — `epf::collect_fields` по правилам
  вида (только при `scope.main`), `actions` — прежний `collect_actions` (только для
  `Truck` и `scope.actions`), `exported_at = now_rfc3339()` у профиля и каждой записи.
  Для `related`/`addons` открывает нужную часть графа и пишет записи с
  `kind/name/dlc/mod/archiveName/exportedAt`; пустые записи не создаются. Закрывает
  только документы, которые открыл сам (`opened`): открытые в редакторе не трогает.
  Возвращает `CollectedVehicle { vehicle, missing_related, missing_addons }`.
  `collect_vehicle_batch` — вариант для массового экспорта: документы не закрывает,
  их закрывает команда одним `close_all` на любом исходе (общие документы читаются
  один раз на пакет).
* `apply_vehicle` применяет основной `data` (`apply_fields`, только разрешённые правила)
  и `actions`; при `scope.related`/`scope.addons` открывает часть графа цели,
  сопоставляет записи: сначала точный `kind + archiveName + mod`, затем единственный
  кандидат по `archiveName`, `name + mod` или `name`; неоднозначное совпадение
  пропускается (у файлов разных модов один и тот же относительный `archiveName`),
  считает `missingRelated`/`missingAddons`, а `SharedTracker` разрешает конфликты по
  `exportedAt`. Возвращает `AppliedVehicle { main, documents, reports, attributes,
  actions, skipped, related, addons, missing_related, missing_addons, shared, overridden,
  revision, dirty }`: `documents` — все затронутые документы для сохранения/закрытия,
  `reports` — изменённые из них. Сама документы не закрывает — это делает слой команд.
  `apply_vehicle_batch` применяет связанные/аддоны через `edit_raw` (без пересборки
  вида) и используется пакетным импортом; у документа, открытого редактором, вид
  пересобирается.
* `SharedTracker` — `BTreeMap<docId, (vehicleKey, Option<String>)>` на пакет: запись
  попадает в карту при любом совпадении (даже без изменения значений); более поздняя
  `exportedAt` применяется повторно (`overridden`), старая/равная/пустая пропускается
  (`shared`); при равных датах побеждает первое выбранное авто.
* `Documents::truck(doc_id)` читает модель `Truck` через эффективный вид; им пользуются и
  команда `document_truck`, и граф, чтобы не дублировать код. Batch-пути вызов
  `truck()` у related/addon не делают: вид у них не построен.

### Обмен `.epf`

`sxmle-app::epf`:

* `VERSION = "4.0"`, `LEGACY_VERSION = "3.0"`;
* `EpfScope { main, related, addons, actions }` — состав данных, по умолчанию все `true`,
  `any()` — есть что переносить; все сняты — `EpfError::EmptyScope`;
* `read(path)` — JSON 4.0 или 3.0 (конвертируется в профили без графа), иначе
  `EpfError::Version`; `read_optional(path)` — нет файла или неизвестная версия дают
  пустой 4.0 (экспорт заменяет файл), а битый JSON — ошибка: молча терять файл нельзя;
  `write_file(path, &EpfFile)` — атомарно;
* `merge(&mut EpfFile, EpfVehicle, EpfScope)` заменяет только выбранные разделы профиля,
  ищет его по ключу `name|isTrailer|dlc|mod`, схлопывает дубликаты ключа, чужие профили
  и их даты не трогает;
* `now_rfc3339()` — текущий момент UTC с точностью до секунды; `is_newer(candidate,
  current)` — сравнение дат: `None`/невалидная самая старая, равные не новее;
* `entry_key(&EpfInfo)` — ключ профиля, общий для сканирования, миграции и UI;
* `collect_fields(&XmlDocument, DocumentKind)` — редактируемые поля документа по
  `editable::collect`, сгруппированные в `SelectorData`;
* `apply_fields(&mut XmlDocument, DocumentKind, &SelectorData)` — применяет только
  разрешённые правилами атрибуты, возвращает `(применено, пропущено)`;
  нередактируемые, отсутствующие и нескалярные значения считаются пропущенными;
* `scan(&[PathBuf]) -> EpfScanReport` — читает файлы без открытия документов; ошибка
  одного файла не прерывает остальные, 3.0 даёт `related = addons = 0` и
  `exportedAt = null`, записи `info` дедуплицируются по ключу. `scan_with` отдаёт каждый
  успешно разобранный `EpfFile` вызывающему (кэш между `scan_epf` и импортом);
  `meta(path) -> Option<EpfMeta { len, modified }>` — метаданные для проверки
  актуальности кэша.

Перед записью `normalize_exported` фильтрует `data`/`related`/`addons` **экспортируемого**
профиля правилами `editable` и убирает пустые записи; чужие профили в том же файле не
переписываются (3.0-профили конвертируются структурно, 4.0-профили сохраняются как есть).
`read_optional` (экспорт) чужие профили не фильтрует, `read` (импорт) не фильтрует
ничего: импорт остаётся всеядным по формату, но применяет только редактируемые поля.

`Documents::export_epf(files, doc_id, path, scope)` собирает граф и сразу
дополняет/заменяет профиль в файле (`read_optional` → `merge` → `write_file`);
`Documents::import_epf(files, doc_id, path, scope, shared)` читает файл, находит точный
профиль и применяет его в памяти. Сбор/применение графа делает `documents::graph`,
реестр только держит документы и растит `revision` через `edit`. Импорт не пишет файл:
список сохраняет граф через [`SaveSession::run`](#сохранение-и-архивы-графа), редактор —
обычным сохранением. Старые `epf::export`/`epf::import` с обходом `walk_element` удалены.

### Базовые действия и снимки

Базовое состояние пяти переключателей трака (краны RU/US, прицепы скаут/обычный,
«Банан бандита») лежит в выгрузке значений по умолчанию (`Store::action`, ключ —
`archive_name`). Генератор снимает его с чистого архива для каждого трака основной игры
и DLC: у трака бывает один кран, оба или ни одного, поэтому по значениям полей это
состояние не восстановить. `reset_actions` сначала берёт запись из выгрузки; снимок
в `jsons/action-baselines.json` остаётся запасным вариантом для модов и файлов,
которых в выгрузке нет.

`action_baselines` хранит состояние пяти переключателей **модов** до первой правки
в 2.0.0. Формат — объект
`archive_name → ActionBaseline { craneRu, craneUs, trailerScout, trailerTruck, bandit }`;
`archive_name` — точный путь записи архива, поэтому снимки относятся к версии файлов игры.

`Baselines`:

* `load` читает файл; отсутствующий или битый JSON даёт пустой набор, ошибки нет;
* `remember` записывает снимок, только если его ещё нет: исходным считается состояние
  до первой правки, а не до текущей;
* `remove` удаляет запись, `clear` очищает набор; оба пишут файл атомарно, `clear`
  перезаписывает файл даже пустым набором (чтобы заменить битый).

Команды `set_crane`, `set_trailer` и `set_bandit_crane` перед мутацией вызывают
`remember_actions`: берут `archive_name` и `action_baseline` документа и пишут снимок.
Ошибка записи файла возвращается как `io`, и действие не применяется — иначе сброс
позже был бы невозможен.

Снимки очищаются (`AppState::clear_baselines`) после успешных `unpack_initial`,
`refresh_archive`, `restore_backup` и импорта 1.4.0 (при отмене импорта файлы не менялись,
снимки остаются): они относятся к прежней версии файлов. Базовые действия траков игры
от этого не теряются — они приходят из выгрузки. Программный сброс
(`sxmle_app::reset::reset`) удаляет `action-baselines.json` вместе с остальными `jsons`;
`AppState::reset` после этого перечитывает набор пустым.

### Действия с аддонами

`actions::set_crane`, `set_trailer` и `set_bandit_crane` правят реальное дерево трака:
имя аддона добавляется в `Names` сокета противоположного крана (прицепа), блокировки
`NamesBlock` и сдвиги `AddonsShift` этого сокета дублируются с новым именем, а при
снятии действия имя и сдвиги удаляются. Имя и сдвиг, которые уже есть, повторно не
добавляются: файл, правленный 1.4.0, остаётся без дублей.

«Банан бандита» — отдельная секция `AddonSockets` с сокетом `CraneKrs58Bandit`
(`Offset="(-1.25; 0; 0)"`, `ParentFrame="BoneAddonAttachment_cdt"`). Имя крана
записывается первым в `NamesBlock` сокета багажника `zikz605rTrunk`, на кадровый сокет
`ZikzFrameAddon` добавляется сдвиг `Offset="(-0.5; 0; 0)"`, а секция вставляется сразу
после секции с `ZikzFrameAddon` (запасной вариант — после первой секции `AddonSockets`,
последний — в конец `GameData`): так её ставила 1.4.0 и рабочий ручной рецепт. При
снятии удаляются сокет, имя из всех `NamesBlock` и все сдвиги крана. Секции
`AddonSockets` без сокетов удаляются до и после правки: пустая секция ничего не значит
и остаётся только следом прежних версий или повторных правок.

### Превью модов

`mods::preview(root, mod_name, texture)` читает PNG-иконку мода 328×458 из
`<root>/<мод>/ui/textures`: `root` — `modsTemp`, `mod_name` проверяется тем же
`is_valid_name`, что и при добавлении мода. `texture` — значение `UiIcon328x458`:
допускается один компонент пути (без `/`, `\`, `:`, `\0`, `.` и `..`), расширение `.png`
отбрасывается. Файл ищется по `file_stem` без учёта регистра с расширением `png` —
регистр в XML и на диске может расходиться. Возвращает байты PNG; `None` — каталога
или файла нет, имя некорректно, расширение не `.png` или файл больше 4 МиБ; ошибка
чтения существующего каталога/файла — `ModsError::Io`. DDS/TGA и файлы вне `ui/textures`
не читаются.

### Отложенный запуск (`system::run_after_exit`)

На Windows файл запускается отдельным `cmd.exe`: команда ждёт ≈2 с (`ping -n 3`) и затем
выполняет `start "" "<путь>"`; процесс создаётся с флагами `CREATE_NO_WINDOW` и
`CREATE_BREAKAWAY_FROM_JOB`, поэтому переживает выход редактора. `DETACHED_PROCESS`
не используется: вместе с ним Windows игнорирует `CREATE_NO_WINDOW`, и `ping`
открывает видимое окно консоли.
Ошибка запуска возвращается вызывающему, и приложение не закрывается. Вне Windows
отложенного запуска нет: используется обычный `run_file`.

## Tauri-слой

Правило потоков: команда, которая читает или пишет файловую систему, помечается
`#[tauri::command(async)]` — тело исполняется в пуле потоков Tauri, а не в главном,
сигнатуры и `State<'_, AppState>` при этом не меняются. Синхронной остаётся только
команда с дешёвым чтением из памяти (`list_documents`, `document_info`,
`state.mods().entries()`, `document_truck` и т. п.). По этому правилу в пул потоков
переведены `scan_epf`, `export_epf`, `game_texts`, `open_document`,
`open_addon_document`, `find_mods`, `mod_preview`: они читают `.epf`, строки, XML и
PNG или пишут `.epf`. `game_texts` берёт результат из кэша `AppState::game_texts`,
поэтому файлы строк читаются один раз на язык; снимок привязан к `GameRevision`
и перестраивается, когда файлы игры или модов изменились.

`src-tauri/src`:

* `commands/` — по файлу на группу команд; все регистрируются в `commands/mod.rs`;
* `state.rs` — `AppState` из трёх частей: `Arc<Workspace>` (`sxmle_app::workspace`:
  пути, конфигурация, документы, `Library`, `Mods`, `Baselines` — по мьютексу на
  хранилище), `Services` (`OperationControl`, `AiState`, `Arc<ArchiveService>`) и
  `Caches` (`GameTextsCache`, `NameIndexCache`, `EpfScanCache`). Публичные геттеры
  делегируют владельцу; для вызывающих доступ прежний (`Deref`/`DerefMut`), хотя
  возвращается `TrackedGuard`: `paths`, `config`, `library`, `mods`, `documents`,
  `baselines`, `operation`, `ai`, `game_texts`, `names`, `epf_cache`. Геттеры
  хранилищ возвращают `TrackedGuard` и проверяют порядок блокировок
  (см. «Порядок блокировок»).
  Замок архивных операций — `sxmle_app::locks::ArchiveService` в `Services`, а не
  глобальный `static`: команды берут его через `state.archive()`, а
  `spawn_blocking`-замыкания — через `state.archive_arc()`. `reset` передаёт
  сброс в `Workspace::reset`, затем очищает `epf_cache` и кэши игровых данных
  явными `clear` — это единственное такое место, потому что `Workspace::reset`
  удаляет файлы игры и увеличивает `GameRevision`;
  `clear_baselines` пишет файл через `Workspace`. `EpfScanCache` хранит разобранные
  `.epf`: они переживают шаг «сканирование → импорт», если размер и время изменения
  файла не поменялись; после импорта кэш очищается, ошибки чтения не кэшируются;
* `commands/operations.rs` — `ProgressThrottle` (интервал `PROGRESS_INTERVAL` = 100 мс):
  первое событие проходит, промежуточные — не чаще интервала, последнее
  (`current >= total`) — всегда; `emit_progress`/`cancel_operation` и событие
  `operation-progress`. Ограничитель применён во всех длительных сценариях распаковки,
  пересборки, сохранения, восстановления, синхронизации модов и импорта 1.4.0.
  В `OperationKind` добавлены `ImportEpf`/`ExportEpf`, оба отменяемые: отмена — до
  бэкапа/записи, после неё команда доводит операцию до конца. `ScanEpf` введён только
  для взаимного исключения с импортом: скан и пакетный импорт делят `EpfScanCache`,
  поэтому одновременный запуск даёт `conflict`. Операция не отменяется
  (`cancellable() == false`) и не эмитит `operation-progress` — окна прогресса у
  сканирования нет. Одиночный `export_epf` занимает `ExportEpf` — тот же вид, что
  пакетный `export_epf_many`, поэтому они не идут одновременно;
* `commands/documents.rs` — тонкий адаптер реестра документов: открытие, чтение
  сущностей, мутации (`set_field` — типизированное значение; команд `set_attr`/`set_text`
  больше нет, их внутренние методы `Documents::set_attr`/`set_text` остаются),
  `save_document`/`save_all_documents` (разбор
  аргументов, `SaveSession` и `run_save`); действия траков (краны, прицепы, «Банан
  бандита» и их сброс) вынесены в `commands/actions.rs`;
* `save_progress.rs` — Tauri-адаптер сценария сохранения: `TauriSaveProgress`
  реализует порт `SaveProgress` (прогресс и состояние архива — события
  `operation-progress`/`archive-status-changed`, записанные файлы — отпечатки в
  `WatcherState`, `Drop` → `clear_written`) и `run_save` (синхронный `run`
  сценария в `spawn_blocking`); `AppState` реализует `SaveGate`;
* `commands/epf.rs` — `scan_epf`, `import_epf` (`scope`, `save`), `export_epf`,
  `import_epf_many`, `export_epf_many`: тонкий слой над `sxmle-app::epf`/`graph`,
  операциями и `SaveSession`. `scan_epf` под охранником `OperationKind::ScanEpf`
  наполняет `EpfScanCache`, пакетный импорт
  забирает оттуда файлы и очищает кэш, пакетный экспорт не закрывает документы между
  автомобилями (`collect_vehicle_batch`) и делает `close_all` на любом исходе;
  фазы сценариев размечены `sxmle_app::perf`;
* `commands/app.rs` — `uninstall_app`: отклоняет удаление при идущей операции (`conflict`),
  скрывает окно, запускает деинсталлятор отложенно через `system::run_after_exit` и
  завершает процесс `std::process::exit(0)`; портативной сборке без `uninstall.exe` —
  `notFound`;
* `error.rs` — `CommandError` и `ErrorCode`, преобразования из доменных ошибок.
  Отмена — отдельный код: `ArchiveError::Cancelled` превращается в
  `ErrorCode::Cancelled` (сообщение «операция отменена»), а не во `Internal`; в MCP тот
  же случай даёт код `cancelled`, интерфейс показывает `errors.cancelled`;
* `defaults.rs` — обёртка над `sxmle-app::defaults`: `include_bytes!` ассета
  `assets/defaults.json.gz` (формат v3), `OnceLock<Store>`, `values`/`attributes`/
  `action`/`authoritative` по `DocumentInfo`. Битый или отсутствующий ассет — `None`:
  сброс даёт `total = 0`, интерфейс предупреждает, программа не падает;
* `watcher.rs` — `notify` за файлами открытых документов и событие
  `documents-changed`; причинное подавление своих записей: `remember_written`
  запоминает размер и CRC32, `clear_written` снимает отпечатки;
* `lib.rs` — `specta_builder()`, регистрация типов, событий и `invoke_handler`;
* `bin/typegen.rs` — запись `src/api/bindings.ts`.

### Кэши игровых данных

Кэши производных данных не сбрасываются списком вызовов: у них есть ревизия.
`Workspace` хранит `GameRevision` (`AtomicU64`): `game_revision()` читает её,
`bump_game_revision()` увеличивает. Ревизию увеличивают все места, которые
меняют файлы игры или модов: `unpack_initial`, `refresh_archive`,
`update_archive`, `restore_backup`, `add_mod`/`remove_mod`/`sync_mods`,
`legacy_import`, `recover_previous`, `save_config` при смене `initialPath` или
`useMods`, запись `.str`/`_templates` через `write_entry` и `reset`.

`GameTextsCache` и `NameIndexCache` (`src-tauri/src/state.rs`) держат под
мьютексом пару `(GameRevision, снимок)`: снимок отдаётся, только если ревизия
совпала, иначе строится заново (переводы — язык загружается снова, индекс —
`NameIndex::build`). Поэтому новый сценарий не может забыть очистку; явный
`clear` обоих кэшей остался только в `AppState::reset`.

Индекс имён для MCP строится общим `mcp::tools::name_index` и для чтения, и для
записи: он берёт текущую ревизию и `search::source_fingerprint` (каталоги игры,
`initial.pak`, список модов). Совпали ревизия и отпечаток — отдаётся снимок;
иначе индекс строится и запоминается вместе с ревизией. Так `write.rs` видит
новые имена без перезапуска, а изменения файлов в обход `AppState` ловит
отпечаток. Снимок переводов и индекс — листовые замки иерархии.

### Порядок блокировок

Данные состояния защищены несколькими независимыми мьютексами, поэтому порядок
их захвата фиксирован. Ранг задаёт `sxmle_app::locks::LockKind`, а `TrackedGuard`
вокруг `MutexGuard` проверяет его в debug-сборке. Замок берётся только сверху
вниз: держа замок ранга `N`, нельзя брать замок с рангом `<= N`, в том числе
повторно тот же вид.

| Ранг | Замок | Что защищает | Владелец |
|---|---|---|---|
| 1 | `ArchiveService` | тяжёлые операции с `.pak` и распакованными каталогами | `Services` → `Arc<ArchiveService>` |
| 2 | `documents` | реестр открытых документов и `pending`-записи | `Workspace` |
| 3 | `baselines` | снимки действий траков | `Workspace` |
| 4 | `library` | избранное, `edited.json`, журнал полей | `Workspace` |
| 5 | `mods` | установленные модификации | `Workspace` |
| — | `config` | конфигурация | `Workspace`; guard наружу не выдаётся |
| — | `texts`, `names`, `epf_cache` | производные снимки; тексты и индекс — по `GameRevision` | `Caches`; листовые |

Правила:

* Иерархия: `archive → documents → baselines → library → mods`. Цепочка
  `documents → library` разрешена: сохранение пишет журнал полей, пока реестр
  документов зажат; обратный порядок (`library → documents`) и любое движение
  снизу вверх запрещены.
* `config` в иерархию не входит: `config()` копирует значение и сразу отпускает
  мьютекс, `save_config` держит его только на время записи файла. Поэтому
  конфигурацию можно читать и писать под любым замком, а guard наружу не
  выдаётся — вызывающий не может удержать `config` и взять замок ниже.
* `OperationControl` — не мьютекс, а логическая аренда: `try_start` возвращает
  `OperationGuard`, который освобождается в `Drop`. Верхний уровень иерархии —
  «операция → архив»: сценарий сначала занимает `OperationKind`, затем берёт
  `ArchiveService`, а не наоборот.
* `AiState` не удерживается одновременно с данными: `reject_if_ai` вызывается
  до захвата документов (пока режим включён, мутации UI отклоняются), `ai.enter`
  и `ai.leave` выполняются без зажатых документов, `ai_exit` берёт
  `SaveSession` (а с ней `OperationGuard`) до `ai.leave`, выполняет сохранение и
  снимает режим, не отпуская операцию, а `SaveSession::run` не держит `AiState`.
  Право записи в точке эффекта проверяется билетом: его эпоха — `AtomicU64` в
  `AiState`, читается под замком документов **без** мьютекса `AiState`, поэтому
  направление `documents → ai` не возникает; расхождение эпохи означает отзыв или
  выход и отклоняет мутацию.
* `TrackedGuard` в debug-сборке регистрирует вход в thread-local реестре и при
  нарушении паникует с цепочкой зажатых замков («нарушен порядок блокировок:
  …»). В release проверки нет: обёртка не аллоцирует и стоит столько же,
  сколько `MutexGuard`; поле вида остаётся, потому что оно `Copy`. Повторный
  вход того же вида в потоке запрещён — реентерабельность не нужна, а
  `std::sync::Mutex` её всё равно не даёт.
* Стресс-тест `стресс_восемь_потоков_не_нарушают_порядок_замков`
  (`crates/app/src/workspace/tests.rs`) гоняет 8 потоков × 1250 итераций
  (`archive → documents → library`, `save_config`, чтения реестра) и проверяет
  отсутствие дедлока по общему таймауту 60 с и целостность
  `edited-documents.json`.

### Сохранение и архивы графа

Сценарий сохранения живёт в `sxmle-app::save` и не знает Tauri — это один код
для интерфейса и MCP (план 15, R1). `SaveSession<G: SaveGate>` — единственный
вход: `begin` захватывает операцию через `SaveGate` (Tauri реализует его на
`AppState`), `adopt` принимает уже занятую операцию другого вида (`ImportEpf`),
`run` выполняет сценарий и не потребляет сессию — охранник живёт до конца
команды. Забыть захват нельзя: тело сохранения приватно, а `SaveSession::begin` —
единственное место, где для сохранения вызывается `try_start`.

Побочные эффекты сценарий получает через порт `SaveProgress`: `progress` —
событие `operation-progress`, `archive_state` — `archive-status-changed`,
`documents_written` — пути и байты записанных документов. Tauri реализует порт
`TauriSaveProgress` (`save_progress.rs`): документы он передаёт в
`WatcherState::remember_written` (размер + CRC32, без чтения диска), а `Drop`
снимает отпечатки — на любом исходе, в том числе при ошибке архива. Тесты
сценария используют `RecordingProgress`.

`SaveSession::run` возвращает `SaveOutcome { saved, archives, pending_saved }`:
сохранённые документы, пересобранные архивы и имена записей очереди `pending`,
ушедших в пересборку. Он сохраняет перечисленные документы по фазам блокировок:

1. снимок очереди `pending` и фильтр `dirty`-документов — короткая фаза под
   `documents`, затем замок отпускается;
2. `ensure_initial_unchanged` — проверка отпечатка до записи (без замков);
   проверяются только грязные документы, чистый документ чужого мода проверку
   основного архива не включает и свой `.pak` не пересобирает;
3. `ensure_archives_writable` — архив, занятый игрой, не пишется;
4. снимки журнала полей по диску (под `documents`);
5. `documents.save_with_bytes` для грязных документов: запись на диск и байты
   для архива; **сразу после записи**, вне замков, — `progress.documents_written`;
6. `save_journal` (один пакет `replace_documents`, ключ — мод и путь записи) под
   `library` и `mark_edited_many`; метка «изменён» — только тракам/прицелам;
7. `update_archives`: цели — только записываемые документы; изменения
   группируются по `modName`, каждый затронутый архив (`initial.pak` или `.pak`
   мода) один раз обновляется **только своими записями** (`update_changed`, для
   основного — `update_changed_checked` с отпечатком). После пересборки `.pak`
   мода запись `mods.json` получает новый `size`/`crc32` (`refresh_mod_entries`),
   иначе следующая `sync_mods` распаковала бы мод заново. Пустой список изменений
   (например, `force` без правок) пересобирает каталог целиком прежним
   `update_from_dir`. На всё время пересборки берётся `ArchiveService::guard`, и
   **ни один замок `Workspace` не держится**: MCP-чтение документов не ждёт
   пересборку `.pak`;
8. очистка `pending` только после успешной пересборки. При отмене (`sxmle_discard`,
   `ai_revoke`, `ai_exit`) элемент очереди забирается, а его файл в `mainTemp`
   возвращается к исходным байтам (`PendingEntry.original`; при повторной правке они
   наследуются от прошлой записи, поэтому отмена ведёт к архиву, а не к предыдущей
   несохранённой версии). Отмена и отзыв берут `SaveSession` только как охранник
   операции: снимок `pending` в `run` не может разойтись с восстановленным файлом.

`force_rebuild = true` при пустых списках правок и `pending`-записей выполняет те
же проверки и полную пересборку каталога, возвращая пустой результат. Вызовы:
`save_document`, `save_all_documents` (`force_rebuild = force`), `ai_exit` (сессия
берётся **до** выхода из режима), `import_epf` и `import_epf_many` (через
`adopt`), MCP `sxmle_save` и ускорители с `save: true`. UI и MCP — равноправные
адаптеры одного сценария: `commands/documents.rs` и `mcp/tools/{write,accelerators}.rs`
только разбирают аргументы, вызывают `SaveSession`/`run_save` и переводят ошибки
(`SaveError` → `CommandError` или `ToolError`). Обойти сценарий нельзя: `try_start`
для сохранения есть только в `SaveSession::begin`. Публичные сигнатуры команд,
DTO и событий не менялись, поэтому `bindings.ts` остался прежним.

Одновременная запись UI и MCP исключена политикой AI-режима (см.
[limits.md](limits.md), [security.md](security.md)), а не общим мьютексом: пока
режим включён, мутирующие команды интерфейса получают `AiModeActive`. Поэтому
конкурентность проверяется только MCP ↔ MCP: второй `SaveSession::begin` во
время сохранения получает `Conflict` (`operationBusy` у агента).

### Подавление своих записей в watcher

Свои записи watcher отличает по содержимому, а не по времени. `remember_written`
считает отпечаток `WriteStamp { len, crc32 }` из байтов, которые сценарий уже
получил при записи, поэтому диск в момент сохранения не читается. Колбэк watcher
для каждого изменённого пути из `writes` читает файл и сравнивает размер и CRC32:
совпало — событие отбрасывается, отпечаток снимается; не совпало или файл не
читается — событие уходит в интерфейс (несовпавший отпечаток тоже снимается: он
описывает одну запись, а хранить его значило бы хэшировать файл на каждое
следующее внешнее событие). Хэшируются только пути из `writes`, то есть
документы, записанные сохранением. Ключи нормализованы (нижний регистр, прямые
слэши), как `pathKey` в UI: watcher и сохранение могут отдать путь в разном
регистре.

Отпечатки живут до конца пересборки архива: `Drop` для `TauriSaveProgress` вызывает
`clear_written` на любом исходе, потому что `Arc<dyn SaveProgress>` дропается после
сценария, в том числе при ошибке. Временных окон ожидания в интерфейсе
нет: событие внешней правки, пришедшее во время долгой пересборки, доходит до
таблицы, как только пересборка закончилась.

Для `SaveDocuments` прогресс пересборки идёт по записям (`total > 0`), как раньше;
для `ImportEpf` поштучный прогресс не шлётся (перед ним отправляется `ImportEpf 0/0`),
иначе `total > 0` вернул бы неуправляемую кнопку отмены. Пакетный импорт перед
`SaveSession::run` проверяет отпечаток (`ensure_initial_unchanged`) и делает
датированную копию `initial.pak` (если среди изменённых есть
документ основной игры/DLC) и `backups::prune`; модовые документы пишутся без копии.
Порядок «проверка архива → бэкап → запись» не даёт записать документы в изменившийся
архив.

Фазы сценария размечены `sxmle_app::perf` (`persist snapshots`, `persist save docs`,
`persist journal`, `persist edited`, `archive scan/CRC`, `zip rebuild`); под фичей
`perf-trace` они печатаются в stderr. `update_from_dir` сообщает `archive collect files`
и полный `archive scan/CRC` — по этим меткам видно, что даёт путь по изменениям.

Контракт описан в [ipc-contract.md](ipc-contract.md).

## Куда добавлять

| Изменение | Файлы |
|---|---|
| Новая сущность/поле | `domain/src/game/entities`, `attributes.rs`, `descriptor.rs` |
| Новая мутация XML | `domain/src/xml/selector.rs`, `app/src/documents/edit.rs`, команда в `commands/documents.rs` |
| Новый сценарий | `app/src/<модуль>.rs`, команда в `src-tauri/src/commands` |
| Обновить значения по умолчанию | Генератор `sxmle-app --bin defaults`, затем `src-tauri/assets/defaults.json.gz` (команда — в [commands.md](commands.md)) |
| Новый формат/правило zip | `storage/src/zip`, тесты в `zip/tests.rs` |
| Ошибка | `error.rs` + маппинг в `CommandError` |
