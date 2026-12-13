---
name: sxmle-tauri-command
description: Добавление или изменение команды Tauri в SXMLE — сценарий в sxmle-app, specta-команда, регистрация, typegen, TS-обёртка, тесты и docs/ipc-contract.md. Использовать при задачах про команды, DTO, события или IPC.
---

# Новая или изменённая команда Tauri

Рецепт — `docs/development.md` («Новая команда»); контракт и DTO — `docs/ipc-contract.md`.

1. Сценарий в `sxmle-app` (или `domain`/`storage`) с `Result`; Tauri-команда остаётся тонкой.
2. `#[tauri::command]` + `#[specta::specta]` в `src-tauri/src/commands/<группа>.rs`.
3. Регистрация в `src-tauri/src/commands/mod.rs`.
4. Новый DTO — `specta_builder().typ::<T>()` в `src-tauri/src/lib.rs`.
5. `npm run typegen` — пересобрать `src/api/bindings.ts`; вручную не править.
6. Обёртка в `src/api/*`; fallible-вызовы — через `call()`.
7. Rust-тест сценария; Vitest — если затронут UI.
8. Обновить `docs/ipc-contract.md`; при новых ограничениях — `docs/limits.md`.

Готово, когда: `npm run check`, `cargo test` по затронутым crates и
`git diff --exit-code src/api/bindings.ts` — чисто (полный прогон — скилл `sxmle-verify`).
