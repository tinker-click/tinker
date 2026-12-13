//! The HTTP side of `tenkts-server`: wraps any `Store` in the API described in
//! `tenkts_store::api`, one library per signed-in person. The library is the same code the desktop app runs in
//! local mode, so both behave identically.

use axum::{
    body::Bytes,
    extract::{ConnectInfo, DefaultBodyLimit, Path, Query, RawQuery, Request, State},
    http::{header, Extensions, HeaderMap, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
    Extension, Form, Json, Router,
};
use base64::Engine;
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tenkts_store::{
    api::{
        dispatch, AuthUser, DispatchError, Health, PasswordRequest, PollRequest, Reply, Role,
        Session, SignInPoll, StartRequest, WireError, FILE_HEADER, PROTOCOL,
    },
    files::{check_upload, check_upload_type, NewVFile, ADDED_BY_USER, MAX_BYTES},
    PublicQuery, SqliteStore, Store,
};
use tokio::sync::Semaphore;

mod account;
mod admin_invites;
pub mod auth;
mod billing_pages;
pub mod clarifier_proxy;
mod confirm_mail;
mod gallery;
mod group_mail;
mod groups;
mod link_pages;
pub mod llm_proxy;
pub mod mail;
pub mod paddle;
mod store_routes;
pub mod stores;
/// The web demo (`TENKTS_WEB`): see `web/mod.rs`.
mod web;
pub use auth::{
    Allow, AppleKey, Auth, Clarifier, ClarifierCall, ClarifierChange, ClarifierLogin, ErrorReport,
    ModelLogin, ModelLoginChange, Profile, Provider, CLARIFIER_ENDPOINT, CLARIFIER_MODEL,
    DEFAULT_MAX_LIBRARY, NEEDS_NAME,
};

pub use store_routes::{google_sweep, start_store_sweeps};

/// The libraries of the people who use the server: all in one SQLite file, each
/// person's rows marked with their id. Nobody can reach another person's library.
pub struct Libraries {
    base: SqliteStore,
    cache: Mutex<HashMap<String, Arc<dyn Store>>>,
}

/// The server's only database, inside the data folder: the accounts, the sessions, the
/// ratings, the error reports and every person's library.
pub const DATABASE_FILE: &str = "tinker.sqlite";

/// `<data>/tinker.sqlite`. A data folder from before the single database (it has
/// `accounts.sqlite`, `users/` or `library.sqlite` and no `tinker.sqlite`) is refused:
/// opening a new empty database would lock everyone out of their accounts and libraries.
/// `tools/migrate_to_single_db.py` moves them in.
pub fn database_file(data: &std::path::Path) -> anyhow::Result<PathBuf> {
    let file = data.join(DATABASE_FILE);
    let old = ["accounts.sqlite", "users", "library.sqlite"]
        .iter()
        .any(|n| data.join(n).exists());
    if !file.exists() && old {
        anyhow::bail!(
            "{} has the accounts and libraries of an older server but no {DATABASE_FILE}:              stop the server and run tools/migrate_to_single_db.py --data {} first",
            data.display(),
            data.display()
        );
    }
    Ok(file)
}

impl Libraries {
    fn new(base: SqliteStore) -> Self {
        Libraries {
            base,
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// The libraries of everyone in `file` (see `database_file`).
    pub fn in_folder(file: PathBuf) -> anyhow::Result<Self> {
        Ok(Self::new(SqliteStore::open(file)?))
    }

    /// Throwaway libraries in memory, in one database like the real ones (tests).
    pub fn in_memory() -> Self {
        Self::new(SqliteStore::in_memory())
    }

    pub fn of(&self, user: &AuthUser) -> anyhow::Result<Arc<dyn Store>> {
        let mut cache = self.cache.lock().unwrap();
        if let Some(s) = cache.get(&user.id) {
            return Ok(s.clone());
        }
        let store: Arc<dyn Store> = Arc::new(self.base.for_owner(&user.id)?);
        cache.insert(user.id.clone(), store.clone());
        Ok(store)
    }

    /// Drop a deleted account's library from the cache.
    fn forget(&self, user: &str) {
        self.cache.lock().unwrap().remove(user);
    }

    /// The file itself, for what reads across owners (see `gallery`).
    fn everyone(&self) -> &SqliteStore {
        &self.base
    }

    /// How much this person's library holds, in bytes (`SqliteStore::bytes_of`).
    fn bytes_of(&self, user: &str) -> anyhow::Result<u64> {
        Ok(self.base.bytes_of(user)?)
    }
}

#[derive(Clone)]
struct App {
    auth: Arc<Auth>,
    libraries: Arc<Libraries>,
    gallery: Arc<gallery::Gallery>,
    passwords: Arc<PasswordLimits>,
    /// The clarifier proxy's limits and pauses (`clarifier_proxy`).
    clarifier: Arc<clarifier_proxy::Proxy>,
}

/// Attempts at a password a minute from one address, signing in and registering together.
const PASSWORD_ATTEMPTS: u32 = 30;
/// How long an attempt waits for its turn to be hashed.
const PASSWORD_WAIT: Duration = Duration::from_secs(10);
const PASSWORD_BODY: usize = 16 * 1024;

/// What keeps the checking of passwords from taking the server down: a hash takes about
/// 19 MB and a moment of a thread, whether or not the account exists, and anyone can ask.
pub(crate) struct PasswordLimits {
    /// One per CPU: the other requests share the pool of threads the hashes run on.
    pub(crate) hashing: Arc<Semaphore>,
    /// Where the attempts per address are counted (`Auth::count_password_attempt`): in
    /// the database, so the limit holds across every server process on it.
    auth: Arc<Auth>,
}

impl PasswordLimits {
    fn new(auth: Arc<Auth>) -> Self {
        let cpus = std::thread::available_parallelism().map_or(2, |n| n.get());
        PasswordLimits {
            hashing: Arc::new(Semaphore::new(cpus.max(2))),
            auth,
        }
    }

    /// Count an attempt from `ip`; false when it is over the limit.
    fn allow(&self, ip: IpAddr) -> bool {
        self.auth
            .count_password_attempt(&ip.to_string(), PASSWORD_ATTEMPTS, 60)
    }
}

/// Where a request comes from. Behind a trusted proxy that is the last address in
/// `X-Forwarded-For`, the one the proxy itself saw; a client can only add to the ones before it.
/// A proxy is trusted when it connects from this machine, or from one of the networks in
/// `TENKTS_SERVER_TRUSTED_PROXIES` (e.g. the container network nginx runs in).
fn client_ip(headers: &HeaderMap, extensions: &Extensions) -> Option<IpAddr> {
    client_ip_with(headers, extensions, trusted_proxies())
}

/// `TENKTS_SERVER_TRUSTED_PROXIES`: networks, comma separated (`10.0.0.0/8,fd00::/8`, or bare
/// addresses), whose connections may say who they forward. Read once; one that cannot be
/// read is left out, and said so.
fn trusted_proxies() -> &'static [(IpAddr, u8)] {
    static TRUSTED: OnceLock<Vec<(IpAddr, u8)>> = OnceLock::new();
    TRUSTED.get_or_init(|| {
        let list = std::env::var("TENKTS_SERVER_TRUSTED_PROXIES").unwrap_or_default();
        parse_networks(&list)
            .into_iter()
            .filter_map(|n| {
                n.map_err(|bad| eprintln!("TENKTS_SERVER_TRUSTED_PROXIES: cannot read {bad:?}"))
                    .ok()
            })
            .collect()
    })
}

fn parse_networks(list: &str) -> Vec<Result<(IpAddr, u8), String>> {
    list.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let (addr, bits) = s.split_once('/').unwrap_or((s, ""));
            let addr: IpAddr = addr.trim().parse().map_err(|_| s.to_string())?;
            let max = if addr.is_ipv4() { 32 } else { 128 };
            let bits = if bits.is_empty() {
                max
            } else {
                bits.trim().parse::<u8>().ok().filter(|b| *b <= max).ok_or(s.to_string())?
            };
            Ok((addr, bits))
        })
        .collect()
}

fn in_network(ip: IpAddr, (net, bits): (IpAddr, u8)) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    };
    match (ip, net) {
        (IpAddr::V4(a), IpAddr::V4(n)) => {
            let mask = u32::MAX.checked_shl(32 - bits as u32).unwrap_or(0);
            u32::from(a) & mask == u32::from(n) & mask
        }
        (IpAddr::V6(a), IpAddr::V6(n)) => {
            let mask = u128::MAX.checked_shl(128 - bits as u32).unwrap_or(0);
            u128::from(a) & mask == u128::from(n) & mask
        }
        _ => false,
    }
}

fn client_ip_with(
    headers: &HeaderMap,
    extensions: &Extensions,
    trusted: &[(IpAddr, u8)],
) -> Option<IpAddr> {
    let peer = extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip());
    let proxy = |p: IpAddr| p.is_loopback() || trusted.iter().any(|n| in_network(p, *n));
    let ip = if peer.is_some_and(|p| !proxy(p)) {
        peer
    } else {
        headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit(',').next())
            .and_then(|v| v.trim().parse().ok())
            .or(peer)
    };
    ip.map(one_network)
}

/// One subscriber's IPv6 addresses are a whole /64, so a limit per address counts that.
fn one_network(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6((u128::from(v6) & !0u128 << 64).into()),
        },
    }
}

async fn limit_password_attempts(State(app): State<App>, req: Request, next: Next) -> Response {
    if client_ip(req.headers(), req.extensions()).is_some_and(|ip| !app.passwords.allow(ip)) {
        return too_many_attempts();
    }
    next.run(req).await
}

fn too_many_attempts() -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        "too many attempts; try again in a minute",
    )
        .into_response()
}

/// The library of the person making the request (set by `authorize`).
#[derive(Clone)]
struct Mine(Arc<dyn Store>);

/// The API. Everything but `health` and the sign-in endpoints needs the
/// session token of someone who signed in, and works on their library only.
pub fn router(auth: Arc<Auth>, libraries: Arc<Libraries>) -> Router {
    let passwords = Arc::new(PasswordLimits::new(auth.clone()));
    // Tinker for the web, when `TENKTS_WEB` asks for it: the desktop's host page served to
    // a browser, with the agent loop running here (`web/mod.rs`). Set up before the state
    // takes the accounts and the libraries, since it needs both, and given the same pool
    // the sign-in routes hash passwords in. If it cannot start, the server still serves
    // the API.
    let web = web::enabled()
        .then(|| web::start(&auth, &libraries, passwords.clone()))
        .transpose()
        .unwrap_or_else(|e| {
            eprintln!("Tinker for the web is off: {e}");
            None
        });
    let app = App {
        auth,
        libraries,
        gallery: Arc::default(),
        passwords,
        clarifier: Arc::default(),
    };
    let protected = Router::new()
        .route(
            "/v1/rpc/{method}",
            post(rpc).layer(DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route(
            "/v1/files",
            post(file_put).layer(DefaultBodyLimit::max(MAX_BYTES as usize + 1024 * 1024)),
        )
        .route("/v1/files/{id}/data", get(file_data))
        .route("/v1/export", get(export))
        .route(
            "/v1/merge",
            post(merge).layer(DefaultBodyLimit::max(2 * 1024 * 1024 * 1024)),
        )
        .merge(
            Router::new()
                .route(
                    "/v1/public/apps/{owner}/{id}/ratings",
                    get(app_ratings).put(rate_app).delete(unrate_app),
                )
                .route_layer(middleware::from_fn_with_state(app.clone(), ratings_on)),
        )
        .route("/v1/public/themes", get(public_themes))
        .route("/v1/public/themes/{id}", get(public_theme))
        .route("/v1/public/design-systems", get(public_design_systems))
        .route("/v1/public/design-systems/{id}", get(public_design_system))
        .route("/v1/site/me", get(site_me))
        .route("/v1/site/handle", put(site_set_handle))
        .route(
            "/v1/site/apps/{slug}",
            put(site_publish)
                .delete(site_unpublish)
                .layer(DefaultBodyLimit::max(auth::site::MAX_HTML + 64 * 1024)),
        )
        // Pictures of published pages, uploaded before the page that shows them.
        .route("/v1/site/files/missing", post(site_files_missing))
        .route(
            "/v1/site/files/{sha}",
            put(site_file_put)
                .layer(DefaultBodyLimit::max(auth::site_files::MAX_FILE + 64 * 1024)),
        )
        // The old engine's owner calls, from apps older than shared data on GUN.
        .route(
            "/v1/site/apps/{slug}/shared",
            get(old_shared_owner).post(old_shared_owner),
        )
        .route(
            "/v1/inbox/send",
            post(inbox_send).layer(DefaultBodyLimit::max(64 * 1024)),
        )
        .route(
            "/v1/mail/send",
            post(mail_send).layer(DefaultBodyLimit::max(64 * 1024)),
        )
        .route("/v1/gun/key", get(gun_my_keys).put(gun_set_keys))
        .route("/v1/gun/pair", get(gun_my_pair))
        .route("/v1/gun/keys", get(gun_lookup))
        .route("/v1/gun/spaces", post(gun_keep))
        .route("/v1/inbox", get(inbox_list))
        .route("/v1/inbox/{id}", get(inbox_app).delete(inbox_remove))
        .route("/v1/inbox/{id}/thumb", get(inbox_thumb))
        .merge(groups::routes())
        .merge(admin_invites::routes())
        .route("/v1/auth/me", get(me))
        .route("/v1/model-login", get(model_login))
        .route("/v1/clarifier-login", get(clarifier_login))
        // The app's clarifier calls, sent on to TypeSafe with the server's key.
        .route(
            "/v1/clarifier/v1/systemone",
            post(clarifier_call).layer(DefaultBodyLimit::max(clarifier_proxy::MAX_BODY)),
        )
        .route("/v1/billing", get(billing_pages::summary))
        .route("/v1/account", delete(account::delete))
        .route("/v1/account/usage", get(account::usage))
        .route("/v1/account/data", get(account::data))
        .route("/v1/account/library", get(account::library))
        .route(
            "/v1/account/avatar",
            get(account::avatar)
                .put(account::set_avatar)
                .delete(account::remove_avatar)
                .layer(DefaultBodyLimit::max(auth::avatar::MAX_AVATAR + 1024)),
        )
        .route("/v1/billing/link", post(billing_pages::link))
        // In-app purchases in the mobile apps, checked with the store (`store_routes`).
        .route(
            "/v1/billing/apple",
            post(store_routes::apple).layer(DefaultBodyLimit::max(4 * 1024)),
        )
        .route(
            "/v1/billing/google",
            post(store_routes::google).layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route("/v1/auth/logout", post(logout))
        .route("/v1/auth/resend-confirmation", post(resend_confirmation))
        .route_layer(middleware::from_fn_with_state(app.clone(), authorize));
    // Reading public apps also works without signing in, but then only for the apps
    // their owner marked `anon_readable`; a token that is sent must still be valid.
    let readable = Router::new()
        .route("/v1/public/apps", get(public_apps))
        .route("/v1/public/apps/{owner}/{id}", get(public_app))
        .route("/v1/public/apps/{owner}/{id}/thumb", get(public_thumb))
        .route("/v1/public/apps/{owner}/{id}/info", get(public_app_info))
        .route(
            "/v1/errors",
            post(report_error).layer(DefaultBodyLimit::max(64 * 1024)),
        )
        .route(
            "/v1/feedback",
            post(send_feedback).layer(DefaultBodyLimit::max(64 * 1024)),
        )
        .route_layer(middleware::from_fn_with_state(
            app.clone(),
            authorize_optional,
        ));
    let passwords = Router::new()
        .route(
            "/v1/auth/register",
            post(auth_register).layer(DefaultBodyLimit::max(PASSWORD_BODY)),
        )
        .route(
            "/v1/auth/password",
            post(auth_password).layer(DefaultBodyLimit::max(PASSWORD_BODY)),
        )
        .route(
            "/v1/auth/forgot",
            post(auth_forgot).layer(DefaultBodyLimit::max(PASSWORD_BODY)),
        )
        .route(
            "/v1/auth/reset-password",
            post(reset_submit).layer(DefaultBodyLimit::max(PASSWORD_BODY)),
        )
        // Starting a sign-in needs no account and is kept for ten minutes: counted with them.
        .route(
            "/v1/auth/start",
            post(auth_start).layer(DefaultBodyLimit::max(PASSWORD_BODY)),
        )
        .route_layer(middleware::from_fn_with_state(
            app.clone(),
            limit_password_attempts,
        ));
    let api = Router::new()
        .route("/v1/health", get(health))
        .route("/v1/site/{handle}/{slug}", get(site_page))
        .route("/v1/site/{handle}/{slug}/files/{sha}", get(site_file))
        .route(
            "/v1/site/{handle}/{slug}/shared",
            get(old_shared_visitor).post(old_shared_visitor),
        )
        .route("/v1/auth/poll", post(auth_poll))
        .route(
            "/v1/auth/callback/{provider}",
            get(auth_callback).post(auth_callback_posted),
        )
        .route("/v1/auth/confirm", post(auth_confirm))
        .route("/v1/auth/verify", get(verify_page).post(verify_confirm))
        .route("/v1/auth/reset", get(reset_page))
        .route("/v1/admin/errors", get(error_log))
        // Signed by Paddle, not by a person (`auth::billing`).
        .route(
            "/v1/paddle/webhook",
            post(paddle_webhook).layer(DefaultBodyLimit::max(1024 * 1024)),
        )
        // Refunds from the App Store and Google Play (`store_routes`): neither is believed
        // without asking the store.
        .route(
            "/v1/apple/notifications",
            post(store_routes::apple_notification).layer(DefaultBodyLimit::max(256 * 1024)),
        )
        .route(
            "/v1/google/notifications",
            post(store_routes::google_notification).layer(DefaultBodyLimit::max(64 * 1024)),
        )
        // The billing pages, signed in by the link the app opens (`billing_pages`).
        .route("/billing", get(billing_pages::page_get))
        .route(
            "/billing/buy",
            post(billing_pages::buy).layer(DefaultBodyLimit::max(4 * 1024)),
        )
        .route(
            "/billing/change",
            post(billing_pages::change).layer(DefaultBodyLimit::max(4 * 1024)),
        )
        .route("/billing/portal", get(billing_pages::portal))
        .route("/pay", get(billing_pages::pay))
        .route("/pay/done", get(billing_pages::done))
        // Signs in by itself: the Anthropic wire sends its token in `x-api-key`.
        .route(
            "/v1/llm/{*rest}",
            get(llm_call)
                .post(llm_call)
                .layer(DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .merge(passwords)
        .merge(readable)
        .merge(protected)
        .layer(middleware::from_fn(record_failures))
        .with_state(app);
    // Last: the web routes bring their own state, and the fallback serves `ui/`.
    match web {
        Some(web) => api.merge(web::router(web)),
        None => api,
    }
}

// ------------------------------------------------------------ the server's own errors

/// Where the server's own errors go: a thread that keeps them in the database (the same
/// table as the desktop app's reports), one at a time and in order. Never on the
/// caller's thread: it may be holding the database (a Paddle event is applied inside
/// one transaction), and the lock is not reentrant, so keeping the report there would
/// wait forever, and every request after it with it.
static SINK: OnceLock<std::sync::mpsc::Sender<auth::ErrorReport>> = OnceLock::new();
/// When each message was last kept, so a failure that repeats is kept once a minute.
static RECENT: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);
const REPEAT_AFTER: Duration = Duration::from_secs(60);

/// From now on keep the server's own errors (panics, failed requests, and what
/// `report_server_error` is given) in the database.
pub fn install_error_reporting(auth: Arc<Auth>) {
    if SINK.get().is_some() {
        return;
    }
    let (send, reports) = std::sync::mpsc::channel::<auth::ErrorReport>();
    if SINK.set(send).is_err() {
        return;
    }
    std::thread::spawn(move || {
        for report in reports {
            if let Err(e) = auth.record_error(None, &report) {
                eprintln!("cannot save an error report: {e}");
            }
        }
    });
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        previous(info);
        let place = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic".into());
        let stack = std::backtrace::Backtrace::force_capture().to_string();
        // On its own thread: the panic may have happened while the database was in use.
        std::thread::spawn(move || {
            keep_error("panic", &format!("{message} ({place})"), &stack, "")
        });
    }));
}

/// Keep an error in the database (and print it). It is written shortly after, by the
/// thread `SINK` feeds, so this never waits for the database.
pub fn report_server_error(kind: &str, message: &str, context: &str) {
    eprintln!("error ({kind}): {message} {context}");
    keep_error(kind, message, "", context);
}

fn keep_error(kind: &str, message: &str, stack: &str, context: &str) {
    let Some(sink) = SINK.get() else { return };
    {
        let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
        let recent = recent.get_or_insert_with(HashMap::new);
        let key = format!(
            "{kind}
{message}
{context}"
        );
        let now = Instant::now();
        if recent
            .get(&key)
            .is_some_and(|t| now.duration_since(*t) < REPEAT_AFTER)
        {
            return;
        }
        if recent.len() > 1000 {
            recent.retain(|_, t| now.duration_since(*t) < REPEAT_AFTER);
        }
        recent.insert(key, now);
    }
    let report = auth::ErrorReport {
        kind: kind.into(),
        message: message.into(),
        stack: stack.into(),
        context: context.into(),
        app_version: env!("CARGO_PKG_VERSION").into(),
        os: format!("server {}", std::env::consts::OS),
    };
    let _ = sink.send(report);
}

/// What went wrong in a 500 response, for the error report.
#[derive(Clone)]
struct Failure(String);

fn failure(message: String) -> Response {
    let mut r = (StatusCode::INTERNAL_SERVER_ERROR, message.clone()).into_response();
    r.extensions_mut().insert(Failure(message));
    r
}

/// Keep every answer of 500 or more. (Not the reports themselves: that would
/// loop. Only the path is kept; the query can hold sign-in codes.)
async fn record_failures(req: Request, next: Next) -> Response {
    let route = format!("{} {}", req.method(), req.uri().path());
    let resp = next.run(req).await;
    if resp.status().is_server_error() && !route.ends_with("/v1/errors") {
        let message = resp
            .extensions()
            .get::<Failure>()
            .map_or_else(|| resp.status().to_string(), |f| f.0.clone());
        let route = route.clone();
        // The database write must not hold up the answer.
        tokio::task::spawn_blocking(move || keep_error("server", &message, "", &route));
    }
    resp
}

fn bearer(headers: &HeaderMap) -> &str {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("")
}

/// Like `authorize`, but a request without a token goes on as an anonymous one
/// (no `AuthUser` extension) instead of being refused.
async fn authorize_optional(State(app): State<App>, req: Request, next: Next) -> Response {
    if bearer(req.headers()).is_empty() {
        return next.run(req).await;
    }
    authorize(State(app), req, next).await
}

async fn authorize(State(app): State<App>, mut req: Request, next: Next) -> Response {
    let token = bearer(req.headers()).to_string();
    let version = header_text(req.headers(), tenkts_store::api::CLIENT_VERSION_HEADER);
    let os = header_text(req.headers(), tenkts_store::api::CLIENT_OS_HEADER);
    let found = tokio::task::spawn_blocking(move || {
        let user = app.auth.user_for_token(&token)?;
        app.auth.note_client(&token, &version, &os);
        let store = app
            .libraries
            .of(&user)
            .map_err(|e| {
                report_server_error("server", &format!("cannot open a library: {e}"), "sign-in")
            })
            .ok()?;
        Some((user, store))
    })
    .await
    .ok()
    .flatten();
    match found {
        Some((user, store)) => {
            req.extensions_mut().insert(Mine(store));
            req.extensions_mut().insert(user);
            next.run(req).await
        }
        None => (StatusCode::UNAUTHORIZED, "not signed in").into_response(),
    }
}

/// Apps marked public, yours included (flagged `mine`). Without signing in: only the ones
/// marked `anon_readable`. With `limit`, one page of those that fit the query (`PublicPage`);
/// without, all of them, newest first, as the apps that do not ask for pages expect.
async fn public_apps(
    State(app): State<App>,
    me: Option<Extension<AuthUser>>,
    Query(query): Query<PublicQuery>,
) -> Response {
    let me = me.map(|Extension(u)| u);
    let list = blocking(move || {
        let viewer = gallery::Viewer::new(me.as_ref(), app.auth.ratings_enabled());
        if query.limit.is_some() {
            Json(app.gallery.page(&app.auth, &app.libraries, &viewer, &query)).into_response()
        } else {
            Json(app.gallery.whole(&app.auth, &app.libraries, &viewer)).into_response()
        }
    })
    .await;
    list.unwrap_or_else(|r| r)
}

/// What the gallery says about one public app, without its HTML: for the screens that
/// show who made an app or its stars. A private app answers 404.
async fn public_app_info(
    State(app): State<App>,
    me: Option<Extension<AuthUser>>,
    Path((owner, id)): Path<(String, i64)>,
) -> Response {
    let me = me.map(|Extension(u)| u);
    let found = blocking(move || {
        let viewer = gallery::Viewer::new(me.as_ref(), app.auth.ratings_enabled());
        app.gallery
            .one(&app.auth, &app.libraries, &viewer, &owner, id)
    })
    .await;
    match found {
        Ok(Some(a)) => Json(a).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(r) => r,
    }
}

/// Custom themes other people made public (`"public": true` in their
/// `custom_themes` meta entry, see the desktop's `commands/themes.rs`), with the
/// owner's name. Each gets an id of its own, `public-<owner hash>-<slug>`, so
/// two people's themes of the same name never clash.
async fn public_themes(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Query(q): Query<BriefQuery>,
) -> Response {
    public_list(app, me, gallery::THEMES, q.brief).await
}

/// One theme someone else made public, with its logo. 404 when it is not.
async fn public_theme(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Response {
    public_one(app, me, gallery::THEMES, id).await
}

/// Design systems other people made public (`"public": true` in their
/// `design_systems` meta entry, see `tinker_core::design`), the same way. With `brief`,
/// without their guides, which are long; `public_design_system` has the rest.
async fn public_design_systems(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Query(q): Query<BriefQuery>,
) -> Response {
    public_list(app, me, gallery::DESIGN_SYSTEMS, q.brief).await
}

async fn public_list(
    app: App,
    me: AuthUser,
    kind: &'static gallery::SharedKind,
    brief: bool,
) -> Response {
    let list = blocking(move || {
        let shared = app.gallery.shared(&app.auth, &app.libraries, kind);
        let mine = |e: &&gallery::SharedEntry| e.owner != me.id;
        let out: Vec<Value> = shared
            .iter()
            .filter(mine)
            .map(|e| {
                let mut entry = e.entry.clone();
                if brief {
                    if let Some(o) = entry.as_object_mut() {
                        o.remove(kind.heavy);
                    }
                }
                entry
            })
            .collect();
        out
    })
    .await;
    match list {
        Ok(v) => Json(v).into_response(),
        Err(r) => r,
    }
}

/// One design system someone else made public, with its guide. 404 when it is not.
async fn public_design_system(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Response {
    public_one(app, me, gallery::DESIGN_SYSTEMS, id).await
}

async fn public_one(
    app: App,
    me: AuthUser,
    kind: &'static gallery::SharedKind,
    id: String,
) -> Response {
    let found = blocking(move || {
        let shared = app.gallery.shared(&app.auth, &app.libraries, kind);
        let hit = shared
            .iter()
            .find(|e| e.owner != me.id && e.entry["id"] == id.as_str());
        hit.map(|e| e.entry.clone())
    })
    .await;
    match found {
        Ok(Some(v)) => Json(v).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct BriefQuery {
    #[serde(default)]
    brief: bool,
}

#[derive(Deserialize)]
struct InboxQuery {
    pictures: Option<bool>,
}

/// May this request read the app? It must be public; without signing in it must
/// also be marked `anon_readable`.
fn readable(store: &dyn Store, id: i64, anonymous: bool) -> bool {
    store.app_public(id).unwrap_or(false)
        && (!anonymous || store.app_anon_readable(id).unwrap_or(false))
}

/// One public app (read only). A private app answers 404, the
/// same as one that does not exist.
async fn public_app(
    State(app): State<App>,
    me: Option<Extension<AuthUser>>,
    Path((owner, id)): Path<(String, i64)>,
) -> Response {
    let anonymous = me.is_none();
    let found = blocking(move || {
        let owner = app.auth.active_user(&owner)?;
        let store = app.libraries.of(&owner).ok()?;
        if !readable(&*store, id, anonymous) {
            return None;
        }
        store.get(id).ok().flatten()
    })
    .await;
    match found {
        Ok(Some(a)) => Json(a).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(r) => r,
    }
}

/// The picture of one public app (an image data URL as plain text); 404 when private or missing.
async fn public_thumb(
    State(app): State<App>,
    me: Option<Extension<AuthUser>>,
    Path((owner, id)): Path<(String, i64)>,
) -> Response {
    let anonymous = me.is_none();
    let found = blocking(move || {
        let owner = app.auth.active_user(&owner)?;
        let store = app.libraries.of(&owner).ok()?;
        if !readable(&*store, id, anonymous) {
            return None;
        }
        store.app_thumb(id).ok().flatten()
    })
    .await;
    match found {
        Ok(Some(t)) => ([(header::CACHE_CONTROL, "private, max-age=86400")], t).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(r) => r,
    }
}

/// Is this a public app of an active person? `Some(true)` when it is yours.
fn public_target(app: &App, owner: &str, id: i64, me: &AuthUser) -> Option<bool> {
    let owner = app.auth.active_user(owner)?;
    let store = app.libraries.of(&owner).ok()?;
    store
        .app_public(id)
        .unwrap_or(false)
        .then_some(owner.id == me.id)
}

/// With ratings turned off for the server (`tinker-cli capabilities off ratings`),
/// their endpoints are not there.
async fn ratings_on(State(app): State<App>, req: Request, next: Next) -> Response {
    if app.auth.ratings_enabled() {
        next.run(req).await
    } else {
        (
            StatusCode::NOT_FOUND,
            "Ratings are turned off on this server.",
        )
            .into_response()
    }
}

/// The ratings and comments of one public app.
async fn app_ratings(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path((owner, id)): Path<(String, i64)>,
) -> Response {
    let found = blocking(move || {
        public_target(&app, &owner, id, &me)?;
        Some(app.auth.ratings_of(&owner, id, &me.id))
    })
    .await;
    match found {
        Ok(Some(v)) => Json(v).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct RateRequest {
    stars: i64,
    #[serde(default)]
    comment: String,
}

/// Rate a public app (again to change your rating). Not your own.
async fn rate_app(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path((owner, id)): Path<(String, i64)>,
    Json(req): Json<RateRequest>,
) -> Response {
    let done = blocking(move || match public_target(&app, &owner, id, &me) {
        None => StatusCode::NOT_FOUND.into_response(),
        Some(true) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            "You cannot rate your own app.",
        )
            .into_response(),
        Some(false) => match app.auth.rate(&owner, id, &me.id, req.stars, &req.comment) {
            Ok(()) => {
                app.gallery.touched(&owner);
                StatusCode::NO_CONTENT.into_response()
            }
            Err(e) => (StatusCode::BAD_REQUEST, e).into_response(),
        },
    })
    .await;
    done.unwrap_or_else(|r| r)
}

/// Withdraw your rating.
async fn unrate_app(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path((owner, id)): Path<(String, i64)>,
) -> Response {
    let done = blocking(move || {
        let status = if app.auth.unrate(&owner, id, &me.id) {
            app.gallery.touched(&owner);
            StatusCode::NO_CONTENT
        } else {
            StatusCode::NOT_FOUND
        };
        status.into_response()
    })
    .await;
    done.unwrap_or_else(|r| r)
}

// ------------------------------------------------------------ published apps

/// Your handle and what you have published, with the address of each page.
async fn site_me(State(app): State<App>, Extension(me): Extension<AuthUser>) -> Response {
    let done = blocking(move || {
        let handle = app.auth.handle_of(&me.id)?;
        let pages: Vec<Value> = app
            .auth
            .published_by(&me.id)?
            .into_iter()
            .map(|p| {
                let url = handle
                    .as_ref()
                    .map(|h| format!("{}/{}/{}", app.auth.site_url(), h, p.slug));
                // The page's shared data on GUN, so the owner's app finds it (a page moved
                // from the old engine by the server got its space there).
                let gun = app.auth.space_of_page(&me.id, &p.slug);
                serde_json::json!({
                    "slug": p.slug, "title": p.title, "published_at": p.published_at, "url": url,
                    "gun": gun,
                })
            })
            .collect();
        // Someone with no handle yet is offered one made from their name or email.
        let suggested = handle
            .is_none()
            .then(|| auth::site::suggest_handle(&me.name, &me.email, |h| app.auth.handle_taken(h)));
        Ok::<_, String>(serde_json::json!({
            "handle": handle, "site": app.auth.site_url(), "pages": pages,
            "handle_suggestion": suggested,
        }))
    })
    .await;
    match done {
        Ok(Ok(v)) => ([(header::CACHE_CONTROL, "no-store")], Json(v)).into_response(),
        Ok(Err(e)) => failure(e),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct HandleRequest {
    handle: String,
}

async fn site_set_handle(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Json(req): Json<HandleRequest>,
) -> Response {
    if !me.role.creates_apps() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Your account cannot share apps.",
        )
            .into_response();
    }
    let done = blocking(move || app.auth.set_handle(&me.id, &req.handle)).await;
    match done {
        Ok(Ok(h)) => Json(serde_json::json!({ "handle": h })).into_response(),
        Ok(Err(e)) => (StatusCode::UNPROCESSABLE_ENTITY, e).into_response(),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct PublishRequest {
    #[serde(default)]
    title: String,
    html: String,
    /// The app's space on GUN, for a page that shares data.
    #[serde(default)]
    shared: auth::shared::Settings,
    /// The pictures the page shows, by SHA-256, uploaded before (`site_file_put`).
    #[serde(default)]
    files: Vec<String>,
}

/// Publish a snapshot of an app, or replace the one already at this name. Refusals
/// are 422, because to the app 401 and 403 mean the session ended.
async fn site_publish(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path(slug): Path<String>,
    Json(req): Json<PublishRequest>,
) -> Response {
    if !me.role.creates_apps() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Your account cannot share apps.",
        )
            .into_response();
    }
    let done = blocking(move || {
        let page = app
            .auth
            .publish_page_with(&me.id, &slug, &req.title, &req.html, &req.shared, &req.files)?;
        let handle = app.auth.handle_of(&me.id)?.unwrap_or_default();
        Ok::<_, String>(serde_json::json!({
            "slug": page.slug,
            "title": page.title,
            "published_at": page.published_at,
            "url": format!("{}/{}/{}", app.auth.site_url(), handle, page.slug),
        }))
    })
    .await;
    match done {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(e)) => (StatusCode::UNPROCESSABLE_ENTITY, e).into_response(),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct UnpublishQuery {
    /// `delete` also deletes what the page's visitors sent; otherwise it is kept for a while.
    #[serde(default)]
    data: String,
}

async fn site_unpublish(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path(slug): Path<String>,
    Query(q): Query<UnpublishQuery>,
) -> Response {
    let delete = q.data == "delete";
    let done = blocking(move || app.auth.unpublish_page(&me.id, &slug, delete)).await;
    match done {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => StatusCode::NOT_FOUND.into_response(),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct SendRequest {
    to: String,
    app: i64,
    #[serde(default)]
    note: String,
    /// The sender's data space on GUN, when the app's data is shared with the receiver.
    #[serde(default)]
    gun: Option<String>,
}

/// Send a copy of one of your apps to someone on this server: it waits in their
/// inbox until they accept it. Refusals are 422 (see `site_publish`).
async fn inbox_send(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Extension(Mine(store)): Extension<Mine>,
    Json(req): Json<SendRequest>,
) -> Response {
    if !me.role.creates_apps() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Your account cannot send apps.",
        )
            .into_response();
    }
    if let Some(refusal) = unconfirmed(&app, &me).await {
        return refusal;
    }
    let done = blocking(move || {
        let found = store.get(req.app).map_err(|e| e.to_string())?;
        let Some(found) = found else {
            return Err("That app is no longer in your library.".to_string());
        };
        let prompt = store
            .meta(req.app)
            .map_err(|e| e.to_string())?
            .map(|(_, p)| p)
            .unwrap_or_default();
        let thumb = store.app_thumb(req.app).ok().flatten();
        app.auth.send_app(
            &me.id,
            &req.to,
            &auth::inbox::Outgoing {
                title: &found.title,
                prompt: &prompt,
                html: &found.html,
                windows: &found.windows,
                thumb: thumb.as_deref(),
                note: &req.note,
                gun: req.gun.as_deref(),
            },
        )
    })
    .await;
    match done {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(e)) => (StatusCode::UNPROCESSABLE_ENTITY, e).into_response(),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct MailRequest {
    to: Vec<String>,
    subject: String,
    body: String,
}

/// Send an email for you through the server's SMTP server (Share > Send by email…).
/// It is kept, and counts toward your daily limit. Refusals are 422; 404 when the
/// server sends no mail (the app then opens the person's own email app).
async fn mail_send(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Json(req): Json<MailRequest>,
) -> Response {
    let Some(mailer) = app.auth.mailer() else {
        return (StatusCode::NOT_FOUND, "This server does not send email.").into_response();
    };
    if !me.role.creates_apps() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Your account cannot send email.",
        )
            .into_response();
    }
    if let Some(refusal) = unconfirmed(&app, &me).await {
        return refusal;
    }
    let mail = match mail::Outgoing::check(&req.to, &req.subject, &req.body) {
        Ok(m) => Arc::new(m),
        Err(e) => return (StatusCode::UNPROCESSABLE_ENTITY, e).into_response(),
    };
    let limit = mailer.settings().daily_limit;
    let (auth, user, kept) = (app.auth.clone(), me.id.clone(), mail.clone());
    let id = match blocking(move || auth.reserve_email(&user, &kept, limit)).await {
        Ok(Ok(id)) => id,
        Ok(Err(e)) => return (StatusCode::UNPROCESSABLE_ENTITY, e).into_response(),
        Err(r) => return r,
    };
    match mailer.send(&me, &mail).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => {
            report_server_error("mail", &e, &me.id);
            let auth = app.auth.clone();
            let _ = blocking(move || auth.forget_email(id)).await;
            (StatusCode::UNPROCESSABLE_ENTITY, e).into_response()
        }
    }
}

/// The apps waiting in your inbox.
async fn inbox_list(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Query(q): Query<InboxQuery>,
) -> Response {
    let pictures = q.pictures.unwrap_or(true);
    match blocking(move || app.auth.inbox_items(&me.id, pictures)).await {
        Ok(Ok(v)) => ([(header::CACHE_CONTROL, "no-store")], Json(v)).into_response(),
        Ok(Err(e)) => failure(e),
        Err(r) => r,
    }
}

/// The picture of one app of your inbox (an image data URL as plain text); 404 when it has none.
async fn inbox_thumb(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path(id): Path<i64>,
) -> Response {
    match blocking(move || app.auth.inbox_thumb(&me.id, id)).await {
        Ok(Ok(Some(t))) => t.into_response(),
        Ok(Ok(None)) => StatusCode::NOT_FOUND.into_response(),
        Ok(Err(e)) => failure(e),
        Err(r) => r,
    }
}

/// One app of your inbox, with its HTML (to copy it into your library).
async fn inbox_app(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path(id): Path<i64>,
) -> Response {
    match blocking(move || app.auth.inbox_app(&me.id, id)).await {
        Ok(Ok(Some(v))) => Json(v).into_response(),
        Ok(Ok(None)) => StatusCode::NOT_FOUND.into_response(),
        Ok(Err(e)) => failure(e),
        Err(r) => r,
    }
}

/// Take an app out of your inbox: after copying it, or to decline it.
async fn inbox_remove(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path(id): Path<i64>,
) -> Response {
    match blocking(move || app.auth.inbox_remove(&me.id, id)).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => StatusCode::NOT_FOUND.into_response(),
        Err(r) => r,
    }
}

/// A published page, for the tinker.click site to serve. Open to anyone; it answers
/// 404 for a page that is not published, whoever asks.
async fn site_page(
    State(app): State<App>,
    Path((handle, slug)): Path<(String, String)>,
) -> Response {
    match blocking(move || app.auth.published_page(&handle, &slug)).await {
        Ok(Some(p)) => ([(header::CACHE_CONTROL, "public, max-age=30")], Json(p)).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct FilesMissingRequest {
    files: Vec<String>,
}

/// Which of a page's pictures the account has yet to upload: `{missing: [sha256]}`.
async fn site_files_missing(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Json(req): Json<FilesMissingRequest>,
) -> Response {
    match blocking(move || app.auth.site_files_missing(&me.id, &req.files)).await {
        Ok(Ok(missing)) => Json(serde_json::json!({ "missing": missing })).into_response(),
        Ok(Err(e)) => (StatusCode::UNPROCESSABLE_ENTITY, e).into_response(),
        Err(r) => r,
    }
}

/// Upload a picture for a page, named by the SHA-256 of its bytes (the body). Refusals
/// are 422 (see `site_publish`).
async fn site_file_put(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path(sha): Path<String>,
    body: Bytes,
) -> Response {
    if !me.role.creates_apps() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Your account cannot share apps.",
        )
            .into_response();
    }
    match blocking(move || app.auth.put_site_file(&me.id, &sha, &body)).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(e)) => (StatusCode::UNPROCESSABLE_ENTITY, e).into_response(),
        Err(r) => r,
    }
}

/// A picture of a published page, for the tinker.click site and its visitors. Its name is
/// its hash, so it never changes and is cached for good; it is served as a picture only.
async fn site_file(
    State(app): State<App>,
    Path((handle, slug, sha)): Path<(String, String, String)>,
) -> Response {
    match blocking(move || app.auth.site_file(&handle, &slug, &sha)).await {
        Ok(Some((mime, bytes))) => (
            [
                (header::CONTENT_TYPE, mime),
                (
                    header::CACHE_CONTROL,
                    "public, max-age=31536000, immutable".to_string(),
                ),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
                (
                    header::CONTENT_SECURITY_POLICY,
                    "default-src 'none'; sandbox".to_string(),
                ),
                (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*".to_string()),
                (
                    header::HeaderName::from_static("cross-origin-resource-policy"),
                    "cross-origin".to_string(),
                ),
            ],
            bytes,
        )
            .into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(r) => r,
    }
}

// ------------------------------------------------------------ shared data on GUN

#[derive(Deserialize)]
struct GunKeysRequest {
    #[serde(rename = "pub")]
    pub_key: String,
    epub: String,
    /// The whole pair, kept sealed for the account's other devices (see `auth::gun`).
    #[serde(default)]
    pair: Option<Value>,
}

/// Register the account's GUN keys (made on a device): the public halves, and the whole
/// pair when it is sent, for the account's other devices.
async fn gun_set_keys(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Json(req): Json<GunKeysRequest>,
) -> Response {
    let auth = app.auth.clone();
    let user = me.id.clone();
    let done = blocking(move || match &req.pair {
        Some(pair) if pair["pub"].as_str() == Some(req.pub_key.as_str()) => {
            app.auth.keep_gun_pair(&me.id, pair)
        }
        Some(_) => Err("The pair does not match its key.".to_string()),
        None => app.auth.set_gun_keys(&me.id, &req.pub_key, &req.epub),
    })
    .await;
    if matches!(done, Ok(Ok(_))) {
        // The chats of their groups can let them in now.
        tokio::task::spawn_blocking(move || {
            auth.group_chats_need(&user);
            auth.sync_group_chats();
        });
    }
    match done {
        Ok(Ok(k)) => Json(k).into_response(),
        Ok(Err(e)) => (StatusCode::UNPROCESSABLE_ENTITY, e).into_response(),
        Err(r) => r,
    }
}

/// The account's whole key pair, for another of its devices: 404 until one kept it.
async fn gun_my_pair(State(app): State<App>, Extension(me): Extension<AuthUser>) -> Response {
    match blocking(move || app.auth.gun_pair_of(&me.id)).await {
        Ok(Ok(Some(p))) => ([(header::CACHE_CONTROL, "no-store")], Json(p)).into_response(),
        Ok(Ok(None)) => StatusCode::NOT_FOUND.into_response(),
        Ok(Err(e)) => failure(e),
        Err(r) => r,
    }
}

async fn gun_my_keys(State(app): State<App>, Extension(me): Extension<AuthUser>) -> Response {
    match blocking(move || app.auth.gun_keys_of(&me.id)).await {
        Ok(Ok(Some(k))) => Json(k).into_response(),
        Ok(Ok(None)) => StatusCode::NOT_FOUND.into_response(),
        Ok(Err(e)) => failure(e),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct GunLookup {
    email: String,
}

/// Someone's keys by address, to share an app's data with them: 404 when nobody with
/// keys has it, so the address book of the server cannot be read this way beyond yes/no.
async fn gun_lookup(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Query(q): Query<GunLookup>,
) -> Response {
    if !me.role.creates_apps() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Your account cannot share apps.",
        )
            .into_response();
    }
    match blocking(move || app.auth.gun_keys_by_email(&q.email)).await {
        Ok(Ok(Some((k, name)))) => {
            Json(serde_json::json!({ "pub": k.pub_key, "epub": k.epub, "name": name }))
                .into_response()
        }
        Ok(Ok(None)) => StatusCode::NOT_FOUND.into_response(),
        Ok(Err(e)) => failure(e),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct GunKeep {
    uid: String,
}

/// Keep an app's data on the super node without publishing it (shared with members).
async fn gun_keep(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Json(req): Json<GunKeep>,
) -> Response {
    if !me.role.creates_apps() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Your account cannot share apps.",
        )
            .into_response();
    }
    let done = blocking(move || {
        let owner = app
            .auth
            .gun_keys_of(&me.id)?
            .ok_or("Your Tinker has not made its sharing key yet.")?
            .pub_key;
        app.auth.keep_space(
            &me.id,
            &auth::gun::Space {
                owner,
                uid: req.uid,
            },
            "",
        )
    })
    .await;
    match done {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(e)) => (StatusCode::UNPROCESSABLE_ENTITY, e).into_response(),
        Err(r) => r,
    }
}

fn header_text(headers: &HeaderMap, name: &str) -> String {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string()
}

/// Apps older than shared data on GUN still ask the old engine for their page's data. A 404
/// would make them show an empty draft as if the page held nothing, so they are told to
/// update, as a refusal (422) they show with its message.
async fn old_shared_owner() -> Response {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(serde_json::json!({ "error": "update", "message": auth::site::UPDATE_FOR_SHARED })),
    )
        .into_response()
}

/// A page served by a wrapper older than shared data on GUN: reloading gets the new one.
async fn old_shared_visitor() -> Response {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(serde_json::json!({ "error": "bad", "message": "This page was updated; reload it." })),
    )
        .into_response()
}

async fn me(Extension(user): Extension<AuthUser>) -> Json<AuthUser> {
    Json(user)
}

/// Sent with a 204 from `/v1/model-login` when the address is what is missing.
const UNCONFIRMED: &str = "x-tinker-unconfirmed";

/// The model login of the person asking, or 204 when the server has none (or the
/// person is a guest, who has no model, or their address is not confirmed while the server
/// asks for that: the key is the server's). Never cached. Everyone gets this server's
/// address and their own session in place of the provider's address and key, so every
/// call goes through the server and is charged (`llm_proxy`).
async fn model_login(
    State(app): State<App>,
    Extension(user): Extension<AuthUser>,
    headers: HeaderMap,
) -> Response {
    if !user.role.uses_model() {
        return StatusCode::NO_CONTENT.into_response();
    }
    let auth = app.auth.clone();
    let found = blocking(move || {
        if auth.awaits_verification(&user.id) {
            return Ok(Err(()));
        }
        auth.model_login_for(&user.id).map(Ok)
    });
    match found.await {
        Ok(Ok(Ok(Some(mut login)))) => {
            login.base_url = llm_proxy::proxy_address(&app.auth, &headers);
            login.api_key = bearer(&headers).to_string();
            ([(header::CACHE_CONTROL, "no-store")], Json(login)).into_response()
        }
        Ok(Ok(Ok(None))) => StatusCode::NO_CONTENT.into_response(),
        // The app tells the person to confirm their address, not to set up a model.
        Ok(Ok(Err(()))) => (StatusCode::NO_CONTENT, [(UNCONFIRMED, "1")]).into_response(),
        Ok(Err(e)) => failure(e),
        Err(response) => response,
    }
}

/// A model call or list of models, charged to the person making it (`llm_proxy`).
async fn llm_call(
    State(app): State<App>,
    method: Method,
    Path(rest): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    llm_proxy::forward(app.auth, method, rest, query, headers, body).await
}

/// A webhook from Paddle (`auth::billing`): kept once by its event id, after its
/// signature is checked, then applied. Anything but 2xx makes Paddle send it again, for
/// up to two days in live, so a webhook that came before the server was set up, or
/// whose applying failed, is not lost.
async fn paddle_webhook(State(app): State<App>, headers: HeaderMap, body: Bytes) -> Response {
    use auth::billing::{Webhook, WebhookRefused};
    let signature = headers
        .get("paddle-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let who = app.auth.clone();
    let taken = blocking(move || {
        let taken = who.take_paddle_webhook(&signature, &body, auth::now())?;
        if let Webhook::Taken(event) = &taken {
            who.apply_paddle_event(event)
                .map_err(WebhookRefused::Failed)?;
        }
        Ok(taken)
    })
    .await;
    match taken {
        Ok(Ok(Webhook::Taken(_) | Webhook::Repeated)) => StatusCode::OK.into_response(),
        Ok(Err(WebhookRefused::NotSetUp)) => (
            StatusCode::SERVICE_UNAVAILABLE,
            "this server has no Paddle webhook secret: tinker-cli billing paddle-set webhook-secret -",
        )
            .into_response(),
        Ok(Err(WebhookRefused::Signature(e))) => {
            (StatusCode::UNAUTHORIZED, format!("bad Paddle-Signature: {e:?}")).into_response()
        }
        Ok(Err(WebhookRefused::NotAnEvent(e))) => (StatusCode::BAD_REQUEST, e).into_response(),
        Ok(Err(WebhookRefused::Failed(e))) => failure(e),
        Err(response) => response,
    }
}

/// The clarifier login of the person asking, if they send requests and their address is
/// confirmed (when the server asks for that), or 204 when it is not set up or switched
/// off (the app then uses the coach's own rules). As `/v1/model-login`, the app gets
/// this server's address and its own session in place of TypeSafe's address and key,
/// so every call goes through the server (`clarifier_proxy`) and the key stays here.
/// `upstream` says where the text goes from here, for the app's privacy rules. Never
/// cached.
async fn clarifier_login(
    State(app): State<App>,
    Extension(user): Extension<AuthUser>,
    headers: HeaderMap,
) -> Response {
    if !user.role.uses_model() {
        return StatusCode::NO_CONTENT.into_response();
    }
    let auth = app.auth.clone();
    let found = blocking(move || {
        if auth.awaits_verification(&user.id) {
            return Ok(None);
        }
        auth.clarifier_login_for(&user.id)
    });
    match found.await {
        Ok(Ok(Some(login))) => {
            let body = serde_json::json!({
                "endpoint": clarifier_proxy::address(&app.auth, &headers),
                "api_key": bearer(&headers),
                "model": login.model,
                "upstream": clarifier_proxy::origin(&login.endpoint),
            });
            ([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
        }
        Ok(Ok(None)) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(e)) => failure(e),
        Err(response) => response,
    }
}

/// A clarifier call of the person asking, sent on to their login (`clarifier_proxy`).
async fn clarifier_call(
    State(app): State<App>,
    Extension(user): Extension<AuthUser>,
    body: Bytes,
) -> Response {
    clarifier_proxy::ask(app.auth, app.clarifier, user, body).await
}

async fn logout(State(app): State<App>, headers: HeaderMap) -> StatusCode {
    app.auth.end_session(bearer(&headers));
    StatusCode::NO_CONTENT
}

async fn auth_start(State(app): State<App>, Json(req): Json<StartRequest>) -> Response {
    match app.auth.start_with_invite(&req.provider, &req.invite) {
        Ok(start) => Json(start).into_response(),
        Err(e) if e == auth::TOO_MANY_SIGN_INS => {
            (StatusCode::TOO_MANY_REQUESTS, e).into_response()
        }
        Err(e) => (StatusCode::BAD_REQUEST, e).into_response(),
    }
}

fn refusal(r: auth::Refusal) -> Response {
    let status = match r {
        auth::Refusal::Bad(_) => StatusCode::BAD_REQUEST,
        auth::Refusal::Denied(_) => StatusCode::UNAUTHORIZED,
        auth::Refusal::Throttled(_) => StatusCode::TOO_MANY_REQUESTS,
    };
    (status, r.message().to_string()).into_response()
}

async fn password_flow(
    app: App,
    headers: HeaderMap,
    req: PasswordRequest,
    register: bool,
) -> Response {
    let language = confirm_mail::language(&req.language, &headers);
    let turn = tokio::time::timeout(PASSWORD_WAIT, app.passwords.hashing.clone().acquire_owned());
    let Ok(Ok(turn)) = turn.await else {
        return too_many_attempts();
    };
    let auth = app.auth.clone();
    let result = tokio::task::spawn_blocking(move || {
        let _turn = turn;
        if register {
            auth.register_with_invite(&req.email, &req.password, &req.name, &req.invite)
        } else {
            auth.sign_in_with_password(&req.email, &req.password)
        }
    })
    .await;
    match result {
        Ok(Ok((token, user))) => {
            mail_verify_link(&app, &user, language);
            Json(Session { token, user }).into_response()
        }
        Ok(Err(r)) => refusal(r),
        Err(e) => failure(format!("internal error: {e}")),
    }
}

/// Mail the link that confirms this person's address, if they need one and the server sends
/// mail. In the background: the answer must not wait for the mail server, or tell by its
/// timing what happened.
fn mail_verify_link(app: &App, user: &AuthUser, language: &'static str) {
    let Some(mailer) = app.auth.mailer() else {
        return;
    };
    let (auth, user) = (app.auth.clone(), user.clone());
    tokio::spawn(async move {
        let id = user.id.clone();
        let link = match blocking(move || auth.verify_link(&id)).await {
            Ok(Ok(Some(link))) => link,
            Ok(Ok(None)) | Err(_) => return,
            Ok(Err(e)) => return report_server_error("mail", &e, &user.id),
        };
        if let Err(e) = send_verify_link(&mailer, &user, &link, language).await {
            report_server_error("mail", &e, &user.id);
        }
    });
}

/// The email with the link, in the app's language (see `confirm_mail`).
async fn send_verify_link(
    mailer: &mail::Mailer,
    user: &AuthUser,
    link: &str,
    language: &str,
) -> Result<(), String> {
    let (subject, body) = confirm_mail::confirm_email(language, &with_language(link, language));
    mailer.send_notice(&user.email, subject, &body).await
}

/// What Resend email sends: the app's language, for the email.
#[derive(Deserialize, Default)]
struct ResendRequest {
    #[serde(default)]
    language: String,
}

/// Resend email in the app: a new link to confirm the address, mailed now.
async fn resend_confirmation(
    State(app): State<App>,
    Extension(user): Extension<AuthUser>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    // The body is optional: without it, Accept-Language decides.
    let req: ResendRequest = serde_json::from_slice(&body).unwrap_or_default();
    let language = confirm_mail::language(&req.language, &headers);
    let Some(mailer) = app.auth.mailer() else {
        return refusal(auth::Refusal::Bad(
            "This server does not send email. Ask its administrator to confirm your address."
                .into(),
        ));
    };
    let (auth, id) = (app.auth.clone(), user.id.clone());
    let link = match blocking(move || auth.resend_link(&id)).await {
        Ok(Ok(link)) => link,
        Ok(Err(r)) => return refusal(r),
        Err(response) => return response,
    };
    match send_verify_link(&mailer, &user, &link, language).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => {
            report_server_error("mail", &e, &user.id);
            refusal(auth::Refusal::Bad(
                "The email could not be sent. Try again later, or ask the server's administrator to confirm your address.".into(),
            ))
        }
    }
}

#[derive(Deserialize)]
struct VerifyLink {
    #[serde(default)]
    token: String,
    /// The app's language, which the emailed link carries for the page (`link_pages`).
    #[serde(default)]
    lang: String,
}

/// An emailed link with the app's language in it, for the page it opens.
fn with_language(link: &str, language: &str) -> String {
    link.replacen("?token=", &format!("?lang={language}&token="), 1)
}

/// A form's hidden field that keeps the page's language for the page after it.
fn language_field(language: &str) -> String {
    format!(
        "<input type=\"hidden\" name=\"lang\" value=\"{}\">",
        escape(language)
    )
}

/// Where the mailed link leads. It only shows a button: mail scanners open links too, and
/// one must not confirm an account a stranger registered with this address.
async fn verify_page(
    State(app): State<App>,
    headers: HeaderMap,
    Query(q): Query<VerifyLink>,
) -> Response {
    let language = confirm_mail::language(&q.lang, &headers);
    let words = link_pages::words(language);
    let token = q.token.clone();
    let open = blocking(move || app.auth.verify_link_open(&token)).await;
    if !open.unwrap_or(false) {
        return page(
            StatusCode::BAD_REQUEST,
            language,
            words.link_dead,
            &format!("<p>{}</p>", escape(words.verify_expired)),
        );
    }
    page(
        StatusCode::OK,
        language,
        words.verify_heading,
        &format!(
            "<form method=\"post\" action=\"/v1/auth/verify\"><input type=\"hidden\" name=\"token\" value=\"{}\">{}<button type=\"submit\">{}</button></form>\
<p class=\"muted\">{}</p>",
            escape(&q.token),
            language_field(language),
            escape(words.verify_yes),
            escape(words.verify_not_me)
        ),
    )
}

async fn verify_confirm(
    State(app): State<App>,
    headers: HeaderMap,
    Form(f): Form<VerifyLink>,
) -> Response {
    let language = confirm_mail::language(&f.lang, &headers);
    let words = link_pages::words(language);
    match blocking(move || app.auth.confirm_email(&f.token)).await {
        Ok(Ok(())) => page(
            StatusCode::OK,
            language,
            words.confirmed_heading,
            &format!("<p>{}</p>", escape(words.confirmed_body)),
        ),
        Ok(Err(e)) => page(
            StatusCode::BAD_REQUEST,
            language,
            words.link_dead,
            &format!("<p>{}</p>", escape(&words.message(&e))),
        ),
        Err(r) => r,
    }
}

/// What Forgot password? in the app sends.
#[derive(Deserialize)]
struct ForgotRequest {
    email: String,
    #[serde(default)]
    language: String,
}

/// Forgot password? in the app: mail a link to set a new one. The answer is the same
/// whether or not the address has an account, and the mail goes out in the background,
/// so neither the answer nor its timing tells.
async fn auth_forgot(
    State(app): State<App>,
    headers: HeaderMap,
    Json(req): Json<ForgotRequest>,
) -> Response {
    let language = confirm_mail::language(&req.language, &headers);
    let auth = app.auth.clone();
    match blocking(move || auth.mails_resets()).await {
        Ok(true) => {}
        Ok(false) => {
            return refusal(auth::Refusal::Bad(
                "This server does not send email. Ask its administrator to set a new password."
                    .into(),
            ))
        }
        Err(response) => return response,
    }
    tokio::spawn(async move {
        let auth = app.auth.clone();
        let found = blocking(move || auth.reset_link(&req.email)).await;
        let (to, link) = match found {
            Ok(Ok(Some(found))) => found,
            Ok(Ok(None)) | Err(_) => return,
            Ok(Err(e)) => return report_server_error("mail", &e, "password reset"),
        };
        let Some(mailer) = app.auth.mailer() else {
            return;
        };
        let (subject, body) = confirm_mail::reset_email(language, &with_language(&link, language));
        if let Err(e) = mailer.send_notice(&to, subject, &body).await {
            report_server_error("mail", &e, "password reset");
        }
    });
    StatusCode::NO_CONTENT.into_response()
}

/// The form on the page the reset link opens: the new password twice.
fn reset_form(language: &str, token: &str, error: &str) -> String {
    let words = link_pages::words(language);
    format!(
        "<form method=\"post\" action=\"/v1/auth/reset-password\"><input type=\"hidden\" name=\"token\" value=\"{}\">{}\
<label>{}<input type=\"password\" name=\"password\" autocomplete=\"new-password\" minlength=\"10\" required autofocus></label>\
<label>{}<input type=\"password\" name=\"again\" autocomplete=\"new-password\" minlength=\"10\" required></label>\
{}<button type=\"submit\">{}</button></form>\
<p class=\"muted\">{}</p>",
        escape(token),
        language_field(language),
        escape(words.new_password),
        escape(words.repeat_password),
        if error.is_empty() {
            String::new()
        } else {
            format!("<p class=\"err\">{}</p>", escape(error))
        },
        escape(words.set_password),
        escape(words.password_hint)
    )
}

/// The page for a reset link that has expired or was already used.
fn reset_expired(language: &str) -> Response {
    let words = link_pages::words(language);
    page(
        StatusCode::BAD_REQUEST,
        language,
        words.link_dead,
        &format!("<p>{}</p>", escape(words.reset_expired)),
    )
}

/// Where the mailed reset link leads: a form, so opening the link (as mail scanners do)
/// changes nothing.
async fn reset_page(
    State(app): State<App>,
    headers: HeaderMap,
    Query(q): Query<VerifyLink>,
) -> Response {
    let language = confirm_mail::language(&q.lang, &headers);
    let token = q.token.clone();
    if !blocking(move || app.auth.reset_link_open(&token))
        .await
        .unwrap_or(false)
    {
        return reset_expired(language);
    }
    page(
        StatusCode::OK,
        language,
        link_pages::words(language).reset_heading,
        &reset_form(language, &q.token, ""),
    )
}

#[derive(Deserialize)]
struct ResetForm {
    #[serde(default)]
    token: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    again: String,
    #[serde(default)]
    lang: String,
}

async fn reset_submit(
    State(app): State<App>,
    headers: HeaderMap,
    Form(f): Form<ResetForm>,
) -> Response {
    let language = confirm_mail::language(&f.lang, &headers);
    let words = link_pages::words(language);
    if f.password != f.again {
        return page(
            StatusCode::BAD_REQUEST,
            language,
            words.reset_heading,
            &reset_form(language, &f.token, words.passwords_differ),
        );
    }
    let turn = tokio::time::timeout(PASSWORD_WAIT, app.passwords.hashing.clone().acquire_owned());
    let Ok(Ok(turn)) = turn.await else {
        return too_many_attempts();
    };
    let auth = app.auth.clone();
    let token = f.token.clone();
    let result = blocking(move || {
        let _turn = turn;
        auth.reset_password(&token, &f.password)
            .map_err(|e| (e, auth.reset_link_open(&token)))
    })
    .await;
    match result {
        Ok(Ok(())) => page(
            StatusCode::OK,
            language,
            words.reset_done_heading,
            &format!("<p>{}</p>", escape(words.reset_done_body)),
        ),
        // The link still works: the password was refused (too short, too long).
        Ok(Err((e, true))) => page(
            StatusCode::BAD_REQUEST,
            language,
            words.reset_heading,
            &reset_form(language, &f.token, &words.message(&e)),
        ),
        Ok(Err((_, false))) => reset_expired(language),
        Err(r) => r,
    }
}

async fn auth_register(
    State(app): State<App>,
    headers: HeaderMap,
    Json(req): Json<PasswordRequest>,
) -> Response {
    password_flow(app, headers, req, true).await
}

async fn auth_password(
    State(app): State<App>,
    headers: HeaderMap,
    Json(req): Json<PasswordRequest>,
) -> Response {
    password_flow(app, headers, req, false).await
}

async fn auth_poll(State(app): State<App>, Json(req): Json<PollRequest>) -> Json<SignInPoll> {
    Json(app.auth.poll(&req))
}

#[derive(Deserialize)]
struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
    /// Apple, the first time: `{"name":{"firstName":..,"lastName":..},"email":..}`.
    user: Option<String>,
}

impl CallbackQuery {
    /// The name in Apple's `user`, if it sent one.
    fn name(&self) -> Option<String> {
        let user: Value = serde_json::from_str(self.user.as_deref()?).ok()?;
        let part = |k: &str| {
            user["name"][k]
                .as_str()
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        let name = format!("{} {}", part("firstName"), part("lastName"));
        Some(name.trim().chars().take(200).collect()).filter(|n: &String| !n.is_empty())
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The look of the pages the browser ends up on (sign-in, confirming an address, a new
/// password): the desktop app's sign-in card. Inline, as the policy below loads nothing else.
const PAGE_CSS: &str = "\
:root{color-scheme:light dark;--bg:#eee9e2;--card:#e5dfd6;--ink:#121212;--ink2:#4b4842;--muted:#7a756c;\
--line:rgba(18,18,18,.14);--well:#eee9e2;--blue:#2b4dff;--ok:#0f9f72;--bad:#c8321e;\
--font:ui-sans-serif,system-ui,-apple-system,\"Segoe UI\",Roboto,sans-serif;\
--mono:ui-monospace,\"Cascadia Code\",\"SF Mono\",Menlo,Consolas,monospace}\
@media (prefers-color-scheme:dark){:root{--bg:#0e0e0f;--card:#171718;--ink:#eee9e2;--ink2:#b3aea6;--muted:#8a857d;\
--line:rgba(238,233,226,.14);--well:#0e0e0f;--blue:#7590ff;--ok:#3fd3a0;--bad:#ff7a66}}\
*{box-sizing:border-box}\
html,body{margin:0;min-height:100%}\
body{display:flex;flex-direction:column;align-items:center;justify-content:center;gap:28px;min-height:100vh;padding:48px 20px;\
background:var(--bg);color:var(--ink);font:15px/1.55 var(--font);letter-spacing:-.011em;-webkit-font-smoothing:antialiased}\
.wordmark{display:block;height:30px;width:auto}\
.wm-tinker{fill:var(--ink)}.wm-click{fill:var(--blue)}\
main{width:min(420px,100%);padding:40px 32px 32px;background:var(--card);border-radius:20px;text-align:center}\
.mark{display:grid;place-items:center;width:52px;height:52px;margin:0 auto 18px;border-radius:50%;background:var(--well);color:var(--ink)}\
.mark svg{width:24px;height:24px;fill:none;stroke:currentColor;stroke-width:2;stroke-linecap:round;stroke-linejoin:round}\
.mark.done{background:color-mix(in srgb,var(--ok) 14%,transparent);color:var(--ok)}\
.mark.failed{background:color-mix(in srgb,var(--bad) 14%,transparent);color:var(--bad)}\
h1{margin:0 0 10px;font-size:26px;line-height:1.15;font-weight:500;letter-spacing:-.035em}\
p{margin:0 0 14px;color:var(--ink2)}\
main>p:last-child{margin-bottom:0}\
.muted{margin:20px 0 0;font-size:13px;line-height:1.5;color:var(--muted)}\
.code{margin:22px 0 24px;padding:20px 16px;background:var(--well);border-radius:14px;\
font:600 30px/1.2 var(--mono);letter-spacing:.1em;color:var(--ink)}\
form{display:flex;flex-direction:column;gap:14px;margin:22px 0 0;text-align:left}\
label{display:flex;flex-direction:column;gap:6px;font-size:13px;font-weight:500}\
input{width:100%;padding:11px 12px;font:15px var(--font);color:var(--ink);background:var(--well);border:1px solid var(--line);border-radius:12px}\
input:focus{outline:2px solid color-mix(in srgb,var(--blue) 55%,transparent);outline-offset:1px;border-color:var(--blue)}\
button{width:100%;margin-top:4px;padding:14px 20px;font:500 15px var(--font);color:var(--bg);background:var(--ink);border:0;\
border-radius:999px;cursor:pointer;transition:background-color .25s,color .25s}\
button:hover{background:var(--blue);color:#fff}\
button:focus-visible{outline:2px solid var(--blue);outline-offset:3px}\
.err{margin:0;padding:10px 12px;font-size:13px;color:var(--bad);background:color-mix(in srgb,var(--bad) 10%,transparent);border-radius:10px}\
@media (max-width:480px){main{padding:32px 22px 26px}.code{font-size:26px}}";

/// The app's name, Tinker click, as on the desktop app's title bar.
const WORDMARK: &str = "<svg class=\"wordmark\" viewBox=\"0 0 6783 1766\" role=\"img\" aria-label=\"Tinker click\">\
<path class=\"wm-tinker\" d=\"M209 1760V338H0V0H770V338H561V1760ZM827.4 1760V0H1167.4V1760ZM1282.8 1760V0H1644.8L1806.8 843V0H2146.8V1760H1802.8L1626.8 880V1760ZM2278.3 1760V0H2626.3V705L2790.3 0H3144.3L2947.3 806L3185.3 1760H2820.3L2628.3 908V1760ZM3220.7 1760V0H3924.7V340H3578.7V683H3910.7V1014H3578.7V1417H3947.7V1760ZM4039.1 1760V0H4579.1Q4714.1 0 4783.1 61.5Q4852.1 123 4875.6 233.5Q4899.1 344 4899.1 493Q4899.1 637 4862.6 723Q4826.1 809 4725.1 842Q4808.1 859 4841.6 924.5Q4875.1 990 4875.1 1094V1760H4528.1V1071Q4528.1 994 4496.6 975.5Q4465.1 957 4395.1 957V1760ZM4397.1 652H4482.1Q4555.1 652 4555.1 493Q4555.1 390 4539.1 358Q4523.1 326 4479.1 326H4397.1Z\"/><path class=\"wm-click\" d=\"M5230.6 1766.4Q5154.2 1766.4 5107.6 1718.8Q5061 1671.2 5061 1585.6V1260.8Q5061 1158.4 5101.6 1104Q5142.2 1049.6 5233.8 1049.6Q5283.8 1049.6 5322.8 1068Q5361.8 1086.4 5384.2 1123Q5406.6 1159.6 5406.6 1215.2V1336.8H5266.6V1232.8Q5266.6 1201.2 5258.6 1190.2Q5250.6 1179.2 5233.8 1179.2Q5214.2 1179.2 5207.4 1193.4Q5200.6 1207.6 5200.6 1231.2V1583.6Q5200.6 1612.8 5209.2 1624.8Q5217.8 1636.8 5233.8 1636.8Q5251.8 1636.8 5259.2 1622Q5266.6 1607.2 5266.6 1583.6V1456.8H5408.2V1590Q5408.2 1682.8 5361.4 1724.6Q5314.6 1766.4 5230.6 1766.4ZM5471.4 1760V1056H5612.2V1640H5757V1760ZM5807 1760V1056H5943V1760ZM6179.4 1766.4Q6103 1766.4 6056.4 1718.8Q6009.8 1671.2 6009.8 1585.6V1260.8Q6009.8 1158.4 6050.4 1104Q6091 1049.6 6182.6 1049.6Q6232.6 1049.6 6271.6 1068Q6310.6 1086.4 6333 1123Q6355.4 1159.6 6355.4 1215.2V1336.8H6215.4V1232.8Q6215.4 1201.2 6207.4 1190.2Q6199.4 1179.2 6182.6 1179.2Q6163 1179.2 6156.2 1193.4Q6149.4 1207.6 6149.4 1231.2V1583.6Q6149.4 1612.8 6158 1624.8Q6166.6 1636.8 6182.6 1636.8Q6200.6 1636.8 6208 1622Q6215.4 1607.2 6215.4 1583.6V1456.8H6357V1590Q6357 1682.8 6310.2 1724.6Q6263.4 1766.4 6179.4 1766.4ZM6420.2 1760V1056H6559.4V1338L6625 1056H6766.6L6687.8 1378.4L6783 1760H6637L6560.2 1419.2V1760Z\"/></svg>";

/// The icon at the top of the card: a tick once something is done, a warning when it
/// failed, a lock while the page asks for something.
fn page_mark(status: StatusCode, body: &str) -> &'static str {
    if body.contains("<form") {
        "<div class=\"mark\"><svg viewBox=\"0 0 24 24\"><rect x=\"4\" y=\"11\" width=\"16\" height=\"10\" rx=\"2\"/><path d=\"M8 11V7a4 4 0 0 1 8 0v4\"/></svg></div>"
    } else if status.is_success() {
        "<div class=\"mark done\"><svg viewBox=\"0 0 24 24\"><path d=\"M5 12.5l4.5 4.5L19 7.5\"/></svg></div>"
    } else {
        "<div class=\"mark failed\"><svg viewBox=\"0 0 24 24\"><path d=\"M12 8v5\"/><path d=\"M12 16.5v.01\"/><circle cx=\"12\" cy=\"12\" r=\"9\"/></svg></div>"
    }
}

/// The small page the browser ends up on. It cannot be framed, so the Confirm
/// button cannot be clicked through an invisible overlay.
fn page(status: StatusCode, language: &str, heading: &str, body: &str) -> Response {
    let html = format!(
        "<!doctype html><html lang=\"{}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<meta name=\"robots\" content=\"noindex\"><title>{} \u{b7} Tinker click</title><style>{PAGE_CSS}</style></head>\
<body>{WORDMARK}<main>{}<h1>{}</h1>{}</main></body></html>",
        escape(language),
        escape(heading),
        page_mark(status, body),
        escape(heading),
        body
    );
    (
        status,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_FRAME_OPTIONS, "DENY"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'",
            ),
        ],
        html,
    )
        .into_response()
}

/// Apple sends the browser back with a form instead of a query.
async fn auth_callback_posted(
    state: State<App>,
    provider: Path<String>,
    headers: HeaderMap,
    Form(q): Form<CallbackQuery>,
) -> Response {
    auth_callback(state, provider, headers, Query(q)).await
}

async fn auth_callback(
    State(app): State<App>,
    Path(provider): Path<String>,
    headers: HeaderMap,
    Query(q): Query<CallbackQuery>,
) -> Response {
    let language = confirm_mail::language("", &headers);
    let words = link_pages::words(language);
    let Some(state) = q.state.clone() else {
        return page(
            StatusCode::BAD_REQUEST,
            language,
            words.signin_failed,
            &format!("<p>{}</p>", escape(words.callback_only)),
        );
    };
    let fail = |message: &str| {
        app.auth.callback_failed(&state, message);
        page(
            StatusCode::BAD_REQUEST,
            language,
            words.signin_failed,
            &format!(
                "<p>{}</p><p class=\"muted\">{}</p>",
                escape(message),
                escape(words.try_again)
            ),
        )
    };
    if let Some(e) = &q.error {
        let why = q.error_description.as_deref().unwrap_or(e);
        return fail(&format!("{provider} did not sign you in: {why}"));
    }
    let Some(code) = q.code.clone().filter(|c| !c.is_empty()) else {
        return fail("the provider sent no code");
    };
    let auth = app.auth.clone();
    let st = state.clone();
    let name = q.name();
    let result =
        tokio::task::spawn_blocking(move || auth.callback(&provider, &st, &code, name.as_deref()))
            .await
            .unwrap_or_else(|e| Err(format!("internal error: {e}")));
    match result {
        Ok((code, key)) => page(
            StatusCode::OK,
            language,
            words.signin_heading,
            &format!(
                "<p>{}</p><div class=\"code\">{}</div>\
<form method=\"post\" action=\"/v1/auth/confirm\"><input type=\"hidden\" name=\"state\" value=\"{}\"><input type=\"hidden\" name=\"key\" value=\"{}\"><button type=\"submit\">{}</button></form>\
<p class=\"muted\">{}</p>",
                escape(words.shows_code),
                escape(&code),
                escape(&state),
                escape(&key),
                escape(words.sign_me_in),
                escape(words.code_not_mine)
            ),
        ),
        Err(e) => fail(&e),
    }
}

#[derive(Deserialize)]
struct ConfirmForm {
    state: String,
    /// Only the page the provider sent the person back to has it (`Auth::confirm`).
    #[serde(default)]
    key: String,
}

async fn auth_confirm(
    State(app): State<App>,
    headers: HeaderMap,
    Form(f): Form<ConfirmForm>,
) -> Response {
    let language = confirm_mail::language("", &headers);
    let words = link_pages::words(language);
    match app.auth.confirm(&f.state, &f.key) {
        Ok(()) => page(
            StatusCode::OK,
            language,
            words.signed_in_heading,
            &format!("<p>{}</p>", escape(words.signed_in_body)),
        ),
        Err(e) => page(
            StatusCode::BAD_REQUEST,
            language,
            words.signin_failed,
            &format!("<p>{}</p>", escape(&words.message(&e))),
        ),
    }
}

/// An error report from the desktop app. Works signed out too (the app may fail
/// before anyone signs in); a signed-in report records who it came from.
async fn report_error(
    State(app): State<App>,
    me: Option<Extension<AuthUser>>,
    Json(report): Json<auth::ErrorReport>,
) -> Response {
    // Versions of the app that report running out of credit as a failed model request.
    if report.kind == "llm" && report.message.contains(llm_proxy::OUT_OF_CREDIT) {
        return StatusCode::NO_CONTENT.into_response();
    }
    let user = me.map(|Extension(u)| u.id);
    match blocking(move || app.auth.record_error(user.as_deref(), &report)).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(e)) => {
            eprintln!("cannot save an error report: {e}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
        Err(response) => response,
    }
}

#[derive(Deserialize)]
struct ErrorLogQuery {
    after_id: Option<i64>,
    /// Kinds to keep, comma separated (`panic,server`).
    kind: Option<String>,
    limit: Option<u32>,
    #[serde(default)]
    oldest: bool,
}

/// The error reports, for the server's owner: needs `Authorization: Bearer <key>`
/// with the key set in `TENKTS_SERVER_ERRORS_KEY`. Without that setting it answers
/// 404, as if there were no such endpoint.
async fn error_log(
    State(app): State<App>,
    headers: HeaderMap,
    Query(q): Query<ErrorLogQuery>,
) -> Response {
    if !app.auth.errors_key_set() {
        return StatusCode::NOT_FOUND.into_response();
    }
    if !app.auth.errors_key_matches(bearer(&headers)) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let kinds: Vec<String> = q
        .kind
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(String::from)
        .collect();
    let limit = q.limit.unwrap_or(100).min(1000);
    match blocking(move || app.auth.error_log(q.after_id, &kinds, limit, q.oldest)).await {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(e)) => failure(format!("cannot read the error reports: {e}")),
        Err(response) => response,
    }
}

/// Feedback from the app's "Send feedback" dialog. Works signed out too; a
/// signed-in one records who it came from.
async fn send_feedback(
    State(app): State<App>,
    me: Option<Extension<AuthUser>>,
    Json(feedback): Json<auth::Feedback>,
) -> Response {
    let user = me.map(|Extension(u)| u.id);
    match blocking(move || app.auth.record_feedback(user.as_deref(), &feedback)).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(e)) => (StatusCode::UNPROCESSABLE_ENTITY, e).into_response(),
        Err(response) => response,
    }
}

async fn health(State(app): State<App>) -> Json<Health> {
    let releases = app.auth.releases();
    // The arbiter is asked of the super node the first time, so off the async threads.
    let auth = app.auth.clone();
    let gun = tokio::task::spawn_blocking(move || auth.gun_health())
        .await
        .ok()
        .flatten();
    let (gun_relay, gun_arbiter) = match gun {
        Some((relay, arbiter)) => (Some(relay), arbiter),
        None => (None, None),
    };
    Json(Health {
        gun_relay,
        gun_arbiter,
        name: "tenkts-server".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        protocol: PROTOCOL,
        auth: app.auth.provider_names(),
        ratings: app.auth.ratings_enabled(),
        chat: app.auth.chat_enabled(),
        mail: app.auth.mailer().is_some(),
        max_upload: app.auth.max_upload(),
        release: releases.desktop.clone(),
        releases,
        public_pages: true,
    })
}

fn reply(r: Result<Value, tenkts_store::db::Error>) -> Response {
    Json(match r {
        Ok(v) => Reply::Ok(v),
        Err(e) => Reply::Error(WireError::from(&e)),
    })
    .into_response()
}

// The error is a ready-made HTTP response, returned straight to the client.
#[allow(clippy::result_large_err)]
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Response> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| failure(format!("internal error: {e}")))
}

/// The refusal for an account whose address is not confirmed yet, while the server asks
/// for that. Anyone can sign up with any address, so until it is confirmed nothing goes
/// to other people in its name: no email, no app sent, no group or invitation. 422, as
/// the other refusals (see `site_publish`).
pub(crate) async fn unconfirmed(app: &App, me: &AuthUser) -> Option<Response> {
    let (auth, id) = (app.auth.clone(), me.id.clone());
    match blocking(move || auth.awaits_verification(&id)).await {
        Ok(false) => None,
        Ok(true) => Some(
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Confirm your email address first: open the link Tinker mailed you.",
            )
                .into_response(),
        ),
        Err(r) => Some(r),
    }
}

/// How much more this person's library may take, in bytes, before it is as large as the
/// server lets one account's be (`Auth::max_library`).
async fn library_room(app: &App, user: &AuthUser) -> Result<u64, Response> {
    let (libraries, id) = (app.libraries.clone(), user.id.clone());
    let used = blocking(move || libraries.bytes_of(&id))
        .await?
        .map_err(|e| failure(format!("cannot measure the library: {e}")))?;
    Ok(app.auth.max_library().saturating_sub(used))
}

/// The refusal for what does not fit in the library any more. 422, as the other refusals.
fn library_full(app: &App) -> Response {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        format!(
            "Your library is full: an account can hold {} MB on this server. Delete files or apps you no longer need, and empty the deleted apps.",
            app.auth.max_library() / (1024 * 1024)
        ),
    )
        .into_response()
}

/// Library calls that add an app or a version of one: refused once the library is full.
const GROWING_CALLS: [&str; 4] = ["insert_app", "update_app", "edit_app", "restore_version"];

/// Why someone's role does not allow this library call, if it does not.
/// Copies of public apps (`insert_app` from `shared`) are how people without
/// the right to build apps get theirs. Refused with 422: to the app, 401 and
/// 403 mean the session ended.
fn forbidden(role: Role, method: &str, args: &Value) -> Option<&'static str> {
    let creates = role.creates_apps();
    match method {
        "insert_app" if !creates && args[3].as_str() != Some("shared") => {
            Some("Your account cannot create new apps.")
        }
        "set_app_public" | "set_app_anon_readable" | "set_app_prompts_public"
            if !creates && args[1].as_bool() == Some(true) =>
        {
            Some("Your account cannot share apps.")
        }
        "set_app_description" if !creates => Some("Your account cannot share apps."),
        "update_app" | "edit_app" | "set_prompt" | "set_app_citations" | "step_version"
        | "restore_version" | "set_app_completed"
            if !role.uses_model() =>
        {
            Some("Your account cannot change apps.")
        }
        // Themes and design systems (the keys the app keeps them under).
        "meta_set" | "meta_delete"
            if !creates
                && matches!(
                    args[0].as_str(),
                    Some("custom_themes" | "design_systems" | "design_system_choice")
                ) =>
        {
            Some("Your account cannot change themes or design systems.")
        }
        // A file's type is in its name, and a guest's are limited (see `file_put`).
        "vfile_update"
            if !creates
                && args[1]
                    .as_str()
                    .map_or(true, |n| check_upload_type(n).is_err()) =>
        {
            Some("Only images, text (txt, md, csv) and Excel files can be added.")
        }
        // The Tools menu: folders, deleted apps for good. (`stats` is everyone's: their
        // own, or the whole server's for an administrator; see `rpc`.)
        "add_folder" | "remove_folder" | "purge" | "purge_all" if !role.uses_tools() => {
            Some("Your account cannot use the Tools menu.")
        }
        _ => None,
    }
}

/// Library calls that can change what the gallery shows of an app.
const GALLERY_CALLS: [&str; 20] = [
    "set_prompt",
    "set_app_description",
    "update_app",
    "edit_app",
    "restore_version",
    "step_version",
    "touch",
    "set_app_public",
    "set_app_category",
    "set_app_design_system",
    "set_app_title",
    "set_app_thumb",
    "set_app_anon_readable",
    "set_app_prompts_public",
    "delete_current",
    "restore_deleted",
    "purge",
    "purge_all",
    "delete_app",
    "clear_apps",
];

async fn rpc(
    State(app): State<App>,
    Extension(Mine(store)): Extension<Mine>,
    Extension(user): Extension<AuthUser>,
    Path(method): Path<String>,
    body: Bytes,
) -> Response {
    let args: Value = if body.is_empty() {
        Value::Null
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    format!("the body is not JSON: {e}"),
                )
                    .into_response()
            }
        }
    };
    if let Some(why) = forbidden(user.role, &method, &args) {
        return (StatusCode::UNPROCESSABLE_ENTITY, why).into_response();
    }
    if GROWING_CALLS.contains(&method.as_str()) {
        match library_room(&app, &user).await {
            Ok(room) if room >= body.len() as u64 => {}
            Ok(_) => return library_full(&app),
            Err(r) => return r,
        }
    }
    let for_gallery = GALLERY_CALLS.contains(&method.as_str());
    // Themes and design systems are kept in the account's settings.
    let setting = matches!(method.as_str(), "meta_set" | "meta_delete")
        .then(|| args[0].as_str().map(String::from))
        .flatten();
    // An administrator's statistics are the whole server's, not their own requests.
    if method == "stats" && user.role == Role::Administrator {
        let libraries = app.libraries.clone();
        return match blocking(move || libraries.everyone().system_stats()).await {
            Ok(r) => reply(r),
            Err(resp) => resp,
        };
    }
    let result = match blocking(move || dispatch(store.as_ref(), &method, args)).await {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    if for_gallery {
        app.gallery.touched(&user.id);
    }
    if let Some(key) = setting {
        app.gallery.setting_changed(&key);
    }
    match result {
        Ok(v) => reply(Ok(v)),
        Err(DispatchError::Store(e)) => reply(Err(e)),
        Err(DispatchError::UnknownMethod(m)) => {
            (StatusCode::NOT_FOUND, format!("unknown method {m}")).into_response()
        }
        Err(DispatchError::BadArguments(m)) => {
            (StatusCode::BAD_REQUEST, format!("bad arguments: {m}")).into_response()
        }
    }
}

async fn file_put(
    State(app): State<App>,
    Extension(Mine(store)): Extension<Mine>,
    Extension(user): Extension<AuthUser>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let meta: Option<NewVFile> = headers
        .get(FILE_HEADER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| base64::engine::general_purpose::STANDARD.decode(v).ok())
        .and_then(|b| serde_json::from_slice(&b).ok());
    let Some(meta) = meta else {
        return (
            StatusCode::BAD_REQUEST,
            format!("missing or unreadable {FILE_HEADER} header"),
        )
            .into_response();
    };
    if body.len() as u64 > MAX_BYTES {
        return (StatusCode::PAYLOAD_TOO_LARGE, "file too large").into_response();
    }
    match library_room(&app, &user).await {
        Ok(room) if room >= body.len() as u64 => {}
        Ok(_) => return library_full(&app),
        Err(r) => return r,
    }
    // The administrator's limit, and the types allowed, are for what people add
    // themselves, not what the model or an app makes. The source is the client's word
    // for it; someone who has no model and makes no apps has no such files.
    if meta.source == ADDED_BY_USER || !user.role.creates_apps() {
        if let Err(e) = check_upload_type(&meta.name) {
            return (StatusCode::UNSUPPORTED_MEDIA_TYPE, e).into_response();
        }
        if let Err(e) = check_upload(body.len() as u64, app.auth.max_upload()) {
            return (StatusCode::PAYLOAD_TOO_LARGE, e).into_response();
        }
    }
    match blocking(move || {
        store
            .vfile_insert(&meta, &body)
            .and_then(|v| serde_json::to_value(v).map_err(|e| tenkts_store::db::msg(e.to_string())))
    })
    .await
    {
        Ok(r) => reply(r),
        Err(resp) => resp,
    }
}

async fn file_data(Extension(Mine(store)): Extension<Mine>, Path(id): Path<i64>) -> Response {
    match blocking(move || store.vfile_data(id)).await {
        Ok(Some(bytes)) => {
            ([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response()
        }
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(resp) => resp,
    }
}

fn temp_file(what: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "tenkts-server-{what}-{}.sqlite",
        uuid::Uuid::new_v4().simple()
    ))
}

async fn export(
    Extension(Mine(store)): Extension<Mine>,
    Extension(user): Extension<AuthUser>,
) -> Response {
    if !user.role.uses_tools() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Your account cannot use the Tools menu.",
        )
            .into_response();
    }
    let result = blocking(move || {
        let tmp = temp_file("export");
        let r = store.export_to(&tmp).and_then(|_| Ok(std::fs::read(&tmp)?));
        let _ = std::fs::remove_file(&tmp);
        r
    })
    .await;
    match result {
        Ok(Ok(bytes)) => {
            ([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response()
        }
        Ok(Err(e)) => failure(format!("export failed: {e}")),
        Err(resp) => resp,
    }
}

/// The largest library file `merge` takes, whatever room the account has.
const MAX_MERGE: u64 = 2 * 1024 * 1024 * 1024;

/// Write a request's body to `path` as it arrives, never holding more than a few pieces
/// of it, and stop once it is longer than `most`. `Ok(false)`: it was too long.
async fn body_to_file(
    body: axum::body::Body,
    path: std::path::PathBuf,
    most: u64,
) -> std::io::Result<bool> {
    use futures_util::StreamExt;
    let (pieces, mut arriving) = tokio::sync::mpsc::channel::<Bytes>(8);
    let writer = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        use std::io::Write;
        let mut file = std::fs::File::create(&path)?;
        while let Some(piece) = arriving.blocking_recv() {
            file.write_all(&piece)?;
        }
        file.flush()
    });
    let mut stream = body.into_data_stream();
    let (mut size, mut fits, mut broken) = (0u64, true, None);
    while let Some(piece) = stream.next().await {
        match piece {
            Ok(piece) => {
                size += piece.len() as u64;
                if size > most {
                    fits = false;
                    break;
                }
                // The writer stopped: its own error says why.
                if pieces.send(piece).await.is_err() {
                    break;
                }
            }
            Err(e) => {
                broken = Some(std::io::Error::other(e.to_string()));
                break;
            }
        }
    }
    drop(pieces);
    writer.await.map_err(std::io::Error::other)??;
    match broken {
        Some(e) => Err(e),
        None => Ok(fits),
    }
}

async fn merge(
    State(app): State<App>,
    Extension(Mine(store)): Extension<Mine>,
    Extension(user): Extension<AuthUser>,
    body: axum::body::Body,
) -> Response {
    if !user.role.uses_tools() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Your account cannot use the Tools menu.",
        )
            .into_response();
    }
    // The file cannot bring more than the library has room for; it goes to disk as it
    // comes, since it can be far larger than what the server should hold in memory.
    let room = match library_room(&app, &user).await {
        Ok(room) => room.min(MAX_MERGE),
        Err(r) => return r,
    };
    let tmp = temp_file("merge");
    match body_to_file(body, tmp.clone(), room).await {
        Ok(true) => {}
        Ok(false) => {
            let _ = std::fs::remove_file(&tmp);
            return library_full(&app);
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return (StatusCode::BAD_REQUEST, format!("the file did not arrive: {e}"))
                .into_response();
        }
    }
    let result = blocking(move || {
        let r = store.merge_from_file(&tmp);
        let _ = std::fs::remove_file(&tmp);
        r
    })
    .await;
    app.gallery.touched(&user.id);
    app.gallery.setting_changed(gallery::THEMES.key);
    app.gallery.setting_changed(gallery::DESIGN_SYSTEMS.key);
    match result {
        Ok(Ok(counts)) => reply(Ok(counts)),
        // The caller sent something that is not a usable TenKts file: say why.
        Ok(Err(e)) => reply(Err(tenkts_store::db::msg(e.to_string()))),
        Err(resp) => resp,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_per_address_counts_one_network() {
        let ip = |s: &str| one_network(s.parse().unwrap());
        assert_eq!(ip("2001:db8:1:2:aaaa::1"), ip("2001:db8:1:2:bbbb::2"));
        assert_ne!(ip("2001:db8:1:2::1"), ip("2001:db8:1:3::1"));
        assert_eq!(ip("::ffff:192.0.2.1"), ip("192.0.2.1"));
    }

    #[test]
    fn a_trusted_proxy_may_say_who_it_forwards_and_anyone_else_may_not() {
        let trusted: Vec<_> = parse_networks("172.16.0.0/12, fd00::/8,10.1.2.3")
            .into_iter()
            .map(Result::unwrap)
            .collect();
        let from = |peer: &str, forwarded: &str| {
            let mut headers = HeaderMap::new();
            headers.insert("x-forwarded-for", forwarded.parse().unwrap());
            let mut extensions = Extensions::new();
            extensions.insert(ConnectInfo(SocketAddr::new(peer.parse().unwrap(), 1234)));
            client_ip_with(&headers, &extensions, &trusted).map(|ip| ip.to_string())
        };
        let visitor = Some("203.0.113.7".to_string());
        // nginx in another container, on this machine, or on a listed address.
        assert_eq!(from("172.18.0.5", "198.51.100.1, 203.0.113.7"), visitor);
        assert_eq!(from("127.0.0.1", "203.0.113.7"), visitor);
        assert_eq!(from("10.1.2.3", "203.0.113.7"), visitor);
        assert_eq!(from("::ffff:172.18.0.5", "203.0.113.7"), visitor);
        // Anyone else is who they are, whatever they say.
        assert_eq!(from("10.1.2.4", "203.0.113.7").as_deref(), Some("10.1.2.4"));
        assert_eq!(from("192.0.2.9", "203.0.113.7").as_deref(), Some("192.0.2.9"));
        assert_eq!(from("172.32.0.1", "203.0.113.7").as_deref(), Some("172.32.0.1"));
        // What cannot be read is left out.
        assert!(parse_networks("10.0.0.0/33,nope, ,::1/129")
            .iter()
            .all(Result::is_err));
        assert_eq!(parse_networks("0.0.0.0/0")[0], Ok(("0.0.0.0".parse().unwrap(), 0)));
    }

    #[test]
    fn a_guest_cannot_rename_a_file_into_another_type() {
        let rename = |name: &str| serde_json::json!([1, name, "", []]);
        assert!(forbidden(Role::Guest, "vfile_update", &rename("a.exe")).is_some());
        assert!(forbidden(Role::Guest, "vfile_update", &rename("a.txt")).is_none());
        assert!(forbidden(Role::PowerUser, "vfile_update", &rename("a.exe")).is_none());
    }

    #[test]
    fn roles_limit_what_reaches_the_library() {
        let new_app = serde_json::json!(["p", "T", "<p>", "anthropic", "m", ""]);
        let copy = serde_json::json!(["p", "T", "<p>", "shared", "", ""]);
        let share = serde_json::json!([1, true]);
        let unshare = serde_json::json!([1, false]);
        let edit = serde_json::json!([1, "r", "<p>", "p", "m"]);
        let theme = serde_json::json!(["custom_themes", "[]"]);
        let origin = serde_json::json!(["origin.7", "3/9"]);
        for role in [Role::Administrator, Role::PowerUser, Role::User] {
            assert!(forbidden(role, "insert_app", &new_app).is_none());
            assert!(forbidden(role, "set_app_public", &share).is_none());
            assert!(forbidden(role, "update_app", &edit).is_none());
            assert!(forbidden(role, "meta_set", &theme).is_none());
        }
        assert!(forbidden(Role::Guest, "insert_app", &new_app).is_some());
        assert!(forbidden(Role::Guest, "insert_app", &copy).is_none());
        assert!(forbidden(Role::Guest, "set_app_public", &share).is_some());
        assert!(forbidden(Role::Guest, "set_app_public", &unshare).is_none());
        assert!(forbidden(Role::Guest, "update_app", &edit).is_some());
        assert!(forbidden(Role::Guest, "step_version", &serde_json::json!([1, -1])).is_some());
        assert!(forbidden(Role::Guest, "meta_set", &theme).is_some());
        assert!(forbidden(Role::Guest, "meta_set", &origin).is_none());
        assert!(forbidden(Role::Guest, "list_apps", &Value::Null).is_none());
        for role in [Role::Administrator, Role::PowerUser] {
            assert!(forbidden(role, "purge_all", &Value::Null).is_none());
        }
        for role in [Role::User, Role::Guest] {
            assert!(forbidden(role, "purge_all", &Value::Null).is_some());
        }
        // Everyone reads statistics: their own, or the server's for an administrator.
        for role in Role::ALL {
            assert!(forbidden(role, "stats", &Value::Null).is_none());
        }
    }

    #[test]
    fn accounts_and_libraries_share_one_database_file() {
        let dir = std::env::temp_dir().join(format!("tenkts-one-db-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = database_file(&dir).unwrap();
        let auth = Auth::open(&file, vec![], "", Allow::parse("*")).unwrap();
        let libraries = Libraries::in_folder(file.clone()).unwrap();
        let (_, ann) = auth
            .register("ann@x.test", "correct horse battery", "Ann")
            .unwrap();
        libraries
            .of(&ann)
            .unwrap()
            .insert_app("timer", "Timer", "<p>t</p>", "p", "m", "")
            .unwrap();
        auth.record_error(Some(&ann.id), &auth::ErrorReport::default())
            .unwrap();
        assert_eq!(libraries.of(&ann).unwrap().count_apps().unwrap(), 1);
        assert_eq!(auth.users().len(), 1);
        let files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert!(
            files
                .iter()
                .all(|f| f.to_string_lossy().starts_with(DATABASE_FILE) || f == auth::SECRET_FILE),
            "{files:?}"
        );
        // A folder of the old layout is refused instead of getting an empty database.
        let old = dir.join("old");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("accounts.sqlite"), b"").unwrap();
        assert!(database_file(&old).is_err());
        drop((auth, libraries));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deleting_an_account_takes_its_library_and_leaves_the_others() {
        let dir = std::env::temp_dir().join(format!("tenkts-delete-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = database_file(&dir).unwrap();
        let auth = Auth::open(&file, vec![], "", Allow::parse("*")).unwrap();
        let libraries = Libraries::in_folder(file.clone()).unwrap();
        let (token, ann) = auth
            .register("ann@x.test", "correct horse battery", "Ann")
            .unwrap();
        let (_, bob) = auth
            .register("bob@x.test", "correct horse battery", "Bob")
            .unwrap();
        for who in [&ann, &bob] {
            libraries
                .of(who)
                .unwrap()
                .insert_app("timer", "Timer", "<p>t</p>", "p", "m", "")
                .unwrap();
        }
        auth.record_error(Some(&ann.id), &auth::ErrorReport::default())
            .unwrap();
        let liked = auth::Feedback {
            stars: 5,
            message: "nice".into(),
            ..Default::default()
        };
        auth.record_feedback(Some(&ann.id), &liked).unwrap();

        assert!(auth
            .delete_user("nobody@x.test")
            .unwrap_err()
            .starts_with("no account"));
        let gone = auth.delete_user("Ann@X.test").unwrap();
        assert!(gone.iter().any(|(t, n)| t == "apps" && *n == 1), "{gone:?}");
        assert!(auth.user_for_token(&token).is_none());
        assert_eq!(auth.users().len(), 1);
        // Their feedback stays, no longer linked to them.
        assert_eq!(auth.feedback(), vec![(5, "nice".to_string(), None)]);
        drop(libraries);
        let libraries = Libraries::in_folder(file.clone()).unwrap();
        assert_eq!(libraries.of(&ann).unwrap().count_apps().unwrap(), 0);
        assert_eq!(libraries.of(&bob).unwrap().count_apps().unwrap(), 1);
        drop((auth, libraries));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_servers_own_errors_are_kept_once_a_minute() {
        let auth = Arc::new(Auth::in_memory(
            vec![],
            "https://tenkts.test",
            Allow::parse("*"),
        ));
        install_error_reporting(auth.clone());
        report_server_error("startup", "cannot listen", "");
        report_server_error("startup", "cannot listen", "");
        report_server_error("server", "other", "GET /v1/x");
        // Kept by the sink's thread, so give it a moment.
        let start = Instant::now();
        while auth.error_reports().len() < 2 && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            auth.error_reports(),
            vec![
                ("startup".to_string(), "cannot listen".to_string()),
                ("server".to_string(), "other".to_string())
            ]
        );
    }
}
