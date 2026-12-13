//! The HTTP API between the desktop app and `tenkts-server`.
//!
//! Every `Store` method is one call: `POST /v1/rpc/<method>` with the
//! arguments as a JSON array (`[]`-less methods send `null`), answered with
//! `{"ok": <result>}` or `{"error": {"kind": "no_rows" | "msg", "message": …}}`
//! (HTTP 200 for both: the request itself worked). The rest are plain
//! endpoints for whole files:
//!
//! | endpoint | purpose |
//! |---|---|
//! | `GET /v1/health` | `{"name", "version", "protocol", …}`, with `releases` (`{desktop, ios, android}`, each `{latest, minimum, url, notes}`) for the apps the server announces a release of, and `release` (the desktop's, for older desktop apps); no token needed |
//! | `POST /v1/files` | store a virtual file: body = bytes, header `X-TenKts-File` = base64 of the `NewVFile` JSON |
//! | `GET /v1/files/<id>/data` | the bytes of a virtual file (404 when there is none) |
//! | `GET /v1/export` | a SQLite snapshot of the whole library |
//! | `POST /v1/merge` | body = a TenKts SQLite file; adds what is missing, answers `{"ok": counts}` |
//!
//! Everything but `health` and `auth/*` needs `Authorization: Bearer <token>`,
//! where the token is the session a person gets by signing in with Google or
//! GitHub. Each person has a library of their own on the server.
//!
//! | sign-in endpoint | purpose |
//! |---|---|
//! | `POST /v1/auth/start` | `{"provider"}` → `{login_id, poll_key, url}`; open `url` in a browser |
//! | `GET /v1/auth/callback/<provider>` | where Google / GitHub / Apple send the browser back |
//! | `POST /v1/auth/register` | `{email, password, name}` → `{token, user}`; a new account with a password |
//! | `POST /v1/auth/password` | `{email, password}` → `{token, user}` |
//! | `POST /v1/auth/poll` | `{login_id, poll_key}` → `pending`, `ok` with the session token, or `error` |
//! | `GET`, `POST /v1/auth/verify` | the mailed link's page and its button, confirming the address of a password account |
//! | `GET /v1/auth/me` | the signed-in person (needs the token) |
//! | `POST /v1/auth/logout` | ends the session (needs the token) |
//! | `POST /v1/auth/resend-confirmation` | mails a new link to confirm the address of a password account (needs the token) |
//! | `GET`, `PUT`, `DELETE /v1/account/avatar` | the person's picture as the image's bytes; `GET` answers 204 when there is none (needs the token) |
//!
//! `dispatch` is the server end, `ApiStore` the client end. Both are driven by
//! the method list in `store.rs`, and `testing::conformance` runs the same
//! checks against `SqliteStore` and `ApiStore` so they cannot drift apart.

use crate::{
    db::{self, Error},
    store::Store,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;

/// Bumped when a request or answer changes incompatibly.
pub const PROTOCOL: u32 = 2;
/// Header carrying the `NewVFile` of `POST /v1/files`.
pub const FILE_HEADER: &str = "X-TenKts-File";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Health {
    pub name: String,
    pub version: String,
    pub protocol: u32,
    /// The ways to sign in (`google`, `github`, `apple`, `password`).
    #[serde(default)]
    pub auth: Vec<String>,
    /// Whether the server has ratings on (`tinker-cli capabilities`). Older servers
    /// do not say; they have them.
    #[serde(default = "ratings_default")]
    pub ratings: bool,
    /// Whether the apps offer Ask a question (`tinker-cli capabilities`). Older
    /// servers do not say; they have it.
    #[serde(default = "chat_default")]
    pub chat: bool,
    /// Whether the server sends email for people (`TENKTS_SERVER_SMTP_HOST`, `POST /v1/mail/send`).
    /// Older servers do not say; they do not.
    #[serde(default)]
    pub mail: bool,
    /// Largest file, in bytes, a person may add themselves
    /// (`TENKTS_SERVER_MAX_UPLOAD_MB`). Older servers do not say.
    #[serde(default = "max_upload_default")]
    pub max_upload: u64,
    /// The desktop app's newest release, to nudge older copies to update
    /// (`TENKTS_SERVER_LATEST_VERSION`). Older servers, and servers that do not
    /// set it, do not say. The same as `releases.desktop`, kept for desktop apps
    /// that only read this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<Release>,
    /// The newest release of each app (`tinker-cli release set --platform`).
    /// Older servers do not say: they only have `release`, which is the desktop's.
    #[serde(default, skip_serializing_if = "Releases::is_empty")]
    pub releases: Releases,
    /// Whether `GET /v1/public/apps` answers pages and `.../info` exists. Older servers
    /// do not say; they only have the whole list.
    #[serde(default)]
    pub public_pages: bool,
    /// The super node for shared data on GUN (`wss://…/gun`), when the server has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gun_relay: Option<String>,
    /// The pub of the super node's arbiter, whose claim decisions clients trust.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gun_arbiter: Option<String>,
}

/// Which app a release is for: each has its own version numbers and its own
/// download page (an app store, for the phones).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Desktop,
    Ios,
    Android,
}

impl Platform {
    pub const ALL: [Platform; 3] = [Platform::Desktop, Platform::Ios, Platform::Android];

    pub fn as_str(self) -> &'static str {
        match self {
            Platform::Desktop => "desktop",
            Platform::Ios => "ios",
            Platform::Android => "android",
        }
    }

    /// `desktop`, `ios` or `android`, in any case.
    pub fn parse(s: &str) -> Option<Platform> {
        Platform::ALL
            .into_iter()
            .find(|p| p.as_str().eq_ignore_ascii_case(s.trim()))
    }
}

/// The newest release of each app, as the server announces them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Releases {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop: Option<Release>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ios: Option<Release>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub android: Option<Release>,
}

impl Releases {
    pub fn is_empty(&self) -> bool {
        self.desktop.is_none() && self.ios.is_none() && self.android.is_none()
    }

    pub fn get(&self, p: Platform) -> Option<&Release> {
        match p {
            Platform::Desktop => self.desktop.as_ref(),
            Platform::Ios => self.ios.as_ref(),
            Platform::Android => self.android.as_ref(),
        }
    }

    pub fn set(&mut self, p: Platform, r: Option<Release>) {
        match p {
            Platform::Desktop => self.desktop = r,
            Platform::Ios => self.ios = r,
            Platform::Android => self.android = r,
        }
    }
}

/// One app's newest release, as the server announces it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// The newest version, e.g. `0.3.0`.
    pub latest: String,
    /// Copies older than this are told on every start that they must update
    /// (empty: none must).
    #[serde(default)]
    pub minimum: String,
    /// The https page to download it from.
    #[serde(default)]
    pub url: String,
    /// A line on what is new, shown as it is.
    #[serde(default)]
    pub notes: String,
}

/// What to tell a copy of the app that is older than the newest release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Nudge {
    pub current: String,
    pub latest: String,
    pub url: String,
    pub notes: String,
    /// Older than the minimum: the update is not optional.
    pub required: bool,
}

impl Release {
    /// The nudge for a copy at version `current`, or `None` when it is up to date
    /// (or either version cannot be read: better no nudge than a wrong one).
    pub fn nudge(&self, current: &str) -> Option<Nudge> {
        let now = parse_version(current)?;
        let latest = parse_version(&self.latest)?;
        if now >= latest {
            return None;
        }
        let required = parse_version(&self.minimum).is_some_and(|min| now < min);
        Some(Nudge {
            current: current.trim().to_string(),
            latest: self
                .latest
                .trim()
                .trim_start_matches(['v', 'V'])
                .to_string(),
            url: self.url.trim().to_string(),
            notes: self.notes.trim().to_string(),
            required,
        })
    }
}

/// Whether `v` reads as a version (`1.2.3`, `v1.2`, `1.2.3-beta`).
pub fn is_version(v: &str) -> bool {
    parse_version(v).is_some()
}

/// `1.2.3`, `v1.2`, `1.2.3-beta` → `[1, 2, 3]`, missing parts being 0. A
/// pre-release or build suffix is ignored.
fn parse_version(v: &str) -> Option<[u64; 3]> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let core = v.split(['-', '+']).next()?;
    if core.is_empty() {
        return None;
    }
    let mut out = [0u64; 3];
    for (i, part) in core.split('.').enumerate() {
        *out.get_mut(i)? = part.parse().ok()?;
    }
    Some(out)
}

fn ratings_default() -> bool {
    true
}

fn chat_default() -> bool {
    true
}

fn max_upload_default() -> u64 {
    crate::files::DEFAULT_UPLOAD_LIMIT
}

/// A person with an account on the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthUser {
    pub id: String,
    pub email: String,
    pub name: String,
    /// What the person may do. Older servers do not say; everyone on them is an administrator.
    #[serde(default)]
    pub role: Role,
}

/// What a person with an account on a server may do with the app.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    /// Everything: building apps, choosing the model.
    #[default]
    Administrator,
    /// Everything an administrator does except the Model menu: they use the
    /// model the server gives them.
    PowerUser,
    /// The same rights as a user, given only by an administrator.
    VerifiedUser,
    /// Builds, changes and shares apps, themes and design systems; no Tools
    /// menu (but themes, art and design systems), no debug window, no Model menu.
    User,
    /// Browses the gallery, copies apps and runs their copies; no model at all.
    /// Also any role this build does not know, so a newer server's roles get the least.
    #[serde(other)]
    Guest,
}

impl Role {
    pub const ALL: [Role; 5] = [
        Role::Administrator,
        Role::PowerUser,
        Role::VerifiedUser,
        Role::User,
        Role::Guest,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Role::Administrator => "administrator",
            Role::PowerUser => "power-user",
            Role::VerifiedUser => "verified-user",
            Role::User => "user",
            Role::Guest => "guest",
        }
    }

    pub fn from_key(key: &str) -> Option<Role> {
        let key = key.trim().to_lowercase().replace('_', "-");
        Role::ALL.into_iter().find(|r| r.key() == key)
    }

    /// May ask the model for anything, and change apps.
    pub fn uses_model(self) -> bool {
        self != Role::Guest
    }

    /// May add apps to the library other than copies from the gallery, share
    /// them, and make themes and design systems.
    pub fn creates_apps(self) -> bool {
        self != Role::Guest
    }

    /// May use the Tools menu (files, folders, connectors, sound fonts,
    /// security, statistics, import and export of everything, the deleted
    /// apps) and the debug window.
    pub fn uses_tools(self) -> bool {
        matches!(self, Role::Administrator | Role::PowerUser)
    }

    /// May use the Model menu: the provider, the model, the effort, the system
    /// prompts and the model's tools.
    pub fn changes_model(self) -> bool {
        self == Role::Administrator
    }

    /// May use a model provider of their own instead of the server's, with
    /// their own key. The server's model login stays as the server set it.
    pub fn picks_provider(self) -> bool {
        self.uses_model()
    }
}

/// The model provider and credentials the server gives the person who signed
/// in (`GET /v1/model-login`). The app keeps it in memory only.
#[derive(Clone, Serialize, Deserialize)]
pub struct ModelLogin {
    pub name: String,
    /// The app's provider key: `anthropic`, `openai`, `opencode-go`, `mistral`, `openrouter`, `local` or `custom`.
    pub provider: String,
    #[serde(default)]
    pub api_key: String,
    /// Empty: the provider's usual address.
    #[serde(default)]
    pub base_url: String,
    /// Empty: the person picks.
    #[serde(default)]
    pub model: String,
    /// The model's context window in tokens; 0: the usual one for the model.
    #[serde(default)]
    pub context_window: u64,
}

impl std::fmt::Debug for ModelLogin {
    // Never print the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ModelLogin({} / {})", self.name, self.provider)
    }
}

/// The prompt clarifier the server gives the person who signed in
/// (`GET /v1/clarifier-login`): TypeSafe's Jev, asked before the prompt coach
/// (`tinker_core::clarify`). The app keeps it in memory only.
#[derive(Clone, Serialize, Deserialize)]
pub struct ClarifierLogin {
    pub endpoint: String,
    pub api_key: String,
    pub model: String,
}

impl std::fmt::Debug for ClarifierLogin {
    // Never print the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ClarifierLogin({} / {})", self.endpoint, self.model)
    }
}

/// A signed-in session: answer to registering or signing in with a password.
#[derive(Debug, Serialize, Deserialize)]
pub struct Session {
    pub token: String,
    pub user: AuthUser,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PasswordRequest {
    pub email: String,
    pub password: String,
    /// Only when registering.
    #[serde(default)]
    pub name: String,
    /// The app's interface language (`de-formal`), for the email that confirms the address.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub language: String,
    /// Only when registering: the invite code typed on the card, if any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub invite: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StartRequest {
    pub provider: String,
    /// From the create-your-account card: the invite code typed there, if any. It counts
    /// only if the sign-in makes an account.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub invite: String,
}

/// Answer to `POST /v1/auth/start`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignInStart {
    pub login_id: String,
    /// Secret that only this client holds: needed to collect the session.
    pub poll_key: String,
    /// Where to send the person's browser.
    pub url: String,
    /// Shown in the app and again by the server's page, so the person can
    /// tell that the browser belongs to this sign-in.
    #[serde(default)]
    pub code: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PollRequest {
    pub login_id: String,
    pub poll_key: String,
}

/// Answer to `POST /v1/auth/poll`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SignInPoll {
    Pending,
    Ok { token: String, user: AuthUser },
    Error { message: String },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct WireError {
    pub kind: String,
    pub message: String,
}

impl From<&Error> for WireError {
    fn from(e: &Error) -> Self {
        match e {
            Error::NoRows => WireError {
                kind: "no_rows".into(),
                message: e.to_string(),
            },
            Error::Msg(m) => WireError {
                kind: "msg".into(),
                message: m.clone(),
            },
        }
    }
}

impl From<WireError> for Error {
    fn from(w: WireError) -> Self {
        if w.kind == "no_rows" {
            Error::NoRows
        } else {
            Error::Msg(w.message)
        }
    }
}

/// What a request body (or any answer) looks like.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Ok(Value),
    Error(WireError),
}

// ------------------------------------------------------------------ the server end

#[derive(Debug)]
pub enum DispatchError {
    UnknownMethod(String),
    BadArguments(String),
    Store(Error),
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T, DispatchError> {
    serde_json::from_value(args).map_err(|e| DispatchError::BadArguments(e.to_string()))
}

fn ok<T: Serialize>(v: T) -> Result<Value, DispatchError> {
    serde_json::to_value(v).map_err(|e| DispatchError::Store(db::msg(e.to_string())))
}

fn res<T: Serialize>(r: db::Result<T>) -> Result<Value, DispatchError> {
    ok(r.map_err(DispatchError::Store)?)
}

/// Run one `POST /v1/rpc/<method>` against `store`.
#[rustfmt::skip]
#[allow(clippy::unit_arg)]
pub fn dispatch(store: &dyn Store, method: &str, args: Value) -> Result<Value, DispatchError> {
    let a = args;
    match method {
        "allowed_hosts" => ok(store.allowed_hosts()),
        "allow_host" => { let (h,): (String,) = parse(a)?; ok(store.allow_host(&h)) }
        "remove_host" => { let (h,): (String,) = parse(a)?; ok(store.remove_host(&h)) }
        "folders" => ok(store.folders()),
        "add_folder" => { let (n, p): (String, String) = parse(a)?; res(store.add_folder(&n, &p)) }
        "remove_folder" => { let (n,): (String,) = parse(a)?; res(store.remove_folder(&n)) }

        "vfile_get" => { let (id,): (i64,) = parse(a)?; ok(store.vfile_get(id)) }
        "vfile_list" => { let (q, m, t, l): (String, String, String, usize) = parse(a)?; res(store.vfile_list(&q, &m, &t, l)) }
        "vfile_update" => { let (id, n, d, t): (i64, String, String, Vec<String>) = parse(a)?; res(store.vfile_update(id, &n, &d, &t)) }
        "vfile_opened" => { let (id,): (i64,) = parse(a)?; ok(store.vfile_opened(id)) }
        "vfile_delete" => { let (id,): (i64,) = parse(a)?; res(store.vfile_delete(id)) }
        "vfile_folder" => { let (f,): (Option<i64>,) = parse(a)?; res(store.vfile_folder(f)) }
        "vfile_move" => { let (id, f): (i64, Option<i64>) = parse(a)?; res(store.vfile_move(id, f)) }
        "vfolders" => res(store.vfolders()),
        "vfolder_create" => { let (p, n): (Option<i64>, String) = parse(a)?; res(store.vfolder_create(p, &n)) }
        "vfolder_rename" => { let (id, n): (i64, String) = parse(a)?; res(store.vfolder_rename(id, &n)) }
        "vfolder_move" => { let (id, p): (i64, Option<i64>) = parse(a)?; res(store.vfolder_move(id, p)) }
        "vfolder_delete" => { let (id,): (i64,) = parse(a)?; res(store.vfolder_delete(id)) }

        "meta_get" => { let (k,): (String,) = parse(a)?; ok(store.meta_get(&k)) }
        "meta_set" => { let (k, v): (String, String) = parse(a)?; ok(store.meta_set(&k, &v)) }
        "meta_delete" => { let (k,): (String,) = parse(a)?; ok(store.meta_delete(&k)) }
        "connector_values" => { let (id,): (String,) = parse(a)?; ok(store.connector_values(&id)) }
        "set_connector_values" => { let (id, v): (String, Vec<(String, String, bool)>) = parse(a)?; res(store.set_connector_values(&id, &v)) }
        "connector_enabled" => { let (id,): (String,) = parse(a)?; ok(store.connector_enabled(&id)) }
        "set_connector_enabled" => { let (id, e): (String, bool) = parse(a)?; ok(store.set_connector_enabled(&id, e)) }
        "delete_all_connectors" => ok(store.delete_all_connectors()),
        "delete_connector" => { let (id,): (String,) = parse(a)?; ok(store.delete_connector(&id)) }
        "plugin_approval" => { let (id,): (String,) = parse(a)?; ok(store.plugin_approval(&id)) }
        "set_plugin_approval" => { let (id, h): (String, String) = parse(a)?; ok(store.set_plugin_approval(&id, &h)) }
        "connector_states" => res(store.connector_states()),

        "log_prompt" => { let (t,): (String,) = parse(a)?; res(store.log_prompt(&t)) }
        "link_prompt" => { let (p, ap, c): (i64, i64, bool) = parse(a)?; res(store.link_prompt(p, ap, c)) }
        "insert_app" => { let (p, t, h, pr, m, l): (String, String, String, String, String, String) = parse(a)?; res(store.insert_app(&p, &t, &h, &pr, &m, &l)) }
        "set_prompt" => { let (id, p, t): (i64, String, String) = parse(a)?; res(store.set_prompt(id, &p, &t)) }
        "update_app" => { let (id, r, h, p, m): (i64, String, String, String, String) = parse(a)?; res(store.update_app(id, &r, &h, &p, &m)) }
        "edit_app" => { let (id, r, h, t): (i64, String, String, Option<String>) = parse(a)?; res(store.edit_app(id, &r, &h, t.as_deref())) }
        "app_infos" => { let (q, l): (String, usize) = parse(a)?; res(store.app_infos(&q, l)) }
        "app_source" => { let (id, v): (i64, Option<i64>) = parse(a)?; res(store.app_source(id, v)) }
        "version_row" => { let (id, v): (i64, i64) = parse(a)?; ok(store.version_row(id, v)) }
        "versions" => { let (id,): (i64,) = parse(a)?; res(store.versions(id)) }
        "version_diff" => { let (id, v): (i64, i64) = parse(a)?; res(store.version_diff(id, v)) }
        "restore_version" => { let (id, v): (i64, i64) = parse(a)?; res(store.restore_version(id, v)) }
        "step_version" => { let (id, d): (i64, i64) = parse(a)?; res(store.step_version(id, d)) }
        "touch" => { let (id,): (i64,) = parse(a)?; res(store.touch(id)) }
        "get" => { let (id,): (i64,) = parse(a)?; res(store.get(id)) }
        "rank" => { let (p, m, l): (String, f32, usize) = parse(a)?; res(store.rank(&p, m, l)) }
        "recent_prompts" => { let (l,): (usize,) = parse(a)?; res(store.recent_prompts(l)) }
        "prompt_threads" => { let (l,): (usize,) = parse(a)?; res(store.prompt_threads(l)) }
        "set_prompt_root" => { let (p, r): (i64, Option<i64>) = parse(a)?; res(store.set_prompt_root(p, r)) }
        "delete_prompt" => { let (t, th): (String, bool) = parse(a)?; res(store.delete_prompt(&t, th)) }
        "find_by_html" => { let (h,): (String,) = parse(a)?; res(store.find_by_html(&h)) }
        "meta" => { let (id,): (i64,) = parse(a)?; res(store.meta(id)) }
        "list_apps" => res(store.list_apps()),
        "set_app_public" => { let (id, p): (i64, bool) = parse(a)?; res(store.set_app_public(id, p)) }
        "categories" => res(store.categories()),
        "set_app_category" => { let (id, c): (i64, String) = parse(a)?; res(store.set_app_category(id, &c)) }
        "set_app_design_system" => { let (id, n): (i64, Option<String>) = parse(a)?; res(store.set_app_design_system(id, n.as_deref())) }
        "set_app_citations" => { let (id, c): (i64, String) = parse(a)?; res(store.set_app_citations(id, &c)) }
        "app_citations" => { let (id,): (i64,) = parse(a)?; res(store.app_citations(id)) }
        "set_app_title" => { let (id, t): (i64, String) = parse(a)?; res(store.set_app_title(id, &t)) }
        "set_app_completed" => { let (id, c): (i64, bool) = parse(a)?; res(store.set_app_completed(id, c)) }
        "app_completed" => { let (id,): (i64,) = parse(a)?; res(store.app_completed(id)) }
        "set_app_thumb" => { let (id, d): (i64, Option<String>) = parse(a)?; res(store.set_app_thumb(id, d.as_deref())) }
        "app_thumbs" => res(store.app_thumbs()),
        "app_thumb_revs" => res(store.app_thumb_revs()),
        "app_briefs" => { let (l,): (usize,) = parse(a)?; res(store.app_briefs(l)) }
        "apps_page" => { let (q,): (crate::model::AppsQuery,) = parse(a)?; res(store.apps_page(&q)) }
        "app_revs" => res(store.app_revs()),
        "apps_by_ids" => { let (ids,): (Vec<i64>,) = parse(a)?; res(store.apps_by_ids(&ids)) }
        "vfile_page" => { let (q,): (crate::files::VFileQuery,) = parse(a)?; res(store.vfile_page(&q)) }
        "app_thumb" => { let (id,): (i64,) = parse(a)?; res(store.app_thumb(id)) }
        "set_app_anon_readable" => { let (id, r): (i64, bool) = parse(a)?; res(store.set_app_anon_readable(id, r)) }
        "app_anon_readable" => { let (id,): (i64,) = parse(a)?; res(store.app_anon_readable(id)) }
        "set_app_prompts_public" => { let (id, p): (i64, bool) = parse(a)?; res(store.set_app_prompts_public(id, p)) }
        "app_prompts_public" => { let (id,): (i64,) = parse(a)?; res(store.app_prompts_public(id)) }
        "set_app_description" => { let (id, d): (i64, String) = parse(a)?; res(store.set_app_description(id, &d)) }
        "app_description" => { let (id,): (i64,) = parse(a)?; res(store.app_description(id)) }
        "app_public" => { let (id,): (i64,) = parse(a)?; res(store.app_public(id)) }
        "set_windows" => { let (id, w): (i64, crate::screen::Windows) = parse(a)?; res(store.set_windows(id, &w)) }

        "delete_current" => { let (id,): (i64,) = parse(a)?; res(store.delete_current(id)) }
        "restore_deleted" => { let (id, v): (i64, Option<i64>) = parse(a)?; res(store.restore_deleted(id, v)) }
        "deleted_items" => res(store.deleted_items()),
        "purge" => { let (id, v): (i64, Option<i64>) = parse(a)?; res(store.purge(id, v)) }
        "purge_all" => res(store.purge_all()),
        "delete_app" => { let (id,): (i64,) = parse(a)?; res(store.delete_app(id)) }
        "count_apps" => res(store.count_apps()),
        "clear_apps" => res(store.clear_apps()),

        "insert_turn" => { let (t,): (crate::model::TurnRecord,) = parse(a)?; res(store.insert_turn(&t)) }
        "stats" => res(store.stats()),

        // The two halves of `reseal_secrets`.
        "secret_rows" => res(store.secret_rows()),
        "apply_reseal" => {
            type Rows = Vec<(String, String, String, String)>;
            let (rows, meta): (Rows, Vec<(String, String)>) = parse(a)?;
            res(store.apply_reseal(&rows, &meta))
        }
        other => Err(DispatchError::UnknownMethod(other.to_string())),
    }
}

// ------------------------------------------------------------------ the client end

/// The headers an app sends with each request so the server can note, per session,
/// which version of the app and which operating system it runs on (`tinker-cli users list`).
pub const CLIENT_VERSION_HEADER: &str = "x-tinker-version";
pub const CLIENT_OS_HEADER: &str = "x-tinker-os";

#[cfg(feature = "client")]
pub use client::{set_client, ApiStore, SiteInfo, SitePage, SitePublishShared, SiteSpace};

#[cfg(feature = "client")]
mod client {
    use super::*;
    use crate::{
        files::NewVFile,
        model::{CachedApp, InboxApp, InboxItem, PublicApp, PublicPage, PublicQuery},
    };
    use base64::Engine;
    use std::{
        io::Read,
        path::Path,
        sync::{
            atomic::{AtomicBool, Ordering},
            RwLock,
        },
        time::Duration,
    };

    static CLIENT: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();

    /// Say which app this is (`0.9.1`, `windows x86_64`): every `ApiStore` opened after this
    /// sends both with each request. Unset (the server talking to another server, tests),
    /// nothing is sent.
    pub fn set_client(version: &str, os: &str) {
        let _ = CLIENT.set((version.to_string(), os.to_string()));
    }

    /// Your handle and published pages on a server (`GET /v1/site/me`).
    #[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
    pub struct SiteInfo {
        pub handle: Option<String>,
        /// Where published apps are served, e.g. `https://tinker.click`.
        pub site: String,
        pub pages: Vec<SitePage>,
        /// A handle to offer while there is none, made from the person's name or email.
        #[serde(default)]
        pub handle_suggestion: Option<String>,
    }

    /// One published page.
    #[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
    pub struct SitePage {
        pub slug: String,
        pub title: String,
        pub published_at: i64,
        #[serde(default)]
        pub url: Option<String>,
        /// The page's shared data on GUN, for a page that shares some.
        #[serde(default)]
        pub gun: Option<SiteSpace>,
    }

    /// Where a page's shared data is: the space `owner`/`uid` on GUN.
    #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct SiteSpace {
        pub owner: String,
        pub uid: String,
    }

    /// What `site_publish` sends about a page's shared data, and the pictures it shows.
    #[derive(Clone, Copy, Debug, Default)]
    pub struct SitePublishShared<'a> {
        /// The app's lasting id: the uid of its space.
        pub app: Option<&'a str>,
        /// The owner's GUN pub, for a page that shares data (the space is `{owner, uid: app}`).
        pub gun_owner: Option<&'a str>,
        /// The pictures the page shows, by SHA-256, uploaded before (`site_file_put`).
        pub files: &'a [String],
    }

    /// The library on a `tenkts-server`.
    pub struct ApiStore {
        base: String,
        /// The session token; empty until someone signs in.
        token: RwLock<String>,
        /// Set when the server refused the token: the session ended.
        unauthorized: AtomicBool,
        /// The ways the server offers to sign in.
        providers: Vec<String>,
        /// The server shows and takes ratings (asked when the app starts).
        ratings: bool,
        /// The server has Ask a question on (asked when the app starts).
        chat: bool,
        /// The last `model_login` sent none because the person's address is not confirmed.
        unconfirmed: AtomicBool,
        /// The app's interface language, sent where the server mails something (`set_language`).
        language: RwLock<String>,
        /// The server sends email for people.
        mail: bool,
        /// Largest file, in bytes, a person may add themselves.
        max_upload: u64,
        /// The server answers the public apps in pages.
        public_pages: bool,
        /// The super node for shared data on GUN and its arbiter (`/v1/health`).
        gun_relay: Option<String>,
        gun_arbiter: Option<String>,
        agent: ureq::Agent,
        #[cfg(test)]
        loopback: Option<std::sync::Arc<dyn Store>>,
    }

    fn describe(e: ureq::Error, base: &str) -> String {
        match e {
            ureq::Error::Status(401 | 403, _) => {
                format!("signed_out: not signed in to the API server at {base}")
            }
            ureq::Error::Status(code, resp) => {
                let body = resp.into_string().unwrap_or_default();
                format!(
                    "the API server at {base} answered {code} {}",
                    body.chars().take(200).collect::<String>()
                )
            }
            ureq::Error::Transport(t) => format!("could not reach the API server at {base}: {t}"),
        }
    }

    impl ApiStore {
        /// Connect with a session token and check that it is accepted.
        pub fn connect(url: &str, token: &str) -> anyhow::Result<Self> {
            let store = Self::open(url, Some(token))?;
            // The token is only checked by the data calls, so make one now.
            store
                .call::<i64>("count_apps", &())
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            Ok(store)
        }

        /// Reach the server and check that it speaks this protocol. The token
        /// (if any) is not checked: without one, `begin_signin` gets one.
        // The client header middleware returns ureq's own (large) error type.
        #[allow(clippy::result_large_err)]
        pub fn open(url: &str, token: Option<&str>) -> anyhow::Result<Self> {
            let base = url.trim().trim_end_matches('/').to_string();
            if !(base.starts_with("https://") || base.starts_with("http://")) {
                anyhow::bail!(
                    "the API url must start with https:// (or http:// for a local test server)"
                );
            }
            let mut builder = ureq::AgentBuilder::new()
                .user_agent(concat!("TenKts/", env!("CARGO_PKG_VERSION")))
                .timeout_connect(Duration::from_secs(10))
                .timeout_read(Duration::from_secs(120))
                .timeout_write(Duration::from_secs(120));
            if let Some((version, os)) = CLIENT.get() {
                builder =
                    builder.middleware(move |req: ureq::Request, next: ureq::MiddlewareNext| {
                        next.handle(
                            req.set(CLIENT_VERSION_HEADER, version)
                                .set(CLIENT_OS_HEADER, os),
                        )
                    });
            }
            let agent = builder.build();
            let health: Health = agent
                .get(&format!("{base}/v1/health"))
                .call()
                .map_err(|e| anyhow::anyhow!(describe(e, &base)))?
                .into_json()
                .map_err(|_| anyhow::anyhow!("{base} is not a Tinker server"))?;
            if health.name != "tenkts-server" {
                anyhow::bail!("{base} is not a Tinker server");
            }
            if health.protocol != PROTOCOL {
                anyhow::bail!(
                    "the server speaks protocol {} but this app speaks {}; update whichever is older",
                    health.protocol,
                    PROTOCOL
                );
            }
            Ok(ApiStore {
                token: RwLock::new(token.unwrap_or_default().to_string()),
                unauthorized: AtomicBool::new(false),
                providers: health.auth,
                ratings: health.ratings,
                chat: health.chat,
                unconfirmed: AtomicBool::new(false),
                language: RwLock::new(String::new()),
                mail: health.mail,
                max_upload: health.max_upload,
                public_pages: health.public_pages,
                gun_relay: health.gun_relay,
                gun_arbiter: health.gun_arbiter,
                base,
                agent,
                #[cfg(test)]
                loopback: None,
            })
        }

        /// Runs the requests in-process (no sockets), for tests.
        #[cfg(test)]
        pub fn loopback(store: std::sync::Arc<dyn Store>) -> Self {
            ApiStore {
                base: "loopback".into(),
                token: RwLock::new(String::new()),
                unauthorized: AtomicBool::new(false),
                providers: Vec::new(),
                ratings: true,
                chat: true,
                unconfirmed: AtomicBool::new(false),
                language: RwLock::new(String::new()),
                mail: false,
                max_upload: crate::files::DEFAULT_UPLOAD_LIMIT,
                public_pages: true,
                gun_relay: None,
                gun_arbiter: None,
                agent: ureq::agent(),
                loopback: Some(store),
            }
        }

        pub fn url(&self) -> &str {
            &self.base
        }

        /// Whether the server has ratings on. When it does not, show none and offer none.
        pub fn ratings_enabled(&self) -> bool {
            self.ratings
        }

        /// Whether the server has Ask a question on. When it does not, do not offer it.
        pub fn chat_enabled(&self) -> bool {
            self.chat
        }

        /// The last `model_login` sent none because the person has not confirmed their
        /// address yet (the link mailed when they registered).
        pub fn awaits_confirmation(&self) -> bool {
            self.unconfirmed.load(Ordering::SeqCst)
        }

        /// Whether the server sends email for people (`mail_send`).
        pub fn mail_enabled(&self) -> bool {
            self.mail
        }

        /// Largest file, in bytes, the server takes from a person adding one themselves.
        pub fn max_upload(&self) -> u64 {
            self.max_upload
        }

        /// The super node's relay and arbiter, when the server keeps shared data on GUN.
        pub fn gun(&self) -> Option<(&str, Option<&str>)> {
            self.gun_relay
                .as_deref()
                .map(|r| (r, self.gun_arbiter.as_deref()))
        }

        /// Keep the account's whole GUN key pair on the server (sealed there), registering
        /// its public halves, so the account's other devices sign as the same owner.
        pub fn gun_save_pair(&self, pair: &serde_json::Value) -> anyhow::Result<()> {
            self.agent
                .put(&format!("{}/v1/gun/key", self.base))
                .set("Authorization", &self.bearer())
                .send_json(
                    serde_json::json!({ "pub": pair["pub"], "epub": pair["epub"], "pair": pair }),
                )
                .map_err(|e| anyhow::anyhow!(describe(e, &self.base)))?;
            Ok(())
        }

        /// The account's GUN key pair as another of its devices kept it; `None` before any did.
        pub fn gun_pair(&self) -> anyhow::Result<Option<serde_json::Value>> {
            match self
                .agent
                .get(&format!("{}/v1/gun/pair", self.base))
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(r) => Ok(Some(r.into_json()?)),
                Err(ureq::Error::Status(404, _)) => Ok(None),
                Err(e) => Err(anyhow::anyhow!(describe(e, &self.base))),
            }
        }

        /// The keys and name of someone on this server, by address, to share data with them.
        pub fn gun_lookup(&self, email: &str) -> anyhow::Result<Option<serde_json::Value>> {
            match self
                .agent
                .get(&format!("{}/v1/gun/keys", self.base))
                .query("email", email)
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(r) => Ok(Some(r.into_json()?)),
                Err(ureq::Error::Status(404, _)) => Ok(None),
                Err(e) => Err(anyhow::anyhow!(describe(e, &self.base))),
            }
        }

        /// Have the super node keep app `uid`'s data although it is not published (shared
        /// with members only).
        pub fn gun_keep(&self, uid: &str) -> anyhow::Result<()> {
            self.agent
                .post(&format!("{}/v1/gun/spaces", self.base))
                .set("Authorization", &self.bearer())
                .send_json(serde_json::json!({ "uid": uid }))
                .map_err(|e| anyhow::anyhow!(describe(e, &self.base)))?;
            Ok(())
        }

        /// The ways the server offers to sign in.
        pub fn providers(&self) -> &[String] {
            &self.providers
        }

        /// There is a session token and the server has not refused it.
        pub fn is_signed_in(&self) -> bool {
            #[cfg(test)]
            if self.loopback.is_some() {
                return true;
            }
            !self.token.read().unwrap().is_empty() && !self.unauthorized.load(Ordering::SeqCst)
        }

        /// Use this session token from now on (empty: signed out).
        pub fn set_token(&self, token: &str) {
            *self.token.write().unwrap() = token.to_string();
            self.unauthorized.store(false, Ordering::SeqCst);
        }

        /// The app's interface language (`de-formal`): the email that confirms an address
        /// is written in it.
        pub fn set_language(&self, language: &str) {
            *self.language.write().unwrap() = language.to_string();
        }

        /// The session token in use (empty when signed out).
        pub fn token(&self) -> String {
            self.token.read().unwrap().clone()
        }

        fn bearer(&self) -> String {
            format!("Bearer {}", self.token.read().unwrap())
        }

        /// A failed request, as a message; a refused token ends the session.
        fn fail(&self, e: ureq::Error) -> String {
            if matches!(e, ureq::Error::Status(401, _)) {
                self.unauthorized.store(true, Ordering::SeqCst);
            }
            describe(e, &self.base)
        }

        /// Who the token belongs to; `None` when there is no valid session.
        pub fn me(&self) -> anyhow::Result<Option<AuthUser>> {
            if self.token.read().unwrap().is_empty() {
                return Ok(None);
            }
            match self
                .agent
                .get(&format!("{}/v1/auth/me", self.base))
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(r) => Ok(Some(r.into_json()?)),
                Err(ureq::Error::Status(401, _)) => {
                    self.unauthorized.store(true, Ordering::SeqCst);
                    Ok(None)
                }
                Err(e) => Err(anyhow::anyhow!(describe(e, &self.base))),
            }
        }

        /// The model login this server gives the signed-in person; `None` when the
        /// server has none (or is too old to know of them).
        pub fn model_login(&self) -> anyhow::Result<Option<ModelLogin>> {
            self.unconfirmed.store(false, Ordering::SeqCst);
            if self.token.read().unwrap().is_empty() {
                return Ok(None);
            }
            match self
                .agent
                .get(&format!("{}/v1/model-login", self.base))
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(r) if r.status() == 200 => Ok(Some(r.into_json()?)),
                Ok(r) => {
                    let unconfirmed = r.header("x-tinker-unconfirmed").is_some();
                    self.unconfirmed.store(unconfirmed, Ordering::SeqCst);
                    Ok(None)
                }
                Err(ureq::Error::Status(404, _)) => Ok(None),
                Err(e) => Err(anyhow::anyhow!(self.fail(e))),
            }
        }

        /// The signed-in person's plan and credit and what the server sells
        /// (`GET /v1/billing`); `None` signed out, or from a server too old to sell
        /// anything.
        pub fn billing(&self) -> anyhow::Result<Option<serde_json::Value>> {
            if self.token.read().unwrap().is_empty() {
                return Ok(None);
            }
            match self
                .agent
                .get(&format!("{}/v1/billing", self.base))
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(r) => Ok(Some(r.into_json()?)),
                Err(ureq::Error::Status(404 | 405, _)) => Ok(None),
                Err(e) => Err(anyhow::anyhow!(self.fail(e))),
            }
        }

        /// A link that opens the billing page in a browser, signed in as this person,
        /// once (`POST /v1/billing/link`). An `Err` carries the server's reason (it takes
        /// no payments, the account cannot buy).
        pub fn billing_link(&self) -> anyhow::Result<String> {
            let v: serde_json::Value = self
                .agent
                .post(&format!("{}/v1/billing/link", self.base))
                .set("Authorization", &self.bearer())
                .call()
                .map_err(|e| match e {
                    ureq::Error::Status(401, _) => anyhow::anyhow!(self.fail(e)),
                    ureq::Error::Status(_, r) => {
                        anyhow::anyhow!(r.into_string().unwrap_or_default())
                    }
                    e => anyhow::anyhow!(describe(e, &self.base)),
                })?
                .into_json()?;
            v["url"]
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| anyhow::anyhow!("The server sent no billing page."))
        }

        /// A failed account request, as the server's reason when it gave one.
        fn account_error(&self, e: ureq::Error) -> anyhow::Error {
            match e {
                ureq::Error::Status(401, _) => anyhow::anyhow!(self.fail(e)),
                ureq::Error::Status(_, r) => anyhow::anyhow!(r.into_string().unwrap_or_default()),
                e => anyhow::anyhow!(describe(e, &self.base)),
            }
        }

        /// What the signed-in person used of the model through the server, this month
        /// by model and by month for a year (`GET /v1/account/usage`); `None` from a
        /// server too old to say.
        pub fn account_usage(&self) -> anyhow::Result<Option<serde_json::Value>> {
            match self
                .agent
                .get(&format!("{}/v1/account/usage", self.base))
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(r) => Ok(Some(r.into_json()?)),
                Err(ureq::Error::Status(404 | 405, _)) => Ok(None),
                Err(e) => Err(self.account_error(e)),
            }
        }

        /// Everything the server keeps about the signed-in person outside their library
        /// (`GET /v1/account/data`).
        pub fn account_data(&self) -> anyhow::Result<serde_json::Value> {
            self.agent
                .get(&format!("{}/v1/account/data", self.base))
                .set("Authorization", &self.bearer())
                .call()
                .map_err(|e| self.account_error(e))?
                .into_json()
                .map_err(Into::into)
        }

        /// The signed-in person's library as a SQLite file at `dest`, whatever their role
        /// (`GET /v1/account/library`).
        pub fn account_library_to(&self, dest: &Path) -> anyhow::Result<()> {
            let resp = self
                .agent
                .get(&format!("{}/v1/account/library", self.base))
                .set("Authorization", &self.bearer())
                .call()
                .map_err(|e| self.account_error(e))?;
            if dest.exists() {
                std::fs::remove_file(dest)?;
            }
            let mut out = std::fs::File::create(dest)?;
            std::io::copy(&mut resp.into_reader(), &mut out)?;
            Ok(())
        }

        /// Delete the signed-in person's account and all that is theirs on the server
        /// (`DELETE /v1/account`); `email` is their address, typed again. An `Err` carries
        /// the server's reason (the only administrator, a plan that still renews).
        pub fn delete_account(&self, email: &str) -> anyhow::Result<()> {
            self.agent
                .delete(&format!("{}/v1/account", self.base))
                .set("Authorization", &self.bearer())
                .send_json(serde_json::json!({ "email": email }))
                .map_err(|e| self.account_error(e))?;
            self.set_token("");
            Ok(())
        }

        /// The signed-in person's picture and its kind (`GET /v1/account/avatar`); `None`
        /// when they have none, or the server is too old to keep one.
        pub fn avatar(&self) -> anyhow::Result<Option<(String, Vec<u8>)>> {
            if self.token.read().unwrap().is_empty() {
                return Ok(None);
            }
            let resp = match self
                .agent
                .get(&format!("{}/v1/account/avatar", self.base))
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(r) => r,
                Err(ureq::Error::Status(404 | 405, _)) => return Ok(None),
                Err(e) => return Err(self.account_error(e)),
            };
            if resp.status() == 204 {
                return Ok(None);
            }
            let mime = resp.content_type().to_string();
            let mut bytes = Vec::new();
            resp.into_reader().take(512 * 1024).read_to_end(&mut bytes)?;
            Ok(Some((mime, bytes)))
        }

        /// Set the signed-in person's picture (`PUT /v1/account/avatar`): PNG, JPEG or
        /// WebP of at most 256 KB. An `Err` carries the server's reason.
        pub fn set_avatar(&self, mime: &str, bytes: &[u8]) -> anyhow::Result<()> {
            self.agent
                .put(&format!("{}/v1/account/avatar", self.base))
                .set("Authorization", &self.bearer())
                .set("Content-Type", mime)
                .send_bytes(bytes)
                .map_err(|e| match e {
                    ureq::Error::Status(400, r) => {
                        let body = r.into_string().unwrap_or_default();
                        let reason = serde_json::from_str::<Value>(&body)
                            .ok()
                            .and_then(|v| v["error"].as_str().map(str::to_string))
                            .unwrap_or(body);
                        anyhow::anyhow!(reason)
                    }
                    ureq::Error::Status(404 | 405, _) => {
                        anyhow::anyhow!("This server does not keep pictures yet.")
                    }
                    e => self.account_error(e),
                })?;
            Ok(())
        }

        /// Remove the signed-in person's picture (`DELETE /v1/account/avatar`).
        pub fn remove_avatar(&self) -> anyhow::Result<()> {
            self.agent
                .delete(&format!("{}/v1/account/avatar", self.base))
                .set("Authorization", &self.bearer())
                .call()
                .map_err(|e| self.account_error(e))?;
            Ok(())
        }

        /// Mail the signed-in person a new link to confirm their address. An `Err`
        /// carries the server's reason (one went out moments ago, it sends no email).
        pub fn resend_confirmation(&self) -> anyhow::Result<()> {
            self.agent
                .post(&format!("{}/v1/auth/resend-confirmation", self.base))
                .set("Authorization", &self.bearer())
                .send_json(serde_json::json!({ "language": *self.language.read().unwrap() }))
                .map_err(|e| match e {
                    ureq::Error::Status(401 | 403, _) => anyhow::anyhow!(self.fail(e)),
                    ureq::Error::Status(_, r) => {
                        anyhow::anyhow!(r.into_string().unwrap_or_default())
                    }
                    e => anyhow::anyhow!(describe(e, &self.base)),
                })?;
            Ok(())
        }

        /// Forgot password: ask the server to mail `email` a link to set a new one. `Ok`
        /// whether or not the address has an account (the server does not tell); an `Err`
        /// carries the server's reason (it sends no email, too many attempts).
        pub fn forgot_password(&self, email: &str) -> anyhow::Result<()> {
            self.agent
                .post(&format!("{}/v1/auth/forgot", self.base))
                .send_json(serde_json::json!({
                    "email": email,
                    "language": *self.language.read().unwrap(),
                }))
                .map_err(|e| match e {
                    ureq::Error::Status(404, _) => anyhow::anyhow!(
                        "This server cannot reset passwords. Ask its administrator to set a new one."
                    ),
                    ureq::Error::Status(_, r) => {
                        anyhow::anyhow!(r.into_string().unwrap_or_default())
                    }
                    e => anyhow::anyhow!(describe(e, &self.base)),
                })?;
            Ok(())
        }

        /// The prompt clarifier this server gives the signed-in person; `None`
        /// when it has none, has it switched off, or is too old to know of it.
        pub fn clarifier_login(&self) -> anyhow::Result<Option<ClarifierLogin>> {
            if self.token.read().unwrap().is_empty() {
                return Ok(None);
            }
            match self
                .agent
                .get(&format!("{}/v1/clarifier-login", self.base))
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(r) if r.status() == 200 => Ok(Some(r.into_json()?)),
                Ok(_) | Err(ureq::Error::Status(404, _)) => Ok(None),
                Err(e) => Err(anyhow::anyhow!(self.fail(e))),
            }
        }

        /// Start a sign-in with `provider`; send the person's browser to `url`.
        /// `invite`: the code typed on the create-your-account card (empty for none).
        pub fn begin_signin(&self, provider: &str, invite: &str) -> anyhow::Result<SignInStart> {
            self.agent
                .post(&format!("{}/v1/auth/start", self.base))
                .send_json(StartRequest {
                    provider: provider.into(),
                    invite: invite.trim().into(),
                })
                .map_err(|e| match e {
                    ureq::Error::Status(_, r) => {
                        anyhow::anyhow!(r.into_string().unwrap_or_default())
                    }
                    e => anyhow::anyhow!(describe(e, &self.base)),
                })?
                .into_json()
                .map_err(Into::into)
        }

        /// Create an account with an email and password, and sign in to it.
        pub fn register(
            &self,
            email: &str,
            password: &str,
            name: &str,
        ) -> anyhow::Result<AuthUser> {
            self.register_with_invite(email, password, name, "")
        }

        /// `register` with the invite code typed on the card (empty for none).
        pub fn register_with_invite(
            &self,
            email: &str,
            password: &str,
            name: &str,
            invite: &str,
        ) -> anyhow::Result<AuthUser> {
            self.password_request("register", email, password, name, invite)
        }

        /// Sign in with an email and password.
        pub fn sign_in_with_password(
            &self,
            email: &str,
            password: &str,
        ) -> anyhow::Result<AuthUser> {
            self.password_request("password", email, password, "", "")
        }

        fn password_request(
            &self,
            what: &str,
            email: &str,
            password: &str,
            name: &str,
            invite: &str,
        ) -> anyhow::Result<AuthUser> {
            let session: Session = self
                .agent
                .post(&format!("{}/v1/auth/{what}", self.base))
                .send_json(PasswordRequest {
                    email: email.into(),
                    password: password.into(),
                    name: name.into(),
                    language: self.language.read().unwrap().clone(),
                    invite: invite.trim().into(),
                })
                .map_err(|e| match e {
                    ureq::Error::Status(_, r) => {
                        anyhow::anyhow!(r.into_string().unwrap_or_default())
                    }
                    e => anyhow::anyhow!(describe(e, &self.base)),
                })?
                .into_json()?;
            self.set_token(&session.token);
            Ok(session.user)
        }

        /// Has the person finished signing in? On success the token is in use.
        pub fn poll_signin(&self, start: &SignInStart) -> anyhow::Result<SignInPoll> {
            let poll: SignInPoll = self
                .agent
                .post(&format!("{}/v1/auth/poll", self.base))
                .send_json(
                    serde_json::json!({ "login_id": start.login_id, "poll_key": start.poll_key }),
                )
                .map_err(|e| anyhow::anyhow!(describe(e, &self.base)))?
                .into_json()?;
            if let SignInPoll::Ok { token, .. } = &poll {
                self.set_token(token);
            }
            Ok(poll)
        }

        /// End the session on the server and forget the token.
        pub fn sign_out(&self) {
            if !self.token.read().unwrap().is_empty() {
                let _ = self
                    .agent
                    .post(&format!("{}/v1/auth/logout", self.base))
                    .set("Authorization", &self.bearer())
                    .call();
            }
            self.set_token("");
        }

        fn rpc(&self, method: &str, args: Value) -> Result<Value, Error> {
            #[cfg(test)]
            if let Some(store) = &self.loopback {
                // Same JSON round trip as the wire.
                let args: Value = serde_json::from_str(&args.to_string()).unwrap();
                return match dispatch(store.as_ref(), method, args) {
                    Ok(v) => Ok(v),
                    Err(DispatchError::Store(e)) => Err(e),
                    Err(DispatchError::UnknownMethod(m)) => {
                        Err(db::msg(format!("unknown method {m}")))
                    }
                    Err(DispatchError::BadArguments(m)) => {
                        Err(db::msg(format!("bad arguments: {m}")))
                    }
                };
            }
            let resp = self
                .agent
                .post(&format!("{}/v1/rpc/{method}", self.base))
                .set("Authorization", &self.bearer())
                .send_json(args)
                .map_err(|e| db::msg(self.fail(e)))?;
            let reply: Reply = resp
                .into_json()
                .map_err(|e| db::msg(format!("unreadable answer from the API server: {e}")))?;
            match reply {
                Reply::Ok(v) => Ok(v),
                Reply::Error(e) => Err(e.into()),
            }
        }

        pub(crate) fn call<T: DeserializeOwned>(
            &self,
            method: &str,
            args: &impl Serialize,
        ) -> db::Result<T> {
            let args = serde_json::to_value(args).map_err(|e| db::msg(e.to_string()))?;
            let v = self.rpc(method, args)?;
            serde_json::from_value(v)
                .map_err(|e| db::msg(format!("unexpected answer to {method}: {e}")))
        }

        /// For methods that cannot fail as far as callers are concerned: a
        /// failure is logged and the default returned.
        pub(crate) fn call_plain<T: DeserializeOwned + Default>(
            &self,
            method: &str,
            args: &impl Serialize,
        ) -> T {
            self.call(method, args).unwrap_or_else(|e| {
                eprintln!("tenkts: {method} failed: {e}");
                T::default()
            })
        }

        /// `meta_get` that fails when the server could not be asked, rather
        /// than answering "no value" like the `Store` method.
        pub fn meta_lookup(&self, key: &str) -> db::Result<Option<String>> {
            self.call("meta_get", &(key,))
        }

        /// `meta_set` that reports a failure instead of only logging it.
        pub fn meta_store(&self, key: &str, value: &str) -> db::Result<()> {
            self.call("meta_set", &(key, value))
        }

        pub(crate) fn vfile_insert(
            &self,
            f: &NewVFile,
            data: &[u8],
        ) -> db::Result<(crate::files::VFile, bool)> {
            #[cfg(test)]
            if let Some(store) = &self.loopback {
                return store.vfile_insert(f, data);
            }
            let meta = base64::engine::general_purpose::STANDARD
                .encode(serde_json::to_vec(f).map_err(|e| db::msg(e.to_string()))?);
            let resp = self
                .agent
                .post(&format!("{}/v1/files", self.base))
                .set("Authorization", &self.bearer())
                .set(FILE_HEADER, &meta)
                .set("Content-Type", "application/octet-stream")
                .send_bytes(data)
                .map_err(|e| db::msg(self.fail(e)))?;
            match resp
                .into_json::<Reply>()
                .map_err(|e| db::msg(e.to_string()))?
            {
                Reply::Ok(v) => serde_json::from_value(v).map_err(|e| db::msg(e.to_string())),
                Reply::Error(e) => Err(e.into()),
            }
        }

        /// What other people on the server have made public.
        pub fn public_apps(&self) -> anyhow::Result<Vec<PublicApp>> {
            self.agent
                .get(&format!("{}/v1/public/apps", self.base))
                .set("Authorization", &self.bearer())
                .call()
                .map_err(|e| anyhow::anyhow!(self.fail(e)))?
                .into_json()
                .map_err(Into::into)
        }

        /// One page of the public apps. A server from before pages sends them all, and
        /// the page is made from those here.
        pub fn public_page(&self, query: &PublicQuery) -> anyhow::Result<PublicPage> {
            if !self.public_pages {
                return Ok(query.page_of(self.public_apps()?));
            }
            let (_, limit) = query.window();
            let mut request = self
                .agent
                .get(&format!("{}/v1/public/apps", self.base))
                .set("Authorization", &self.bearer())
                .query("limit", &limit.to_string());
            for (name, value) in [
                ("cursor", query.cursor.as_deref().unwrap_or_default()),
                ("q", &query.q),
                ("category", &query.category),
                ("design", &query.design),
                ("owner", &query.owner),
                ("sort", &query.sort),
                ("hide_mine", if query.hide_mine { "true" } else { "" }),
            ] {
                if !value.is_empty() {
                    request = request.query(name, value);
                }
            }
            request
                .call()
                .map_err(|e| anyhow::anyhow!(self.fail(e)))?
                .into_json()
                .map_err(Into::into)
        }

        /// What the gallery says about one public app; `None` when it is private or gone.
        pub fn public_app_info(&self, owner: &str, id: i64) -> anyhow::Result<Option<PublicApp>> {
            if !self.public_pages {
                let list = self.public_apps()?;
                return Ok(list.into_iter().find(|a| a.owner == owner && a.id == id));
            }
            let url = format!("{}/v1/public/apps/{owner}/{id}/info", self.base);
            match self
                .agent
                .get(&url)
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(r) => Ok(Some(r.into_json()?)),
                Err(ureq::Error::Status(404, _)) => Ok(None),
                Err(e) => Err(anyhow::anyhow!(self.fail(e))),
            }
        }

        /// The custom themes other people on the server have made public.
        pub fn public_themes(&self) -> anyhow::Result<Vec<Value>> {
            self.agent
                .get(&format!("{}/v1/public/themes", self.base))
                .set("Authorization", &self.bearer())
                .call()
                .map_err(|e| anyhow::anyhow!(self.fail(e)))?
                .into_json()
                .map_err(Into::into)
        }

        /// The design systems other people on the server have made public.
        pub fn public_design_systems(&self) -> anyhow::Result<Vec<Value>> {
            self.agent
                .get(&format!("{}/v1/public/design-systems", self.base))
                .set("Authorization", &self.bearer())
                .call()
                .map_err(|e| anyhow::anyhow!(self.fail(e)))?
                .into_json()
                .map_err(Into::into)
        }

        /// The same without their logos, which are large: see `public_theme`.
        pub fn public_themes_brief(&self) -> anyhow::Result<Vec<Value>> {
            if !self.public_pages {
                return self.public_themes();
            }
            self.agent
                .get(&format!("{}/v1/public/themes", self.base))
                .set("Authorization", &self.bearer())
                .query("brief", "true")
                .call()
                .map_err(|e| anyhow::anyhow!(self.fail(e)))?
                .into_json()
                .map_err(Into::into)
        }

        /// One theme someone else made public, with its logo; `None` when it is private or gone.
        pub fn public_theme(&self, id: &str) -> anyhow::Result<Option<Value>> {
            if !self.public_pages {
                let list = self.public_themes()?;
                return Ok(list.into_iter().find(|t| t["id"] == id));
            }
            let url = format!("{}/v1/public/themes/{id}", self.base);
            match self
                .agent
                .get(&url)
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(r) => Ok(Some(r.into_json()?)),
                Err(ureq::Error::Status(404, _)) => Ok(None),
                Err(e) => Err(anyhow::anyhow!(self.fail(e))),
            }
        }

        /// The same without their guides, which are long: see `public_design_system`.
        pub fn public_design_systems_brief(&self) -> anyhow::Result<Vec<Value>> {
            if !self.public_pages {
                return self.public_design_systems();
            }
            self.agent
                .get(&format!("{}/v1/public/design-systems", self.base))
                .set("Authorization", &self.bearer())
                .query("brief", "true")
                .call()
                .map_err(|e| anyhow::anyhow!(self.fail(e)))?
                .into_json()
                .map_err(Into::into)
        }

        /// One design system someone else made public; `None` when it is private or gone.
        pub fn public_design_system(&self, id: &str) -> anyhow::Result<Option<Value>> {
            if !self.public_pages {
                let list = self.public_design_systems()?;
                return Ok(list.into_iter().find(|d| d["id"] == id));
            }
            let url = format!("{}/v1/public/design-systems/{id}", self.base);
            match self
                .agent
                .get(&url)
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(r) => Ok(Some(r.into_json()?)),
                Err(ureq::Error::Status(404, _)) => Ok(None),
                Err(e) => Err(anyhow::anyhow!(self.fail(e))),
            }
        }

        /// One public app of someone else; `None` when it is private or gone.
        pub fn public_app(&self, owner: &str, id: i64) -> anyhow::Result<Option<CachedApp>> {
            let url = format!("{}/v1/public/apps/{owner}/{id}", self.base);
            match self
                .agent
                .get(&url)
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(r) => Ok(Some(r.into_json()?)),
                Err(ureq::Error::Status(404, _)) => Ok(None),
                Err(e) => Err(anyhow::anyhow!(self.fail(e))),
            }
        }

        /// The picture of a public app (an image data URL); `None` when it has none or is private.
        pub fn public_thumb(&self, owner: &str, id: i64) -> anyhow::Result<Option<String>> {
            let url = format!("{}/v1/public/apps/{owner}/{id}/thumb", self.base);
            match self
                .agent
                .get(&url)
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(r) => Ok(Some(r.into_string()?)),
                Err(ureq::Error::Status(404, _)) => Ok(None),
                Err(e) => Err(anyhow::anyhow!(self.fail(e))),
            }
        }

        /// The ratings and comments on a public app, newest first.
        pub fn app_ratings(
            &self,
            owner: &str,
            id: i64,
        ) -> anyhow::Result<Vec<crate::model::AppRating>> {
            self.agent
                .get(&format!(
                    "{}/v1/public/apps/{owner}/{id}/ratings",
                    self.base
                ))
                .set("Authorization", &self.bearer())
                .call()
                .map_err(|e| anyhow::anyhow!(self.fail(e)))?
                .into_json()
                .map_err(Into::into)
        }

        /// Rate someone else's public app 1 to 5 stars (again to change it).
        pub fn rate_app(
            &self,
            owner: &str,
            id: i64,
            stars: i64,
            comment: &str,
        ) -> anyhow::Result<()> {
            self.agent
                .put(&format!(
                    "{}/v1/public/apps/{owner}/{id}/ratings",
                    self.base
                ))
                .set("Authorization", &self.bearer())
                .send_json(serde_json::json!({ "stars": stars, "comment": comment }))
                .map_err(|e| anyhow::anyhow!(self.fail(e)))?;
            Ok(())
        }

        /// Withdraw your rating of a public app.
        pub fn unrate_app(&self, owner: &str, id: i64) -> anyhow::Result<()> {
            match self
                .agent
                .delete(&format!(
                    "{}/v1/public/apps/{owner}/{id}/ratings",
                    self.base
                ))
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(_) | Err(ureq::Error::Status(404, _)) => Ok(()),
                Err(e) => Err(anyhow::anyhow!(self.fail(e))),
            }
        }

        /// A refusal of the publishing calls: the server's own words for a 422.
        fn site_fail(&self, e: ureq::Error) -> anyhow::Error {
            match e {
                ureq::Error::Status(422 | 400, r) => {
                    anyhow::anyhow!(r.into_string().unwrap_or_default())
                }
                e => anyhow::anyhow!(self.fail(e)),
            }
        }

        /// Your handle for published apps (if you have one) and what you have published.
        pub fn site_me(&self) -> anyhow::Result<SiteInfo> {
            self.agent
                .get(&format!("{}/v1/site/me", self.base))
                .set("Authorization", &self.bearer())
                .call()
                .map_err(|e| self.site_fail(e))?
                .into_json()
                .map_err(Into::into)
        }

        /// Claim (or, while nothing is published, change) your handle. Returns it as stored.
        pub fn site_set_handle(&self, handle: &str) -> anyhow::Result<String> {
            let v: serde_json::Value = self
                .agent
                .put(&format!("{}/v1/site/handle", self.base))
                .set("Authorization", &self.bearer())
                .send_json(serde_json::json!({ "handle": handle }))
                .map_err(|e| self.site_fail(e))?
                .into_json()?;
            Ok(v["handle"].as_str().unwrap_or(handle).to_string())
        }

        /// Publish a snapshot of an app at `slug`, replacing what was there. `shared` names
        /// the app's space on GUN, for a page that shares data.
        pub fn site_publish(
            &self,
            slug: &str,
            title: &str,
            html: &str,
            shared: &SitePublishShared<'_>,
        ) -> anyhow::Result<SitePage> {
            self.agent
                .put(&format!("{}/v1/site/apps/{slug}", self.base))
                .set("Authorization", &self.bearer())
                .send_json(serde_json::json!({
                    "title": title, "html": html,
                    "shared": {
                        "gun": shared.gun_owner.zip(shared.app)
                            .map(|(owner, uid)| serde_json::json!({ "owner": owner, "uid": uid })),
                    },
                    "files": shared.files,
                }))
                .map_err(|e| self.site_fail(e))?
                .into_json()
                .map_err(Into::into)
        }

        /// Which of these pictures (by SHA-256) the server has yet to be sent for your pages.
        /// `None` from a server that keeps no pictures apart from the pages (an older one):
        /// pictures then go inside the page.
        pub fn site_files_missing(&self, files: &[String]) -> anyhow::Result<Option<Vec<String>>> {
            match self
                .agent
                .post(&format!("{}/v1/site/files/missing", self.base))
                .set("Authorization", &self.bearer())
                .send_json(serde_json::json!({ "files": files }))
            {
                Ok(r) => {
                    let v: serde_json::Value = r.into_json()?;
                    Ok(Some(serde_json::from_value(v["missing"].clone())?))
                }
                Err(ureq::Error::Status(404 | 405, _)) => Ok(None),
                Err(e) => Err(self.site_fail(e)),
            }
        }

        /// Send a picture for your pages, named by the SHA-256 of its bytes (cleaned of
        /// metadata first: the server refuses one that still has any).
        pub fn site_file_put(&self, sha256: &str, bytes: &[u8]) -> anyhow::Result<()> {
            self.agent
                .put(&format!("{}/v1/site/files/{sha256}", self.base))
                .set("Authorization", &self.bearer())
                .set("Content-Type", "application/octet-stream")
                .send_bytes(bytes)
                .map_err(|e| self.site_fail(e))?;
            Ok(())
        }

        /// Take a published page down; `delete_data` also deletes its shared data (otherwise
        /// the server keeps it for 30 days).
        pub fn site_unpublish(&self, slug: &str, delete_data: bool) -> anyhow::Result<()> {
            let data = if delete_data { "?data=delete" } else { "" };
            match self
                .agent
                .delete(&format!("{}/v1/site/apps/{slug}{data}", self.base))
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(_) | Err(ureq::Error::Status(404, _)) => Ok(()),
                Err(e) => Err(self.site_fail(e)),
            }
        }

        /// Send a copy of app `app` of your library to the person with address `to`.
        /// An `Err` carries the server's reason.
        pub fn inbox_send(&self, to: &str, app: i64, note: &str) -> anyhow::Result<()> {
            self.inbox_send_with_data(to, app, note, None)
        }

        /// `inbox_send`, with the app's data space on GUN (`<owner>/<uid>`, the sender's
        /// own) when its data is shared with the receiver.
        pub fn inbox_send_with_data(
            &self,
            to: &str,
            app: i64,
            note: &str,
            gun: Option<&str>,
        ) -> anyhow::Result<()> {
            self.agent
                .post(&format!("{}/v1/inbox/send", self.base))
                .set("Authorization", &self.bearer())
                .send_json(serde_json::json!({ "to": to, "app": app, "note": note, "gun": gun }))
                .map_err(|e| self.site_fail(e))?;
            Ok(())
        }

        /// Send an email through the server, from its address in your name; answers come to you.
        pub fn mail_send(&self, to: &[String], subject: &str, body: &str) -> anyhow::Result<()> {
            self.agent
                .post(&format!("{}/v1/mail/send", self.base))
                .set("Authorization", &self.bearer())
                .send_json(serde_json::json!({ "to": to, "subject": subject, "body": body }))
                .map_err(|e| self.site_fail(e))?;
            Ok(())
        }

        /// The apps other people sent you that you have not accepted or declined yet.
        /// `pictures`: with theirs; checking for new ones needs none. (An older server
        /// sends them anyway.)
        pub fn inbox(&self, pictures: bool) -> anyhow::Result<Vec<InboxItem>> {
            let mut request = self
                .agent
                .get(&format!("{}/v1/inbox", self.base))
                .set("Authorization", &self.bearer());
            if !pictures {
                request = request.query("pictures", "false");
            }
            request
                .call()
                .map_err(|e| anyhow::anyhow!(self.fail(e)))?
                .into_json()
                .map_err(Into::into)
        }

        /// The picture of an app in your inbox; `None` when it has none or is gone.
        pub fn inbox_thumb(&self, id: i64) -> anyhow::Result<Option<String>> {
            match self
                .agent
                .get(&format!("{}/v1/inbox/{id}/thumb", self.base))
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(r) => Ok(Some(r.into_string()?)),
                Err(ureq::Error::Status(404, _)) => Ok(None),
                Err(e) => Err(anyhow::anyhow!(self.fail(e))),
            }
        }

        /// One app of your inbox with its HTML; `None` when it is gone.
        pub fn inbox_app(&self, id: i64) -> anyhow::Result<Option<InboxApp>> {
            match self
                .agent
                .get(&format!("{}/v1/inbox/{id}", self.base))
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(r) => Ok(Some(r.into_json()?)),
                Err(ureq::Error::Status(404, _)) => Ok(None),
                Err(e) => Err(anyhow::anyhow!(self.fail(e))),
            }
        }

        /// A call to the server's groups (`/v1/groups…`) or blocks (`/v1/blocks…`): the JSON
        /// answer, `Value::Null` when there is none (204). A refusal is its reason; something
        /// that is not there (404) is `Not found.`; any other path is refused here.
        pub fn groups_call(
            &self,
            method: &str,
            path: &str,
            body: Option<&serde_json::Value>,
        ) -> anyhow::Result<serde_json::Value> {
            let ok_path = (path.starts_with("/v1/groups") || path.starts_with("/v1/blocks"))
                && !path.contains("..")
                && !path.contains('?')
                && !path.contains('#');
            if !ok_path || !matches!(method, "GET" | "POST" | "PATCH" | "DELETE") {
                anyhow::bail!("Not a groups call.");
            }
            let req = self
                .agent
                .request(method, &format!("{}{path}", self.base))
                .set("Authorization", &self.bearer());
            let res = match body {
                Some(b) => req.send_json(b),
                None => req.call(),
            };
            match res {
                Ok(r) if r.status() == 204 => Ok(serde_json::Value::Null),
                Ok(r) => {
                    let text = r.into_string()?;
                    if text.trim().is_empty() {
                        return Ok(serde_json::Value::Null);
                    }
                    serde_json::from_str(&text).or(Ok(serde_json::Value::String(text)))
                }
                Err(ureq::Error::Status(404, _)) => anyhow::bail!("Not found."),
                Err(e) => Err(self.site_fail(e)),
            }
        }

        /// A call to the server's invite codes (`/v1/admin/invites…`, administrators only,
        /// `server/src/admin_invites.rs`): the JSON answer. A refusal is its reason; a 404
        /// with no reason is a server too old to have these routes.
        fn invites_call(
            &self,
            method: &str,
            path: &str,
            query: Option<(&str, &str)>,
            body: Option<&serde_json::Value>,
        ) -> anyhow::Result<serde_json::Value> {
            let mut req = self
                .agent
                .request(method, &format!("{}/v1/admin/invites{path}", self.base))
                .set("Authorization", &self.bearer());
            if let Some((k, v)) = query {
                req = req.query(k, v);
            }
            let res = match body {
                Some(b) => req.send_json(b),
                None => req.call(),
            };
            match res {
                Ok(r) => {
                    let text = r.into_string()?;
                    Ok(serde_json::from_str(&text)?)
                }
                Err(ureq::Error::Status(404, r)) => {
                    let why = r.into_string().unwrap_or_default();
                    if why.trim().is_empty() {
                        anyhow::bail!(
                            "This server cannot manage invite codes from the app; it needs updating."
                        )
                    }
                    anyhow::bail!("{}", why.trim())
                }
                Err(ureq::Error::Status(403, r)) => anyhow::bail!(
                    "{}",
                    r.into_string()
                        .ok()
                        .filter(|t| !t.trim().is_empty())
                        .unwrap_or_else(|| "Only an administrator can manage invite codes.".into())
                ),
                Err(e) => Err(self.site_fail(e)),
            }
        }

        /// Every invite batch, newest first, or those for the account at `user`.
        pub fn invites_list(&self, user: Option<&str>) -> anyhow::Result<serde_json::Value> {
            let user = user.map(str::trim).filter(|u| !u.is_empty());
            self.invites_call("GET", "", user.map(|u| ("user", u)), None)
        }

        /// One batch and its codes by their last four characters, who used each and when.
        pub fn invites_show(&self, id: i64) -> anyhow::Result<serde_json::Value> {
            self.invites_call("GET", &format!("/{id}"), None, None)
        }

        /// Make a batch: `{name, user, count, days, credit_usd}`, all optional but a name or
        /// a user. The answer has the codes, this once.
        pub fn invites_create(&self, batch: &serde_json::Value) -> anyhow::Result<serde_json::Value> {
            self.invites_call("POST", "", None, Some(batch))
        }

        /// Withdraw a batch's unused codes.
        pub fn invites_revoke(&self, id: i64) -> anyhow::Result<serde_json::Value> {
            self.invites_call("POST", &format!("/{id}/revoke"), None, None)
        }

        /// Withdraw one code, as handed out.
        pub fn invites_revoke_code(&self, code: &str) -> anyhow::Result<serde_json::Value> {
            self.invites_call(
                "POST",
                "/revoke-code",
                None,
                Some(&serde_json::json!({ "code": code })),
            )
        }

        /// Take an app out of your inbox (accepted or declined). Gone already is fine.
        pub fn inbox_remove(&self, id: i64) -> anyhow::Result<()> {
            match self
                .agent
                .delete(&format!("{}/v1/inbox/{id}", self.base))
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(_) | Err(ureq::Error::Status(404, _)) => Ok(()),
                Err(e) => Err(anyhow::anyhow!(self.fail(e))),
            }
        }

        pub(crate) fn vfile_data(&self, id: i64) -> Option<Vec<u8>> {
            #[cfg(test)]
            if let Some(store) = &self.loopback {
                return store.vfile_data(id);
            }
            let resp = match self
                .agent
                .get(&format!("{}/v1/files/{id}/data", self.base))
                .set("Authorization", &self.bearer())
                .call()
            {
                Ok(r) => r,
                Err(ureq::Error::Status(404, _)) => return None,
                Err(e) => {
                    eprintln!("tenkts: vfile_data failed: {}", self.fail(e));
                    return None;
                }
            };
            let mut bytes = Vec::new();
            resp.into_reader().read_to_end(&mut bytes).ok()?;
            Some(bytes)
        }

        pub(crate) fn export_to(&self, dest: &Path) -> anyhow::Result<()> {
            let resp = self
                .agent
                .get(&format!("{}/v1/export", self.base))
                .set("Authorization", &self.bearer())
                .call()
                .map_err(|e| anyhow::anyhow!(self.fail(e)))?;
            if dest.exists() {
                std::fs::remove_file(dest)?;
            }
            let mut out = std::fs::File::create(dest)?;
            std::io::copy(&mut resp.into_reader(), &mut out)?;
            Ok(())
        }

        pub(crate) fn merge_from_file(&self, src: &Path) -> anyhow::Result<Value> {
            let bytes =
                std::fs::read(src).map_err(|e| anyhow::anyhow!("could not read the file: {e}"))?;
            let resp = self
                .agent
                .post(&format!("{}/v1/merge", self.base))
                .set("Authorization", &self.bearer())
                .set("Content-Type", "application/octet-stream")
                .send_bytes(&bytes)
                .map_err(|e| anyhow::anyhow!(self.fail(e)))?;
            match resp.into_json::<Reply>()? {
                Reply::Ok(v) => Ok(v),
                Reply::Error(e) => Err(anyhow::anyhow!(e.message)),
            }
        }

        pub(crate) fn reseal_secrets(
            &self,
            f: &dyn Fn(&str, &str) -> Result<String, String>,
            meta: &[(&str, &str)],
        ) -> Result<(), String> {
            let rows: Vec<(String, String, String)> =
                self.call("secret_rows", &()).map_err(|e| e.to_string())?;
            let mut changed = Vec::with_capacity(rows.len());
            for (c, k, v) in rows {
                let sealed = f(&format!("{c}/{k}"), &v)?;
                changed.push((c, k, v, sealed));
            }
            let meta: Vec<(&str, &str)> = meta.to_vec();
            self.call::<()>("apply_reseal", &(changed, meta))
                .map_err(|e| e.to_string())
        }
    }
}

// ------------------------------------------------------------------ tests

/// Checks that any `Store` must pass; run against every implementation.
#[cfg(any(test, feature = "testing"))]
pub mod testing {
    use super::*;
    use crate::{files::NewVFile, model::TurnRecord, screen::Windows};

    pub fn conformance(s: &dyn Store) {
        // apps, versions
        assert_eq!(s.count_apps().unwrap(), 0);
        let pr = s.log_prompt("tic tac toe").unwrap();
        let id = s
            .insert_app("tic tac toe", "Tic tac toe", "<p>x</p>", "p", "m", "de")
            .unwrap();
        s.link_prompt(pr, id, false).unwrap();
        assert_eq!(s.find_by_html("<p>x</p>").unwrap(), Some(id));
        assert_eq!(s.find_by_html("<p>nope</p>").unwrap(), None);
        s.update_app(id, "bigger", "<p>xx</p>", "p", "m").unwrap();
        assert_eq!(
            s.edit_app(id, "tweak", "<p>xx</p>", Some("Tic tac toe"))
                .unwrap(),
            Some(false)
        );
        assert_eq!(s.edit_app(999, "x", "y", None).unwrap(), None);
        let list = s.list_apps().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].language.as_deref(), Some("de"));
        let hit = s.get(id).unwrap().unwrap();
        assert_eq!(hit.html, "<p>xx</p>");
        assert!(s.get(999).unwrap().is_none());
        let v = s.versions(id).unwrap().unwrap();
        assert_eq!(v.versions.len(), 2);
        let first = v.versions.iter().find(|x| x.version == 1).unwrap().id;
        assert!(s.version_diff(id, first).unwrap().is_some());
        assert_eq!(s.version_row(id, 1), Some(first));
        assert_eq!(s.version_row(id, 9), None);
        assert!(s.app_source(id, Some(1)).unwrap().is_some());
        assert_eq!(s.rank("tic tac toe", 0.1, 5).unwrap().len(), 1);
        assert_eq!(s.app_infos("tic", 5).unwrap().len(), 1);
        assert_eq!(
            s.recent_prompts(5).unwrap(),
            vec!["tic tac toe".to_string()]
        );
        s.touch(id).unwrap();
        assert_eq!(s.meta(id).unwrap().unwrap().0, "Tic tac toe");
        s.set_prompt(id, "noughts and crosses", "Noughts").unwrap();
        assert_eq!(s.meta(id).unwrap().unwrap().0, "Noughts");

        // windows
        let mut w = Windows::default();
        w.extra.push(crate::screen::Window {
            title: "Two".into(),
            html: "<p>2</p>".into(),
            shell: false,
        });
        s.set_windows(id, &w).unwrap();
        assert_eq!(s.get(id).unwrap().unwrap().windows.extra.len(), 1);

        // soft delete and restore
        let out = s.delete_current(id).unwrap().unwrap();
        assert_eq!(out.app_id, id);
        assert!(!s.deleted_items().unwrap().is_empty());
        s.restore_deleted(id, out.version_id).unwrap();
        assert_eq!(s.count_apps().unwrap(), 1);
        assert!(s.restore_version(id, first).unwrap().is_some());

        // turns and statistics
        s.insert_turn(&TurnRecord {
            prompt_id: Some(pr),
            app_id: Some(id),
            outcome: "ok".into(),
            started_at: 1000,
            duration_ms: 5,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(s.stats().unwrap()["turns"]["total"], 1);
        // forgetting a prompt keeps the turn that asked it
        assert_eq!(s.delete_prompt("tic tac toe", false).unwrap(), 1);
        assert!(s.recent_prompts(5).unwrap().is_empty());
        assert_eq!(s.stats().unwrap()["turns"]["total"], 1);

        // virtual files
        let new = |name: &str| NewVFile {
            name: name.into(),
            mime: "text/plain".into(),
            description: "hello".into(),
            tags: vec!["x".into()],
            source: "t".into(),
            source_path: None,
            original_modified_at: None,
            folder_id: None,
        };
        let (f, added) = s.vfile_insert(&new("a.txt"), b"abc").unwrap();
        assert!(added);
        let (again, added) = s.vfile_insert(&new("a.txt"), b"abc").unwrap();
        assert!(!added);
        assert_eq!(again.id, f.id);
        assert_eq!(s.vfile_data(f.id).unwrap(), b"abc");
        assert!(s.vfile_data(999).is_none());
        assert_eq!(s.vfile_get(f.id).unwrap().kind, "text");
        assert_eq!(s.vfile_list("a", "", "x", 10).unwrap().len(), 1);
        assert!(s
            .vfile_update(f.id, "b.txt", "bye", &["y".to_string()])
            .unwrap());
        s.vfile_opened(f.id);
        assert_eq!(s.vfile_get(f.id).unwrap().open_count, 1);
        assert!(s.vfile_delete(f.id).unwrap());
        assert!(s.vfile_get(f.id).is_none());
        let (folder, made) = s.vfolder_create(None, "docs").unwrap();
        assert!(made);
        let (sub, _) = s.vfolder_create(Some(folder.id), "sub").unwrap();
        let (f, _) = s.vfile_insert(&new("c.txt"), b"c").unwrap();
        assert!(s.vfile_move(f.id, Some(sub.id)).unwrap());
        assert_eq!(s.vfile_folder(Some(sub.id)).unwrap()[0].id, f.id);
        assert!(s.vfolder_rename(sub.id, "inner").unwrap());
        assert!(s.vfolder_move(folder.id, Some(sub.id)).is_err());
        assert!(s.vfolder_move(sub.id, None).unwrap());
        assert_eq!(s.vfolders().unwrap().len(), 2);
        assert!(s.vfolder_delete(sub.id).unwrap());
        assert!(s.vfile_get(f.id).is_none());

        // folders, hosts
        let defaults = s.folders().len();
        s.add_folder("docs2", "/tmp").unwrap();
        assert_eq!(s.folders().len(), defaults + 1);
        s.remove_folder("docs2").unwrap();
        s.allow_host("example.com");
        assert_eq!(s.allowed_hosts(), vec!["example.com".to_string()]);
        s.remove_host("example.com");
        assert!(s.allowed_hosts().is_empty());

        // settings, connectors
        assert_eq!(s.meta_get("k"), None);
        s.set_connector_values(
            "email",
            &[
                ("user".into(), "me".into(), false),
                ("pass".into(), "sealed1".into(), true),
            ],
        )
        .unwrap();
        assert_eq!(s.connector_values("email").len(), 2);
        assert_eq!(s.connector_enabled("nothing"), None);
        s.set_connector_enabled("email", false);
        assert_eq!(s.connector_enabled("email"), Some(false));
        s.set_plugin_approval("p", "hash");
        assert_eq!(s.plugin_approval("p").as_deref(), Some("hash"));
        let states = s.connector_states().unwrap();
        assert_eq!(states.len(), 2);
        let email = states.iter().find(|c| c.id == "email").unwrap();
        assert_eq!(email.enabled, Some(false));
        assert_eq!(email.values.len(), 2);
        assert_eq!(email.approval, None);
        let p = states.iter().find(|c| c.id == "p").unwrap();
        assert_eq!((p.enabled, p.approval.as_deref()), (None, Some("hash")));
        s.reseal_secrets(
            &|aad, v| Ok(format!("{aad}:{v}")),
            &[("vault_mode", "password")],
        )
        .unwrap();
        assert_eq!(s.meta_get("vault_mode").as_deref(), Some("password"));
        let pass = s
            .connector_values("email")
            .into_iter()
            .find(|(k, _, _)| k == "pass")
            .unwrap();
        assert_eq!(pass.1, "email/pass:sealed1");
        assert!(s.reseal_secrets(&|_, _| Err("no".into()), &[]).is_err());
        s.delete_connector("email");
        assert!(s.connector_values("email").is_empty());
        s.delete_all_connectors();
        s.meta_delete("vault_mode");
        assert_eq!(s.meta_get("vault_mode"), None);

        // purge, clear
        assert!(s.delete_app(id).unwrap());
        assert_eq!(s.count_apps().unwrap(), 0);
        s.insert_app("a", "A", "<p>a</p>", "p", "m", "").unwrap();
        s.purge_all().unwrap();
        s.clear_apps().unwrap();
        assert_eq!(s.count_apps().unwrap(), 0);
        assert!(s.add_folder("", "").is_err() || s.folders().len() >= defaults);
    }

    #[test]
    fn sqlite_store_conforms() {
        conformance(&crate::SqliteStore::in_memory());
    }

    #[cfg(feature = "client")]
    #[test]
    fn api_store_conforms_through_the_dispatcher() {
        let inner: std::sync::Arc<dyn Store> = std::sync::Arc::new(crate::SqliteStore::in_memory());
        conformance(&crate::api::ApiStore::loopback(inner));
    }

    #[test]
    fn dispatch_rejects_unknown_methods_and_bad_arguments() {
        let s = crate::SqliteStore::in_memory();
        assert!(matches!(
            dispatch(&s, "drop_everything", Value::Null),
            Err(DispatchError::UnknownMethod(_))
        ));
        assert!(matches!(
            dispatch(&s, "get", serde_json::json!(["not a number"])),
            Err(DispatchError::BadArguments(_))
        ));
        assert!(matches!(
            dispatch(&s, "get", Value::Null),
            Err(DispatchError::BadArguments(_))
        ));
    }

    #[test]
    fn release_nudges_only_older_copies() {
        let r = Release {
            latest: "v0.3.1".into(),
            minimum: "0.2".into(),
            url: "https://example.com/download".into(),
            notes: " Faster start ".into(),
        };
        assert_eq!(r.nudge("0.3.1"), None, "same version");
        assert_eq!(r.nudge("0.4.0"), None, "newer than announced");
        assert_eq!(
            r.nudge("0.3.1-beta"),
            None,
            "a pre-release counts as its version"
        );
        let n = r.nudge("0.3.0").expect("older");
        assert_eq!(
            (n.latest.as_str(), n.notes.as_str(), n.required),
            ("0.3.1", "Faster start", false)
        );
        assert!(r.nudge("0.1.9").unwrap().required, "below the minimum");
        assert!(!r.nudge("0.2.0").unwrap().required, "at the minimum");
        assert_eq!(r.nudge("0.10.0"), None, "parts compare as numbers");
        let bad = Release {
            latest: "soon".into(),
            ..r.clone()
        };
        assert_eq!(bad.nudge("0.1.0"), None, "unreadable versions nudge no one");
        assert_eq!(r.nudge("1.2.3.4"), None);
        let health: Health =
            serde_json::from_str(r#"{"name":"tenkts-server","version":"1","protocol":2}"#).unwrap();
        assert!(health.release.is_none(), "older servers say nothing");
        assert!(health.releases.is_empty());
        assert!(health.ratings && health.chat, "older servers have them");
    }

    #[test]
    fn releases_are_per_platform() {
        assert_eq!(Platform::parse(" iOS "), Some(Platform::Ios));
        assert_eq!(Platform::parse("windows"), None);
        let ios = Release {
            latest: "1.4.0".into(),
            url: "https://apps.apple.com/app/id1".into(),
            ..Default::default()
        };
        let mut all = Releases::default();
        all.set(Platform::Ios, Some(ios.clone()));
        assert_eq!(all.get(Platform::Ios), Some(&ios));
        assert_eq!(all.get(Platform::Desktop), None);
        let json = serde_json::to_value(&all).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "ios": ios }),
            "only what is announced"
        );
        assert!(serde_json::to_value(Releases::default())
            .unwrap()
            .as_object()
            .unwrap()
            .is_empty());
    }
}

#[cfg(test)]
mod role_tests {
    use super::Role;

    #[test]
    fn roles_go_over_the_wire_by_key_and_unknown_ones_are_guests() {
        for r in Role::ALL {
            assert_eq!(
                serde_json::to_string(&r).unwrap(),
                format!("\"{}\"", r.key())
            );
            assert_eq!(
                serde_json::from_str::<Role>(&format!("\"{}\"", r.key())).unwrap(),
                r
            );
        }
        assert_eq!(
            serde_json::from_str::<Role>("\"some-future-role\"").unwrap(),
            Role::Guest
        );
        assert!(!Role::VerifiedUser.uses_tools() && !Role::VerifiedUser.changes_model());
        assert!(Role::VerifiedUser.uses_model() && Role::VerifiedUser.creates_apps());
    }
}
