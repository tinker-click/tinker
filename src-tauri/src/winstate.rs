//! Remembers the main window's size, position and maximized state between runs.
//!
//! Stored (in physical pixels) next to `config.toml`. At startup the saved rectangle
//! is only used if it is really visible on a connected monitor; otherwise the window
//! is maximized on the primary monitor.

use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::{PhysicalPosition, PhysicalSize, Window};

/// Minimum part of the window's title-bar strip that must lie on a monitor.
const MIN_VISIBLE_W: i32 = 120;
const MIN_VISIBLE_H: i32 = 40;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Saved {
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    maximized: bool,
}

/// Last known rectangle of the window in its normal (not maximized) state.
static NORMAL: Mutex<Option<(i32, i32, u32, u32)>> = Mutex::new(None);

fn path() -> std::path::PathBuf {
    crate::config::Config::path().with_file_name("window-state.json")
}

fn load() -> Option<Saved> {
    serde_json::from_str(&std::fs::read_to_string(path()).ok()?).ok()
}

/// Track the normal rectangle; call on every move/resize.
pub fn track(window: &Window) {
    if window.is_maximized().unwrap_or(false)
        || window.is_fullscreen().unwrap_or(false)
        || window.is_minimized().unwrap_or(false)
    {
        return;
    }
    if let (Ok(p), Ok(s)) = (window.outer_position(), window.outer_size()) {
        if s.width > 0 && s.height > 0 {
            *NORMAL.lock().unwrap() = Some((p.x, p.y, s.width, s.height));
        }
    }
}

pub fn save(window: &Window) {
    track(window);
    let Some((x, y, w, h)) = *NORMAL.lock().unwrap() else {
        return;
    };
    let state = Saved {
        x,
        y,
        w,
        h,
        maximized: window.is_maximized().unwrap_or(false),
    };
    let path = path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_string_pretty(&state) {
        let _ = std::fs::write(path, json);
    }
}

fn visible_on_some_monitor(window: &Window, s: &Saved) -> bool {
    let Ok(monitors) = window.available_monitors() else {
        return false;
    };
    let (left, right) = (s.x, s.x.saturating_add(s.w as i32));
    let (top, bottom) = (s.y, s.y.saturating_add(MIN_VISIBLE_H));
    monitors.iter().any(|m| {
        let (mp, ms) = (m.position(), m.size());
        let ox = right.min(mp.x + ms.width as i32) - left.max(mp.x);
        let oy = bottom.min(mp.y + ms.height as i32) - top.max(mp.y);
        ox >= MIN_VISIBLE_W && oy >= MIN_VISIBLE_H
    })
}

/// Shrink and shift the saved rectangle so it lies inside the work area (the monitor
/// minus the taskbar/dock) of the monitor it overlaps most. A rectangle saved on another
/// display layout or scale can otherwise extend behind the taskbar.
fn fit_to_work_area(window: &Window, s: &Saved) -> (i32, i32, u32, u32) {
    let rect = (s.x, s.y, s.w, s.h);
    let Ok(monitors) = window.available_monitors() else {
        return rect;
    };
    let overlap = |m: &tauri::window::Monitor| {
        let a = m.work_area();
        let ox = (s.x + s.w as i32).min(a.position.x + a.size.width as i32) - s.x.max(a.position.x);
        let oy =
            (s.y + s.h as i32).min(a.position.y + a.size.height as i32) - s.y.max(a.position.y);
        ox.max(0) as i64 * oy.max(0) as i64
    };
    let Some(m) = monitors.iter().max_by_key(|m| overlap(m)) else {
        return rect;
    };
    let a = m.work_area();
    let w = s.w.min(a.size.width);
    let h = s.h.min(a.size.height);
    let x =
        s.x.clamp(a.position.x, a.position.x + (a.size.width - w) as i32);
    let y =
        s.y.clamp(a.position.y, a.position.y + (a.size.height - h) as i32);
    (x, y, w, h)
}

/// `set_size` sets the inner (client) size, but the file stores the outer size. Aim the
/// outer size at `w` x `h`, correcting by what the window reports. The frame is not
/// constant (the menu bar appears after the window is shown), so this runs again after `show`.
fn set_outer_size_exact(window: &Window, w: u32, h: u32) {
    for _ in 0..3 {
        let (Ok(outer), Ok(inner)) = (window.outer_size(), window.inner_size()) else {
            return;
        };
        let (dw, dh) = (
            w as i64 - outer.width as i64,
            h as i64 - outer.height as i64,
        );
        if dw == 0 && dh == 0 {
            return;
        }
        let nw = (inner.width as i64 + dw).max(1) as u32;
        let nh = (inner.height as i64 + dh).max(1) as u32;
        let _ = window.set_size(PhysicalSize::new(nw, nh));
    }
}

/// Restore the saved placement (or maximize on the primary monitor) and show the window.
pub fn restore(window: &Window) {
    let _ = window.set_fullscreen(false);
    match load().filter(|s| s.w >= 200 && s.h >= 150 && visible_on_some_monitor(window, s)) {
        Some(s) => {
            let (x, y, w, h) = fit_to_work_area(window, &s);
            // Move first: moving to a monitor with another scale factor makes Windows
            // rescale the window, which would shrink/grow a size set beforehand.
            let _ = window.set_position(PhysicalPosition::new(x, y));
            set_outer_size_exact(window, w, h);
            let _ = window.set_position(PhysicalPosition::new(x, y));
            *NORMAL.lock().unwrap() = Some((x, y, w, h));
            if s.maximized {
                let _ = window.maximize();
            }
        }
        None => {
            if let Ok(Some(m)) = window.primary_monitor() {
                let _ = window.set_position(*m.position());
            }
            let _ = window.maximize();
        }
    }
    let _ = window.show();
    if let Some((_, _, w, h)) = *NORMAL.lock().unwrap() {
        if !window.is_maximized().unwrap_or(false) {
            set_outer_size_exact(window, w, h);
        }
    }
}
