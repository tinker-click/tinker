//! Second windows opened by widgets with `window.open` (a presenter view, a
//! display for another screen).
//!
//! Only blank windows open: the widget fills them itself through the returned
//! window object. A popup is a top-level window, so the host page's CSP
//! (`frame-src`) no longer limits where it goes; instead every popup is pinned
//! to `about:` pages and cannot open further windows. Web addresses are refused
//! here (the widget runtime sends them to the browser view, with approval).
//! The popup inherits the widget's origin, sandbox and CSP, so it has no
//! network access either.

use std::sync::atomic::{AtomicU32, Ordering};
use tauri::{
    webview::{NewWindowFeatures, NewWindowResponse},
    App, AppHandle, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry,
};

const PREFIX: &str = "popup-";
/// Open popups at most, across all widgets.
const MAX: usize = 8;

/// Build the main window from `tauri.conf.json` (where it has `create: false`)
/// so it can carry the new-window handler.
pub fn create_main(app: &App) -> tauri::Result<WebviewWindow> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == "main")
        .expect("tauri.conf.json defines the main window")
        .clone();
    let handle = app.handle().clone();
    WebviewWindowBuilder::from_config(app.handle(), &config)?
        .on_new_window(move |url, features| open(&handle, url, features))
        .build()
}

fn is_blank(url: &Url) -> bool {
    url.scheme() == "about"
}

fn open(app: &AppHandle, url: Url, features: NewWindowFeatures) -> NewWindowResponse<Wry> {
    if !is_blank(&url) {
        return NewWindowResponse::Deny;
    }
    let open = app
        .webview_windows()
        .keys()
        .filter(|l| l.starts_with(PREFIX))
        .count();
    if open >= MAX {
        return NewWindowResponse::Deny;
    }
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let label = format!("{PREFIX}{}", SEQ.fetch_add(1, Ordering::Relaxed) + 1);
    let built = WebviewWindowBuilder::new(app, label, WebviewUrl::External(url))
        .window_features(features)
        .title("Tinker")
        .on_document_title_changed(|window, title| {
            let _ = window.set_title(if title.trim().is_empty() {
                "Tinker"
            } else {
                &title
            });
        })
        .on_navigation(is_blank)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .build();
    match built {
        Ok(window) => NewWindowResponse::Create { window },
        Err(_) => NewWindowResponse::Deny,
    }
}

/// Close every popup (before exiting).
pub fn close_all(app: &AppHandle) {
    for (label, w) in app.webview_windows() {
        if label.starts_with(PREFIX) {
            let _ = w.destroy();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_blank_pages() {
        for ok in ["about:blank", "about:srcdoc"] {
            assert!(is_blank(&Url::parse(ok).unwrap()), "{ok}");
        }
        for no in [
            "https://example.com/?d=1",
            "http://widget.localhost/x",
            "http://widget.0123456789abcdef0123456789abcdef.localhost/x",
            "widget://localhost/x",
            "data:text/html,hi",
            "blob:widget://localhost/1",
            "file:///etc/passwd",
            "javascript:alert(1)",
        ] {
            assert!(!is_blank(&Url::parse(no).unwrap()), "{no}");
        }
    }
}
