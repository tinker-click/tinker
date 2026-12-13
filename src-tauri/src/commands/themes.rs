//! Custom themes (`create_theme`) kept in the library, so every device signed
//! in to the same account gets them. The window keeps a copy in localStorage
//! (`ui/theme.js`) for a quick start; the library's list wins when it can be read.

use super::CmdResult;
use crate::state::AppState;
use serde_json::{json, Value};
use tauri::State;

/// Meta entry holding the themes: a JSON array of specs, each with its `id`,
/// newest last. The iOS app reads and writes the same entry.
const KEY: &str = "custom_themes";

/// A theme's id from its name, as `tkThemes.addCustom` makes it.
pub fn theme_id(name: &str) -> String {
    let mut slug = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    format!("custom-{}", if slug.is_empty() { "theme" } else { slug })
}

/// The saved list; `None` when nothing was ever saved. Fails when the server
/// cannot be asked, so a network error never passes for an empty list.
fn load(state: &AppState) -> Result<Option<Vec<Value>>, String> {
    let raw = match &state.api {
        Some(api) => api.meta_lookup(KEY).map_err(|e| e.to_string())?,
        None => state.cache.meta_get(KEY),
    };
    Ok(raw.map(|s| {
        serde_json::from_str::<Vec<Value>>(&s)
            .unwrap_or_default()
            .into_iter()
            .filter(|t| t["id"].as_str().is_some_and(|id| id.starts_with("custom-")))
            .collect()
    }))
}

fn store(state: &AppState, themes: &[Value]) -> Result<(), String> {
    let text = Value::from(themes.to_vec()).to_string();
    match &state.api {
        Some(api) => api.meta_store(KEY, &text).map_err(|e| e.to_string()),
        None => {
            state.cache.meta_set(KEY, &text);
            Ok(())
        }
    }
}

/// Keep a theme from `create_theme` (replacing one of the same name).
pub fn keep(state: &AppState, spec: &Value) -> Result<(), String> {
    let mut theme = spec.clone();
    let id = theme_id(spec["name"].as_str().unwrap_or_default());
    theme["id"] = json!(id);
    let mut themes = load(state)?.unwrap_or_default();
    // A public theme made again stays public.
    if themes
        .iter()
        .any(|t| t["id"] == id.as_str() && t["public"] == true)
    {
        theme["public"] = json!(true);
    }
    themes.retain(|t| t["id"] != id.as_str());
    themes.push(theme);
    store(state, &themes)
}

/// The account's custom themes. The first time, when the library has none
/// yet, the ones this window kept on its own (`local`) are saved there.
#[tauri::command]
pub fn get_custom_themes(
    state: State<'_, AppState>,
    token: String,
    local: Vec<Value>,
) -> CmdResult<Vec<Value>> {
    state.check(&token)?;
    if let Some(themes) = load(&state)? {
        return Ok(themes);
    }
    let local: Vec<Value> = local
        .into_iter()
        .filter(|t| t["id"].as_str().is_some_and(|id| id.starts_with("custom-")))
        .collect();
    if !local.is_empty() {
        store(&state, &local)?;
    }
    Ok(local)
}

/// Delete a custom theme from the account; answers the themes left.
#[tauri::command]
pub fn delete_custom_theme(
    state: State<'_, AppState>,
    token: String,
    id: String,
) -> CmdResult<Vec<Value>> {
    state.check(&token)?;
    let mut themes = load(&state)?.unwrap_or_default();
    themes.retain(|t| t["id"] != id.as_str());
    store(&state, &themes)?;
    Ok(themes)
}

/// Make one of the account's themes public (or private again): it then shows
/// in other people's /theme. Answers the account's themes.
#[tauri::command]
pub fn set_custom_theme_public(
    state: State<'_, AppState>,
    token: String,
    id: String,
    public: bool,
) -> CmdResult<Vec<Value>> {
    state.check(&token)?;
    if state.api.is_none() {
        return Err("Sharing themes needs a Tinker server.".into());
    }
    let mut themes = load(&state)?.unwrap_or_default();
    let theme = themes
        .iter_mut()
        .find(|t| t["id"] == id.as_str())
        .ok_or("There is no such theme.")?;
    if public {
        theme["public"] = json!(true);
    } else if let Some(t) = theme.as_object_mut() {
        t.remove("public");
    }
    store(&state, &themes)?;
    Ok(themes)
}

/// The themes other people on the server made public, without their logos (none with the
/// local library).
#[tauri::command]
pub async fn public_themes(state: State<'_, AppState>, token: String) -> CmdResult<Vec<Value>> {
    state.check(&token)?;
    let Some(api) = state.api.clone() else {
        return Ok(Vec::new());
    };
    tauri::async_runtime::spawn_blocking(move || api.public_themes_brief())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// One theme someone else made public, with its logo; none when it no longer is.
#[tauri::command]
pub async fn public_theme(
    state: State<'_, AppState>,
    token: String,
    id: String,
) -> CmdResult<Option<Value>> {
    state.check(&token)?;
    let Some(api) = state.api.clone() else {
        return Ok(None);
    };
    tauri::async_runtime::spawn_blocking(move || api.public_theme(&id))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::theme_id;

    #[test]
    fn ids_match_the_window() {
        assert_eq!(theme_id("Sage Leaf"), "custom-sage-leaf");
        assert_eq!(theme_id("  ACME  Corp! "), "custom-acme-corp");
        assert_eq!(theme_id("Café"), "custom-caf");
        assert_eq!(theme_id("!!!"), "custom-theme");
    }
}
