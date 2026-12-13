//! The app's own window: full screen, the debug window, app mode and quitting.

use super::{save, CmdResult};
use crate::state::AppState;
use serde_json::Value;
use tauri::{AppHandle, Manager, State, WebviewWindow};

#[tauri::command]
pub fn toggle_fullscreen(
    window: WebviewWindow,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<bool> {
    // Only the window changes, so this works signed out and on the lock card, like Quit.
    state.check_token(&token)?;
    let full = window.is_fullscreen().map_err(|e| e.to_string())?;
    window.set_fullscreen(!full).map_err(|e| e.to_string())?;
    // The File menu bar (ui/js/menu.js) is hidden while full screen.
    #[cfg(not(target_os = "macos"))]
    let _ = if full {
        window.show_menu()
    } else {
        window.hide_menu()
    };
    Ok(!full)
}

/// Alt+letter in the page opens the menu bar's matching menu (ui/js/menu.js). The web view takes the
/// key before Windows can see it, so the page sends the letter here and Windows does what Alt+letter does.
#[tauri::command]
pub fn open_menu(window: WebviewWindow, key: String) -> CmdResult<()> {
    #[cfg(windows)]
    {
        extern "system" {
            fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
        }
        const WM_SYSCOMMAND: u32 = 0x0112;
        const SC_KEYMENU: usize = 0xF100;
        let c = key.chars().next().ok_or("No key.")?;
        let hwnd = window.hwnd().map_err(|e| e.to_string())?;
        // SAFETY: posts one message to this app's own window.
        unsafe { PostMessageW(hwnd.0 as isize, WM_SYSCOMMAND, SC_KEYMENU, c as isize) };
    }
    #[cfg(not(windows))]
    let _ = (window, key);
    Ok(())
}

/// A turn ended (ui/js/agent.js): if the user is in another app, say so with a system notification.
/// Nothing is shown while the window has the focus.
#[tauri::command]
pub fn notify_turn_end(
    app: AppHandle,
    window: WebviewWindow,
    title: String,
    body: String,
) -> CmdResult<()> {
    if window.is_focused().unwrap_or(true) {
        return Ok(());
    }
    use tauri_plugin_notification::NotificationExt;
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|e| e.to_string())
}

/// Open an https link in the user's default browser.
#[tauri::command]
pub async fn open_link(state: State<'_, AppState>, token: String, url: String) -> CmdResult<()> {
    state.check_token(&token)?; // also used on the sign-up screen, before anyone is signed in
    let url = crate::browser::normalize(&url)?;
    if url.scheme() != "https" {
        return Err("Only https links can be opened.".into());
    }
    crate::files::open_url(url.as_str())
}

/// Open (or focus) the separate debug window. It starts windowed so it can be
/// dragged to another monitor.
#[tauri::command]
pub async fn open_debug(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<()> {
    state.check(&token)?;
    if let Some(w) = app.get_webview_window(crate::debug::WINDOW) {
        let _ = w.unminimize();
        return w.set_focus().map_err(|e| e.to_string());
    }
    tauri::WebviewWindowBuilder::new(
        &app,
        crate::debug::WINDOW,
        tauri::WebviewUrl::App("debug.html".into()),
    )
    .title("TenKts debug")
    .inner_size(1100.0, 800.0)
    .min_inner_size(480.0, 320.0)
    .build()
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// The document button: show `content` in the window over the main one (`prompts_window.rs`).
/// Async: a window built in a command that runs on the main thread (a sync one) deadlocks on Windows.
#[tauri::command]
pub async fn prompts_window_open(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    content: Value,
) -> CmdResult<()> {
    state.check(&token)?;
    crate::prompts_window::open(&app, content)
}

/// The main page takes the window away (the button again, or no app on screen).
#[tauri::command]
pub fn prompts_window_dismiss(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<()> {
    state.check_token(&token)?;
    crate::prompts_window::close(&app);
    Ok(())
}

/// Only the prompts window itself may ask for what it shows.
fn only_prompts_window(window: &WebviewWindow) -> CmdResult<()> {
    if window.label() != crate::prompts_window::LABEL {
        return Err("unauthorized".into());
    }
    Ok(())
}

#[tauri::command]
pub fn prompts_window_load(window: WebviewWindow) -> CmdResult<Value> {
    only_prompts_window(&window)?;
    Ok(crate::prompts_window::load(window.app_handle()))
}

/// The page is ready to slide in.
#[tauri::command]
pub fn prompts_window_show(window: WebviewWindow) -> CmdResult<()> {
    only_prompts_window(&window)?;
    window.show().map_err(|e| e.to_string())?;
    window.set_focus().map_err(|e| e.to_string())
}

/// The page has slid away.
#[tauri::command]
pub fn prompts_window_close(window: WebviewWindow) -> CmdResult<()> {
    only_prompts_window(&window)?;
    crate::prompts_window::destroy(window.app_handle());
    Ok(())
}

/// Events so far, for a debug window that opened after they happened. Only the
/// debug window itself may ask (generated widgets run inside `main`).
#[tauri::command]
pub fn debug_backlog(window: WebviewWindow) -> CmdResult<Vec<Value>> {
    if window.label() != crate::debug::WINDOW {
        return Err("unauthorized".into());
    }
    Ok(crate::debug::backlog())
}

#[tauri::command]
pub fn debug_clear(window: WebviewWindow) -> CmdResult<()> {
    if window.label() != crate::debug::WINDOW {
        return Err("unauthorized".into());
    }
    crate::debug::clear();
    Ok(())
}

/// The chatter box over the message box: what the model is streaming, like `/debug`.
/// Only the main page may ask, with its token (generated widgets have neither).
#[tauri::command]
pub fn debug_peek(
    window: WebviewWindow,
    state: State<'_, AppState>,
    token: String,
    on: bool,
) -> CmdResult<Vec<Value>> {
    if window.label() != "main" {
        return Err("unauthorized".into());
    }
    state.check(&token)?;
    Ok(crate::debug::peek(on))
}

#[tauri::command]
pub fn quit(app: AppHandle, state: State<'_, AppState>, token: String) -> CmdResult<()> {
    // Quitting must work from the sign-in and lock cards, so only the token is checked.
    state.check_token(&token)?;
    crate::shutdown(&app);
    Ok(())
}

/// `/go-offline` and `/go-online`: keep the library on this computer (`local`) or on a TenKts
/// server (`web`, at `url`). The library is opened once at startup, so the
/// choice is saved and the app starts again.
/// A `web` address must answer as a server first; `local` needs no check.
#[tauri::command]
pub async fn set_app_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    mode: String,
    url: String,
) -> CmdResult<()> {
    if state.is_signed_in() {
        state.check(&token)?;
    } else {
        state.check_token(&token)?;
    }
    let mut storage = state
        .config
        .lock()
        .unwrap()
        .storage
        .clone()
        .unwrap_or_default();
    match mode.as_str() {
        "local" => storage.mode = crate::config::StorageMode::Local,
        "web" => {
            let url = url.trim().trim_end_matches('/').to_string();
            let ok = url
                .parse::<reqwest::Url>()
                .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some());
            if !ok {
                return Err(
                    "Enter the server address as a web address, e.g. https://tenkts.gepsoft.com"
                        .into(),
                );
            }
            // The next start opens this server and stops if it is not one. Ask it
            // now, so a wrong address is refused here and nothing is saved.
            let probe = url.clone();
            tauri::async_runtime::spawn_blocking(move || check_server(&probe))
                .await
                .map_err(|e| e.to_string())??;
            storage.mode = crate::config::StorageMode::Api;
            storage.api_url = Some(url);
        }
        _ => return Err("Unknown mode.".into()),
    }
    {
        let mut cfg = state.config.lock().unwrap();
        // Another node (or this computer) gives its own default model: a provider picked
        // with /model-login for the last one no longer wins over it. Its key stays, to pick again.
        let was = cfg.storage.clone().unwrap_or_default();
        if (was.mode, was.api_url) != (storage.mode, storage.api_url.clone()) {
            cfg.own_login = false;
            cfg.own_login_any_role = false;
        }
        cfg.storage = Some(storage);
        save(&cfg)?;
    }
    // Start again without `--host-local` / `--host-api`, which would override the choice.
    let exe = std::env::current_exe().map_err(|e| format!("Could not restart: {e}"))?;
    std::process::Command::new(exe)
        .spawn()
        .map_err(|e| format!("Could not restart: {e}"))?;
    crate::shutdown(&app);
    Ok(())
}

/// Ask the server at `url` the way the next start does (`GET /v1/health`).
/// The `Err` says why it will not do, in words ready to show. Blocks: run it
/// with `spawn_blocking`.
fn check_server(url: &str) -> CmdResult<()> {
    tenkts_store::ApiStore::open(url, None)
        .map(drop)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::check_server;
    use std::io::{Read, Write};
    use tenkts_store::api::PROTOCOL;

    /// One-shot HTTP server on this computer: answers the first request with
    /// `status` and `body`. Returns its address.
    fn serve(status: &str, body: &str) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (status, body) = (status.to_string(), body.to_string());
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let _ = s.read(&mut [0u8; 4096]);
            let _ = write!(
                s,
                "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        });
        base
    }

    fn health(name: &str, protocol: u32) -> String {
        format!(r#"{{"name":"{name}","version":"0.2.0","protocol":{protocol}}}"#)
    }

    #[test]
    fn a_tenkts_server_passes() {
        let base = serve("200 OK", &health("tenkts-server", PROTOCOL));
        assert_eq!(check_server(&base), Ok(()));
    }

    #[test]
    fn a_wrong_address_is_refused_with_the_reason() {
        // A web page (what a website answers) and a server of another kind.
        for body in ["<html>Hello</html>", &health("other", PROTOCOL)] {
            let base = serve("200 OK", body);
            assert_eq!(
                check_server(&base),
                Err(format!("{base} is not a Tinker server"))
            );
        }
        // A TenKts server of another protocol.
        let other = PROTOCOL + 1;
        let base = serve("200 OK", &health("tenkts-server", other));
        assert_eq!(
            check_server(&base),
            Err(format!(
                "the server speaks protocol {other} but this app speaks {PROTOCOL}; update whichever is older"
            ))
        );
        // No such page.
        let base = serve("404 Not Found", "nope");
        assert_eq!(
            check_server(&base),
            Err(format!("the API server at {base} answered 404 nope"))
        );
    }

    #[test]
    fn an_address_nobody_answers_says_so() {
        // A port that was free a moment ago.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        let err = check_server(&base).unwrap_err();
        // What follows is the system's own words ("Connection refused (os error 61)").
        let want = format!(
            "could not reach the API server at {base}: {base}/v1/health: Connection Failed: Connect error: "
        );
        assert!(err.starts_with(&want), "{err}");
    }
}
