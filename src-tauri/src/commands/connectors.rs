//! Connectors.

use super::CmdResult;
use crate::state::AppState;
use tauri::State;

#[tauri::command]
pub async fn get_connectors(
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Vec<crate::connectors::ConnectorView>> {
    state.check(&token)?;
    Ok(crate::connectors::views(&state))
}

/// Save a connector's settings (a blank password keeps the stored one).
#[tauri::command]
pub async fn save_connector(
    state: State<'_, AppState>,
    token: String,
    id: String,
    values: std::collections::HashMap<String, String>,
    enabled: bool,
) -> CmdResult<Vec<crate::connectors::ConnectorView>> {
    state.check(&token)?;
    crate::connectors::save(&state, &id, &values, enabled)?;
    Ok(crate::connectors::views(&state))
}

#[tauri::command]
pub async fn set_connector_enabled(
    state: State<'_, AppState>,
    token: String,
    id: String,
    enabled: bool,
) -> CmdResult<Vec<crate::connectors::ConnectorView>> {
    state.check(&token)?;
    crate::connectors::set_enabled(&state, &id, enabled)?;
    Ok(crate::connectors::views(&state))
}

/// Forget a connector and everything saved for it.
#[tauri::command]
pub async fn clear_connector(
    state: State<'_, AppState>,
    token: String,
    id: String,
) -> CmdResult<Vec<crate::connectors::ConnectorView>> {
    state.check(&token)?;
    crate::connectors::clear(&state, &id)?;
    Ok(crate::connectors::views(&state))
}

/// The user approved a plugin connector as shown on its card (`hash` is the
/// manifest hash the card showed).
#[tauri::command]
pub async fn approve_connector_plugin(
    state: State<'_, AppState>,
    token: String,
    id: String,
    hash: String,
) -> CmdResult<Vec<crate::connectors::ConnectorView>> {
    state.check(&token)?;
    crate::connectors::approve_plugin(&state, &id, &hash)?;
    Ok(crate::connectors::views(&state))
}

/// Plugin folders that could not be loaded, and why.
#[tauri::command]
pub async fn get_connector_problems(
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Vec<crate::connectors::plugin::Problem>> {
    state.check(&token)?;
    Ok(crate::connectors::plugin_problems())
}

/// Look in the plugin folders again (a plugin was added or changed).
#[tauri::command]
pub async fn rescan_connectors(
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Vec<crate::connectors::ConnectorView>> {
    state.check(&token)?;
    crate::connectors::reload_plugins();
    Ok(crate::connectors::views(&state))
}

/// Where the user's own plugin folders go: `connectors` in the TenKts data
/// folder (`$TENKTS_HOME` when set). With `open`, make it if it is missing and
/// show it in the system's file manager. Answers the path.
#[tauri::command]
pub async fn connectors_folder(
    state: State<'_, AppState>,
    token: String,
    open: bool,
) -> CmdResult<String> {
    use crate::connectors::{plugin::Source, plugin_dirs as default_dirs};
    state.check(&token)?;
    let dir = default_dirs()
        .into_iter()
        .find_map(|(dir, source)| (source == Source::User).then_some(dir))
        .ok_or("Could not find a folder for your own plugins.")?;
    if open {
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
        crate::files::open_with_default_app(&dir)?;
    }
    Ok(dir.display().to_string())
}

/// Try the saved settings against the real service (the user's own action).
#[tauri::command]
pub async fn test_connector(
    state: State<'_, AppState>,
    token: String,
    id: String,
    // One of the connector's connections, by name (SQL Server); none tests them all.
    connection: Option<String>,
    // Settings from the form, tried without saving them; none tries what is saved.
    values: Option<std::collections::HashMap<String, String>>,
) -> CmdResult<String> {
    state.check(&token)?;
    crate::connectors::test(&state, &id, connection.as_deref(), values.as_ref()).await
}
