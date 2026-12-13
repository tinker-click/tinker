//! A real browser view: a native child webview placed over the stage.
//! Generated widgets can't show real websites (they are sandboxed with no
//! network), so `open_url` / `tinker.browse()` hand the URL to this instead.
//! The host page draws the toolbar and keeps the view's bounds in sync.

use serde::Deserialize;
use serde_json::json;
use tauri::{
    webview::{NewWindowResponse, PageLoadEvent, WebviewBuilder},
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Url, Webview, WebviewUrl,
};

const LABEL: &str = "browser";

/// Turning what someone typed into an address lives in the shared engine.
pub use tinker_core::web::normalize;

/// Stage rectangle in CSS (logical) pixels, as measured by the host page.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

fn view(app: &AppHandle) -> Option<Webview> {
    app.get_webview(LABEL)
}

/// Where the view goes for the stage rectangle `rect`. On macOS the main
/// webview can extend under the title bar (it does on macOS 26), while its page
/// starts below it. wry places the child against the webview's full frame, so
/// it would land one title bar too high: move it down by the part of the
/// webview the title bar covers (its top safe-area inset, 0 when it covers none).
fn position(app: &AppHandle, rect: Rect) -> LogicalPosition<f64> {
    LogicalPosition::new(rect.x, rect.y + title_bar(app))
}

#[cfg(target_os = "macos")]
fn title_bar(app: &AppHandle) -> f64 {
    let Some(main) = app.get_webview("main") else {
        return 0.0;
    };
    // AppKit must be read on the main thread; the browser commands are async,
    // so waiting here does not block it.
    let (tx, rx) = std::sync::mpsc::channel();
    let asked = main.with_webview(move |w| {
        // SAFETY: on macOS `inner()` is the WKWebView, an NSView, alive for this call.
        let view = unsafe { &*(w.inner() as *const objc2_app_kit::NSView) };
        let _ = tx.send(view.safeAreaInsets().top);
    });
    if asked.is_err() {
        return 0.0;
    }
    rx.recv_timeout(std::time::Duration::from_millis(500))
        .unwrap_or(0.0)
}

#[cfg(not(target_os = "macos"))]
fn title_bar(_app: &AppHandle) -> f64 {
    0.0
}

fn emit_state(app: &AppHandle, url: &str, loading: bool) {
    let _ = app.emit("browser://state", json!({ "url": url, "loading": loading }));
}

/// Open (or re-target) the browser view at `rect`.
pub fn open(app: &AppHandle, url: Url, rect: Rect) -> Result<(), String> {
    let pos = position(app, rect);
    let size = LogicalSize::new(rect.width.max(1.0), rect.height.max(1.0));
    if let Some(v) = view(app) {
        v.navigate(url).map_err(|e| e.to_string())?;
        v.set_position(pos).map_err(|e| e.to_string())?;
        v.set_size(size).map_err(|e| e.to_string())?;
        v.show().map_err(|e| e.to_string())?;
        return Ok(());
    }
    let window = app.get_window("main").ok_or("main window not found")?;
    let handle = app.clone();
    let title_handle = app.clone();
    let builder = WebviewBuilder::new(LABEL, WebviewUrl::External(url))
        // Only web pages; never file:, javascript:, custom schemes, etc.
        .on_navigation(|url| matches!(url.scheme(), "http" | "https" | "about" | "blob" | "data"))
        // Links that want a new window open in this view instead.
        .on_new_window(move |url, _features| {
            if let Some(v) = handle.get_webview(LABEL) {
                if matches!(url.scheme(), "http" | "https") {
                    let _ = v.navigate(url);
                }
            }
            NewWindowResponse::Deny
        })
        .on_page_load(|webview, payload| {
            let loading = matches!(payload.event(), PageLoadEvent::Started);
            emit_state(webview.app_handle(), payload.url().as_str(), loading);
        })
        .on_document_title_changed(move |_webview, title| {
            let _ = title_handle.emit("browser://title", json!({ "title": title }));
        });
    window
        .add_child(builder, pos, size)
        .map_err(|e| format!("Could not open the browser view: {e}"))?;
    Ok(())
}

pub fn set_bounds(app: &AppHandle, rect: Rect) -> Result<(), String> {
    if let Some(v) = view(app) {
        v.set_position(position(app, rect))
            .map_err(|e| e.to_string())?;
        v.set_size(LogicalSize::new(rect.width.max(1.0), rect.height.max(1.0)))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn set_visible(app: &AppHandle, visible: bool) -> Result<(), String> {
    match view(app) {
        Some(v) if visible => v.show().map_err(|e| e.to_string()),
        Some(v) => v.hide().map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

pub fn nav(app: &AppHandle, action: &str) -> Result<(), String> {
    let v = view(app).ok_or("The browser is not open.")?;
    match action {
        "back" => v.eval("history.back()"),
        "forward" => v.eval("history.forward()"),
        "reload" => v.reload(),
        other => return Err(format!("Unknown browser action `{other}`.")),
    }
    .map_err(|e| e.to_string())
}

pub fn close(app: &AppHandle) {
    if let Some(v) = view(app) {
        let _ = v.close();
    }
}
