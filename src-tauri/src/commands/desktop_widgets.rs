//! Desktop widgets (see `desktop_widgets.rs`): the main page adds them and keeps
//! them in step with the theme and the language; the widget pages
//! (`ui/desktop-widget.html`) load their app and pass on what it asks for.

use super::{current_app_id, CmdResult};
use crate::{
    desktop_widgets::{self as dw, DesktopWidgets, Hello},
    state::AppState,
    tools::SysOp,
};
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

/// App > Export to desktop widget: the app on screen in `task`, in a window of its own on the desktop.
/// Async: a window built in a command that runs on the main thread (a sync one) deadlocks on Windows.
#[tauri::command]
pub async fn desktop_widget_add(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: crate::state::TaskId,
) -> CmdResult<()> {
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    dw::add(&app, id)
}

/// App > Export as app: a shortcut that starts the app on screen in `task` like
/// a program of its own (`app_shortcut.rs`). `icon` is a square PNG, in base64,
/// drawn by the page. Returns where the shortcuts are.
#[tauri::command]
pub async fn app_shortcut_create(
    state: State<'_, AppState>,
    token: String,
    task: crate::state::TaskId,
    name: String,
    icon: String,
    start_menu: bool,
    desktop: bool,
) -> CmdResult<Vec<String>> {
    use base64::Engine;
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    let png = base64::engine::general_purpose::STANDARD
        .decode(icon.trim())
        .map_err(|_| "The icon is not a picture.")?;
    tauri::async_runtime::spawn_blocking(move || {
        crate::app_shortcut::write_icon(id, &png)?;
        crate::app_shortcut::create(id, &name, start_menu, desktop)
    })
    .await
    .map_err(|e| e.to_string())?
    .map(|paths| paths.iter().map(|p| p.display().to_string()).collect())
}

/// The theme the main page pushes to its apps, for the widgets too.
#[tauri::command]
pub fn desktop_widget_theme(
    app: AppHandle,
    state: State<'_, AppState>,
    widgets: State<'_, DesktopWidgets>,
    token: String,
    theme: Value,
) -> CmdResult<()> {
    state.check_token(&token)?;
    widgets.set_theme(&app, theme);
    Ok(())
}

/// The tray menu's words, in the app's language.
#[tauri::command]
pub fn set_tray_labels(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    show: String,
    quit: String,
) -> CmdResult<()> {
    state.check_token(&token)?;
    dw::set_tray_labels(&app, &show, &quit);
    Ok(())
}

/// Settings > Run at startup.
#[tauri::command]
pub fn set_run_at_startup(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    enabled: bool,
) -> CmdResult<bool> {
    state.check(&token)?;
    crate::login_item::set(&app, enabled)
        .map_err(|e| format!("Could not change how Tinker starts: {e}"))?;
    crate::login_item::is_enabled(&app)
}

/// Whether Tinker starts at login.
#[tauri::command]
pub fn get_run_at_startup(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<bool> {
    state.check(&token)?;
    Ok(crate::login_item::is_enabled(&app).unwrap_or(false))
}

/// A widget page's key and app, once (see `DesktopWidgets::issue_key`).
#[tauri::command]
pub fn desktop_widget_hello(
    window: WebviewWindow,
    widgets: State<'_, DesktopWidgets>,
) -> CmdResult<Hello> {
    widgets
        .issue_key(window.label())
        .ok_or_else(|| "unauthorized".into())
}

#[derive(Serialize)]
pub struct Loaded {
    /// The page to show in the frame (`widget://<id>.localhost/<id>`).
    id: String,
    title: String,
    theme: Value,
}

/// The widget's app, ready to show. Fails with `signed_out` or `locked` until
/// Tinker is signed in and unlocked; the page tries again.
#[tauri::command]
pub fn desktop_widget_load(
    window: WebviewWindow,
    state: State<'_, AppState>,
    widgets: State<'_, DesktopWidgets>,
    key: String,
) -> CmdResult<Loaded> {
    let (app_id, task) = widgets.check(window.label(), &key)?;
    state.check_session()?;
    let hit = state
        .cache
        .get(app_id)
        .map_err(|e| e.to_string())?
        .ok_or("This app is no longer in your library.")?;
    state.widgets.clear_task(task);
    Ok(Loaded {
        id: state.widgets.insert(task, hit.html),
        title: hit.title,
        theme: widgets.theme(),
    })
}

/// What the widget's app asks of Tinker (`window.tinker`). The page answers
/// storage and theme itself; what touches the system is asked like in the main
/// window, whose approval card is brought forward.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn desktop_widget_call(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    widgets: State<'_, DesktopWidgets>,
    key: String,
    method: String,
    args: Value,
    language: Option<String>,
) -> CmdResult<Value> {
    let (_, task) = widgets.check(window.label(), &key)?;
    state.check_session()?;
    match method.as_str() {
        "soundfont_current" => super::soundfonts::current(&state),
        "speech_status" => super::speech::status(&state),
        "speech_offer" => {
            // This route skips the check every command gets (`roles::refused`).
            if let Some(why) = state
                .signed_in_role()
                .and_then(|role| crate::roles::refused(role, "speech_offer"))
            {
                return Err(why.into());
            }
            // The user answers in the main window, which may be hidden in the tray.
            dw::show_main(&app);
            super::speech::offer(&app, &state, task).await
        }
        "voices_status" => super::speech::voice_status(&state),
        "voices_say" => {
            let text = |k: &str| args[k].as_str().unwrap_or_default().to_string();
            let speed = args["speed"].as_f64().map(|s| s as f32);
            super::speech::voice_say(&state, text("voice"), text("text"), speed).await
        }
        "speech_transcribe" => {
            let text = |k: &str| args[k].as_str().map(str::to_string);
            super::speech::transcribe(
                &state,
                &text("pcm").unwrap_or_default(),
                text("lang"),
                text("prompt"),
            )
            .await
        }
        "ask" => {
            let client = state.client(true, Some(&state.task(task)))?;
            let prompt = args["prompt"].as_str().unwrap_or_default();
            // As for `widget_ask`: scrubbed out (and logged), real values back in.
            let guard = crate::privacy::guards(&state, &client);
            let (own, prompt) = if guard {
                let own = args["system"]
                    .as_str()
                    .map(|s| crate::privacy::scrub(&state, s))
                    .transpose()?;
                let prompt = crate::privacy::scrub(&state, prompt)?;
                let logged = match &own {
                    Some(s) => format!("{s}\n\n{prompt}"),
                    None => prompt.clone(),
                };
                crate::privacy::record(&state, task, "app", "tinker.ask", &client, &logged);
                (own, prompt)
            } else {
                (
                    args["system"].as_str().map(String::from),
                    prompt.to_string(),
                )
            };
            let system =
                tinker_core::prompt::ask_system(own.as_deref(), &language.unwrap_or_default());
            let answer = client
                .complete(&system, &prompt)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::String(if guard {
                crate::privacy::reverse(&state, &answer)
            } else {
                answer
            }))
        }
        // `tinker.shared` (GUN, or a draft): the main page runs the data host, so it answers.
        "shared_list" | "shared_op" => {
            let (app_id, _) = widgets.check(window.label(), &key)?;
            shared_via_main(&app, app_id, &method, args).await
        }
        "connector" => {
            let tool = args["tool"].as_str().unwrap_or_default();
            if tool == "apps_open" {
                return Err(UNAVAILABLE.into());
            }
            system(&app, &state, task, tool, &args["args"]).await
        }
        "midi_access" | "midi_open" | "midi_close" | "midi_send" | "midi_release" => {
            let (client, label) = (format!("dw:{}", window.label()), window.label().to_string());
            if method == "midi_release" {
                // The page was reloaded: its ports close.
                app.state::<crate::midi::Midi>().release(&client);
                return Ok(Value::Null);
            }
            if method == "midi_access" {
                dw::show_main(&app);
            }
            crate::agent::midi_op(&app, &state, task, &client, &label, &method, &args).await
        }
        "read_file" | "write_file" | "list_dir" | "http_request" | "run_command"
        | "media_access" | "list_connectors" | "list_folders" | "folder_list" | "folder_search"
        | "folder_read" | "folder_write" | "folder_delete" | "vfile_save" | "vfile_list"
        | "vfile_info" | "vfile_read" | "vfile_open" | "vfile_export" | "vfile_delete" => {
            system(&app, &state, task, &method, &args).await
        }
        _ => Err(UNAVAILABLE.into()),
    }
}

const UNAVAILABLE: &str = "Not available in a desktop widget: open the app in Tinker for this.";

type SharedReply = tokio::sync::oneshot::Sender<Result<Value, String>>;
/// Shared-data calls of widgets waiting for the main page's answer, by request id.
static SHARED_WAITING: std::sync::Mutex<Vec<(u64, SharedReply)>> = std::sync::Mutex::new(Vec::new());

/// Ask the main page, whose data host holds the GUN copy (`ui/js/data/desktop.js`),
/// to answer a widget's `shared_list` / `shared_op` for library app `app_id`.
async fn shared_via_main(app: &AppHandle, app_id: i64, method: &str, args: Value) -> CmdResult<Value> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    let (tx, rx) = tokio::sync::oneshot::channel();
    SHARED_WAITING.lock().unwrap().push((id, tx));
    let sent = app.emit_to(
        "main",
        "deskwidget://shared",
        serde_json::json!({ "id": id, "app": app_id, "method": method, "args": args }),
    );
    let got = match sent {
        Ok(()) => tokio::time::timeout(std::time::Duration::from_secs(30), rx).await,
        Err(e) => {
            SHARED_WAITING.lock().unwrap().retain(|(i, _)| *i != id);
            return Err(e.to_string());
        }
    };
    SHARED_WAITING.lock().unwrap().retain(|(i, _)| *i != id);
    match got {
        Ok(Ok(r)) => r,
        _ => Err("Tinker did not answer: open Tinker and try again.".into()),
    }
}

/// The main page's answer to `deskwidget://shared`.
#[tauri::command]
pub fn desktop_widget_shared_done(
    state: State<'_, AppState>,
    token: String,
    id: u64,
    value: Option<Value>,
    error: Option<String>,
) -> CmdResult<()> {
    state.check(&token)?;
    let mut waiting = SHARED_WAITING.lock().unwrap();
    if let Some(i) = waiting.iter().position(|(i, _)| *i == id) {
        let reply = match error {
            Some(e) => Err(e),
            None => Ok(value.unwrap_or(Value::Null)),
        };
        let _ = waiting.swap_remove(i).1.send(reply);
    }
    Ok(())
}

async fn system(
    app: &AppHandle,
    state: &AppState,
    task: crate::state::TaskId,
    method: &str,
    args: &Value,
) -> CmdResult<Value> {
    let args = if args.is_null() {
        serde_json::json!({})
    } else {
        args.clone()
    };
    // The user answers in the main window, which may be hidden in the tray.
    if SysOp::parse(method, &args, &state.cache.folders()).is_ok_and(|op| op.needs_approval()) {
        dw::show_main(app);
    }
    crate::agent::widget_op(app, state, task, method, &args).await
}

/// The widget's "Open in Tinker": the main window, showing the app.
#[tauri::command]
pub fn desktop_widget_open_in_app(
    app: AppHandle,
    window: WebviewWindow,
    widgets: State<'_, DesktopWidgets>,
    key: String,
) -> CmdResult<()> {
    let (app_id, _) = widgets.check(window.label(), &key)?;
    dw::show_main(&app);
    app.emit_to("main", "deskwidget://open", app_id)
        .map_err(|e| e.to_string())
}

/// The widget's close button: off the desktop, and not opened again at the next start.
#[tauri::command]
pub fn desktop_widget_remove(
    app: AppHandle,
    window: WebviewWindow,
    widgets: State<'_, DesktopWidgets>,
    key: String,
) -> CmdResult<()> {
    widgets.check(window.label(), &key)?;
    dw::remove(&app, window.label());
    Ok(())
}

/// The pin in the widget's bar: keep it above the other windows.
#[tauri::command]
pub fn desktop_widget_pin(
    app: AppHandle,
    window: WebviewWindow,
    widgets: State<'_, DesktopWidgets>,
    key: String,
    pinned: bool,
) -> CmdResult<()> {
    widgets.check(window.label(), &key)?;
    dw::set_pinned(&app, window.label(), pinned)
}

/// Shows the main window (a widget asking the user to sign in or unlock).
#[tauri::command]
pub fn desktop_widget_show_main(app: AppHandle, window: WebviewWindow) -> CmdResult<()> {
    if !window.label().starts_with(dw::PREFIX) {
        return Err("unauthorized".into());
    }
    dw::show_main(&app);
    let _ = app.get_webview_window("main").map(|w| w.set_focus());
    Ok(())
}
