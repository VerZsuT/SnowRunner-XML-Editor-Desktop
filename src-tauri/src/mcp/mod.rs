//! MCP-сервер и режим AI (план 14).
//!
//! Модуль живёт в процессе приложения (`--mcp` запускает только мост):
//! таблица инструментов, исполнитель, состояние режима AI, сервер именованного
//! канала и gzip-ассет официального гайда.

// Ошибка инструмента намеренно описательная (код, сообщение, подсказка, valid,
// current/expected): это ответ агенту, а не внутренняя ошибка. Box добавлять
// не стоит — обработчики возвращают её по значению на каждом вызове.
#![allow(clippy::result_large_err)]

pub mod ai;
pub mod batch;
pub mod bridge;
pub mod entries;
pub mod error;
pub mod guide;
pub mod guide_app;
pub mod pipe;
pub mod tools;

#[cfg(test)]
mod tests;
