//! The Speech card (`ui/js/commands/speech.js`): list the models, download,
//! choose and delete them, add one from a link or a file; and what a widget's speech recognition asks for
//! (`speech_status`, `speech_transcribe`). See `speech.rs`.

use super::{app_files::pick_open_path, save, CmdResult};
use crate::{
    speech as sp,
    state::{AppState, TaskId},
    tools::SysOp,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{atomic::AtomicBool, Arc, Mutex, OnceLock},
};
use tauri::{AppHandle, Emitter, State};
use tinker_core::speech::{self as core, Model, CANCELLED, NO_MODEL};

/// What an app that starts listening with no model is offered: the smallest, in many languages.
const OFFERED: &str = "whisper-tiny";

/// Downloads under way, by model id, with the flag that cancels each.
fn downloads() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    static D: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();
    D.get_or_init(Default::default)
}

#[derive(Serialize)]
pub struct Speech {
    models: Vec<Model>,
    /// Ids being downloaded right now (the card shows their progress).
    downloading: Vec<String>,
    /// The models apps speak with.
    voices: Vec<Model>,
    /// Bytes the models take on this computer.
    disk_used: u64,
}

fn chosen(state: &AppState) -> Option<String> {
    state.config.lock().unwrap().speech_model.clone()
}

fn chosen_voice(state: &AppState) -> Option<String> {
    state.config.lock().unwrap().voice_model.clone()
}

fn view(state: &AppState) -> Speech {
    let (models, voices) = (sp::models(), sp::voice_models());
    let mut downloading: Vec<String> = downloads().lock().unwrap().keys().cloned().collect();
    downloading.sort();
    Speech {
        models: models.list(chosen(state).as_deref()),
        downloading,
        voices: voices.list(chosen_voice(state).as_deref()),
        disk_used: models.disk_used() + voices.disk_used(),
    }
}

fn set_chosen(state: &AppState, id: Option<String>) -> CmdResult<()> {
    let mut cfg = state.config.lock().unwrap();
    cfg.speech_model = id;
    save(&cfg)
}

fn set_chosen_voice(state: &AppState, id: Option<String>) -> CmdResult<()> {
    let mut cfg = state.config.lock().unwrap();
    cfg.voice_model = id;
    save(&cfg)
}

fn known(id: &str) -> CmdResult<core::Entry> {
    sp::models()
        .find(id)
        .or_else(|| sp::voice_models().find(id))
        .ok_or_else(|| "No speech model by that name.".to_string())
}

fn is_voice(id: &str) -> bool {
    sp::voice_models().find(id).is_some()
}

#[tauri::command]
pub fn speech_list(state: State<'_, AppState>, token: String) -> CmdResult<Speech> {
    state.check(&token)?;
    Ok(view(&state))
}

/// Download a model from the catalog (resuming an interrupted download).
/// Progress comes as `speech://progress` events ({id, done, total}), then one
/// `speech://finished` ({id}). The first model installed becomes the one in use.
#[tauri::command]
pub async fn speech_download(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    id: String,
) -> CmdResult<Speech> {
    state.check(&token)?;
    install(&app, &state, &known(&id)?, false).await?;
    Ok(view(&state))
}

/// Download `entry`; with `offered`, the main window also shows how it goes
/// (`speech://offer`), since no card is open.
async fn install(
    app: &AppHandle,
    state: &AppState,
    entry: &core::Entry,
    offered: bool,
) -> CmdResult<()> {
    let id = &entry.id;
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut d = downloads().lock().unwrap();
        if d.contains_key(id) {
            return Err("This speech model is already downloading.".into());
        }
        d.insert(id.clone(), cancel.clone());
    }
    let voice = is_voice(id);
    let models = if voice {
        sp::voice_models()
    } else {
        sp::models()
    };
    let ready = if voice && models.is_added(id) {
        sp::prepare_voice(&state.http, &models, Some(entry), &cancel).await
    } else {
        Ok(())
    };
    let progress = |done: u64, total: u64| {
        let _ = app.emit(
            "speech://progress",
            json!({ "id": id, "done": done, "total": total }),
        );
        if offered {
            let _ = app.emit(
                "speech://offer",
                json!({ "name": entry.name, "done": done, "total": total }),
            );
        }
    };
    let result = match ready {
        Ok(()) => sp::download(&state.http, &models, entry, &cancel, progress).await,
        Err(e) => Err(e),
    };
    downloads().lock().unwrap().remove(id);
    let result = result.and_then(|()| installed(state, id));
    // Whatever came of it: a card opened since this began has no other way to know.
    let _ = app.emit("speech://finished", json!({ "id": id }));
    result
}

/// `id` is installed: the first model of its kind is why it was, so apps start using it.
fn installed(state: &AppState, id: &str) -> CmdResult<()> {
    if is_voice(id) {
        let now = sp::voice_models().chosen_after_install(chosen_voice(state).as_deref(), id);
        return set_chosen_voice(state, Some(now));
    }
    let now = sp::models().chosen_after_install(chosen(state).as_deref(), id);
    if chosen(state).as_deref() != Some(now.as_str()) {
        set_chosen(state, Some(now))?;
    }
    Ok(())
}

/// The models of a column of the card: "listen" (Whisper) or "speak" (voices).
fn shelf(kind: &str) -> CmdResult<tinker_core::speech::Models> {
    match kind {
        "listen" => Ok(sp::models()),
        "speak" => Ok(sp::voice_models()),
        _ => Err("No speech model by that name.".into()),
    }
}

/// Add a model from a link, to `speech_download` next. Answers the list and its id.
#[tauri::command]
pub fn speech_add_link(
    state: State<'_, AppState>,
    token: String,
    kind: String,
    url: String,
) -> CmdResult<(Speech, String)> {
    state.check(&token)?;
    let entry = shelf(&kind)?.add_link(&url)?;
    Ok((view(&state), entry.id))
}

/// Add a model from a file on this computer (copied into the app's folder and
/// checked). `None` when the person cancels the file dialog; else the list and its id.
#[tauri::command]
pub async fn speech_add_file(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    kind: String,
) -> CmdResult<Option<(Speech, String)>> {
    state.check(&token)?;
    let models = shelf(&kind)?;
    let picked = if kind == "listen" {
        pick_open_path(&app, "Add a listening model", "Whisper model", &["bin"]).await?
    } else {
        pick_open_path(&app, "Add a voice", "Piper voice", &["onnx", "bz2"]).await?
    };
    let Some(path) = picked else {
        return Ok(None);
    };
    if kind == "speak" {
        // Piper voices need espeak-ng's data; a plain .onnx does not bring it.
        sp::prepare_voice(&state.http, &models, None, &AtomicBool::new(false)).await?;
    }
    let entry = tauri::async_runtime::spawn_blocking(move || models.import(&path))
        .await
        .map_err(|e| e.to_string())??;
    installed(&state, &entry.id)?;
    Ok(Some((view(&state), entry.id)))
}

fn downloading() -> bool {
    !downloads().lock().unwrap().is_empty()
}

/// A widget started listening and no model is ready: offer to download
/// `OFFERED`, and answer `speech_status` afterwards, whatever the person chose.
#[tauri::command]
pub async fn speech_offer(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<Value> {
    state.check(&token)?;
    offer(&app, &state, task).await
}

pub(crate) async fn offer(app: &AppHandle, state: &AppState, task: TaskId) -> CmdResult<Value> {
    // Another tap, or the card, may be fetching a model already: wait for it, not a second question.
    while downloading() {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
    let now = status(state)?;
    if now["ready"] == true {
        return Ok(now);
    }
    let entry = known(OFFERED)?;
    let op = SysOp::SpeechModel {
        name: entry.name.clone(),
        size: entry.size,
    };
    if state.approvals.ask(app, state, task, "widget", &op).await {
        if let Err(error) = install(app, state, &entry, true).await {
            if error != CANCELLED {
                let _ = app.emit(
                    "speech://offer",
                    json!({ "name": entry.name, "error": error }),
                );
            }
        }
    }
    status(state)
}

/// Stop a download; what was downloaded stays, to resume from.
#[tauri::command]
pub fn speech_cancel(state: State<'_, AppState>, token: String, id: String) -> CmdResult<()> {
    state.check(&token)?;
    if let Some(flag) = downloads().lock().unwrap().get(&id) {
        flag.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    Ok(())
}

/// Make an installed model the one apps listen with.
#[tauri::command]
pub fn speech_use(state: State<'_, AppState>, token: String, id: String) -> CmdResult<Speech> {
    state.check(&token)?;
    known(&id)?;
    let voice = is_voice(&id);
    let models = if voice {
        sp::voice_models()
    } else {
        sp::models()
    };
    if !models.is_installed(&id) {
        return Err("Download this speech model first.".into());
    }
    if voice {
        set_chosen_voice(&state, Some(id))?;
    } else {
        set_chosen(&state, Some(id))?;
    }
    Ok(view(&state))
}

/// Apps speak with the system's voices again; the downloaded models stay.
#[tauri::command]
pub fn speech_use_system_voices(state: State<'_, AppState>, token: String) -> CmdResult<Speech> {
    state.check(&token)?;
    set_chosen_voice(&state, None)?;
    Ok(view(&state))
}

/// Delete a model's file (and what is left of an interrupted download).
#[tauri::command]
pub fn speech_delete(state: State<'_, AppState>, token: String, id: String) -> CmdResult<Speech> {
    state.check(&token)?;
    known(&id)?;
    if downloads().lock().unwrap().contains_key(&id) {
        return Err("This speech model is downloading: cancel it first.".into());
    }
    if is_voice(&id) {
        tinker_core::voices::unload();
        let voices = sp::voice_models();
        voices.delete(&id)?;
        tinker_core::voices::tidy(voices.dir());
        if chosen_voice(&state).as_deref() == Some(id.as_str()) {
            set_chosen_voice(&state, None)?;
        }
        return Ok(view(&state));
    }
    core::unload();
    sp::models().delete(&id)?;
    if chosen(&state).as_deref() == Some(id.as_str()) {
        set_chosen(&state, None)?;
    }
    Ok(view(&state))
}

/// For a widget's speech recognition: whether a model is ready, and the catalog.
#[tauri::command]
pub fn speech_status(state: State<'_, AppState>, token: String) -> CmdResult<Value> {
    state.check(&token)?;
    status(&state)
}

/// What `speech_status` answers (desktop widgets ask through their own command).
pub(crate) fn status(state: &AppState) -> CmdResult<Value> {
    serde_json::to_value(sp::models().status(chosen(state).as_deref())).map_err(|e| e.to_string())
}

/// Transcribe one utterance: `pcm` is base64 of 16-bit mono 16 kHz samples (at
/// most 30 s). Answers {text, lang}.
#[tauri::command]
pub async fn speech_transcribe(
    state: State<'_, AppState>,
    token: String,
    pcm: String,
    lang: Option<String>,
    prompt: Option<String>,
) -> CmdResult<Value> {
    state.check(&token)?;
    transcribe(&state, &pcm, lang, prompt).await
}

pub(crate) async fn transcribe(
    state: &AppState,
    pcm: &str,
    lang: Option<String>,
    prompt: Option<String>,
) -> CmdResult<Value> {
    let models = sp::models();
    let path = models
        .current_id(chosen(state).as_deref())
        .and_then(|id| models.path(&id))
        .ok_or_else(|| NO_MODEL.to_string())?;
    let pcm = core::pcm_from_base64(pcm)?;
    // The model runs for a while: off the async and UI threads.
    let out = tauri::async_runtime::spawn_blocking(move || {
        core::transcribe(&path, &pcm, lang.as_deref(), prompt.as_deref())
    })
    .await
    .map_err(|e| e.to_string())??;
    serde_json::to_value(out).map_err(|e| e.to_string())
}

/// For a widget's `speechSynthesis`: the voices it may add to the system's, if a
/// voice model is in use.
#[tauri::command]
pub fn voices_status(state: State<'_, AppState>, token: String) -> CmdResult<Value> {
    state.check(&token)?;
    voice_status(&state)
}

pub(crate) fn voice_status(state: &AppState) -> CmdResult<Value> {
    let models = sp::voice_models();
    let current = models.current_id(chosen_voice(state).as_deref());
    let voices = current
        .as_deref()
        .and_then(|id| {
            models
                .path(id)
                .map(|dir| tinker_core::voices::voices_at(&dir, id))
        })
        .unwrap_or_default();
    Ok(json!({ "ready": current.is_some(), "voices": voices }))
}

/// Say some text with a voice of the model in use: {pcm: base64 of 16-bit mono samples, rate}.
#[tauri::command]
pub async fn voices_say(
    state: State<'_, AppState>,
    token: String,
    voice: String,
    text: String,
    speed: Option<f32>,
) -> CmdResult<Value> {
    state.check(&token)?;
    voice_say(&state, voice, text, speed).await
}

pub(crate) async fn voice_say(
    state: &AppState,
    voice: String,
    text: String,
    speed: Option<f32>,
) -> CmdResult<Value> {
    use base64::Engine as _;
    let models = sp::voice_models();
    let (model, dir) = models
        .current_id(chosen_voice(state).as_deref())
        .and_then(|id| models.path(&id).map(|dir| (id, dir)))
        .ok_or_else(|| tinker_core::voices::NO_MODEL.to_string())?;
    // The model runs for a while: off the async and UI threads.
    let spoken = tauri::async_runtime::spawn_blocking(move || {
        tinker_core::voices::say(&dir, &model, &voice, &text, speed.unwrap_or(1.0))
    })
    .await
    .map_err(|e| e.to_string())??;
    let bytes: Vec<u8> = spoken.pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    Ok(json!({
        "pcm": base64::engine::general_purpose::STANDARD.encode(bytes),
        "rate": spoken.rate,
    }))
}
