//! The windows on screen: placing and splitting them for the model (`split_ui`,
//! `apps_open`) and for the user (`/w`, resizing, moving, closing).

use super::{emit, Conversation};
use crate::{
    cache::CachedApp,
    screen::{self, screen_note, Place, SplitChange, Window, Windows},
    state::{AppState, TaskId},
    tools,
};
use serde_json::{json, Value};
use tauri::AppHandle;

/// Put `html` in window `index` (1, 2, …) of the screen, next to
/// `place.beside` when given, and tell the host page, which also gets the
/// new tiling.
#[allow(clippy::too_many_arguments)]
pub(super) fn put_window(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    screen: &mut Windows,
    index: usize,
    title: String,
    html: String,
    place: Option<Place>,
    shell: bool,
) -> Result<(), String> {
    let columns = state.config.lock().unwrap().window_columns;
    screen.set(index, Window { title, html, shell }, place, columns)?;
    show_window(app, state, task, screen, index);
    Ok(())
}

/// Send window `index` (1, 2, …) of `screen` to the host page, with the tiling.
pub(super) fn show_window(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    screen: &Windows,
    index: usize,
) {
    let w = &screen.extra[index - 1];
    let mut event = screen.layout_event();
    event["index"] = json!(index);
    event["id"] = json!(state.widgets.insert(task, w.html.clone()));
    event["title"] = json!(w.title);
    emit(app, task, "agent://split", event);
}

/// `split_ui`: open, replace, move, resize or close the extra windows (the
/// rules are the engine's, shared with the iOS app), then tell the page.
pub(super) fn split_ui(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    input: &Value,
    screen: &mut Windows,
) -> Result<String, String> {
    let columns = state.config.lock().unwrap().window_columns;
    let (change, note) = screen::split_ui(screen, input, columns)?;
    match change {
        SplitChange::Opened(index) => show_window(app, state, task, screen, index),
        SplitChange::Closed(index) => {
            let mut event = screen.layout_event();
            event["close"] = json!(index);
            emit(app, task, "agent://split", event);
        }
        SplitChange::ClosedAll => emit(app, task, "agent://split", json!({ "close": "all" })),
        SplitChange::Arranged => emit(app, task, "agent://split", screen.layout_event()),
    }
    Ok(note)
}

/// The assistant's `apps_open`: show a library app in window 0 (the app
/// itself) or in an extra window.
pub(super) fn open_app(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    input: &Value,
    screen: &mut Windows,
    current_app: &mut Option<(i64, String)>,
) -> Result<String, String> {
    if !crate::connectors::get("apps").is_some_and(|c| crate::connectors::is_ready(state, c)) {
        return Err("The App library connector is not set up. Ask the user to type /connectors to configure it.".into());
    }
    let id = input["id"]
        .as_i64()
        .ok_or("Missing integer argument `id`.")?;
    let window = tools::window_arg(input, 0)?;
    let hit = state
        .cache
        .get(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("There is no app #{id} in the library."))?;
    let _ = state.cache.touch(hit.id);
    if window == 0 {
        // Like a render, but the app already is in the library: nothing is
        // saved, and the other windows stay as they are.
        let widget = state.widgets.insert(task, hit.html.clone());
        emit(
            app,
            task,
            "agent://render",
            json!({ "id": widget, "title": hit.title }),
        );
        *current_app = Some((hit.id, hit.title.clone()));
        return Ok(format!("\"{}\" is now in window 0.", hit.title));
    }
    let title = hit.title.clone();
    put_window(
        app, state, task, screen, window, hit.title, hit.html, None, false,
    )?;
    Ok(format!(
        "\"{title}\" is now in window {window}. {}",
        screen_note(screen)
    ))
}

/// Save the extra windows on screen with the app (see `Cache::set_windows`).
pub(super) fn save_windows(state: &AppState, convo: &Conversation) {
    let Some((id, _)) = convo.app else {
        return;
    };
    if let Err(e) = state.cache.set_windows(id, &convo.windows.persisted()) {
        eprintln!("TenKts: could not save the windows: {e}");
    }
}

/// Show a saved app in window `index` (1, 2, …), replacing what is there,
/// or in a new window when `index` is the next number; the other windows
/// stay as they are. For `/w` and `/ws`, and for an app opened while an
/// extra window is selected.
///
/// With `/w` the window belongs to the app on screen: it is saved with it, the
/// prompt is linked to the opened app, and the history gets a matching
/// `split_ui` call so the model knows the window is there. With `/ws`
/// (`shell`) it is only the shell opening a window: no prompt, no history, no
/// saved window; only the opened app's own "last used" is updated.
#[allow(clippy::too_many_arguments)]
pub(crate) fn open_in_window(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    convo: &mut Conversation,
    hit: CachedApp,
    index: usize,
    prompt: &str,
    shell: bool,
) -> Result<(), String> {
    let _ = state.cache.touch(hit.id);
    convo.layout = None; // a new window no saved layout holds
    if !shell {
        if let Some(p) = convo.last_prompt_id {
            let _ = state.cache.link_prompt(p, hit.id, true);
        }
    }
    let title = hit.title.clone();
    put_window(
        app,
        state,
        task,
        &mut convo.windows,
        index,
        hit.title,
        hit.html.clone(),
        None,
        shell,
    )?;
    if !shell {
        save_windows(state, convo);
        let note = screen_note(&convo.windows);
        tinker_core::agent::record_opened_window(
            &mut convo.messages,
            prompt,
            &format!("library_window_{}", hit.id),
            index,
            &title,
            &hit.html,
            &note,
        );
    }
    emit(
        app,
        task,
        "agent://done",
        json!({ "text": format!("Opened “{title}” in window {index}."), "rendered": true }),
    );
    Ok(())
}

/// The user dragged a window by its grip: `change` reorganizes the tiling and
/// every window keeps its app and its number. `what` tells the model, with the
/// next request.
pub fn rearrange_windows(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    what: String,
    change: impl FnOnce(&mut Windows) -> Result<(), String>,
) -> Result<(), String> {
    edit_screen(app, state, task, change)?;
    let task_state = state.task(task);
    let mut convo = task_state
        .conversation
        .try_lock()
        .map_err(|_| BUSY_SCREEN.to_string())?;
    convo.layout = None;
    if !convo.messages.is_empty() {
        let note = format!("({what} {})", screen_note(&convo.windows));
        tinker_core::agent::push_user_text(&mut convo.messages, note);
    }
    Ok(())
}

/// The extra windows of a screen whose window 0 gets another app: they stay on
/// screen, but no longer belong to an app, so they are never saved with one.
pub(crate) fn screen_only(mut windows: Windows) -> Windows {
    windows.pending = None;
    for w in &mut windows.extra {
        w.shell = true;
    }
    windows
}

/// A split button: add an empty window next to `place.beside`, taking half of
/// it, as a + does in the Layouts card. Returns its number. Nothing is asked
/// of the model; it hears of the window with the next request.
pub fn add_window(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    place: Place,
) -> Result<usize, String> {
    let task_state = state.task(task);
    let mut convo = task_state
        .conversation
        .try_lock()
        .map_err(|_| BUSY_SCREEN.to_string())?;
    let index = convo.windows.count();
    if place.beside >= index {
        return Err("That window is no longer on screen.".into());
    }
    let w = crate::layouts::empty_window(index);
    put_window(
        app,
        state,
        task,
        &mut convo.windows,
        index,
        w.title,
        w.html,
        Some(place),
        true,
    )?;
    convo.layout = None;
    if !convo.messages.is_empty() {
        let note = format!(
            "(I added an empty window {index} {} window {}. {})",
            place.side.words(),
            place.beside,
            screen_note(&convo.windows)
        );
        tinker_core::agent::push_user_text(&mut convo.messages, note);
    }
    Ok(index)
}

/// The user dragged a set-aside task's app (the widget `widget`, titled
/// `title`, of task `from`) onto window `to` of task `task`: it takes the
/// place of whatever that window showed, and the tiling stays. The page then
/// closes the set-aside task.
#[allow(clippy::too_many_arguments)]
pub fn take_app(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    to: usize,
    from: TaskId,
    widget: String,
    title: String,
) -> Result<(), String> {
    let html = state
        .widgets
        .get(&widget)
        .ok_or("That app is no longer available.")?;
    // The library app the set-aside task was showing, if any.
    let library = state
        .task(from)
        .conversation
        .try_lock()
        .map_err(|_| "That task is still working; try again when it is done.".to_string())?
        .app
        .clone();
    let task_state = state.task(task);
    let mut convo = task_state
        .conversation
        .try_lock()
        .map_err(|_| BUSY_SCREEN.to_string())?;
    if to >= convo.windows.count() {
        return Err("That window is no longer on screen.".into());
    }
    let moved = Window {
        title: title.clone(),
        html: html.clone(),
        shell: false,
    };
    place_page(app, state, task, &mut convo, to, moved);
    convo.layout = None;
    if to == 0 {
        convo.app = library;
    } else {
        save_windows(state, &convo);
    }
    if convo.messages.is_empty() && to == 0 {
        // A screen with nothing on it yet: the history starts with this app, so
        // follow-ups refine it.
        let prompt = format!("Open “{title}”");
        tinker_core::agent::seed_screen(
            &mut convo.messages,
            &prompt,
            &format!("taken_{}", crate::state::new_session_id()),
            "moved here from a task the user had set aside",
            "Showed the app.",
            (&title, &html),
            &[],
        );
        convo.prompts.push(prompt);
    } else if !convo.messages.is_empty() {
        tinker_core::agent::push_user_text(
            &mut convo.messages,
            format!(
                "(I put “{title}”, from a task I had set aside, in window {to}, in place of what was there, which is gone. The windows are tiled as before.)"
            ),
        );
    }
    Ok(())
}

/// The set-aside arrow on window `index` of a screen with several windows (0
/// is the app's window, whose page is the widget `widget` titled `title`): its
/// app becomes the screen of `into`, a new task the page has put in the rail,
/// and the window stays, empty. The tiling stays too.
#[allow(clippy::too_many_arguments)]
pub fn set_aside_app(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    index: usize,
    into: TaskId,
    widget: Option<String>,
    title: String,
) -> Result<(), String> {
    let task_state = state.task(task);
    let mut convo = task_state
        .conversation
        .try_lock()
        .map_err(|_| BUSY_SCREEN.to_string())?;
    if index >= convo.windows.count() {
        return Err("That window is no longer on screen.".into());
    }
    let moved = if index == 0 {
        let html = widget
            .and_then(|id| state.widgets.get(&id))
            .ok_or("That app is no longer available.")?;
        Window {
            title,
            html,
            shell: false,
        }
    } else {
        convo.windows.extra[index - 1].clone()
    };
    if crate::layouts::is_empty_window(&moved) {
        return Err("This window is empty: there is no app to set aside.".into());
    }
    let Window { title, html, .. } = moved;
    // The library app it is, if any, so the rail brings it back after a restart.
    let library = if index == 0 {
        convo.app.clone()
    } else {
        state
            .cache
            .find_by_html(&html)
            .ok()
            .flatten()
            .map(|id| (id, title.clone()))
    };
    let into_state = state.task(into);
    let mut aside = into_state
        .conversation
        .try_lock()
        .map_err(|_| BUSY_SCREEN.to_string())?;
    // The history of the new task starts with this app, so follow-ups refine it.
    let prompt = format!("Open “{title}”");
    tinker_core::agent::seed_screen(
        &mut aside.messages,
        &prompt,
        &format!("taken_{}", crate::state::new_session_id()),
        "set aside from a window of another screen",
        "Showed the app.",
        (&title, &html),
        &[],
    );
    aside.prompts.push(prompt);
    aside.app = library;
    place_page(
        app,
        state,
        into,
        &mut aside,
        0,
        Window {
            title: title.clone(),
            html,
            shell: false,
        },
    );
    place_page(
        app,
        state,
        task,
        &mut convo,
        index,
        crate::layouts::empty_window(index),
    );
    if index == 0 {
        // Window 0 no longer shows the library app the conversation was about.
        convo.app = None;
    } else {
        save_windows(state, &convo);
    }
    convo.layout = None;
    if !convo.messages.is_empty() {
        tinker_core::agent::push_user_text(
            &mut convo.messages,
            format!(
                "(I set “{title}” aside from window {index}; the window is empty now, where it was. The windows are tiled as before.)"
            ),
        );
    }
    Ok(())
}

/// Show `w` in window `index` of the screen, in place of what it showed (a
/// drag, not a turn: the page shows no busy look for window 0).
fn place_page(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    convo: &mut Conversation,
    index: usize,
    w: Window,
) {
    if index == 0 {
        let id = state.widgets.insert(task, w.html);
        let event = json!({ "id": id, "title": w.title, "cached": true, "moved": true });
        emit(app, task, "agent://render", event);
    } else {
        convo.windows.extra[index - 1] = w;
        show_window(app, state, task, &convo.windows, index);
    }
}

/// Close window `index` (1, 2, …) of the screen: `/close-window`, and the ✕
/// on an empty window. The page applies the `agent://split` event; the saved
/// windows follow the change.
pub fn close_window(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    index: usize,
) -> Result<(), String> {
    let task_state = state.task(task);
    let mut convo = task_state
        .conversation
        .try_lock()
        .map_err(|_| BUSY_SCREEN.to_string())?;
    convo.windows.close(index)?;
    let mut event = convo.windows.layout_event();
    event["close"] = json!(index);
    emit(app, task, "agent://split", event);
    save_windows(state, &convo);
    Ok(())
}

/// The ✕ on extra window `index`: close the app in it and leave the window,
/// empty, where it is; on an empty window, close the window.
pub fn close_in_window(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    index: usize,
) -> Result<(), String> {
    let task_state = state.task(task);
    let mut convo = task_state
        .conversation
        .try_lock()
        .map_err(|_| BUSY_SCREEN.to_string())?;
    let w = convo
        .windows
        .extra
        .get(index.wrapping_sub(1))
        .ok_or("That window is no longer on screen.")?;
    if crate::layouts::is_empty_window(w) {
        drop(convo);
        return close_window(app, state, task, index);
    }
    let what = w.title.clone();
    place_page(
        app,
        state,
        task,
        &mut convo,
        index,
        crate::layouts::empty_window(index),
    );
    convo.layout = None;
    save_windows(state, &convo);
    if !convo.messages.is_empty() {
        tinker_core::agent::push_user_text(
            &mut convo.messages,
            format!(
                "(I closed “{what}” in window {index}; the window is empty now, where it was.)"
            ),
        );
    }
    Ok(())
}

const BUSY_SCREEN: &str = "Still working on this screen; try again in a moment.";

/// A change to the windows from the host page (a divider dragged, a window
/// dropped on another, a split button): apply `change` to a copy, all or
/// nothing, then tell the page and save the windows with the app.
pub fn edit_screen(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    change: impl FnOnce(&mut Windows) -> Result<(), String>,
) -> Result<(), String> {
    let task_state = state.task(task);
    let mut convo = task_state
        .conversation
        .try_lock()
        .map_err(|_| BUSY_SCREEN.to_string())?;
    let mut next = convo.windows.clone();
    change(&mut next)?;
    convo.windows = next;
    emit(app, task, "agent://split", convo.windows.layout_event());
    save_windows(state, &convo);
    Ok(())
}

/// The windows on screen now, `/w` ones included (for saving a layout).
pub fn screen_windows(state: &AppState, task: TaskId) -> Result<Windows, String> {
    let task_state = state.task(task);
    let convo = task_state
        .conversation
        .try_lock()
        .map_err(|_| BUSY_SCREEN.to_string())?;
    Ok(convo.windows.clone())
}

/// Remember that the windows on screen are now held by the layout `name`.
pub fn set_screen_layout(state: &AppState, task: TaskId, name: Option<String>) {
    if let Ok(mut convo) = state.task(task).conversation.try_lock() {
        convo.layout = name;
    }
}

/// True when windows opened with `/w` are on screen and no saved layout holds them.
pub fn has_unsaved_tiles(state: &AppState, task: TaskId) -> Result<bool, String> {
    let task_state = state.task(task);
    let convo = task_state
        .conversation
        .try_lock()
        .map_err(|_| BUSY_SCREEN.to_string())?;
    Ok(convo.layout.is_none() && convo.windows.extra.iter().any(|w| w.shell))
}
