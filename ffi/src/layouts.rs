//! Saved layouts on iOS: a whole screen of windows kept as a file in the app's
//! documents, the same format as the desktop's (`tinker_core::layouts`), so a
//! layout shared from one opens on the other.

use crate::{failed, CoreError, Screen};
use std::path::PathBuf;
use std::sync::Arc;
use tinker_core::layouts::{self, Layout, OnConflict, Shelf};

/// One saved layout in the list.
#[derive(Debug, uniffi::Record)]
pub struct LayoutSummary {
    pub name: String,
    /// The app's own window included.
    pub windows: u32,
    /// The day it was saved (YYYY-MM-DD).
    pub saved: String,
}

/// A layout to show: window 0, and the others as `Screen::from_saved` reads them.
#[derive(Debug, uniffi::Record)]
pub struct LayoutData {
    pub name: String,
    pub title: String,
    pub html: String,
    pub windows_json: String,
}

/// A layout added from a file (import, or Undo after a delete).
#[derive(Debug, uniffi::Record)]
pub struct LayoutAdded {
    pub name: String,
    /// The file's name was taken, so it was saved under another.
    pub renamed: bool,
}

#[derive(uniffi::Object)]
pub struct LayoutShelf {
    shelf: Shelf,
}

fn data(layout: Layout) -> LayoutData {
    LayoutData {
        windows_json: serde_json::to_string(&layout.windows).unwrap_or_else(|_| "null".into()),
        name: layout.name,
        title: layout.title,
        html: layout.html,
    }
}

#[uniffi::export]
impl LayoutShelf {
    /// The layouts kept in `folder`.
    #[uniffi::constructor]
    pub fn new(folder: String) -> Self {
        Self {
            shelf: Shelf::new(PathBuf::from(folder)),
        }
    }

    pub fn list(&self) -> Vec<LayoutSummary> {
        self.shelf
            .list()
            .into_iter()
            .map(|s| LayoutSummary {
                name: s.name,
                windows: s.windows as u32,
                saved: s.saved,
            })
            .collect()
    }

    pub fn load(&self, name: String) -> Result<LayoutData, CoreError> {
        self.shelf.load(&name).map(data).map_err(failed)
    }

    /// Save the screen as `name`: window 0 (`title`, `html`) and every window
    /// beside it. Returns the name it was saved under, or `None` when the name
    /// is taken and `replace` is false.
    pub fn save(
        &self,
        name: String,
        title: String,
        html: String,
        screen: Arc<Screen>,
        replace: bool,
    ) -> Result<Option<String>, CoreError> {
        let windows = screen.snapshot();
        if windows.is_empty() {
            return Err(failed(
                "A layout needs at least two windows. Open another app beside this one first.",
            ));
        }
        let mut layout = Layout {
            name,
            saved: tinker_core::prompt::today_utc(),
            title,
            html,
            windows,
        };
        let how = if replace {
            OnConflict::Replace
        } else {
            OnConflict::Ask
        };
        self.shelf.save(&mut layout, how).map_err(failed)
    }

    /// Delete a layout; returns its file, for Undo (`add`).
    pub fn delete(&self, name: String) -> Result<String, CoreError> {
        self.shelf.delete(&name).map_err(failed)
    }

    /// Add a layout file (an import, or Undo); a taken name gets a number.
    pub fn add(&self, text: String) -> Result<LayoutAdded, CoreError> {
        let mut layout = layouts::decode(&text).map_err(failed)?;
        let wanted = layout.name.clone();
        let name = self
            .shelf
            .save(&mut layout, OnConflict::KeepBoth)
            .map_err(failed)?
            .unwrap_or_default();
        Ok(LayoutAdded {
            renamed: name != wanted,
            name,
        })
    }

    /// The file for a layout, to share.
    pub fn export(&self, name: String) -> Result<String, CoreError> {
        self.shelf
            .load(&name)
            .map(|l| layouts::encode(&l))
            .map_err(failed)
    }
}

/// The extension of layout files.
#[uniffi::export]
pub fn layout_file_extension() -> String {
    layouts::EXT.into()
}

/// Empty window `n` (0 is the app's): a page with its number, what a window shows
/// once the app in it is closed, or when it is added empty.
#[uniffi::export]
pub fn empty_window(n: u32) -> crate::ExtraWindow {
    let w = layouts::empty_window(n as usize);
    crate::ExtraWindow {
        title: w.title,
        html: w.html,
        shell: false,
    }
}

/// Whether `window` is an empty window (as `empty_window` makes them), not an app.
#[uniffi::export]
pub fn is_empty_window(window: crate::ExtraWindow) -> bool {
    layouts::is_empty_window(&tinker_core::screen::Window {
        title: window.title,
        html: window.html,
        shell: window.shell,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ExtraWindow, WindowSide};

    #[test]
    fn saves_lists_shares_and_restores() {
        let _dir_tmp = tempfile::tempdir().unwrap();
        let dir = _dir_tmp.path().to_path_buf();
        let shelf = LayoutShelf::new(dir.to_string_lossy().into());
        let screen = Arc::new(Screen::new());
        assert!(shelf
            .save(
                "Desk".into(),
                "Clock".into(),
                "<p>c</p>".into(),
                screen.clone(),
                false
            )
            .is_err());
        let w = ExtraWindow {
            title: "Notes".into(),
            html: "<p>n</p>".into(),
            shell: false,
        };
        screen
            .open_next(w, Some(0), Some(WindowSide::Below), 4)
            .unwrap();
        assert_eq!(
            shelf
                .save(
                    "Desk".into(),
                    "Clock".into(),
                    "<p>c</p>".into(),
                    screen.clone(),
                    false
                )
                .unwrap()
                .as_deref(),
            Some("Desk")
        );
        assert_eq!(
            shelf
                .save(
                    "Desk".into(),
                    "Clock".into(),
                    "<p>c</p>".into(),
                    screen.clone(),
                    false
                )
                .unwrap(),
            None
        );
        assert_eq!(shelf.list()[0].windows, 2);
        let loaded = shelf.load("Desk".into()).unwrap();
        assert_eq!(
            Screen::from_saved(loaded.windows_json).layout_json(),
            screen.layout_json()
        );
        let file = shelf.delete("Desk".into()).unwrap();
        assert!(shelf.list().is_empty());
        assert_eq!(shelf.add(file.clone()).unwrap().name, "Desk");
        assert!(shelf.add(file).unwrap().renamed);
        assert!(shelf
            .export("Desk".into())
            .unwrap()
            .contains("tinker_layout"));
    }
}
