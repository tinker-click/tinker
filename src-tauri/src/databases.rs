//! The databases "Create database" made from stored CSV and Excel files
//! (View > Databases): list them, build one again from its file, delete them.
//!
//! Which stored file each one came from is kept in `sources.json`, next to the
//! databases.

use crate::connectors::sqlite::{created_databases_dir, remove_database};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const MANIFEST: &str = "sources.json";

/// The stored file a database was made from.
#[derive(Serialize, Deserialize, Clone)]
struct Source {
    file_id: i64,
    file_name: String,
}

fn manifest_path() -> PathBuf {
    created_databases_dir().join(MANIFEST)
}

fn read_sources() -> BTreeMap<String, Source> {
    std::fs::read_to_string(manifest_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn write_sources(sources: &BTreeMap<String, Source>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(sources).map_err(|e| e.to_string())?;
    std::fs::write(manifest_path(), text).map_err(|e| e.to_string())
}

/// Note that database file `db` (e.g. `Sales.sqlite`) was made from stored file `file_id`.
pub fn remember(db: &str, file_id: i64, file_name: &str) {
    let mut sources = read_sources();
    sources.insert(
        db.to_string(),
        Source {
            file_id,
            file_name: file_name.to_string(),
        },
    );
    let _ = write_sources(&sources);
}

/// A database file name from the UI, checked to be a plain `.sqlite` file name
/// that exists in the databases folder.
fn existing(name: &str) -> Result<PathBuf, String> {
    let plain = !name.is_empty() && !name.contains(['/', '\\']) && name != "." && name != "..";
    let path = created_databases_dir().join(name);
    if plain && name.to_lowercase().ends_with(".sqlite") && path.is_file() {
        Ok(path)
    } else {
        Err("That database no longer exists.".into())
    }
}

/// The tables of the database at `path` with their row counts.
fn tables(path: &Path) -> Vec<Value> {
    let Ok(conn) = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return Vec::new();
    };
    let names: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
        .unwrap_or_default();
    names
        .into_iter()
        .map(|name| {
            let rows: i64 = conn
                .query_row(
                    &format!("SELECT count(*) FROM \"{}\"", name.replace('"', "\"\"")),
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            json!({ "name": name, "rows": rows })
        })
        .collect()
}

/// Every database in the folder: name, size, tables and, when known, the stored file it came from and whether that file is still stored.
pub fn list(state: &crate::state::AppState) -> Vec<Value> {
    let sources = read_sources();
    let Ok(entries) = std::fs::read_dir(created_databases_dir()) else {
        return Vec::new();
    };
    let mut out: Vec<Value> = entries
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.to_lowercase().ends_with(".sqlite") {
                return None;
            }
            let meta = e.metadata().ok()?;
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            let source = sources.get(&name).map(|s| {
                // The stored file under that id, still with the name it had.
                let live = state.cache.vfile_get(s.file_id);
                json!({
                    "file_id": s.file_id,
                    "file_name": live.as_ref().map_or(&s.file_name, |f| &f.name),
                    "available": live.is_some(),
                })
            });
            Some(json!({
                "name": name,
                "path": e.path().display().to_string(),
                "size": meta.len(),
                "modified": modified,
                "tables": tables(&e.path()),
                "source": source,
            }))
        })
        .collect();
    out.sort_by_key(|d| d["name"].as_str().unwrap_or("").to_lowercase());
    out
}

/// Delete database `name` and take it out of the SQLite connector.
pub fn delete(state: &crate::state::AppState, name: &str) -> Result<(), String> {
    let path = existing(name)?;
    std::fs::remove_file(&path).map_err(|e| format!("Could not delete {name}: {e}"))?;
    let mut sources = read_sources();
    if sources.remove(name).is_some() {
        let _ = write_sources(&sources);
    }
    remove_database(state, &path)
}

/// Build database `name` again from the stored file it was made from.
pub async fn recreate(state: &crate::state::AppState, name: &str) -> Result<Value, String> {
    existing(name)?;
    let source = read_sources()
        .remove(name)
        .ok_or("It is not known which file this database was made from.")?;
    if state.cache.vfile_get(source.file_id).is_none() {
        return Err(format!("{} is no longer in your files.", source.file_name));
    }
    crate::tabular::create_database(state, source.file_id, Some(name), true).await
}

/// Say that database `name` was made from stored file `file_id` (a CSV or Excel file).
pub fn relink(state: &crate::state::AppState, name: &str, file_id: i64) -> Result<(), String> {
    existing(name)?;
    let file = state
        .cache
        .vfile_get(file_id)
        .ok_or("That file no longer exists.")?;
    if !crate::tabular::is_tabular(&file.name) {
        return Err("Only CSV and Excel files can be linked to a database.".into());
    }
    remember(name, file_id, &file.name);
    Ok(())
}
