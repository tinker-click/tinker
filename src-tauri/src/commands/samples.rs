//! The sample apps of the first-run tour: made earlier and shipped with the
//! app, so a newcomer sees one appear before any model is connected.

use super::app_files::{fresh, show_fresh, Opened};
use super::CmdResult;
use crate::state::{AppState, TaskId};
use tauri::{AppHandle, State};

/// `(id, title, html)` for every sample, in the order the tour offers them.
const SAMPLES: &[(&str, &str, &str)] = &[
    (
        "fireworks",
        "Fireworks",
        include_str!("../../samples/fireworks.html"),
    ),
    (
        "cat-catch",
        "Cat Catch",
        include_str!("../../samples/cat-catch.html"),
    ),
    (
        "loan",
        "Loan Calculator",
        include_str!("../../samples/loan.html"),
    ),
    (
        "split",
        "Dinner Bill Splitter",
        include_str!("../../samples/split.html"),
    ),
];

/// Show a sample as a fresh conversation, as if `prompt` had been typed, so
/// follow-ups refine it once a model is connected. It joins the library (once),
/// except signed out, when it is only shown.
#[tauri::command]
pub async fn open_sample(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    sample: String,
    prompt: String,
) -> CmdResult<Opened> {
    state.check_anyone(&token)?;
    if state.task(task).is_busy() {
        return Err("Still working on the previous request. Press Esc to stop it.".into());
    }
    let &(_, title, html) = SAMPLES
        .iter()
        .find(|(id, _, _)| *id == sample)
        .ok_or("Unknown sample.")?;
    let prompt = if prompt.trim().is_empty() {
        title
    } else {
        prompt.trim()
    };
    let opened = Opened {
        title: title.to_string(),
        prompt: prompt.to_string(),
        path: String::new(),
    };
    if !state.is_signed_in() {
        // Signed out (the first-run tour): the library is on the server and cannot
        // take a copy, so the sample is only shown.
        fresh(&state, task, prompt, |convo| {
            let origin = crate::agent::Origin {
                stem: format!("sample_{}", crate::state::new_session_id()),
                source: "shown as a sample made earlier",
                summary: "Showed a sample.",
                note: "",
            };
            crate::agent::show_screen(
                &app,
                &state,
                task,
                convo,
                title,
                html,
                Default::default(),
                false,
                prompt,
                &origin,
            );
        })
        .await;
        return Ok(opened);
    }
    let id = match state.cache.find_by_html(html).map_err(|e| e.to_string())? {
        Some(id) => id,
        None => {
            state.may_create_apps()?;
            state
                .cache
                .insert_app(prompt, title, html, "sample", "", "")
                .map_err(|e| e.to_string())?
        }
    };
    show_fresh(
        &app,
        &state,
        task,
        crate::cache::CachedApp {
            id,
            title: title.to_string(),
            html: html.to_string(),
            windows: Default::default(),
        },
        prompt,
        "",
    )
    .await;
    Ok(opened)
}

/// The app the Tutorial chip builds: a real one, shipped with the app.
const TUTORIAL_APP: &str = include_str!("../../samples/solar-system.html");
/// Its three.js, served inline in place of the CDN so the tutorial works offline.
const THREE_CDN: &str =
    r#"<script src="https://cdnjs.cloudflare.com/ajax/libs/three.js/r128/three.min.js"></script>"#;
const THREE_JS: &str = include_str!("../../vendor/threejs/three.min.js");

fn tutorial_html() -> String {
    TUTORIAL_APP.replacen(THREE_CDN, &format!("<script>{THREE_JS}</script>"), 1)
}

/// Serve the tutorial's app for `task` and return its widget id. It only plays
/// on screen: nothing joins the library or the conversation.
#[tauri::command]
pub fn tutorial_app(state: State<'_, AppState>, token: String, task: TaskId) -> CmdResult<String> {
    state.check_anyone(&token)?;
    Ok(state.widgets.insert(task, tutorial_html()))
}

#[cfg(test)]
mod tests {
    use super::{tutorial_html, SAMPLES, THREE_JS, TUTORIAL_APP};

    #[test]
    fn tutorial_app_is_a_complete_document() {
        assert!(TUTORIAL_APP.starts_with("<!doctype html>"));
        assert!(TUTORIAL_APP.contains("<title>Solar System</title>"));
    }

    #[test]
    fn tutorial_app_needs_no_network() {
        let html = tutorial_html();
        assert!(!html.contains("<script src="), "three.js must be inlined");
        assert!(html.contains(THREE_JS));
        // Inline, the library must not end its own <script> early.
        assert!(!THREE_JS.contains("</script"));
    }

    #[test]
    fn samples_are_complete_documents() {
        for (id, title, html) in SAMPLES {
            assert!(html.starts_with("<!doctype html>"), "{id}");
            assert!(html.contains(&format!("<title>{title}</title>")), "{id}");
        }
    }
}
