//! Tauri commands invoked by the host page (`ui/app.js`). Every command except
//! `get_session_token` requires the per-launch token.
//!
//! The commands are grouped by feature in the submodules below; this module holds
//! what they share (the status report and small helpers).

pub mod account;
pub mod app_files;
pub mod app_window;
pub mod auth;
pub mod billing;
pub mod browser;
pub mod chat;
pub mod coach;
pub mod connectors;
pub mod design_systems;
pub mod desktop_widgets;
pub mod folders;
pub mod groups;
pub mod gun;
pub mod inbox;
pub mod layouts;
pub mod library;
pub mod privacy;
pub mod prompt_test;
pub mod public;
pub mod publish;
pub mod publish_pictures;
pub mod samples;
pub mod settings;
pub mod soundfonts;
pub mod speech;
pub mod themes;
pub mod turns;
pub mod update;
pub mod vault;
pub mod versions;
pub mod vfiles;

use crate::{
    config::{Config, ProviderId},
    secrets,
    state::{AppState, TaskId},
};
use serde::Serialize;
use std::sync::atomic::Ordering;
use tauri::State;
use tenkts_store::api::AuthUser;

pub(super) type CmdResult<T> = Result<T, String>;

#[derive(Serialize)]
pub struct ProviderInfo {
    id: &'static str,
    label: String,
    custom: bool,
    needs_key: bool,
    logged_in: bool,
    base_url: String,
    default_base_url: &'static str,
    model: Option<String>,
    max_steps: usize,
}

#[derive(Serialize)]
pub struct Status {
    /// This copy's version (`/check-update` compares it with the server's newest).
    version: &'static str,
    provider: Option<&'static str>,
    provider_label: Option<String>,
    model: Option<String>,
    base_url: Option<String>,
    effort: String,
    multitask: bool,
    auto_fix: bool,
    /// The prompt coach is offered (`/coach`).
    coach: bool,
    /// The coach asks before sending instead of suggesting while typing.
    coach_ask: bool,
    /// The coach asks the prompt clarifier which questions fit.
    coach_clarifier: bool,
    /// App pictures go to the model as placeholders.
    stub_app_images: bool,
    /// Ratings are shown: the server has them on (true for a library on this
    /// computer, which has none to show).
    ratings: bool,
    /// Ask a question is offered: the library's server has it on (always, for a library on this computer).
    chat: bool,
    /// The library's server sends email for you (Share > Send by email…); otherwise your email app does.
    mail: bool,
    /// Errors go to the library's server ("Send error reports"; never with a local library).
    error_reports: bool,
    /// Minutes between checks of the inbox for apps people sent you (`ui/js/inbox-watch.js`).
    inbox_check_minutes: u32,
    /// The largest a web picture may be in the model's context, in KB (`tools::image_fit`).
    web_image_kb: u32,
    /// The language chosen in settings; `None` follows the operating system.
    language: Option<String>,
    logged_in: bool,
    ready: bool,
    busy: bool,
    providers: Vec<ProviderInfo>,
    /// Most model calls per request for a provider that has not set its own.
    default_max_steps: usize,
    /// The server gives this person a model login (the official provider, or "Your server" on another node).
    official_login: bool,
    /// They use a provider picked with `/model-login` instead of the server's.
    own_login: bool,
    /// The model the server's model login names (the node's default model), if any.
    server_model: Option<String>,
    /// The server's model login is in use and names its model: `/model` has nothing to change.
    model_from_server: bool,
    /// The server gives a model only once the person confirms their email address.
    unconfirmed: bool,
    /// The prompt clarifier set up with `/classification-login` (never its key).
    own_clarifier: Option<crate::config::ClarifierSettings>,
    /// The classification model in use: this computer's or the server's (none when neither).
    clarifier_model: Option<String>,
    config_path: String,
    /// `sqlite` (this computer) or `api` (a TenKts server), and where it is.
    storage: &'static str,
    storage_location: String,
    /// The server address saved for web mode (also while the library is local).
    api_url: Option<String>,
    /// Sign-in to the library server; `required` is false for the local library.
    auth: AuthInfo,
    /// The library is a local file by choice (`--host-local`, or "run offline" saved in the config): the server is never contacted.
    offline: bool,
    /// Someone has an account on a server: signed in to the library's own, or to the public one.
    has_account: bool,
    /// The person the corner's picture is of: signed in to the library's server, or with a
    /// web account while the library is here. `None` without an account.
    me: Option<Me>,
    /// What the person may do (`administrator`, `power-user`, `user`, `guest`); the local
    /// library's is always `administrator`.
    role: &'static str,
}

#[derive(Serialize)]
pub struct Me {
    name: String,
    email: String,
}

#[derive(Serialize)]
pub struct AuthInfo {
    required: bool,
    signed_in: bool,
    user: Option<AuthUser>,
    providers: Vec<String>,
}

pub(super) fn status(state: &AppState) -> Status {
    let cfg = state.config.lock().unwrap().clone();
    let active = cfg.provider();
    let providers = cfg
        .all_providers()
        .into_iter()
        .map(|p| ProviderInfo {
            id: p.key(),
            label: cfg.label(p),
            custom: matches!(p, ProviderId::Custom(_)),
            needs_key: p.needs_key(),
            // Only the selected provider's key is read; the others stay untouched
            // so the keychain never prompts for a key that isn't in use.
            logged_in: active == Some(p) && (!p.needs_key() || secrets::get(p).is_some()),
            base_url: cfg.base_url(p),
            default_base_url: p.default_base_url(),
            model: cfg.model(p),
            max_steps: cfg.max_steps(p),
        })
        .collect::<Vec<_>>();
    // With a model login from the server, that is the provider, not what is set up here.
    let login = state.server_login(&cfg);
    let (official_login, server_model) = match &*state.model_login.lock().unwrap() {
        Some(l) => (true, Some(l.model.clone()).filter(|m| !m.is_empty())),
        None => (false, None),
    };
    let own_login = official_login && login.is_none();
    let from_login = login.as_ref().and_then(|l| {
        let p = ProviderId::from_key(&l.provider)?;
        let url = Some(l.base_url.clone())
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| cfg.base_url(p));
        // Matches `AppState::client`: the server's model, else (for whoever may change it) their own pick.
        let server_model = Some(l.model.clone()).filter(|m| !m.is_empty());
        let model = server_model.or_else(|| cfg.model(p).filter(|_| state.role().changes_model()));
        Some((p, url, model, !p.needs_key() || !l.api_key.is_empty()))
    });
    let active = from_login.as_ref().map(|l| l.0).or(active);
    let logged_in = match &from_login {
        Some(l) => l.3,
        None => active.is_some_and(|p| providers.iter().any(|i| i.id == p.key() && i.logged_in)),
    };
    let model = match &from_login {
        Some(l) => l.2.clone(),
        None => active.and_then(|p| cfg.model(p)),
    };
    let base_url = match &from_login {
        Some(l) => Some(l.1.clone()),
        None => active.map(|p| cfg.base_url(p)),
    };
    Status {
        version: env!("CARGO_PKG_VERSION"),
        provider: active.map(|p| p.key()),
        provider_label: active.map(|p| cfg.label(p)),
        ready: logged_in && model.is_some() && base_url.as_deref().is_some_and(|u| !u.is_empty()),
        base_url,
        model,
        effort: cfg.effort.clone(),
        default_max_steps: tinker_core::agent::MAX_STEPS,
        multitask: cfg.multitask,
        auto_fix: cfg.auto_fix,
        coach: cfg.coach,
        coach_ask: cfg.coach_ask,
        coach_clarifier: cfg.coach_clarifier,
        stub_app_images: cfg.stub_app_images,
        ratings: state.api.as_ref().map_or(true, |a| a.ratings_enabled()),
        chat: state.chat_on(),
        error_reports: cfg.error_reports,
        mail: state.is_signed_in() && state.api.as_ref().is_some_and(|a| a.mail_enabled()),
        // A hand-edited config may hold less than the shortest wait.
        inbox_check_minutes: crate::config::clamp_inbox_check(cfg.inbox_check_minutes),
        web_image_kb: crate::config::clamp_web_image_kb(cfg.web_image_kb),
        language: cfg.language.clone(),
        logged_in,
        busy: state.is_busy(),
        providers,
        official_login,
        own_login,
        server_model,
        model_from_server: state.model_from_server(&cfg),
        unconfirmed: state.awaits_confirmation(&cfg),
        own_clarifier: cfg
            .clarifier
            .clone()
            .filter(|_| state.role().changes_model()),
        clarifier_model: state.clarifier_in_use().map(|c| c.model().to_string()),
        config_path: Config::path().display().to_string(),
        storage: state.cache.kind(),
        storage_location: state.cache.location(),
        api_url: cfg.storage.as_ref().and_then(|s| s.api_url.clone()),
        offline: crate::forced_storage_mode() == Some(crate::config::StorageMode::Local)
            || cfg
                .storage
                .as_ref()
                .is_some_and(|s| s.mode == crate::config::StorageMode::Local),
        has_account: state.api.is_some() && state.is_signed_in() || secrets::web_token().is_some(),
        role: state.role().key(),
        me: if state.api.is_some() {
            state.account.lock().unwrap().clone().filter(|_| state.is_signed_in())
        } else {
            state.web_account.lock().unwrap().clone()
        }
        .map(|u| Me { name: u.name, email: u.email }),
        auth: AuthInfo {
            required: state.api.is_some(),
            signed_in: state.is_signed_in(),
            user: state
                .account
                .lock()
                .unwrap()
                .clone()
                .filter(|_| state.is_signed_in()),
            providers: state
                .api
                .as_ref()
                .map(|a| a.providers().to_vec())
                .unwrap_or_default(),
        },
    }
}

pub(super) fn save(cfg: &Config) -> CmdResult<()> {
    cfg.save()
        .map_err(|e| format!("Could not save settings: {e}"))
}

#[tauri::command]
pub fn get_session_token(state: State<'_, AppState>) -> CmdResult<String> {
    state
        .issue_token()
        .ok_or_else(|| "token already issued".into())
}

/// An error the page caught; it goes to the app server (see `report.rs`).
/// Token only: errors happen while signed out or locked too.
#[tauri::command]
pub fn report_error(
    state: State<'_, AppState>,
    token: String,
    kind: String,
    message: String,
    stack: Option<String>,
    context: Option<String>,
) -> CmdResult<()> {
    state.check_token(&token)?;
    crate::report::report(
        &kind,
        &message,
        &stack.unwrap_or_default(),
        &context.unwrap_or_default(),
    );
    Ok(())
}

/// The "Send feedback" dialog: 1 to 5 stars (0: none picked) and what the
/// person wrote, to the app server. Works signed out too.
#[tauri::command]
pub async fn send_feedback(
    state: State<'_, AppState>,
    token: String,
    stars: i64,
    message: String,
) -> CmdResult<()> {
    state.check_token(&token)?;
    if !(0..=5).contains(&stars) {
        return Err("Stars are 1 to 5.".into());
    }
    let message = message.trim().to_string();
    if stars == 0 && message.is_empty() {
        return Err("Pick some stars or write a few words first.".into());
    }
    crate::report::send_feedback(state.api.clone(), stars, message).await
}

#[tauri::command]
pub fn get_status(state: State<'_, AppState>, token: String) -> CmdResult<Status> {
    // Works while signed out: the sign-in dialog needs the language and the providers.
    if state.is_signed_in() {
        state.check(&token)?;
    } else {
        state.check_token(&token)?;
    }
    Ok(status(&state))
}

/// Verified! in the app: ask the server for the model login again, now that the person
/// says they confirmed their address. The new status; `unconfirmed` stays set while
/// the server still waits for the address.
#[tauri::command]
pub async fn check_confirmation(state: State<'_, AppState>, token: String) -> CmdResult<Status> {
    state.check_token(&token)?;
    let own = state.api.clone();
    let (login, clarifier, still) = tauri::async_runtime::spawn_blocking(move || {
        let api = public::gallery_api(own)?;
        let login = api.model_login().map_err(|e| e.to_string())?;
        Ok::<_, String>((
            login,
            crate::clarifier::fetch(&api),
            api.awaits_confirmation(),
        ))
    })
    .await
    .map_err(|e| e.to_string())??;
    if !still {
        *state.model_login.lock().unwrap() = login;
        *state.clarifier.lock().unwrap() = clarifier;
    }
    state.unconfirmed.store(still, Ordering::SeqCst);
    Ok(status(&state))
}

/// Resend email in the app: the server mails a new link to confirm the address.
#[tauri::command]
pub async fn resend_confirmation(
    state: State<'_, AppState>,
    token: String,
    language: Option<String>,
) -> CmdResult<()> {
    state.check_token(&token)?;
    let own = state.api.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let api = public::gallery_api(own)?;
        // The email is written in the app's language.
        api.set_language(language.as_deref().unwrap_or_default());
        api.resend_confirmation().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Library id of the app on screen in this task.
pub(super) fn current_app_id(state: &AppState, task: TaskId) -> CmdResult<i64> {
    let t = state.task(task);
    let convo = t
        .conversation
        .try_lock()
        .map_err(|_| "Still working on the previous request. Press Esc to stop it.".to_string())?;
    convo
        .app
        .as_ref()
        .map(|(id, _)| *id)
        .ok_or_else(|| "Open or build an app first.".to_string())
}

/// Like `current_app_id`, but waits for a turn that is running instead of failing:
/// for calls from the app itself, which can come while the turn that shows it is
/// still saving it.
pub(super) async fn current_app_id_after_turn(state: &AppState, task: TaskId) -> CmdResult<i64> {
    let t = state.task(task);
    let convo = t.conversation.lock().await;
    convo
        .app
        .as_ref()
        .map(|(id, _)| *id)
        .ok_or_else(|| "Open or build an app first.".to_string())
}
