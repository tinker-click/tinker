//! The document button's window: the prompts that made the app on screen, inside the main window.
//!
//! It lies over the right side of the main window's content, as tall as that, and follows it.
//! The window itself never changes size to animate: it is transparent and the page
//! (`ui/prompts-window.html`) slides in from its right edge, which is the main window's.
//!
//! The main page sends what to show; the words are its own, so there is nothing to translate here.

use serde_json::{json, Value};
use std::sync::Mutex;
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

pub const LABEL: &str = "prompts";
/// Logical pixels.
const WIDTH: f64 = 460.0;
const CONTENT: &str = "prompts://content";
const CLOSE: &str = "prompts://close";
const CLOSED: &str = "prompts://closed";

#[derive(Default)]
pub struct PromptsWindow {
    content: Mutex<Value>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

/// Where the window goes inside `main` (physical pixels): on its right side, `width` wide, but
/// never so wide that it hides most of what it is about.
fn dock(main: Rect, width: i32) -> Rect {
    let w = width.min(main.w * 3 / 5);
    Rect {
        x: main.x + main.w - w,
        y: main.y,
        w,
        h: main.h,
    }
}

/// The main window's content, without its title bar and borders, and the place in it now.
fn place(main: &WebviewWindow) -> Option<Rect> {
    let (pos, size) = (main.inner_position().ok()?, main.inner_size().ok()?);
    let rect = Rect {
        x: pos.x,
        y: pos.y,
        w: size.width as i32,
        h: size.height as i32,
    };
    Some(dock(rect, (WIDTH * main.scale_factor().ok()?) as i32))
}

fn put(window: &WebviewWindow, rect: Rect) {
    let _ = window.set_position(PhysicalPosition::new(rect.x, rect.y));
    let _ = window.set_size(PhysicalSize::new(
        rect.w.max(1) as u32,
        rect.h.max(1) as u32,
    ));
}

/// Show `content`: in the open window, or in a new one (hidden until its page says it is ready).
pub fn open(app: &AppHandle, content: Value) -> Result<(), String> {
    *app.state::<PromptsWindow>().content.lock().unwrap() = content.clone();
    if let Some(window) = app.get_webview_window(LABEL) {
        return window.emit(CONTENT, content).map_err(|e| e.to_string());
    }
    let main = app.get_webview_window("main").ok_or("No main window.")?;
    let rect = place(&main).ok_or("The main window has no place on the screen.")?;
    let builder =
        WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("prompts-window.html".into()))
            .title("Tinker.click")
            .decorations(false)
            .resizable(false)
            .skip_taskbar(true)
            .shadow(false)
            .visible(false)
            // Stays over the main window, and minimizes with it.
            .parent(&main)
            .map_err(|e| e.to_string())?;
    // macOS would need the private API; there the page paints the whole window instead.
    #[cfg(not(target_os = "macos"))]
    let builder = builder.transparent(true);
    let window = builder.build().map_err(|e| e.to_string())?;
    put(&window, rect);
    Ok(())
}

/// What the page shows.
pub fn load(app: &AppHandle) -> Value {
    json!({
        "content": *app.state::<PromptsWindow>().content.lock().unwrap(),
        "transparent": cfg!(not(target_os = "macos")),
    })
}

/// Ask the page to slide away; it calls `destroy` when it has.
pub fn close(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.emit(CLOSE, ());
    }
}

/// Close at once, with the focus back on the main window.
pub fn destroy(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.destroy();
    }
    if let Some(main) = app.get_webview_window("main") {
        if main.is_visible().unwrap_or(false) {
            let _ = main.set_focus();
        }
    }
}

/// The main window moved or changed size: go with it. (A minimized window has no place to follow.)
pub fn follow(app: &AppHandle) {
    let (Some(window), Some(main)) = (
        app.get_webview_window(LABEL),
        app.get_webview_window("main"),
    ) else {
        return;
    };
    if main.is_minimized().unwrap_or(false) {
        return;
    }
    if let Some(rect) = place(&main) {
        put(&window, rect);
    }
}

/// The window is gone, however it went: the main page's button shows that.
pub fn closed(app: &AppHandle) {
    let _ = app.emit_to("main", CLOSED, ());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_the_right_side_inside_the_main_window() {
        let main = Rect {
            x: 100,
            y: 50,
            w: 1000,
            h: 700,
        };
        assert_eq!(
            dock(main, 460),
            Rect {
                x: 640,
                y: 50,
                w: 460,
                h: 700
            }
        );
    }

    #[test]
    fn leaves_room_in_a_narrow_main_window() {
        let main = Rect {
            x: 2000,
            y: 0,
            w: 640,
            h: 480,
        };
        assert_eq!(
            dock(main, 460),
            Rect {
                x: 2256,
                y: 0,
                w: 384,
                h: 480
            }
        );
    }
}
