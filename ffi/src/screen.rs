//! The windows of an app on the stage, tiled like a split view: the same rules
//! as the desktop (`tinker_core::screen`). Window 0 is the app itself; the
//! model opens more with `split_ui`, and the person with Open Beside, by
//! dragging, closing and resizing.

use crate::{failed, CoreError};
use serde_json::Value;
use std::sync::Mutex;
use tinker_core::screen::{self, Place, SavedLayout, Side, SplitChange, Window, Windows};

/// Where a window goes next to another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum WindowSide {
    Right,
    Left,
    Below,
    Above,
}

impl From<WindowSide> for Side {
    fn from(s: WindowSide) -> Side {
        match s {
            WindowSide::Right => Side::Right,
            WindowSide::Left => Side::Left,
            WindowSide::Below => Side::Below,
            WindowSide::Above => Side::Above,
        }
    }
}

/// One extra window (1, 2, …).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ExtraWindow {
    pub title: String,
    pub html: String,
    /// Opened only for now: on screen, but not saved with the app.
    pub shell: bool,
}

/// What a `split_ui` call changed.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SplitResult {
    /// The result the model gets.
    pub note: String,
    /// The window opened or replaced, if any.
    pub opened: Option<u32>,
    /// The window closed, if any (the ones after it moved up one number).
    pub closed: Option<u32>,
    /// Every extra window was closed.
    pub closed_all: bool,
}

#[derive(Default, uniffi::Object)]
pub struct Screen {
    windows: Mutex<Windows>,
}

impl Screen {
    /// The windows as they are now (for saving a layout).
    pub(crate) fn snapshot(&self) -> Windows {
        self.windows.lock().unwrap().clone()
    }

    fn edit<T>(
        &self,
        change: impl FnOnce(&mut Windows) -> Result<T, String>,
    ) -> Result<T, CoreError> {
        let mut w = self.windows.lock().unwrap();
        let mut next = w.clone(); // all or nothing
        let out = change(&mut next).map_err(failed)?;
        *w = next;
        Ok(out)
    }
}

#[uniffi::export]
impl Screen {
    /// The app alone on screen.
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self::default()
    }

    /// The windows saved with an app, as the library sends them (`null`, or a
    /// screen that does not fit, gives the app alone or a plain grid).
    #[uniffi::constructor]
    pub fn from_saved(json: String) -> Self {
        let v: Value = serde_json::from_str(&json).unwrap_or(Value::Null);
        let extra: Vec<Window> = serde_json::from_value(v["extra"].clone()).unwrap_or_default();
        let layout = SavedLayout {
            columns: v["columns"].as_u64().map(|c| c as usize),
            tree: serde_json::from_value(v["tree"].clone()).ok(),
            ..SavedLayout::default()
        };
        Self {
            windows: Mutex::new(Windows::from_saved(extra, layout)),
        }
    }

    /// Run the model's `split_ui` call. `columns` is how many windows a row
    /// holds while the screen is a plain grid.
    pub fn split_ui(&self, input: String, columns: u32) -> Result<SplitResult, CoreError> {
        let input: Value = serde_json::from_str(&input)
            .map_err(|e| failed(format!("The input was not valid JSON: {e}")))?;
        let (change, note) = self.edit(|w| screen::split_ui(w, &input, columns as usize))?;
        let mut out = SplitResult {
            note,
            opened: None,
            closed: None,
            closed_all: false,
        };
        match change {
            SplitChange::Opened(n) => out.opened = Some(n as u32),
            SplitChange::Closed(n) => out.closed = Some(n as u32),
            SplitChange::ClosedAll => out.closed_all = true,
            SplitChange::Arranged => {}
        }
        Ok(out)
    }

    /// Run the model's `read_window` call: the title and HTML a window shows.
    /// `app` is window 0's (title, html), when the host knows it.
    pub fn read_window(
        &self,
        input: String,
        app: Option<ExtraWindow>,
    ) -> Result<String, CoreError> {
        let input: Value = serde_json::from_str(&input)
            .map_err(|e| failed(format!("The input was not valid JSON: {e}")))?;
        let windows = self.snapshot();
        screen::read_window(
            &windows,
            &input,
            app.as_ref().map(|a| (a.title.as_str(), a.html.as_str())),
        )
        .map_err(failed)
    }

    /// Open a window after the others: next to `beside` on `side` when both
    /// are given, otherwise where the tiling puts it. Returns its number.
    pub fn open_next(
        &self,
        window: ExtraWindow,
        beside: Option<u32>,
        side: Option<WindowSide>,
        columns: u32,
    ) -> Result<u32, CoreError> {
        let place = beside.zip(side).map(|(b, s)| Place {
            beside: b as usize,
            side: s.into(),
        });
        self.edit(|w| {
            let index = w.count();
            let window = Window {
                title: window.title,
                html: window.html,
                shell: window.shell,
            };
            w.set(index, window, place, columns as usize)?;
            Ok(index as u32)
        })
    }

    /// Show `window` in window `index` (1, 2, …) in place of what it showed, or
    /// as a new window when `index` is the next number; the tiling stays.
    pub fn put(&self, index: u32, window: ExtraWindow, columns: u32) -> Result<(), CoreError> {
        self.edit(|w| {
            let window = Window {
                title: window.title,
                html: window.html,
                shell: window.shell,
            };
            w.set(index as usize, window, None, columns as usize)
                .map(|_| ())
        })
    }

    /// Close window `index` (1 or more); the ones after it move up one number.
    pub fn close(&self, index: u32) -> Result<(), CoreError> {
        self.edit(|w| w.close(index as usize))
    }

    pub fn close_all(&self) {
        self.windows.lock().unwrap().close_all();
    }

    /// Move window `n` next to window `beside`.
    pub fn move_to(&self, n: u32, beside: u32, side: WindowSide) -> Result<(), CoreError> {
        self.edit(|w| {
            w.move_to(
                n as usize,
                Place {
                    beside: beside as usize,
                    side: side.into(),
                },
            )
        })
    }

    /// Swap the places of windows `a` and `b`.
    pub fn swap(&self, a: u32, b: u32) -> Result<(), CoreError> {
        self.edit(|w| w.swap(a as usize, b as usize))
    }

    /// Set the sizes of the split at `path` (child indexes from the top), one weight per child.
    pub fn resize(&self, path: Vec<u32>, weights: Vec<f64>) -> Result<(), CoreError> {
        let path: Vec<usize> = path.into_iter().map(|i| i as usize).collect();
        self.edit(|w| w.resize(&path, &weights))
    }

    /// The extra windows, in order (window 1 first).
    pub fn windows(&self) -> Vec<ExtraWindow> {
        self.windows
            .lock()
            .unwrap()
            .extra
            .iter()
            .map(|w| ExtraWindow {
                title: w.title.clone(),
                html: w.html.clone(),
                shell: w.shell,
            })
            .collect()
    }

    /// How many windows there are, the app's own included.
    pub fn count(&self) -> u32 {
        self.windows.lock().unwrap().count() as u32
    }

    /// The tiling, `{"columns", "tree", "pending"}`: a tree node is a window
    /// number, or `{"split": "right" | "down", "sizes": [percent…], "children": […]}`.
    pub fn layout_json(&self) -> String {
        self.windows.lock().unwrap().layout_event().to_string()
    }

    /// What the model is told about the screen.
    pub fn note(&self) -> String {
        screen::screen_note(&self.windows.lock().unwrap())
    }

    /// What is saved with the app (`set_windows`): the windows opened only for
    /// now are left out.
    pub fn persisted_json(&self) -> String {
        serde_json::to_string(&self.windows.lock().unwrap().persisted())
            .unwrap_or_else(|_| "null".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(t: &str) -> ExtraWindow {
        ExtraWindow {
            title: t.into(),
            html: format!("<p>{t}</p>"),
            shell: false,
        }
    }

    #[test]
    fn opens_arranges_and_saves() {
        let s = Screen::new();
        assert_eq!(s.open_next(win("a"), None, None, 4).unwrap(), 1);
        assert_eq!(
            s.open_next(win("b"), Some(0), Some(WindowSide::Below), 4)
                .unwrap(),
            2
        );
        assert_eq!(s.count(), 3);
        let r = s
            .split_ui(r#"{"window": 1, "close": true}"#.into(), 4)
            .unwrap();
        assert_eq!(r.closed, Some(1));
        assert_eq!(s.windows()[0].title, "b");
        assert!(s
            .split_ui(r#"{"window": 9, "beside": 0, "side": "left"}"#.into(), 4)
            .is_err());
        let r = s
            .split_ui(
                r#"{"html": "<p>c</p>", "title": "C", "window": 2, "beside": 1, "side": "right"}"#
                    .into(),
                4,
            )
            .unwrap();
        assert_eq!(r.opened, Some(2));
        let saved = s.persisted_json();
        let back = Screen::from_saved(saved);
        assert_eq!(back.layout_json(), s.layout_json());
        assert_eq!(back.windows(), s.windows());
        // Shell windows are not saved.
        s.open_next(
            ExtraWindow {
                shell: true,
                ..win("d")
            },
            None,
            None,
            4,
        )
        .unwrap();
        assert_eq!(Screen::from_saved(s.persisted_json()).count(), 3);
        assert_eq!(Screen::from_saved("null".into()).count(), 1);
    }
}
