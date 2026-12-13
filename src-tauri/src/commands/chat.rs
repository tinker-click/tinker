//! File > Ask a question: questions to the model, about the app on screen or anything else, answered in text
//! under the Chat system prompt (`tinker_core::prompts::CHAT_ID`, editable like the others).
//! The chat is kept in the library (the `chat` meta entry), so it outlasts quitting and follows the person to
//! every device that uses the same server; the cross beside a question deletes it, New chat empties it all.

use super::app_files::{capture_screen, Screen};
use super::design_systems::{meta_get, meta_set};
use super::CmdResult;
use crate::state::{AppState, TaskId};
use tauri::State;
use tinker_core::llm::Role;

/// How much of the app's HTML goes with a question.
const MAX_APP_HTML: usize = 60_000;

/// Meta entry holding the chat: a JSON array of turns, oldest first.
const KEY: &str = "chat";

/// How many turns are kept; older ones are dropped.
const MAX_TURNS: usize = 100;

/// A question of the chat and its answer.
#[derive(serde::Deserialize, serde::Serialize, Clone)]
pub struct ChatTurn {
    question: String,
    answer: String,
}

fn load(state: &AppState) -> Result<Vec<ChatTurn>, String> {
    Ok(meta_get(state, KEY)?
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default())
}

fn store(state: &AppState, turns: &[ChatTurn]) -> Result<(), String> {
    let json = serde_json::to_string(turns).map_err(|e| e.to_string())?;
    meta_set(state, KEY, &json)
}

/// The saved chat, oldest first.
#[tauri::command]
pub fn chat_load(state: State<'_, AppState>, token: String) -> CmdResult<Vec<ChatTurn>> {
    state.check(&token)?;
    load(&state)
}

/// New chat: forget the saved one.
#[tauri::command]
pub fn chat_clear(state: State<'_, AppState>, token: String) -> CmdResult<()> {
    state.check(&token)?;
    store(&state, &[])
}

/// The cross beside a question: forget it and its answer. Found by its words, not its place: the
/// questions that failed are on screen but not saved, and another device may have changed the chat.
#[tauri::command]
pub fn chat_delete(
    state: State<'_, AppState>,
    token: String,
    question: String,
    answer: String,
) -> CmdResult<()> {
    state.check(&token)?;
    let mut saved = load(&state)?;
    if let Some(i) = saved
        .iter()
        .rposition(|t| t.question == question && t.answer == answer)
    {
        saved.remove(i);
        store(&state, &saved)?;
    }
    Ok(())
}

/// Answer a question, with the saved chat before it, and save both.
#[tauri::command]
pub async fn chat_ask(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    screen: Option<Screen>,
    question: String,
    language: Option<String>,
) -> CmdResult<String> {
    state.check(&token)?;
    if !state.chat_on() {
        return Err("Ask a question is turned off on this server.".into());
    }
    let client = state.client(true, Some(&state.task(task)))?;
    let id = tinker_core::prompts::CHAT_ID;
    let base = crate::prompt::library()
        .text(id)
        .or_else(|| tinker_core::blocks::builtin(id).map(str::to_string))
        .unwrap_or_default();
    let system = tinker_core::prompt::ask_system(Some(&base), &language.unwrap_or_default());

    // The app goes with the latest question only, as it is on screen now.
    let app = match screen.map(|s| capture_screen(&state, task, s)) {
        Some(Ok((title, prompt, html))) => format!(
            "The app on screen is \"{title}\", made from the request \"{prompt}\". Its HTML:\n\n```html\n{}\n```\n\n",
            tinker_core::tools::truncate(&html, MAX_APP_HTML)
        ),
        _ => "No app is on screen.\n\n".to_string(),
    };
    // With privacy on and a model elsewhere, the chat goes scrubbed (the same
    // text the same way each time) and what is new is logged; the chat is
    // kept, and shown, with the real values.
    let guard = crate::privacy::guards(&state, &client);
    let sent = |text: &str| -> Result<String, String> {
        if guard {
            crate::privacy::scrub(&state, text)
        } else {
            Ok(text.to_string())
        }
    };
    let mut saved = load(&state)?;
    let mut turns: Vec<(Role, String)> = Vec::new();
    for t in &saved {
        turns.push((Role::User, sent(&t.question)?));
        turns.push((Role::Assistant, sent(&t.answer)?));
    }
    let latest = sent(&format!("{app}Question: {question}"))?;
    if guard {
        crate::privacy::record(&state, task, "chat", "", &client, &latest);
    }
    turns.push((Role::User, latest));
    let answer = client
        .converse(&system, &turns)
        .await
        .map_err(|e| e.to_string())?;
    let answer = crate::privacy::reverse(&state, &answer);

    saved.push(ChatTurn {
        question,
        answer: answer.clone(),
    });
    let drop = saved.len().saturating_sub(MAX_TURNS);
    saved.drain(..drop);
    store(&state, &saved)?;
    Ok(answer)
}
