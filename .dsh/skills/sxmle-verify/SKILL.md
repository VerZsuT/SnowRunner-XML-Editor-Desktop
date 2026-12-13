---
name: sxmle-verify
description: Прогон проверок SXMLE «как в CI» — tsc, oxlint, Vitest, vite build, typegen + diff bindings, cargo test/clippy/fmt. Использовать перед отчётом о завершении задачи или когда нужно проверить, что правки не сломали сборку.
---

# Проверки как в CI

Источник — `docs/commands.md` («Полный прогон, как в CI»).

Порядок (останавливайся на первой ошибке, если не просили иначе):

1. `npm run check`
2. `npm run lint`
3. `npm test`
4. `npx vite build` — без `dist` cargo-проверки не соберутся (`generate_context!`)
5. `npm run typegen`; затем `git diff --exit-code src/api/bindings.ts`
6. `cargo test --manifest-path src-tauri/Cargo.toml --workspace --all-targets`
7. `cargo clippy --manifest-path src-tauri/Cargo.toml --workspace --all-targets -- -D warnings`
8. `cargo fmt --manifest-path src-tauri/Cargo.toml --check`

Точечно, если менялась одна область: `npx vitest run <файл>`, `cargo test -p <crate>`.
Без правок Rust шаги 4–8 не нужны. `initialpak/` локальная: тесты на фикстуре пропускаются —
не считай это падением.

Отчёт: по шагу строка `pass`/`fail` и первые ошибки; полный лог не вставлять.
