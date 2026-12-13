//! The agent loop: stream a model turn, run its tool calls (with approval),
//! feed results back, and repeat until the model ends its turn.
//!
//! - `turn`: the loop itself and running tool calls.
//! - `windows`: the windows on screen.
//! - `library`: finding, remembering and reopening saved apps.
//! - `like`: the saved apps a `/like-app` request names.
//! - `widget`: calls from running widgets.

mod library;
mod like;
mod turn;
mod widget;
mod windows;

pub(crate) use library::{open_from_library, show_screen, Origin};
pub(crate) use turn::run_turn;
pub(crate) use widget::{midi_op, widget_op};
pub(crate) use windows::{
    add_window, close_in_window, close_window, edit_screen, has_unsaved_tiles, open_in_window,
    rearrange_windows, screen_only, screen_windows, set_aside_app, set_screen_layout, take_app,
};

use crate::{
    llm::Message,
    screen::{Place, Windows},
    state::{AppState, TaskId},
};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Default)]
pub struct Conversation {
    pub messages: Vec<Message>,
    /// The user's requests in this conversation, in order.
    pub prompts: Vec<String>,
    /// Library row (id, title) of the app currently on screen.
    pub app: Option<(i64, String)>,
    /// The public app (owner, id) on screen when it was opened signed out, so not
    /// copied into the library: it can still be rated (which asks to sign in).
    pub shared_from: Option<(String, i64)>,
    /// Library row of the latest logged prompt.
    pub last_prompt_id: Option<i64>,
    /// Library row of the conversation's first logged prompt: later ones are its follow-ups.
    pub root_prompt_id: Option<i64>,
    /// The extra windows on screen beside the app (`split_ui`), saved with it.
    pub windows: Windows,
    /// The interface language of the latest turn; a new app is saved with it.
    pub language: String,
    /// The saved layout that holds the windows on screen (opened from it, or
    /// saved to it). A window opened with `/w` afterwards clears it.
    pub layout: Option<String>,
    /// A `/scholar` request started or refined the app on screen: its
    /// refinements keep the Scholar prompt and citing their sources.
    pub scholar: bool,
    /// An `/open-ui` request started or refined the app on screen: its
    /// refinements keep the OpenUI prompt.
    pub office: bool,
    /// Whether the prompt clarifier (Jev) still picks this conversation's
    /// system prompt: for its first request, and again while it says Chat.
    pub routing: tinker_core::clarify::Routing,
    /// The saved apps named with `/like-app` in this conversation, whose pages
    /// `read_reference_app` may read.
    pub references: Vec<i64>,
    /// The tools offered to the model in this conversation so far (granted
    /// ones included). They stay offered whatever the prompt clarifier says of
    /// a later request, so the set only grows: the tools come first in what a
    /// provider caches, and a set that changed from one request to the next
    /// sent the tools, the system prompt and the whole history again uncached.
    pub offered: Vec<String>,
}

/// One user message to process.
pub struct Turn {
    /// The request as models get it: what the user typed, scrubbed when
    /// privacy guards what is sent (`privacy::scrub`).
    pub prompt: String,
    /// What the user typed, as it is: this is what gets logged and matched
    /// against saved apps on this computer. Set when the turn starts.
    pub typed: String,
    /// Extra context for the model (e.g. widget errors), not stored in the library.
    pub context: String,
    /// Skip the library lookup (used by /rebuild).
    pub skip_cache: bool,
    /// `/w`: a saved app that matches opens in the next free window beside
    /// what is on screen instead of replacing it.
    pub in_window: bool,
    /// `/ws`: like `/w`, but the shell alone opens the window: the prompt is
    /// not recorded, the app on screen and its history are untouched, and the
    /// window is not saved with the app.
    pub shell: bool,
    /// The `/stats` report: not logged, not saved to the library, not counted.
    pub stats: bool,
    /// `/scholar`: answer with the Scholar prompt, citing sources (`set_citations`).
    pub scholar: bool,
    /// `/open-ui`: answer with the OpenUI prompt (`render_openui`).
    pub office: bool,
    /// The look of the host window (colours, fonts, corners), described for the model.
    pub theme: String,
    /// The interface language code (`en`, `de`) in force when the message was sent.
    pub language: String,
    /// `/w below 1` and the like: where the next window goes.
    pub place: Option<Place>,
    /// The window selected on the page (0 is the app): an app opened or
    /// created goes there, or with `/w` to the window after it.
    pub window: usize,
    /// Pictures from the chips above the message box, sent with the prompt.
    pub images: Vec<tinker_core::agent::Image>,
    /// `/like-app <name>`: saved apps the new one takes after, as typed.
    pub like_apps: Vec<String>,
}

impl Conversation {
    /// Make the history valid after an interrupted turn: every tool call needs a result.
    pub fn repair(&mut self) {
        tinker_core::agent::repair(&mut self.messages);
    }
}

/// Emit a task event: the payload object gets a `task` field so the host page
/// can route it to the right view.
pub(crate) fn emit(app: &AppHandle, task: TaskId, event: &str, mut payload: Value) {
    // What the screen shows has the real values, not privacy placeholders.
    if let Some(state) = app.try_state::<AppState>() {
        crate::privacy::reverse_event(&state, &mut payload);
    }
    payload["task"] = json!(task);
    let _ = app.emit(event, payload);
}

pub(super) fn activity(app: &AppHandle, task: TaskId, label: &str) {
    emit(app, task, "agent://activity", json!({ "label": label }));
}
