//! Shared data on GUN, the desktop's side (docs/GUN-SHARED-DATA-DESIGN.md): this
//! account's key pair, kept in the keychain and never shown to an app, and the server
//! calls that go with it. The data itself is handled in the host page
//! (`ui/js/data/desktop.js`), which asks for the pair here.

use super::{current_app_id, CmdResult};
use crate::state::{AppState, TaskId};
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::State;
use tenkts_store::ApiStore;

/// The server the account's pages and shared data are on, signed in: the library's own,
/// or the gallery server for a library on this computer (as `publish.rs`).
fn api(state: &AppState) -> Result<Arc<ApiStore>, String> {
    let api = super::public::gallery_api(state.api.clone())?;
    if !api.is_signed_in() {
        return Err("Sign in to your Tinker account to share data.".into());
    }
    Ok(api)
}

fn keychain_name(server: &str, account: &str) -> String {
    format!("gun-pair:{}:{account}", server.trim_end_matches('/'))
}

/// Where this account's GUN pub is remembered, to tell which spaces are its own.
pub(super) fn owner_key(account: &str) -> String {
    format!("gun-owner:{account}")
}

/// `{account, relay, arbiter, pair}`. The pair is the account's own on every device: the
/// server keeps it sealed (`server/src/auth/gun.rs`), so a device without one takes it
/// from there, and a device that made one before the server kept pairs hands it over now.
/// `null` until the first device makes it (`gun_identity_save`); `relay` is `null` when
/// the server keeps no shared data.
#[tauri::command]
pub async fn gun_identity(state: State<'_, AppState>, token: String) -> CmdResult<Value> {
    state.check(&token)?;
    let api = api(&state)?;
    let cache = state.cache.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let me = api
            .me()
            .map_err(|e| e.to_string())?
            .ok_or("Sign in to your Tinker account to share data.")?;
        let Some((relay, arbiter)) = api.gun() else {
            return Ok(json!({ "account": me.id, "relay": null, "arbiter": null, "pair": null }));
        };
        let (relay, arbiter) = (relay.to_string(), arbiter.map(str::to_string));
        let name = keychain_name(api.url(), &me.id);
        let here =
            crate::secrets::named(&name).and_then(|s| serde_json::from_str::<Value>(&s).ok());
        let kept = api.gun_pair().map_err(|e| e.to_string())?;
        let pair = match (here, kept) {
            // The server's is the account's: another device may have been first.
            (here, Some(kept)) => {
                if here.as_ref() != Some(&kept) {
                    crate::secrets::set_named(&name, &kept.to_string())
                        .map_err(|e| e.to_string())?;
                }
                Some(kept)
            }
            // Made here before the server kept pairs: keep it there for the other devices.
            (Some(here), None) => {
                api.gun_save_pair(&here).map_err(|e| e.to_string())?;
                Some(here)
            }
            (None, None) => None,
        };
        if let Some(pub_key) = pair.as_ref().and_then(|p| p["pub"].as_str()) {
            cache.meta_set(&owner_key(&me.id), pub_key);
        }
        Ok(json!({ "account": me.id, "relay": relay, "arbiter": arbiter, "pair": pair }))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Keep the pair the host page made: on the server first (sealed there, for the account's
/// other devices; a pair it refuses is not kept), then in this device's keychain.
#[tauri::command]
pub async fn gun_identity_save(
    state: State<'_, AppState>,
    token: String,
    pair: Value,
) -> CmdResult<()> {
    state.check(&token)?;
    let api = api(&state)?;
    if ["pub", "priv", "epub", "epriv"]
        .iter()
        .any(|k| pair[k].as_str().is_none())
    {
        return Err("That is not a key pair.".into());
    }
    let pair = json!({ "pub": pair["pub"], "priv": pair["priv"], "epub": pair["epub"], "epriv": pair["epriv"] });
    let cache = state.cache.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let me = api
            .me()
            .map_err(|e| e.to_string())?
            .ok_or("Sign in to your Tinker account to share data.")?;
        api.gun_save_pair(&pair).map_err(|e| e.to_string())?;
        crate::secrets::set_named(&keychain_name(api.url(), &me.id), &pair.to_string())
            .map_err(|e| e.to_string())?;
        cache.meta_set(&owner_key(&me.id), pair["pub"].as_str().unwrap_or_default());
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Someone's public keys and name by address: `null` when nobody with sharing keys has it.
#[tauri::command]
pub async fn gun_lookup(
    state: State<'_, AppState>,
    token: String,
    email: String,
) -> CmdResult<Value> {
    state.check(&token)?;
    let api = api(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        Ok(api
            .gun_lookup(email.trim())
            .map_err(|e| e.to_string())?
            .unwrap_or(Value::Null))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Have the super node keep app `uid`'s data although it is not published.
#[tauri::command]
pub async fn gun_keep(state: State<'_, AppState>, token: String, uid: String) -> CmdResult<()> {
    state.check(&token)?;
    let api = api(&state)?;
    tauri::async_runtime::spawn_blocking(move || api.gun_keep(&uid).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

/// The app on screen's lasting id and declared collections, for Share data with….
#[tauri::command]
pub async fn gun_current_app(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<Value> {
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    let app = state
        .cache
        .get(id)
        .map_err(|e| e.to_string())?
        .ok_or("That app is no longer in the library.")?;
    let shared = super::publish::shared_of_html(&app.html);
    let uid = super::publish::app_uid(&state, id);
    // Shared with this account by someone else: `<owner>/<uid>` of their space.
    let space = state.cache.meta_get(&super::publish::gun_app_key(id));
    Ok(json!({ "uid": uid, "title": app.title, "shared": shared, "space": space }))
}
