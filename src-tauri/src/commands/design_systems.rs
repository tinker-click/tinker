//! Design systems (`create_design_system`) kept in the library, so every device
//! signed in to the same account gets them, plus the built-in ones that ship with
//! the app (`tinker_core::design::builtin_design_systems`). The Design systems card
//! (`ui/js/commands/design-systems.js`) lists, edits and deletes the account's own;
//! the model reads any of them back with `get_design_system`. The account also keeps which
//! one its new apps use (`design_system_choice`), picked in the composer's strip
//! (`ui/js/composer/ds-ask.js`) or the card, or that it skipped the question.
//! On a server the account can make its own public, and use a copy of other people's.

use super::CmdResult;
use crate::state::AppState;
use serde_json::{json, Value};
use tauri::State;
use tinker_core::design::{design_system_spec, is_builtin_design_system};

/// Meta entry holding the design systems: a JSON array, each with its `id`, newest last.
const KEY: &str = "design_systems";
/// Meta entry holding the account's choice: `{"selected": id or null, "skipped": bool}`.
const CHOICE_KEY: &str = "design_system_choice";

/// A meta entry of the account. Fails when the server cannot be asked, so a
/// network error never passes for "no value".
pub(super) fn meta_get(state: &AppState, key: &str) -> Result<Option<String>, String> {
    match &state.api {
        Some(api) => api.meta_lookup(key).map_err(|e| e.to_string()),
        None => Ok(state.cache.meta_get(key)),
    }
}

pub(super) fn meta_set(state: &AppState, key: &str, text: &str) -> Result<(), String> {
    match &state.api {
        Some(api) => api.meta_store(key, text).map_err(|e| e.to_string()),
        None => {
            state.cache.meta_set(key, text);
            Ok(())
        }
    }
}

/// The saved list.
pub fn load(state: &AppState) -> Result<Vec<Value>, String> {
    Ok(meta_get(state, KEY)?
        .and_then(|s| serde_json::from_str::<Vec<Value>>(&s).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|d| d["id"].as_str().is_some_and(|id| id.starts_with("ds-")))
        .collect())
}

/// The account's own, then the built-in ones (`tinker_core::design::all`).
pub fn all(state: &AppState) -> Result<Vec<Value>, String> {
    Ok(tinker_core::design::all(&load(state)?))
}

fn store(state: &AppState, list: &[Value]) -> Result<(), String> {
    meta_set(state, KEY, &Value::from(list.to_vec()).to_string())
}

/// The account's choice, with `selected` only while that design system still exists.
pub fn choice(state: &AppState) -> Result<Value, String> {
    let saved: Value = meta_get(state, CHOICE_KEY)?
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let list = all(state)?;
    let selected = saved["selected"]
        .as_str()
        .map(tinker_core::design::current_id)
        .filter(|id| list.iter().any(|d| d["id"] == id.as_str()));
    Ok(json!({ "selected": selected, "skipped": saved["skipped"] == true }))
}

/// The design system the account's new apps use, if one is selected.
/// Read on every request, so the list is only read when one is.
pub fn selected(state: &AppState) -> Result<Option<Value>, String> {
    let saved: Value = meta_get(state, CHOICE_KEY)?
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let Some(id) = saved["selected"]
        .as_str()
        .map(tinker_core::design::current_id)
    else {
        return Ok(None);
    };
    Ok(all(state)?.into_iter().find(|d| d["id"] == id.as_str()))
}

/// Keep a checked design system from `create_design_system`, replacing one of the same name.
pub fn keep(state: &AppState, ds: &Value) -> Result<(), String> {
    let mut list = load(state)?;
    tinker_core::design::keep(&mut list, ds);
    store(state, &list)
}

/// The one called `name` (by name or id, ignoring case), the account's own or a built-in one.
pub fn find(state: &AppState, name: &str) -> Result<Option<Value>, String> {
    let want = name.trim().to_lowercase();
    let id = tinker_core::design::design_system_id(name);
    Ok(all(state)?.into_iter().find(|d| {
        d["id"] == id.as_str() || d["name"].as_str().is_some_and(|n| n.to_lowercase() == want)
    }))
}

/// The account's design systems and the built-in ones.
#[tauri::command]
pub fn get_design_systems(state: State<'_, AppState>, token: String) -> CmdResult<Vec<Value>> {
    state.check(&token)?;
    all(&state)
}

/// Save a design system edited in the card. `id` is the one it had, so a
/// renamed one replaces itself where it was; answers the design systems.
/// A built-in one is never changed (`copy_design_system` makes the account's own copy).
#[tauri::command]
pub fn save_design_system(
    state: State<'_, AppState>,
    token: String,
    id: Option<String>,
    spec: Value,
) -> CmdResult<Vec<Value>> {
    state.check(&token)?;
    let mut ds = design_system_spec(&spec)?;
    let mut list = load(&state)?;
    let new_id = ds["id"].as_str().unwrap_or_default().to_string();
    let own = |id: &str| list.iter().any(|d| d["id"] == id);
    if is_builtin_design_system(&new_id) {
        return Err(format!(
            "The name \"{}\" is reserved. Choose another name.",
            ds["name"].as_str().unwrap_or_default()
        ));
    }
    let old = id.filter(|old| own(old)).unwrap_or_else(|| new_id.clone());
    if new_id != old && own(&new_id) {
        return Err(format!(
            "There is already a design system called \"{}\".",
            ds["name"].as_str().unwrap_or_default()
        ));
    }
    match list.iter().position(|d| d["id"] == old) {
        Some(at) => {
            // Edited or renamed, a public one stays public.
            if list[at]["public"] == true {
                ds["public"] = json!(true);
            }
            list[at] = ds;
        }
        None => list.push(ds),
    }
    store(&state, &list)?;
    // A renamed design system that new apps use stays the one they use.
    let now = choice(&state)?;
    if new_id != old && now["selected"].is_null() {
        let saved: Value = meta_get(&state, CHOICE_KEY)?
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if saved["selected"] == old.as_str() {
            meta_set(
                &state,
                CHOICE_KEY,
                &json!({ "selected": new_id, "skipped": now["skipped"] }).to_string(),
            )?;
        }
    }
    all(&state)
}

/// Delete a design system from the account; answers the design systems left.
/// A built-in one cannot be deleted (one of the account's own of the same name can).
#[tauri::command]
pub fn delete_design_system(
    state: State<'_, AppState>,
    token: String,
    id: String,
) -> CmdResult<Vec<Value>> {
    state.check(&token)?;
    let mut list = load(&state)?;
    list.retain(|d| d["id"] != id.as_str());
    store(&state, &list)?;
    all(&state)
}

/// Copy a built-in design system to the account's own under a new name, which nothing in
/// its list may have. Answers the copy's id and the design systems.
#[tauri::command]
pub fn copy_design_system(
    state: State<'_, AppState>,
    token: String,
    id: String,
    name: String,
) -> CmdResult<Value> {
    state.check(&token)?;
    let mut list = load(&state)?;
    let copy = tinker_core::design::copy_builtin(&mut list, &id, &name)?;
    store(&state, &list)?;
    Ok(json!({ "id": copy, "list": all(&state)? }))
}

/// Make one of the account's design systems public (or private again): it then shows
/// in other people's card. Answers the design systems.
#[tauri::command]
pub fn set_design_system_public(
    state: State<'_, AppState>,
    token: String,
    id: String,
    public: bool,
) -> CmdResult<Vec<Value>> {
    state.check(&token)?;
    if state.api.is_none() {
        return Err("Sharing design systems needs a Tinker server.".into());
    }
    let mut list = load(&state)?;
    tinker_core::design::set_public(&mut list, &id, public)?;
    store(&state, &list)?;
    all(&state)
}

/// The design systems other people on the server made public, without their guides (none
/// with the local library).
#[tauri::command]
pub async fn public_design_systems(
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Vec<Value>> {
    state.check(&token)?;
    let Some(api) = state.api.clone() else {
        return Ok(Vec::new());
    };
    tauri::async_runtime::spawn_blocking(move || api.public_design_systems_brief())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// One design system someone else made public, with its guide; none when it no longer is.
#[tauri::command]
pub async fn public_design_system(
    state: State<'_, AppState>,
    token: String,
    id: String,
) -> CmdResult<Option<Value>> {
    state.check(&token)?;
    let Some(api) = state.api.clone() else {
        return Ok(None);
    };
    tauri::async_runtime::spawn_blocking(move || api.public_design_system(&id))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Use a design system someone else made public: the account gets its own copy, private
/// and free to change or share, and its new apps use that. Answers the copy's id and
/// the design systems.
#[tauri::command]
pub async fn use_public_design_system(
    state: State<'_, AppState>,
    token: String,
    id: String,
) -> CmdResult<Value> {
    state.check(&token)?;
    let Some(api) = state.api.clone() else {
        return Err("Sharing design systems needs a Tinker server.".into());
    };
    let shared = tauri::async_runtime::spawn_blocking(move || api.public_design_system(&id))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?
        .ok_or("That design system is no longer public.")?;
    let mut list = load(&state)?;
    let copy = tinker_core::design::copy_public(&mut list, &shared)?;
    store(&state, &list)?;
    let skipped = choice(&state)?["skipped"].clone();
    meta_set(
        &state,
        CHOICE_KEY,
        &json!({ "selected": copy, "skipped": skipped }).to_string(),
    )?;
    Ok(json!({ "id": copy, "list": all(&state)? }))
}

/// Which design system the account's new apps use, and whether it skipped the question.
#[tauri::command]
pub fn get_design_system_choice(state: State<'_, AppState>, token: String) -> CmdResult<Value> {
    state.check(&token)?;
    choice(&state)
}

/// Select the design system new apps use (`selected`: an id, or none to stop using one), or
/// skip the composer's question for good (`skipped`). Answers the choice.
#[tauri::command]
pub fn set_design_system_choice(
    state: State<'_, AppState>,
    token: String,
    selected: Option<String>,
    skipped: Option<bool>,
) -> CmdResult<Value> {
    state.check(&token)?;
    let now = choice(&state)?;
    if let Some(id) = &selected {
        if !all(&state)?.iter().any(|d| d["id"] == id.as_str()) {
            return Err("That design system no longer exists.".into());
        }
    }
    let skipped = skipped.unwrap_or(now["skipped"] == true);
    meta_set(
        &state,
        CHOICE_KEY,
        &json!({ "selected": selected, "skipped": skipped }).to_string(),
    )?;
    choice(&state)
}
