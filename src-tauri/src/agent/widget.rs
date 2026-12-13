//! Calls from a running widget through the `tinker` bridge.

use super::windows::{put_window, save_windows};
use crate::{
    state::{AppState, TaskId},
    tools::{self, SysOp},
};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tinker_core::shown::{self, Record};

/// Execute a system operation requested by a widget, with approval.
pub async fn widget_op(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    method: &str,
    args: &Value,
) -> Result<Value, String> {
    // `apps_open` with a window of 1 or more shows the app in an extra window
    // in place; the host page then leaves the caller alone (without one, or
    // with window 0, it opens the app as a library app of its own).
    let extra_window = if method == "apps_open" {
        Some(tools::window_arg(args, 0)?).filter(|w| *w >= 1)
    } else {
        None
    };
    let task_state = state.task(task);
    if let Some(index) = extra_window {
        // Fail before asking the user when the window cannot be opened.
        let convo = task_state.conversation.try_lock().map_err(|_| {
            "The assistant is working on this screen; try again in a moment.".to_string()
        })?;
        if index > convo.windows.count() {
            return Err(format!(
                "Windows are numbered one after another: {} is the next one to open.",
                convo.windows.count()
            ));
        }
    }
    // Connector tools never use the shared folders: skip asking the library
    // (a request when it is on a server) for every call an app makes.
    let shared = if crate::connectors::find_tool(method).is_some() {
        Vec::new()
    } else {
        state.cache.folders()
    };
    let op = SysOp::parse(method, args, &shared)?;
    if !state.approvals.ask(app, state, task, "widget", &op).await {
        return Err("The user denied this action.".into());
    }
    let result = op.execute(state).await?;
    note_shown(state, task, method, args, &result);
    if let Some(index) = extra_window {
        let id = result["id"]
            .as_i64()
            .ok_or("The app library did not return an id.")?;
        let hit = state
            .cache
            .get(id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("There is no app #{id} in the library."))?;
        let _ = state.cache.touch(id);
        let mut convo = task_state.conversation.try_lock().map_err(|_| {
            "The assistant is working on this screen; try again in a moment.".to_string()
        })?;
        put_window(
            app,
            state,
            task,
            &mut convo.windows,
            index,
            hit.title,
            hit.html,
            None,
            false,
        )?;
        // The windows are saved with the app on screen like any others.
        save_windows(state, &convo);
    }
    Ok(result)
}

/// What the app on screen showed, kept for a while: `(library, app id)` → (when its version
/// was read, the version, its record). A gallery reads many pictures at once, and the
/// library may be on a server, so the app is not read again for each of them.
type Known = HashMap<(usize, i64), (Instant, String, Record)>;

/// How long the version of the app on screen is trusted before it is read again.
const VERSION_FOR: Duration = Duration::from_secs(5);

/// Note a picture the app on screen showed (a stored picture, a picture in a shared folder
/// or from the web), so that publishing it offers the pictures it needs (`tinker_core::shown`).
/// Nothing is noted while the assistant is changing the app, or for a call that read no picture.
fn note_shown(state: &AppState, task: TaskId, method: &str, args: &Value, result: &Value) {
    let Some(picture) = shown::from_call(method, args, result) else {
        return;
    };
    let Some(id) = state
        .task(task)
        .conversation
        .try_lock()
        .ok()
        .and_then(|c| c.app.as_ref().map(|(id, _)| *id))
    else {
        return;
    };
    static KNOWN: OnceLock<Mutex<Known>> = OnceLock::new();
    let library = Arc::as_ptr(&state.cache) as *const () as usize;
    let key = (library, id);
    let fresh = KNOWN
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .get(&key)
        .is_some_and(|(at, ..)| at.elapsed() < VERSION_FOR);
    let version = if fresh {
        None
    } else {
        match state.cache.get(id) {
            Ok(Some(app)) => Some(shown::version_of(&app.html)),
            _ => return,
        }
    };
    let mut known = KNOWN.get_or_init(Default::default).lock().unwrap();
    let entry = known.entry(key).or_insert_with(|| {
        let kept = state.cache.meta_get(&shown::record_key(id));
        (
            Instant::now(),
            String::new(),
            Record::parse(kept.as_deref()),
        )
    });
    if let Some(version) = version {
        *entry = (Instant::now(), version, entry.2.clone());
    }
    let (_, version, record) = entry;
    if record.note(version, picture) {
        state
            .cache
            .meta_set(&shown::record_key(id), &record.to_text());
    }
    if known.len() > 64 {
        known.retain(|_, (at, ..)| at.elapsed() < VERSION_FOR);
    }
}

/// MIDI calls from a widget frame (`client` names the frame; events go to the window `target`).
/// Only `midi_access` asks the user; the rest need that grant.
pub async fn midi_op(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    client: &str,
    target: &str,
    method: &str,
    args: &Value,
) -> Result<Value, String> {
    let midi = app.state::<crate::midi::Midi>();
    let id = || args["id"].as_str().unwrap_or_default();
    match method {
        "midi_access" => {
            let op = SysOp::parse(method, args, &[])?;
            let SysOp::Midi { sysex } = op else {
                return Err("Unknown method.".into());
            };
            if !midi.has_grant(client, sysex)
                && !state.approvals.ask(app, state, task, "widget", &op).await
            {
                return Err("The user denied access.".into());
            }
            midi.access(app, client, target, sysex)
        }
        "midi_open" => midi.open(app, client, id()),
        "midi_close" => midi.close(client, id()),
        "midi_send" => midi.send(client, id(), &args["data"], &args["delay"]),
        _ => Err(format!("Unknown method: {method}")),
    }
}
