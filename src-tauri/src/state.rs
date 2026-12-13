use crate::{
    agent::Conversation,
    approval::{Approvals, Choices, PartReviews, ToolReviews},
    config::{Config, ProviderId, StorageMode},
    llm, secrets,
    vault::Vault,
    widgets::Widgets,
};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use tauri::async_runtime::JoinHandle;
use tenkts_store::{
    api::{AuthUser, ModelLogin, Role, SignInStart},
    ApiStore, SqliteStore, Store,
};

/// Chosen by the host page; one per task it shows (centered or parked in the rail).
pub type TaskId = u64;

/// One conversation with its own running turn. Several tasks can work at the
/// same time; the host page shows one and keeps the others as thumbnails.
pub struct Task {
    pub id: TaskId,
    pub conversation: tokio::sync::Mutex<Conversation>,
    pub turn: Mutex<Option<JoinHandle<()>>>,
    /// Conversation id for providers that route by session (OpenCode Go).
    /// Renewed by `/clear`.
    pub session: Mutex<String>,
}

impl Task {
    fn new(id: TaskId) -> Self {
        Self {
            id,
            conversation: Default::default(),
            turn: Mutex::new(None),
            session: Mutex::new(new_session_id()),
        }
    }

    pub fn is_busy(&self) -> bool {
        self.turn
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|h| !h.inner().is_finished())
    }
}

pub struct AppState {
    token: String,
    token_issued: AtomicBool,
    pub config: Mutex<Config>,
    tasks: Mutex<HashMap<TaskId, Arc<Task>>>,
    pub widgets: Widgets,
    pub approvals: Approvals,
    pub choices: Choices,
    pub tool_reviews: ToolReviews,
    pub part_reviews: PartReviews,
    pub cache: Arc<dyn Store>,
    /// The same library as `cache` when it is on a server: people sign in to it.
    pub api: Option<Arc<ApiStore>>,
    /// Who is signed in to the server (always `None` with the local library).
    pub account: Mutex<Option<AuthUser>>,
    /// Who has a web account on the public server while the library stays on this
    /// computer (`web_auth_password`): their name gives the corner's picture its letters.
    pub web_account: Mutex<Option<AuthUser>>,
    /// The model login the server gave the person who is signed in. Only ever in
    /// memory: it is fetched at sign-in and at startup, and never saved.
    pub model_login: Mutex<Option<ModelLogin>>,
    /// The server sends no model login because the person has not confirmed their
    /// address yet: say that, not "set up a model".
    pub unconfirmed: AtomicBool,
    /// The prompt clarifier the server gave, fetched and dropped with the
    /// model login (memory only); `None` uses the coach's own rules.
    pub clarifier: Mutex<Option<Arc<tinker_core::clarify::Clarifier>>>,
    /// The prompt clarifier set up on this computer with `/classification-login`.
    /// Ask `clarifier_in_use`, not this or the server's.
    pub own_clarifier: Mutex<Option<Arc<tinker_core::clarify::Clarifier>>>,
    /// A sign-in that was started and not yet finished in the browser.
    pub signin: Mutex<Option<SignInStart>>,
    pub vault: Vault,
    /// Connector settings read from the library, kept for a short while.
    pub connector_settings: crate::connectors::Stored,
    pub http: reqwest::Client,
}

impl AppState {
    pub fn new() -> anyhow::Result<Self> {
        crate::connectors::sqlite::init();
        let (cache, api) = open_store()?;
        // The server's library is only readable once someone has signed in.
        let account = match &api {
            Some(api) => {
                let user = api.me()?;
                if user.is_none() && secrets::api_token().is_some() {
                    // The saved session ended (or was revoked).
                    secrets::delete_api_token();
                    api.set_token("");
                }
                user
            }
            None => None,
        };
        let mut web_account = None;
        let (model_login, clarifier, unconfirmed) = match (&api, &account) {
            (Some(api), Some(_)) => (
                fetch_model_login(api),
                crate::clarifier::fetch(api),
                api.awaits_confirmation(),
            ),
            // The library is here but there is an account on the public server.
            (None, _) if secrets::web_token().is_some() => {
                match ApiStore::open(
                    crate::commands::public::GALLERY_URL,
                    secrets::web_token().as_deref(),
                ) {
                    Ok(web) => (
                        {
                            web_account = web.me().ok().flatten();
                            fetch_model_login(&web)
                        },
                        crate::clarifier::fetch(&web),
                        web.awaits_confirmation(),
                    ),
                    Err(e) => {
                        eprintln!("tenkts: could not reach the server for a model login: {e}");
                        (None, None, false)
                    }
                }
            }
            _ => (None, None, false),
        };
        let vault = Vault::default();
        if api.is_none() || account.is_some() {
            vault.init(cache.as_ref());
        }
        let config = Config::load();
        let own_clarifier = crate::clarifier::own(&config);
        Ok(Self {
            token: uuid::Uuid::new_v4().simple().to_string(),
            token_issued: AtomicBool::new(false),
            config: Mutex::new(config),
            tasks: Default::default(),
            widgets: Widgets::default(),
            approvals: Approvals::default(),
            choices: Choices::default(),
            tool_reviews: ToolReviews::default(),
            part_reviews: PartReviews::default(),
            cache,
            api,
            account: Mutex::new(account),
            web_account: Mutex::new(web_account),
            model_login: Mutex::new(model_login),
            unconfirmed: AtomicBool::new(unconfirmed),
            clarifier: Mutex::new(clarifier),
            own_clarifier: Mutex::new(own_clarifier),
            signin: Mutex::new(None),
            vault,
            connector_settings: Default::default(),
            http: reqwest::Client::builder()
                .user_agent(concat!("TenKts/", env!("CARGO_PKG_VERSION")))
                .connect_timeout(std::time::Duration::from_secs(20))
                .build()?,
        })
    }

    /// An isolated state for tests: in-memory library, throwaway key.
    #[cfg(test)]
    pub fn for_test() -> Self {
        crate::connectors::sqlite::init();
        Self {
            token: "test".into(),
            token_issued: AtomicBool::new(false),
            config: Mutex::new(Config::default()),
            tasks: Default::default(),
            widgets: Widgets::default(),
            approvals: Approvals::default(),
            choices: Choices::default(),
            tool_reviews: ToolReviews::default(),
            part_reviews: PartReviews::default(),
            cache: Arc::new(SqliteStore::in_memory()),
            api: None,
            account: Mutex::new(None),
            web_account: Mutex::new(None),
            model_login: Mutex::new(None),
            unconfirmed: AtomicBool::new(false),
            clarifier: Mutex::new(None),
            own_clarifier: Mutex::new(None),
            signin: Mutex::new(None),
            vault: Vault::with_random_key(),
            connector_settings: Default::default(),
            http: reqwest::Client::new(),
        }
    }

    /// The host page fetches this once at startup. Generated widgets load later
    /// and so can never obtain it, even though Tauri injects its IPC object into
    /// iframes too. (Reloading the page therefore needs an app restart.)
    pub fn issue_token(&self) -> Option<String> {
        (!self.token_issued.swap(true, Ordering::SeqCst)).then(|| self.token.clone())
    }

    /// Token only: for the few commands that must work while the app is locked.
    pub fn check_token(&self, token: &str) -> Result<(), String> {
        if token == self.token {
            Ok(())
        } else {
            Err("unauthorized".into())
        }
    }

    /// With the library on a server: someone has signed in and the server
    /// has not ended the session. The local library needs no sign-in.
    pub fn is_signed_in(&self) -> bool {
        self.api.as_ref().map_or(true, |a| a.is_signed_in())
    }

    /// Token, signed in, and the app must be unlocked (see `vault.rs`: with a
    /// startup password set, nothing else works until it is entered).
    pub fn check(&self, token: &str) -> Result<(), String> {
        self.check_token(token)?;
        if !self.is_signed_in() {
            return Err("signed_out".into());
        }
        self.check_unlocked()
    }

    /// Signed in and unlocked, without the token: for desktop widgets, which
    /// prove who they are with a key of their own (`desktop_widgets.rs`).
    pub fn check_session(&self) -> Result<(), String> {
        if !self.is_signed_in() {
            return Err("signed_out".into());
        }
        self.check_unlocked()
    }

    /// Token and unlocked, signed in or not: for what anyone may look at, like the public gallery.
    pub fn check_anyone(&self, token: &str) -> Result<(), String> {
        self.check_token(token)?;
        self.check_unlocked()
    }

    fn check_unlocked(&self) -> Result<(), String> {
        if self.vault.is_locked(&self.cache) {
            return Err("locked".into());
        }
        Ok(())
    }

    /// The task with this id, created on first use.
    pub fn task(&self, id: TaskId) -> Arc<Task> {
        self.tasks
            .lock()
            .unwrap()
            .entry(id)
            .or_insert_with(|| Arc::new(Task::new(id)))
            .clone()
    }

    pub fn remove_task(&self, id: TaskId) -> Option<Arc<Task>> {
        self.tasks.lock().unwrap().remove(&id)
    }

    pub fn is_busy(&self) -> bool {
        self.tasks.lock().unwrap().values().any(|t| t.is_busy())
    }

    /// Ask a question is offered: the library's server has it on. A library on
    /// this computer has no server to say otherwise.
    pub fn chat_on(&self) -> bool {
        self.api.as_ref().map_or(true, |a| a.chat_enabled())
    }

    /// What the person may do: their role on the library's server. The local
    /// library is the person's own, with no roles: they may do everything.
    pub fn role(&self) -> Role {
        if self.api.is_none() {
            return Role::Administrator;
        }
        self.account
            .lock()
            .unwrap()
            .as_ref()
            .map_or(Role::Guest, |a| a.role)
    }

    /// `role`, but `None` while nobody is signed in to the library's server:
    /// then the commands answer that the person must sign in.
    pub fn signed_in_role(&self) -> Option<Role> {
        let signed_out = self.api.is_some() && self.account.lock().unwrap().is_none();
        (!signed_out).then(|| self.role())
    }

    /// `Err` unless the person may add apps of their own to the library (not
    /// copies of public ones).
    pub fn may_create_apps(&self) -> Result<(), String> {
        if self.role().creates_apps() {
            Ok(())
        } else {
            Err(NO_NEW_APPS.into())
        }
    }

    /// Largest file, in bytes, the person may add to their files themselves: the
    /// server's limit (its administrator sets it) for a library on a server; a
    /// local library has only the limit every file has.
    pub fn upload_limit(&self) -> u64 {
        match &self.api {
            Some(api) => api.max_upload(),
            None => crate::files::MAX_BYTES,
        }
    }

    /// `Err` unless the person may change what the whole Model menu holds (the
    /// classification login, the system prompts): an administrator.
    pub fn may_change_model(&self) -> Result<(), String> {
        if self.role().changes_model() {
            Ok(())
        } else {
            Err("Only an administrator can change the model.".into())
        }
    }

    /// `Err` unless the person may use a provider of their own.
    pub fn may_pick_provider(&self) -> Result<(), String> {
        if self.role().picks_provider() {
            Ok(())
        } else {
            Err("Your account has no access to the model.".into())
        }
    }

    /// Build a client for the active provider. With `require_model` false the
    /// model may be empty (used for listing models). `task` supplies the
    /// session id for providers that route by session.
    pub fn client(&self, require_model: bool, task: Option<&Task>) -> Result<llm::Client, String> {
        let role = self.role();
        if !role.uses_model() {
            return Err("Your account has no access to the model.".into());
        }
        // Whoever may not change the model uses the server's login as it is.
        let own = role.changes_model();
        let cfg = self.config.lock().unwrap();
        // The server's model login wins over anything set up on this computer,
        // unless the person picked their own with /model-login.
        if let Some(login) = self.server_login(&cfg).as_ref() {
            let provider = ProviderId::from_key(&login.provider).ok_or_else(|| {
                format!("The model login {} names an unknown provider.", login.name)
            })?;
            let api_key = Some(login.api_key.clone()).filter(|k| !k.is_empty());
            if provider.needs_key() && api_key.is_none() {
                return Err(format!("The model login {} has no API key.", login.name));
            }
            // The server's model, as it is; whoever may change the model picks one only when it names none.
            let server_model = Some(login.model.clone()).filter(|m| !m.is_empty());
            let model = server_model
                .or_else(|| cfg.model(provider).filter(|_| own))
                .unwrap_or_default();
            if require_model && model.is_empty() {
                return Err(if own {
                    "No model selected. Type /model to pick one."
                } else {
                    NO_SERVER_MODEL
                }
                .into());
            }
            let base_url = Some(login.base_url.clone())
                .filter(|u| !u.is_empty())
                .unwrap_or_else(|| cfg.base_url(provider));
            // The server's window goes with the server's model; a model picked here has its own.
            let context_window = match login.context_window {
                n if n > 0 && !login.model.is_empty() => n as usize,
                _ => cfg.context_window(provider, &model),
            };
            return Ok(llm::Client {
                http: self.http.clone(),
                provider,
                base_url,
                api_key,
                context_window,
                model,
                effort: cfg.effort.clone(),
                session: (provider == ProviderId::OpenCodeGo).then(|| {
                    task.map(|t| t.session.lock().unwrap().clone())
                        .unwrap_or_else(new_session_id)
                }),
            });
        }
        if self.awaits_confirmation(&cfg) {
            return Err(UNCONFIRMED.into());
        }
        if !role.picks_provider() {
            return Err(NO_SERVER_MODEL.into());
        }
        let provider = cfg
            .provider()
            .ok_or("No provider configured. Type /model-login to choose one.")?;
        let api_key = secrets::get(provider);
        if provider.needs_key() && api_key.is_none() {
            return Err(format!(
                "Not logged in to {}. Type /model-login.",
                cfg.label(provider)
            ));
        }
        let model = cfg.model(provider).unwrap_or_default();
        if require_model && model.is_empty() {
            return Err("No model selected. Type /model to pick one.".into());
        }
        Ok(llm::Client {
            http: self.http.clone(),
            provider,
            base_url: cfg.base_url(provider),
            api_key,
            context_window: cfg.context_window(provider, &model),
            model,
            effort: cfg.effort.clone(),
            session: (provider == ProviderId::OpenCodeGo).then(|| {
                task.map(|t| t.session.lock().unwrap().clone())
                    .unwrap_or_else(new_session_id)
            }),
        })
    }

    pub fn provider(&self) -> Option<ProviderId> {
        let cfg = self.config.lock().unwrap();
        if let Some(login) = self.server_login(&cfg) {
            return ProviderId::from_key(&login.provider);
        }
        cfg.provider()
    }

    /// The server's model login when it is the one in use: there is one, and the
    /// person has not picked their own provider with /model-login. `cfg` is the
    /// locked config.
    /// A provider of their own that needs a key it has not got (picked for another
    /// node, say) does not win: the node's default model is used instead of asking
    /// for a login.
    pub fn server_login(&self, cfg: &Config) -> Option<ModelLogin> {
        let login = self.model_login.lock().unwrap().clone()?;
        let own_usable = cfg
            .provider()
            .is_some_and(|p| !p.needs_key() || secrets::get(p).is_some());
        if cfg.own_login_wins(self.role()) && own_usable {
            return None;
        }
        Some(login)
    }

    /// The prompt clarifier to ask: the one set up on this computer, for whoever
    /// may change the model, else the server's.
    pub fn clarifier_in_use(&self) -> Option<Arc<tinker_core::clarify::Clarifier>> {
        let own = self.own_clarifier.lock().unwrap().clone();
        let server = self.clarifier.lock().unwrap().clone();
        crate::clarifier::in_use(self.role().changes_model(), own, server)
    }

    /// The server would give a model once the person confirms their address, and
    /// there is no provider of their own set up here to use meanwhile.
    pub fn awaits_confirmation(&self, cfg: &Config) -> bool {
        self.unconfirmed.load(Ordering::SeqCst)
            && self.model_login.lock().unwrap().is_none()
            && !(self.role().changes_model() && cfg.provider().is_some())
    }

    /// The server's model login is in use and names its model, so there is none to pick here.
    pub fn model_from_server(&self, cfg: &Config) -> bool {
        self.server_login(cfg).is_some_and(|l| !l.model.is_empty())
    }
}

/// Said to someone whose role does not let them add apps.
pub const NO_NEW_APPS: &str =
    "Your account cannot create new apps. Open one from /discover to use or change it.";

/// Said when the server keeps the model until the person confirms their address.
const UNCONFIRMED: &str =
    "Confirm your email address first: open the link we mailed you when you created your account.";

/// Said to someone who may not choose a model when the server gives them none.
const NO_SERVER_MODEL: &str = "The server sets no model for your account. Ask an administrator.";

/// Ask the server for the signed-in person's model login. `None` when there is
/// none or the server could not be asked (said on stderr).
pub fn fetch_model_login(api: &ApiStore) -> Option<ModelLogin> {
    api.model_login().unwrap_or_else(|e| {
        eprintln!("tenkts: could not get the model login: {e}");
        None
    })
}

pub fn new_session_id() -> String {
    format!("tenkts-{}", uuid::Uuid::new_v4().simple())
}

/// The library, plus its API client when the library lives on a server.
type OpenedStore = (Arc<dyn Store>, Option<Arc<ApiStore>>);

/// Open the library chosen by `--host-local` / `--host-api`, else `[storage]`
/// in the config (web, on the public server, by default). The local library
/// needs no network at all and no sign-in; the server's library needs both.
/// The API mode has no fallback to the local file, so apps never end up split
/// between two stores.
fn open_store() -> anyhow::Result<OpenedStore> {
    let cfg = Config::load().storage_or_default();
    let mode = crate::forced_storage_mode().unwrap_or(cfg.mode);
    match mode {
        StorageMode::Local => {
            // Fall back to an in-memory library if the file can't be opened.
            let store = SqliteStore::open(local_library_path())
                .or_else(|_| SqliteStore::open(":memory:".into()))?;
            Ok((Arc::new(store), None))
        }
        StorageMode::Api => {
            let url = cfg
                .api_url
                .filter(|u| !u.trim().is_empty())
                .unwrap_or_else(|| crate::commands::public::GALLERY_URL.into());
            // No session yet is fine: the app asks the person to sign in.
            let api = Arc::new(ApiStore::open(
                &url,
                crate::secrets::api_token().as_deref(),
            )?);
            Ok((api.clone(), Some(api)))
        }
    }
}

/// The server error reports go to: the library's own. A local library sends
/// none, so nothing about the person leaves the computer unasked; whether a
/// server's gets them is `Config::error_reports` (`report::set_enabled`).
pub fn error_report_url() -> Option<String> {
    let cfg = Config::load().storage_or_default();
    match crate::forced_storage_mode().unwrap_or(cfg.mode) {
        StorageMode::Api => Some(report_url()),
        StorageMode::Local => None,
    }
}

/// The server feedback and the update check go to: the library's own, else the public one.
pub fn report_url() -> String {
    let cfg = Config::load().storage_or_default();
    match crate::forced_storage_mode().unwrap_or(cfg.mode) {
        StorageMode::Api => cfg
            .api_url
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| crate::commands::public::GALLERY_URL.into()),
        StorageMode::Local => crate::commands::public::GALLERY_URL.into(),
    }
}

/// Where the local library and other user data (saved layouts) live.
pub fn data_dir() -> std::path::PathBuf {
    crate::config::home_override()
        .or_else(|| dirs::data_dir().map(crate::config::app_dir_in))
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

/// The SQLite file of the local library.
pub fn local_library_path() -> std::path::PathBuf {
    data_dir().join("library.sqlite")
}
