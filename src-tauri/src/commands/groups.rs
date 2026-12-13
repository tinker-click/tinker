//! Groups (the Groups menu, `docs/GROUPS-DESIGN.md`): the calls to the library's server
//! for groups and blocks, sharing the app on screen into a group's gallery, and copying an
//! app of a gallery into your library to open it.

use super::{current_app_id, CmdResult};
use crate::state::{AppState, TaskId};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::State;
use tenkts_store::{ApiStore, CachedApp};

/// The library's server, while someone is signed in to it. Only a server has groups.
fn server(state: &AppState) -> CmdResult<Arc<ApiStore>> {
    state
        .api
        .clone()
        .filter(|a| a.is_signed_in())
        .ok_or_else(|| "Groups need a Tinker server: this library is only on this computer.".into())
}

async fn off_thread<T: Send + 'static>(
    f: impl FnOnce() -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

/// One call to the server's `/v1/groups…` or `/v1/blocks…` (`ui/js/commands/groups.js`
/// builds the path); nothing else can be reached through it.
#[tauri::command]
pub async fn group_call(
    state: State<'_, AppState>,
    token: String,
    method: String,
    path: String,
    body: Option<Value>,
) -> CmdResult<Value> {
    state.check(&token)?;
    let api = server(&state)?;
    off_thread(move || {
        api.groups_call(&method, &path, body.as_ref())
            .map_err(|e| e.to_string())
    })
    .await
}

/// Put the app on screen in a group's gallery.
#[tauri::command]
pub async fn group_share_current_app(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    group: String,
) -> CmdResult<()> {
    state.check(&token)?;
    let api = server(&state)?;
    let id = current_app_id(&state, task)?;
    off_thread(move || {
        api.groups_call(
            "POST",
            &format!("/v1/groups/{}/apps", path_part(&group)?),
            Some(&json!({ "app": id })),
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    })
    .await
}

#[derive(Serialize)]
pub struct Copied {
    /// The app in your library now.
    app_id: i64,
    title: String,
}

/// Copy an app of a group's gallery into your library (it starts out private), to open
/// it. One you already have, the same to the letter, is the one opened. Your own app is
/// opened as it is.
#[tauri::command]
pub async fn group_app_open(
    state: State<'_, AppState>,
    token: String,
    group: String,
    owner: String,
    app: i64,
    mine: bool,
) -> CmdResult<Copied> {
    state.check(&token)?;
    let api = server(&state)?;
    let library = state.cache.clone();
    off_thread(move || {
        let base = format!(
            "/v1/groups/{}/apps/{}/{app}",
            path_part(&group)?,
            path_part(&owner)?
        );
        let got = api
            .groups_call("GET", &base, None)
            .map_err(|e| e.to_string())?;
        let found: CachedApp = serde_json::from_value(got).map_err(|e| e.to_string())?;
        if mine {
            return Ok(Copied {
                app_id: app,
                title: found.title,
            });
        }
        if let Some(have) = library
            .find_by_html(&found.html)
            .map_err(|e| e.to_string())?
        {
            return Ok(Copied {
                app_id: have,
                title: found.title,
            });
        }
        let id = library
            .insert_app(&found.title, &found.title, &found.html, "shared", "", "")
            .map_err(|e| e.to_string())?;
        library
            .set_windows(id, &found.windows)
            .map_err(|e| e.to_string())?;
        if let Ok(Value::String(t)) = api.groups_call("GET", &format!("{base}/thumb"), None) {
            if t.starts_with("data:image/") {
                let _ = library.set_app_thumb(id, Some(&t));
            }
        }
        Ok(Copied {
            app_id: id,
            title: found.title,
        })
    })
    .await
}

/// An id as one part of a path: letters, digits, `-` and `_` only.
fn path_part(s: &str) -> CmdResult<&str> {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        Ok(s)
    } else {
        Err("Not a group.".into())
    }
}
