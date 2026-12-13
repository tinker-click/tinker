//! App versions.

use super::app_files::{show_fresh, Opened};
use super::{current_app_id, CmdResult};
use crate::state::{AppState, TaskId};
use tauri::{AppHandle, State};

/// `/app-versions`: every saved version of the app on screen.
#[tauri::command]
pub async fn app_versions(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<serde_json::Value> {
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    let list = state
        .cache
        .versions(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "That app is no longer in the library.".to_string())?;
    let mut out = serde_json::to_value(&list).map_err(|e| e.to_string())?;
    // A copy from the gallery: who made the original, when, and how it is rated.
    // Left out when the original is private again or the server cannot be reached.
    // The original's prompts, when its owner made them public: { by, prompts }.
    if let Some(shared) = state
        .cache
        .meta_get(&format!("shared_prompts.{id}"))
        .and_then(|v| serde_json::from_str::<serde_json::Value>(&v).ok())
    {
        out["shared_prompts"] = shared;
    }
    let origin = state.cache.meta_get(&format!("origin.{id}"));
    if let (Some(origin), Some(api)) = (origin, state.api.clone()) {
        let found = tauri::async_runtime::spawn_blocking(move || {
            let (owner, app_id) = origin
                .split_once('/')
                .and_then(|(o, i)| Some((o.to_string(), i.parse::<i64>().ok()?)))?;
            api.public_app_info(&owner, app_id).ok()?
        })
        .await
        .map_err(|e| e.to_string())?;
        if let Some(a) = found {
            out["origin"] = serde_json::json!({
                "owner_name": a.owner_name,
                "created_at": a.created_at,
                "rating": a.rating,
                "ratings": a.ratings,
            });
        }
    }
    Ok(out)
}

/// What one version changed compared with the version before it.
#[tauri::command]
pub fn app_version_diff(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    version: i64,
) -> CmdResult<crate::cache::VersionDiff> {
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    state
        .cache
        .version_diff(id, version)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "That version no longer exists.".into())
}

/// The history's Try: serve version `version` (its number) of the app on screen
/// as a page of its own and return its widget id. Nothing changes: the app,
/// its versions and the conversation stay as they are until Make current.
#[tauri::command]
pub fn app_version_preview(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    version: i64,
) -> CmdResult<String> {
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    let (_, _, html, _) = state
        .cache
        .app_source(id, Some(version))
        .map_err(|e| e.to_string())?
        .ok_or("That version no longer exists.")?;
    Ok(state.widgets.insert_preview(html))
}

/// Make an older version the current app and show it as a fresh conversation.
#[tauri::command]
pub async fn app_version_restore(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    version: i64,
) -> CmdResult<Opened> {
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    let number = state
        .cache
        .restore_version(id, version)
        .map_err(|e| e.to_string())?
        .ok_or("That version no longer exists.")?;
    let hit = state
        .cache
        .get(id)
        .map_err(|e| e.to_string())?
        .ok_or("That app is no longer in the library.")?;
    let prompt = state
        .cache
        .meta(id)
        .ok()
        .flatten()
        .map(|(_, p)| p.split(" → ").next().unwrap_or_default().to_string())
        .unwrap_or_default();
    let title = hit.title.clone();
    show_fresh(
        &app,
        &state,
        task,
        hit,
        &prompt,
        &format!("Version {number} is now the current app."),
    )
    .await;
    Ok(Opened {
        title,
        prompt,
        path: String::new(),
    })
}

/// `/app-undo` (`delta` -1) and `/app-redo` (1): show the neighbouring version
/// of the app on screen as a fresh conversation. `None` when there is none.
#[tauri::command]
pub async fn app_step(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    delta: i64,
) -> CmdResult<Option<Opened>> {
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    let Some(number) = state
        .cache
        .step_version(id, delta)
        .map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };
    let hit = state
        .cache
        .get(id)
        .map_err(|e| e.to_string())?
        .ok_or("That app is no longer in the library.")?;
    let prompt = state
        .cache
        .meta(id)
        .ok()
        .flatten()
        .map(|(_, p)| p.split(" → ").next().unwrap_or_default().to_string())
        .unwrap_or_default();
    let title = hit.title.clone();
    show_fresh(
        &app,
        &state,
        task,
        hit,
        &prompt,
        &format!("Version {number} is now the current app."),
    )
    .await;
    Ok(Some(Opened {
        title,
        prompt,
        path: String::new(),
    }))
}
