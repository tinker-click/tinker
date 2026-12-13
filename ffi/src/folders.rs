//! Shared folders on iOS: folders the person picked in Files, which the model
//! and apps reach with the folder tools, confined to each folder as on the
//! desktop (`tinker_core::folders`). The app keeps the folders' bookmarks and
//! holds access to them while a call runs.

use crate::{failed, CoreError};
use serde_json::Value;
use std::path::PathBuf;
use tinker_core::folders::{self, Folder};

/// A folder the person chose: its name for the model and where it is now.
#[derive(Clone, Debug, uniffi::Record)]
pub struct SharedFolder {
    pub name: String,
    pub path: String,
}

/// Run a folder tool (`list_folders`, `folder_list`, `folder_search`,
/// `folder_read`, `folder_write`, `folder_delete`) with its JSON input; the
/// answer is JSON. Asking before a delete is the app's job.
#[uniffi::export]
pub fn folder_tool(
    tool: String,
    input: String,
    folders: Vec<SharedFolder>,
) -> Result<String, CoreError> {
    let input: Value = serde_json::from_str(&input).unwrap_or(Value::Null);
    let list: Vec<Folder> = folders
        .into_iter()
        .map(|f| Folder {
            name: f.name,
            path: f.path,
        })
        .collect();
    folders::run(&tool, &input, &list, |p: &str| PathBuf::from(p))
        .map(|v| v.to_string())
        .map_err(failed)
}

/// A name the model can use for a folder: lowercase letters, digits, `-` and `_`.
#[uniffi::export]
pub fn folder_name(raw: String) -> String {
    folders::clean_name(&raw)
}

/// `database_exists`: look for the SQLite database `name` among the SQLite
/// connector's files (`configured`, full paths) and in the shared folders, as
/// the desktop does (`tinker_core::databases`). The answer is JSON. The app
/// holds access to the folders while it runs.
#[uniffi::export]
pub fn database_exists(
    name: String,
    configured: Vec<String>,
    folders: Vec<SharedFolder>,
) -> Result<String, CoreError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(failed("Give the database's name."));
    }
    let configured: Vec<PathBuf> = configured.into_iter().map(PathBuf::from).collect();
    let list: Vec<Folder> = folders
        .into_iter()
        .map(|f| Folder {
            name: f.name,
            path: f.path,
        })
        .collect();
    Ok(
        tinker_core::databases::find(name, &configured, &list, |p: &str| PathBuf::from(p))
            .to_string(),
    )
}

/// A file a host's own folder search found: the shared folder and the path in it.
#[derive(Clone, Debug, uniffi::Record)]
pub struct FolderHit {
    pub folder: String,
    pub path: String,
}

/// For a host that searches its shared folders itself (Android's document
/// trees): what to search for (`folder_search`'s `query` and `extensions`).
#[derive(Clone, Debug, uniffi::Record)]
pub struct DatabaseSearch {
    pub query: String,
    pub extensions: Vec<String>,
}

/// What `database_exists` searches the shared folders for, given the name.
#[uniffi::export]
pub fn database_search(name: String) -> DatabaseSearch {
    DatabaseSearch {
        query: tinker_core::databases::search_term(name.trim()).to_string(),
        extensions: tinker_core::databases::extensions(),
    }
}

/// `database_exists`'s answer (JSON) from the SQLite connector's files and what
/// the host's own search of the shared folders found, as the desktop answers it.
#[uniffi::export]
pub fn database_exists_answer(
    name: String,
    configured: Vec<String>,
    hits: Vec<FolderHit>,
    truncated: bool,
) -> Result<String, CoreError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(failed("Give the database's name."));
    }
    let configured: Vec<PathBuf> = configured.into_iter().map(PathBuf::from).collect();
    let hits: Vec<(String, String)> = hits.into_iter().map(|h| (h.folder, h.path)).collect();
    Ok(tinker_core::databases::answer(name, &configured, &hits, truncated).to_string())
}
