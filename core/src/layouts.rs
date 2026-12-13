//! Saved layouts: a snapshot of a whole screen (every window's title and HTML,
//! `/w` ones included, and the grid's sizes) kept as a JSON file, so it can be
//! reopened later or shared with someone else. The desktop keeps them in
//! `<data dir>/layouts/`, the iOS app in its documents; export and import copy
//! them in and out, and a file made on one opens on the other.
//!
//! A file's HTML is untrusted, as with an imported app: it only ever renders
//! in the sandboxed widget iframe.

use crate::screen::{Node, SavedLayout, Window, Windows, MAX_WINDOWS};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const EXT: &str = "tinker-layout";
/// The extension layout files had before the app was called Tinker. They are
/// still read, and the shelf renames its own to `EXT`.
pub const OLD_EXT: &str = "tenkts-layout";
/// The file format this build writes; files from a newer one are refused.
/// Version 1 stored a grid (`widths`, `heights`); version 2 the split tree.
const VERSION: u64 = 2;
pub const MAX_BYTES: usize = 20 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Tile {
    title: String,
    html: String,
}

/// The file as stored: `windows[0]` is the app, the others follow in order.
#[derive(Serialize, Deserialize)]
struct LayoutFile {
    /// Called `tenkts_layout` in files from before the app was called Tinker.
    #[serde(alias = "tenkts_layout")]
    tinker_layout: u64,
    name: String,
    #[serde(default)]
    saved: String,
    columns: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tree: Option<Node>,
    /// Version 1 only.
    #[serde(default, skip_serializing)]
    widths: Option<Vec<u32>>,
    /// Version 1 only.
    #[serde(default, skip_serializing)]
    heights: Option<Vec<u32>>,
    windows: Vec<Tile>,
}

/// A layout in memory: window 0 on its own, the grid with every other window.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub name: String,
    pub saved: String,
    pub title: String,
    pub html: String,
    pub windows: Windows,
}

/// One entry of `/layout`.
#[derive(Serialize)]
pub struct Summary {
    pub name: String,
    pub windows: usize,
    pub saved: String,
    /// How the windows are tiled, for the Layouts card to draw.
    pub tree: Node,
}

/// What to do when a layout with the same name exists.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum OnConflict {
    /// Save nothing and say so, so the user can choose.
    Ask,
    Replace,
    /// Save under the first free "name (2)", "name (3)", …
    KeepBoth,
}

pub fn encode(layout: &Layout) -> String {
    let w = &layout.windows;
    let mut windows = vec![Tile {
        title: layout.title.clone(),
        html: layout.html.clone(),
    }];
    windows.extend(w.extra.iter().map(|x| Tile {
        title: x.title.clone(),
        html: x.html.clone(),
    }));
    let file = LayoutFile {
        tinker_layout: VERSION,
        name: layout.name.clone(),
        saved: layout.saved.clone(),
        columns: w.columns,
        tree: Some(w.tree.clone()),
        widths: None,
        heights: None,
        windows,
    };
    serde_json::to_string_pretty(&file).unwrap_or_default()
}

/// Read a layout file. Anything that is not one, or that a newer Tinker
/// wrote, is refused with a reason the user can act on; sizes that do not fit
/// the windows become equal shares (`Windows::from_saved`).
pub fn decode(text: &str) -> Result<Layout, String> {
    if text.len() > MAX_BYTES {
        return Err(format!(
            "The file is larger than {} MB.",
            MAX_BYTES / (1024 * 1024)
        ));
    }
    let not_layout = || "This is not a Tinker layout file.".to_string();
    let value: serde_json::Value = serde_json::from_str(text).map_err(|_| not_layout())?;
    let version = value
        .get("tinker_layout")
        .or_else(|| value.get("tenkts_layout"))
        .and_then(|v| v.as_u64())
        .ok_or_else(not_layout)?;
    if version > VERSION {
        return Err(format!(
            "This layout was made by a newer Tinker (layout version {version}). Update Tinker to open it."
        ));
    }
    let file: LayoutFile = serde_json::from_value(value).map_err(|_| not_layout())?;
    let mut tiles = file.windows.into_iter();
    let first = tiles.next().ok_or("The layout has no windows.")?;
    let extra: Vec<Window> = tiles
        .map(|t| Window {
            html: upgrade_blank(&t.title, t.html),
            title: t.title,
            shell: true,
        })
        .collect();
    if extra.len() + 1 > MAX_WINDOWS {
        return Err(format!("A layout holds at most {MAX_WINDOWS} windows."));
    }
    let saved = SavedLayout {
        columns: Some(file.columns),
        tree: file.tree,
        widths: file.widths,
        heights: file.heights,
    };
    Ok(Layout {
        name: clean_name(&file.name),
        saved: file.saved,
        html: upgrade_blank(&first.title, first.html),
        title: first.title,
        windows: Windows::from_saved(extra, saved),
    })
}

/// A layout drawn in the Layouts card: `tree` tiled with empty windows,
/// each showing its number until something is opened in it.
pub fn designed(name: String, saved: String, tree: Node) -> Result<Layout, String> {
    let windows = Windows::from_tree(tree, |n| blank(n).1)?;
    let (title, first) = blank(0);
    Ok(Layout {
        name,
        saved,
        title,
        html: first.html,
        windows,
    })
}

/// The layouts a new shelf starts with, as (name, tree): one window first.
const EXAMPLES: [(&str, &str); 3] = [
    ("Single window", "0"),
    (
        "Two columns",
        r#"{"split":"right","sizes":[50,50],"children":[0,1]}"#,
    ),
    (
        "Work",
        r#"{"split":"right","sizes":[60,40],"children":[0,{"split":"down","sizes":[50,50],"children":[1,2]}]}"#,
    ),
];

/// Marks a shelf that has had the examples, so deleted ones stay deleted.
const EXAMPLES_MARK: &str = ".examples";

/// Empty window `n` (0 is the app's): a page with its number. Also what a
/// window is left with when its app is dragged to another one.
pub fn empty_window(n: usize) -> Window {
    blank(n).1
}

/// Whether `w` is an empty window (as `empty_window` makes them), not an app.
pub fn is_empty_window(w: &Window) -> bool {
    w.html == blank_html(&w.title)
}

/// Empty window `n`: its title, and a page with its number.
fn blank(n: usize) -> (String, Window) {
    let title = format!("Window {n}");
    let window = Window {
        title: title.clone(),
        html: blank_html(&title),
        shell: true,
    };
    (title, window)
}

/// The page of an empty window: its title in the middle, filling the window
/// exactly (fixed to the edges, so the body's margin never makes it scroll).
fn blank_html(title: &str) -> String {
    format!(
        "<div style=\"position:fixed;inset:0;display:grid;place-items:center;font:600 15px system-ui,sans-serif;opacity:.45\">{title}</div>"
    )
}

/// An empty window's page as layouts saved before 2026-10-28 have it (a
/// scrollbar, from 100vh plus the body's margin) becomes today's.
fn upgrade_blank(title: &str, html: String) -> String {
    let old = format!(
        "<div style=\"height:100vh;display:grid;place-items:center;font:600 15px system-ui,sans-serif;opacity:.45\">{title}</div>"
    );
    if html == old {
        blank_html(title)
    } else {
        html
    }
}

/// A name made safe as a file name, never empty.
pub fn clean_name(name: &str) -> String {
    crate::appfile::file_stem(name, "Layout")
}

/// The folder that holds the saved layouts. Tests point it elsewhere.
pub struct Shelf(PathBuf);

impl Shelf {
    /// The layouts kept in `folder`.
    pub fn new(folder: PathBuf) -> Shelf {
        Shelf(folder)
    }

    fn path_for(&self, name: &str) -> PathBuf {
        self.0.join(format!("{}.{EXT}", clean_name(name)))
    }

    /// Give layout files with the old extension the new one (a file of the
    /// same name with the new extension wins, and the old one is left alone).
    fn rename_old(&self) {
        let Ok(entries) = std::fs::read_dir(&self.0) else {
            return;
        };
        for path in entries.flatten().map(|e| e.path()) {
            if path.extension().is_some_and(|x| x == OLD_EXT) {
                let new = path.with_extension(EXT);
                if !new.exists() {
                    let _ = std::fs::rename(&path, new);
                }
            }
        }
    }

    /// Put the example layouts on the shelf, once: the first time it is
    /// looked at. A layout of the same name the user already has is kept.
    pub fn add_examples(&self, saved: &str) {
        let mark = self.0.join(EXAMPLES_MARK);
        if mark.exists() || std::fs::create_dir_all(&self.0).is_err() {
            return;
        }
        for (name, tree) in EXAMPLES {
            let Ok(tree) = serde_json::from_str(tree) else {
                continue;
            };
            if let Ok(mut layout) = designed(name.into(), saved.into(), tree) {
                let _ = self.save(&mut layout, OnConflict::Ask);
            }
        }
        let _ = std::fs::write(mark, "");
    }

    /// Every saved layout, oldest first, so a new one goes at the end (replacing
    /// one keeps its place). Files that cannot be read are left out.
    pub fn list(&self) -> Vec<Summary> {
        self.rename_old();
        let Ok(entries) = std::fs::read_dir(&self.0) else {
            return Vec::new();
        };
        let mut out: Vec<(std::time::SystemTime, Summary)> = entries
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == EXT))
            .filter_map(|e| {
                let meta = e.metadata().ok()?;
                let added = meta.created().or_else(|_| meta.modified()).ok()?;
                let layout = decode(&std::fs::read_to_string(e.path()).ok()?).ok()?;
                Some((added, layout))
            })
            .map(|(added, l)| {
                (
                    added,
                    Summary {
                        windows: l.windows.count(),
                        tree: l.windows.tree,
                        name: l.name,
                        saved: l.saved,
                    },
                )
            })
            .collect();
        out.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()))
        });
        out.into_iter().map(|(_, s)| s).collect()
    }

    /// Read the layout called `name`.
    pub fn load(&self, name: &str) -> Result<Layout, String> {
        self.rename_old();
        let text = std::fs::read_to_string(self.path_for(name)).map_err(|_| missing(name))?;
        decode(&text)
    }

    /// Save `layout`; returns the name it was saved under, or `None` when the
    /// name is taken and `how` is `Ask`.
    pub fn save(&self, layout: &mut Layout, how: OnConflict) -> Result<Option<String>, String> {
        self.rename_old();
        layout.name = clean_name(&layout.name);
        if self.path_for(&layout.name).exists() {
            match how {
                OnConflict::Ask => return Ok(None),
                OnConflict::Replace => {}
                OnConflict::KeepBoth => layout.name = self.free_name(&layout.name),
            }
        }
        std::fs::create_dir_all(&self.0)
            .map_err(|e| format!("Could not create the layouts folder: {e}"))?;
        std::fs::write(self.path_for(&layout.name), encode(layout))
            .map_err(|e| format!("Could not save the layout: {e}"))?;
        Ok(Some(layout.name.clone()))
    }

    /// The first of "name 2", "name 3", … that is not taken.
    fn free_name(&self, name: &str) -> String {
        (2..)
            .map(|n| clean_name(&format!("{name} {n}")))
            .find(|n| !self.path_for(n).exists())
            .unwrap_or_else(|| name.to_string())
    }

    /// Delete the layout called `name` and return its file, so Undo can put it back.
    pub fn delete(&self, name: &str) -> Result<String, String> {
        self.rename_old();
        let path = self.path_for(name);
        let text = std::fs::read_to_string(&path).map_err(|_| missing(name))?;
        std::fs::remove_file(&path).map_err(|e| format!("Could not delete the layout: {e}"))?;
        Ok(text)
    }
}

fn missing(name: &str) -> String {
    format!("There is no saved layout called \"{}\".", clean_name(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::{Place, Side};

    fn sample() -> Layout {
        let mut windows = Windows::default();
        for (i, t) in ["Calculator", "Notes"].iter().enumerate() {
            let w = Window {
                title: t.to_string(),
                html: format!("<p>{t}</p>"),
                shell: true,
            };
            windows.set(i + 1, w, None, 2).unwrap();
        }
        windows.resize(&[], &[2.0, 1.0]).unwrap();
        windows
            .move_to(
                2,
                Place {
                    beside: 0,
                    side: Side::Below,
                },
            )
            .unwrap();
        Layout {
            name: "Work".into(),
            saved: "2026-10-12".into(),
            title: "Clock".into(),
            html: "<p>Clock</p>".into(),
            windows,
        }
    }

    #[test]
    fn round_trips() {
        let l = sample();
        assert_eq!(decode(&encode(&l)).unwrap(), l);
    }

    #[test]
    fn refuses_what_it_cannot_open() {
        let not = "This is not a Tinker layout file.";
        assert_eq!(decode("hello").unwrap_err(), not);
        assert_eq!(decode(r#"{"name": "x"}"#).unwrap_err(), not);
        let newer = encode(&sample()).replacen("\"tinker_layout\": 2", "\"tinker_layout\": 3", 1);
        assert!(decode(&newer)
            .unwrap_err()
            .contains("newer Tinker (layout version 3)"));
        let empty = r#"{"tinker_layout":1,"name":"x","columns":2,"widths":[],"windows":[]}"#;
        assert_eq!(decode(empty).unwrap_err(), "The layout has no windows.");
        assert!(decode(&" ".repeat(MAX_BYTES + 1))
            .unwrap_err()
            .contains("larger than 20 MB"));
    }

    #[test]
    fn version_1_grids_and_bad_sizes_still_open() {
        let tiles = r#""windows":[{"title":"a","html":"a"},{"title":"b","html":"b"},{"title":"c","html":"c"}]"#;
        let v1 = format!(
            r#"{{"tinker_layout":1,"name":"x","columns":2,"widths":[60,40,100],"heights":[70,30],{tiles}}}"#
        );
        assert_eq!(
            decode(&v1).unwrap().windows.describe(),
            "down[70% right[60% 0, 40% 1], 30% 2]"
        );
        let bad = format!(
            r#"{{"tinker_layout":1,"name":"x","columns":2,"widths":[90,90,90],"heights":[1],{tiles}}}"#
        );
        let l = decode(&bad).unwrap();
        assert_eq!(l.windows.describe(), "down[50% right[50% 0, 50% 1], 50% 2]");
        assert!(l.windows.extra.iter().all(|w| w.shell));
        assert_eq!(l.windows.check(), Ok(()));
    }

    #[test]
    fn designed_layouts_fill_the_tree_with_blank_windows() {
        let tree: Node = serde_json::from_str(
            r#"{"split":"right","sizes":[50,50],"children":[0,{"split":"down","sizes":[50,50],"children":[1,2]}]}"#,
        )
        .unwrap();
        let l = designed("Three".into(), "2026-10-28".into(), tree).unwrap();
        assert_eq!(l.windows.describe(), "right[50% 0, 50% down[50% 1, 50% 2]]");
        assert_eq!(l.title, "Window 0");
        assert_eq!(l.windows.extra[1].title, "Window 2");
        assert!(l.html.contains("position:fixed;inset:0") && !l.html.contains("100vh"));
        assert!(l.windows.extra.iter().all(is_empty_window));
        assert!(!is_empty_window(&Window {
            title: "Window 2".into(),
            html: "<p>clock</p>".into(),
            shell: false,
        }));
        assert_eq!(decode(&encode(&l)).unwrap(), l);
        let lone = designed("One".into(), String::new(), Node::Pane(0)).unwrap();
        assert!(lone.windows.is_empty());
        assert_eq!(decode(&encode(&lone)).unwrap(), lone);
        let twice: Node =
            serde_json::from_str(r#"{"split":"right","sizes":[50,50],"children":[0,0]}"#).unwrap();
        assert!(designed("Bad".into(), String::new(), twice).is_err());
    }

    #[test]
    fn blank_windows_saved_with_a_scrollbar_open_without_one() {
        let tree: Node =
            serde_json::from_str(r#"{"split":"right","sizes":[50,50],"children":[0,1]}"#).unwrap();
        let l = designed("Two".into(), String::new(), tree).unwrap();
        let old = |t: &str| {
            format!("<div style=\\\"height:100vh;display:grid;place-items:center;font:600 15px system-ui,sans-serif;opacity:.45\\\">{t}</div>")
        };
        let text = encode(&l)
            .replace(
                &blank_html("Window 0").replace('"', "\\\""),
                &old("Window 0"),
            )
            .replace(
                &blank_html("Window 1").replace('"', "\\\""),
                &old("Window 1"),
            );
        assert!(text.contains("100vh"));
        assert_eq!(decode(&text).unwrap(), l);
    }

    #[test]
    fn a_new_shelf_gets_the_examples_once() {
        let _home_tmp = tempfile::tempdir().unwrap();
        let home = _home_tmp.path().to_path_buf();
        let shelf = Shelf(home.clone());
        shelf.add_examples("2026-10-28");
        let names = |s: &Shelf| s.list().into_iter().map(|l| l.name).collect::<Vec<_>>();
        assert_eq!(names(&shelf), ["Single window", "Two columns", "Work"]);
        assert_eq!(
            shelf.load("Work").unwrap().windows.describe(),
            "right[60% 0, 40% down[50% 1, 50% 2]]"
        );
        shelf.delete("Work").unwrap();
        shelf.add_examples("2026-10-28");
        assert_eq!(names(&shelf), ["Single window", "Two columns"]);
    }

    #[test]
    fn files_from_before_the_rename_still_open() {
        let old = encode(&sample()).replacen("\"tinker_layout\"", "\"tenkts_layout\"", 1);
        assert_eq!(decode(&old).unwrap(), sample());
        let _home_tmp = tempfile::tempdir().unwrap();
        let home = _home_tmp.path().to_path_buf();
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join(format!("Work.{OLD_EXT}")), &old).unwrap();
        let shelf = Shelf(home.clone());
        assert_eq!(shelf.list()[0].name, "Work");
        assert!(home.join(format!("Work.{EXT}")).exists());
        assert!(!home.join(format!("Work.{OLD_EXT}")).exists());
        assert!(shelf.load("Work").is_ok());
    }

    #[test]
    fn new_layouts_go_at_the_end() {
        let _home_tmp = tempfile::tempdir().unwrap();
        let home = _home_tmp.path().to_path_buf();
        let shelf = Shelf(home.clone());
        for name in ["Zed", "Abc"] {
            let mut l = Layout {
                name: name.into(),
                ..sample()
            };
            shelf.save(&mut l, OnConflict::Ask).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        shelf.save(&mut sample(), OnConflict::Ask).unwrap();
        let names = |s: &Shelf| s.list().into_iter().map(|l| l.name).collect::<Vec<_>>();
        assert_eq!(names(&shelf), ["Zed", "Abc", "Work"]);
        // Replacing one keeps its place.
        let mut zed = Layout {
            name: "Zed".into(),
            ..sample()
        };
        shelf.save(&mut zed, OnConflict::Replace).unwrap();
        assert_eq!(names(&shelf), ["Zed", "Abc", "Work"]);
    }

    #[test]
    fn names_are_safe_and_conflicts_are_explicit() {
        assert_eq!(clean_name("../../etc/passwd"), "etc passwd");
        assert_eq!(clean_name("  "), "Layout");
        let _home_tmp = tempfile::tempdir().unwrap();
        let home = _home_tmp.path().to_path_buf();
        let shelf = Shelf(home.clone());
        let mut l = sample();
        assert_eq!(
            shelf.save(&mut l, OnConflict::Ask).unwrap().as_deref(),
            Some("Work")
        );
        assert_eq!(shelf.save(&mut l.clone(), OnConflict::Ask).unwrap(), None);
        assert_eq!(
            shelf
                .save(&mut l.clone(), OnConflict::KeepBoth)
                .unwrap()
                .as_deref(),
            Some("Work 2")
        );
        assert_eq!(
            shelf
                .save(&mut l.clone(), OnConflict::Replace)
                .unwrap()
                .as_deref(),
            Some("Work")
        );
        let names: Vec<String> = shelf.list().into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["Work", "Work 2"]);
        assert_eq!(shelf.load("Work 2").unwrap().windows, l.windows);
        let text = shelf.delete("Work").unwrap();
        assert!(shelf.load("Work").is_err());
        assert_eq!(decode(&text).unwrap().name, "Work");
    }
}
