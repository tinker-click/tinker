//! Browser view.

use super::CmdResult;
use crate::state::AppState;
use tauri::{AppHandle, State};

/// Open an address typed in the browser toolbar (the user's own action, so no
/// approval). Returns the normalized URL.
///
/// Browser commands are `async` so they run off the main thread: creating a
/// child webview from a synchronous command (which runs on the main thread)
/// deadlocks, because Tauri dispatches to the main thread and waits.
#[tauri::command]
pub async fn browser_open(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    url: String,
    rect: crate::browser::Rect,
) -> CmdResult<String> {
    state.check(&token)?;
    let url = crate::browser::normalize(&url)?;
    crate::browser::open(&app, url.clone(), rect)?;
    Ok(url.to_string())
}

#[tauri::command]
pub async fn browser_bounds(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    rect: crate::browser::Rect,
) -> CmdResult<()> {
    state.check(&token)?;
    crate::browser::set_bounds(&app, rect)
}

#[tauri::command]
pub async fn browser_visible(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    visible: bool,
) -> CmdResult<()> {
    state.check(&token)?;
    crate::browser::set_visible(&app, visible)
}

#[tauri::command]
pub async fn browser_nav(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    action: String,
) -> CmdResult<()> {
    state.check(&token)?;
    crate::browser::nav(&app, &action)
}

#[tauri::command]
pub async fn browser_close(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<()> {
    state.check(&token)?;
    crate::browser::close(&app);
    Ok(())
}
