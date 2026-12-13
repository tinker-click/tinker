//! Turn a CSV or Excel file into a SQLite database ("Create database" in /files), and put the
//! spreadsheets attached to a turn in one. The reading and writing is `tinker_core::tabular`
//! (the iOS app shares it); this adds the desktop's stored files and SQLite connector.

pub use tinker_core::tabular::{create, is_tabular};

/// Put the data of the stored CSV or Excel file `id` in `<name>.sqlite` (in
/// the TenKts data folder, under `databases`) and add it to the SQLite
/// connector. `name` is the database's name (default: the file's). Returns
/// the database's file name, path and tables, or, when that database already
/// exists and `replace` is false, `{exists: true, name, suggestion}` with a
/// name that is still free.
pub async fn create_database(
    state: &crate::state::AppState,
    id: i64,
    name: Option<&str>,
    replace: bool,
) -> Result<serde_json::Value, String> {
    let file = state
        .cache
        .vfile_get(id)
        .ok_or("That file no longer exists.")?;
    if !is_tabular(&file.name) {
        return Err("Only CSV and Excel files can become a database.".into());
    }
    let stem = database_stem(name.unwrap_or(&file.name), name.is_none());
    let dir = crate::connectors::sqlite::created_databases_dir();
    let name = format!("{stem}.sqlite");
    let path = dir.join(&name);
    if path.exists() && !replace {
        let suggestion = (2..)
            .map(|n| format!("{stem} ({n})"))
            .find(|s| !dir.join(format!("{s}.sqlite")).exists())
            .unwrap_or_default();
        return Ok(serde_json::json!({ "exists": true, "name": name, "suggestion": suggestion }));
    }
    let bytes = state
        .cache
        .vfile_data(id)
        .ok_or("The file's data is missing.")?;
    let (source, target) = (file.name.clone(), path.clone());
    let tables = tauri::async_runtime::spawn_blocking(move || create(&source, &bytes, &target))
        .await
        .map_err(|e| e.to_string())??;
    crate::connectors::sqlite::add_database(state, &path).map_err(|e| {
        format!("{name} was created, but could not be added to the SQLite connector: {e}")
    })?;
    crate::databases::remember(&name, id, &file.name);
    Ok(serde_json::json!({ "name": name, "path": path.display().to_string(), "tables": tables }))
}

/// Where the databases made for a turn's attached CSV and Excel files go.
/// The SQLite connector runs any call on them without asking.
pub fn attached_dir() -> std::path::PathBuf {
    crate::connectors::sqlite::created_databases_dir().join("attached")
}

/// Put the data of the stored CSV and Excel files `ids`, attached to a turn,
/// in one new SQLite database, add it to the SQLite connector, and say what
/// the model needs to know about it (empty when `ids` is).
pub async fn attach_database(state: &crate::state::AppState, ids: &[i64]) -> String {
    if ids.is_empty() {
        return String::new();
    }
    let mut files = Vec::new();
    let mut missing = Vec::new();
    for &id in ids {
        match (state.cache.vfile_get(id), state.cache.vfile_data(id)) {
            (Some(f), Some(bytes)) if is_tabular(&f.name) => files.push((f.name, bytes)),
            (Some(f), _) => missing.push(format!("{}: The file's data is missing.", f.name)),
            (None, _) => missing.push(format!("file {id}: It no longer exists.")),
        }
    }
    let names: Vec<String> = files.iter().map(|(n, _)| n.clone()).collect();
    let dir = attached_dir();
    let target = dir.clone();
    let attached = tauri::async_runtime::spawn_blocking(move || {
        tinker_core::tabular::attach(&files, missing, &target)
    })
    .await;
    prune_attached(state);
    let attached = match attached {
        Ok(a) => a,
        Err(e) => return failed_note(&names, &e.to_string()),
    };
    if attached.name.is_empty() {
        return attached.note;
    }
    let path = dir.join(&attached.name);
    if let Err(e) = crate::connectors::sqlite::add_database(state, &path) {
        let _ = std::fs::remove_file(&path);
        return failed_note(
            &names,
            &format!("The database could not be added to the SQLite connector: {e}"),
        );
    }
    attached.note
}

fn failed_note(names: &[String], why: &str) -> String {
    format!(
        "\n\n(The user attached these spreadsheets, stored with their files, but they could not be put in a database: {}. {why})",
        names.join(", ")
    )
}

/// Take the turn databases that are gone (core deletes the old ones) out of
/// the SQLite connector.
fn prune_attached(state: &crate::state::AppState) {
    let dir = attached_dir();
    for path in crate::connectors::sqlite::configured_paths(state) {
        if path.starts_with(&dir) && !path.exists() {
            let _ = crate::connectors::sqlite::remove_database(state, &path);
        }
    }
}

/// A database's file name without `.sqlite`, safe on disk: from a stored
/// file's name (dropping its extension) or from a name the person typed
/// (dropping a `.sqlite` they added).
fn database_stem(name: &str, from_file: bool) -> String {
    let disk = crate::files::disk_name(name);
    let stem = if from_file {
        std::path::Path::new(&disk)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
    } else {
        let cut = disk.len().saturating_sub(".sqlite".len());
        Some(match disk.get(cut..) {
            Some(ext) if ext.eq_ignore_ascii_case(".sqlite") => disk[..cut].trim_end().to_string(),
            _ => disk,
        })
    };
    stem.filter(|s| !s.is_empty())
        .unwrap_or_else(|| "data".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn database_names_come_from_the_file_or_what_was_typed() {
        assert_eq!(database_stem("reports/Sales Q1.csv", true), "Sales Q1");
        assert_eq!(database_stem("Sales (2)", false), "Sales (2)");
        assert_eq!(database_stem("my.data.SQLite", false), "my.data");
        assert_eq!(database_stem("a/b:c", false), "b_c");
        assert_eq!(database_stem(".sqlite", false), "sqlite");
    }
}
