//! Shared folders.

use super::CmdResult;
use crate::state::AppState;
use tauri::{AppHandle, State};

#[tauri::command]
pub fn get_folders(
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Vec<crate::folders::Folder>> {
    state.check(&token)?;
    Ok(state.cache.folders())
}

/// Ask the user for a directory with the system dialog (their own action, so
/// no approval). `None` when they cancel.
#[tauri::command]
pub async fn pick_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    state.check(&token)?;
    let start = dirs::home_dir();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let mut d = app.dialog().file().set_title("Share a folder");
        if let Some(dir) = start {
            d = d.set_directory(dir);
        }
        d.blocking_pick_folder()
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(picked
        .and_then(|p| p.into_path().ok())
        .map(|p| p.display().to_string()))
}

/// Ask the user for a SQLite database file with the system dialog (for the
/// SQLite connector's list). `None` when they cancel.
#[tauri::command]
pub async fn pick_database_file(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    state.check(&token)?;
    let start = dirs::home_dir();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let mut d = app
            .dialog()
            .file()
            .set_title("Add a SQLite database")
            .add_filter("SQLite database", &["db", "sqlite", "sqlite3", "db3"])
            .add_filter("All files", &["*"]);
        if let Some(dir) = start {
            d = d.set_directory(dir);
        }
        d.blocking_pick_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(picked
        .and_then(|p| p.into_path().ok())
        .map(|p| p.display().to_string()))
}

/// Share a folder under a name (replacing the path if the name exists).
#[tauri::command]
pub fn add_folder(
    state: State<'_, AppState>,
    token: String,
    name: String,
    path: String,
) -> CmdResult<Vec<crate::folders::Folder>> {
    state.check(&token)?;
    let name = crate::folders::clean_name(&name);
    if name.is_empty() {
        return Err("Give the folder a name using letters or digits.".into());
    }
    let dir = crate::tools::resolve_path(&path);
    if !dir.is_dir() {
        return Err(format!("{} is not a folder.", dir.display()));
    }
    state
        .cache
        .add_folder(&name, &dir.display().to_string())
        .map_err(|e| e.to_string())?;
    Ok(state.cache.folders())
}

#[tauri::command]
pub fn remove_folder(
    state: State<'_, AppState>,
    token: String,
    name: String,
) -> CmdResult<Vec<crate::folders::Folder>> {
    state.check(&token)?;
    state
        .cache
        .remove_folder(&name)
        .map_err(|e| e.to_string())?;
    Ok(state.cache.folders())
}
