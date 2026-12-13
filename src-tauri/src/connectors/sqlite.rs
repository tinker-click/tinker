//! The SQLite connector (`tinker_core::connectors::sqlite`) and what the
//! desktop does with its settings: the files it lists, and adding or taking out
//! the databases "Create database" makes.

pub use tinker_core::connectors::sqlite::*;

use super::{Connector, Values};
use std::path::PathBuf;

/// Where the connector's folders are on this computer: paths start in the home
/// folder, and "Create database" writes to `<data>/databases`.
pub fn init() {
    set_folders(Folders {
        home: crate::tools::home(),
        created: crate::state::data_dir().join("databases"),
    });
}

/// Where "Create database" puts the databases it makes (read afresh: the data
/// folder can be moved for a run or a test).
pub fn created_databases_dir() -> PathBuf {
    init();
    tinker_core::connectors::sqlite::created_databases_dir()
}

/// The database files listed in the SQLite connector; none when it is not set up.
pub fn configured_paths(state: &crate::state::AppState) -> Vec<PathBuf> {
    super::load(state, &Sqlite)
        .ok()
        .and_then(|values| Cfg::new(&values).ok())
        .map_or_else(Vec::new, |cfg| cfg.paths)
}

/// Add `path` to the SQLite connector's databases and turn the connector on.
pub fn add_database(state: &crate::state::AppState, path: &std::path::Path) -> Result<(), String> {
    let values = super::load(state, &Sqlite)?;
    let paths = values.get("paths").map(|s| s.trim()).unwrap_or("");
    let mut input = Values::new();
    if !split(paths).any(|p| resolve_path(p) == path) {
        let text = path.display().to_string();
        let paths = if paths.is_empty() {
            text
        } else {
            format!("{paths}; {text}")
        };
        input.insert("paths".into(), paths);
    }
    super::save(state, Sqlite.id(), &input, true)
}

/// Take `path` out of the SQLite connector's databases; the connector is
/// forgotten when it was the last one.
pub fn remove_database(
    state: &crate::state::AppState,
    path: &std::path::Path,
) -> Result<(), String> {
    let values = super::load(state, &Sqlite)?;
    let paths = values.get("paths").map(|s| s.trim()).unwrap_or("");
    let kept: Vec<&str> = split(paths).filter(|p| resolve_path(p) != path).collect();
    if kept.len() == split(paths).count() {
        return Ok(());
    }
    if kept.is_empty() {
        return super::clear(state, Sqlite.id());
    }
    let mut input = Values::new();
    input.insert("paths".into(), kept.join("; "));
    let enabled = super::stored::get(state, Sqlite.id())?
        .enabled
        .unwrap_or(true);
    super::save(state, Sqlite.id(), &input, enabled)
}
