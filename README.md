<p align="center">
  <img src="docs/images/logo.png" width="112" height="112" alt="SnowRunner XML Editor">
</p>

<h1 align="center">SnowRunner XML Editor</h1>

<p align="center">
  Визуальный редактор XML-файлов SnowRunner: параметры автомобилей, прицепов и аддонов — таблицей,<br>
  без ручной правки XML. Сброс к значениям игры, импорт и экспорт, моды и MCP для ИИ-агентов.
</p>

<p align="center">
  <a href="https://github.com/VerZsuT/SnowRunner-XML-Editor-Desktop/releases/latest">
    <img src="https://img.shields.io/github/v/release/VerZsuT/SnowRunner-XML-Editor-Desktop?style=flat-square&label=release" alt="Последний релиз">
  </a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-0078d4?style=flat-square&logo=windows&logoColor=white" alt="Windows 10 и 11 x64">
  <img src="https://img.shields.io/badge/license-MIT-2ea44f?style=flat-square" alt="Лицензия MIT">
  <a href="https://tauri.app"><img src="https://img.shields.io/badge/Tauri-v2-24c8db?style=flat-square&logo=tauri&logoColor=white" alt="Tauri v2"></a>
</p>

![Список автомобилей](docs/images/list.jpg)

## Что это

Редактор распаковывает нужные файлы из `initial.pak` во временную папку, показывает параметры
таблицей и при сохранении собирает архив обратно. С версии 2.0.0 работает на Tauri (Rust) и
React: установщик около 7,5 МБ, для работы не нужен WinRAR.

- **Параметры таблицей.** Двигатели, коробки передач, подвески, колёса, лебёдки, топливо,
  разблокировка, содержимое аддонов и действия (краны, прицепы); подписи и значения на
  русском, английском, немецком и китайском.
- **Импорт, экспорт и сброс.** Один автомобиль или все сразу в `.epf`; сброс к значениям игры
  для поля, группы или файла.
- **Обновление игры.** После замены `initial.pak` редактор находит свои изменения и
  восстанавливает параметры: можно оставить «мои» или игровые значения, есть предпросмотр
  и отмена.
- **Моды.** Свои `.pak`, картинки и переводы; синхронизация, избранное и метка изменённого.
  В списке — названия из `modio.json` и «Выбрать все», а в `Type` можно записать ссылку на файл
  чужого мода: `<файл>/<id>`.
- **Данные под защитой.** Бэкапы, проверка целостности архива, атомарная запись; игра должна
  быть закрыта, иначе сохранение честно откажет.
- **MCP для ИИ-агентов.** Агент находит файл по словам, читает и правит параметры через ядро,
  а сохранение собирает архив штатным путём.

![Таблица параметров](docs/images/editor.jpg)

## Установка

| Сборка | Файл | Данные |
|---|---|---|
| Установщик (рекомендуется) | `SnowRunnerXMLEditor.exe` | `%APPDATA%\SnowRunner XML Editor` |
| Портативная | `SnowRunnerXMLEditor.zip` | папка `data` рядом с `.exe`, если есть `portable.txt` |

Скачать — [последний релиз](https://github.com/VerZsuT/SnowRunner-XML-Editor-Desktop/releases/latest)
или со [страницы загрузки](https://verzsut.github.io/SnowRunner-XML-Editor-Desktop/). Нужны
Windows 10 или 11 (x64) и WebView2: на Windows 11 он уже установлен, на Windows 10 установщик
поставит его сам при доступе в интернет. Программа запрашивает у системы права администратора
(UAC) при запуске: без них запись `initial.pak` игры, установленной в `Program Files`, может
быть запрещена. Отказ закрывает диалог, но не редактор — он просто работает без прав. Подъём
прав выключается в настройках.

### Переход с 1.4.0

- При первом запуске 2.0.0 находит установленную или портативную 1.4.0 и предлагает перенос
  данных с предпросмотром: путь к игре, избранное, изменённые файлы, моды, бэкапы.
- Установщик данные 1.4.0 не переносит. Для портативной 1.4.0 в релизе лежит переходный
  `SnowRunnerXMLEditor.rar`: старый апдейтер скачивает его сам.
- Не удаляйте 1.4.0 её деинсталлятором до переноса: он удаляет `resources` вместе с данными.
  Сначала перенос, потом удаление.

## ИИ-агенты (MCP)

Редактор умеет работать MCP-сервером: Claude Desktop, Cursor, VS Code, Codex и другие клиенты
находят файл по словам пользователя («анк», «топливный бак», «момент»), читают и правят
параметры через ядро редактора. Одно совпадение используется, несколько — агент получает
`ambiguous` и обязан спросить; запись по приблизительному имени запрещена.

Включение: **Настройки → «MCP-сервер для ИИ-агентов»** → перезапуск, затем **AI → Режим AI**:
там статус, путь к exe и готовая конфигурация клиента — путь подставьте свой.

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

Запись включает человек: «Войти в режим AI» создаёт бэкап архива и блокирует интерфейс, пока
агент правит файлы. Каждая правка возвращает `docId`, `revision`, `changed`, `hash`,
`before`/`after` и подсказку следующего шага, а не пустой `{ok: true}`.

Подробности — [страница «AI-агенты»](https://verzsut.github.io/SnowRunner-XML-Editor-Desktop/ai-agents.html),
безопасность и остаточные риски — [docs/security.md](docs/security.md).

## Разработка

Нужны Node.js 24+ и Rust (stable).

```powershell
npm i                 # зависимости
npm run tauri:dev     # запуск в режиме разработки
npm run tauri:build   # установщик NSIS
```

Проверки: `npm run check`, `npm run lint`, `npm test`, затем
`cargo test`, `cargo clippy` и `cargo fmt` с `--manifest-path src-tauri/Cargo.toml`.
zustand хранит только состояние интерфейса; данные игры, документы и конфигурация живут в Rust.

<details>
<summary>Структура проекта</summary>

```text
/src                     интерфейс (React + antd)
   /api                   команды ядра и сгенерированные типы
   /components            общие компоненты
   /images                картинки игры и иконки
   /pages                 экраны: списки, редактор, настройка, ИИ
   /styles                глобальные стили
   /tests                 тесты (Vitest + Testing Library)
   /utilities             локализация и форматирование строк
/src-tauri               ядро (Rust + Tauri)
   /crates/domain         XML и модели игры
   /crates/storage        файлы, ZIP, атомарная запись
   /crates/app            документы, архив, моды, конфигурация, обновления
   /src                   команды Tauri
   tauri.conf.json        окно, сборка, установщик
```

</details>

## Документация

- [docs/README.md](docs/README.md) — карта документации для разработчика.
- [docs/changelog.md](docs/changelog.md) — изменения по версиям.
- [docs/limits.md](docs/limits.md) — известные ограничения.
- [site/](site/) — страница загрузки и страница про ИИ-агентов.

## Лицензия

[MIT](LICENSE).
