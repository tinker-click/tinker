//! Windows and layouts: closing, resizing, moving and splitting windows, and saved layouts.

use super::app_files::{capture_screen, fresh, pick_open_path, pick_save_path, Screen};
use super::CmdResult;
use crate::{
    agent,
    state::{AppState, TaskId},
};
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, State};

/// Close one extra window of the screen (`/close-window`).
#[tauri::command]
pub fn close_window(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    index: usize,
) -> CmdResult<()> {
    state.check(&token)?;
    agent::close_window(&app, &state, task, index)
}

/// The ✕ on extra window `index`: close the app in it (the window stays,
/// empty), or the window itself when it is empty.
#[tauri::command]
pub fn close_in_window(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    index: usize,
) -> CmdResult<()> {
    state.check(&token)?;
    agent::close_in_window(&app, &state, task, index)
}

/// The user dragged a divider: new sizes for the split at `path`.
#[tauri::command]
pub fn resize_split(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    path: Vec<usize>,
    sizes: Vec<f64>,
) -> CmdResult<()> {
    state.check(&token)?;
    crate::agent::edit_screen(&app, &state, task, |w| w.resize(&path, &sizes))
}

/// The user dropped `window` on an edge of `place.beside`.
#[tauri::command]
pub fn move_window(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    window: usize,
    place: crate::screen::Place,
) -> CmdResult<()> {
    state.check(&token)?;
    let what = format!(
        "I moved window {window} {} window {}.",
        place.side.words(),
        place.beside
    );
    crate::agent::rearrange_windows(&app, &state, task, what, |w| w.move_to(window, place))
}

/// The user dropped window `a` on the middle of window `b`.
#[tauri::command]
pub fn swap_windows(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    a: usize,
    b: usize,
) -> CmdResult<()> {
    state.check(&token)?;
    let what = format!("I swapped the places of windows {a} and {b}.");
    crate::agent::rearrange_windows(&app, &state, task, what, |w| w.swap(a, b))
}

/// The user dragged a set-aside task's app (`from`, showing `widget` titled
/// `title`) onto window `to`: it goes there, the tiling stays.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn take_app(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    to: usize,
    from: TaskId,
    widget: String,
    title: Option<String>,
) -> CmdResult<()> {
    state.check(&token)?;
    crate::agent::take_app(
        &app,
        &state,
        task,
        to,
        from,
        widget,
        title.unwrap_or_default(),
    )
}

/// The set-aside arrow on window `index`: its app becomes the screen of `into`,
/// a new task in the rail, and the window stays, empty. `widget` and `title`
/// are window 0's.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn set_aside_app(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    index: usize,
    into: TaskId,
    widget: Option<String>,
    title: Option<String>,
) -> CmdResult<()> {
    state.check(&token)?;
    crate::agent::set_aside_app(
        &app,
        &state,
        task,
        index,
        into,
        widget,
        title.unwrap_or_default(),
    )
}

/// A split button: an empty window next to `place.beside`, taking half of it
/// (as a + does in the Layouts card).
#[tauri::command]
pub fn add_window(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    place: crate::screen::Place,
) -> CmdResult<usize> {
    state.check(&token)?;
    crate::agent::add_window(&app, &state, task, place)
}

/// Give up the room a split button kept.
#[tauri::command]
pub fn cancel_split(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<()> {
    state.check(&token)?;
    crate::agent::edit_screen(&app, &state, task, |w| {
        w.pending = None;
        Ok(())
    })
}

#[tauri::command]
pub fn layout_list(
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Vec<crate::layouts::Summary>> {
    state.check(&token)?;
    let shelf = shelf();
    shelf.add_examples(&crate::prompt::today_utc());
    Ok(shelf.list())
}

/// `/layout save`: keep every window on screen and the grid's sizes under
/// `name`. Returns the name used, or `None` when it is taken and
/// `on_conflict` is `ask` (the page then offers Replace / Keep both).
#[tauri::command]
pub fn layout_save(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    screen: Screen,
    name: String,
    on_conflict: crate::layouts::OnConflict,
) -> CmdResult<Option<String>> {
    state.check(&token)?;
    let windows = crate::agent::screen_windows(&state, task)?;
    if windows.is_empty() {
        return Err("A layout needs at least two windows. Open another one beside the app first, for example with “clock /w”.".into());
    }
    let (title, _, html) = capture_screen(&state, task, screen)?;
    let mut layout = crate::layouts::Layout {
        name,
        saved: crate::prompt::today_utc(),
        title,
        html,
        windows,
    };
    let saved = shelf().save(&mut layout, on_conflict)?;
    if saved.is_some() {
        crate::agent::set_screen_layout(&state, task, saved.clone());
    }
    Ok(saved)
}

/// Save a layout drawn in the Layouts card: `tree` tiled with empty windows.
/// Returns the name used, or `None` when it is taken and `on_conflict` is `ask`.
#[tauri::command]
pub fn layout_save_design(
    state: State<'_, AppState>,
    token: String,
    name: String,
    tree: crate::screen::Node,
    on_conflict: crate::layouts::OnConflict,
) -> CmdResult<Option<String>> {
    state.check(&token)?;
    let mut layout = crate::layouts::designed(name, crate::prompt::today_utc(), tree)?;
    if layout.windows.is_empty() {
        return Err("A layout needs at least two windows.".into());
    }
    shelf().save(&mut layout, on_conflict)
}

/// True when the screen has windows opened with `/w` that no saved layout
/// holds, so opening something else would lose them.
#[tauri::command]
pub fn layout_unsaved_tiles(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<bool> {
    state.check(&token)?;
    crate::agent::has_unsaved_tiles(&state, task)
}

/// Open a saved layout as a fresh conversation, so follow-ups refine its app.
#[tauri::command]
pub async fn layout_open(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    name: String,
) -> CmdResult<Value> {
    state.check(&token)?;
    if state.task(task).is_busy() {
        return Err("Still working on the previous request. Press Esc to stop it.".into());
    }
    let layout = shelf().load(&name)?;
    let prompt = format!("Open my saved layout “{}”", layout.name);
    let note = format!("Opened the layout “{}”.", layout.name);
    let origin = crate::agent::Origin {
        stem: format!("layout_{}", crate::state::new_session_id()),
        source: "opened from one of the user's saved layouts",
        summary: "Opened a saved layout.",
        note: &note,
    };
    open(&app, &state, task, layout, true, &prompt, &origin).await;
    Ok(serde_json::json!({ "prompt": prompt }))
}

/// Use in the Layouts card on a layout drawn there and not saved: `tree`
/// tiled with empty windows, as a fresh conversation.
#[tauri::command]
pub async fn layout_open_design(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    tree: crate::screen::Node,
) -> CmdResult<Value> {
    state.check(&token)?;
    if state.task(task).is_busy() {
        return Err("Still working on the previous request. Press Esc to stop it.".into());
    }
    let layout = crate::layouts::designed(String::new(), crate::prompt::today_utc(), tree)?;
    let prompt = "Open the layout I drew in the Layouts card";
    let note = "Opened the layout you drew.";
    let origin = crate::agent::Origin {
        stem: format!("layout_{}", crate::state::new_session_id()),
        source: "drawn by the user in the Layouts card",
        summary: "Opened a layout of empty windows.",
        note,
    };
    open(&app, &state, task, layout, false, prompt, &origin).await;
    Ok(serde_json::json!({ "prompt": prompt }))
}

/// Show `layout` as a fresh conversation; `saved` when it is on the shelf
/// under its name (so its windows are not counted as unsaved).
async fn open(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    layout: crate::layouts::Layout,
    saved: bool,
    prompt: &str,
    origin: &crate::agent::Origin<'_>,
) {
    fresh(state, task, prompt, |convo| {
        let crate::layouts::Layout {
            name,
            title,
            html,
            windows,
            ..
        } = layout;
        crate::agent::show_screen(
            app, state, task, convo, &title, &html, windows, false, prompt, origin,
        );
        convo.layout = saved.then_some(name);
    })
    .await;
}

/// Delete a saved layout; returns its file so Undo can put it back.
#[tauri::command]
pub fn layout_delete(state: State<'_, AppState>, token: String, name: String) -> CmdResult<String> {
    state.check(&token)?;
    shelf().delete(&name)
}

/// Where a layout file came back in: under its own name, or a new one when
/// that was taken (nothing is ever overwritten).
#[derive(Serialize)]
pub struct LayoutAdded {
    name: String,
    renamed: bool,
}

fn add_layout(text: &str) -> CmdResult<LayoutAdded> {
    let mut layout = crate::layouts::decode(text)?;
    let wanted = layout.name.clone();
    let name = shelf()
        .save(&mut layout, crate::layouts::OnConflict::KeepBoth)?
        .unwrap_or_default();
    Ok(LayoutAdded {
        renamed: name != wanted,
        name,
    })
}

/// Undo of `layout_delete`: save the file it returned.
#[tauri::command]
pub fn layout_restore(
    state: State<'_, AppState>,
    token: String,
    text: String,
) -> CmdResult<LayoutAdded> {
    state.check(&token)?;
    add_layout(&text)
}

/// `/layout export`: write a saved layout to a file the user picks, to share it.
#[tauri::command]
pub async fn layout_export(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    name: String,
) -> CmdResult<Option<String>> {
    state.check(&token)?;
    let layout = shelf().load(&name)?;
    let file_name = format!("{}.{}", layout.name, crate::layouts::EXT);
    let Some(path) = pick_save_path(
        &app,
        "Export layout",
        "Tinker layout",
        &[crate::layouts::EXT],
        file_name,
    )
    .await?
    else {
        return Ok(None);
    };
    std::fs::write(&path, crate::layouts::encode(&layout))
        .map_err(|e| format!("Could not save: {e}"))?;
    Ok(Some(path.display().to_string()))
}

/// `/layout import`: add a layout file someone shared. The file is checked
/// before anything is saved.
#[tauri::command]
pub async fn layout_import(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Option<LayoutAdded>> {
    state.check(&token)?;
    let Some(path) = pick_open_path(
        &app,
        "Import layout",
        "Tinker layout",
        &[crate::layouts::EXT, crate::layouts::OLD_EXT],
    )
    .await?
    else {
        return Ok(None);
    };
    let size = std::fs::metadata(&path)
        .map_err(|e| format!("Could not read the file: {e}"))?
        .len();
    if size > crate::layouts::MAX_BYTES as u64 {
        return Err(format!(
            "The file is larger than {} MB.",
            crate::layouts::MAX_BYTES / (1024 * 1024)
        ));
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|_| "This is not a Tinker layout file.".to_string())?;
    add_layout(&text).map(Some)
}

/// The user's layouts folder, next to the library.
fn shelf() -> crate::layouts::Shelf {
    crate::layouts::Shelf::new(crate::state::data_dir().join("layouts"))
}
