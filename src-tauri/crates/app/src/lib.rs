//! Прикладной слой: сценарии использования (открыть архив, документ, сохранить).

pub mod action_baselines;
pub mod actions;
pub mod archive;
pub mod backups;
pub mod changes;
pub mod config;
pub mod defaults;
pub mod documents;
pub mod edit;
pub mod editable;
pub mod entries;
pub mod epf;
pub mod game;
pub mod graph;
pub mod integrity;
pub mod legacy;
pub mod lists;
pub mod locks;
pub mod mods;
pub mod paths;
pub mod perf;
pub mod recovery;
pub mod reset;
pub mod save;
pub mod search;
pub mod sockets;
pub mod system;
pub mod texts;
pub mod updates;
pub mod workspace;

#[cfg(test)]
mod test_support;
