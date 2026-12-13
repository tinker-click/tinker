//! The library: finding a saved app for a request (fuzzy match, then the prompt
//! clarifier when unsure), remembering new ones, and putting a saved screen back.

use super::windows::show_window;
use super::{activity, emit, Conversation};
use crate::{
    cache::{clean_title, CachedApp, Ranked},
    llm,
    screen::Windows,
    state::{AppState, TaskId},
};
use serde_json::json;
use tauri::AppHandle;
use tinker_core::library::{self as lib, Candidate, Decision, Save};

pub(super) enum Lookup {
    Open(CachedApp),
    Choose(Vec<Ranked>),
    Nothing,
}

/// Save what is on screen. With an app on screen it is a new version of that
/// app, which keeps its name (only `/rename` changes it, and only
/// `/app-duplicate` makes a new app from it); otherwise it is a new app.
/// Someone who may not add apps only ever changes the one on screen.
pub(super) fn remember(
    state: &AppState,
    client: &llm::Client,
    convo: &mut Conversation,
    title: &str,
    html: &str,
) {
    // The request that produced this render: a version appends it to the
    // app's existing chain. An app saved as new while another is on screen
    // (that one was deleted meanwhile) carries on its chain, so it too is
    // described by the request that started it; otherwise (a new request
    // starts a new conversation) it is keyed by the request alone.
    let request = convo.prompts.last().cloned().unwrap_or_default();
    let title = clean_title(title, html, &request);
    let current = convo.app.clone();
    let may_create = state.may_create_apps().is_ok();
    let insert = || {
        let chain = current
            .as_ref()
            .and_then(|(id, _)| state.cache.meta(*id).ok().flatten())
            .map(|(_, p)| lib::follow_on(&p, &request))
            .unwrap_or_else(|| request.clone());
        state
            .cache
            .insert_app(
                &chain,
                &title,
                html,
                client.provider.key(),
                &client.model,
                &convo.language,
            )
            .map(|id| (id, title.clone()))
    };
    let saved = match lib::save_action(current.as_ref().map(|(id, _)| *id), may_create) {
        None => return,
        Some(Save::Update(id)) => {
            // The app keeps the name it has, whatever title the model gave this render.
            let name = current.as_ref().map_or_else(|| title.clone(), |(_, t)| t.clone());
            let updated = state
                .cache
                .update_app(id, &request, html, client.provider.key(), &client.model)
                .map(|_| (id, name));
            if !may_create {
                match updated {
                    Ok((id, _)) => record_design_system(state, id),
                    Err(e) => eprintln!("TenKts: could not save app to the library: {e}"),
                }
                return;
            }
            // If the app was deleted from the library meanwhile, save it as new.
            updated.or_else(|_| insert())
        }
        Some(Save::Insert) => insert(),
    };
    match saved {
        Ok((id, title)) => {
            if let Some(p) = convo.last_prompt_id {
                let _ = state.cache.link_prompt(p, id, false);
            }
            record_design_system(state, id);
            convo.app = Some((id, title));
        }
        Err(e) => eprintln!("TenKts: could not save app to the library: {e}"),
    }
}

/// Keep on the app the design system selected for this turn, replacing the last
/// turn's. If the choice cannot be read the app keeps the one it had.
fn record_design_system(state: &AppState, id: i64) {
    let Ok(ds) = crate::commands::design_systems::selected(state) else {
        return;
    };
    let name = ds.as_ref().and_then(tinker_core::design::gallery_name);
    let _ = state.cache.set_app_design_system(id, name.as_deref());
}

fn candidates(ranked: &[Ranked]) -> Vec<Candidate<'_>> {
    ranked
        .iter()
        .map(|r| Candidate {
            title: &r.app.title,
            prompt: &r.app.prompt,
            score: r.score,
        })
        .collect()
}

/// Turn a decision about `ranked` into what to show.
fn lookup(state: &AppState, ranked: &[Ranked], decision: Decision) -> Lookup {
    match decision {
        Decision::Open(i) => match state.cache.get(ranked[i].app.id) {
            Ok(Some(hit)) => Lookup::Open(hit),
            _ => Lookup::Nothing,
        },
        Decision::Choose(picks) => {
            Lookup::Choose(picks.into_iter().map(|i| ranked[i].clone()).collect())
        }
        Decision::Nothing => Lookup::Nothing,
    }
}

/// Find a saved app for a fresh request (see `tinker_core::library::decide`):
/// the library is searched for the request as `typed`, and the prompt
/// clarifier is asked with the request as `sent` to models. With privacy on
/// and the clarifier elsewhere, the saved apps' titles and requests it is
/// shown are scrubbed too; when they can't be, it is not asked.
pub(super) async fn search_library(
    app: &AppHandle,
    task: TaskId,
    state: &AppState,
    typed: &str,
    sent: &str,
    lang: &str,
) -> Lookup {
    let (min, limit) = lib::rank_query(false);
    let Ok(ranked) = state.cache.rank(typed, min, limit) else {
        return Lookup::Nothing;
    };
    let mut clarifier = state.clarifier_in_use();
    let guarded = clarifier
        .as_deref()
        .is_some_and(|c| crate::privacy::guards_endpoint(state, c.endpoint()));
    let mut scrubbed: Vec<(String, String)> = Vec::new();
    if guarded {
        let scrub = |t: &str| crate::privacy::scrub(state, t);
        match ranked
            .iter()
            .map(|r| Ok((scrub(&r.app.title)?, scrub(&r.app.prompt)?)))
            .collect::<Result<Vec<_>, String>>()
        {
            Ok(s) => scrubbed = s,
            Err(_) => clarifier = None,
        }
    }
    // A clarifier that could not be given scrubbed candidates is not asked.
    let shown: Vec<Candidate<'_>> = if guarded && clarifier.is_some() {
        ranked
            .iter()
            .zip(&scrubbed)
            .map(|(r, (title, prompt))| Candidate {
                title,
                prompt,
                score: r.score,
            })
            .collect()
    } else {
        candidates(&ranked)
    };
    let decision = lib::decide(
        clarifier.as_deref(),
        &state.http,
        sent,
        lang,
        &shown,
        || activity(app, task, "Checking your saved apps…"),
    )
    .await;
    lookup(state, &ranked, decision)
}

/// Show a saved app and seed the history as if it had just been rendered,
/// so follow-up messages can refine it.
pub(crate) fn open_from_library(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    convo: &mut Conversation,
    hit: CachedApp,
    prompt: &str,
    note: &str,
) {
    let _ = state.cache.touch(hit.id);
    if let Some(p) = convo.last_prompt_id {
        let _ = state.cache.link_prompt(p, hit.id, true);
    }
    let origin = Origin {
        stem: format!("library_{}", hit.id),
        source: "reopened from the user's library of saved apps",
        summary: "Reopened a saved version.",
        note,
    };
    // Windows already on screen (an app opened in window 0 beside them) stay;
    // otherwise the app comes with its own.
    let keep = !convo.windows.is_empty();
    let windows = if keep {
        std::mem::take(&mut convo.windows)
    } else {
        hit.windows
    };
    show_screen(
        app, state, task, convo, &hit.title, &hit.html, windows, keep, prompt, &origin,
    );
    convo.app = Some((hit.id, hit.title));
}

/// Where a screen shown again comes from, in the words the model and the user see.
pub(crate) struct Origin<'a> {
    /// Makes the seeded tool-use ids unique.
    pub stem: String,
    /// For the model: "reopened from …".
    pub source: &'a str,
    /// The assistant's line in the history.
    pub summary: &'a str,
    /// Shown to the user when it is on screen.
    pub note: &'a str,
}

/// Put a whole screen back (window 0 and every extra window with their sizes)
/// and seed the history as if it had just been rendered, so follow-up
/// messages can refine it. Used for library apps and saved layouts. With
/// `keep` the extra windows are on the page already and only window 0 is
/// sent; the history still has them all.
#[allow(clippy::too_many_arguments)]
pub(crate) fn show_screen(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    convo: &mut Conversation,
    title: &str,
    html: &str,
    windows: Windows,
    keep: bool,
    prompt: &str,
    origin: &Origin,
) {
    let widget = state.widgets.insert(task, html.to_string());
    emit(
        app,
        task,
        "agent://render",
        json!({ "id": widget, "title": title, "cached": true, "keep": keep }),
    );

    if !keep {
        for index in 1..=windows.extra.len() {
            show_window(app, state, task, &windows, index);
        }
    }
    let extra: Vec<_> = windows
        .extra
        .iter()
        .map(|w| (w.title.as_str(), w.html.as_str()))
        .collect();
    tinker_core::agent::seed_screen(
        &mut convo.messages,
        prompt,
        &origin.stem,
        origin.source,
        origin.summary,
        (title, html),
        &extra,
    );
    convo.windows = windows;
    emit(
        app,
        task,
        "agent://done",
        json!({ "text": origin.note, "rendered": true, "cached": true }),
    );
}
