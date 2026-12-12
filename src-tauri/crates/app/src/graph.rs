//! Публичный путь графа автомобиля; реализация — `documents::graph`.
//!
//! Шим сохраняет внешние импорты `sxmle_app::graph::*` (план 15, §4.8):
//! граф работает с `Documents`, поэтому живёт внутри `documents`.

pub use crate::documents::graph::*;
pub use crate::documents::types::{SharedRecord, SharedTracker};
