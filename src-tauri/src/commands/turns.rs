//! Conversation turns: sending a message, stopping it, tasks, and the answers the page sends back
//! (approvals, library choices, widget calls).

use super::CmdResult;
use crate::{
    agent,
    approval::Decision,
    state::{AppState, TaskId},
};
use serde_json::Value;
use tauri::{AppHandle, Manager, State};

/// Instructions that accompany the statistics JSON for `/stats`.

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn send_message(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    text: String,
    widget_errors: Vec<String>,
    skip_cache: Option<bool>,
    in_window: Option<bool>,
    shell: Option<bool>,
    stats: Option<bool>,
    scholar: Option<bool>,
    office: Option<bool>,
    theme: Option<String>,
    language: Option<String>,
    place: Option<crate::screen::Place>,
    window: Option<usize>,
    documents: Option<Vec<tinker_core::agent::Document>>,
    images: Option<Vec<tinker_core::agent::Image>>,
    sheets: Option<Vec<i64>>,
    like_apps: Option<Vec<String>>,
) -> CmdResult<()> {
    state.check(&token)?;
    let task = state.task(task);
    if task.is_busy() {
        return Err("Still working on the previous request. Press Esc to stop it.".into());
    }
    let stats = stats.unwrap_or(false);
    let context = if stats {
        let data = state.cache.stats().map_err(|e| e.to_string())?;
        format!("{}{data:#}", tinker_core::prompt::STATS_BRIEF)
    } else {
        tinker_core::agent::error_context(&widget_errors)
    };
    // Attached documents go to the model only: the prompt alone is logged and matched.
    let documents = documents.unwrap_or_default();
    let context = context + &tinker_core::agent::documents_context(&documents);
    let images = images.unwrap_or_default();
    tinker_core::agent::check_images(&images)?;
    // Attached CSV and Excel files (stored file ids) go to the model as one database, made when the turn starts.
    let sheets = sheets.unwrap_or_default();
    // `/like-app <name>`: the apps are found when the turn starts (it may ask which one).
    let like_apps: Vec<String> = like_apps
        .unwrap_or_default()
        .into_iter()
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .take(5)
        .collect();
    let turn = agent::Turn {
        typed: text.clone(),
        prompt: text,
        context,
        // A request about attached documents or pictures, a `/scholar` one
        // (which must cite its sources), an `/open-ui` one (which must be
        // built with the OpenUI prompt) or a `/like-app` one (a new app like a
        // saved one, not that one) is never answered by a saved app.
        skip_cache: stats
            || !documents.is_empty()
            || !like_apps.is_empty()
            || !images.is_empty()
            || !sheets.is_empty()
            || scholar.unwrap_or(false)
            || office.unwrap_or(false)
            || skip_cache.unwrap_or(false),
        in_window: in_window.unwrap_or(false),
        shell: shell.unwrap_or(false),
        stats,
        scholar: !stats && scholar.unwrap_or(false),
        office: !stats && office.unwrap_or(false),
        theme: theme.unwrap_or_default().chars().take(4000).collect(),
        language: language.unwrap_or_default(),
        place,
        window: window.unwrap_or(0),
        images,
        like_apps,
    };
    let (turn_app, turn_task) = (app.clone(), task.clone());
    let handle = tauri::async_runtime::spawn(async move {
        let mut turn = turn;
        if !sheets.is_empty() {
            let state = turn_app.state::<AppState>();
            turn.context += &crate::tabular::attach_database(&state, &sheets).await;
        }
        agent::run_turn(turn_app, turn_task, turn).await
    });
    *task.turn.lock().unwrap() = Some(handle);
    Ok(())
}

fn stop_turn(app: &AppHandle, state: &AppState, task: TaskId) {
    if let Some(h) = state.task(task).turn.lock().unwrap().take() {
        h.abort();
    }
    state.approvals.cancel_task(app, task);
    state.choices.cancel_task(task);
    state.tool_reviews.cancel_task(task);
    state.part_reviews.cancel_task(task);
}

#[tauri::command]
pub fn cancel(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<()> {
    state.check(&token)?;
    stop_turn(&app, &state, task);
    agent::emit(&app, task, "agent://cancelled", serde_json::json!({}));
    Ok(())
}

/// `/clear`: the task starts over with an empty conversation.
#[tauri::command]
pub async fn new_conversation(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<()> {
    // Signed out too: an app opened from the gallery during the tour is cleared like any other.
    state.check_anyone(&token)?;
    stop_turn(&app, &state, task);
    let t = state.task(task);
    *t.conversation.lock().await = Default::default();
    *t.session.lock().unwrap() = crate::state::new_session_id();
    state.widgets.clear_task(task);
    state.approvals.forget_task(task);
    app.state::<crate::midi::Midi>()
        .release_prefix(&format!("t{task}:"));
    Ok(())
}

/// The user closed a task: stop it and forget everything about it.
#[tauri::command]
pub fn close_task(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<()> {
    state.check(&token)?;
    stop_turn(&app, &state, task);
    state.remove_task(task);
    state.widgets.clear_task(task);
    state.approvals.forget_task(task);
    Ok(())
}

#[tauri::command]
pub fn resolve_approval(
    state: State<'_, AppState>,
    token: String,
    id: String,
    decision: Decision,
) -> CmdResult<()> {
    state.check(&token)?;
    state.approvals.resolve(&id, decision);
    Ok(())
}

#[tauri::command]
pub fn resolve_choice(
    state: State<'_, AppState>,
    token: String,
    id: String,
    app_id: Option<i64>,
) -> CmdResult<()> {
    state.check(&token)?;
    state.choices.resolve(&id, app_id);
    Ok(())
}

/// The tools card shown after a request (`/model-tools` review): the tools to offer.
#[tauri::command]
pub fn resolve_tool_review(
    state: State<'_, AppState>,
    token: String,
    id: String,
    on: Vec<String>,
) -> CmdResult<()> {
    state.check(&token)?;
    state.tool_reviews.resolve(&id, on);
    Ok(())
}

/// The parts card shown after a request (`/prompt-select-system` review): the
/// indexes of the parts to send.
#[tauri::command]
pub fn resolve_part_review(
    state: State<'_, AppState>,
    token: String,
    id: String,
    on: Vec<usize>,
) -> CmdResult<()> {
    state.check(&token)?;
    state.part_reviews.resolve(&id, on);
    Ok(())
}

#[tauri::command]
pub async fn widget_call(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    method: String,
    args: Value,
) -> CmdResult<Value> {
    state.check(&token)?;
    agent::widget_op(&app, &state, task, &method, &args).await
}

#[tauri::command]
pub async fn widget_ask(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    prompt: String,
    system: Option<String>,
    language: Option<String>,
) -> CmdResult<String> {
    state.check(&token)?;
    let client = state.client(true, Some(&state.task(task)))?;
    // An app has the real data: with privacy on, what it asks is scrubbed
    // (and logged) and the answer it gets has the real values back.
    let guard = crate::privacy::guards(&state, &client);
    let (system, prompt) = if guard {
        let system = system
            .map(|s| crate::privacy::scrub(&state, &s))
            .transpose()?;
        let prompt = crate::privacy::scrub(&state, &prompt)?;
        let logged = match &system {
            Some(s) => format!("{s}\n\n{prompt}"),
            None => prompt.clone(),
        };
        crate::privacy::record(&state, task, "app", "tinker.ask", &client, &logged);
        (system, prompt)
    } else {
        (system, prompt)
    };
    // The app's own questions to the model are answered in the user's language too.
    let system = tinker_core::prompt::ask_system(system.as_deref(), &language.unwrap_or_default());
    let answer = client
        .complete(&system, &prompt)
        .await
        .map_err(|e| e.to_string())?;
    Ok(if guard {
        crate::privacy::reverse(&state, &answer)
    } else {
        answer
    })
}

/// A widget frame's MIDI call (`client` is the frame, named by the host page).
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn midi_call(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    client: String,
    method: String,
    args: Value,
) -> CmdResult<Value> {
    state.check(&token)?;
    if !client.starts_with(&format!("t{task}:")) {
        return Err("Unknown widget frame.".into());
    }
    agent::midi_op(&app, &state, task, &client, "main", &method, &args).await
}

/// The frame went away: close its MIDI ports.
#[tauri::command]
pub fn midi_release(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    client: String,
) -> CmdResult<()> {
    state.check(&token)?;
    app.state::<crate::midi::Midi>().release(&client);
    Ok(())
}
