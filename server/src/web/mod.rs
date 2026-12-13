//! Tinker in a browser: the desktop app's own host page (`ui/`) served here, with the
//! agent loop running in the server instead of in Tauri. Switched on with `TENKTS_WEB=1`;
//! without it nothing in this module is reachable and the server behaves exactly as before.
//!
//! The browser runs the unchanged `ui/`: `ui/js/web/tauri-shim.js` stands in for Tauri,
//! turning `invoke` into `POST /v1/host/<command>` and `listen` into one `EventSource` on
//! `/v1/host/events`. So the work here is answering those commands (`command`) and
//! publishing the `agent://…` events the page already knows how to draw (`emit`).
//!
//! With `TENKTS_WEB_ACCOUNTS=node` the accounts are the node's instead (`signin.rs`): each
//! browser signs in there as the desktop app does, and its library and model login are its
//! own session's on the node.
//!
//! Each browser signs in for itself (`auth.rs`) and gets a `Browser` of its own: its
//! library session, its conversations and its events. The session is held here and
//! identified by an HttpOnly cookie, so the page never holds the library's token, as on the
//! desktop. Generated pages are the one thing kept in common, because each is served on an
//! origin of its own and so arrives with no cookie to go by.
//!
//! It is still not a finished web version: one app on screen, no approvals and none of the
//! host tools (no shell, no file system, no connectors). `docs/WEB-DESIGN.md` says what a
//! real one would need, and why this security model would not do for one.

mod gallery;
mod host;
mod signin;
mod widgets;

use crate::{Auth, Libraries, PasswordLimits};
use axum::{
    body::Body,
    extract::{FromRequestParts, Path, State},
    http::{header, request::Parts, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    net::IpAddr,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tenkts_store::{api::AuthUser, Store};
use tokio::sync::broadcast;

/// `ui/`, unless `TENKTS_WEB_UI` says where the host page is.
const DEFAULT_UI: &str = "ui";
/// Room for events while a browser is between reconnections.
const EVENT_BACKLOG: usize = 256;
/// The cookie that says which browser this is. It is the credential: the page never sees
/// it, and never sees the library session token either.
const COOKIE: &str = "tinker_web";
/// The same cookie over https. The `__Host-` prefix means a browser accepts it only with
/// `Secure`, `Path=/` and no `Domain`, and — the point of using it — refuses to let any
/// other host set it. Where this runs on a subdomain of a domain that also serves pages
/// people wrote (`demo.tinker.click` beside `tinker.click/<handle>/<name>`), that is what
/// stops one of those pages planting or overwriting a session here.
const COOKIE_HOST: &str = "__Host-tinker_web";
/// Where a generated app's page is served from, under which each gets a host of its own:
/// `TENKTS_WEB_APP_HOST`, else `widget.<the page's own host>`. Worth setting to a domain
/// of its own, so that nothing a model wrote shares a registrable domain with the library
/// server; `docs/WEB-DESIGN.md` says why.
const APP_HOST_HEADER: &str = "x-tinker-app-host";
/// Generated pages kept before the oldest is dropped. The desktop keeps 16 per task
/// (`src-tauri/src/widgets.rs`); here one map serves every browser.
const KEEP_PAGES: usize = 128;

/// What the whole web side keeps.
pub struct Web {
    pub(crate) auth: Arc<Auth>,
    libraries: Arc<Libraries>,
    /// The limits the API's own sign-in routes use: the pool the password hashes share, so
    /// signing in through the page cannot crowd out signing in through the API, and the
    /// attempts allowed from one address a minute.
    pub(crate) passwords: Arc<PasswordLimits>,
    /// What `TENKTS_WEB_APP_HOST` says, if anything.
    app_host: Option<String>,
    /// The host page's files on disk.
    ui: PathBuf,
    /// Generated pages, newest last. Not per browser: a page is served on an origin of its
    /// own (`<id>.widget.<host>`) and so carries no cookie to say whose it is. The id is a
    /// v4 uuid, which is what keeps one browser from reading another's.
    pub(crate) widgets: Mutex<VecDeque<(String, String)>>,
    /// Every browser that has asked for a token, by its cookie.
    browsers: Mutex<HashMap<String, Arc<Browser>>>,
    /// Where the model comes from. Tinker for the web has no provider of its own.
    pub(crate) node: host::Node,
    /// `TENKTS_WEB_ACCOUNTS=node`: people sign in with their account on the node, not
    /// one of this server's. Their library, their model login and their credit are then
    /// the node's, through a session of their own; no `TENKTS_WEB_NODE_TOKEN` is needed.
    pub(crate) accounts_on_node: bool,
    pub(crate) http: reqwest::Client,
}

/// One browser: what it is signed in as, what it has on screen, and where its events go.
#[derive(Default)]
pub(crate) struct Browser {
    pub(crate) signed: Mutex<Option<Signed>>,
    /// One conversation per task id.
    pub(crate) tasks: Mutex<HashMap<i64, host::Task>>,
    /// Every event this browser listens for, as the JSON line it reads.
    events: Mutex<Option<broadcast::Sender<String>>>,
    /// "Send error reports", as the sign-in card's checkbox left it.
    reports: Mutex<bool>,
}

/// A signed-in account, kept here and never sent to the page.
pub(crate) struct Signed {
    pub token: String,
    pub user: AuthUser,
    pub store: Arc<dyn Store>,
    /// With accounts on the node: the session there, which is also `store`.
    pub node: Option<Arc<tenkts_store::ApiStore>>,
    /// With accounts on the node: the model login the node gave this person, whose key is
    /// their own session, so the node meters and charges them.
    pub login: Option<tenkts_store::api::ModelLogin>,
}

impl Browser {
    /// The channel this browser's events go to, made on first use.
    fn channel(&self) -> broadcast::Sender<String> {
        self.events
            .lock()
            .unwrap()
            .get_or_insert_with(|| broadcast::channel(EVENT_BACKLOG).0)
            .clone()
    }

    /// The library of whoever is signed in here. `signed_out` is the one error
    /// `ui/js/core/api.js` acts on: it signs in and tries the call again.
    pub(crate) fn store(&self) -> Result<Arc<dyn Store>, String> {
        match self.signed.lock().unwrap().as_ref() {
            Some(s) => Ok(s.store.clone()),
            None => Err("signed_out".into()),
        }
    }

    pub(crate) fn user(&self) -> Option<AuthUser> {
        self.signed.lock().unwrap().as_ref().map(|s| s.user.clone())
    }

    /// The session on the node, with accounts there.
    pub(crate) fn node(&self) -> Option<Arc<tenkts_store::ApiStore>> {
        self.signed
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|s| s.node.clone())
    }
}

/// Is `TENKTS_WEB_ACCOUNTS` set to `node`?
fn accounts_on_node() -> anyhow::Result<bool> {
    match std::env::var("TENKTS_WEB_ACCOUNTS")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "" | "local" => Ok(false),
        "node" => Ok(true),
        other => anyhow::bail!("TENKTS_WEB_ACCOUNTS is {other:?}: use local (the default) or node"),
    }
}

/// Is the web version switched on?
pub fn enabled() -> bool {
    std::env::var("TENKTS_WEB").is_ok_and(|v| !v.trim().is_empty() && v.trim() != "0")
}

/// Set it up: find the host page and ask the node for a model. Nobody is signed in yet;
/// every browser does that for itself. Called once, from `crate::router`.
pub fn start(
    auth: &Arc<Auth>,
    libraries: &Arc<Libraries>,
    passwords: Arc<PasswordLimits>,
) -> anyhow::Result<Arc<Web>> {
    let ui = PathBuf::from(
        std::env::var("TENKTS_WEB_UI")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_UI.to_string()),
    );
    if !ui.join("index.html").exists() {
        anyhow::bail!(
            "Tinker for the web cannot find the host page at {}/index.html; \
             run the server from the repository, or set TENKTS_WEB_UI",
            ui.display()
        );
    }
    let app_host = std::env::var("TENKTS_WEB_APP_HOST")
        .ok()
        .map(|v| v.trim().trim_matches('.').to_string())
        .filter(|v| !v.is_empty());
    let on_node = accounts_on_node()?;
    eprintln!(
        "Tinker for the web on, host page from {}{}",
        ui.display(),
        match &app_host {
            Some(host) => format!(", apps on *.{host}"),
            None => String::new(),
        }
    );
    Ok(Arc::new(Web {
        auth: auth.clone(),
        libraries: libraries.clone(),
        passwords,
        app_host,
        ui,
        widgets: Mutex::new(VecDeque::new()),
        browsers: Mutex::new(HashMap::new()),
        node: host::connect(on_node),
        accounts_on_node: on_node,
        http: reqwest::Client::new(),
    }))
}

impl Web {
    /// Open a library for someone who has just signed in.
    pub(crate) fn library(&self, user: &AuthUser) -> Result<Arc<dyn Store>, String> {
        self.libraries.of(user).map_err(|e| e.to_string())
    }

    /// The browser this request comes from. A cookie naming one this process does not know
    /// (it restarted, say) gets a fresh one, signed out, which is what the page expects.
    fn browser(&self, headers: &HeaderMap) -> Arc<Browser> {
        let Some(id) = cookie(headers) else {
            // No cookie yet: a browser that has not asked for a token. It can be answered,
            // but there is nothing to remember about it.
            return Arc::new(Browser::default());
        };
        self.browsers.lock().unwrap().entry(id).or_default().clone()
    }
}

/// The value of our cookie, if the request carries one. Either name: which was set
/// depends on whether the page was served over https.
fn cookie(headers: &HeaderMap) -> Option<String> {
    let all = headers.get(header::COOKIE)?.to_str().ok()?;
    let named = |want: &str| {
        all.split(';')
            .filter_map(|one| one.split_once('='))
            .find(|(name, _)| name.trim() == want)
            .map(|(_, value)| value.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    named(COOKIE_HOST).or_else(|| named(COOKIE))
}

/// Was this request made over https? Taken from the address the server knows it is reached
/// at, falling back to what a reverse proxy says. It decides `Secure`, and with it whether
/// the cookie can take the `__Host-` prefix.
fn secure(web: &Web, headers: &HeaderMap) -> bool {
    if web
        .auth
        .public_address()
        .is_some_and(|url| url.starts_with("https://"))
    {
        return true;
    }
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|p| p.eq_ignore_ascii_case("https"))
}

/// Where the request came from, for the limit on sign-in attempts per address.
struct Caller(Option<IpAddr>);

impl<S: Send + Sync> FromRequestParts<S> for Caller {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(Caller(crate::client_ip(&parts.headers, &parts.extensions)))
    }
}

/// The routes: the commands, the event stream, the generated pages and the host page's own
/// files. Merged into the server's router when this is on.
pub(crate) fn router(web: Arc<Web>) -> Router {
    Router::new()
        .route("/v1/host/events", get(events))
        .route("/v1/host/{command}", post(command))
        .fallback(files)
        .with_state(web)
}

/// One event to this browser's page, as `src-tauri/src/agent/mod.rs` emits it: the task goes
/// into the payload, so the page can drop events for a task it has closed.
pub(crate) fn emit(browser: &Browser, task: i64, event: &str, mut payload: Value) {
    payload["task"] = json!(task);
    let line = json!({ "event": event, "payload": payload }).to_string();
    // No listener yet (the page is still loading) is not an error.
    let _ = browser.channel().send(line);
}

// ------------------------------------------------------------ the event stream

async fn events(State(web): State<Arc<Web>>, headers: HeaderMap) -> Response {
    let rx = web.browser(&headers).channel().subscribe();
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(line) => {
                    return Some((
                        Ok::<_, std::convert::Infallible>(format!("data: {line}\n\n")),
                        rx,
                    ))
                }
                // The page fell behind; the next events still reach it.
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    });
    Response::builder()
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .header("x-accel-buffering", "no")
        .body(Body::from_stream(stream))
        .unwrap()
}

// ------------------------------------------------------------ the commands

/// One command from the page. The reply is the command's own JSON; a refusal is the message
/// as a JSON string, which is what `rawErr()` in `ui/js/core/api.js` reads.
async fn command(
    State(web): State<Arc<Web>>,
    Path(command): Path<String>,
    Caller(from): Caller,
    headers: HeaderMap,
    body: Option<Json<Value>>,
) -> Response {
    let args = match body {
        Some(Json(v)) if v.is_object() => v,
        _ => json!({}),
    };
    // The same ceiling the server's own sign-in routes keep (`limit_password_attempts`).
    // Those routes are not the way in here, so the limit has to be kept here too.
    let guarded = matches!(
        command.as_str(),
        "auth_password" | "web_auth_password" | "forgot_password"
    );
    if guarded && from.is_some_and(|ip| !web.passwords.allow(ip)) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(Value::String(
                "too many attempts; try again in a minute".into(),
            )),
        )
            .into_response();
    }
    // The page's very first call. It is the one that hands out the cookie, so it is
    // answered before a browser is looked up.
    if command == "get_session_token" {
        return hello(&web, &headers);
    }
    let browser = web.browser(&headers);
    match run(&web, &browser, &command, &args).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(Value::String(e))).into_response(),
    }
}

/// `get_session_token`: give this browser a cookie if it has none, and hand the page a
/// string of its own to echo back. That string is deliberately not the cookie — the page
/// should hold nothing that signs it in.
fn hello(web: &Arc<Web>, headers: &HeaderMap) -> Response {
    let known = cookie(headers).filter(|id| web.browsers.lock().unwrap().contains_key(id));
    let page_token = format!("web_{}", uuid::Uuid::new_v4().simple());
    // Where this browser must load generated apps from. The page is told on this call,
    // which is its first and always comes before anything is rendered.
    let app_host = web.app_host.clone().unwrap_or_default();
    let mut set = HeaderMap::new();
    if known.is_none() {
        let id = uuid::Uuid::new_v4().simple().to_string();
        web.browsers
            .lock()
            .unwrap()
            .insert(id.clone(), Arc::default());
        // Lax, not Strict: a link into the page from elsewhere should still find the
        // session. Over https the `__Host-` prefix goes with it, which no other host on
        // the domain can set; without https a browser would refuse that prefix.
        let secure = secure(web, headers);
        let cookie = format!(
            "{}={id}; Path=/; HttpOnly; SameSite=Lax{}",
            if secure { COOKIE_HOST } else { COOKIE },
            if secure { "; Secure" } else { "" }
        );
        if let Ok(value) = axum::http::HeaderValue::from_str(&cookie) {
            set.insert(header::SET_COOKIE, value);
        }
    }
    if let Ok(value) = axum::http::HeaderValue::from_str(&app_host) {
        set.insert(axum::http::HeaderName::from_static(APP_HOST_HEADER), value);
    }
    (set, Json(json!(page_token))).into_response()
}

/// What the web version answers. Everything else is `not_on_web`: the page shows it as an
/// ordinary failure, and the name is logged so it is clear what the next one to add is.
async fn run(
    web: &Arc<Web>,
    browser: &Arc<Browser>,
    command: &str,
    args: &Value,
) -> Result<Value, String> {
    let task = || args["task"].as_i64().unwrap_or_default();
    match command {
        // ---- signing in. These are the commands that work signed out.
        "get_status" => Ok(status(web, browser)),
        "signin_providers" => Ok(json!([])),
        "auth_password" => signin::sign_in(web, browser, args).await.map(|_| status(web, browser)),
        "web_auth_password" => signin::sign_in(web, browser, args).await.map(Value::String),
        "forgot_password" => signin::forgot(web, args).await,
        "sign_out" => signin::sign_out(web, browser).map(|()| status(web, browser)),
        "set_error_reports" => {
            *browser.reports.lock().unwrap() = args["enabled"].as_bool().unwrap_or(false);
            Ok(status(web, browser))
        }
        "check_confirmation" => signin::refresh(web, browser).await.map(|()| status(web, browser)),
        "resend_confirmation" => signin::resend(web, browser).await,
        "report_error" => Ok(Value::Null),
        "get_avatar" => avatar(web, browser).await,
        "set_avatar" => set_avatar(web, browser, args).await,
        // The provider flow belongs to a desktop app: it opens a browser of its own and has
        // the person compare a code across two windows. No providers are offered, so the
        // page never starts one.
        "auth_begin" | "auth_poll" | "auth_cancel" => {
            Err("Tinker for the web signs in with an email and a password.".into())
        }
        // The library is this server's. There is no local mode and no other node to move to.
        "set_app_mode" => Err("Tinker for the web keeps your library on this server.".into()),

        // ---- everything below needs an account
        "get_custom_themes" => browser.store().map(|_| json!([])),
        "get_design_systems" => browser.store().map(|_| json!([])),
        // `skipped`: never ask which design system new apps should follow.
        "get_design_system_choice" => browser
            .store()
            .map(|_| json!({ "selected": null, "skipped": true })),
        "inbox_list" => browser.store().map(|_| json!([])),
        "list_categories" => browser.store().map(|_| json!([])),
        "app_thumb_revs" | "app_thumbs" => browser.store().map(|_| json!([])),
        // With accounts on the node, the gallery is the node's (`gallery.rs`). With this
        // server's own accounts nothing is shared: no gallery, no public themes.
        "public_themes" | "public_design_systems" => browser.store().map(|_| json!([])),
        "list_public_apps" => match browser.node() {
            Some(node) => gallery::list(node, args).await,
            None => browser.store().map(|_| {
                json!({ "apps": [], "next": null, "total": 0, "all": 0, "mine": 0, "designs": [] })
            }),
        },
        "public_app_thumb" => gallery::thumb(gallery::node(browser)?, args).await,
        "list_app_ratings" => match browser.node() {
            Some(node) => gallery::ratings(node, args).await,
            None => browser.store().map(|_| json!([])),
        },
        "rate_public_app" => gallery::rate(gallery::node(browser)?, args).await,
        "open_public_app" => gallery::open(web, browser, args).await,
        "current_app_public" => browser.store().map(|_| json!(false)),
        "current_app_rating" => browser.store().map(|_| Value::Null),
        // The widget runtime asks on every app load. There are no speech models and no
        // SoundFont, so apps speak and listen with whatever the browser itself has.
        "speech_status" => Ok(json!({ "ready": false, "model": null, "models": [] })),
        "voices_status" => Ok(json!({ "ready": false, "voices": [] })),
        "soundfont_current" => Err("no SoundFont in Tinker for the web".into()),
        "browser_visible" => Ok(Value::Null),
        "new_conversation" => {
            browser.tasks.lock().unwrap().remove(&task());
            Ok(Value::Null)
        }

        // ---- the library
        "list_app_briefs" => {
            let limit = args["limit"].as_u64().unwrap_or(1_000_000) as usize;
            blocking(browser, move |s| s.app_briefs(limit)).await
        }
        "get_suggest_data" => {
            let (prompts, apps) = tokio::try_join!(
                blocking(browser, |s| s.recent_prompts(500)),
                blocking(browser, |s| s.app_briefs(1_000_000)),
            )?;
            Ok(json!({ "prompts": prompts, "apps": apps }))
        }
        "list_apps_page" => {
            let query = serde_json::from_value(args["query"].clone())
                .map_err(|e| format!("bad query: {e}"))?;
            blocking(browser, move |s| s.apps_page(&query)).await
        }
        "delete_app" => {
            let id = args["id"].as_i64().ok_or("no app id")?;
            blocking(browser, move |s| s.delete_app(id)).await
        }
        "open_from_cache" => {
            let id = args["id"].as_i64().ok_or("no app id")?;
            host::open_saved(web, browser, task(), id, host::OPENED_SAVED).await
        }

        // ---- a turn
        "send_message" => host::send_message(web, browser, args).await,
        "cancel" => host::cancel(browser, task()),
        "widget_ask" => host::widget_ask(web, browser, args).await,
        "snapshot_taken" => host::snapshot(browser, args).await,

        // Tinker for the web has no model of its own to pick (`host::Node`).
        "login" | "logout" | "set_model" | "set_effort" | "model_context_window"
        | "use_official_login" | "list_models" | "clarifier_login" | "clarifier_logout" => {
            Err(format!(
                "Tinker for the web uses the model of {}. It cannot be changed here.",
                web.node.url
            ))
        }

        other => {
            eprintln!("Tinker for the web: no {other} here (not_on_web)");
            Err("not_on_web".into())
        }
    }
}

/// A call on this browser's library, off the async runtime, as its JSON. SQLite is
/// blocking, and the store is the same code the desktop runs.
async fn blocking<T, F>(browser: &Arc<Browser>, f: F) -> Result<Value, String>
where
    T: serde::Serialize + Send + 'static,
    F: FnOnce(&dyn Store) -> Result<T, tenkts_store::db::Error> + Send + 'static,
{
    let store = browser.store()?;
    let out = tokio::task::spawn_blocking(move || f(store.as_ref()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    serde_json::to_value(out).map_err(|e| e.to_string())
}

/// The person's picture as a `data:` URL, or null for their letters: the node's with
/// accounts on the node, else this server's.
async fn avatar(web: &Arc<Web>, browser: &Arc<Browser>) -> Result<Value, String> {
    use base64::Engine;
    let Some(user) = browser.user() else {
        return Ok(Value::Null);
    };
    let node = browser.node();
    let auth = web.auth.clone();
    let picture = tokio::task::spawn_blocking(move || match node {
        Some(node) => node.avatar().map_err(|e| e.to_string()),
        None => auth.avatar(&user.id),
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(picture.map_or(Value::Null, |(mime, bytes)| {
        json!(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
    }))
}

/// Set the person's picture from a `data:` URL, or with null remove it.
async fn set_avatar(web: &Arc<Web>, browser: &Arc<Browser>, args: &Value) -> Result<Value, String> {
    use base64::Engine;
    let Some(user) = browser.user() else {
        return Err("Sign in to give your account a picture.".into());
    };
    let picture = match args["picture"].as_str() {
        None => None,
        Some(url) => {
            let data = url
                .split_once(";base64,")
                .filter(|(head, _)| head.starts_with("data:image/"))
                .map(|(_, d)| d)
                .ok_or("The picture could not be read.")?;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(data)
                .map_err(|_| "The picture could not be read.")?;
            let mime = crate::auth::avatar::picture_kind(&bytes)
                .ok_or("The picture must be a PNG, JPEG or WebP image.")?;
            Some((mime, bytes))
        }
    };
    let node = browser.node();
    let auth = web.auth.clone();
    tokio::task::spawn_blocking(move || match (node, picture) {
        (Some(node), Some((mime, bytes))) => node.set_avatar(mime, &bytes).map_err(|e| e.to_string()),
        (Some(node), None) => node.remove_avatar().map_err(|e| e.to_string()),
        (None, Some((_, bytes))) => auth.set_avatar(&user.id, &bytes),
        (None, None) => auth.remove_avatar(&user.id),
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(Value::Null)
}

/// What the page needs to know about its host. The desktop's `Status`
/// (`src-tauri/src/commands/mod.rs`) with the web's answers: sign-in is always required, the
/// model is the node's, so `/model-login` and `/model` have nothing to do, and the role is
/// reported as `user` whatever the account really is, that being the one role whose menus
/// leave out exactly what the web version has not got (the Model menu, the Tools menu and
/// the debug window).
fn status(web: &Arc<Web>, browser: &Arc<Browser>) -> Value {
    let user = browser.user();
    let unconfirmed = match browser.node() {
        Some(node) => node.awaits_confirmation(),
        None => user
            .as_ref()
            .is_some_and(|u| web.auth.awaits_verification(&u.id)),
    };
    let login = host::login(web, browser);
    let mail = if web.accounts_on_node {
        web.node.mail
    } else {
        web.auth.mails_resets()
    };
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "provider": login.as_ref().map(|l| l.provider.clone()),
        "provider_label": login.as_ref().map(|l| l.name.clone()),
        "model": login.as_ref().map(|l| l.model.clone()).unwrap_or_default(),
        "base_url": null,
        "effort": "high",
        "multitask": false,
        "auto_fix": true,
        "coach": false,
        "coach_ask": false,
        "coach_clarifier": false,
        "stub_app_images": false,
        "ratings": false,
        "chat": false,
        "mail": mail,
        "error_reports": *browser.reports.lock().unwrap(),
        "inbox_check_minutes": 10,
        "web_image_kb": 75,
        "language": null,
        "logged_in": user.is_some(),
        // No account, or no model login from the node, means nothing can be built.
        "ready": user.is_some() && login.is_some() && !unconfirmed,
        "busy": false,
        "providers": [],
        "default_max_steps": tinker_core::agent::MAX_STEPS,
        "official_login": true,
        "own_login": false,
        "model_from_server": true,
        "unconfirmed": unconfirmed,
        "own_clarifier": null,
        "clarifier_model": null,
        "config_path": "",
        "storage": "api",
        "storage_location": (if web.accounts_on_node { web.node.url.as_str() } else { "this server" }),
        "api_url": null,
        "auth": {
            "required": true,
            "signed_in": user.is_some(),
            "user": user,
            "providers": [],
        },
        "offline": false,
        "has_account": browser.signed.lock().unwrap().is_some(),
        "me": user.as_ref().map(|u| json!({ "name": u.name, "email": u.email })),
        "role": "user",
    })
}

// ------------------------------------------------------------ the host page's files

/// `ui/` as it is: plain HTML, CSS and JS with no build step, the same files the desktop app
/// loads. Also the generated pages, which arrive on a host of their own
/// (`<id>.widget.<host>`) and so are told apart by the `Host` header, not by their path.
async fn files(State(web): State<Arc<Web>>, headers: HeaderMap, uri: axum::http::Uri) -> Response {
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default();
    if let Some(id) = widgets::id_of_host(host, web.app_host.as_deref()) {
        return widgets::page(&web, id);
    }
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    // Only inside `ui/`: no absolute paths, no climbing out, no Windows drive letters.
    if path
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == ".." || part.contains(':'))
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    match tokio::fs::read(web.ui.join(path)).await {
        Ok(bytes) => (
            [(header::CONTENT_TYPE, content_type(path))],
            // The page is edited while it runs; nothing here is worth caching.
            [(header::CACHE_CONTROL, "no-store")],
            bytes,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// The types `ui/` actually holds.
fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "ttf" => "font/ttf",
        "txt" => "text/plain; charset=utf-8",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}
