---
name: sxmle-memory
description: Память проекта SXMLE через Memorix — привязка MCP-сервера к корню репозитория, Memory Autopilot brief, что и как хранить (решения, грабли, причины) и как закрывать задачу. Использовать в начале нетривиальной задачи, при продолжении прошлой работы и перед сохранением вывода, который не выводится из кода.
---

# Память проекта (Memorix)

## Привязка — до любого чтения памяти

MCP-сервер `memorix serve` запускается из домашнего каталога, поэтому без привязки
project-scoped инструменты отвечают `No git project could be resolved from "C:\Users\sacha"`.
Один раз за сессию:

```
memorix_session_start({ projectRoot: "D:\\Projects\\SXMLE" })
```

Признак успеха — `Binding: resolved via explicit-project-root`. Если пришло
`database is locked` — это транзиентная блокировка SQLite при нескольких открытых сессиях,
повтори вызов один раз.

## Brief

Для нетривиальной задачи — `memorix_project_context` с формулировкой пользователя, до чтения
`docs/` и исходников. Brief — граница поиска: `memorix_search`/`memorix_detail` только когда в
нём нет нужного факта (в MCP назови этот факт в `purpose`).

Если MCP недоступен, ровно одна CLI-команда из корня проекта:

```powershell
memorix context "<задача>" --cwd D:\Projects\SXMLE --fallback --brief-json
memorix resume "<задача>" --cwd D:\Projects\SXMLE --fallback --brief-json   # продолжение прошлой работы
```

Пустой `.memorix`/отсутствие файлов памяти не доказывает, что памяти нет.

## Хранить

Только то, чего нет в `docs/` и коде: принятые решения, грабли, причины и отклонённые
варианты. Содержимое файлов, структура модулей и команды из `docs/commands.md` уже в git —
это не память.

| Что | `type` | `entityName` | пример `topicKey` |
|---|---|---|---|
| Инвариант или граница слоёв | `decision` | `sxmle-storage`, `sxmle-app`, `sxmle-domain` | `sxmle/archive/atomic-write` |
| Найденная и исправленная ошибка | `problem-solution` | `sxmle-app`, `web` | `sxmle/tauri/single-instance` |
| Неочевидная ловушка сборки/тестов/окружения | `gotcha` | `build`, `tauri-shell` | `sxmle/build/generate-context-dist` |
| Изменение конфигурации или зависимости | `what-changed` | `build`, `web` | `sxmle/build/toolchain` |
| Спор с выводом | `trade-off` | по модулю | `sxmle/archive/unknown-structure` |

- `topicKey` — стабильный, `sxmle/<область>/<тема>`: повторный store с тем же ключом обновляет
  запись вместо дубликата.
- `filesModified` — реальные пути из правки; текст — по-русски, заголовок 5–10 слов.
- «Почему так» — `memorix_store_reasoning` (альтернативы, риски, ожидаемый результат).
- Устойчивый факт о пользователе (роль, язык, предпочтения) — `entityName: "user-profile"`,
  `visibility: "personal"`.

Не хранить: содержимое `docs/`, списки файлов, шаги GUI-проверки из `AGENTS.md`, значения из
`.env`, тривиальные команды, пересказ diff.

## Закрытие

- Задача решена или запись устарела — `memorix_resolve` по id: иначе brief пухнет.
- Многошаговая работа — `memorix_continuity start`, `taskId` передавать в
  `memorix_project_context`; статусы проверок фиксировать там, а не отдельными воспоминаниями.
- Конец сессии — `memorix_session_end` с блоками Goal / Discoveries / Accomplished / Relevant Files.

## Границы

- Сессия SXMLE привязана к `D:\Projects\SXMLE`; MCP-сервер общий для всех проектов DSH, поэтому
  привязку делай в каждой новой сессии, а не один раз на машину.
- Память — утверждение о прошлом: имя файла или флага из записи проверь по текущему коду.
- Для read-only задач ничего не сохранять без явной просьбы.
