//! Model > Test… (administrators): one request under a system prompt sent
//! whole (the manual mode) and composed by the prompt clarifier (the automatic
//! mode), at the same time or one after the other, with this app's model, tools,
//! connectors and design system. Each side builds its prompt as a first request would (nothing on
//! screen) and makes one model call; the report compares the prompts' size,
//! the time taken, the prompt clarifier's decisions, the prompts and the apps,
//! and is shown on the stage like the `/stats` report: not an app, never saved.

use super::CmdResult;
use crate::{
    agent::emit,
    llm::Client,
    prompt,
    state::{AppState, TaskId},
    tools::{self, EXPORT_PDF, EXPORT_PNG, GET_DESIGN_SYSTEM, RENDER_OPENUI, SET_CITATIONS},
};
use serde_json::json;
use std::time::Instant;
use tauri::{AppHandle, Manager, State};
use tinker_core::{
    blocks::Part,
    clarify, compose, guide,
    llm::ToolSpec,
    prompt_test::{self as test, ms, Side, WAIT},
    prompts::{for_screen, switches, OPENUI_ID, SCHOLAR_ID},
};

/// Run the test in the background, as a turn of `task`: Esc stops it, and the
/// report arrives as `agent://render` and `agent://done` (or `agent://error`).
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn test_prompts(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    prompt: String,
    parallel: bool,
    text: String,
    language: Option<String>,
) -> CmdResult<()> {
    state.check(&token)?;
    let t = state.task(task);
    if t.is_busy() {
        return Err("Still working on the previous request. Press Esc to stop it.".into());
    }
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("Write the request to test.".into());
    }
    if crate::prompt::library().parts(&prompt).is_none() {
        return Err(format!("There is no system prompt \"{prompt}\"."));
    }
    let client = state.client(true, None)?;
    // As in a turn: with privacy on and a model (or the prompt clarifier)
    // elsewhere, the request goes scrubbed.
    let clarifier_elsewhere = state
        .clarifier_in_use()
        .is_some_and(|c| crate::privacy::guards_endpoint(&state, c.endpoint()));
    let text = if crate::privacy::guards(&state, &client) || clarifier_elsewhere {
        crate::privacy::scrub(&state, &text)?
    } else {
        text
    };
    let language = language.unwrap_or_default();
    let run_app = app.clone();
    let handle = tauri::async_runtime::spawn(async move {
        let state = run_app.state::<AppState>();
        match run(&state, &client, &prompt, parallel, &text, &language).await {
            Ok((html, summary)) => {
                let id = state.widgets.insert(task, html);
                emit(
                    &run_app,
                    task,
                    "agent://render",
                    json!({ "id": id, "title": "Prompt test" }),
                );
                emit(
                    &run_app,
                    task,
                    "agent://done",
                    json!({ "text": summary, "rendered": true }),
                );
            }
            Err(message) => emit(
                &run_app,
                task,
                "agent://error",
                json!({ "message": message }),
            ),
        }
    });
    *t.turn.lock().unwrap() = Some(handle);
    Ok(())
}

/// Both sides, then the report and a one-line summary.
async fn run(
    state: &AppState,
    client: &Client,
    id: &str,
    parallel: bool,
    text: &str,
    language: &str,
) -> Result<(String, String), String> {
    crate::connectors::warm(state).await;
    let clarifier = state.clarifier_in_use();
    let c = clarifier.as_deref();
    let (manual, auto) = if parallel {
        tokio::join!(
            side(state, client, c, id, text, language, false),
            side(state, client, c, id, text, language, true)
        )
    } else {
        let manual = side(state, client, c, id, text, language, false).await;
        (
            manual,
            side(state, client, c, id, text, language, true).await,
        )
    };
    let lib = prompt::library();
    let name = lib.name(id).unwrap_or_else(|| id.to_string());
    let model = clarifier.as_ref().map(|c| c.model().to_string());
    Ok(test::report(
        &test::Report {
            request: text,
            prompt: &name,
            client,
            clarifier: model.as_deref(),
            parallel,
        },
        manual,
        auto,
    ))
}

/// The tools a first request may be offered: the built-in ones (with
/// Scholar's and OpenUI's when asked), the connectors', less those turned off
/// in `/model-tools`, as `agent/turn.rs` gathers them.
fn offered(state: &AppState, scholar: bool, openui: bool) -> Vec<ToolSpec> {
    let mut specs = tools::specs();
    if !cfg!(windows) {
        specs.retain(|s| s.name != EXPORT_PDF && s.name != EXPORT_PNG);
    }
    if scholar {
        specs.push(tools::citations_spec());
    }
    if openui {
        specs.push(tools::openui_spec());
    }
    specs.extend(crate::connectors::specs(state));
    let off = prompt::tools_off(&*state.cache);
    specs.retain(|s| switches::on(&off, s.name));
    tinker_core::tools::without_folder_tools(&mut specs, state.cache.folders().len());
    specs
}

/// The tools the manual side offers: one tool shows the app, OpenUI's with
/// the OpenUI prompt (the automatic side has the prompt clarifier pick it).
fn offered_manual(state: &AppState, scholar: bool, openui: bool) -> Vec<ToolSpec> {
    let mut specs = offered(state, scholar, openui);
    tinker_core::tools::one_to_show(&mut specs, openui);
    specs
}

/// Build one side's prompt as a first request would, then send it.
#[allow(clippy::too_many_arguments)]
async fn side(
    state: &AppState,
    client: &Client,
    clarifier: Option<&clarify::Clarifier>,
    id: &str,
    text: &str,
    language: &str,
    auto: bool,
) -> Side {
    let start = Instant::now();
    let lib = prompt::library();
    let base = for_screen(id.to_string(), false);
    let mut out = Side::new(auto);
    let (mut specs, parts, built) = if auto {
        let mut specs = offered(state, true, true);
        let pool = compose::pool_of(&lib, false);
        let texts: Vec<&str> = pool.parts.iter().map(Part::text).collect();
        let tools: Vec<(&str, &str)> = specs.iter().map(|s| (s.name, s.description)).collect();
        let c = compose::compose(
            clarifier,
            &state.http,
            &texts,
            &tools,
            &compose::Request {
                text,
                lang: language,
                earlier: &[],
                called: &[],
                keep: &[],
                extra: &[SET_CITATIONS, RENDER_OPENUI],
                windows: false,
                manual: &pool.manual,
            },
            WAIT,
        )
        .await;
        specs.retain(|s| !c.dropped.iter().any(|d| d == s.name));
        out.prompt = "composed from every prompt".to_string();
        out.decisions = c.decisions;
        (specs, pool.parts, c.built)
    } else {
        let mut specs = offered_manual(state, base == SCHOLAR_ID, base == OPENUI_ID);
        let names: Vec<&str> = specs.iter().map(|s| s.name).collect();
        let dropped =
            clarify::pick_tools(clarifier, &state.http, &names, &[], text, language, WAIT).await;
        specs.retain(|s| !dropped.iter().any(|d| d == s.name));
        let parts = lib.parts(&base).unwrap_or_default();
        let texts: Vec<&str> = parts.iter().map(Part::text).collect();
        let built = if dropped.is_empty() && !state.cache.folders().is_empty() {
            guide::whole_parts(&texts, false)
        } else {
            let offered: Vec<&str> = specs.iter().map(|s| s.name).collect();
            guide::whole_parts_offered(&texts, &offered, false)
        };
        out.prompt = lib.name(&base).unwrap_or(base.clone());
        (specs, parts, built)
    };
    // As a request: the design system goes in whole when its tool is offered.
    let design = specs
        .iter()
        .any(|s| s.name == GET_DESIGN_SYSTEM)
        .then(|| crate::commands::design_systems::selected(state))
        .and_then(Result::ok)
        .flatten()
        .map(|ds| tinker_core::design::design_system_text(&ds))
        .unwrap_or_default();
    let names: Vec<&str> = specs.iter().map(|s| s.name).collect();
    let folders = state.cache.folders();
    let markers = prompt::marker_values(&prompt::Now {
        folders: &folders,
        theme: "",
        language,
        model: &client.model,
        windows: 0,
        tools: &names,
    });
    let (system, used) = prompt::system(
        &folders,
        &crate::connectors::prompt_section(state),
        &design,
        "",
        language,
        base,
        &parts,
        built,
        auto,
        &markers,
    );
    out.sections = used.sections;
    out.left_out = used.left_out.into_iter().map(|s| s.title).collect();
    out.prompt_ms = ms(start.elapsed());
    out.set_tools(&mut specs);
    test::call(
        client,
        &system,
        &specs,
        text,
        &mut out,
        &crate::widgets::standalone,
    )
    .await;
    out.system = system;
    out.total_ms = ms(start.elapsed());
    out
}
