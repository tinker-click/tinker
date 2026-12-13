//! `database_exists`: whether a SQLite database the model wants to change can
//! be found, among the SQLite connector's files or anywhere in the shared
//! folders. The desktop and the iOS app both answer the tool with `find`.

use crate::folders::{self, Folder};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The extensions a SQLite file is looked for under in the shared folders.
const EXTENSIONS: [&str; 5] = ["sqlite", "sqlite3", "db", "db3", "s3db"];

/// What the model is told when the database is nowhere to be found.
pub const NOT_FOUND: &str = "The database was not found. Do not look for it on disk any other way (no list_dir, read_file, run_command, folder tools or guessed paths). Search the stored files with vfile_list for a CSV or Excel file with a close enough name; if there is one, offer the user to create the database from it and call convert_datafile_to_db only once they agree. Otherwise tell the user it could not be found and ask where it is.";

/// Look for the database `name` among the SQLite connector's files
/// (`configured`) and in every shared folder and its subfolders. `resolve`
/// turns a folder's stored path into a directory (the desktop expands `~`).
pub fn find(
    name: &str,
    configured: &[PathBuf],
    shared: &[Folder],
    resolve: impl Fn(&str) -> PathBuf,
) -> Value {
    let mut hits = Vec::new();
    let mut truncated = false;
    for f in shared {
        let Ok(at) = folders::scope_with(shared, &f.name, "", &resolve) else {
            continue;
        };
        let Ok(found) = folders::search(
            &at,
            search_term(name),
            &extensions(),
            false,
            folders::MAX_LIMIT,
        ) else {
            continue;
        };
        truncated |= found["truncated"].as_bool().unwrap_or(false);
        for hit in found["results"].as_array().into_iter().flatten() {
            hits.push((
                f.name.clone(),
                hit["path"].as_str().unwrap_or("").to_string(),
            ));
        }
    }
    answer(name, configured, &hits, truncated)
}

/// What to search the shared folders for (`folder_search`'s `query`): the
/// name without a SQLite extension. A host whose folders the engine cannot
/// walk (Android's document trees) searches them itself and calls `answer`.
pub fn search_term(name: &str) -> &str {
    stem(name)
}

/// The extensions a SQLite file is looked for under (`folder_search`'s `extensions`).
pub fn extensions() -> Vec<String> {
    EXTENSIONS.iter().map(|e| e.to_string()).collect()
}

/// `database_exists`'s answer from the connector's files and what searching
/// the shared folders found (`hits`: folder name, path in it), keeping only
/// the files that are the database `name`.
pub fn answer(
    name: &str,
    configured: &[PathBuf],
    hits: &[(String, String)],
    truncated: bool,
) -> Value {
    let connector: Vec<Value> = configured
        .iter()
        .filter(|p| is_named(p, name))
        .map(|p| json!({ "path": p.display().to_string(), "on_disk": p.is_file() }))
        .collect();
    let found: Vec<Value> = hits
        .iter()
        .filter(|(_, path)| is_named(Path::new(path), name))
        .map(|(folder, path)| json!({ "folder": folder, "path": path }))
        .collect();
    let exists = connector.iter().any(|c| c["on_disk"] == true) || !found.is_empty();
    let mut out = json!({
        "exists": exists,
        "name": name,
        "connector": connector,
        "folders": found,
        "truncated": truncated,
    });
    if !exists {
        out["note"] = json!(NOT_FOUND);
    }
    out
}

/// `name` without a SQLite extension.
fn stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, ext)) if is_sqlite_ext(ext) => stem,
        _ => name,
    }
}

fn is_sqlite_ext(ext: &str) -> bool {
    EXTENSIONS.iter().any(|e| e.eq_ignore_ascii_case(ext))
}

/// `path` is the database `name`: the same file name, or, when `name` has no
/// SQLite extension, the same name with one.
fn is_named(path: &Path, name: &str) -> bool {
    let Some(file) = path.file_name().map(|f| f.to_string_lossy()) else {
        return false;
    };
    if file.eq_ignore_ascii_case(name) {
        return true;
    }
    stem(name) == name
        && file
            .rsplit_once('.')
            .is_some_and(|(s, ext)| is_sqlite_ext(ext) && s.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_with_or_without_the_extension() {
        assert!(is_named(Path::new("a/Sales.sqlite"), "sales"));
        assert!(is_named(Path::new("a/sales.sqlite"), "sales.SQLITE"));
        assert!(is_named(Path::new("sales.db"), "sales"));
        assert!(!is_named(Path::new("sales.db"), "sales.sqlite"));
        assert!(!is_named(Path::new("sales.csv"), "sales"));
        assert!(!is_named(Path::new("old sales.sqlite"), "sales"));
    }

    #[test]
    fn looks_in_the_connector_and_in_subfolders() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::create_dir_all(dir.join("docs/deep/er")).unwrap();
        std::fs::write(dir.join("docs/deep/er/stock.db"), b"").unwrap();
        std::fs::write(dir.join("docs/stock.csv"), b"").unwrap();
        let on_disk = dir.join("sales.sqlite");
        std::fs::write(&on_disk, b"").unwrap();
        let configured = [on_disk, dir.join("gone.sqlite")];
        let shared = [Folder {
            name: "docs".into(),
            path: dir.join("docs").display().to_string(),
        }];
        let find = |name: &str| find(name, &configured, &shared, |p: &str| PathBuf::from(p));

        let sales = find("sales");
        assert_eq!(sales["exists"], true);
        assert_eq!(sales["connector"][0]["on_disk"], true);

        let gone = find("gone");
        assert_eq!(gone["exists"], false);
        assert_eq!(gone["connector"][0]["on_disk"], false);

        let stock = find("stock");
        assert_eq!(stock["exists"], true);
        assert_eq!(stock["folders"][0]["path"], "deep/er/stock.db");
        assert_eq!(stock["folders"].as_array().unwrap().len(), 1);

        let nothing = find("nothing");
        assert_eq!(nothing["exists"], false);
        assert_eq!(nothing["note"], NOT_FOUND);
        assert!(sales.get("note").is_none());
    }
}
