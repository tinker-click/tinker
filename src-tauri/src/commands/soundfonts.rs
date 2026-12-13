//! The Soundfonts card (`ui/js/commands/soundfonts.js`): list the fonts,
//! download, use and delete them, add one from a link or a file; and what a
//! widget's `tk.synth` asks for (`soundfont_current`). See `soundfonts.rs`.

use super::{app_files::pick_open_path, save, CmdResult};
use crate::{
    soundfonts::{self as sf, Entry, Font, Kind},
    state::AppState,
};
use serde::Serialize;
use serde_json::json;
use std::{
    collections::HashMap,
    sync::{atomic::AtomicBool, Arc, Mutex, OnceLock},
};
use tauri::{AppHandle, Emitter, State};

/// Downloads under way, by font id, with the flag that cancels each.
fn downloads() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    static D: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();
    D.get_or_init(Default::default)
}

#[derive(Serialize)]
pub struct Soundfonts {
    fonts: Vec<Font>,
    /// Ids being downloaded right now (the card shows their progress).
    downloading: Vec<String>,
}

fn chosen(state: &AppState) -> Option<String> {
    state.config.lock().unwrap().soundfont.clone()
}

fn view(state: &AppState) -> Soundfonts {
    let mut downloading: Vec<String> = downloads().lock().unwrap().keys().cloned().collect();
    downloading.sort();
    Soundfonts {
        fonts: sf::list(chosen(state).as_deref()),
        downloading,
    }
}

fn set_chosen(state: &AppState, id: Option<String>) -> CmdResult<()> {
    let mut cfg = state.config.lock().unwrap();
    cfg.soundfont = id.filter(|id| id != sf::BUILTIN_ID);
    save(&cfg)
}

fn known(id: &str) -> CmdResult<(Entry, Kind)> {
    sf::find(id).ok_or_else(|| "No SoundFont by that name.".to_string())
}

#[tauri::command]
pub fn soundfonts_list(state: State<'_, AppState>, token: String) -> CmdResult<Soundfonts> {
    state.check(&token)?;
    Ok(view(&state))
}

/// Download a font from the catalog, or one added from a link. Progress comes
/// as `soundfont://progress` events ({id, done, total}).
#[tauri::command]
pub async fn soundfont_download(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    id: String,
) -> CmdResult<Soundfonts> {
    state.check(&token)?;
    let (entry, kind) = known(&id)?;
    let url = entry
        .url
        .clone()
        .ok_or_else(|| "This SoundFont has no download link.".to_string())?;
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut d = downloads().lock().unwrap();
        if d.contains_key(&id) {
            return Err("This SoundFont is already downloading.".into());
        }
        d.insert(id.clone(), cancel.clone());
    }
    let expect = match kind {
        Kind::Curated => entry.sha256.as_deref().map(|sha| (entry.size, sha)),
        _ => None,
    };
    let result = sf::download(&state.http, &id, &url, expect, &cancel, |done, total| {
        let _ = app.emit(
            "soundfont://progress",
            json!({ "id": id, "done": done, "total": total }),
        );
    })
    .await;
    downloads().lock().unwrap().remove(&id);
    let size = result?;
    if kind == Kind::Added {
        let mut list = sf::added();
        if let Some(e) = list.iter_mut().find(|e| e.id == id) {
            e.size = size;
        }
        sf::save_added(&list)?;
    }
    Ok(view(&state))
}

#[tauri::command]
pub fn soundfont_cancel(state: State<'_, AppState>, token: String, id: String) -> CmdResult<()> {
    state.check(&token)?;
    if let Some(flag) = downloads().lock().unwrap().get(&id) {
        flag.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    Ok(())
}

/// Make a downloaded font the one every app plays.
#[tauri::command]
pub fn soundfont_use(
    state: State<'_, AppState>,
    token: String,
    id: String,
) -> CmdResult<Soundfonts> {
    state.check(&token)?;
    known(&id)?;
    if !sf::is_downloaded(&id) {
        return Err("Download this SoundFont first.".into());
    }
    set_chosen(&state, Some(id))?;
    Ok(view(&state))
}

/// Delete a downloaded font's file; one the person added is removed from the
/// list as well. The current one gives way to the built-in font.
#[tauri::command]
pub fn soundfont_delete(
    state: State<'_, AppState>,
    token: String,
    id: String,
) -> CmdResult<Soundfonts> {
    state.check(&token)?;
    let (_, kind) = known(&id)?;
    if kind == Kind::Builtin {
        return Err("The built-in SoundFont cannot be deleted.".into());
    }
    sf::remove_file(&id)?;
    if kind == Kind::Added {
        let mut list = sf::added();
        list.retain(|e| e.id != id);
        sf::save_added(&list)?;
    }
    if chosen(&state).as_deref() == Some(id.as_str()) {
        set_chosen(&state, None)?;
    }
    Ok(view(&state))
}

/// Add a font from a link (then `soundfont_download` it). Answers the list and the new id.
#[tauri::command]
pub fn soundfont_add_url(
    state: State<'_, AppState>,
    token: String,
    url: String,
    name: Option<String>,
) -> CmdResult<(Soundfonts, String)> {
    state.check(&token)?;
    let url = url.trim().to_string();
    let parsed = reqwest::Url::parse(&url).map_err(|_| format!("Not a valid address: {url}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Only http and https addresses can be opened.".into());
    }
    let mut list = sf::added();
    if let Some(e) = list.iter().find(|e| e.url.as_deref() == Some(url.as_str())) {
        return Ok((view(&state), e.id.clone()));
    }
    let id = sf::new_id();
    let name = name
        .map(|n| n.trim().chars().take(80).collect::<String>())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| sf::name_from(parsed.path()));
    list.push(Entry {
        id: id.clone(),
        name,
        homepage: Some(format!(
            "{}://{}",
            parsed.scheme(),
            parsed.host_str().unwrap_or_default()
        )),
        url: Some(url),
        ..Default::default()
    });
    sf::save_added(&list)?;
    Ok((view(&state), id))
}

/// Add a font from a file on this computer (copied into the app's folder).
/// `None` when the person cancels the file dialog.
#[tauri::command]
pub async fn soundfont_add_file(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Option<Soundfonts>> {
    state.check(&token)?;
    let Some(path) = pick_open_path(
        &app,
        "Add a SoundFont",
        "SoundFont",
        &["sf2", "sf3", "dls", "zip"],
    )
    .await?
    else {
        return Ok(None);
    };
    let id = sf::new_id();
    let src = path.clone();
    let id2 = id.clone();
    let size = tauri::async_runtime::spawn_blocking(move || sf::install(&src, &id2))
        .await
        .map_err(|e| e.to_string())??;
    let mut list = sf::added();
    list.push(Entry {
        id,
        name: sf::name_from(&path.to_string_lossy()),
        size,
        ..Default::default()
    });
    sf::save_added(&list)?;
    Ok(Some(view(&state)))
}

/// For a widget's `tk.synth`: where to load the synthesizer and the current
/// font from, and the font's credits (its license may ask for them).
#[tauri::command]
pub fn soundfont_current(
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<serde_json::Value> {
    state.check(&token)?;
    current(&state)
}

/// What `soundfont_current` answers (desktop widgets ask through their own command).
pub(crate) fn current(state: &AppState) -> CmdResult<serde_json::Value> {
    let id = sf::current_id(chosen(state).as_deref());
    let (entry, _) = known(&id)?;
    let (synth, worklet) = crate::widgets::synth_urls();
    Ok(json!({
        "id": id,
        "url": format!("/{}{id}?v={}", crate::widgets::SOUNDFONT_PATH, sf::version(&id)),
        "synth": synth,
        "worklet": worklet,
        "name": entry.name,
        "author": entry.author,
        "license": entry.license,
        "license_url": entry.license_url,
        "homepage": entry.homepage,
    }))
}
