//! Invite codes (`invites_*`, `tinker.invites`): the server's `/v1/admin/invites…`, for an
//! administrator signed in to a Tinker server. The server refuses anyone else whatever is
//! sent; this refuses them first, so nothing goes out for a call that cannot work.

use crate::state::AppState;
use serde_json::Value;
use std::sync::Arc;
use tenkts_store::{api::Role, ApiStore};

/// What a new batch is unless the call says otherwise (the server's own defaults).
pub const DEFAULT_COUNT: u64 = 10;
pub const DEFAULT_DAYS: i64 = 30;
pub const DEFAULT_CREDIT_USD: &str = "100";

/// Whether the invite tools are for this person: an administrator on a server. The
/// library on this computer has no accounts to invite to.
pub fn available(state: &AppState) -> bool {
    state.api.as_ref().is_some_and(|a| a.is_signed_in()) && state.role() == Role::Administrator
}

fn server(state: &AppState) -> Result<Arc<ApiStore>, String> {
    let api = state
        .api
        .clone()
        .filter(|a| a.is_signed_in())
        .ok_or("Invite codes need a Tinker server: this library is only on this computer.")?;
    if state.role() != Role::Administrator {
        return Err("Only an administrator can manage invite codes.".into());
    }
    Ok(api)
}

async fn off_thread(
    state: &AppState,
    f: impl FnOnce(&ApiStore) -> anyhow::Result<Value> + Send + 'static,
) -> Result<Value, String> {
    let api = server(state)?;
    tauri::async_runtime::spawn_blocking(move || f(&api).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

pub async fn list(state: &AppState, user: Option<String>) -> Result<Value, String> {
    off_thread(state, move |a| a.invites_list(user.as_deref())).await
}

pub async fn show(state: &AppState, id: i64) -> Result<Value, String> {
    off_thread(state, move |a| a.invites_show(id)).await
}

pub async fn create(state: &AppState, batch: Value) -> Result<Value, String> {
    off_thread(state, move |a| a.invites_create(&batch)).await
}

pub async fn revoke(state: &AppState, id: i64) -> Result<Value, String> {
    off_thread(state, move |a| a.invites_revoke(id)).await
}

pub async fn revoke_code(state: &AppState, code: String) -> Result<Value, String> {
    off_thread(state, move |a| a.invites_revoke_code(&code)).await
}
