//! Desktop widgets: library apps running in small windows of their own on the
//! desktop (App > Export to desktop widget), the tray icon that keeps Tinker
//! running while the main window is hidden, and "Run at startup".
//!
//! A widget window loads `desktop-widget.html`, which shows the app in the same
//! sandboxed `widget://` frame as the main window. The page has no session
//! token: it asks once for a key of its own (`issue_key`, like the token), so
//! the app inside the frame, which loads later, can never obtain it.
//!
//! The widgets on screen, with where they are, are kept next to `config.toml`
//! and opened again at the next start.
//!
//! The same windows also show apps exported as apps (`app_shortcut.rs`), started
//! by their shortcut (`app_launch.rs`): with the system's title bar, on the
//! taskbar as programs of their own, and not opened again at the next start.
//! Closing one closes the app; when nothing else of Tinker is on screen, Tinker
//! quits.

use crate::state::TaskId;
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Mutex,
};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder,
    Window,
};

pub const PREFIX: &str = "deskwidget-";
/// Arguments the system starts Tinker with at login (`tauri-plugin-autostart`).
pub const AUTOSTART_ARG: &str = "--autostart";
/// A new widget's size, in logical pixels.
const NEW_W: f64 = 420.0;
const NEW_H: f64 = 600.0;
/// Task ids for widgets, far above the ones the host page picks (1, 2, ...)
/// and still exact as JavaScript numbers.
const TASK_BASE: TaskId = 1 << 50;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
struct Rect {
    x: i32,
    y: i32,
    w: u32,
    h: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Saved {
    app_id: i64,
    #[serde(flatten)]
    rect: Option<Rect>,
    /// Kept above the other windows (the pin in the widget's bar).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pinned: bool,
}

struct Entry {
    label: String,
    app_id: i64,
    task: TaskId,
    key: String,
    key_issued: bool,
    rect: Option<Rect>,
    pinned: bool,
    /// An exported app started by its shortcut, not a widget.
    app_window: bool,
}

/// The widgets on screen (managed state).
#[derive(Default)]
pub struct DesktopWidgets {
    items: Mutex<Vec<Entry>>,
    /// The theme the main page pushes to apps (`--tk-*` tokens), for widgets that open later.
    theme: Mutex<serde_json::Value>,
    /// The tray menu's items, renamed when the language changes.
    tray_items: Mutex<Vec<MenuItem<tauri::Wry>>>,
}

/// What a widget page learns about itself when it starts.
#[derive(Serialize)]
pub struct Hello {
    pub key: String,
    pub app_id: i64,
    pub pinned: bool,
    /// An exported app's window: it has the system's title bar, so the page shows no bar of its own.
    pub app_window: bool,
}

impl DesktopWidgets {
    pub fn is_empty(&self) -> bool {
        self.items.lock().unwrap().is_empty()
    }

    /// The key for this window, once: the page asks before it loads the app.
    pub fn issue_key(&self, label: &str) -> Option<Hello> {
        let mut items = self.items.lock().unwrap();
        let e = items.iter_mut().find(|e| e.label == label)?;
        if std::mem::replace(&mut e.key_issued, true) {
            return None;
        }
        Some(Hello {
            key: e.key.clone(),
            app_id: e.app_id,
            pinned: e.pinned,
            app_window: e.app_window,
        })
    }

    /// The app and task of the widget in `label`, when `key` is its key.
    pub fn check(&self, label: &str, key: &str) -> Result<(i64, TaskId), String> {
        self.items
            .lock()
            .unwrap()
            .iter()
            .find(|e| e.label == label && e.key == key && !key.is_empty())
            .map(|e| (e.app_id, e.task))
            .ok_or_else(|| "unauthorized".into())
    }

    pub fn theme(&self) -> serde_json::Value {
        self.theme.lock().unwrap().clone()
    }

    pub fn set_theme(&self, app: &AppHandle, theme: serde_json::Value) {
        *self.theme.lock().unwrap() = theme.clone();
        for label in self.labels() {
            let _ = app.emit_to(label.as_str(), "deskwidget://theme", theme.clone());
        }
    }

    fn labels(&self) -> Vec<String> {
        self.items
            .lock()
            .unwrap()
            .iter()
            .map(|e| e.label.clone())
            .collect()
    }

    fn label_of(&self, app_id: i64, app_window: bool) -> Option<String> {
        self.items
            .lock()
            .unwrap()
            .iter()
            .find(|e| e.app_id == app_id && e.app_window == app_window)
            .map(|e| e.label.clone())
    }
}

fn path() -> std::path::PathBuf {
    crate::config::Config::path().with_file_name("desktop-widgets.json")
}

fn load() -> Vec<Saved> {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save(app: &AppHandle) {
    let list: Vec<Saved> = app
        .state::<DesktopWidgets>()
        .items
        .lock()
        .unwrap()
        .iter()
        .filter(|e| !e.app_window)
        .map(|e| Saved {
            app_id: e.app_id,
            rect: e.rect,
            pinned: e.pinned,
        })
        .collect();
    let path = path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_string_pretty(&list) {
        let _ = std::fs::write(path, json);
    }
}

/// Open a widget for the library app `app_id`, or bring forward the one already open.
pub fn add(app: &AppHandle, app_id: i64) -> Result<(), String> {
    let widgets = app.state::<DesktopWidgets>();
    let label = match widgets.label_of(app_id, false) {
        Some(label) => label,
        None => {
            let label = open(app, app_id, None, false)?;
            save(app);
            label
        }
    };
    bring_forward(app, &label)
}

/// Open library app `app_id` as an app of its own (its shortcut was started),
/// or bring forward its window when it is open.
pub fn open_app(app: &AppHandle, app_id: i64) -> Result<(), String> {
    let label = match app.state::<DesktopWidgets>().label_of(app_id, true) {
        Some(label) => label,
        None => open_window(app, app_id, app_places::get(app_id), false, true)?,
    };
    bring_forward(app, &label)
}

fn bring_forward(app: &AppHandle, label: &str) -> Result<(), String> {
    let w = app.get_webview_window(label).ok_or("The widget closed.")?;
    let _ = w.unminimize();
    w.set_focus().map_err(|e| e.to_string())
}

/// The pin in a widget's bar: keep it above the other windows, or let them cover it.
pub fn set_pinned(app: &AppHandle, label: &str, pinned: bool) -> Result<(), String> {
    let w = app.get_webview_window(label).ok_or("The widget closed.")?;
    w.set_always_on_top(pinned).map_err(|e| e.to_string())?;
    if let Some(e) = app
        .state::<DesktopWidgets>()
        .items
        .lock()
        .unwrap()
        .iter_mut()
        .find(|e| e.label == label)
    {
        e.pinned = pinned;
    }
    save(app);
    Ok(())
}

/// Close the widget in `label` for good (its close button, or Alt+F4). For an
/// exported app's window, close the app, and quit when nothing else of Tinker
/// is on screen.
pub fn remove(app: &AppHandle, label: &str) {
    let widgets = app.state::<DesktopWidgets>();
    let (task, app_window) = {
        let mut items = widgets.items.lock().unwrap();
        let Some(i) = items.iter().position(|e| e.label == label) else {
            return;
        };
        let e = items.remove(i);
        (e.task, e.app_window)
    };
    if !app_window {
        save(app);
    }
    let state = app.state::<crate::state::AppState>();
    state.approvals.cancel_task(app, task);
    state.approvals.forget_task(task);
    state.widgets.clear_task(task);
    state.remove_task(task);
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.destroy();
    }
    if app_window && widgets.is_empty() && !main_visible(app) {
        crate::shutdown(app);
    }
}

fn main_visible(app: &AppHandle) -> bool {
    app.get_webview_window("main")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false)
}

/// Open a widget window; returns its label.
fn open(app: &AppHandle, app_id: i64, rect: Option<Rect>, pinned: bool) -> Result<String, String> {
    open_window(app, app_id, rect, pinned, false)
}

/// Open a widget window, or an exported app's window (`app_window`); returns its label.
fn open_window(
    app: &AppHandle,
    app_id: i64,
    rect: Option<Rect>,
    pinned: bool,
    app_window: bool,
) -> Result<String, String> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    let label = format!("{PREFIX}{n}");
    let title = if app_window {
        app_title(app, app_id)
    } else {
        "Tinker widget".into()
    };
    let mut builder =
        WebviewWindowBuilder::new(app, &label, WebviewUrl::App("desktop-widget.html".into()))
            .title(title)
            .inner_size(NEW_W, NEW_H)
            .min_inner_size(160.0, 120.0)
            .decorations(app_window)
            .resizable(true)
            .skip_taskbar(!app_window)
            .always_on_top(pinned)
            .visible(false);
    if app_window {
        if let Some(icon) = crate::app_shortcut::window_icon(app_id) {
            builder = builder.icon(icon).map_err(|e| e.to_string())?;
        }
    }
    let window = builder.build().map_err(|e| e.to_string())?;
    if app_window {
        crate::app_shortcut::set_window_identity(&window, app_id);
    }
    let rect = rect
        .filter(|r| visible(&window.as_ref().window(), r))
        .or_else(|| first_place(&window.as_ref().window()));
    if let Some(r) = rect {
        let _ = window.set_position(PhysicalPosition::new(r.x, r.y));
        let _ = window.set_size(PhysicalSize::new(r.w, r.h));
    }
    app.state::<DesktopWidgets>()
        .items
        .lock()
        .unwrap()
        .push(Entry {
            label: label.clone(),
            app_id,
            task: TASK_BASE + n,
            key: uuid::Uuid::new_v4().simple().to_string(),
            key_issued: false,
            rect,
            pinned,
            app_window,
        });
    window.show().map_err(|e| e.to_string())?;
    Ok(label)
}

/// The app's name for its window's title bar (Tinker's, while it is locked).
fn app_title(app: &AppHandle, app_id: i64) -> String {
    app.state::<crate::state::AppState>()
        .cache
        .get(app_id)
        .ok()
        .flatten()
        .map(|hit| hit.title)
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| "Tinker".into())
}

/// Where a new widget goes: the top right of the primary monitor's work area,
/// a little lower for each widget already there.
fn first_place(window: &Window) -> Option<Rect> {
    let m = window.primary_monitor().ok()??;
    let a = m.work_area();
    let scale = m.scale_factor();
    let (w, h) = ((NEW_W * scale) as u32, (NEW_H * scale) as u32);
    let gap = (24.0 * scale) as i32;
    let count = window
        .app_handle()
        .state::<DesktopWidgets>()
        .items
        .lock()
        .unwrap()
        .len() as i32;
    let x = a.position.x + a.size.width as i32 - w as i32 - gap - count * gap;
    let y = a.position.y + gap + count * gap;
    Some(Rect { x, y, w, h })
}

/// Some of `r` lies on a monitor connected now.
fn visible(window: &Window, r: &Rect) -> bool {
    let Ok(monitors) = window.available_monitors() else {
        return false;
    };
    monitors.iter().any(|m| {
        let (p, s) = (m.position(), m.size());
        let ox = (r.x + r.w as i32).min(p.x + s.width as i32) - r.x.max(p.x);
        let oy = (r.y + r.h as i32).min(p.y + s.height as i32) - r.y.max(p.y);
        ox >= 40 && oy >= 40
    })
}

/// A widget window moved or was resized: remember where it is, and save the
/// list once it has stood still for a moment.
pub fn track(window: &Window) {
    let (Ok(p), Ok(s)) = (window.outer_position(), window.inner_size()) else {
        return;
    };
    if s.width == 0 || s.height == 0 || window.is_minimized().unwrap_or(false) {
        return;
    }
    let app = window.app_handle().clone();
    let widgets = app.state::<DesktopWidgets>();
    let rect = Rect {
        x: p.x,
        y: p.y,
        w: s.width,
        h: s.height,
    };
    let mut app_window = None;
    if let Some(e) = widgets
        .items
        .lock()
        .unwrap()
        .iter_mut()
        .find(|e| e.label == window.label())
    {
        e.rect = Some(rect);
        if e.app_window {
            app_window = Some(e.app_id);
        }
    }
    if let Some(app_id) = app_window {
        app_places::set(app_id, rect);
        return;
    }
    static WAITING: AtomicBool = AtomicBool::new(false);
    if !WAITING.swap(true, Ordering::SeqCst) {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(800));
            WAITING.store(false, Ordering::SeqCst);
            save(&app);
        });
    }
}

/// Open the widgets saved at the last run.
pub fn restore(app: &AppHandle) {
    for s in load() {
        let _ = open(app, s.app_id, s.rect, s.pinned);
    }
}

/// Close every widget window (before exiting), keeping the list for the next start.
pub fn close_all(app: &AppHandle) {
    if app.try_state::<DesktopWidgets>().is_none() {
        return;
    }
    save(app);
    for (label, w) in app.webview_windows() {
        if label.starts_with(PREFIX) {
            let _ = w.destroy();
        }
    }
}

/// Started by the system at login (with "Run at startup" on).
pub fn started_at_login() -> bool {
    std::env::args().skip(1).any(|a| a == AUTOSTART_ARG)
}

/// The main window was not shown at startup (started at login with widgets to show);
/// it is placed where it was the first time it is shown.
static MAIN_PLACED: AtomicBool = AtomicBool::new(false);

/// Place and show the main window at startup, unless Tinker started at login
/// to show its widgets (then it waits in the tray).
pub fn show_main_at_start(app: &AppHandle) {
    if started_at_login() && !app.state::<DesktopWidgets>().is_empty() {
        return;
    }
    // Started by an exported app's shortcut: only the app shows.
    if let Some(app_id) = crate::app_launch::requested() {
        if open_app(app, app_id).is_ok() {
            return;
        }
    }
    show_main(app);
}

/// Bring the main window forward (the tray icon, a widget's "Open in Tinker").
pub fn show_main(app: &AppHandle) {
    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    if !MAIN_PLACED.swap(true, Ordering::SeqCst) {
        crate::winstate::restore(&w.as_ref().window());
    }
    let _ = w.show();
    let _ = w.unminimize();
    let _ = w.set_focus();
}

/// The tray icon: a click shows the main window; its menu has Show and Quit.
pub fn tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "tray-show", "Show Tinker", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "tray-quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;
    *app.state::<DesktopWidgets>().tray_items.lock().unwrap() = vec![show, quit];
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Tinker.click")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "tray-show" => show_main(app),
            "tray-quit" => crate::shutdown(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/// The tray menu in the app's language (the page sends the words).
pub fn set_tray_labels(app: &AppHandle, show: &str, quit: &str) {
    let items = app
        .state::<DesktopWidgets>()
        .tray_items
        .lock()
        .unwrap()
        .clone();
    for (item, text) in items.iter().zip([show, quit]) {
        let _ = item.set_text(text);
    }
}

/// Closing the main window hides it while widgets are on the desktop, so they
/// keep running; Tinker is still in the tray. Returns whether it was hidden.
pub fn hide_main_instead_of_closing(window: &Window) -> bool {
    if window.app_handle().state::<DesktopWidgets>().is_empty() {
        return false;
    }
    crate::winstate::save(window);
    let _ = window.hide();
    true
}

/// Where each exported app's window was last, so it opens there again
/// (`app-windows.json` next to `config.toml`).
mod app_places {
    use super::Rect;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    static PLACES: Mutex<Option<BTreeMap<i64, Rect>>> = Mutex::new(None);

    fn path() -> std::path::PathBuf {
        crate::config::Config::path().with_file_name("app-windows.json")
    }

    fn with<T>(f: impl FnOnce(&mut BTreeMap<i64, Rect>) -> T) -> T {
        let mut places = PLACES.lock().unwrap();
        let map = places.get_or_insert_with(|| {
            std::fs::read_to_string(path())
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default()
        });
        f(map)
    }

    pub fn get(app_id: i64) -> Option<Rect> {
        with(|m| m.get(&app_id).copied())
    }

    /// Kept at once in memory, and on disk once the window has stood still for a moment.
    pub fn set(app_id: i64, rect: Rect) {
        with(|m| m.insert(app_id, rect));
        static WAITING: AtomicBool = AtomicBool::new(false);
        if !WAITING.swap(true, Ordering::SeqCst) {
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(800));
                WAITING.store(false, Ordering::SeqCst);
                if let Ok(json) = with(|m| serde_json::to_string_pretty(m)) {
                    let path = path();
                    if let Some(dir) = path.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    let _ = std::fs::write(path, json);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_widgets_read_back_with_or_without_a_place() {
        let list = vec![
            Saved {
                app_id: 7,
                rect: Some(Rect {
                    x: -10,
                    y: 20,
                    w: 300,
                    h: 200,
                }),
                pinned: true,
            },
            Saved {
                app_id: 8,
                rect: None,
                pinned: false,
            },
        ];
        let json = serde_json::to_string(&list).unwrap();
        let back: Vec<Saved> = serde_json::from_str(&json).unwrap();
        assert_eq!(back[0].app_id, 7);
        assert_eq!(back[0].rect, list[0].rect);
        assert_eq!(back[1].rect, None);
        assert!(back[0].pinned && !back[1].pinned);
    }

    #[test]
    fn a_key_is_given_once_and_only_to_its_window() {
        let w = DesktopWidgets::default();
        w.items.lock().unwrap().push(Entry {
            label: "deskwidget-1".into(),
            app_id: 3,
            task: TASK_BASE + 1,
            key: "k".into(),
            key_issued: false,
            rect: None,
            pinned: false,
            app_window: false,
        });
        assert!(w.issue_key("deskwidget-2").is_none());
        let hello = w.issue_key("deskwidget-1").unwrap();
        assert_eq!((hello.key.as_str(), hello.app_id), ("k", 3));
        assert!(w.issue_key("deskwidget-1").is_none());
        assert_eq!(w.check("deskwidget-1", "k"), Ok((3, TASK_BASE + 1)));
        assert!(w.check("deskwidget-1", "x").is_err());
        assert!(w.check("deskwidget-2", "k").is_err());
    }
}
