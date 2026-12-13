//! Plan and credit (`docs/PAYMENTS-DESIGN.md`): what the server says of the person's
//! plan and credit, and opening its billing page in the system browser, where they pay.
//! The app never handles a payment; the server credits it when Paddle says it went through.
//!
//! Store builds take no payments outside their store: the Mac App Store build (the
//! `appstore` feature) and the Microsoft Store's, whose updater lists no endpoints
//! (`tauri.microsoftstore.conf.json`). They are told the server takes none.

use super::CmdResult;
use crate::state::AppState;
use serde_json::{json, Value};
use tauri::{AppHandle, State};

/// Is this copy from a store, which takes payments through its own checkout only?
fn store_build(app: &AppHandle) -> bool {
    if cfg!(feature = "appstore") {
        return true;
    }
    app.config()
        .plugins
        .0
        .get("updater")
        .and_then(|u| u.get("endpoints"))
        .and_then(Value::as_array)
        .is_some_and(|e| e.is_empty())
}

/// The person's plan and credit, as `GET /v1/billing` gives them, or `{ "payments": false }`
/// when there is nothing to buy here: signed out, the library on this computer, a store
/// build, or a server that sells nothing (or is too old to).
#[tauri::command]
pub async fn billing_status(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Value> {
    state.check_token(&token)?;
    let off = json!({ "payments": false });
    if store_build(&app) {
        return Ok(off);
    }
    let Some(api) = state.api.clone().filter(|a| a.is_signed_in()) else {
        return Ok(off);
    };
    tauri::async_runtime::spawn_blocking(move || match api.billing() {
        Ok(Some(v)) => Ok(v),
        Ok(None) => Ok(off),
        Err(e) => Err(e.to_string()),
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Open the server's billing page in the system browser, signed in as this person by a
/// link that works once.
#[tauri::command]
pub async fn open_billing(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<()> {
    state.check(&token)?;
    if store_build(&app) {
        return Err("Buy credit in the store you installed Tinker from.".into());
    }
    let api = state
        .api
        .clone()
        .filter(|a| a.is_signed_in())
        .ok_or("Sign in to your Tinker server first.")?;
    let link = tauri::async_runtime::spawn_blocking(move || api.billing_link())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let url = crate::browser::normalize(&link)?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1"));
    if url.scheme() != "https" && !(url.scheme() == "http" && local) {
        return Err("The server sent an address that is not a web page.".into());
    }
    crate::files::open_url(url.as_str())
}
