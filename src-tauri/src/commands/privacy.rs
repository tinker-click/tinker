//! The privacy log (`/privacy-log`): what was sent to a model elsewhere while
//! a database had privacy on.

use super::CmdResult;
use crate::state::AppState;
use serde_json::Value;
use tauri::State;

/// The newest entries, without their text.
#[tauri::command]
pub fn privacy_log(state: State<'_, AppState>, token: String) -> CmdResult<Value> {
    state.check(&token)?;
    crate::privacy::log_list(&state)
}

/// One entry and the text that was sent; `reveal` shows the real values
/// behind the placeholders (on screen only).
#[tauri::command]
pub fn privacy_log_entry(
    state: State<'_, AppState>,
    token: String,
    id: i64,
    reveal: bool,
) -> CmdResult<Value> {
    state.check(&token)?;
    crate::privacy::log_entry(&state, id, reveal)
}

/// The ids of the entries whose text has `query` in it (ignoring case), as
/// sent or as the real value behind a placeholder.
#[tauri::command]
pub fn privacy_log_search(
    state: State<'_, AppState>,
    token: String,
    query: String,
) -> CmdResult<Vec<i64>> {
    state.check(&token)?;
    crate::privacy::log_search(&state, &query)
}

#[tauri::command]
pub fn privacy_log_clear(state: State<'_, AppState>, token: String) -> CmdResult<()> {
    state.check(&token)?;
    crate::privacy::log_clear(&state)
}
