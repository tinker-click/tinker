//! Signing in: to a model provider (API keys, model, effort) and to a TenKts library server.

use super::{save, status, CmdResult, Status};
use crate::{
    config::{clamp_max_steps, ProviderId, EFFORTS},
    llm::ModelInfo,
    secrets,
    state::AppState,
};
use serde::Serialize;
use std::sync::atomic::Ordering;
use tauri::State;
use tenkts_store::api::AuthUser;

/// How long a prompt clarifier being set up may take to answer. Longer than a
/// request's deadline: this tells whether it works, not whether it is quick.
const CLARIFIER_CHECK_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

fn api(state: &AppState) -> CmdResult<std::sync::Arc<tenkts_store::ApiStore>> {
    state.api.clone().ok_or_else(|| {
        "The library is on this computer: there is nothing to sign in to.".to_string()
    })
}

#[derive(Serialize)]
pub struct SignInBegun {
    code: String,
}

/// How the server lets people sign in (`password`, `google`, `github`, `apple`): the
/// library's own, else the public one, where a web account is made.
#[tauri::command]
pub async fn signin_providers(state: State<'_, AppState>, token: String) -> CmdResult<Vec<String>> {
    state.check_token(&token)?;
    let own = state.api.clone();
    tauri::async_runtime::spawn_blocking(move || {
        super::public::gallery_api(own).map(|a| a.providers().to_vec())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Start signing in with `provider` ("google", "github" or "apple") and open the
/// provider's page in the browser. Works while signed out, and with the library
/// on this computer (a web account on the public server).
#[tauri::command]
pub async fn auth_begin(
    state: State<'_, AppState>,
    token: String,
    provider: String,
    // The code typed on the create-your-account card: it counts if this makes an account.
    invite: Option<String>,
) -> CmdResult<SignInBegun> {
    state.check_token(&token)?;
    let own = state.api.clone();
    let start: tenkts_store::api::SignInStart = tauri::async_runtime::spawn_blocking(move || {
        super::public::gallery_api(own)?
            .begin_signin(&provider, invite.as_deref().unwrap_or_default())
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    // The address comes from the server: only ever hand a web page to the browser.
    if !(start.url.starts_with("https://") || start.url.starts_with("http://")) {
        return Err("The server sent an address that is not a web page.".into());
    }
    crate::files::open_url(&start.url)?;
    let code = start.code.clone();
    *state.signin.lock().unwrap() = Some(start);
    Ok(SignInBegun { code })
}

/// Has the person finished in the browser? `pending`, or the new status once
/// signed in. An `Err` means the attempt failed or expired.
#[tauri::command]
pub async fn auth_poll(state: State<'_, AppState>, token: String) -> CmdResult<Option<Status>> {
    state.check_token(&token)?;
    let Some(start) = state.signin.lock().unwrap().clone() else {
        return Err("No sign-in is in progress.".into());
    };
    let own = state.api.clone();
    let poll = tauri::async_runtime::spawn_blocking(move || {
        let api = super::public::gallery_api(own)?;
        let poll = api.poll_signin(&start).map_err(|e| e.to_string())?;
        // A web account: what comes with it is fetched with the new session in use.
        let extras = matches!(poll, tenkts_store::api::SignInPoll::Ok { .. })
            .then(|| super::public::web_extras(&api));
        Ok::<_, String>((poll, extras))
    });
    match poll.await.map_err(|e| e.to_string())?? {
        (tenkts_store::api::SignInPoll::Pending, _) => Ok(None),
        (tenkts_store::api::SignInPoll::Error { message }, _) => {
            *state.signin.lock().unwrap() = None;
            Err(message)
        }
        (
            tenkts_store::api::SignInPoll::Ok {
                token: session,
                user,
            },
            extras,
        ) => {
            *state.signin.lock().unwrap() = None;
            if state.api.is_some() {
                return Ok(Some(signed_in(&state, &session, user)));
            }
            let (login, clarifier, unconfirmed) = extras.unwrap_or_default();
            *state.web_account.lock().unwrap() = Some(user);
            super::public::keep_web_session(&state, &session, login, clarifier, unconfirmed);
            Ok(Some(status(&state)))
        }
    }
}

/// Remember a new session and open the library.
pub(super) fn signed_in(state: &AppState, session: &str, user: AuthUser) -> Status {
    if let Err(e) = secrets::set_api_token(session) {
        eprintln!("tenkts: could not keep the session in the OS keychain: {e}");
    }
    *state.account.lock().unwrap() = Some(user);
    state.connector_settings.forget();
    // The server's model login for this person: held in memory, never saved.
    if let Some(api) = &state.api {
        *state.model_login.lock().unwrap() = crate::state::fetch_model_login(api);
        state
            .unconfirmed
            .store(api.awaits_confirmation(), Ordering::SeqCst);
        *state.clarifier.lock().unwrap() = crate::clarifier::fetch(api);
    }
    // The vault's mode and salt live in the library, which is readable now.
    state.vault.init(state.cache.as_ref());
    status(state)
}

/// Create an account with an email and password (`register`) or sign in with
/// one. Works while signed out. An `Err` carries the server's reason.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn auth_password(
    state: State<'_, AppState>,
    token: String,
    email: String,
    password: String,
    name: String,
    register: bool,
    language: Option<String>,
    invite: Option<String>,
) -> CmdResult<Status> {
    state.check_token(&token)?;
    let api = api(&state)?;
    // The email that confirms the address is written in it.
    api.set_language(language.as_deref().unwrap_or_default());
    let a = api.clone();
    let user = tauri::async_runtime::spawn_blocking(move || {
        if register {
            a.register_with_invite(
                &email,
                &password,
                &name,
                invite.as_deref().unwrap_or_default(),
            )
        } else {
            a.sign_in_with_password(&email, &password)
        }
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    Ok(signed_in(&state, &api.token(), user))
}

/// Forgot password on the sign-in card: the server mails `email` a link to set a new one.
/// The server of the card: the library's own, else the public gallery (as for
/// `web_auth_password`). Works while signed out. An `Err` carries the server's reason.
#[tauri::command]
pub async fn forgot_password(
    state: State<'_, AppState>,
    token: String,
    email: String,
    language: Option<String>,
) -> CmdResult<()> {
    state.check_token(&token)?;
    let own = state.api.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let api = super::public::gallery_api(own)?;
        // The email is written in the app's language.
        api.set_language(language.as_deref().unwrap_or_default());
        api.forgot_password(&email).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Give up on a sign-in that was started.
#[tauri::command]
pub fn auth_cancel(state: State<'_, AppState>, token: String) -> CmdResult<()> {
    state.check_token(&token)?;
    *state.signin.lock().unwrap() = None;
    Ok(())
}

/// End the session on the server and forget it here.
#[tauri::command]
pub async fn sign_out(state: State<'_, AppState>, token: String) -> CmdResult<Status> {
    state.check_token(&token)?;
    let api = api(&state)?;
    tauri::async_runtime::spawn_blocking(move || api.sign_out())
        .await
        .map_err(|e| e.to_string())?;
    forget_session(&state);
    Ok(status(&state))
}

/// Forget on this computer who was signed in to the server, after signing out or
/// deleting the account.
pub(super) fn forget_session(state: &AppState) {
    secrets::delete_api_token();
    *state.account.lock().unwrap() = None;
    state.connector_settings.forget();
    *state.model_login.lock().unwrap() = None;
    state.unconfirmed.store(false, Ordering::SeqCst);
    *state.clarifier.lock().unwrap() = None;
}

#[tauri::command]
pub fn login(
    state: State<'_, AppState>,
    token: String,
    provider: String,
    api_key: Option<String>,
    base_url: Option<String>,
    name: Option<String>,
    max_steps: Option<usize>,
) -> CmdResult<Status> {
    state.check(&token)?;
    state.may_pick_provider()?;
    let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    // "custom:new" defines an additional custom provider under the given name.
    let provider = if provider == "custom:new" {
        let name = name.as_deref().ok_or("A custom provider needs a name.")?;
        state.config.lock().unwrap().new_custom_key(name)
    } else {
        provider
    };
    let p = ProviderId::from_key(&provider).ok_or("Unknown provider")?;
    if let Some(key) = api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        secrets::set(p, key)
            .map_err(|e| format!("Could not store the key in the OS keychain: {e}"))?;
    }
    if p.needs_key() && secrets::get(p).is_none() {
        return Err(format!("{} needs an API key.", p.label()));
    }
    {
        let mut cfg = state.config.lock().unwrap();
        let url = base_url.map(|u| u.trim().trim_end_matches('/').to_string());
        if matches!(p, ProviderId::Custom(_))
            && url.as_deref().unwrap_or("").is_empty()
            && cfg.base_url(p).is_empty()
        {
            return Err("A custom provider needs a base URL.".into());
        }
        if let Some(url) = url {
            cfg.settings_mut(p).base_url =
                (!url.is_empty() && url != p.default_base_url()).then_some(url);
        }
        if matches!(p, ProviderId::Custom(_)) {
            if let Some(name) = name {
                cfg.settings_mut(p).name = Some(name);
            }
        }
        // 0 is the field left empty: back to the default.
        if let Some(steps) = max_steps {
            cfg.settings_mut(p).max_steps = Some(steps)
                .filter(|s| *s != 0)
                .map(clamp_max_steps)
                .filter(|s| *s != tinker_core::agent::MAX_STEPS);
        }
        cfg.provider = Some(p.key().to_string());
        // Picked here on purpose: it wins over the server's model login.
        cfg.own_login = true;
        cfg.own_login_any_role = true;
        save(&cfg)?;
    }
    Ok(status(&state))
}

#[tauri::command]
pub fn logout(state: State<'_, AppState>, token: String) -> CmdResult<Status> {
    state.check(&token)?;
    state.may_pick_provider()?;
    // A model login from the server is not this computer's to forget; it ends with the sign-out.
    let server = state.server_login(&state.config.lock().unwrap()).is_some();
    if server {
        return Ok(status(&state));
    }
    if let Some(p) = state.provider() {
        secrets::delete(p).map_err(|e| e.to_string())?;
        let mut cfg = state.config.lock().unwrap();
        cfg.provider = None;
        // Back to the server's model login, if there is one.
        cfg.own_login = false;
        cfg.own_login_any_role = false;
        // A custom provider is only its stored settings, so logging out forgets it.
        if matches!(p, ProviderId::Custom(_)) {
            cfg.providers.remove(p.key());
        }
        save(&cfg)?;
    }
    Ok(status(&state))
}

/// Go back to the server's model login. A custom provider set up here is
/// forgotten, key and all; a built-in one keeps its key for next time.
#[tauri::command]
pub fn use_official_login(state: State<'_, AppState>, token: String) -> CmdResult<Status> {
    state.check(&token)?;
    state.may_pick_provider()?;
    if state.model_login.lock().unwrap().is_none() {
        return Err("The server gives you no model login.".into());
    }
    let mut cfg = state.config.lock().unwrap();
    if let Some(p) = cfg
        .provider()
        .filter(|p| matches!(p, ProviderId::Custom(_)))
    {
        secrets::delete(p).map_err(|e| e.to_string())?;
        cfg.providers.remove(p.key());
    }
    cfg.provider = None;
    cfg.own_login = false;
    cfg.own_login_any_role = false;
    save(&cfg)?;
    drop(cfg);
    Ok(status(&state))
}

/// Set up the prompt clarifier on this computer, or change it. It must answer a
/// small question first: nothing is saved if it does not. A key left empty keeps
/// the stored one.
#[tauri::command]
pub async fn clarifier_login(
    state: State<'_, AppState>,
    token: String,
    name: String,
    api_key: Option<String>,
    endpoint: String,
    model: String,
) -> CmdResult<Status> {
    state.check(&token)?;
    state.may_change_model()?;
    let settings = crate::clarifier::settings(&name, &endpoint, &model)?;
    let typed = api_key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(str::to_string);
    let saved = state.config.lock().unwrap().clarifier.clone();
    let key = match &typed {
        Some(k) => k.clone(),
        None if crate::clarifier::key_must_be_typed(saved.as_ref(), &settings.endpoint) => {
            return Err("The address changed: enter the API key again.".into());
        }
        None => secrets::clarifier_key().ok_or("Enter the API key.")?,
    };
    let login = crate::clarifier::login(&settings, key);
    tinker_core::clarify::check(&state.http, &login, CLARIFIER_CHECK_WAIT)
        .await
        .map_err(|e| format!("Could not connect: {e}"))?;
    if let Some(k) = &typed {
        secrets::set_clarifier_key(k)
            .map_err(|e| format!("Could not store the key in the OS keychain: {e}"))?;
    }
    {
        let mut cfg = state.config.lock().unwrap();
        cfg.clarifier = Some(settings);
        save(&cfg)?;
    }
    *state.own_clarifier.lock().unwrap() = Some(std::sync::Arc::new(
        tinker_core::clarify::Clarifier::new(login),
    ));
    Ok(status(&state))
}

/// Forget the prompt clarifier set up on this computer, key and all: the
/// server's applies again, if there is one.
#[tauri::command]
pub fn clarifier_logout(state: State<'_, AppState>, token: String) -> CmdResult<Status> {
    state.check(&token)?;
    state.may_change_model()?;
    secrets::delete_clarifier_key().map_err(|e| e.to_string())?;
    {
        let mut cfg = state.config.lock().unwrap();
        cfg.clarifier = None;
        save(&cfg)?;
    }
    *state.own_clarifier.lock().unwrap() = None;
    Ok(status(&state))
}

#[tauri::command]
pub async fn list_models(state: State<'_, AppState>, token: String) -> CmdResult<Vec<ModelInfo>> {
    state.check(&token)?;
    let client = state.client(false, None)?;
    client
        .list_models()
        .await
        .map_err(|e| format!("Could not list models: {e}"))
}

/// List a provider's models with a key and base URL that have not been saved yet (the
/// create-an-account card). Anything left empty falls back to what is already stored.
#[tauri::command]
pub async fn probe_models(
    state: State<'_, AppState>,
    token: String,
    provider: String,
    api_key: Option<String>,
    base_url: Option<String>,
) -> CmdResult<Vec<ModelInfo>> {
    state.check(&token)?;
    // A provider that is still being defined has no slot of its own yet.
    let key = if provider == "custom:new" {
        "custom"
    } else {
        provider.as_str()
    };
    let p = ProviderId::from_key(key).ok_or("Unknown provider")?;
    let client = {
        let cfg = state.config.lock().unwrap();
        let api_key = api_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(str::to_string)
            .or_else(|| secrets::get(p));
        if p.needs_key() && api_key.is_none() {
            return Err(format!("{} needs an API key.", p.label()));
        }
        let url = base_url
            .as_deref()
            .map(|u| u.trim().trim_end_matches('/'))
            .filter(|u| !u.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| cfg.base_url(p));
        if url.is_empty() {
            return Err("Enter the base URL first.".into());
        }
        crate::llm::Client {
            http: state.http.clone(),
            provider: p,
            base_url: url,
            api_key,
            model: String::new(),
            effort: cfg.effort.clone(),
            session: None,
            context_window: 0,
        }
    };
    client
        .list_models()
        .await
        .map_err(|e| format!("Could not list models: {e}"))
}

/// The context window of a model: the one set for it (0: none) and the app's usual one.
#[derive(Serialize)]
pub struct ContextWindow {
    set: usize,
    usual: usize,
}

/// The context window of `model` on the provider in use, for `/model`.
#[tauri::command]
pub fn model_context_window(
    state: State<'_, AppState>,
    token: String,
    model: String,
) -> CmdResult<ContextWindow> {
    state.check(&token)?;
    let p = state.provider().ok_or("Type /model-login first.")?;
    let cfg = state.config.lock().unwrap();
    Ok(ContextWindow {
        set: cfg.context_window(p, &model),
        usual: tinker_core::llm::context::window(p, model.trim()),
    })
}

/// Choose the model, and (when given) its context window in tokens: 0 for the usual one.
#[tauri::command]
pub fn set_model(
    state: State<'_, AppState>,
    token: String,
    model: String,
    context_window: Option<usize>,
) -> CmdResult<Status> {
    state.check(&token)?;
    state.may_pick_provider()?;
    {
        // On the server's login only an administrator picks, and only a model it leaves open.
        let cfg = state.config.lock().unwrap();
        let official = state.server_login(&cfg).is_some();
        if state.model_from_server(&cfg) || (official && !state.role().changes_model()) {
            return Err("The server sets the model.".into());
        }
    }
    let p = state.provider().ok_or("Type /model-login first.")?;
    {
        let mut cfg = state.config.lock().unwrap();
        let model = model.trim().to_string();
        if let Some(tokens) = context_window.filter(|_| !model.is_empty()) {
            cfg.set_context_window(p, &model, tokens);
        }
        cfg.settings_mut(p).model = (!model.is_empty()).then_some(model);
        save(&cfg)?;
    }
    Ok(status(&state))
}

#[tauri::command]
pub fn set_effort(state: State<'_, AppState>, token: String, effort: String) -> CmdResult<Status> {
    state.check(&token)?;
    if !EFFORTS.contains(&effort.as_str()) {
        return Err(format!("Effort must be one of: {}", EFFORTS.join(", ")));
    }
    {
        let mut cfg = state.config.lock().unwrap();
        cfg.effort = effort;
        save(&cfg)?;
    }
    Ok(status(&state))
}
