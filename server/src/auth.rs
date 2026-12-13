//! Who may use the server: accounts, sessions and the sign-in with Google,
//! GitHub or Apple.
//!
//! The server is the OAuth client (it holds the client secrets); the desktop
//! app never sees them. The flow, for an app that cannot receive a redirect:
//!
//! 1. The app asks `start` for a sign-in and gets the provider's address, a
//!    short `code` to show the person, and a secret `poll_key`.
//! 2. The person's browser goes to the provider and comes back to
//!    `/v1/auth/callback/<provider>`. The server trades the code for the
//!    person's profile and shows a page with the same `code`.
//! 3. The person checks that the code matches the one in the app and presses
//!    Confirm. (Without this step, someone could start a sign-in of their own
//!    and talk a victim into approving it, which would hand them the victim's
//!    session.) The button sends a key that only that page holds: whoever started
//!    the sign-in knows its id, and must not be able to confirm it themselves.
//! 4. The app, polling with its `poll_key`, receives a session token, once.
//!
//! Accounts are keyed by `(provider, id at the provider)`; the same verified
//! email at two providers is one account. Sessions are stored hashed.
//!
//! People without a Google or GitHub account can register with an email and
//! password instead (Argon2id). That email is **not verified** at first: such an
//! account is never merged with a Google/GitHub one (or anyone could take over an
//! address by registering it first), the allow list admits it only by the exact
//! address (or `*`), never by `@domain`, and it gets no model login until its
//! address is confirmed (see `verify`). Failed password attempts are throttled
//! per address.

use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tenkts_store::api::{AuthUser, Platform, PollRequest, Role, SignInPoll, SignInStart};

pub mod account;
pub mod avatar;
pub mod billing;
pub mod clarifier_usage;
pub mod emails;
pub mod fleet;
pub mod groups;
pub mod gun;
pub mod inbox;
pub mod invites;
pub mod metering;
pub mod reset;
pub mod shared;
pub mod signin;
pub mod site;
pub mod site_files;
pub mod smtp;
pub mod store_billing;
pub mod verify;
pub use site::{Published, PublishedPage};

const SESSION_DAYS: i64 = 90;
const LOGIN_MINUTES: u64 = 10;
const LOGIN_SECS: i64 = LOGIN_MINUTES as i64 * 60;
/// What one account's library may hold unless `TENKTS_SERVER_MAX_LIBRARY_MB` says otherwise.
pub const DEFAULT_MAX_LIBRARY: u64 = 2 * 1024 * 1024 * 1024;
/// Sign-ins under way at once, on the whole server. Anyone can start one, and each is
/// kept for `LOGIN_MINUTES`: without a limit that is memory for the asking.
const MAX_SIGN_INS: i64 = 10_000;
/// What starting one more than `MAX_SIGN_INS` is told.
pub const TOO_MANY_SIGN_INS: &str = "too many sign-ins are under way; try again in a minute";
const MIN_PASSWORD: usize = 10;
const MAX_PASSWORD: usize = 200;
/// What a new password account without a name is told (the apps translate it).
pub const NEEDS_NAME: &str = "Write your name.";
/// Said when a new account comes without an invite code on a server that needs one. The
/// sign-in card looks for the words "invite code" (`isInviteError`,
/// `ui/js/commands/signin.js`) to put the cursor back in that box.
pub const NEEDS_INVITE: &str =
    "Creating an account needs an invite code. Ask whoever runs this server for one.";
/// Wrong passwords for one address before it is locked for a while.
const MAX_FAILURES: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(15 * 60);

/// Why a password sign-in or registration was refused.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The request itself is wrong (an invalid email, a weak password, an address already taken).
    Bad(String),
    /// Not allowed (wrong password, not on the list, disabled).
    Denied(String),
    /// Too many wrong passwords.
    Throttled(String),
}

impl Refusal {
    pub fn message(&self) -> &str {
        match self {
            Refusal::Bad(m) | Refusal::Denied(m) | Refusal::Throttled(m) => m,
        }
    }
}

/// What the server learns about a person from Google, GitHub or Apple.
#[derive(Debug, Clone)]
pub struct Profile {
    pub provider: String,
    /// The person's id at the provider.
    pub subject: String,
    pub email: Option<String>,
    pub email_verified: bool,
    pub name: String,
    /// GitHub's user name (for the allow list).
    pub login: Option<String>,
}

/// One way to sign in. The addresses are fields so tests can point them at a
/// stand-in provider.
#[derive(Debug, Clone)]
pub struct Provider {
    pub name: &'static str,
    pub client_id: String,
    pub client_secret: String,
    pub authorize_url: String,
    pub token_url: String,
    /// Google: the userinfo address. GitHub: `/user`.
    pub profile_url: String,
    /// GitHub only: `/user/emails`.
    pub emails_url: String,
    pub scope: &'static str,
    /// Apple only: the key that signs each client secret (Apple has no fixed one).
    pub apple: Option<AppleKey>,
}

/// What Sign in with Apple needs to make a client secret: the team, and the key
/// made for it in the Apple developer account (a `.p8` file).
#[derive(Clone)]
pub struct AppleKey {
    pub team_id: String,
    pub key_id: String,
    key: p256::ecdsa::SigningKey,
}

impl std::fmt::Debug for AppleKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppleKey")
            .field("team_id", &self.team_id)
            .field("key_id", &self.key_id)
            .finish_non_exhaustive()
    }
}

/// The issuer of Apple's ID tokens, and the audience of the client secret.
const APPLE_ISSUER: &str = "https://appleid.apple.com";

fn b64url(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

impl AppleKey {
    /// `pem`: the contents of the `.p8` file (`\n` written out as two characters works too).
    pub fn new(team_id: String, key_id: String, pem: &str) -> Result<Self, String> {
        use p256::pkcs8::DecodePrivateKey;
        let pem = pem.trim().replace("\\n", "\n");
        let key = p256::ecdsa::SigningKey::from_pkcs8_pem(&pem)
            .map_err(|e| format!("not an Apple sign-in key (.p8): {e}"))?;
        Ok(AppleKey {
            team_id,
            key_id,
            key,
        })
    }

    /// A client secret for `client_id` (the Services ID): a JWT, good for five minutes.
    fn client_secret(&self, client_id: &str) -> String {
        use p256::ecdsa::{signature::Signer, Signature};
        let header = json!({ "alg": "ES256", "kid": self.key_id });
        let claims = json!({
            "iss": self.team_id,
            "iat": now(),
            "exp": now() + 300,
            "aud": APPLE_ISSUER,
            "sub": client_id,
        });
        let input = format!(
            "{}.{}",
            b64url(header.to_string().as_bytes()),
            b64url(claims.to_string().as_bytes())
        );
        let sig: Signature = self.key.sign(input.as_bytes());
        format!("{input}.{}", b64url(&sig.to_bytes()))
    }
}

impl Provider {
    pub fn google(client_id: String, client_secret: String) -> Self {
        Provider {
            name: "google",
            client_id,
            client_secret,
            authorize_url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token_url: "https://oauth2.googleapis.com/token".into(),
            profile_url: "https://openidconnect.googleapis.com/v1/userinfo".into(),
            emails_url: String::new(),
            scope: "openid email profile",
            apple: None,
        }
    }

    pub fn github(client_id: String, client_secret: String) -> Self {
        Provider {
            name: "github",
            client_id,
            client_secret,
            authorize_url: "https://github.com/login/oauth/authorize".into(),
            token_url: "https://github.com/login/oauth/access_token".into(),
            profile_url: "https://api.github.com/user".into(),
            emails_url: "https://api.github.com/user/emails".into(),
            scope: "read:user user:email",
            apple: None,
        }
    }

    /// `client_id`: the Services ID (e.g. `com.example.tinker.signin`). Apple sends the
    /// browser back with a POST, and tells the person's name only the first time.
    pub fn apple(client_id: String, key: AppleKey) -> Self {
        Provider {
            name: "apple",
            client_id,
            client_secret: String::new(),
            authorize_url: format!("{APPLE_ISSUER}/auth/authorize"),
            token_url: format!("{APPLE_ISSUER}/auth/token"),
            profile_url: String::new(),
            emails_url: String::new(),
            scope: "name email",
            apple: Some(key),
        }
    }
}

/// Who may have an account. Entries: `*` (anyone who can sign in), a full
/// email, `@domain.com`, or `github:login`.
#[derive(Debug, Clone, Default)]
pub struct Allow(Vec<String>);

impl Allow {
    pub fn parse(list: &str) -> Self {
        Allow(
            list.split([',', ';', '\n', ' '])
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn is_open(&self) -> bool {
        self.0.iter().any(|e| e == "*")
    }

    /// Is this exact address listed?
    pub fn permits_address(&self, email: &str) -> bool {
        let email = email.to_lowercase();
        self.0.contains(&email)
    }

    pub fn permits(&self, email: &str, login: Option<&str>) -> bool {
        let email = email.to_lowercase();
        let login = login.map(str::to_lowercase);
        self.0.iter().any(|e| {
            e == "*"
                || *e == email
                || (e.starts_with('@') && email.ends_with(e.as_str()))
                || e.strip_prefix("github:")
                    .is_some_and(|l| login.as_deref() == Some(l))
        })
    }
}

pub struct Auth {
    db: Mutex<Connection>,
    /// Seals the API keys of the model logins (see `Sealer`).
    sealer: Sealer,
    providers: Vec<Provider>,
    public_url: String,
    allow: Allow,
    passwords: bool,
    /// Whether a new account needs an invite code (but the first, which administers, and
    /// those an administrator makes). On in the server; off by default for tests.
    invites_required: bool,
    /// Largest file, in bytes, a person may add themselves (picked or dropped),
    /// from the environment; one set with `set_max_upload` wins.
    max_upload: u64,
    /// The most one account's library may hold, in bytes (`TENKTS_SERVER_MAX_LIBRARY_MB`).
    max_library: u64,
    /// The role of a new account (but the first one, which administers).
    default_role: Role,
    /// The desktop app's newest release, announced in `/v1/health`.
    release: Option<tenkts_store::api::Release>,
    /// The SHA-256 of the key that reads the error reports over the API
    /// (`GET /v1/admin/errors`); `None` turns that endpoint off.
    errors_key: Option<[u8; 32]>,
    /// Where published apps are served (the tinker.click site), without a trailing slash.
    site_url: String,
    /// Sends mail for people (`TENKTS_SERVER_SMTP_*`); `None` when it is not set up.
    /// Settings in the database win (see `smtp`).
    mailer: Option<Arc<crate::mail::Mailer>>,
    /// The mailer built from the settings in the database, and the row it was built from.
    mail_cache: Mutex<Option<(String, Option<Arc<crate::mail::Mailer>>)>>,
    /// The providers built from the settings in the database, and the rows they were built from.
    signin_cache: Mutex<HashMap<String, (String, Option<Provider>)>>,
    agent: ureq::Agent,
    /// The super node that keeps shared data on GUN (see `gun`); `None` keeps the old engine.
    gun: Option<gun::GunConfig>,
    /// The super node's arbiter pub, asked once (see `gun_health`).
    gun_arbiter: Mutex<Option<String>>,
}

fn random(bytes: usize) -> String {
    let mut s = String::new();
    while s.len() < bytes * 2 {
        s.push_str(&uuid::Uuid::new_v4().simple().to_string());
    }
    s.truncate(bytes * 2);
    s
}

fn hash(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Compare without stopping at the first difference.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// Percent-encode a query value.
/// The person in the ID token of Apple's answer. It came straight from Apple over
/// TLS, so (as OpenID Connect allows) its signature is not checked; who it is for is.
fn apple_profile(reply: &Value, client_id: &str, name: Option<&str>) -> Result<Profile, String> {
    use base64::Engine as _;
    let token = reply["id_token"].as_str().ok_or_else(|| {
        format!(
            "apple refused the sign-in: {}",
            reply["error_description"]
                .as_str()
                .or(reply["error"].as_str())
                .unwrap_or("no ID token")
        )
    })?;
    let claims: Value = token
        .split('.')
        .nth(1)
        .and_then(|part| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(part.trim_end_matches('='))
                .ok()
        })
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or("Apple sent an unreadable ID token")?;
    let audience_ok = match &claims["aud"] {
        Value::String(a) => a == client_id,
        Value::Array(list) => list.iter().any(|a| a.as_str() == Some(client_id)),
        _ => false,
    };
    if claims["iss"].as_str() != Some(APPLE_ISSUER) || !audience_ok {
        return Err("Apple sent an ID token meant for someone else".into());
    }
    if claims["exp"].as_i64().is_some_and(|exp| exp < now()) {
        return Err("Apple sent an expired ID token".into());
    }
    // A boolean, or the text "true".
    let verified = |v: &Value| v.as_bool().unwrap_or(v.as_str() == Some("true"));
    Ok(Profile {
        provider: "apple".into(),
        subject: claims["sub"]
            .as_str()
            .ok_or("Apple sent no account id")?
            .to_string(),
        email: claims["email"].as_str().map(str::to_string),
        email_verified: verified(&claims["email_verified"]),
        name: name.map(str::trim).unwrap_or_default().to_string(),
        login: None,
    })
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS users (
    id         TEXT PRIMARY KEY,
    email      TEXT NOT NULL UNIQUE,
    name       TEXT NOT NULL,
    password_hash TEXT,
    role       TEXT NOT NULL DEFAULT 'administrator',
    disabled   INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    last_login INTEGER NOT NULL
);
-- The link that confirms the address of a password account (see auth/verify.rs).
CREATE TABLE IF NOT EXISTS email_verifications (
    user_id    TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL UNIQUE,
    expires_at INTEGER NOT NULL,
    sent_at    INTEGER NOT NULL
);
-- The link that sets a new password for a forgotten one (see auth/reset.rs).
CREATE TABLE IF NOT EXISTS password_resets (
    user_id    TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL UNIQUE,
    expires_at INTEGER NOT NULL,
    sent_at    INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS identities (
    provider TEXT NOT NULL,
    subject  TEXT NOT NULL,
    user_id  TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    PRIMARY KEY (provider, subject)
);
CREATE TABLE IF NOT EXISTS sessions (
    token_hash TEXT PRIMARY KEY,
    user_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at INTEGER NOT NULL,
    -- What the app said it is on its last request (`note_client`); '' until it says.
    app_version TEXT NOT NULL DEFAULT '',
    os          TEXT NOT NULL DEFAULT '',
    seen_at     INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS ratings (
    owner_id   TEXT NOT NULL,
    app_id     INTEGER NOT NULL,
    user_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    stars      INTEGER NOT NULL CHECK (stars BETWEEN 1 AND 5),
    comment    TEXT NOT NULL DEFAULT '',
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (owner_id, app_id, user_id)
);
CREATE TABLE IF NOT EXISTS handles (
    user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    handle  TEXT NOT NULL UNIQUE COLLATE NOCASE
);
CREATE TABLE IF NOT EXISTS published (
    user_id      TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    slug         TEXT NOT NULL COLLATE NOCASE,
    title        TEXT NOT NULL,
    html         TEXT NOT NULL,
    published_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, slug)
);
CREATE TABLE IF NOT EXISTS site_files (
    user_id  TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    sha256   TEXT NOT NULL,
    mime     TEXT NOT NULL,
    size     INTEGER NOT NULL,
    data     BLOB NOT NULL,
    added_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, sha256)
);
CREATE TABLE IF NOT EXISTS site_page_files (
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    slug    TEXT NOT NULL COLLATE NOCASE,
    sha256  TEXT NOT NULL,
    PRIMARY KEY (user_id, slug, sha256)
);
CREATE TABLE IF NOT EXISTS sent_apps (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    from_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    to_id   TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    title   TEXT NOT NULL,
    prompt  TEXT NOT NULL DEFAULT '',
    html    TEXT NOT NULL,
    windows TEXT NOT NULL DEFAULT '{}',
    thumb   TEXT,
    note    TEXT NOT NULL DEFAULT '',
    sent_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS sent_apps_to ON sent_apps (to_id);
CREATE TABLE IF NOT EXISTS sent_emails (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    from_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    recipients TEXT NOT NULL,
    subject    TEXT NOT NULL,
    body       TEXT NOT NULL,
    sent_at    INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS sent_emails_from ON sent_emails (from_id, sent_at);
CREATE TABLE IF NOT EXISTS model_logins (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT NOT NULL UNIQUE,
    provider   TEXT NOT NULL,
    api_key    TEXT NOT NULL DEFAULT '',
    base_url   TEXT NOT NULL DEFAULT '',
    model      TEXT NOT NULL DEFAULT '',
    context_window INTEGER NOT NULL DEFAULT 0,
    is_default INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS clarifier_logins (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT NOT NULL UNIQUE,
    endpoint   TEXT NOT NULL DEFAULT '',
    api_key    TEXT NOT NULL DEFAULT '',
    model      TEXT NOT NULL DEFAULT '',
    enabled    INTEGER NOT NULL DEFAULT 1,
    is_default INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS error_reports (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    received_at INTEGER NOT NULL,
    user_id     TEXT,
    kind        TEXT NOT NULL,
    message     TEXT NOT NULL,
    stack       TEXT NOT NULL DEFAULT '',
    context     TEXT NOT NULL DEFAULT '',
    app_version TEXT NOT NULL DEFAULT '',
    os          TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS feedback (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    received_at INTEGER NOT NULL,
    user_id     TEXT,
    stars       INTEGER NOT NULL CHECK (stars BETWEEN 0 AND 5),
    message     TEXT NOT NULL DEFAULT '',
    app_version TEXT NOT NULL DEFAULT '',
    os          TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS app_releases (
    platform TEXT PRIMARY KEY CHECK (platform IN ('desktop', 'ios', 'android')),
    latest  TEXT NOT NULL,
    minimum TEXT NOT NULL DEFAULT '',
    url     TEXT NOT NULL DEFAULT '',
    notes   TEXT NOT NULL DEFAULT '',
    set_at  INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS server_settings (
    key    TEXT PRIMARY KEY,
    value  TEXT NOT NULL,
    set_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS audit_log (
    id     INTEGER PRIMARY KEY AUTOINCREMENT,
    at     INTEGER NOT NULL,
    actor  TEXT NOT NULL,
    action TEXT NOT NULL,
    target TEXT NOT NULL DEFAULT '',
    detail TEXT NOT NULL DEFAULT '',
    backup TEXT NOT NULL DEFAULT ''
);
";

/// Error reports kept; the oldest go first.
const MAX_ERROR_REPORTS: i64 = 10_000;

/// Feedback kept; the oldest goes first.
const MAX_FEEDBACK: i64 = 50_000;

/// What someone thinks of the app, from its "Send feedback" dialog (see `record_feedback`).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Feedback {
    /// 1 to 5, or 0 when no stars were picked.
    #[serde(default)]
    pub stars: i64,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub app_version: String,
    #[serde(default)]
    pub os: String,
}

/// An error the desktop app reports (see `record_error`).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ErrorReport {
    /// Where it happened: `panic`, `ui`, `rust`...
    pub kind: String,
    pub message: String,
    #[serde(default)]
    pub stack: String,
    #[serde(default)]
    pub context: String,
    #[serde(default)]
    pub app_version: String,
    #[serde(default)]
    pub os: String,
}

/// A model login the server hands to the people on it: which model provider to
/// use and the credentials for it. The app keeps it in memory only.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ModelLogin {
    pub name: String,
    /// The app's provider key: `anthropic`, `openai`, `opencode-go`, `mistral`, `openrouter`, `local` or a custom one.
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
    #[serde(default)]
    pub is_default: bool,
}

/// TypeSafe's address and model, used when the clarifier names none.
pub const CLARIFIER_ENDPOINT: &str = "https://api.typesafe.ai";
pub const CLARIFIER_MODEL: &str = "jev-latest";

/// What the one clarifier of earlier versions had its key sealed to.
const OLD_CLARIFIER_SEAL: &str = "clarifier";

/// What a clarifier login's key is sealed to, so it cannot pass for a model
/// login's of the same name.
fn clarifier_seal(name: &str) -> String {
    format!("clarifier:{name}")
}

/// A prompt clarifier login: TypeSafe's Jev, which the app asks whether a first
/// request is too vague and what kind of app it means before the prompt coach
/// offers its questions (`core/src/clarify.rs`). A server can have several, each
/// with its own TypeSafe account; each person has one, gets it when they sign
/// in, never sees it, and falls back to the coach's own rules without it.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Clarifier {
    #[serde(default)]
    pub name: String,
    /// Empty: `CLARIFIER_ENDPOINT`.
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub api_key: String,
    /// Empty: `CLARIFIER_MODEL`.
    #[serde(default)]
    pub model: String,
    /// Off: nobody on it is given it, but it is kept for switching on again.
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub is_default: bool,
}

impl std::fmt::Debug for Clarifier {
    // Never print the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Clarifier({}: {} / {}, on: {})",
            self.name, self.endpoint, self.model, self.enabled
        )
    }
}

/// What `update_clarifier` changes; `None` keeps what is there.
#[derive(Clone, Debug, Default)]
pub struct ClarifierChange {
    pub name: Option<String>,
    pub api_key: Option<String>,
    pub endpoint: Option<String>,
    pub model: Option<String>,
    pub enabled: Option<bool>,
}

/// A person's clarifier login as `GET /v1/clarifier-login` needs it: never its key,
/// which stays on the server (`clarifier_proxy`). The address and model are filled in.
#[derive(Clone, Debug)]
pub struct ClarifierLogin {
    pub name: String,
    /// Where the text really goes: TypeSafe's address, else the login's own.
    pub endpoint: String,
    pub model: String,
}

/// A person's clarifier login as the proxy calls it, with its key unsealed. Never
/// serialised and never printed with its key, so it cannot reach an answer or a log.
#[derive(Clone)]
pub struct ClarifierCall {
    pub name: String,
    pub endpoint: String,
    pub api_key: String,
    pub model: String,
}

impl std::fmt::Debug for ClarifierCall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "ClarifierCall({}: {} / {})",
            self.name, self.endpoint, self.model
        )
    }
}

/// What `update_model_login` changes; `None` keeps what is there.
#[derive(Clone, Debug, Default)]
pub struct ModelLoginChange {
    pub name: Option<String>,
    pub provider: Option<String>,
    pub api_key: Option<String>,
    pub base_url: Option<String>,
    pub model: Option<String>,
    /// 0 sets it back to the usual one for the model.
    pub context_window: Option<u64>,
}

/// Something that can be turned on and off for the whole server, on the Settings
/// tab of `tinker-tui` or with `tinker-cli capabilities`.
pub struct Capability {
    pub key: &'static str,
    pub label: &'static str,
    pub about: &'static str,
}

pub const CAPABILITIES: [Capability; 4] = [
    Capability {
        key: "ratings",
        label: "Ratings and comments",
        about: "stars and comments on public apps; off, none are shown or can be given, and those given are kept",
    },
    Capability {
        key: "chat",
        label: "Ask a question",
        about: "the chat with the model in the apps; off, it is not offered, and saved chats are kept",
    },
    Capability {
        key: "verification",
        label: "Email confirmation",
        about: "accounts made with a password get no model or class. model until their address is confirmed; off, they get theirs at once and no link is mailed",
    },
    Capability {
        key: "badge",
        label: "Tinker badge on pages",
        about: "the Tinker tile in the corner of every published page; off, the site shows the app alone",
    },
];

/// The longest comment on a rating, in characters.
pub const MAX_COMMENT: usize = 500;

/// One person's rating of a public app.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Rating {
    pub user_name: String,
    pub stars: i64,
    pub comment: String,
    pub updated: i64,
    /// It is yours.
    pub mine: bool,
}

fn err(e: impl std::fmt::Display) -> String {
    format!("account database error: {e}")
}

/// A role as stored. Anything unknown gets the least: a guest.
pub fn role_of(key: &str) -> Role {
    Role::from_key(key).unwrap_or(Role::Guest)
}

/// File beside the database that holds the key sealing the model logins' API keys.
pub const SECRET_FILE: &str = "model-logins.key";

/// Seals the API keys of the model logins with XChaCha20-Poly1305, so the
/// database file (and its backups) alone does not give them away. The key is
/// `TENKTS_SERVER_SECRET` (or `..._FILE`) when set, else the key file beside the
/// database, made on first use. Each key is bound to its login's name.
struct Sealer(chacha20poly1305::Key);

const SEALED: &str = "enc1:";

impl Sealer {
    fn from_secret(secret: &str) -> Self {
        Sealer(Sha256::digest(secret.as_bytes()))
    }

    fn random() -> Self {
        use chacha20poly1305::aead::{rand_core::RngCore, OsRng};
        let mut k = [0u8; 32];
        OsRng.fill_bytes(&mut k);
        Sealer(k.into())
    }

    /// For the database at `db`: the environment's secret, else the key file
    /// (created, readable by its owner only, when there is none yet).
    fn for_database(db: &Path) -> anyhow::Result<Self> {
        let from_env = std::env::var("TENKTS_SERVER_SECRET")
            .ok()
            .or_else(|| {
                let f = std::env::var_os("TENKTS_SERVER_SECRET_FILE")?;
                std::fs::read_to_string(f).ok()
            })
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if let Some(secret) = from_env {
            return Ok(Self::from_secret(&secret));
        }
        let file = db.with_file_name(SECRET_FILE);
        match std::fs::read_to_string(&file) {
            Ok(text) => Ok(Self::from_secret(text.trim())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let secret = random(32);
                let mut options = std::fs::OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
                match options.open(&file) {
                    Ok(mut f) => {
                        std::io::Write::write_all(&mut f, secret.as_bytes())
                            .map_err(|e| anyhow::anyhow!("cannot write {}: {e}", file.display()))?;
                        Ok(Self::from_secret(&secret))
                    }
                    // Someone else (the server, or the command line) made it first.
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        let text = std::fs::read_to_string(&file)?;
                        Ok(Self::from_secret(text.trim()))
                    }
                    Err(e) => Err(anyhow::anyhow!("cannot create {}: {e}", file.display())),
                }
            }
            Err(e) => Err(anyhow::anyhow!("cannot read {}: {e}", file.display())),
        }
    }

    fn seal(&self, name: &str, plain: &str) -> Result<String, String> {
        use base64::Engine as _;
        use chacha20poly1305::{
            aead::{Aead, AeadCore, KeyInit, OsRng, Payload},
            XChaCha20Poly1305,
        };
        if plain.is_empty() {
            return Ok(String::new());
        }
        let cipher = XChaCha20Poly1305::new(&self.0);
        let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
        let ct = cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: plain.as_bytes(),
                    aad: name.as_bytes(),
                },
            )
            .map_err(|_| "cannot encrypt the API key".to_string())?;
        let mut blob = nonce.to_vec();
        blob.extend(ct);
        Ok(format!(
            "{SEALED}{}",
            base64::engine::general_purpose::STANDARD.encode(blob)
        ))
    }

    /// The key as stored: sealed, or (a database from before sealing) plain.
    fn open(&self, name: &str, stored: &str) -> Result<String, String> {
        use base64::Engine as _;
        use chacha20poly1305::{
            aead::{Aead, KeyInit, Payload},
            XChaCha20Poly1305, XNonce,
        };
        let Some(sealed) = stored.strip_prefix(SEALED) else {
            return Ok(stored.to_string());
        };
        let blob = base64::engine::general_purpose::STANDARD
            .decode(sealed)
            .ok()
            .filter(|b| b.len() > 24)
            .ok_or_else(|| format!("the API key of model login {name} is damaged"))?;
        let (nonce, ct) = blob.split_at(24);
        let plain = XChaCha20Poly1305::new(&self.0)
            .decrypt(XNonce::from_slice(nonce), Payload { msg: ct, aad: name.as_bytes() })
            .map_err(|_| {
                format!(
                    "cannot decrypt the API key of model login {name}: wrong {SECRET_FILE} or TENKTS_SERVER_SECRET? Add the login again to replace it"
                )
            })?;
        String::from_utf8(plain).map_err(|_| format!("the API key of {name} is damaged"))
    }
}

impl Auth {
    pub fn open(
        path: &Path,
        providers: Vec<Provider>,
        public_url: &str,
        allow: Allow,
    ) -> anyhow::Result<Self> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        let sealer = Sealer::for_database(path)?;
        Self::with_connection(conn, providers, public_url, allow, sealer)
    }

    pub fn in_memory(providers: Vec<Provider>, public_url: &str, allow: Allow) -> Self {
        Self::with_connection(
            Connection::open_in_memory().unwrap(),
            providers,
            public_url,
            allow,
            Sealer::random(),
        )
        .unwrap()
    }

    fn with_connection(
        conn: Connection,
        providers: Vec<Provider>,
        public_url: &str,
        allow: Allow,
        sealer: Sealer,
    ) -> anyhow::Result<Self> {
        tenkts_store::sqlite::tune(&conn)?;
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch(metering::SCHEMA)?;
        conn.execute_batch(fleet::SCHEMA)?;
        conn.execute_batch(clarifier_usage::SCHEMA)?;
        gun::migrate(&conn)?;
        // Databases made before a model login could have a price of its own: the
        // prices they had become their models' prices on every login.
        let old_prices: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('model_prices')
             WHERE NOT EXISTS (SELECT 1 FROM pragma_table_info('model_prices') WHERE name = 'login')",
            [],
            |r| r.get(0),
        )?;
        if old_prices {
            conn.execute_batch(&format!(
                "BEGIN;
                 ALTER TABLE model_prices RENAME TO model_prices_before_logins;
                 {}
                 INSERT INTO model_prices (model, login, since, input, output, cache_read, cache_write)
                     SELECT model, '', since, input, output, cache_read, cache_write
                     FROM model_prices_before_logins;
                 DROP TABLE model_prices_before_logins;
                 COMMIT;",
                metering::PRICES_SCHEMA
            ))?;
        } else {
            conn.execute_batch(metering::PRICES_SCHEMA)?;
        }
        conn.execute_batch(invites::SCHEMA)?;
        conn.execute_batch(billing::SCHEMA)?;
        conn.execute_batch(store_billing::SCHEMA)?;
        conn.execute_batch(groups::SCHEMA)?;
        conn.execute_batch(avatar::SCHEMA)?;
        groups::migrate(&conn)?;
        // The old engine's tables (auth/shared.rs) are no longer made: what a server that ran
        // before still has moves onto GUN (`Auth::move_old_pages`) and they are dropped.
        // Databases made before there were passwords.
        let has_password: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('users') WHERE name = 'password_hash'",
            [],
            |r| r.get(0),
        )?;
        if !has_password {
            conn.execute_batch("ALTER TABLE users ADD COLUMN password_hash TEXT")?;
        }
        // Databases made before there were model logins.
        let has_login: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('users') WHERE name = 'model_login_id'",
            [],
            |r| r.get(0),
        )?;
        if !has_login {
            conn.execute_batch("ALTER TABLE users ADD COLUMN model_login_id INTEGER")?;
        }
        // Model logins made before their context window could be set: the usual one.
        let has_window: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('model_logins') WHERE name = 'context_window'",
            [],
            |r| r.get(0),
        )?;
        if !has_window {
            conn.execute_batch(
                "ALTER TABLE model_logins ADD COLUMN context_window INTEGER NOT NULL DEFAULT 0",
            )?;
        }
        // Databases made before there were roles: everyone keeps doing what they did.
        let has_role: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('users') WHERE name = 'role'",
            [],
            |r| r.get(0),
        )?;
        if !has_role {
            conn.execute_batch(
                "ALTER TABLE users ADD COLUMN role TEXT NOT NULL DEFAULT 'administrator'",
            )?;
        }
        // Databases made before we noted when someone was last active.
        let has_seen: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('users') WHERE name = 'last_seen'",
            [],
            |r| r.get(0),
        )?;
        if !has_seen {
            conn.execute_batch(
                "ALTER TABLE users ADD COLUMN last_seen INTEGER NOT NULL DEFAULT 0",
            )?;
        }
        // Databases made before there were several clarifier logins.
        let has_clarifier: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('users') WHERE name = 'clarifier_login_id'",
            [],
            |r| r.get(0),
        )?;
        if !has_clarifier {
            conn.execute_batch("ALTER TABLE users ADD COLUMN clarifier_login_id INTEGER")?;
        }
        // Databases made before addresses were confirmed: everyone keeps what they have.
        // Only `register` makes an account that is not verified.
        let has_verified: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('users') WHERE name = 'email_verified'",
            [],
            |r| r.get(0),
        )?;
        if !has_verified {
            conn.execute_batch(
                "ALTER TABLE users ADD COLUMN email_verified INTEGER NOT NULL DEFAULT 1",
            )?;
        }
        // Databases made before invite codes. The batch an account came in with (see
        // `invites`): it keeps the account admitted whatever the allow list says.
        let has_invite: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('users') WHERE name = 'invite_batch_id'",
            [],
            |r| r.get(0),
        )?;
        if !has_invite {
            conn.execute_batch("ALTER TABLE users ADD COLUMN invite_batch_id INTEGER")?;
        }
        // Databases made before sessions noted the app's version and system.
        let has_client: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('sessions') WHERE name = 'app_version'",
            [],
            |r| r.get(0),
        )?;
        if !has_client {
            conn.execute_batch(
                "ALTER TABLE sessions ADD COLUMN app_version TEXT NOT NULL DEFAULT '';
                 ALTER TABLE sessions ADD COLUMN os TEXT NOT NULL DEFAULT '';
                 ALTER TABLE sessions ADD COLUMN seen_at INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        // Databases made when only the desktop app had releases: that one is the desktop's.
        let has_one_release: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'app_release'",
            [],
            |r| r.get(0),
        )?;
        if has_one_release {
            conn.execute_batch(
                "BEGIN;
                 INSERT OR IGNORE INTO app_releases (platform, latest, minimum, url, notes, set_at)
                     SELECT 'desktop', latest, minimum, url, notes, set_at FROM app_release;
                 DROP TABLE app_release;
                 COMMIT;",
            )?;
        }
        billing::migrate(&conn)?;
        store_billing::migrate(&conn)?;
        let auth = Auth {
            db: Mutex::new(conn),
            sealer,
            providers,
            public_url: public_url.trim_end_matches('/').to_string(),
            allow,
            passwords: true,
            invites_required: false,
            max_upload: tenkts_store::files::DEFAULT_UPLOAD_LIMIT,
            max_library: DEFAULT_MAX_LIBRARY,
            default_role: Role::User,
            release: None,
            errors_key: None,
            site_url: "https://tinker.click".into(),
            mailer: None,
            gun: None,
            gun_arbiter: Mutex::new(None),
            mail_cache: Mutex::new(None),
            signin_cache: Mutex::new(HashMap::new()),
            agent: ureq::AgentBuilder::new()
                .user_agent(concat!("tenkts-server/", env!("CARGO_PKG_VERSION")))
                .timeout_connect(Duration::from_secs(10))
                .timeout_read(Duration::from_secs(15))
                .timeout_write(Duration::from_secs(15))
                .build(),
        };
        auth.seal_stored_keys()?;
        auth.move_old_clarifier()?;
        Ok(auth)
    }

    /// The one clarifier of earlier versions becomes the login `jev`, the
    /// default, with everyone on it. A key that cannot be opened here (the wrong
    /// secret, say) leaves it where it is, for a start that can open it.
    fn move_old_clarifier(&self) -> anyhow::Result<()> {
        let mut db = self.db.lock().unwrap();
        let old: Option<String> = db
            .query_row(
                "SELECT value FROM server_settings WHERE key = 'clarifier'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let Some(old) = old else {
            return Ok(());
        };
        let Ok(c) = serde_json::from_str::<Clarifier>(&old) else {
            return Ok(());
        };
        let Ok(key) = self.sealer.open(OLD_CLARIFIER_SEAL, &c.api_key) else {
            return Ok(());
        };
        let tx = db.transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO clarifier_logins (name, endpoint, api_key, model, enabled, is_default, created_at)
             VALUES ('jev', ?1, ?2, ?3, ?4, NOT EXISTS (SELECT 1 FROM clarifier_logins), ?5)",
            params![
                c.endpoint,
                self.sealer
                    .seal(&clarifier_seal("jev"), &key)
                    .map_err(anyhow::Error::msg)?,
                c.model,
                c.enabled,
                now()
            ],
        )?;
        tx.execute(
            "UPDATE users SET clarifier_login_id = (SELECT id FROM clarifier_logins WHERE is_default = 1)
             WHERE clarifier_login_id IS NULL",
            [],
        )?;
        tx.execute("DELETE FROM server_settings WHERE key = 'clarifier'", [])?;
        tx.commit()?;
        Ok(())
    }

    /// Seal API keys saved before they were sealed.
    fn seal_stored_keys(&self) -> anyhow::Result<()> {
        let db = self.db.lock().unwrap();
        let plain: Vec<(i64, String, String)> = {
            let mut q = db.prepare(
                "SELECT id, name, api_key FROM model_logins WHERE api_key != '' AND api_key NOT LIKE 'enc1:%'",
            )?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect::<Result<_, _>>()?
        };
        for (id, name, key) in plain {
            let sealed = self.sealer.seal(&name, &key).map_err(anyhow::Error::msg)?;
            db.execute(
                "UPDATE model_logins SET api_key = ?2 WHERE id = ?1",
                params![id, sealed],
            )?;
        }
        Ok(())
    }

    /// Turn registering and signing in with an email and password on or off (on by default).
    pub fn with_passwords(mut self, on: bool) -> Self {
        self.passwords = on;
        self
    }

    /// Make an invite code mandatory for every new account but the first.
    pub fn with_invites_required(mut self, on: bool) -> Self {
        self.invites_required = on;
        self
    }

    pub fn invites_required(&self) -> bool {
        self.invites_required
    }

    /// Where published apps live on the web, e.g. `https://tinker.click`.
    pub fn with_site_url(mut self, url: &str) -> Self {
        self.site_url = url.trim().trim_end_matches('/').to_string();
        self
    }

    pub fn site_url(&self) -> &str {
        &self.site_url
    }

    /// The server's own address, as the app signs in to it.
    pub fn public_url(&self) -> &str {
        &self.public_url
    }

    /// Send mail for people with this (Share > Send by email…); without it, the app opens their own email app.
    pub fn with_mailer(mut self, mailer: Option<crate::mail::Mailer>) -> Self {
        self.mailer = mailer.map(Arc::new);
        self
    }

    /// `TENKTS_SERVER_RATINGS`: off turns ratings off in the database, unless
    /// they were already set there, which wins (`tinker-cli capabilities`).
    pub fn with_ratings(self, on: bool) -> Self {
        if !on {
            let _ = self.db.lock().unwrap().execute(
                "INSERT OR IGNORE INTO server_settings (key, value, set_at) VALUES ('capability.ratings', 'off', ?1)",
                params![now()],
            );
        }
        self
    }

    /// The largest file, in bytes, a person may add themselves (3 MB unless set;
    /// from the environment, one set with `set_max_upload` wins).
    pub fn with_max_upload(mut self, bytes: u64) -> Self {
        self.max_upload = bytes;
        self
    }

    /// The most one account's library may hold, in bytes: its files and the versions of
    /// its apps together. Without a limit one account could fill the server's disk.
    pub fn with_max_library(mut self, bytes: u64) -> Self {
        self.max_library = bytes;
        self
    }

    pub fn max_library(&self) -> u64 {
        self.max_library
    }

    /// The role new accounts get (`user` unless set). The first account on a server
    /// is always an administrator.
    pub fn with_default_role(mut self, role: Role) -> Self {
        self.default_role = role;
        self
    }

    /// Announce the desktop app's newest release, so older copies are asked to
    /// update (from the environment; one announced with `announce_release` wins).
    pub fn with_release(mut self, release: Option<tenkts_store::api::Release>) -> Self {
        self.release = release;
        self
    }

    /// The release of `platform` to announce: the one announced in the database
    /// (by `tinker-cli release set`, read on each call so it needs no restart),
    /// else, for the desktop, the environment's.
    pub fn release(&self, platform: Platform) -> Option<tenkts_store::api::Release> {
        match self.announced_release(platform) {
            Ok(Some((r, _))) => Some(r),
            _ if platform == Platform::Desktop => self.release.clone(),
            _ => None,
        }
    }

    /// The release of each app, as `/v1/health` announces them.
    pub fn releases(&self) -> tenkts_store::api::Releases {
        let mut all = tenkts_store::api::Releases::default();
        for p in Platform::ALL {
            all.set(p, self.release(p));
        }
        all
    }

    /// The release of `platform` announced in the database, and when (unix seconds).
    pub fn announced_release(
        &self,
        platform: Platform,
    ) -> Result<Option<(tenkts_store::api::Release, i64)>, String> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT latest, minimum, url, notes, set_at FROM app_releases WHERE platform = ?1",
                [platform.as_str()],
                |r| {
                    Ok((
                        tenkts_store::api::Release {
                            latest: r.get(0)?,
                            minimum: r.get(1)?,
                            url: r.get(2)?,
                            notes: r.get(3)?,
                        },
                        r.get(4)?,
                    ))
                },
            )
            .optional()
            .map_err(err)
    }

    /// Announce a new release of the `platform` app: copies older than `latest`
    /// are asked to update from the next time they ask, no restart needed.
    pub fn announce_release(
        &self,
        platform: Platform,
        r: &tenkts_store::api::Release,
    ) -> Result<(), String> {
        use tenkts_store::api::is_version;
        let r = tenkts_store::api::Release {
            latest: r.latest.trim().trim_start_matches(['v', 'V']).to_string(),
            minimum: r.minimum.trim().trim_start_matches(['v', 'V']).to_string(),
            url: r.url.trim().to_string(),
            notes: r.notes.trim().to_string(),
        };
        if !is_version(&r.latest) {
            return Err(format!("\"{}\" is not a version like 0.5.0", r.latest));
        }
        if !r.minimum.is_empty() {
            if !is_version(&r.minimum) {
                return Err(format!(
                    "the minimum \"{}\" is not a version like 0.4.0",
                    r.minimum
                ));
            }
            // A minimum above the newest would ask everyone for a version that does not exist.
            let newer = tenkts_store::api::Release {
                latest: r.minimum.clone(),
                ..Default::default()
            };
            if newer.nudge(&r.latest).is_some() {
                return Err(format!(
                    "the minimum {} is newer than the release {}",
                    r.minimum, r.latest
                ));
            }
        }
        if !r.url.starts_with("https://") {
            return Err("the download page must be an https:// address".into());
        }
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO app_releases (platform, latest, minimum, url, notes, set_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(platform) DO UPDATE SET latest = ?2, minimum = ?3, url = ?4, notes = ?5, set_at = ?6",
                params![platform.as_str(), r.latest, r.minimum, r.url, r.notes, now()],
            )
            .map_err(err)?;
        Ok(())
    }

    /// Stop announcing the release of `platform` in the database (for the
    /// desktop, the environment's, if any, applies again). Whether there was one.
    pub fn withdraw_release(&self, platform: Platform) -> Result<bool, String> {
        self.db
            .lock()
            .unwrap()
            .execute(
                "DELETE FROM app_releases WHERE platform = ?1",
                [platform.as_str()],
            )
            .map(|n| n > 0)
            .map_err(err)
    }

    /// The key that reads the error reports over the API (`GET /v1/admin/errors`).
    /// Without one that endpoint answers 404.
    pub fn with_errors_key(mut self, key: Option<String>) -> Self {
        self.errors_key = key.map(|k| Sha256::digest(k.as_bytes()).into());
        self
    }

    /// Whether reading the error reports over the API is on.
    pub fn errors_key_set(&self) -> bool {
        self.errors_key.is_some()
    }

    /// Whether `key` is the errors key. Compares the hashes in constant time.
    pub fn errors_key_matches(&self, key: &str) -> bool {
        let Some(want) = &self.errors_key else {
            return false;
        };
        let got: [u8; 32] = Sha256::digest(key.as_bytes()).into();
        want.iter().zip(got).fold(0u8, |d, (a, b)| d | (a ^ b)) == 0
    }

    /// The role for an account about to be made: administrator for the very
    /// first one, else the default role (`default_role`).
    /// Whether an account made now must come with an invite code: when the server asks
    /// for them, for every account but the first (nobody could hand that one a code).
    fn needs_invite(&self, db: &Connection) -> Result<bool, String> {
        if !self.invites_required {
            return Ok(false);
        }
        db.query_row("SELECT COUNT(*) > 0 FROM users", [], |r| r.get(0))
            .map_err(err)
    }

    fn new_role(&self, db: &Connection) -> Result<Role, String> {
        let first: bool = db
            .query_row("SELECT COUNT(*) = 0 FROM users", [], |r| r.get(0))
            .map_err(err)?;
        if first {
            return Ok(Role::Administrator);
        }
        Ok(Self::stored_default_role_in(db)?
            .map(|(r, _)| r)
            .unwrap_or(self.default_role))
    }

    /// The role new accounts get (but the first, which administers): the one
    /// set in the database (by `tinker-cli default-role set`, read on each
    /// sign-up so it needs no restart), else the environment's.
    pub fn default_role(&self) -> Role {
        match self.stored_default_role() {
            Ok(Some((role, _))) => role,
            _ => self.default_role,
        }
    }

    /// The default role set in the database, and when (unix seconds).
    pub fn stored_default_role(&self) -> Result<Option<(Role, i64)>, String> {
        Self::stored_default_role_in(&self.db.lock().unwrap())
    }

    fn stored_default_role_in(db: &Connection) -> Result<Option<(Role, i64)>, String> {
        db.query_row(
            "SELECT value, set_at FROM server_settings WHERE key = 'default_role'",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
        )
        .optional()
        .map(|found| found.and_then(|(v, at)| Some((Role::from_key(&v)?, at))))
        .map_err(err)
    }

    /// Set the role new accounts get. The very first account still
    /// administers. Applies from the next sign-up, no restart needed.
    pub fn set_default_role(&self, role: Role) -> Result<(), String> {
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO server_settings (key, value, set_at) VALUES ('default_role', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = ?1, set_at = ?2",
                params![role.key(), now()],
            )
            .map_err(err)?;
        Ok(())
    }

    /// Forget the default role set in the database (TENKTS_SERVER_DEFAULT_ROLE,
    /// else `user`, applies again). Whether there was one.
    pub fn clear_default_role(&self) -> Result<bool, String> {
        self.db
            .lock()
            .unwrap()
            .execute("DELETE FROM server_settings WHERE key = 'default_role'", [])
            .map(|n| n > 0)
            .map_err(err)
    }

    pub fn ratings_enabled(&self) -> bool {
        self.capability_on("ratings")
    }

    /// Ask a question is offered. The apps ask the model themselves, so it is
    /// the apps that keep to this: the server only says so in `/v1/health`.
    pub fn chat_enabled(&self) -> bool {
        self.capability_on("chat")
    }

    /// Password accounts must confirm their address before they get a model or
    /// clarifier login (see `verify`).
    pub fn verification_enabled(&self) -> bool {
        self.capability_on("verification")
    }

    /// The site puts the Tinker tile in the corner of published pages. The site draws
    /// it, so the server only says so in each page (`PublishedPage::badge`).
    pub fn badge_enabled(&self) -> bool {
        self.capability_on("badge")
    }

    /// Whether this capability is on for the whole server: on, unless turned off
    /// in the database (read on each call so it needs no restart).
    pub fn capability_on(&self, key: &str) -> bool {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT value FROM server_settings WHERE key = ?1",
                params![format!("capability.{key}")],
                |r| r.get::<_, String>(0),
            )
            .map_or(true, |v| v != "off")
    }

    /// Turn a capability on or off for the whole server (see `CAPABILITIES`).
    pub fn set_capability(&self, key: &str, on: bool) -> Result<(), String> {
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO server_settings (key, value, set_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = ?2, set_at = ?3",
                params![
                    format!("capability.{key}"),
                    if on { "on" } else { "off" },
                    now()
                ],
            )
            .map_err(err)?;
        Ok(())
    }

    /// The largest file, in bytes, a person may add themselves: the one set in
    /// the database (by `tinker-cli upload-limit set`, read on each call so it
    /// needs no restart), else the environment's.
    pub fn max_upload(&self) -> u64 {
        match self.stored_max_upload() {
            Ok(Some((bytes, _))) => bytes,
            _ => self.max_upload,
        }
    }

    /// The upload limit set in the database, in bytes, and when (unix seconds).
    pub fn stored_max_upload(&self) -> Result<Option<(u64, i64)>, String> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT value, set_at FROM server_settings WHERE key = 'max_upload'",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            )
            .optional()
            .map(|found| found.and_then(|(v, at)| Some((v.parse().ok()?, at))))
            .map_err(err)
    }

    /// Set the largest file, in bytes, a person may add themselves: above 0 and
    /// at most `files::MAX_BYTES`. Applies from the next upload, no restart needed.
    pub fn set_max_upload(&self, bytes: u64) -> Result<(), String> {
        let most = tenkts_store::files::MAX_BYTES;
        if bytes == 0 || bytes > most {
            return Err(format!(
                "the upload limit must be above 0 and at most {}",
                tenkts_store::files::megabytes(most)
            ));
        }
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO server_settings (key, value, set_at) VALUES ('max_upload', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = ?1, set_at = ?2",
                params![bytes.to_string(), now()],
            )
            .map_err(err)?;
        Ok(())
    }

    /// Forget the upload limit set in the database (the environment's, or
    /// 3 MB, applies again). Whether there was one.
    pub fn clear_max_upload(&self) -> Result<bool, String> {
        self.db
            .lock()
            .unwrap()
            .execute("DELETE FROM server_settings WHERE key = 'max_upload'", [])
            .map(|n| n > 0)
            .map_err(err)
    }

    // ------------------------------------------------------------ prompt clarifier

    fn clarifier_row(r: &rusqlite::Row) -> rusqlite::Result<Clarifier> {
        Ok(Clarifier {
            name: r.get(0)?,
            endpoint: r.get(1)?,
            api_key: r.get(2)?,
            model: r.get(3)?,
            enabled: r.get(4)?,
            is_default: r.get(5)?,
        })
    }

    const CLARIFIER_COLUMNS: &'static str = "name, endpoint, api_key, model, enabled, is_default";

    /// An address for a clarifier login, tidied; empty is the usual one.
    fn clarifier_endpoint(endpoint: &str) -> Result<String, String> {
        let e = endpoint.trim().trim_end_matches('/');
        if !e.is_empty() && !(e.starts_with("https://") || e.starts_with("http://")) {
            return Err(format!(
                "a Jev login's address must start with https://, not {e}"
            ));
        }
        Ok(e.to_string())
    }

    /// Every clarifier login with its key unsealed, the default first.
    pub fn clarifiers(&self) -> Result<Vec<Clarifier>, String> {
        let db = self.db.lock().unwrap();
        let mut q = db
            .prepare(&format!(
                "SELECT {} FROM clarifier_logins ORDER BY is_default DESC, name",
                Self::CLARIFIER_COLUMNS
            ))
            .map_err(err)?;
        let rows = q.query_map([], Self::clarifier_row).map_err(err)?;
        let rows: Vec<Clarifier> = rows.collect::<Result<_, _>>().map_err(err)?;
        rows.into_iter()
            .map(|mut c| {
                c.api_key = self.sealer.open(&clarifier_seal(&c.name), &c.api_key)?;
                Ok(c)
            })
            .collect()
    }

    /// Add a clarifier login, on, or replace what the one with this name has.
    /// The first one becomes the default. Applies from each person's next start
    /// or sign-in.
    pub fn save_clarifier(&self, login: &Clarifier) -> Result<(), String> {
        let name = login.name.trim();
        if name.is_empty() {
            return Err("a Jev login needs a name".into());
        }
        let key = login.api_key.trim();
        if key.is_empty() {
            return Err("a Jev login needs an API key".into());
        }
        let endpoint = Self::clarifier_endpoint(&login.endpoint)?;
        let db = self.db.lock().unwrap();
        db.execute(
            "INSERT INTO clarifier_logins (name, endpoint, api_key, model, enabled, is_default, created_at)
             VALUES (?1, ?2, ?3, ?4, 1, NOT EXISTS (SELECT 1 FROM clarifier_logins), ?5)
             ON CONFLICT(name) DO UPDATE SET endpoint = ?2, api_key = ?3, model = ?4",
            params![
                name,
                endpoint,
                self.sealer.seal(&clarifier_seal(name), key)?,
                login.model.trim(),
                now()
            ],
        )
        .map_err(err)?;
        // Anyone who signed up before there was a default gets the first one.
        db.execute(
            "UPDATE users SET clarifier_login_id = (SELECT id FROM clarifier_logins WHERE is_default = 1)
             WHERE clarifier_login_id IS NULL",
            [],
        )
        .map_err(err)?;
        Ok(())
    }

    /// Change some of a clarifier login and keep the rest: what is `None` stays,
    /// the key included. A new name keeps its people. It cannot be on without a
    /// key. Returns it as it is now.
    pub fn update_clarifier(
        &self,
        name: &str,
        change: &ClarifierChange,
    ) -> Result<Clarifier, String> {
        let Some(mut c) = self.clarifiers()?.into_iter().find(|c| c.name == name) else {
            return Err(format!("no Jev login named {name}"));
        };
        if let Some(n) = &change.name {
            c.name = n.trim().to_string();
        }
        if c.name.is_empty() {
            return Err("a Jev login needs a name".into());
        }
        if let Some(k) = &change.api_key {
            c.api_key = k.trim().to_string();
        }
        if let Some(e) = &change.endpoint {
            c.endpoint = Self::clarifier_endpoint(e)?;
        }
        if let Some(m) = &change.model {
            c.model = m.trim().to_string();
        }
        if let Some(on) = change.enabled {
            c.enabled = on;
        }
        if c.enabled && c.api_key.is_empty() {
            return Err("a Jev login needs an API key to be switched on".into());
        }
        let db = self.db.lock().unwrap();
        if c.name != name {
            let taken: bool = db
                .query_row(
                    "SELECT COUNT(*) > 0 FROM clarifier_logins WHERE name = ?1",
                    params![c.name],
                    |r| r.get(0),
                )
                .map_err(err)?;
            if taken {
                return Err(format!("there is already a Jev login named {}", c.name));
            }
        }
        // The key is sealed to the name, so a new name seals it again.
        db.execute(
            "UPDATE clarifier_logins SET name = ?2, endpoint = ?3, api_key = ?4, model = ?5, enabled = ?6
             WHERE name = ?1",
            params![
                name,
                c.name,
                c.endpoint,
                self.sealer.seal(&clarifier_seal(&c.name), &c.api_key)?,
                c.model,
                c.enabled
            ],
        )
        .map_err(err)?;
        Ok(c)
    }

    fn clarifier_id(db: &Connection, name: &str) -> Result<i64, String> {
        db.query_row(
            "SELECT id FROM clarifier_logins WHERE name = ?1",
            params![name],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?
        .ok_or_else(|| format!("no Jev login named {name}"))
    }

    /// Make this the clarifier login new people get.
    pub fn set_default_clarifier(&self, name: &str) -> Result<(), String> {
        let db = self.db.lock().unwrap();
        let id = Self::clarifier_id(&db, name)?;
        db.execute(
            "UPDATE clarifier_logins SET is_default = (id = ?1)",
            params![id],
        )
        .map_err(err)?;
        Ok(())
    }

    /// Remove a clarifier login; the people on it move to the default. The
    /// default goes only when it is the last: its people then have none and use
    /// the coach's own rules. Returns how many people it had.
    pub fn remove_clarifier(&self, name: &str) -> Result<usize, String> {
        let db = self.db.lock().unwrap();
        let id = Self::clarifier_id(&db, name)?;
        let (is_default, others): (bool, bool) = db
            .query_row(
                "SELECT is_default, (SELECT COUNT(*) > 0 FROM clarifier_logins WHERE id != ?1)
                 FROM clarifier_logins WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(err)?;
        if is_default && others {
            return Err(format!(
                "{name} is the default Jev login; make another one the default first"
            ));
        }
        let moved = db
            .execute(
                "UPDATE users SET clarifier_login_id =
                    (SELECT id FROM clarifier_logins WHERE is_default = 1 AND id != ?1)
                 WHERE clarifier_login_id = ?1",
                params![id],
            )
            .map_err(err)?;
        db.execute("DELETE FROM clarifier_logins WHERE id = ?1", params![id])
            .map_err(err)?;
        Ok(moved)
    }

    /// Give a person a clarifier login.
    pub fn assign_clarifier(&self, email: &str, name: &str) -> Result<(), String> {
        let email = Self::clean_email(email).map_err(|r| r.message().to_string())?;
        let db = self.db.lock().unwrap();
        let id = Self::clarifier_id(&db, name)?;
        let n = db
            .execute(
                "UPDATE users SET clarifier_login_id = ?1 WHERE email = ?2",
                params![id, email],
            )
            .map_err(err)?;
        if n == 0 {
            return Err(format!("no account for {email}"));
        }
        Ok(())
    }

    /// This person's clarifier login: the one assigned, else the default, when it is
    /// on and has a key, with the usual address and model filled in. A person on a
    /// login that is off gets none, not another. No key: see `clarifier_call_for`.
    pub fn clarifier_login_for(&self, user_id: &str) -> Result<Option<ClarifierLogin>, String> {
        Ok(self.clarifier_of(user_id)?.map(|c| ClarifierLogin {
            name: c.name,
            endpoint: c.endpoint,
            model: c.model,
        }))
    }

    /// As `clarifier_login_for`, with the key unsealed: for the proxy's call to
    /// TypeSafe only (`clarifier_proxy`), looked up on every call so a login switched
    /// off or a person moved to another takes effect at once.
    pub fn clarifier_call_for(&self, user_id: &str) -> Result<Option<ClarifierCall>, String> {
        let Some(c) = self.clarifier_of(user_id)? else {
            return Ok(None);
        };
        let api_key = self.sealer.open(&clarifier_seal(&c.name), &c.api_key)?;
        if api_key.is_empty() {
            return Ok(None);
        }
        Ok(Some(ClarifierCall {
            name: c.name,
            endpoint: c.endpoint,
            api_key,
            model: c.model,
        }))
    }

    /// The person's clarifier login with its key still sealed, when it is on and has
    /// one, and the usual address and model filled in.
    fn clarifier_of(&self, user_id: &str) -> Result<Option<Clarifier>, String> {
        let found = self
            .db
            .lock()
            .unwrap()
            .query_row(
                &format!(
                    "SELECT {} FROM clarifier_logins WHERE id = COALESCE(
                        (SELECT clarifier_login_id FROM users WHERE id = ?1),
                        (SELECT id FROM clarifier_logins WHERE is_default = 1))",
                    Self::CLARIFIER_COLUMNS
                ),
                params![user_id],
                Self::clarifier_row,
            )
            .optional()
            .map_err(err)?;
        let Some(mut c) = found.filter(|c| c.enabled && !c.api_key.is_empty()) else {
            return Ok(None);
        };
        if c.endpoint.is_empty() {
            c.endpoint = CLARIFIER_ENDPOINT.into();
        }
        if c.model.is_empty() {
            c.model = CLARIFIER_MODEL.into();
        }
        Ok(Some(c))
    }

    /// The clarifier login each person has, for the command line: (email, login name).
    pub fn clarifier_assignments(&self) -> Result<Vec<(String, String)>, String> {
        let db = self.db.lock().unwrap();
        let mut q = db
            .prepare(
                "SELECT u.email, COALESCE(c.name, d.name, '') FROM users u
                 LEFT JOIN clarifier_logins c ON c.id = u.clarifier_login_id
                 LEFT JOIN clarifier_logins d ON d.is_default = 1
                 ORDER BY u.email",
            )
            .map_err(err)?;
        let rows = q
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    /// The ways to sign in: the providers (set in the database or the environment), and `password`.
    pub fn provider_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .active_providers()
            .iter()
            .map(|p| p.name.to_string())
            .collect();
        if self.passwords {
            names.push("password".into());
        }
        names
    }

    pub fn passwords_enabled(&self) -> bool {
        self.passwords
    }

    pub fn user_count(&self) -> i64 {
        self.db
            .lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .unwrap_or(0)
    }

    fn redirect_uri(&self, provider: &str) -> String {
        format!("{}/v1/auth/callback/{provider}", self.public_url)
    }

    // ------------------------------------------------------------ the flow

    /// Step 1: the app starts a sign-in.
    pub fn start(&self, provider: &str) -> Result<SignInStart, String> {
        self.start_with_invite(provider, "")
    }

    /// Step 1, from the create-your-account card: `invite` is the code typed there
    /// (empty for none). It is checked only if the sign-in makes an account.
    pub fn start_with_invite(&self, provider: &str, invite: &str) -> Result<SignInStart, String> {
        let p = self
            .provider(provider)
            .ok_or_else(|| format!("this server does not offer sign-in with {provider}"))?;
        let login_id = random(24);
        let poll_key = random(24);
        // Eight digits, shown as 1234-5678.
        let n = u32::from_str_radix(&random(4), 16).unwrap_or(0) % 100_000_000;
        let code = format!("{:04}-{:04}", n / 10_000, n % 10_000);
        let url = format!(
            "{}?client_id={}&redirect_uri={}&response_type=code&scope={}&state={}{}",
            p.authorize_url,
            enc(&p.client_id),
            enc(&self.redirect_uri(provider)),
            enc(p.scope),
            login_id,
            match p.name {
                "google" => "&prompt=select_account",
                // Asking for the name or email makes Apple post the answer back.
                "apple" => "&response_mode=form_post",
                _ => "",
            },
        );
        let invite: String = invite.trim().chars().take(64).collect();
        {
            let mut db = self.db.lock().unwrap();
            let tx = db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(err)?;
            tx.execute(
                "DELETE FROM sign_ins WHERE created_at <= ?1",
                params![now() - LOGIN_SECS],
            )
            .map_err(err)?;
            let under_way: i64 = tx
                .query_row("SELECT COUNT(*) FROM sign_ins", [], |r| r.get(0))
                .map_err(err)?;
            if under_way >= MAX_SIGN_INS {
                return Err(TOO_MANY_SIGN_INS.into());
            }
            tx.execute(
                "INSERT INTO sign_ins (login_id, provider, invite, poll_key, code, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![login_id, provider, invite, poll_key, code, now()],
            )
            .map_err(err)?;
            tx.commit().map_err(err)?;
        }
        Ok(SignInStart {
            login_id,
            poll_key,
            url,
            code,
        })
    }

    /// Step 2: the browser is back from the provider. Blocking (it calls the
    /// provider). Gives the code to show the person and the key their Confirm button
    /// sends (see `confirm`). `name`: the name the browser brought along (Apple sends it
    /// there, once, instead of in the profile).
    ///
    /// Sign-ins under way are kept in the database (`sign_ins`), so the browser may come
    /// back to another server process than the one the app started with.
    pub fn callback(
        &self,
        provider: &str,
        state: &str,
        code: &str,
        name: Option<&str>,
    ) -> Result<(String, String), String> {
        let (shown, invite): (String, String) = self
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT code, invite FROM sign_ins
                 WHERE login_id = ?1 AND provider = ?2 AND stage = 'waiting' AND created_at > ?3",
                params![state, provider, now() - LOGIN_SECS],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)?
            .ok_or("this sign-in is unknown or has expired; start it again in Tinker")?;
        let outcome = self
            .provider(provider)
            .ok_or_else(|| format!("unknown provider {provider}"))
            .and_then(|p| self.fetch_profile(&p, code, name))
            .and_then(|profile| self.account_with_invite(&profile, &invite));
        let expired = || "this sign-in has expired; start it again in Tinker".to_string();
        let db = self.db.lock().unwrap();
        match outcome {
            Ok(user) => {
                let confirm_key = random(24);
                let changed = db
                    .execute(
                        "UPDATE sign_ins SET stage = 'authenticated', user_id = ?2, confirm_key = ?3
                         WHERE login_id = ?1 AND stage = 'waiting'",
                        params![state, user.id, confirm_key],
                    )
                    .map_err(err)?;
                if changed == 0 {
                    return Err(expired());
                }
                Ok((shown, confirm_key))
            }
            Err(e) => {
                db.execute(
                    "UPDATE sign_ins SET stage = 'failed', message = ?2 WHERE login_id = ?1",
                    params![state, e],
                )
                .map_err(err)?;
                Err(e)
            }
        }
    }

    /// Record that the provider sent the browser back with an error.
    pub fn callback_failed(&self, state: &str, message: &str) {
        let _ = self.db.lock().unwrap().execute(
            "UPDATE sign_ins SET stage = 'failed', message = ?2 WHERE login_id = ?1",
            params![state, message],
        );
    }

    /// Step 3: the person confirmed that the codes match. `key` is the one `callback`
    /// gave their browser: the id alone (`state`) is known to whoever started the
    /// sign-in, who could otherwise confirm it for a person they sent to the provider.
    /// The session is made when the app collects it (`poll`), so no session token is
    /// ever kept in the clear.
    pub fn confirm(&self, state: &str, key: &str) -> Result<(), String> {
        let refused = || "this sign-in is unknown, expired or already used".to_string();
        let db = self.db.lock().unwrap();
        let confirm_key: String = db
            .query_row(
                "SELECT confirm_key FROM sign_ins
                 WHERE login_id = ?1 AND stage = 'authenticated' AND created_at > ?2",
                params![state, now() - LOGIN_SECS],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?
            .ok_or_else(refused)?;
        if confirm_key.is_empty() || !same(&confirm_key, key) {
            return Err(refused());
        }
        let changed = db
            .execute(
                "UPDATE sign_ins SET stage = 'done' WHERE login_id = ?1 AND stage = 'authenticated'",
                params![state],
            )
            .map_err(err)?;
        if changed == 0 {
            return Err(refused());
        }
        Ok(())
    }

    /// Step 4: the app collects the session (once).
    pub fn poll(&self, req: &PollRequest) -> SignInPoll {
        let gone = || SignInPoll::Error {
            message: "this sign-in has expired; start it again".into(),
        };
        let found = {
            let mut db = self.db.lock().unwrap();
            let tx = match db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate) {
                Ok(tx) => tx,
                Err(e) => return SignInPoll::Error { message: err(e) },
            };
            let collect = || -> rusqlite::Result<Option<(String, String, String)>> {
                let row: Option<(String, i64, String, String, String)> = tx
                    .query_row(
                        "SELECT poll_key, created_at, stage, user_id, message FROM sign_ins
                         WHERE login_id = ?1",
                        params![req.login_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                    )
                    .optional()?;
                let Some((poll_key, created_at, stage, user_id, message)) = row else {
                    return Ok(None);
                };
                if !same(&poll_key, &req.poll_key) || created_at <= now() - LOGIN_SECS {
                    return Ok(None);
                }
                // Told once: a failure or a session goes to one poll only.
                if stage == "failed" || stage == "done" {
                    tx.execute(
                        "DELETE FROM sign_ins WHERE login_id = ?1",
                        params![req.login_id],
                    )?;
                }
                Ok(Some((stage, user_id, message)))
            };
            let found = collect();
            match found {
                Ok(found) => tx.commit().map(|()| found),
                Err(e) => Err(e),
            }
        };
        match found {
            Ok(Some((stage, user_id, message))) => match stage.as_str() {
                "failed" => SignInPoll::Error { message },
                "done" => {
                    let Some(user) = self.active_user(&user_id) else {
                        return gone();
                    };
                    match self.new_session(&user.id) {
                        Ok(token) => SignInPoll::Ok { token, user },
                        Err(message) => SignInPoll::Error { message },
                    }
                }
                _ => SignInPoll::Pending,
            },
            Ok(None) => gone(),
            Err(e) => SignInPoll::Error { message: err(e) },
        }
    }

    // ------------------------------------------------------------ the providers

    fn get_json(&self, url: &str, bearer: &str) -> Result<serde_json::Value, String> {
        self.agent
            .get(url)
            .set("Authorization", &format!("Bearer {bearer}"))
            .set("Accept", "application/json")
            .call()
            .map_err(|e| format!("could not read the profile: {e}"))?
            .into_json()
            .map_err(|e| format!("unreadable profile: {e}"))
    }

    fn fetch_profile(
        &self,
        p: &Provider,
        code: &str,
        name: Option<&str>,
    ) -> Result<Profile, String> {
        let redirect = self.redirect_uri(p.name);
        let secret = match &p.apple {
            Some(key) => key.client_secret(&p.client_id),
            None => p.client_secret.clone(),
        };
        let reply: serde_json::Value = self
            .agent
            .post(&p.token_url)
            .set("Accept", "application/json")
            .send_form(&[
                ("client_id", p.client_id.as_str()),
                ("client_secret", secret.as_str()),
                ("code", code),
                ("redirect_uri", redirect.as_str()),
                ("grant_type", "authorization_code"),
            ])
            .map_err(|e| format!("{} refused the sign-in: {e}", p.name))?
            .into_json()
            .map_err(|e| format!("unreadable answer from {}: {e}", p.name))?;
        if p.name == "apple" {
            return apple_profile(&reply, &p.client_id, name);
        }
        let access = reply["access_token"].as_str().ok_or_else(|| {
            format!(
                "{} refused the sign-in: {}",
                p.name,
                reply["error_description"]
                    .as_str()
                    .or(reply["error"].as_str())
                    .unwrap_or("no access token")
            )
        })?;
        let info = self.get_json(&p.profile_url, access)?;
        match p.name {
            "google" => Ok(Profile {
                provider: "google".into(),
                subject: info["sub"]
                    .as_str()
                    .ok_or("Google sent no account id")?
                    .to_string(),
                email: info["email"].as_str().map(str::to_string),
                email_verified: info["email_verified"].as_bool().unwrap_or(false),
                name: info["name"].as_str().unwrap_or_default().to_string(),
                login: None,
            }),
            _ => {
                let subject = info["id"]
                    .as_i64()
                    .map(|i| i.to_string())
                    .or_else(|| info["id"].as_str().map(str::to_string))
                    .ok_or("GitHub sent no account id")?;
                let emails = self.get_json(&p.emails_url, access)?;
                let list = emails.as_array().cloned().unwrap_or_default();
                let pick = |primary: bool| {
                    list.iter()
                        .find(|e| {
                            e["verified"].as_bool() == Some(true)
                                && (!primary || e["primary"].as_bool() == Some(true))
                        })
                        .and_then(|e| e["email"].as_str())
                        .map(str::to_string)
                };
                let email = pick(true).or_else(|| pick(false));
                let login = info["login"].as_str().map(str::to_string);
                Ok(Profile {
                    provider: "github".into(),
                    subject,
                    email_verified: email.is_some(),
                    email,
                    name: info["name"]
                        .as_str()
                        .filter(|n| !n.is_empty())
                        .or(login.as_deref())
                        .unwrap_or_default()
                        .to_string(),
                    login,
                })
            }
        }
    }

    // ------------------------------------------------------------ model logins

    fn model_login_row(r: &rusqlite::Row) -> rusqlite::Result<ModelLogin> {
        Ok(ModelLogin {
            name: r.get(0)?,
            provider: r.get(1)?,
            api_key: r.get(2)?,
            base_url: r.get(3)?,
            model: r.get(4)?,
            is_default: r.get(5)?,
            context_window: r.get::<_, i64>(6)?.max(0) as u64,
        })
    }

    const MODEL_LOGIN_COLUMNS: &'static str =
        "name, provider, api_key, base_url, model, is_default, context_window";

    /// Decrypt the API key of a login read from the database.
    fn unsealed(&self, mut l: ModelLogin) -> Result<ModelLogin, String> {
        l.api_key = self.sealer.open(&l.name, &l.api_key)?;
        Ok(l)
    }

    /// Every model login, the default first.
    pub fn model_logins(&self) -> Result<Vec<ModelLogin>, String> {
        let db = self.db.lock().unwrap();
        let mut q = db
            .prepare(&format!(
                "SELECT {} FROM model_logins ORDER BY is_default DESC, name",
                Self::MODEL_LOGIN_COLUMNS
            ))
            .map_err(err)?;
        let rows = q.query_map([], Self::model_login_row).map_err(err)?;
        let rows: Vec<ModelLogin> = rows.collect::<Result<_, _>>().map_err(err)?;
        rows.into_iter().map(|l| self.unsealed(l)).collect()
    }

    /// Add a model login, or replace the one with this name. The first one
    /// becomes the default.
    pub fn save_model_login(&self, login: &ModelLogin) -> Result<(), String> {
        let name = login.name.trim();
        if name.is_empty() || login.provider.trim().is_empty() {
            return Err("a model login needs a name and a provider".into());
        }
        let db = self.db.lock().unwrap();
        db.execute(
            "INSERT INTO model_logins (name, provider, api_key, base_url, model, is_default, created_at, context_window)
             VALUES (?1, ?2, ?3, ?4, ?5, NOT EXISTS (SELECT 1 FROM model_logins), ?6, ?7)
             ON CONFLICT(name) DO UPDATE SET provider = ?2, api_key = ?3, base_url = ?4, model = ?5,
                context_window = ?7",
            params![
                name,
                login.provider.trim(),
                self.sealer.seal(name, login.api_key.trim())?,
                login.base_url.trim().trim_end_matches('/'),
                login.model.trim(),
                now(),
                login.context_window as i64
            ],
        )
        .map_err(err)?;
        // Anyone who signed up before there was a default gets the first one.
        db.execute(
            "UPDATE users SET model_login_id = (SELECT id FROM model_logins WHERE is_default = 1)
             WHERE model_login_id IS NULL",
            [],
        )
        .map_err(err)?;
        Ok(())
    }

    /// Change some of a model login and keep the rest: what is `None` stays,
    /// the API key included. A new name keeps its people. Returns the name.
    pub fn update_model_login(
        &self,
        name: &str,
        change: &ModelLoginChange,
    ) -> Result<String, String> {
        let Some(old) = self.model_logins()?.into_iter().find(|l| l.name == name) else {
            return Err(format!("no model login named {name}"));
        };
        let pick = |new: &Option<String>, old: String| {
            new.as_deref().map(|v| v.trim().to_string()).unwrap_or(old)
        };
        let new_name = pick(&change.name, old.name);
        let provider = pick(&change.provider, old.provider);
        if new_name.is_empty() || provider.is_empty() {
            return Err("a model login needs a name and a provider".into());
        }
        let api_key = pick(&change.api_key, old.api_key);
        let base_url = pick(&change.base_url, old.base_url)
            .trim_end_matches('/')
            .to_string();
        let model = pick(&change.model, old.model);
        let context_window = change.context_window.unwrap_or(old.context_window);
        let db = self.db.lock().unwrap();
        if new_name != name {
            let taken: bool = db
                .query_row(
                    "SELECT COUNT(*) > 0 FROM model_logins WHERE name = ?1",
                    params![new_name],
                    |r| r.get(0),
                )
                .map_err(err)?;
            if taken {
                return Err(format!("there is already a model login named {new_name}"));
            }
        }
        // The key is sealed to the name, so a new name seals it again.
        db.execute(
            "UPDATE model_logins SET name = ?2, provider = ?3, api_key = ?4, base_url = ?5, model = ?6,
                context_window = ?7
             WHERE name = ?1",
            params![
                name,
                new_name,
                provider,
                self.sealer.seal(&new_name, &api_key)?,
                base_url,
                model,
                context_window as i64
            ],
        )
        .map_err(err)?;
        // Its own prices go with it.
        db.execute(
            "UPDATE model_prices SET login = ?2 WHERE login = ?1",
            params![name, new_name],
        )
        .map_err(err)?;
        Ok(new_name)
    }

    /// Make this the login new people get (and the one anyone without one uses).
    pub fn set_default_model_login(&self, name: &str) -> Result<(), String> {
        let db = self.db.lock().unwrap();
        let id: Option<i64> = db
            .query_row(
                "SELECT id FROM model_logins WHERE name = ?1",
                params![name],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        let Some(id) = id else {
            return Err(format!("no model login named {name}"));
        };
        db.execute(
            "UPDATE model_logins SET is_default = (id = ?1)",
            params![id],
        )
        .map_err(err)?;
        Ok(())
    }

    /// Remove a model login; the people on it move to the default. The default
    /// itself cannot be removed: make another one the default first.
    /// Returns how many people moved.
    pub fn remove_model_login(&self, name: &str) -> Result<usize, String> {
        let db = self.db.lock().unwrap();
        let found: Option<(i64, bool)> = db
            .query_row(
                "SELECT id, is_default FROM model_logins WHERE name = ?1",
                params![name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)?;
        let Some((id, is_default)) = found else {
            return Err(format!("no model login named {name}"));
        };
        if is_default {
            return Err(format!(
                "{name} is the default model login; make another one the default first"
            ));
        }
        let moved = db
            .execute(
                "UPDATE users SET model_login_id = (SELECT id FROM model_logins WHERE is_default = 1)
                 WHERE model_login_id = ?1",
                params![id],
            )
            .map_err(err)?;
        db.execute("DELETE FROM model_logins WHERE id = ?1", params![id])
            .map_err(err)?;
        db.execute("DELETE FROM model_prices WHERE login = ?1", params![name])
            .map_err(err)?;
        Ok(moved)
    }

    /// Give a person a model login.
    pub fn assign_model_login(&self, email: &str, name: &str) -> Result<(), String> {
        let email = Self::clean_email(email).map_err(|r| r.message().to_string())?;
        let db = self.db.lock().unwrap();
        let id: Option<i64> = db
            .query_row(
                "SELECT id FROM model_logins WHERE name = ?1",
                params![name],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        let Some(id) = id else {
            return Err(format!("no model login named {name}"));
        };
        let n = db
            .execute(
                "UPDATE users SET model_login_id = ?1 WHERE email = ?2",
                params![id, email],
            )
            .map_err(err)?;
        if n == 0 {
            return Err(format!("no account for {email}"));
        }
        Ok(())
    }

    /// The model login this person uses: the one assigned, else the default,
    /// else none (the server has no model logins).
    pub fn model_login_for(&self, user_id: &str) -> Result<Option<ModelLogin>, String> {
        let db = self.db.lock().unwrap();
        db.query_row(
            &format!(
                "SELECT {} FROM model_logins WHERE id = COALESCE(
                    (SELECT model_login_id FROM users WHERE id = ?1),
                    (SELECT id FROM model_logins WHERE is_default = 1))",
                Self::MODEL_LOGIN_COLUMNS
            ),
            params![user_id],
            Self::model_login_row,
        )
        .optional()
        .map_err(err)?
        .map(|l| self.unsealed(l))
        .transpose()
    }

    /// The model login each person has, for the command line: (email, login name).
    pub fn model_login_assignments(&self) -> Result<Vec<(String, String)>, String> {
        let db = self.db.lock().unwrap();
        let mut q = db
            .prepare(
                "SELECT u.email, COALESCE(m.name, d.name, '') FROM users u
                 LEFT JOIN model_logins m ON m.id = u.model_login_id
                 LEFT JOIN model_logins d ON d.is_default = 1
                 ORDER BY u.email",
            )
            .map_err(err)?;
        let rows = q
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    // ------------------------------------------------------------ accounts

    /// The account for this profile, created on the first sign-in. Refuses
    /// people the allow list does not name and disabled accounts.
    pub fn account(&self, profile: &Profile) -> Result<AuthUser, String> {
        self.account_with_invite(profile, "")
    }

    /// `account`, with the invite code typed on the create-your-account card (empty for
    /// none). It counts only when this makes an account: then a wrong code refuses the
    /// sign-in, and a good one admits the person whatever the allow list says, makes them
    /// a power user and adds its credit (see `invites`). An account that exists ignores it.
    pub fn account_with_invite(&self, profile: &Profile, invite: &str) -> Result<AuthUser, String> {
        let email = match (&profile.email, profile.email_verified) {
            (Some(e), true) => e.trim().to_lowercase(),
            _ => {
                return Err(format!(
                    "{} did not share a verified email address, which Tinker needs",
                    profile.provider
                ))
            }
        };
        self.discard_unconfirmed(&email, profile);
        let db = self.db.lock().unwrap();
        let by_identity: Option<String> = db
            .query_row(
                "SELECT user_id FROM identities WHERE provider = ?1 AND subject = ?2",
                params![profile.provider, profile.subject],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        // Who comes in: someone on the allow list; an account that came in with an invite;
        // or, for an account about to be made, someone with a good invite code.
        let existing_email: Option<String> = match &by_identity {
            Some(id) => db
                .query_row("SELECT email FROM users WHERE id = ?1", params![id], |r| {
                    r.get(0)
                })
                .optional()
                .map_err(err)?,
            None => db
                .query_row(
                    "SELECT email FROM users WHERE email = ?1",
                    params![email],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err)?,
        };
        let grant = match (&existing_email, invite.trim()) {
            (None, code) if !code.is_empty() => Some(invites::find(&db, code)?),
            (None, _) if self.needs_invite(&db)? => return Err(NEEDS_INVITE.into()),
            _ => None,
        };
        let admitted = self.allow.permits(&email, profile.login.as_deref())
            || grant.is_some()
            || existing_email.is_some_and(|e| invites::invited_in(&db, &e))
            // The provider vouches for the address, so a group invitation to it admits it.
            || groups::admits(&db, &email);
        if !admitted {
            return Err(format!(
                "{email} is not allowed on this server; ask its administrator to add you"
            ));
        }
        let by_email = || -> Result<Option<String>, String> {
            let found: Option<(String, bool)> = db
                .query_row(
                    "SELECT id, password_hash IS NOT NULL FROM users WHERE email = ?1",
                    params![email],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(err)?;
            match found {
                // That address has a password account. The provider has just verified that
                // whoever signs in owns the address, so the account becomes theirs and theirs
                // only: it moves to the provider, its password goes and its sessions end. Had
                // someone else registered the address with a password, they are locked out.
                // (One that never confirmed the address is gone by now: `discard_unconfirmed`.)
                Some((id, true)) => {
                    db.execute(
                        "UPDATE users SET password_hash = NULL, email_verified = 1 WHERE id = ?1",
                        params![id],
                    )
                    .map_err(err)?;
                    db.execute("DELETE FROM sessions WHERE user_id = ?1", params![id])
                        .map_err(err)?;
                    db.execute("DELETE FROM billing_links WHERE user_id = ?1", params![id])
                        .map_err(err)?;
                    eprintln!(
                        "{email}: the password account now signs in with {} (password removed, sessions ended)",
                        profile.provider
                    );
                    Ok(Some(id))
                }
                other => Ok(other.map(|(id, _)| id)),
            }
        };
        let id = match by_identity {
            Some(id) => id,
            None => match by_email()? {
                Some(id) => id,
                None => {
                    let id = uuid::Uuid::new_v4().simple().to_string();
                    let role = match (&grant, self.new_role(&db)?) {
                        (Some(_), r) if r != Role::Administrator => invites::INVITE_ROLE,
                        (_, r) => r,
                    };
                    // The account and the code's use together, or neither (a code used up
                    // by someone else meanwhile).
                    let tx = db.unchecked_transaction().map_err(err)?;
                    tx.execute(
                        "INSERT INTO users (id, email, name, role, created_at, last_login, model_login_id, clarifier_login_id, invite_batch_id) VALUES (?1, ?2, ?3, ?4, ?5, ?5, (SELECT id FROM model_logins WHERE is_default = 1), (SELECT id FROM clarifier_logins WHERE is_default = 1), ?6)",
                        params![id, email, profile.name, role.key(), now(), grant.as_ref().map(|g| g.batch_id())],
                    )
                    .map_err(err)?;
                    if let Some(g) = &grant {
                        invites::redeem(&tx, g, &id, &email)?;
                    }
                    tx.commit().map_err(err)?;
                    id
                }
            },
        };
        db.execute(
            "INSERT OR IGNORE INTO identities (provider, subject, user_id) VALUES (?1, ?2, ?3)",
            params![profile.provider, profile.subject, id],
        )
        .map_err(err)?;
        let (name, disabled, role): (String, bool, String) = db
            .query_row(
                "SELECT name, disabled, role FROM users WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(err)?;
        if disabled {
            return Err(format!("the account {email} is disabled"));
        }
        let name = if name.is_empty() {
            profile.name.clone()
        } else {
            name
        };
        db.execute(
            "UPDATE users SET last_login = ?2, name = ?3 WHERE id = ?1",
            params![id, now(), name],
        )
        .map_err(err)?;
        Ok(AuthUser {
            id,
            email,
            name,
            role: role_of(&role),
        })
    }

    fn new_session(&self, user_id: &str) -> Result<String, String> {
        let token = format!("tk_{}", random(32));
        let db = self.db.lock().unwrap();
        db.execute("DELETE FROM sessions WHERE expires_at < ?1", params![now()])
            .map_err(err)?;
        clarifier_usage::prune(&db).map_err(err)?;
        db.execute(
            "INSERT INTO sessions (token_hash, user_id, expires_at) VALUES (?1, ?2, ?3)",
            params![hash(&token), user_id, now() + SESSION_DAYS * 86_400],
        )
        .map_err(err)?;
        Ok(token)
    }

    // ------------------------------------------------------------ passwords

    /// Letters@letters.tld, no spaces: all that can be checked without sending mail.
    fn clean_email(email: &str) -> Result<String, Refusal> {
        let e = email.trim().to_lowercase();
        let ok = e.len() <= 254
            && !e.contains(char::is_whitespace)
            && e.split_once('@').is_some_and(|(local, domain)| {
                !local.is_empty()
                    && !domain.contains('@')
                    && domain.contains('.')
                    && !domain.starts_with('.')
                    && !domain.ends_with('.')
            });
        if ok {
            Ok(e)
        } else {
            Err(Refusal::Bad("that is not an email address".into()))
        }
    }

    fn hash_password(password: &str) -> Result<String, Refusal> {
        let salt = SaltString::encode_b64(uuid::Uuid::new_v4().as_bytes())
            .map_err(|e| Refusal::Bad(e.to_string()))?;
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|h| h.to_string())
            .map_err(|e| Refusal::Bad(e.to_string()))
    }

    fn password_matches(hash: &str, password: &str) -> bool {
        PasswordHash::new(hash)
            .map(|h| {
                Argon2::default()
                    .verify_password(password.as_bytes(), &h)
                    .is_ok()
            })
            .unwrap_or(false)
    }

    /// Password accounts are admitted by the exact address (or `*`) only: the
    /// address is not verified, so `@domain` would prove nothing.
    /// An account that came in with an invite code is admitted too (see `invites`).
    /// Takes the lock: call it without holding it.
    /// A group invitation to the address admits it only while addresses are confirmed
    /// (`verification`): nothing reaches an account before its address is, so whoever
    /// signs up with someone else's invited address gets nowhere.
    fn password_allowed(&self, email: &str) -> bool {
        let confirming = self.verification_enabled();
        let db = self.db.lock().unwrap();
        self.allow.is_open()
            || self.allow.permits_address(email)
            || invites::invited_in(&db, email)
            || (confirming && groups::admits(&db, email))
    }

    /// Set a new password for a password account (the administrator's command line).
    /// It ends the person's sessions, so every computer signs in again with the new
    /// one. Returns how many sessions ended. An account that signs in with Google or
    /// GitHub has no password and is refused: the two kinds never merge.
    pub fn set_password(&self, email: &str, password: &str) -> Result<usize, String> {
        let email = Self::clean_email(email).map_err(|r| r.message().to_string())?;
        let n = password.chars().count();
        if n < MIN_PASSWORD {
            return Err(format!(
                "use a password of at least {MIN_PASSWORD} characters"
            ));
        }
        if n > MAX_PASSWORD {
            return Err(format!(
                "use a password of at most {MAX_PASSWORD} characters"
            ));
        }
        let found: Option<(String, Option<String>)> = {
            let db = self.db.lock().unwrap();
            db.query_row(
                "SELECT id, password_hash FROM users WHERE email = ?1",
                params![email],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)?
        };
        let Some((id, current)) = found else {
            return Err(format!("no account for {email}"));
        };
        if current.is_none() {
            return Err(format!(
                "{email} signs in with Google or GitHub and has no password to change"
            ));
        }
        // Hashed outside the lock: it takes a moment.
        let hash = Self::hash_password(password).map_err(|r| r.message().to_string())?;
        let db = self.db.lock().unwrap();
        db.execute(
            "UPDATE users SET password_hash = ?2 WHERE id = ?1",
            params![id, hash],
        )
        .map_err(err)?;
        db.execute("DELETE FROM sessions WHERE user_id = ?1", params![id])
            .map_err(err)
    }

    /// Create an account with a password, signed in. Blocking (hashes).
    pub fn register(
        &self,
        email: &str,
        password: &str,
        name: &str,
    ) -> Result<(String, AuthUser), Refusal> {
        self.register_with_invite(email, password, name, "")
    }

    /// `register` with the invite code typed on the card (empty for none). A good one
    /// admits the person whatever the allow list says, confirms the address, makes them a
    /// power user and adds its credit (see `invites`); a wrong one refuses the sign-up.
    pub fn register_with_invite(
        &self,
        email: &str,
        password: &str,
        name: &str,
        invite: &str,
    ) -> Result<(String, AuthUser), Refusal> {
        if !self.passwords {
            return Err(Refusal::Denied(
                "this server does not accept sign-up with a password".into(),
            ));
        }
        let email = Self::clean_email(email)?;
        let n = password.chars().count();
        if n < MIN_PASSWORD {
            return Err(Refusal::Bad(format!(
                "use a password of at least {MIN_PASSWORD} characters"
            )));
        }
        if n > MAX_PASSWORD {
            return Err(Refusal::Bad(format!(
                "use a password of at most {MAX_PASSWORD} characters"
            )));
        }
        let invite = invite.trim();
        let grant = if invite.is_empty() {
            if self.needs_invite(&self.db.lock().unwrap()).map_err(Refusal::Bad)? {
                return Err(Refusal::Denied(NEEDS_INVITE.into()));
            }
            None
        } else {
            Some(invites::find(&self.db.lock().unwrap(), invite).map_err(Refusal::Denied)?)
        };
        if grant.is_none() && !self.password_allowed(&email) {
            return Err(Refusal::Denied(format!(
                "{email} may not register with a password; ask the administrator to list this exact address"
            )));
        }
        let name: String = name.trim().chars().take(100).collect();
        if name.is_empty() {
            return Err(Refusal::Bad(NEEDS_NAME.into()));
        }
        let hash = Self::hash_password(password)?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        // With verification off nobody is asked to confirm, so the address counts as
        // confirmed from the start (read before the lock: it takes the lock itself).
        // An invite vouches for the person, so their address needs no confirming either.
        let verified = grant.is_some() || !self.verification_enabled();
        let role;
        {
            let db = self.db.lock().unwrap();
            let taken: bool = db
                .query_row(
                    "SELECT COUNT(*) > 0 FROM users WHERE email = ?1",
                    params![email],
                    |r| r.get(0),
                )
                .map_err(|e| Refusal::Bad(err(e)))?;
            if taken {
                return Err(Refusal::Bad(format!("{email} already has an account")));
            }
            role = match (&grant, self.new_role(&db).map_err(Refusal::Bad)?) {
                (Some(_), r) if r != Role::Administrator => invites::INVITE_ROLE,
                (_, r) => r,
            };
            // The account and the code's use together, or neither.
            let tx = db
                .unchecked_transaction()
                .map_err(|e| Refusal::Bad(err(e)))?;
            tx.execute(
                "INSERT INTO users (id, email, name, password_hash, role, created_at, last_login, model_login_id, clarifier_login_id, email_verified, invite_batch_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, (SELECT id FROM model_logins WHERE is_default = 1), (SELECT id FROM clarifier_logins WHERE is_default = 1), ?7, ?8)",
                params![id, email, name, hash, role.key(), now(), verified, grant.as_ref().map(|g| g.batch_id())],
            )
            .map_err(|e| Refusal::Bad(err(e)))?;
            if let Some(g) = &grant {
                invites::redeem(&tx, g, &id, &email).map_err(Refusal::Denied)?;
            }
            tx.commit().map_err(|e| Refusal::Bad(err(e)))?;
        }
        let token = self.new_session(&id).map_err(Refusal::Bad)?;
        Ok((
            token,
            AuthUser {
                id,
                email,
                name,
                role,
            },
        ))
    }

    /// Sign in with an email and password. Blocking (hashes).
    pub fn sign_in_with_password(
        &self,
        email: &str,
        password: &str,
    ) -> Result<(String, AuthUser), Refusal> {
        if !self.passwords {
            return Err(Refusal::Denied(
                "this server does not accept sign-in with a password".into(),
            ));
        }
        let email = email.trim().to_lowercase();
        // Nothing this long was ever accepted: no need to hash it, or to remember it.
        if email.len() > 254 || password.chars().count() > MAX_PASSWORD {
            return Err(Refusal::Denied("wrong email or password".into()));
        }
        // Counted in the database (`fleet`), so every server process sees the same count.
        if self.password_locked(&email) {
            return Err(Refusal::Throttled(
                "too many wrong passwords; try again in a few minutes".into(),
            ));
        }
        let row: Option<(String, String, Option<String>, bool, String)> = self
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT id, name, password_hash, disabled, role FROM users WHERE email = ?1",
                params![email],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .map_err(|e| Refusal::Bad(err(e)))?;
        // Hash even when there is no such account, so the time does not tell.
        static DUMMY: OnceLock<String> = OnceLock::new();
        let dummy =
            DUMMY.get_or_init(|| Self::hash_password("not a real password").unwrap_or_default());
        let stored = row.as_ref().and_then(|r| r.2.as_deref()).unwrap_or(dummy);
        let matches = Self::password_matches(stored, password);
        let wrong = || Refusal::Denied("wrong email or password".into());
        let Some((id, name, Some(_), disabled, role)) = row.filter(|_| matches) else {
            self.count_wrong_password(&email);
            return Err(wrong());
        };
        self.forget_wrong_passwords(&email);
        if disabled {
            return Err(Refusal::Denied(format!("the account {email} is disabled")));
        }
        if !self.password_allowed(&email) {
            return Err(Refusal::Denied(format!(
                "{email} is not allowed on this server any more"
            )));
        }
        self.db
            .lock()
            .unwrap()
            .execute(
                "UPDATE users SET last_login = ?2 WHERE id = ?1",
                params![id, now()],
            )
            .map_err(|e| Refusal::Bad(err(e)))?;
        let token = self.new_session(&id).map_err(Refusal::Bad)?;
        Ok((
            token,
            AuthUser {
                id,
                email,
                name,
                role: role_of(&role),
            },
        ))
    }

    /// A session for an account, as if the person had just signed in (tests).
    pub fn session_for(&self, profile: &Profile) -> Result<(String, AuthUser), String> {
        let user = self.account(profile)?;
        Ok((self.new_session(&user.id)?, user))
    }

    /// The person a session token belongs to, if it is valid.
    pub fn user_for_token(&self, token: &str) -> Option<AuthUser> {
        if token.is_empty() {
            return None;
        }
        let db = self.db.lock().unwrap();
        let user = db
            .query_row(
                "SELECT u.id, u.email, u.name, u.role FROM sessions s JOIN users u ON u.id = s.user_id
                 WHERE s.token_hash = ?1 AND s.expires_at > ?2 AND u.disabled = 0",
                params![hash(token), now()],
                |r| {
                    Ok(AuthUser {
                        id: r.get(0)?,
                        email: r.get(1)?,
                        name: r.get(2)?,
                        role: role_of(&r.get::<_, String>(3)?),
                    })
                },
            )
            .optional()
            .ok()
            .flatten();
        if let Some(u) = &user {
            // Every request is an interaction; write at most once a minute.
            let _ = db.execute(
                "UPDATE users SET last_seen = ?2 WHERE id = ?1 AND last_seen < ?2 - 60",
                params![u.id, now()],
            );
        }
        user
    }

    /// Note which version of the app, on which system, uses this session (the
    /// `X-Tinker-Version` and `X-Tinker-OS` headers). Writes only when either changed, or
    /// at most once a minute to say it is still in use.
    pub fn note_client(&self, token: &str, version: &str, os: &str) {
        let clip = |t: &str, n: usize| t.trim().chars().take(n).collect::<String>();
        let (version, os) = (clip(version, 40), clip(os, 120));
        if token.is_empty() || (version.is_empty() && os.is_empty()) {
            return;
        }
        let _ = self.db.lock().unwrap().execute(
            "UPDATE sessions SET app_version = ?2, os = ?3, seen_at = ?4
             WHERE token_hash = ?1 AND (app_version <> ?2 OR os <> ?3 OR seen_at < ?4 - 60)",
            params![hash(token), version, os, now()],
        );
    }

    /// The (version, system) of the apps signed in to this account, as `note_client`
    /// noted them, most recently used first. Sessions whose app did not say are left out.
    pub fn clients(&self, user_id: &str) -> Vec<(String, String)> {
        let db = self.db.lock().unwrap();
        let Ok(mut st) = db.prepare(
            "SELECT app_version, os FROM sessions
             WHERE user_id = ?1 AND expires_at > ?2 AND (app_version <> '' OR os <> '')
             GROUP BY app_version, os ORDER BY MAX(seen_at) DESC",
        ) else {
            return Vec::new();
        };
        st.query_map(params![user_id, now()], |r| Ok((r.get(0)?, r.get(1)?)))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    /// Everyone whose account is not disabled.
    pub fn active_users(&self) -> Vec<AuthUser> {
        let db = self.db.lock().unwrap();
        let Ok(mut st) = db.prepare("SELECT id, email, name, role FROM users WHERE disabled = 0")
        else {
            return Vec::new();
        };
        st.query_map([], |r| {
            Ok(AuthUser {
                id: r.get(0)?,
                email: r.get(1)?,
                name: r.get(2)?,
                role: role_of(&r.get::<_, String>(3)?),
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    /// The account with this id, unless it is disabled.
    pub fn active_user(&self, id: &str) -> Option<AuthUser> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT id, email, name, role FROM users WHERE id = ?1 AND disabled = 0",
                params![id],
                |r| {
                    Ok(AuthUser {
                        id: r.get(0)?,
                        email: r.get(1)?,
                        name: r.get(2)?,
                        role: role_of(&r.get::<_, String>(3)?),
                    })
                },
            )
            .ok()
    }

    // ------------------------------------------------------------ errors

    /// Keep an error report from the desktop app. `user` is who was signed in, if anyone.
    /// Every field is cut to a sane length: anyone can send these.
    pub fn record_error(&self, user: Option<&str>, r: &ErrorReport) -> Result<(), String> {
        let cut = |s: &str, n: usize| -> String { s.chars().take(n).collect() };
        // A panic may have poisoned the lock; the data is still good.
        let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
        db.execute(
            "INSERT INTO error_reports
               (received_at, user_id, kind, message, stack, context, app_version, os)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                now(),
                user,
                cut(&r.kind, 40),
                cut(&r.message, 4_000),
                cut(&r.stack, 16_000),
                cut(&r.context, 4_000),
                cut(&r.app_version, 40),
                cut(&r.os, 80),
            ],
        )
        .map_err(err)?;
        db.execute(
            "DELETE FROM error_reports WHERE id <= (SELECT MAX(id) FROM error_reports) - ?1",
            params![MAX_ERROR_REPORTS],
        )
        .map(|_| ())
        .map_err(err)
    }

    /// The error reports, newest first (oldest first with `oldest`): at most `limit`,
    /// only those after `after_id` and of one of `kinds` when given, with how many match.
    pub fn error_log(
        &self,
        after_id: Option<i64>,
        kinds: &[String],
        limit: u32,
        oldest: bool,
    ) -> Result<Value, String> {
        let mut clause = vec!["1=1".to_string()];
        let mut vals: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(id) = after_id {
            clause.push("e.id > ?".into());
            vals.push(id.into());
        }
        if !kinds.is_empty() {
            clause.push(format!("e.kind IN ({})", vec!["?"; kinds.len()].join(",")));
            vals.extend(kinds.iter().cloned().map(Into::into));
        }
        let clause = clause.join(" AND ");
        let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
        let total: i64 = db
            .query_row(
                &format!("SELECT COUNT(*) FROM error_reports e WHERE {clause}"),
                rusqlite::params_from_iter(vals.iter()),
                |r| r.get(0),
            )
            .map_err(err)?;
        let order = if oldest { "ASC" } else { "DESC" };
        let mut q = db
            .prepare(&format!(
                "SELECT e.id, e.received_at, e.kind, e.message, e.stack, e.context,
                        e.app_version, e.os, e.user_id, (SELECT email FROM users WHERE id = e.user_id)
                 FROM error_reports e WHERE {clause} ORDER BY e.id {order} LIMIT {limit}"
            ))
            .map_err(err)?;
        let errors: Vec<Value> = q
            .query_map(rusqlite::params_from_iter(vals.iter()), |r| {
                Ok(json!({
                    "id": r.get::<_, i64>(0)?,
                    "time": r.get::<_, i64>(1)?,
                    "kind": r.get::<_, String>(2)?,
                    "message": r.get::<_, String>(3)?,
                    "stack": r.get::<_, String>(4)?,
                    "context": r.get::<_, String>(5)?,
                    "app_version": r.get::<_, String>(6)?,
                    "os": r.get::<_, String>(7)?,
                    "user_id": r.get::<_, Option<String>>(8)?,
                    "user": r.get::<_, Option<String>>(9)?,
                }))
            })
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?;
        Ok(json!({ "total": total, "count": errors.len(), "errors": errors }))
    }

    // ------------------------------------------------------------ feedback

    /// Keep feedback from the app. `user` is who was signed in, if anyone.
    /// Anyone can send it, so the text is cut to a sane length.
    pub fn record_feedback(&self, user: Option<&str>, f: &Feedback) -> Result<(), String> {
        let cut = |s: &str, n: usize| -> String { s.chars().take(n).collect() };
        let message = f.message.trim();
        if !(0..=5).contains(&f.stars) {
            return Err("stars are 1 to 5".into());
        }
        if f.stars == 0 && message.is_empty() {
            return Err("pick some stars or write something".into());
        }
        let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
        db.execute(
            "INSERT INTO feedback (received_at, user_id, stars, message, app_version, os)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                now(),
                user,
                f.stars,
                cut(message, 8_000),
                cut(&f.app_version, 40),
                cut(&f.os, 80),
            ],
        )
        .map_err(err)?;
        db.execute(
            "DELETE FROM feedback WHERE id <= (SELECT MAX(id) FROM feedback) - ?1",
            params![MAX_FEEDBACK],
        )
        .map(|_| ())
        .map_err(err)
    }

    #[cfg(test)]
    pub fn feedback(&self) -> Vec<(i64, String, Option<String>)> {
        let db = self.db.lock().unwrap();
        let mut q = db
            .prepare("SELECT stars, message, user_id FROM feedback ORDER BY id")
            .unwrap();
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .flatten()
            .collect()
    }

    #[cfg(test)]
    pub fn error_reports(&self) -> Vec<(String, String)> {
        let db = self.db.lock().unwrap();
        let mut q = db
            .prepare("SELECT kind, message FROM error_reports ORDER BY id")
            .unwrap();
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .flatten()
            .collect()
    }

    // ------------------------------------------------------------ public themes

    /// Make the theme `id` (`custom-…`) of the account `email` private again, as its
    /// owner would (`set_custom_theme_public`): it stays in their themes, out of
    /// everyone else's /theme. `Ok(false)` when they have no such public theme.
    pub fn unpublish_theme(&self, email: &str, id: &str) -> Result<bool, String> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let found: Option<(String, String)> = tx
            .query_row(
                "SELECT m.owner, m.value FROM meta m JOIN users u ON u.id = m.owner
                 WHERE u.email = ?1 AND m.key = 'custom_themes'",
                params![email.trim().to_lowercase()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)?;
        let Some((owner, raw)) = found else {
            return Ok(false);
        };
        let mut themes: Vec<Value> = serde_json::from_str(&raw).unwrap_or_default();
        let Some(theme) = themes
            .iter_mut()
            .find(|t| t["id"] == id && t["public"] == true)
        else {
            return Ok(false);
        };
        if let Some(t) = theme.as_object_mut() {
            t.remove("public");
        }
        tx.execute(
            "UPDATE meta SET value = ?1 WHERE owner = ?2 AND key = 'custom_themes'",
            params![Value::from(themes).to_string(), owner],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(true)
    }

    // ------------------------------------------------------------ audit log

    /// Note an administrator's change (`tinker-cli`): who made it (`actor`, the
    /// account on the machine), what (`action`, e.g. `users.block`), to what
    /// (`target`), its outcome as JSON (`detail`, never a secret) and the copy of
    /// the database made just before it (`backup`, a file name, or empty).
    /// Kept for good: changes like these are few.
    pub fn record_audit(
        &self,
        actor: &str,
        action: &str,
        target: &str,
        detail: &str,
        backup: &str,
    ) -> Result<i64, String> {
        let db = self.db.lock().unwrap();
        db.execute(
            "INSERT INTO audit_log (at, actor, action, target, detail, backup)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![now(), actor, action, target, detail, backup],
        )
        .map_err(err)?;
        Ok(db.last_insert_rowid())
    }

    // ------------------------------------------------------------ ratings

    /// Rate an app 1 to 5 stars with an optional comment; rating again replaces
    /// the earlier rating.
    pub fn rate(
        &self,
        owner: &str,
        app: i64,
        user: &str,
        stars: i64,
        comment: &str,
    ) -> Result<(), String> {
        if !(1..=5).contains(&stars) {
            return Err("A rating is 1 to 5 stars.".into());
        }
        let comment: String = comment.trim().chars().take(MAX_COMMENT).collect();
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO ratings (owner_id, app_id, user_id, stars, comment, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (owner_id, app_id, user_id)
                 DO UPDATE SET stars = ?4, comment = ?5, updated_at = ?6",
                params![owner, app, user, stars, comment, now()],
            )
            .map(|_| ())
            .map_err(err)
    }

    /// Withdraw your rating. `false` when there was none.
    pub fn unrate(&self, owner: &str, app: i64, user: &str) -> bool {
        self.db
            .lock()
            .unwrap()
            .execute(
                "DELETE FROM ratings WHERE owner_id = ?1 AND app_id = ?2 AND user_id = ?3",
                params![owner, app, user],
            )
            .map(|n| n > 0)
            .unwrap_or(false)
    }

    /// `(owner, app) -> (average stars, number of ratings)` for every rated app, or those of
    /// one owner, whether or not ratings are on (the gallery keeps them for when they are).
    pub fn rating_summaries(&self, owner: Option<&str>) -> HashMap<(String, i64), (f64, i64)> {
        let db = self.db.lock().unwrap();
        let Ok(mut st) = db.prepare(
            "SELECT r.owner_id, r.app_id, AVG(r.stars), COUNT(*)
             FROM ratings r JOIN users u ON u.id = r.user_id
             WHERE u.disabled = 0 AND (?1 IS NULL OR r.owner_id = ?1) GROUP BY r.owner_id, r.app_id",
        ) else {
            return HashMap::new();
        };
        st.query_map(params![owner], |r| {
            Ok(((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?)))
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    /// The ratings of one app, newest first. `me` marks your own.
    pub fn ratings_of(&self, owner: &str, app: i64, me: &str) -> Vec<Rating> {
        let db = self.db.lock().unwrap();
        let Ok(mut st) = db.prepare(
            "SELECT r.user_id, u.name, r.stars, r.comment, r.updated_at
             FROM ratings r JOIN users u ON u.id = r.user_id
             WHERE r.owner_id = ?1 AND r.app_id = ?2 AND u.disabled = 0
             ORDER BY r.updated_at DESC",
        ) else {
            return Vec::new();
        };
        st.query_map(params![owner, app], |r| {
            let id: String = r.get(0)?;
            Ok(Rating {
                mine: id == me,
                // Empty for an old account without a name: never the address instead.
                user_name: r.get(1)?,
                stars: r.get(2)?,
                comment: r.get(3)?,
                updated: r.get(4)?,
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    pub fn end_session(&self, token: &str) {
        let _ = self.db.lock().unwrap().execute(
            "DELETE FROM sessions WHERE token_hash = ?1",
            params![hash(token)],
        );
    }

    // ------------------------------------------------------------ administration

    /// `(email, name, role, disabled, last sign-in as unix seconds)`, newest first.
    pub fn users(&self) -> Vec<(String, String, Role, bool, i64)> {
        let db = self.db.lock().unwrap();
        let Ok(mut st) = db.prepare(
            "SELECT email, name, role, disabled, last_login, created_at FROM users ORDER BY last_login DESC",
        ) else {
            return Vec::new();
        };
        st.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                role_of(&r.get::<_, String>(2)?),
                r.get(3)?,
                r.get(4)?,
            ))
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    /// Give a person a role. It applies from their next request on.
    pub fn set_role(&self, email: &str, role: Role) -> Result<(), String> {
        let email = email.trim().to_lowercase();
        let n = self
            .db
            .lock()
            .unwrap()
            .execute(
                "UPDATE users SET role = ?2 WHERE email = ?1",
                params![email, role.key()],
            )
            .map_err(err)?;
        if n == 0 {
            return Err(format!("no account for {email}"));
        }
        Ok(())
    }

    /// Disable (or re-enable) an account; disabling ends its sessions. Returns
    /// how many sessions ended.
    pub fn set_disabled(&self, email: &str, disabled: bool) -> Result<usize, String> {
        let db = self.db.lock().unwrap();
        let email = email.trim().to_lowercase();
        let n = db
            .execute(
                "UPDATE users SET disabled = ?2 WHERE email = ?1",
                params![email, disabled],
            )
            .map_err(err)?;
        if n == 0 {
            return Err(format!("no account for {email}"));
        }
        if !disabled {
            return Ok(0);
        }
        db.execute(
            "DELETE FROM sessions WHERE user_id IN (SELECT id FROM users WHERE email = ?1)",
            params![email],
        )
        .map_err(err)
    }

    /// End every session of an account, so each computer signs in again.
    /// Returns how many ended.
    pub fn end_sessions(&self, email: &str) -> Result<usize, String> {
        let db = self.db.lock().unwrap();
        let email = email.trim().to_lowercase();
        let found: bool = db
            .query_row(
                "SELECT COUNT(*) > 0 FROM users WHERE email = ?1",
                params![email],
                |r| r.get(0),
            )
            .map_err(err)?;
        if !found {
            return Err(format!("no account for {email}"));
        }
        db.execute(
            "DELETE FROM sessions WHERE user_id IN (SELECT id FROM users WHERE email = ?1)",
            params![email],
        )
        .map_err(err)
    }

    /// Make a password account (the administrator's command line). Unlike
    /// `register` it makes no session and does not check the allow list here;
    /// signing in still does (`sign_in_with_password`). `role` is
    /// `None` for the usual one: administrator for the first account, else the default.
    pub fn create_user(
        &self,
        email: &str,
        name: &str,
        password: &str,
        role: Option<Role>,
    ) -> Result<Role, String> {
        let email = Self::clean_email(email).map_err(|r| r.message().to_string())?;
        let n = password.chars().count();
        if n < MIN_PASSWORD {
            return Err(format!(
                "use a password of at least {MIN_PASSWORD} characters"
            ));
        }
        if n > MAX_PASSWORD {
            return Err(format!(
                "use a password of at most {MAX_PASSWORD} characters"
            ));
        }
        let name: String = name.trim().chars().take(100).collect();
        if name.is_empty() {
            return Err(NEEDS_NAME.into());
        }
        // Hashed outside the lock: it takes a moment.
        let hash = Self::hash_password(password).map_err(|r| r.message().to_string())?;
        let db = self.db.lock().unwrap();
        let taken: bool = db
            .query_row(
                "SELECT COUNT(*) > 0 FROM users WHERE email = ?1",
                params![email],
                |r| r.get(0),
            )
            .map_err(err)?;
        if taken {
            return Err(format!("{email} already has an account"));
        }
        let role = match role {
            Some(r) => r,
            None => self.new_role(&db)?,
        };
        let id = uuid::Uuid::new_v4().simple().to_string();
        db.execute(
            "INSERT INTO users (id, email, name, password_hash, role, created_at, last_login, model_login_id, clarifier_login_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, (SELECT id FROM model_logins WHERE is_default = 1), (SELECT id FROM clarifier_logins WHERE is_default = 1))",
            params![id, email, name, hash, role.key(), now()],
        )
        .map_err(err)?;
        Ok(role)
    }

    /// A password account for this address that never confirmed it, on a server that asks
    /// for that, is deleted when a provider vouches for the address for the first time.
    /// Whoever made it never showed the address was theirs: adopting it would give its
    /// real owner a library, sharing keys and published pages that someone else prepared
    /// and may still hold the keys to. They start with an account of their own instead.
    /// An administrator's account is kept: the server already trusts whoever has it.
    fn discard_unconfirmed(&self, email: &str, profile: &Profile) {
        if !self.verification_enabled() {
            return;
        }
        let squatted: bool = self
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) > 0 FROM users u
                 WHERE u.email = ?1 AND u.password_hash IS NOT NULL AND u.email_verified = 0
                   AND u.role <> ?4
                   AND NOT EXISTS (SELECT 1 FROM identities i WHERE i.provider = ?2 AND i.subject = ?3)",
                params![email, profile.provider, profile.subject, Role::Administrator.key()],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !squatted {
            return;
        }
        match self.delete_user(email) {
            Ok(_) => eprintln!(
                "{email}: the password account that never confirmed this address was deleted, as its owner signed in with {}",
                profile.provider
            ),
            Err(e) => crate::report_server_error("auth", &e, "discard unconfirmed"),
        }
    }

    /// Deletes an account and everything that is theirs: sign-ins, sessions, the
    /// ratings they gave and those of their apps, and their whole library (every
    /// row of a table with an `owner` column, which is how the libraries in this
    /// file are kept apart). Their error reports and feedback stay, no longer linked to them.
    /// All or nothing. Returns how many rows went, by table.
    pub fn delete_user(&self, email: &str) -> Result<Vec<(String, usize)>, String> {
        self.take_down_user_spaces(email);
        let mut db = self.db.lock().unwrap();
        let email = email.trim().to_lowercase();
        let id: Option<String> = db
            .query_row(
                "SELECT id FROM users WHERE email = ?1",
                params![email],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        let Some(id) = id.filter(|id| !id.is_empty()) else {
            return Err(format!("no account for {email}"));
        };
        let tx = db.transaction().map_err(err)?;
        let owned: Vec<String> = tx
            .prepare(
                "SELECT m.name FROM sqlite_master m
                 WHERE m.type = 'table'
                   AND EXISTS (SELECT 1 FROM pragma_table_info(m.name) WHERE name = 'owner')
                 ORDER BY m.name",
            )
            .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
            .map_err(err)?;
        let mut gone = Vec::new();
        let mut count = |table: &str, n: usize| {
            if n > 0 {
                gone.push((table.to_string(), n));
            }
        };
        for table in &owned {
            // Rows that hang off these (versions, windows, file bytes...) cascade.
            let n = tx
                .execute(
                    &format!("DELETE FROM \"{table}\" WHERE owner = ?1"),
                    params![id],
                )
                .map_err(err)?;
            count(table, n);
        }
        let n = tx
            .execute(
                "DELETE FROM ratings WHERE owner_id = ?1 OR user_id = ?1",
                params![id],
            )
            .map_err(err)?;
        count("ratings", n);
        let n = tx
            .execute(
                "DELETE FROM sent_apps WHERE from_id = ?1 OR to_id = ?1",
                params![id],
            )
            .map_err(err)?;
        count("sent_apps", n);
        let n = tx
            .execute("DELETE FROM sent_emails WHERE from_id = ?1", params![id])
            .map_err(err)?;
        count("sent_emails", n);
        // Data still on the old engine, if this server has some.
        shared::forget(&tx, &id, None)?;
        for table in [
            "published",
            "site_page_files",
            "site_files",
            "handles",
            "sessions",
            "identities",
        ] {
            let n = tx
                .execute(
                    &format!("DELETE FROM {table} WHERE user_id = ?1"),
                    params![id],
                )
                .map_err(err)?;
            count(table, n);
        }
        tx.execute(
            "UPDATE error_reports SET user_id = NULL WHERE user_id = ?1",
            params![id],
        )
        .map_err(err)?;
        tx.execute(
            "UPDATE feedback SET user_id = NULL WHERE user_id = ?1",
            params![id],
        )
        .map_err(err)?;
        tx.execute("DELETE FROM users WHERE id = ?1", params![id])
            .map_err(err)?;
        count("users", 1);
        tx.commit().map_err(err)?;
        Ok(gone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_allow_list_matches_emails_domains_and_github_names() {
        let a = Allow::parse("ann@x.com, @corp.com\ngithub:Bob");
        assert!(a.permits("Ann@x.com", None));
        assert!(a.permits("c@corp.com", None));
        assert!(!a.permits("c@evilcorp.com.au", None));
        assert!(a.permits("any@else.org", Some("bob")));
        assert!(!a.permits("any@else.org", Some("eve")));
        assert!(!Allow::parse("").permits("ann@x.com", None));
        assert!(Allow::parse("*").permits("anyone@anywhere", None));
    }

    #[test]
    fn unpublishing_a_theme_keeps_it_but_makes_it_private() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        let ann = auth
            .account(&Profile {
                provider: "google".into(),
                subject: "g1".into(),
                email: Some("ann@x.com".into()),
                email_verified: true,
                name: "Ann".into(),
                login: None,
            })
            .unwrap();
        let themes = json!([{ "id": "custom-dusk", "name": "Dusk", "public": true },
                            { "id": "custom-sea", "name": "Sea" }]);
        {
            let db = auth.db.lock().unwrap();
            db.execute_batch(
                "CREATE TABLE IF NOT EXISTS meta (owner TEXT NOT NULL DEFAULT '', key TEXT NOT NULL,
                 value TEXT NOT NULL, PRIMARY KEY (owner, key))",
            )
            .unwrap();
            db.execute(
                "INSERT INTO meta (owner, key, value) VALUES (?1, 'custom_themes', ?2)",
                params![ann.id, themes.to_string()],
            )
            .unwrap();
        }
        assert_eq!(auth.unpublish_theme("Ann@x.com", "custom-dusk"), Ok(true));
        // Not public (any more), not hers, or no such theme: nothing to do.
        assert_eq!(auth.unpublish_theme("ann@x.com", "custom-dusk"), Ok(false));
        assert_eq!(auth.unpublish_theme("ann@x.com", "custom-sea"), Ok(false));
        assert_eq!(auth.unpublish_theme("bob@x.com", "custom-dusk"), Ok(false));
        let raw: String = auth
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT value FROM meta WHERE key = 'custom_themes'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let kept: Vec<Value> = serde_json::from_str(&raw).unwrap();
        assert_eq!(kept.len(), 2);
        assert!(kept.iter().all(|t| t.get("public").is_none()));
    }

    #[test]
    fn accounts_are_per_person_not_per_provider() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        let p = |provider: &str, subject: &str| Profile {
            provider: provider.into(),
            subject: subject.into(),
            email: Some("Ann@X.com".into()),
            email_verified: true,
            name: "Ann".into(),
            login: None,
        };
        let a = auth.account(&p("google", "g1")).unwrap();
        let b = auth.account(&p("github", "h1")).unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(a.email, "ann@x.com");
        assert_eq!(auth.user_count(), 1);
        let unverified = Profile {
            email_verified: false,
            ..p("google", "g2")
        };
        assert!(auth.account(&unverified).is_err());
    }

    #[test]
    fn a_session_notes_the_app_version_and_system_it_says() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        let profile = Profile {
            provider: "google".into(),
            subject: "g1".into(),
            email: Some("ann@x.com".into()),
            email_verified: true,
            name: "Ann".into(),
            login: None,
        };
        let (token, _) = auth.session_for(&profile).unwrap();
        let noted = || -> (String, String, bool) {
            auth.db
                .lock()
                .unwrap()
                .query_row(
                    "SELECT app_version, os, seen_at > 0 FROM sessions WHERE token_hash = ?1",
                    params![hash(&token)],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap()
        };
        assert_eq!(noted(), (String::new(), String::new(), false));
        auth.note_client(&token, "", ""); // an app too old to say leaves it unknown
        assert_eq!(noted(), (String::new(), String::new(), false));
        auth.note_client(&token, "0.9.1", "windows x86_64");
        assert_eq!(noted(), ("0.9.1".into(), "windows x86_64".into(), true));
        auth.note_client(&token, " 0.9.2 ", &"x".repeat(500)); // trimmed, and cut short
        let (v, os, _) = noted();
        assert_eq!((v.as_str(), os.len()), ("0.9.2", 120));
        auth.note_client("tk_nope", "1.0", "linux"); // no such session: nothing
        assert_eq!(noted().0, "0.9.2");
    }

    #[test]
    fn sessions_end_and_disabled_accounts_lose_theirs() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        let profile = Profile {
            provider: "google".into(),
            subject: "g1".into(),
            email: Some("ann@x.com".into()),
            email_verified: true,
            name: "Ann".into(),
            login: None,
        };
        let (token, user) = auth.session_for(&profile).unwrap();
        assert_eq!(auth.user_for_token(&token), Some(user));
        assert!(auth.user_for_token("tk_nope").is_none());
        auth.end_session(&token);
        assert!(auth.user_for_token(&token).is_none());

        let (token, _) = auth.session_for(&profile).unwrap();
        assert_eq!(auth.set_disabled("ann@x.com", true).unwrap(), 1);
        assert!(auth.user_for_token(&token).is_none());
        assert!(auth.account(&profile).is_err());
        auth.set_disabled("ann@x.com", false).unwrap();
        assert!(auth.account(&profile).is_ok());
    }

    #[test]
    fn an_administrator_can_set_a_password_and_it_ends_the_sessions() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        let (token, _) = auth.register("Ann@X.com", "first-password", "Ann").unwrap();
        assert!(auth.user_for_token(&token).is_some());

        assert!(auth.set_password("ann@x.com", "short").is_err());
        assert!(auth
            .set_password("nobody@x.com", "another-password")
            .unwrap_err()
            .starts_with("no account"));

        // The email may be written any way; the old password stops working, the new one works.
        assert_eq!(
            auth.set_password(" ANN@x.com ", "second-password").unwrap(),
            1
        );
        assert!(
            auth.user_for_token(&token).is_none(),
            "signed out everywhere"
        );
        assert!(auth
            .sign_in_with_password("ann@x.com", "first-password")
            .is_err());
        assert!(auth
            .sign_in_with_password("ann@x.com", "second-password")
            .is_ok());

        // A Google or GitHub account has no password to change.
        let google = Profile {
            provider: "google".into(),
            subject: "g1".into(),
            email: Some("gus@x.com".into()),
            email_verified: true,
            name: "Gus".into(),
            login: None,
        };
        auth.account(&google).unwrap();
        assert!(auth
            .set_password("gus@x.com", "some-password-1")
            .unwrap_err()
            .contains("no password"));
    }

    #[test]
    fn an_administrator_can_add_an_account_and_sign_it_out() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        // The first account administers unless told otherwise.
        assert_eq!(
            auth.create_user("Ann@X.com", "Ann", "first-password", None)
                .unwrap(),
            Role::Administrator
        );
        assert_eq!(
            auth.create_user("bob@x.com", "Bob", "first-password", Some(Role::Guest))
                .unwrap(),
            Role::Guest
        );
        assert!(auth
            .create_user("ann@x.com", "Ann", "first-password", None)
            .unwrap_err()
            .contains("already"));
        assert!(auth.create_user("cy@x.com", "Cy", "short", None).is_err());
        // An account needs a name: the address does not stand in for it.
        assert_eq!(
            auth.create_user("cy@x.com", " ", "first-password", None)
                .unwrap_err(),
            NEEDS_NAME
        );
        assert!(auth
            .create_user("not-an-email", "No", "first-password", None)
            .is_err());

        let (token, user) = auth
            .sign_in_with_password("ann@x.com", "first-password")
            .unwrap();
        assert_eq!(user.name, "Ann");
        assert!(auth.user_for_token(&token).is_some());
        assert_eq!(auth.end_sessions("ANN@x.com").unwrap(), 1);
        assert!(auth.user_for_token(&token).is_none());
        assert!(auth
            .end_sessions("nobody@x.com")
            .unwrap_err()
            .starts_with("no account"));
    }
}

#[cfg(test)]
mod model_login_tests {
    use super::*;

    fn login(name: &str) -> ModelLogin {
        ModelLogin {
            name: name.into(),
            provider: "anthropic".into(),
            api_key: "k".into(),
            base_url: String::new(),
            model: "m".into(),
            context_window: 0,
            is_default: false,
        }
    }

    fn jev(name: &str) -> Clarifier {
        Clarifier {
            name: name.into(),
            api_key: format!("key-of-{name}"),
            ..Clarifier::default()
        }
    }

    #[test]
    fn a_clarifier_login_is_sealed_switched_and_given_only_when_on() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        let ann = auth
            .register("ann@x.co", "longenoughpw", "ann")
            .unwrap()
            .1
            .id;
        assert!(auth.clarifiers().unwrap().is_empty());
        assert!(auth.clarifier_login_for(&ann).unwrap().is_none());
        let no_key = Clarifier {
            name: "a".into(),
            ..Clarifier::default()
        };
        assert!(auth.save_clarifier(&no_key).is_err(), "not without a key");
        auth.save_clarifier(&jev("a")).unwrap();
        let raw: String = auth
            .db
            .lock()
            .unwrap()
            .query_row("SELECT api_key FROM clarifier_logins", [], |r| r.get(0))
            .unwrap();
        assert!(raw.starts_with("enc1:") && !raw.contains("key-of-a"));
        let given = auth.clarifier_call_for(&ann).unwrap().unwrap();
        assert_eq!(given.api_key, "key-of-a");
        assert_eq!(given.endpoint, CLARIFIER_ENDPOINT);
        assert_eq!(given.model, CLARIFIER_MODEL);

        // Off keeps the key for later; nobody on it is given it.
        let off = ClarifierChange {
            enabled: Some(false),
            ..Default::default()
        };
        let kept = auth.update_clarifier("a", &off).unwrap();
        assert_eq!(kept.api_key, "key-of-a");
        assert!(auth.clarifier_login_for(&ann).unwrap().is_none());
        auth.update_clarifier(
            "a",
            &ClarifierChange {
                enabled: Some(true),
                model: Some("jev-1.13.0".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            auth.clarifier_login_for(&ann).unwrap().unwrap().model,
            "jev-1.13.0"
        );

        assert!(auth
            .update_clarifier(
                "a",
                &ClarifierChange {
                    endpoint: Some("ftp://x".into()),
                    ..Default::default()
                },
            )
            .is_err());
        assert!(auth
            .update_clarifier("nope", &ClarifierChange::default())
            .unwrap_err()
            .starts_with("no "));
    }

    #[test]
    fn people_have_their_own_clarifier_login() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        let ann = auth
            .register("ann@x.co", "longenoughpw", "ann")
            .unwrap()
            .1
            .id;
        auth.save_clarifier(&jev("first")).unwrap();
        auth.save_clarifier(&jev("second")).unwrap();
        let key_of = |id: &str| auth.clarifier_call_for(id).unwrap().map(|l| l.api_key);

        // Whoever was here gets the first; the default is what new people get.
        assert_eq!(key_of(&ann).unwrap(), "key-of-first");
        auth.set_default_clarifier("second").unwrap();
        let bob = auth
            .register("bob@x.co", "longenoughpw", "bob")
            .unwrap()
            .1
            .id;
        assert_eq!(key_of(&ann).unwrap(), "key-of-first");
        assert_eq!(key_of(&bob).unwrap(), "key-of-second");

        auth.assign_clarifier("ann@x.co", "second").unwrap();
        auth.assign_clarifier("bob@x.co", "first").unwrap();
        assert_eq!(key_of(&ann).unwrap(), "key-of-second");
        assert_eq!(key_of(&bob).unwrap(), "key-of-first");
        assert!(auth.assign_clarifier("ann@x.co", "nope").is_err());
        assert!(auth.assign_clarifier("nobody@x.co", "first").is_err());

        // Someone on a login that is off gets none, not another one.
        let off = ClarifierChange {
            enabled: Some(false),
            ..Default::default()
        };
        auth.update_clarifier("first", &off).unwrap();
        assert!(key_of(&bob).is_none());
        assert_eq!(key_of(&ann).unwrap(), "key-of-second");

        // A new name keeps its key and people.
        let renamed = ClarifierChange {
            name: Some("work".into()),
            enabled: Some(true),
            ..Default::default()
        };
        auth.update_clarifier("first", &renamed).unwrap();
        assert_eq!(key_of(&bob).unwrap(), "key-of-first");
        assert_eq!(
            auth.clarifier_assignments().unwrap(),
            [
                ("ann@x.co".to_string(), "second".to_string()),
                ("bob@x.co".to_string(), "work".to_string())
            ]
        );
        let clash = ClarifierChange {
            name: Some("second".into()),
            ..Default::default()
        };
        assert!(auth.update_clarifier("work", &clash).is_err());

        // Its people move to the default; the default goes only as the last.
        assert!(
            auth.remove_clarifier("second").is_err(),
            "it is the default"
        );
        assert_eq!(auth.remove_clarifier("work").unwrap(), 1);
        assert_eq!(key_of(&bob).unwrap(), "key-of-second");
        assert_eq!(auth.remove_clarifier("second").unwrap(), 2);
        assert!(key_of(&ann).is_none());
        assert!(auth.clarifiers().unwrap().is_empty());
        assert!(auth.remove_clarifier("second").is_err());
    }

    #[test]
    fn the_one_clarifier_of_earlier_versions_becomes_the_default_login() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        let ann = auth
            .register("ann@x.co", "longenoughpw", "ann")
            .unwrap()
            .1
            .id;
        let old = |key: &str| {
            serde_json::to_string(&Clarifier {
                api_key: key.into(),
                model: "jev-1.13.0".into(),
                enabled: true,
                ..Clarifier::default()
            })
            .unwrap()
        };
        let keep = |value: String| {
            auth.db
                .lock()
                .unwrap()
                .execute(
                    "INSERT OR REPLACE INTO server_settings (key, value, set_at) VALUES ('clarifier', ?1, 0)",
                    params![value],
                )
                .unwrap();
        };

        // A key that cannot be opened here stays where it is.
        let elsewhere = Sealer::random()
            .seal(OLD_CLARIFIER_SEAL, "ts-secret")
            .unwrap();
        keep(old(&elsewhere));
        auth.move_old_clarifier().unwrap();
        assert!(auth.clarifiers().unwrap().is_empty());

        keep(old(&auth
            .sealer
            .seal(OLD_CLARIFIER_SEAL, "ts-secret")
            .unwrap()));
        auth.move_old_clarifier().unwrap();
        let moved = auth.clarifiers().unwrap();
        assert_eq!(moved.len(), 1);
        assert_eq!(moved[0].name, "jev");
        assert!(moved[0].is_default && moved[0].enabled);
        let given = auth.clarifier_call_for(&ann).unwrap().unwrap();
        assert_eq!(given.api_key, "ts-secret");
        assert_eq!(given.model, "jev-1.13.0");
        // Done once: nothing is left to move.
        auth.move_old_clarifier().unwrap();
        assert_eq!(auth.clarifiers().unwrap().len(), 1);
    }

    #[test]
    fn api_keys_are_sealed_in_the_database() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        auth.save_model_login(&login("one")).unwrap();
        let raw: String = auth
            .db
            .lock()
            .unwrap()
            .query_row("SELECT api_key FROM model_logins", [], |r| r.get(0))
            .unwrap();
        assert!(raw.starts_with("enc1:") && !raw.contains("sk-"));
        assert_eq!(auth.model_logins().unwrap()[0].api_key, "k");
        // An old plain key is sealed on the next open, and the name is part of the seal.
        auth.db
            .lock()
            .unwrap()
            .execute("UPDATE model_logins SET api_key = 'plain'", [])
            .unwrap();
        auth.seal_stored_keys().unwrap();
        assert_eq!(auth.model_logins().unwrap()[0].api_key, "plain");
        assert!(auth
            .sealer
            .open("other", &auth.sealer.seal("one", "x").unwrap())
            .is_err());
    }

    #[test]
    fn new_users_get_the_default_and_removal_moves_people() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        auth.save_model_login(&login("first")).unwrap();
        auth.save_model_login(&login("second")).unwrap();
        let (_, user) = auth.register("a@b.co", "longenoughpw", "A").unwrap();
        assert_eq!(
            auth.model_login_for(&user.id).unwrap().unwrap().name,
            "first"
        );
        auth.assign_model_login("a@b.co", "second").unwrap();
        assert_eq!(
            auth.model_login_for(&user.id).unwrap().unwrap().name,
            "second"
        );
        assert!(
            auth.remove_model_login("first").is_err(),
            "the default stays"
        );
        assert_eq!(auth.remove_model_login("second").unwrap(), 1);
        assert_eq!(
            auth.model_login_for(&user.id).unwrap().unwrap().name,
            "first"
        );
        auth.set_default_model_login("first").unwrap();
    }

    #[test]
    fn the_first_account_administers_and_the_rest_get_the_default_role() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"))
            .with_default_role(Role::PowerUser);
        let (_, first) = auth.register("a@b.co", "longenoughpw", "A").unwrap();
        let (token, second) = auth.register("c@d.co", "longenoughpw", "C").unwrap();
        assert_eq!(first.role, Role::Administrator);
        assert_eq!(second.role, Role::PowerUser);
        auth.set_role("C@D.co", Role::Guest).unwrap();
        assert_eq!(auth.user_for_token(&token).unwrap().role, Role::Guest);
        assert_eq!(
            auth.sign_in_with_password("c@d.co", "longenoughpw")
                .unwrap()
                .1
                .role,
            Role::Guest
        );
        assert!(auth.set_role("nobody@x.co", Role::User).is_err());
        assert_eq!(Role::from_key("Power_User"), Some(Role::PowerUser));
    }

    #[test]
    fn a_default_role_set_here_wins_over_the_environment_but_not_for_the_first_account() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"))
            .with_default_role(Role::PowerUser);
        auth.set_default_role(Role::Guest).unwrap();
        assert_eq!(auth.default_role(), Role::Guest);
        let (_, first) = auth.register("a@b.co", "longenoughpw", "A").unwrap();
        assert_eq!(
            first.role,
            Role::Administrator,
            "the first account always administers"
        );
        let (_, second) = auth.register("c@d.co", "longenoughpw", "C").unwrap();
        assert_eq!(second.role, Role::Guest);
        assert_eq!(
            auth.create_user("e@f.co", "E", "longenoughpw", None)
                .unwrap(),
            Role::Guest
        );
        assert!(auth.clear_default_role().unwrap());
        assert_eq!(
            auth.default_role(),
            Role::PowerUser,
            "the environment's again"
        );
        assert!(!auth.clear_default_role().unwrap());
        let (_, third) = auth.register("g@h.co", "longenoughpw", "G").unwrap();
        assert_eq!(third.role, Role::PowerUser);
    }

    #[test]
    fn a_user_stays_a_user_however_old() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        auth.register("a@b.co", "longenoughpw", "A").unwrap();
        let (token, user) = auth.register("c@d.co", "longenoughpw", "C").unwrap();
        auth.db
            .lock()
            .unwrap()
            .execute(
                "UPDATE users SET created_at = ?2 WHERE id = ?1",
                params![user.id, now() - 365 * 24 * 60 * 60],
            )
            .unwrap();
        assert_eq!(auth.user_for_token(&token).unwrap().role, Role::User);
        assert_eq!(
            auth.sign_in_with_password("c@d.co", "longenoughpw")
                .unwrap()
                .1
                .role,
            Role::User
        );
        assert_eq!(auth.active_user(&user.id).unwrap().role, Role::User);
        assert_eq!(Role::from_key("verified_user"), Some(Role::VerifiedUser));
    }

    #[test]
    fn accounts_from_before_roles_stay_administrators() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE users (id TEXT PRIMARY KEY, email TEXT NOT NULL UNIQUE, name TEXT NOT NULL,
                 disabled INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, last_login INTEGER NOT NULL);
             INSERT INTO users (id, email, name, created_at, last_login) VALUES ('u1', 'old@x.co', 'Old', 0, 0);",
        )
        .unwrap();
        let auth = Auth::with_connection(
            conn,
            vec![],
            "https://x",
            Allow::parse("*"),
            Sealer::random(),
        )
        .unwrap();
        assert_eq!(auth.users()[0].2, Role::Administrator);
        let (_, new) = auth.register("new@x.co", "longenoughpw", "New").unwrap();
        assert_eq!(new.role, Role::User);
    }

    #[test]
    fn a_model_login_keeps_its_context_window_until_changed() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        let mut l = login("a");
        l.context_window = 256_000;
        auth.save_model_login(&l).unwrap();
        let window = |auth: &Auth| auth.model_logins().unwrap()[0].context_window;
        assert_eq!(window(&auth), 256_000);
        let rename = ModelLoginChange {
            name: Some("b".into()),
            ..Default::default()
        };
        auth.update_model_login("a", &rename).unwrap();
        assert_eq!(window(&auth), 256_000);
        let auto = ModelLoginChange {
            context_window: Some(0),
            ..Default::default()
        };
        auth.update_model_login("b", &auto).unwrap();
        assert_eq!(window(&auth), 0);
    }

    #[test]
    fn a_model_login_changes_in_part_and_keeps_its_key_and_people() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        auth.save_model_login(&login("a")).unwrap();
        auth.save_model_login(&login("b")).unwrap();
        auth.register("ann@x.co", "longenoughpw", "Ann").unwrap();
        auth.assign_model_login("ann@x.co", "b").unwrap();

        let change = ModelLoginChange {
            name: Some("work".into()),
            model: Some("other".into()),
            ..Default::default()
        };
        assert_eq!(auth.update_model_login("b", &change).unwrap(), "work");
        let work = auth
            .model_logins()
            .unwrap()
            .into_iter()
            .find(|l| l.name == "work")
            .unwrap();
        // The key is sealed to the new name and still opens; the rest stays.
        assert_eq!((work.api_key.as_str(), work.model.as_str()), ("k", "other"));
        assert_eq!(work.provider, "anthropic");
        assert_eq!(
            auth.model_login_assignments().unwrap(),
            vec![("ann@x.co".to_string(), "work".to_string())]
        );

        let clash = ModelLoginChange {
            name: Some("a".into()),
            ..Default::default()
        };
        assert!(auth
            .update_model_login("work", &clash)
            .unwrap_err()
            .contains("already"));
        assert!(auth
            .update_model_login("nope", &ModelLoginChange::default())
            .unwrap_err()
            .starts_with("no model login"));
    }

    #[test]
    fn a_release_announced_in_the_database_wins_and_needs_no_restart() {
        use tenkts_store::api::Release;
        let from_env = Release {
            latest: "0.4.0".into(),
            url: "https://x/dl".into(),
            ..Default::default()
        };
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"))
            .with_release(Some(from_env.clone()));
        assert_eq!(auth.release(Platform::Desktop), Some(from_env.clone()));
        assert_eq!(
            auth.release(Platform::Ios),
            None,
            "the environment's is the desktop's"
        );

        let new = Release {
            latest: "v0.5.0".into(),
            minimum: "0.4.0".into(),
            url: "https://x/dl".into(),
            notes: " Faster. ".into(),
        };
        auth.announce_release(Platform::Desktop, &new).unwrap();
        let now = auth.release(Platform::Desktop).unwrap();
        assert_eq!(
            (now.latest.as_str(), now.notes.as_str()),
            ("0.5.0", "Faster.")
        );
        assert!(now.nudge("0.4.1").is_some_and(|n| !n.required));

        let bad = |f: fn(&mut Release)| {
            let mut r = new.clone();
            f(&mut r);
            auth.announce_release(Platform::Desktop, &r).unwrap_err()
        };
        assert!(bad(|r| r.latest = "soon".into()).contains("version"));
        assert!(bad(|r| r.minimum = "0.6.0".into()).contains("newer"));
        assert!(bad(|r| r.url = "http://x".into()).contains("https"));

        assert!(auth.withdraw_release(Platform::Desktop).unwrap());
        assert_eq!(
            auth.release(Platform::Desktop),
            Some(from_env),
            "the environment's again"
        );
        assert!(!auth.withdraw_release(Platform::Desktop).unwrap());
    }

    #[test]
    fn each_app_has_its_own_release() {
        use tenkts_store::api::Release;
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        let ios = Release {
            latest: "2.1.0".into(),
            minimum: "2.0.0".into(),
            url: "https://apps.apple.com/app/id1".into(),
            ..Default::default()
        };
        let desktop = Release {
            latest: "0.9.0".into(),
            url: "https://x/dl".into(),
            ..Default::default()
        };
        auth.announce_release(Platform::Ios, &ios).unwrap();
        auth.announce_release(Platform::Desktop, &desktop).unwrap();
        let all = auth.releases();
        assert_eq!(
            (all.desktop, all.ios, all.android),
            (Some(desktop.clone()), Some(ios), None)
        );
        assert!(auth.withdraw_release(Platform::Ios).unwrap());
        assert_eq!(auth.release(Platform::Ios), None);
        assert_eq!(auth.release(Platform::Desktop), Some(desktop), "untouched");
    }

    #[test]
    fn the_one_release_of_older_databases_becomes_the_desktops() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE app_release (
                 id INTEGER PRIMARY KEY CHECK (id = 1), latest TEXT NOT NULL,
                 minimum TEXT NOT NULL DEFAULT '', url TEXT NOT NULL DEFAULT '',
                 notes TEXT NOT NULL DEFAULT '', set_at INTEGER NOT NULL);
             INSERT INTO app_release VALUES (1, '0.8.0', '0.7.0', 'https://x/dl', 'Hi', 5);",
        )
        .unwrap();
        let auth = Auth::with_connection(
            conn,
            vec![],
            "https://x",
            Allow::parse("*"),
            Sealer::random(),
        )
        .unwrap();
        let (r, at) = auth.announced_release(Platform::Desktop).unwrap().unwrap();
        assert_eq!(
            (r.latest.as_str(), r.minimum.as_str(), r.notes.as_str(), at),
            ("0.8.0", "0.7.0", "Hi", 5)
        );
        assert_eq!(auth.release(Platform::Android), None);
    }

    #[test]
    fn an_upload_limit_set_in_the_database_wins_and_needs_no_restart() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*")).with_max_upload(1024);
        assert_eq!(auth.max_upload(), 1024);
        auth.set_max_upload(5 * 1048576).unwrap();
        assert_eq!(auth.max_upload(), 5 * 1048576);
        assert!(auth.set_max_upload(0).is_err());
        assert!(auth
            .set_max_upload(tenkts_store::files::MAX_BYTES + 1)
            .is_err());
        assert!(auth.clear_max_upload().unwrap());
        assert_eq!(auth.max_upload(), 1024, "the environment's again");
        assert!(!auth.clear_max_upload().unwrap());
    }

    #[test]
    fn capabilities_are_on_until_turned_off_and_need_no_restart() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        assert!(auth.ratings_enabled() && auth.chat_enabled() && auth.badge_enabled());
        auth.set_capability("badge", false).unwrap();
        assert!(!auth.badge_enabled() && auth.chat_enabled());
        auth.set_capability("badge", true).unwrap();
        assert!(auth.badge_enabled());
        auth.set_capability("chat", false).unwrap();
        assert!(auth.ratings_enabled() && !auth.chat_enabled());
        auth.set_capability("chat", true).unwrap();
        assert!(auth.chat_enabled());
    }

    #[test]
    fn the_environment_turns_ratings_off_once_and_the_database_wins_after() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*")).with_ratings(false);
        assert!(!auth.ratings_enabled(), "the environment's off is kept");
        auth.set_capability("ratings", true).unwrap();
        let auth = auth.with_ratings(false);
        assert!(
            auth.ratings_enabled(),
            "turned on since: the next start keeps it"
        );
    }
}
