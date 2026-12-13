//! The prompt coach (see `tinker_core::coach`): the questions the composer
//! offers for a short first request, and the request with the picked choices.
//! Async, so they run off the main thread: the composer asks while the person types.

use super::CmdResult;
use crate::state::AppState;
use std::time::Duration;
use tauri::State;
use tinker_core::coach::{self, Suggestion};

/// How long the prompt clarifier may take before the coach's own rules answer:
/// while typing (the ✎ row), unless the caller waits longer (`wait_ms`, the
/// send gate). At most `MOST_WAIT`.
const WAIT: Duration = Duration::from_millis(600);
const MOST_WAIT: Duration = Duration::from_millis(1500);

/// The questions for `request` in the interface language `lang`, or none. The
/// prompt clarifier decides when it is turned on in `/settings`
/// (`Config::coach_clarifier`), there is one and it answers in time
/// (`tinker_core::clarify`); otherwise the coach's own rules.
#[tauri::command]
pub async fn coach_match(
    state: State<'_, AppState>,
    token: String,
    request: String,
    lang: String,
    wait_ms: Option<u64>,
) -> CmdResult<Option<Suggestion>> {
    state.check(&token)?;
    let wait = wait_ms.map_or(WAIT, Duration::from_millis).min(MOST_WAIT);
    let asks = state.config.lock().unwrap().coach_clarifier;
    let clarifier = state.clarifier_in_use().filter(|_| asks);
    Ok(match clarifier {
        // With privacy on and the clarifier elsewhere, it gets the request
        // scrubbed, as the turn will send it (and its answer is reused then).
        Some(c) if crate::privacy::guards_endpoint(&state, c.endpoint()) => {
            match crate::privacy::scrub(&state, &request) {
                Ok(sent) => c.suggest(&state.http, &sent, &lang, wait).await,
                Err(_) => coach::suggest(&request, &lang),
            }
        }
        Some(c) => c.suggest(&state.http, &request, &lang, wait).await,
        None => {
            let s = coach::suggest(&request, &lang);
            let why = if asks {
                "no prompt clarifier"
            } else {
                "the prompt clarifier is off in settings"
            };
            tinker_core::clarify::trace_coach(&request, "coach", why, &s);
            s
        }
    })
}

/// `request` with the sentences the picked choices (question id, option id) add.
#[tauri::command]
pub async fn coach_compose(
    state: State<'_, AppState>,
    token: String,
    request: String,
    suggestion: Suggestion,
    picked: Vec<(String, String)>,
) -> CmdResult<String> {
    state.check(&token)?;
    let picked: Vec<(&str, &str)> = picked
        .iter()
        .map(|(q, o)| (q.as_str(), o.as_str()))
        .collect();
    Ok(coach::compose(&request, &suggestion, &picked))
}
