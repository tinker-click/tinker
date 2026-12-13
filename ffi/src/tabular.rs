//! Spreadsheets attached to a request: CSV and Excel files become one SQLite database for the
//! turn (`tinker_core::tabular`, the same code the desktop uses), and the model reads it with
//! `sqlite_schema` and `sqlite_query` (read only, no approval).

use crate::conversation::{ConnectorTool, ToolOutcome};
use std::path::{Path, PathBuf};
use tinker_core::tabular;

/// A spreadsheet file, as stored.
#[derive(Clone, uniffi::Record)]
pub struct SpreadsheetFile {
    pub name: String,
    pub data: Vec<u8>,
}

/// What `attach_spreadsheets` made.
#[derive(Clone, uniffi::Record)]
pub struct SpreadsheetsAttached {
    /// The database's file name; empty when nothing could be put in it.
    pub name: String,
    /// What the model is told about it (English), to add to the request's context.
    pub note: String,
}

/// Whether `name` is a file that becomes a table when attached (CSV and Excel).
#[uniffi::export]
pub fn is_spreadsheet(name: String) -> bool {
    tabular::is_tabular(&name)
}

/// Put `files` in one new database in `folder` (older ones there are deleted first).
/// `missing` are files that could not be fetched, as "name: why". Blocks for a moment on big files.
#[uniffi::export]
pub fn attach_spreadsheets(
    files: Vec<SpreadsheetFile>,
    missing: Vec<String>,
    folder: String,
) -> SpreadsheetsAttached {
    let files: Vec<(String, Vec<u8>)> = files.into_iter().map(|f| (f.name, f.data)).collect();
    let made = tabular::attach(&files, missing, Path::new(&folder));
    SpreadsheetsAttached {
        name: made.name,
        note: made.note,
    }
}

/// A table of a database made from a spreadsheet.
#[derive(Clone, uniffi::Record)]
pub struct DatabaseTable {
    pub name: String,
    pub columns: u64,
    pub rows: u64,
}

/// "Create database" (the desktop's, in /databases): the data of the CSV or Excel
/// file `name` (`data`, its bytes) in a new SQLite database at `path`, which must not be there yet.
#[uniffi::export]
pub fn create_database(
    name: String,
    data: Vec<u8>,
    path: String,
) -> Result<Vec<DatabaseTable>, crate::CoreError> {
    if !tabular::is_tabular(&name) {
        return Err(crate::failed(
            "Only CSV and Excel files can become a database.",
        ));
    }
    let path = PathBuf::from(path);
    if path.exists() {
        return Err(crate::failed(
            "A database with that name exists. Choose another name.",
        ));
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(crate::failed)?;
    }
    let tables = tabular::create(&name, &data, &path).map_err(crate::failed)?;
    Ok(tables
        .into_iter()
        .map(|t| DatabaseTable {
            name: t.name,
            columns: t.columns as u64,
            rows: t.rows as u64,
        })
        .collect())
}

/// The databases the tools reach: the `sqlite` files of `attached` (newest first), then those of `folder`.
fn databases(attached: &str, folder: &str) -> Vec<PathBuf> {
    fn sqlite(dir: &str) -> Vec<(PathBuf, std::time::SystemTime)> {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                e.path()
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("sqlite"))
            })
            .map(|e| {
                let at = e
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                (e.path(), at)
            })
            .collect()
    }
    let mut first = sqlite(attached);
    first.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    let mut then = sqlite(folder);
    then.sort_by_key(|(p, _)| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    first.into_iter().chain(then).map(|(p, _)| p).collect()
}

/// The model's SQLite tools for a request and the note for its system prompt.
#[derive(Clone, uniffi::Record)]
pub struct SqliteConnector {
    pub tools: Vec<ConnectorTool>,
    pub notes: String,
}

/// The tools to offer when there is a database in `attached` or `folder` (none otherwise, and
/// none that are named in `off`).
#[uniffi::export]
pub fn sqlite_connector(attached: String, folder: String, off: Vec<String>) -> SqliteConnector {
    let names: Vec<String> = databases(&attached, &folder)
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    let tools: Vec<ConnectorTool> = tabular::tools()
        .into_iter()
        .filter(|t| !off.iter().any(|o| o == t.name))
        .map(|t| ConnectorTool {
            name: t.name.into(),
            description: t.description.into(),
            schema: t.schema,
        })
        .collect();
    if names.is_empty() || tools.is_empty() {
        return SqliteConnector {
            tools: vec![],
            notes: String::new(),
        };
    }
    SqliteConnector {
        tools,
        notes: tabular::note(&names),
    }
}

/// Whether the model's tool `name` is one of the SQLite tools.
#[uniffi::export]
pub fn is_sqlite_tool(name: String) -> bool {
    tabular::is_tool(&name)
}

/// Run `sqlite_schema` or `sqlite_query`; the answer goes back to the model as text.
#[uniffi::export]
pub fn run_sqlite_tool(
    attached: String,
    folder: String,
    name: String,
    input: String,
) -> ToolOutcome {
    match tabular::run_tool(&databases(&attached, &folder), &name, &input) {
        Ok(content) => ToolOutcome {
            content,
            is_error: false,
        },
        Err(content) => ToolOutcome {
            content,
            is_error: true,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attached_spreadsheets_can_be_queried() {
        let _root_tmp = tempfile::tempdir().unwrap();
        let root = _root_tmp.path().to_path_buf();
        let attached = root.join("attached");
        let made = attach_spreadsheets(
            vec![SpreadsheetFile {
                name: "Sales.csv".into(),
                data: b"Region,Units\nNorth,3\n".to_vec(),
            }],
            vec![],
            attached.display().to_string(),
        );
        assert!(!made.name.is_empty());
        let folder = root.display().to_string();
        let a = attached.display().to_string();
        let connector = sqlite_connector(a.clone(), folder.clone(), vec![]);
        assert_eq!(connector.tools.len(), 2);
        assert!(connector.notes.contains(&made.name));
        assert!(sqlite_connector(
            a.clone(),
            folder.clone(),
            vec!["sqlite_schema".into(), "sqlite_query".into()]
        )
        .tools
        .is_empty());
        let out = run_sqlite_tool(
            a,
            folder,
            "sqlite_query".into(),
            r#"{"sql":"SELECT Units FROM Sales"}"#.into(),
        );
        assert!(
            !out.is_error && out.content.contains("\"Units\":3"),
            "{}",
            out.content
        );
    }
}
