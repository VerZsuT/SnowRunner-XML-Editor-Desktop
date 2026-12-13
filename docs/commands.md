# Команды

Все команды выполняются из корня репозитория, если не указано иное.
Оболочка по умолчанию — PowerShell; для cmd даны отдельные примеры.

## Требования

| Компонент | Версия / примечание |
|---|---|
| Node.js | 24.x (как в CI); поддерживается актуальный LTS |
| Rust | stable, `rust-version = 1.94` |
| Tauri CLI | ставится как devDependency, отдельно не нужен |
| Windows | 10/11 x64, WebView2 |
| MSVC | Build Tools для Rust/Tauri |

Проверка окружения:

```powershell
node --version
npm --version
rustc --version
cargo --version
npx tauri --version
```

## Установка

```powershell
npm ci
```

`npm ci` воспроизводит `package-lock.json`; `npm i` допустим для локальной разработки,
но меняет lock-файл.

## Разработка

```powershell
npm run tauri:dev
```

Запускает Vite на `http://127.0.0.1:1420` и окно Tauri. Это основной режим разработки.

```powershell
npm run dev
```

Только Vite-сервер. Отдельным приложением не является: UI вызывает Tauri-команды,
которых в обычном браузере нет. Используйте для проверки вёрстки или вместе с `tauri:dev`.

## Сборка

```powershell
npm run build
```

Последовательно: `typegen` → `tsc --noEmit` → `vite build` в `dist/`.

```powershell
npm run tauri:build
```

Собирает release-бинарник и установщик NSIS. Результаты:

* `src-tauri/target/release/SnowRunnerXMLEditor.exe`;
* `src-tauri/target/release/bundle/nsis/SnowRunnerXMLEditor_<версия>_x64-setup.exe`.

`cargo build` даёт только `sxmle.exe`: имя `SnowRunnerXMLEditor.exe` присваивает Tauri CLI.
Поэтому окно, запущенное после `cargo build`, остаётся прежним, и правка интерфейса в нём
не видна. Для проверки UI пересобери бинарник без установщика (несколько секунд) и сверь
время файла:

```powershell
npx tauri build --no-bundle
(Get-Item src-tauri/target/release/SnowRunnerXMLEditor.exe).LastWriteTime
(Get-Item (Get-Process SnowRunnerXMLEditor).Path).LastWriteTime
```

Последняя команда показывает сборку, которая реально запущена: при работающем экземпляре
новый запуск лишь фокусирует его окно (single instance), поэтому старую программу нужно
закрыть до проверки.

Размер поставки: в `[profile.release]` стоит `opt-level = "s"` — exe 16.4 МБ вместо
19.6 МБ при `opt-level = 3`. Горячие крейты массового обмена (`sxmle-app`,
`sxmle-domain`, `sxmle-storage`) переопределены на `opt-level = 3` (план 13, §5.1):
это ускоряет zip/XML/JSON без глобального роста exe. Релизный пакет собирается ещё
меньше, с LTO и одним codegen-unit (14.9 МБ):

```powershell
$env:CARGO_PROFILE_RELEASE_LTO = 'fat'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '1'
npm run tauri:build
```

LTO замедляет пересборку exe до нескольких минут, поэтому по умолчанию он выключен:
локальная проверка собранного окна через `win_gui` должна оставаться быстрой.
Если глобальный `opt-level = "s"` станет заметно замедлять другие тяжёлые операции,
его можно поднять до `3`: замер «до/после» — `epf_perf`, см. раздел «Замеры».

Портативный архив вручную:

```powershell
New-Item -ItemType Directory -Force portable | Out-Null
Copy-Item src-tauri/target/release/SnowRunnerXMLEditor.exe portable/
New-Item -ItemType File -Force portable/portable.txt | Out-Null
Compress-Archive -Path portable/* -DestinationPath SnowRunnerXMLEditor.zip
```

## Типы для интерфейса

```powershell
npm run typegen
```

Запускает `cargo run --features typegen --bin typegen` и перезаписывает
`src/api/bindings.ts`. Проверка расхождения, как в CI:

```powershell
npm run typegen
git diff --exit-code src/api/bindings.ts
```

Список Tauri-команд, DTO и событий (включая `reset_actions`, `mod_preview`,
`cancel_operation`, `backups_list` и изменённые сигнатуры) — в [ipc-contract.md](ipc-contract.md).
Набор npm-скриптов не менялся: новые команды попадают в `bindings.ts` тем же
`npm run typegen`, отдельной команды для них нет.

## Значения по умолчанию

Выгрузка значений игры (формат v3: значения полей и базовые действия траков) встроена
в бинарник (`src-tauri/assets/defaults.json.gz`).
Её собирает офлайн-генератор `sxmle-app` из **чистого** `initial.pak` последней версии игры;
других параметров нет, версия игры не принимается:

```powershell
cargo run --manifest-path src-tauri/Cargo.toml -p sxmle-app --bin defaults -- `
  --archive initialpak/initial_original_latest.pak `
  --out src-tauri/assets/defaults.json.gz
```

Генератор печатает `meta`, число базовых действий, разбивку по видам, число пропущенных
одиночных колёс и правила без значений; при ошибке возвращает ненулевой код. Бин в поставку
и установщик не входит.
`initialpak/` в git нет: архив берётся локально, чистый, не пересобранный редактором.
После изменения DTO команд (`DefaultsReport` и др.) пересоберите типы:

```powershell
npm run typegen
```

## Проверки

```powershell
npm run check      # tsc --noEmit
npm run lint       # oxlint src
npm run lint:fix   # oxlint src --fix
npm test           # vitest run
```

Точечные тесты:

```powershell
npx vitest run src/tests/pages/editor.test.tsx
npx vitest run --project node
npx vitest run --project jsdom
npm run test:coverage
```

## Rust

`cargo check`/`cargo test` требуют собранного `dist`: `generate_context!` встраивает фронтенд.

```powershell
npm run build
cargo check --manifest-path src-tauri/Cargo.toml -p sxmle --all-targets
cargo test --manifest-path src-tauri/Cargo.toml --workspace --all-targets
cargo test --manifest-path src-tauri/Cargo.toml -p sxmle-domain
cargo test --manifest-path src-tauri/Cargo.toml -p sxmle-storage
cargo test --manifest-path src-tauri/Cargo.toml -p sxmle-app
cargo test --manifest-path src-tauri/Cargo.toml -p sxmle-domain --test xml_core
cargo clippy --manifest-path src-tauri/Cargo.toml --workspace --all-targets -- -D warnings
cargo fmt --manifest-path src-tauri/Cargo.toml --check
cargo fmt --manifest-path src-tauri/Cargo.toml
```

`--manifest-path` нужен при запуске из корня; из каталога `src-tauri` его можно опустить.

## MCP-сервер и режим AI

MCP-сервер выключен по умолчанию. Порядок включения:

1. **Настройки → «MCP-сервер для ИИ-агентов»** — поставить галочку, согласиться на
   перезапуск (или перезапустить позже вручную).
2. Открыть **AI → Режим AI**: там статус, путь к exe и готовый JSON для клиента.
3. Вставить конфигурацию в клиент, перезапустить клиент.

Пока галочка не включена, канал не создаётся и клиент получает `mcpDisabled`.
Смена флага применяется только после перезапуска программы.

### Запуск моста вручную

MCP-клиент сам запускает тот же exe с аргументом `--mcp`:

```powershell
& "C:\Program Files\SnowRunner XML Editor\SnowRunnerXMLEditor.exe" --mcp
```

В этом режиме сам мост окно не открывает: протокол идёт по stdio, а сообщения — в stderr.
Мост работает и без запущенного редактора: `initialize` и `tools/list` отвечают. Первый
`tools/call` запускает тот же exe без `--mcp`, ждёт канал до 20 секунд и выполняет
инструмент. Если редактор не открылся (или MCP в нём выключен), приходит
`appUnavailable`; следующий вызов переподключается без перезапуска клиента.

### Конфигурации клиентов

Путь к exe берите с экрана AI («Скопировать конфигурацию»): он зависит от установки.
В примерах ниже замените его на свой.

**Claude Desktop** — `%APPDATA%\Claude\claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "sxmle": {
      "command": "C:\\Program Files\\SnowRunner XML Editor\\SnowRunnerXMLEditor.exe",
      "args": ["--mcp"]
    }
  }
}
```

**Cursor** — `.cursor/mcp.json` в проекте или глобальный `~/.cursor/mcp.json`:

```json
{
  "mcpServers": {
    "sxmle": {
      "command": "C:\\Program Files\\SnowRunner XML Editor\\SnowRunnerXMLEditor.exe",
      "args": ["--mcp"]
    }
  }
}
```

**VS Code** — `.vscode/mcp.json`:

```json
{
  "servers": {
    "sxmle": {
      "type": "stdio",
      "command": "C:\\Program Files\\SnowRunner XML Editor\\SnowRunnerXMLEditor.exe",
      "args": ["--mcp"]
    }
  }
}
```

**Codex** — `~/.codex/config.toml` (у Codex конфигурация TOML, не JSON):

```toml
[mcp_servers.sxmle]
command = 'C:\Program Files\SnowRunner XML Editor\SnowRunnerXMLEditor.exe'
args = ["--mcp"]
```

Для портативной сборки путь — к exe в распакованном архиве. Две копии программы
(портативная и установленная) различаются каталогом данных: имя канала включает его хеш,
поэтому клиент должен запускать exe той копии, с которой работает пользователь.

### Диагностика

| Симптом | Причина | Что делать |
|---|---|---|
| `[mcpDisabled]` | Галочка MCP выключена (или программа не перезапущена после включения) | Включить в настройках и перезапустить программу |
| `[appUnavailable]` | Редактор не запустился за отведённое время, закрылся или в нём выключен MCP | Проверить, что программа запускается; включить MCP и перезапустить её; клиент переподключится при следующем вызове |
| Клиент не видит сервер, `tools/list` пуст | Мост не стартует: неверный путь к exe, права, антивирус | Проверить путь; запустить exe с `--mcp` вручную и посмотреть stderr; добавить в исключения антивируса |
| Клиент не подключается, программа запущена | Клиент запущен от администратора, а программа — без прав (или наоборот) | Запустить оба процесса с одинаковыми правами |
| Клиент видит чужие данные / не видит архив | Запущен exe другой копии (портативная vs установленная) | Использовать путь к exe из настроек той копии, которая открыта |
| Инструмент записи возвращает `[aiModeRequired]` | Режим AI не включён | Попросить пользователя нажать «Войти в режим AI» или запросить доступ инструментом |

Проверить, что канал создан (Windows PowerShell):

```powershell
[System.IO.Directory]::GetFiles('\\.\pipe\') | Where-Object { $_ -like '*sxmle*' }
```

Проверить ответ сервера без клиента (stdout — JSON-RPC, stderr — сообщения):

```powershell
$exe = 'C:\Program Files\SnowRunner XML Editor\SnowRunnerXMLEditor.exe'
'{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"diag","version":"1.0"}}}' |
  & $exe --mcp
```

Журнал вызовов, подключённые клиенты и выданные разрешения видны в **AI → Режим AI**;
там же кнопки «Войти»/«Выйти» и «Забрать» для разрешений. Запрос доступа агента
показывается диалогом с кнопками «Разрешить»/«Отклонить» и галочкой «Больше не
спрашивать» (для чтения она расширяет разрешение до любых записей, для записи — только
перечисленные).

### Гайд: извлечение `guide.pdf` в ассет

Официальный `guide.pdf` (4,3 МБ, английский) лежит в корне репозитория **вне git** и
временный. Гайд встраивается в бинарник как `src-tauri/assets/guide.json.gz`; в
поставку и репозиторий PDF не входит.

1. Положить `guide.pdf` в корень репозитория.
2. Один раз прогнать скрипт извлечения. Ему нужен `pdfjs-dist`; чтобы не менять
   `package.json`, зависимость ставится во временный каталог:

   ```powershell
   $dir = Join-Path $env:TEMP 'sxmle-guide'
   npm i --no-save pdfjs-dist --prefix $dir
   node scripts/guide-extract.mjs
   ```

   Скрипт читает `guide.pdf` из корня репозитория, перезаписывает
   `src-tauri/assets/guide.json.gz` и печатает статистику (число разделов, размер ассета,
   число частей). Он раскладывает гайд по закладкам PDF; если закладок нет, завершается
   ошибкой — тогда нужно OCR (Tesseract) или ручное оглавление. Если задать
   `PDFJS_DIR`, скрипт возьмёт `pdfjs-dist` из указанного каталога.
3. Проверить ассет: все `id` уникальны, у каждого раздела непустой текст, оглавление
   совпадает с числом разделов, размер ассета разумный (скрипт проверяет первые два
   условия сам).
4. Удалить `guide.pdf` из рабочей копии и убедиться, что он не попал в git:

   ```powershell
   Remove-Item guide.pdf
   git status --short
   ```

Собственные главы API (`start`, `api-*`, английский) живут строками в
`src-tauri/src/mcp/guide_app.rs`, ставятся первыми и повторным извлечением не затираются.

## Замеры массового обмена `.epf`

Игнорируемые тесты на локальной фикстуре; в CI не входят:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml -p sxmle-app --release --test epf_perf -- --ignored --nocapture
cargo test --manifest-path src-tauri/Cargo.toml -p sxmle-app --test unpack_perf -- --ignored --nocapture
```

Фазы сценариев (`scan`, `apply`, `backup`, `snapshots`, `save docs`, `journal`,
`archive scan/CRC`, `zip rebuild`, `export collect`, `export merge/write`) печатаются
с фичей `perf-trace`: `cargo test --manifest-path src-tauri/Cargo.toml -p sxmle-app --features perf-trace -- --nocapture`
или `cargo run --manifest-path src-tauri/Cargo.toml --features perf-trace`. Без фичи
вызовы трассировки — no-op; публичные DTO и поведение не меняются.

## Полный прогон, как в CI

```powershell
npm ci
npm run check
npm run lint
npm test

npx vite build
cargo run --manifest-path src-tauri/Cargo.toml --features typegen --bin typegen
git diff --exit-code src/api/bindings.ts

cargo test --manifest-path src-tauri/Cargo.toml --workspace --all-targets
cargo clippy --manifest-path src-tauri/Cargo.toml --workspace --all-targets -- -D warnings
cargo fmt --manifest-path src-tauri/Cargo.toml --check
```

## Релиз и сайт

Сборка артефактов с именами, которые ждёт автообновление:

```powershell
# LTO и один кодоген-юнит — как в CI: exe и установщик меньше примерно на 1,5 МБ
$env:CARGO_PROFILE_RELEASE_LTO = 'fat'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '1'
npm run tauri:build

New-Item -ItemType Directory -Force release | Out-Null
# В bundle/nsis остаются установщики прежних версий: брать файл текущей версии, а не *.exe
$version = (Get-Content src-tauri/tauri.conf.json -Raw | ConvertFrom-Json).version
Copy-Item ("src-tauri/target/release/bundle/nsis/SnowRunnerXMLEditor_{0}_x64-setup.exe" -f $version) release/SnowRunnerXMLEditor.exe

New-Item -ItemType Directory -Force portable | Out-Null
Copy-Item src-tauri/target/release/SnowRunnerXMLEditor.exe portable/
New-Item -ItemType File -Force portable/portable.txt | Out-Null
Compress-Archive -Path portable/* -DestinationPath release/SnowRunnerXMLEditor.zip
```

Переходный `.rar` для портативной 1.4.0 собирается из тех же двух файлов: `Rar.exe` из
установленного WinRAR (путь — по месту установки), запуск из `portable`, чтобы файлы лежали
в корне архива: `Rar.exe a -m5 ..\release\SnowRunnerXMLEditor.rar SnowRunnerXMLEditor.exe portable.txt`.
`SHA256SUMS.txt` — по строке на файл: хеш и имя через два пробела, для `.exe`, `.zip` и
`.rar`, с переводами строк CRLF; в тексте релиза их дублирует блок «Контрольные суммы».

Проверка и публикация через GitHub CLI (после `gh auth login`):

```powershell
gh auth status
gh release view v2.0.0
gh release upload v2.0.0 release/SnowRunnerXMLEditor.exe release/SnowRunnerXMLEditor.zip --clobber
```

GitHub Pages публикуется workflow `.github/workflows/pages.yml` из `site/`
(**Settings → Pages → Source: GitHub Actions**). Режим включается один раз:

```powershell
gh api --method PUT repos/VerZsuT/SnowRunner-XML-Editor-Desktop/pages -f build_type=workflow
```

Проверка:

```powershell
gh run list --workflow Pages --limit 3
gh api repos/VerZsuT/SnowRunner-XML-Editor-Desktop/pages --jq '.status'
Invoke-WebRequest https://verzsut.github.io/SnowRunner-XML-Editor-Desktop/version-info.json
```

`docs/` на сайт не публикуется.

Порядок релиза: сначала файлы в GitHub Releases, затем `site/version-info.json` на новую версию.
Иначе автообновление получит 404.

## Диагностика

```powershell
# данные приложения
Get-ChildItem "$env:APPDATA\SnowRunner XML Editor" -Force

# процессы
Get-Process SnowRunnerXMLEditor -ErrorAction SilentlyContinue

# остановить зависший экземпляр
Stop-Process -Name SnowRunnerXMLEditor -Force

# хеш артефакта
Get-FileHash release/SnowRunnerXMLEditor.exe -Algorithm SHA256

# запустить собранный exe
Start-Process src-tauri/target/release/SnowRunnerXMLEditor.exe
```

cmd-эквиваленты:

```cmd
where node
where cargo
rmdir /s /q dist
tasklist | findstr SnowRunner
taskkill /IM SnowRunnerXMLEditor.exe /F
```

## Чего нет

* `npm run start`, `npm run make`, `npm run package` — команды Electron 1.x, удалены.
* Отдельной команды `npm run server` нет: фронтенд обслуживает Vite/Tauri.
* Файла `.env.example` нет: переменные старой архитектуры (`DEV_*`,
  `DISABLE_UNPACK_OPTIMIZER`, `FORCE_DEVTOOLS`, `DEBUG_ARCHIVER`) нигде не читаются.
