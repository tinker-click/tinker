//! `database_exists`: whether a SQLite database the model wants to change can
//! be found, among the SQLite connector's files or anywhere in the shared
//! folders. The search is the engine's (`tinker_core::databases`, shared with
//! the iOS app); here the desktop's connector files and folders are found.

use crate::folders::Folder;
use serde_json::Value;

pub async fn exists(
    state: &crate::state::AppState,
    name: &str,
    shared: &[Folder],
) -> Result<Value, String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("Give the database's name.".into());
    }
    let configured = crate::connectors::sqlite::configured_paths(state);
    let shared = shared.to_vec();
    tokio::task::spawn_blocking(move || {
        tinker_core::databases::find(&name, &configured, &shared, crate::tools::resolve_path)
    })
    .await
    .map_err(|e| e.to_string())
}
