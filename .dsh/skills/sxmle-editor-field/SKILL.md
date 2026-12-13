---
name: sxmle-editor-field
description: Добавление поля в редактор SXMLE — AttrReader в сущности, label/desc, группа TruckTable, FIELD_TEXTS/OPTION_TEXTS, тест модели и локализации. Использовать при задачах про параметры траков, прицепов, аддонов и других сущностей.
---

# Новое поле редактора

Рецепт — `docs/development.md` («Новое поле редактора»); модель игры — `src-tauri/crates/domain/src/game/`.

1. Чтение атрибута в сущности через `AttrReader` (`integer`, `float`, `string`, `boolean`,
   `string_array`, `position`).
2. `label`/`desc` — ключи `модуль.поле`; при необходимости `limit`, `step`, `options`, `areas`.
3. Поле в группу `TruckTable` или связанного документа.
4. Подпись в `FIELD_TEXTS`, варианты — в `OPTION_TEXTS`; `ru.ts` — эталон, затем `en`/`de`/`ch`.
5. Если поле должно восстанавливаться после обновления игры — добавь правило в
   `sxmle-domain/src/game/editable.rs`: путь элемента (`Any`/`Prefix`/`Exact`), атрибут и
   ключ подписи из `FIELD_TEXTS`. Без правила поле не попадёт в журнал полей и
   восстановление; для нового вида документа правило выбирается в `crates/app/src/editable.rs`.
6. `npm run typegen` — только если менялись DTO; чаще достаточно тестов.

Готово, когда: unit-тест сущности (при фикстуре — `game_fixture`), тест правила в
`editable/tests.rs` при участии в журнале, `npm run check`, `localization.test.ts`
при новых строках.
