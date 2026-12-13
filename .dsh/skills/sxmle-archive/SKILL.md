---
name: sxmle-archive
description: Изменение работы с initial.pak, zip и сохранением в SXMLE — правило в sxmle-storage::zip, сценарий в sxmle-app::archive, тесты на копии фикстуры, ограничения в docs. Использовать при задачах про архив, распаковку, моды, бэкапы и целостность.
---

# Архив и zip

Правила — `docs/data-and-archive.md`; ограничения — `docs/limits.md`.

1. Правило — в `sxmle-storage::zip`; сценарий — в `sxmle-app::archive`.
2. Не ломать порядок записей и метаданные; запись — только атомарная (`write_atomic`/zip-слой).
3. Тест: копия `initial.pak` во временном каталоге или синтетический zip; без фикстуры тесты
   пропускаются — это нормально.
4. Обновить `docs/data-and-archive.md` и, при новых компромиссах, `docs/limits.md`.

Готово, когда: `cargo test -p sxmle-storage`, `cargo test -p sxmle-app`, `cargo fmt --check`,
`cargo clippy` — чисто.
