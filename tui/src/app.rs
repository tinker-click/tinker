//! What the TUI shows and what each key does. Reading and changing go through
//! `tinker-cli` (see `cli.rs`); this keeps the rows it returned.

use crate::cli::{program, program_or_sudo, Cli};
use ratatui::{
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    widgets::TableState,
};
use serde_json::Value;
use std::collections::HashMap;

pub const TABS: [&str; 13] = [
    "Overview",
    "Users",
    "Handles",
    "Errors",
    "Model logins",
    "Class. Models",
    "Feedback",
    "Audit",
    "Backups",
    "Settings",
    "Billing",
    "Prompts",
    "Invites",
];
pub const OVERVIEW: usize = 0;
pub const USERS: usize = 1;
pub const HANDLES: usize = 2;
pub const ERRORS: usize = 3;
pub const MODELS: usize = 4;
pub const JEV: usize = 5;
pub const FEEDBACK: usize = 6;
pub const AUDIT: usize = 7;
pub const BACKUPS: usize = 8;
pub const SETTINGS: usize = 9;
/// Past the digits: `B` opens it.
pub const BILLING: usize = 10;
/// The latest model calls through the server; `P` opens it.
pub const PROMPTS: usize = 11;
/// Batches of invite codes; `I` opens it.
pub const INVITES: usize = 12;

/// What the Billing tab shows; `v` moves on to the next.
pub const CREDIT_VIEW: usize = 0;
pub const USAGE_VIEW: usize = 1;
pub const PRICES_VIEW: usize = 2;
pub const BILLING_VIEWS: [&str; 3] = ["credit", "usage", "prices"];

/// A `Connection`'s provider when it is a Jev login, not a model login.
pub const JEV_PROVIDER: &str = "jev";

pub const ROLES: [&str; 5] = [
    "administrator",
    "power-user",
    "verified-user",
    "user",
    "guest",
];
pub const KINDS: [&str; 7] = ["all", "panic", "ui", "widget", "llm", "startup", "server"];
pub const SINCE: [&str; 4] = ["all", "24h", "7d", "30d"];
pub const STARS: [&str; 4] = ["all", "1,2", "3", "4,5"];

/// How many rows a list asks for.
const LIMIT: &str = "500";

const SERVICE: &str = "tenkts-server";

/// The rows of one tab, as tinker-cli gave them.
#[derive(Default)]
pub struct List {
    pub rows: Vec<Value>,
    pub total: i64,
    pub state: TableState,
}

impl List {
    pub fn selected(&self) -> Option<&Value> {
        self.state.selected().and_then(|i| self.rows.get(i))
    }

    fn set(&mut self, rows: Vec<Value>, total: Option<i64>) {
        self.total = total.unwrap_or(rows.len() as i64);
        self.rows = rows;
        let at = self.state.selected().unwrap_or(0);
        self.state.select(if self.rows.is_empty() {
            None
        } else {
            Some(at.min(self.rows.len() - 1))
        });
    }

    fn step(&mut self, by: i64) {
        if self.rows.is_empty() {
            return;
        }
        let at = self.state.selected().unwrap_or(0) as i64 + by;
        self.state
            .select(Some(at.clamp(0, self.rows.len() as i64 - 1) as usize));
    }
}

/// A change for tinker-cli to make; `done` is said when it worked.
#[derive(Debug)]
pub struct Cmd {
    pub args: Vec<String>,
    pub stdin: Option<String>,
    pub done: String,
}

fn cmd(args: &[&str], done: impl Into<String>) -> Cmd {
    Cmd {
        args: args.iter().map(|s| s.to_string()).collect(),
        stdin: None,
        done: done.into(),
    }
}

pub struct Field {
    pub label: &'static str,
    pub value: String,
    pub secret: bool,
    /// Shown as typed although secret (Ctrl-R, or a generated password).
    pub shown: bool,
    /// Left and right pick one of these; no typing.
    pub choices: Vec<String>,
    pub hint: String,
}

impl Field {
    fn text(label: &'static str, hint: impl Into<String>) -> Field {
        Field {
            label,
            value: String::new(),
            secret: false,
            shown: false,
            choices: Vec::new(),
            hint: hint.into(),
        }
    }

    fn secret(label: &'static str, hint: impl Into<String>) -> Field {
        Field {
            secret: true,
            ..Field::text(label, hint)
        }
    }

    fn choice(label: &'static str, choices: &[&str], value: &str) -> Field {
        Field {
            value: value.into(),
            choices: choices.iter().map(|s| s.to_string()).collect(),
            ..Field::text(label, "left/right to change")
        }
    }

    fn with(mut self, value: &str) -> Field {
        self.value = value.into();
        self
    }
}

pub enum Submit {
    AddUser,
    SetPassword(String),
    /// Connect to a provider, then choose a model (as the app's /model-login).
    Connect(Connection),
    /// Only the API key of this login.
    SetKey(String),
    /// Only the API key of this Jev login.
    SetJevKey(String),
    Prune,
    /// Announce a new release of an app: `desktop`, `ios` or `android`.
    Release(String),
    /// The largest file people may add themselves.
    UploadLimit,
    /// Add to this person's credit, or take from it.
    Credit(String),
    /// Add to the credit of every account.
    CreditAll,
    /// What people pay for a model, per million tokens.
    Price,
    /// The period the Billing tab's usage covers; changes nothing on the server.
    BillingPeriod,
    /// Selling through Paddle, all at once (`billing setup`): the settings, then the
    /// first `packs` lines of packs and the rest of plans.
    PaddleSetup {
        packs: usize,
    },
    /// The SMTP server the email goes through.
    Mail,
    /// Send a test message through it.
    MailTest,
    /// Sign-in with this provider (google, github or apple).
    Signin(String),
    /// A new batch of invite codes, written to a file made here.
    Invites,
    /// How many tokens the chosen model reads, then what it was chosen for.
    Window(Then, String),
    /// How many clarifier calls a person may make: `per-minute` or `per-day`.
    ClarifierLimit(String),
}

/// The SMTP security choices, as `tinker-cli mail set --security` takes them.
const SECURITY: [&str; 3] = ["starttls", "ssl", "none"];

pub enum PickFor {
    /// A page of this handle to unpublish: the names, beside the options.
    Page(String, Vec<String>),
    Role(String),
    /// The role new accounts get.
    DefaultRole,
    Model(String),
    /// The Jev login of this person.
    Jev(String),
    Default,
    /// The provider of a new model login: the keys, beside the options.
    Provider(Vec<String>),
    /// The app to announce a release of (or, `stop`, to stop announcing one of):
    /// the platforms, beside the options.
    Release {
        stop: bool,
        platforms: Vec<String>,
    },
}

/// The apps that have releases, as `tinker-cli release --platform` names them.
const PLATFORMS: [(&str, &str); 3] = [
    ("desktop", "desktop app"),
    ("ios", "iOS app"),
    ("android", "Android app"),
];

/// A model login being set up: all but its model, which is chosen from what
/// the provider lists once connected.
#[derive(Clone, Debug)]
pub struct Connection {
    pub name: String,
    pub provider: String,
    pub base_url: String,
    /// As typed; when changing a login, empty keeps the key it has.
    pub api_key: String,
    /// The login being changed, as it was; `None` for a new one.
    pub was: Option<Value>,
}

/// What a model chosen from the list is for.
#[derive(Clone)]
pub enum Then {
    Save(Connection),
    SetModel(String),
    SetJevModel(String),
}

pub enum Modal {
    Help,
    Message {
        title: String,
        text: String,
    },
    Confirm {
        text: String,
        cmd: Cmd,
    },
    /// For what cannot be undone but with a backup: type `expect` to go on.
    TypeToConfirm {
        text: String,
        expect: String,
        input: String,
        cmd: Cmd,
    },
    Form {
        title: String,
        fields: Vec<Field>,
        focus: usize,
        submit: Submit,
        error: Option<String>,
    },
    Pick {
        title: String,
        options: Vec<String>,
        at: usize,
        what: PickFor,
    },
    /// Text to read, copy (OSC 52), print plainly or save to a file.
    Detail {
        title: String,
        text: String,
        scroll: u16,
        file: String,
    },
    Search {
        input: String,
    },
    /// The models a provider offers, to choose one; `filter` narrows them, or
    /// is the model's id when it is not listed.
    Models {
        title: String,
        /// Why the provider's own list is missing, when it is.
        note: Option<String>,
        models: Vec<(String, String)>,
        filter: String,
        at: usize,
        then: Then,
    },
}

/// A context window as typed: tokens (`200000`, `200k`, `1m`); empty or
/// `auto` for the app's usual figure for the model (0).
pub fn parse_window(typed: &str) -> Result<u64, String> {
    let v = typed.trim().to_lowercase().replace(['_', ',', ' '], "");
    if v.is_empty() || v == "auto" || v == "0" {
        return Ok(0);
    }
    let (digits, times) = if let Some(d) = v.strip_suffix('k') {
        (d, 1_000.0)
    } else if let Some(d) = v.strip_suffix('m') {
        (d, 1_000_000.0)
    } else {
        (v.as_str(), 1.0)
    };
    match digits.parse::<f64>().map(|n| n * times) {
        Ok(n) if (8_192.0..=10_000_000.0).contains(&n) => Ok(n.round() as u64),
        _ => Err("tokens from 8192 to 10000000 (or 200k, 1m), or empty for the usual".into()),
    }
}

/// The context window a new model login's form starts with.
pub const NEW_LOGIN_WINDOW: u64 = 1_000_000;

/// A context window for `--context-window`.
fn window_arg(window: u64) -> String {
    match window {
        0 => "auto".into(),
        n => n.to_string(),
    }
}

/// A context window for people: `200k tokens`, or the usual one.
pub fn window_label(window: u64) -> String {
    match window {
        0 => "usual context window".into(),
        n if n % 1_000_000 == 0 => format!("{}m tokens", n / 1_000_000),
        n if n % 1_000 == 0 => format!("{}k tokens", n / 1_000),
        n => format!("{n} tokens"),
    }
}

/// The models that match `filter` (in the id or the name, any case).
pub fn shown_models<'a>(models: &'a [(String, String)], filter: &str) -> Vec<&'a (String, String)> {
    let f = filter.trim().to_lowercase();
    models
        .iter()
        .filter(|(id, name)| {
            f.is_empty() || id.to_lowercase().contains(&f) || name.to_lowercase().contains(&f)
        })
        .collect()
}

/// Someone who made a request in this many seconds is using the system now.
pub const ACTIVE_SECS: i64 = 15 * 60;

/// How many of the newest accounts the Overview lists.
pub const NEWEST_USERS: usize = 3;

/// A user row as `name <email>`, or the address alone when there is no other name.
fn who(u: &Value) -> String {
    let name = s(u, "name");
    let email = s(u, "email");
    if name.is_empty() || name == email {
        email
    } else {
        format!("{name} <{email}>")
    }
}

#[derive(Default)]
pub struct Overview {
    pub lines: Vec<(String, String)>,
    pub top: Vec<Value>,
    /// `(who, role, seconds idle)` for everyone active in the last `ACTIVE_SECS`, most recent first.
    pub active: Vec<(String, String, i64)>,
    /// `(who, role, created)` for the `NEWEST_USERS` newest accounts, newest first.
    pub newest: Vec<(String, String, String)>,
    pub problems: Vec<String>,
    /// `release show`: each app's announced release (`desktop`, `ios`, `android`), or null.
    pub release: Value,
    /// `upload-limit show`: the limit set here, in bytes, or null.
    pub upload_limit: Value,
}

pub struct App {
    pub cli: Cli,
    pub tab: usize,
    pub modal: Option<Modal>,
    /// The last thing said, and whether it went wrong.
    pub status: Option<(String, bool)>,
    pub quit: bool,
    /// Text the main loop prints outside the TUI so it can be selected.
    pub plain: Option<String>,
    /// Text the main loop sends to the terminal's clipboard.
    pub copy: Option<String>,
    pub lists: [List; TABS.len()],
    /// The public themes, under the handles on their tab (`themes list`).
    pub themes: List,
    /// Whether the keys of the Handles tab act on the themes, not the handles (`t`).
    pub themes_focus: bool,
    pub overview: Overview,
    pub searches: [String; TABS.len()],
    pub blocked_only: bool,
    pub kind: usize,
    pub since: usize,
    pub stars: usize,
    /// The people (emails) on each model login.
    pub people: HashMap<String, Vec<String>>,
    /// The prices (`billing prices`) by model id and login: the login's own, or
    /// the model's on every login without one (login ""). For the Model tab.
    pub model_prices: HashMap<(String, String), Value>,
    /// The providers tinker-cli knows (`model-logins providers`).
    pub providers: Vec<Value>,
    /// The people (emails) on each Jev login.
    pub jev_people: HashMap<String, Vec<String>>,
    /// TypeSafe, as an entry of `providers`, so a Jev login connects the same way.
    jev_provider: Value,
    pub billing_view: usize,
    /// The usage shown: one person's (empty: everyone's), from and to (as tinker-cli reads them).
    pub billing_user: String,
    pub billing_since: String,
    pub billing_until: String,
    /// What the usage shown adds up to, as tinker-cli gave it.
    pub billing_total: String,
    loaded: [bool; TABS.len()],
}

impl App {
    pub fn new(cli: Cli) -> App {
        App {
            cli,
            tab: OVERVIEW,
            modal: None,
            status: None,
            quit: false,
            plain: None,
            copy: None,
            lists: Default::default(),
            themes: List::default(),
            themes_focus: false,
            overview: Overview::default(),
            searches: Default::default(),
            blocked_only: false,
            kind: 0,
            since: 0,
            stars: 0,
            people: HashMap::new(),
            model_prices: HashMap::new(),
            providers: Vec::new(),
            jev_people: HashMap::new(),
            jev_provider: serde_json::json!({
                "key": JEV_PROVIDER,
                "name": "TypeSafe's Jev",
                "base_url": "https://api.typesafe.ai",
                "needs_key": true,
                "models": [{ "id": "jev-latest", "name": "jev-latest" }],
            }),
            billing_view: CREDIT_VIEW,
            billing_user: String::new(),
            billing_since: "30d".into(),
            billing_until: String::new(),
            billing_total: String::new(),
            loaded: [false; TABS.len()],
        }
    }

    pub fn actor() -> String {
        ["SUDO_USER", "USER", "USERNAME"]
            .iter()
            .find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()))
            .unwrap_or_else(|| "unknown".into())
    }

    fn say(&mut self, text: impl Into<String>) {
        self.status = Some((text.into(), false));
    }

    fn fail(&mut self, text: impl Into<String>) {
        self.status = Some((text.into(), true));
    }

    fn run(&self, args: &[&str]) -> Result<Value, String> {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        self.cli.run(&args, None)
    }

    pub fn show(&mut self, tab: usize) {
        self.tab = tab;
        if !self.loaded[tab] {
            self.reload();
        }
    }

    // ------------------------------------------------------------ loading

    pub fn reload(&mut self) {
        self.loaded[self.tab] = true;
        let got = match self.tab {
            OVERVIEW => {
                self.load_overview();
                Ok(())
            }
            USERS => self.load_users(),
            HANDLES => self.load_handles(),
            ERRORS => self.load_errors(),
            MODELS => self.load_models(),
            JEV => self.load_jev(),
            FEEDBACK => self.load_feedback(),
            AUDIT => self.load_audit(),
            SETTINGS => self.load_settings(),
            BILLING => self.load_billing(),
            PROMPTS => self.load_prompts(),
            INVITES => self.load_invites(),
            _ => self.load_backups(),
        };
        if let Err(e) = got {
            self.lists[self.tab].set(Vec::new(), Some(0));
            self.fail(e);
        }
    }

    fn rows(v: &Value, key: &str) -> Vec<Value> {
        v[key].as_array().cloned().unwrap_or_default()
    }

    fn load_users(&mut self) -> Result<(), String> {
        let mut args = vec!["users", "list"];
        if self.blocked_only {
            args.push("--blocked");
        }
        let search = self.searches[USERS].clone();
        if !search.is_empty() {
            args.extend(["--search", &search]);
        }
        let v = self.run(&args)?;
        let mut users = Self::rows(&v, "users");
        // By name, ignoring case; accounts without a name go last, by email.
        users.sort_by_cached_key(|u| {
            let name = u["name"].as_str().unwrap_or("").trim().to_lowercase();
            let email = u["email"].as_str().unwrap_or("").to_lowercase();
            (name.is_empty(), name, email)
        });
        self.lists[USERS].set(users, v["total"].as_i64());
        Ok(())
    }

    fn load_handles(&mut self) -> Result<(), String> {
        let mut args = vec!["handles", "list"];
        let search = self.searches[HANDLES].clone();
        if !search.is_empty() {
            args.extend(["--search", &search]);
        }
        let v = self.run(&args)?;
        self.lists[HANDLES].set(Self::rows(&v, "handles"), v["total"].as_i64());
        args[0] = "themes";
        // The handles stay shown when the themes cannot be read (an older tinker-cli).
        match self.run(&args) {
            Ok(v) => self
                .themes
                .set(Self::rows(&v, "themes"), v["total"].as_i64()),
            Err(e) => {
                self.themes.set(Vec::new(), Some(0));
                self.fail(format!("cannot list the public themes: {e}"));
            }
        }
        Ok(())
    }

    /// The list the moving keys act on: on the Handles tab, the themes when `t` chose them.
    fn moving(&mut self) -> &mut List {
        if self.tab == HANDLES && self.themes_focus {
            &mut self.themes
        } else {
            &mut self.lists[self.tab]
        }
    }

    fn load_errors(&mut self) -> Result<(), String> {
        let search = self.searches[ERRORS].clone();
        let mut args = vec!["errors", "list", "--limit", LIMIT];
        if self.kind > 0 {
            args.extend(["--kind", KINDS[self.kind]]);
        }
        if self.since > 0 {
            args.extend(["--since", SINCE[self.since]]);
        }
        if !search.is_empty() {
            args.extend(["--search", &search]);
        }
        let v = self.run(&args)?;
        self.lists[ERRORS].set(Self::rows(&v, "errors"), v["total"].as_i64());
        Ok(())
    }

    fn load_providers(&mut self) {
        if self.providers.is_empty() {
            if let Ok(v) = self.run(&["model-logins", "providers"]) {
                self.providers = Self::rows(&v, "providers");
            }
        }
    }

    fn provider(&self, key: &str) -> Option<&Value> {
        if key == JEV_PROVIDER {
            return Some(&self.jev_provider);
        }
        // `custom:<name>` is one of the custom kind.
        let key = if key.starts_with("custom") {
            "custom"
        } else {
            key
        };
        self.providers.iter().find(|p| p["key"] == key)
    }

    pub fn provider_name(&self, key: &str) -> String {
        self.provider(key)
            .map(|p| s(p, "name"))
            .unwrap_or_else(|| key.to_string())
    }

    /// The provider's usual address ("" when it has none).
    pub fn provider_url(&self, key: &str) -> String {
        self.provider(key)
            .map(|p| s(p, "base_url"))
            .unwrap_or_default()
    }

    fn needs_key(&self, key: &str) -> bool {
        self.provider(key).is_some_and(|p| p["needs_key"] == true)
    }

    /// What to offer when the provider does not list its models.
    fn fallback_models(&self, key: &str) -> Vec<(String, String)> {
        self.provider(key)
            .map(|p| model_list(&p["models"]))
            .unwrap_or_default()
    }

    fn load_models(&mut self) -> Result<(), String> {
        self.load_providers();
        let v = self.run(&["model-logins", "list"])?;
        self.people.clear();
        if let Ok(u) = self.run(&["model-logins", "users"]) {
            for row in Self::rows(&u, "users") {
                let name = row["model_login"].as_str().unwrap_or("").to_string();
                self.people.entry(name).or_default().push(s(&row, "email"));
            }
        }
        self.model_prices = match self.run(&["billing", "prices"]) {
            Ok(p) => Self::rows(&p, "prices")
                .into_iter()
                .map(|row| ((s(&row, "model"), s(&row, "login")), row))
                .collect(),
            Err(_) => HashMap::new(),
        };
        self.lists[MODELS].set(Self::rows(&v, "model_logins"), None);
        Ok(())
    }

    fn load_jev(&mut self) -> Result<(), String> {
        let v = self.run(&["clarifier-logins", "list"])?;
        self.jev_people.clear();
        if let Ok(u) = self.run(&["clarifier-logins", "users"]) {
            for row in Self::rows(&u, "users") {
                let name = row["clarifier_login"].as_str().unwrap_or("").to_string();
                self.jev_people
                    .entry(name)
                    .or_default()
                    .push(s(&row, "email"));
            }
        }
        self.lists[JEV].set(Self::rows(&v, "clarifier_logins"), None);
        Ok(())
    }

    fn load_feedback(&mut self) -> Result<(), String> {
        let search = self.searches[FEEDBACK].clone();
        let mut args = vec!["feedback", "list", "--full", "--limit", LIMIT];
        if self.stars > 0 {
            args.extend(["--stars", STARS[self.stars]]);
        }
        if !search.is_empty() {
            args.extend(["--search", &search]);
        }
        let v = self.run(&args)?;
        self.lists[FEEDBACK].set(Self::rows(&v, "feedback"), v["total"].as_i64());
        Ok(())
    }

    fn load_audit(&mut self) -> Result<(), String> {
        let search = self.searches[AUDIT].clone();
        let mut args = vec!["audit", "list", "--limit", LIMIT];
        if !search.is_empty() {
            args.extend(["--search", &search]);
        }
        let v = self.run(&args)?;
        self.lists[AUDIT].set(Self::rows(&v, "entries"), v["total"].as_i64());
        Ok(())
    }

    fn load_prompts(&mut self) -> Result<(), String> {
        let v = self.run(&["billing", "recent"])?;
        let search = self.searches[PROMPTS].to_lowercase();
        let rows = Self::rows(&v, "calls")
            .into_iter()
            .filter(|r| {
                search.is_empty()
                    || ["email", "model", "prompt"]
                        .iter()
                        .any(|k| s(r, k).to_lowercase().contains(&search))
            })
            .collect();
        self.lists[PROMPTS].set(rows, None);
        Ok(())
    }

    fn load_invites(&mut self) -> Result<(), String> {
        let v = self.run(&["invites", "list"])?;
        let search = self.searches[INVITES].to_lowercase();
        let rows = Self::rows(&v, "batches")
            .into_iter()
            .filter(|r| {
                search.is_empty()
                    || ["id", "name", "created_by"]
                        .iter()
                        .any(|k| s(r, k).to_lowercase().contains(&search))
            })
            .collect();
        self.lists[INVITES].set(rows, None);
        Ok(())
    }

    fn load_backups(&mut self) -> Result<(), String> {
        let v = self.run(&["backups", "list"])?;
        self.lists[BACKUPS].set(Self::rows(&v, "backups"), None);
        Ok(())
    }

    fn load_settings(&mut self) -> Result<(), String> {
        let v = self.run(&["capabilities", "list"])?;
        let mut rows = Self::rows(&v, "capabilities");
        // An older tinker-cli has no default-role.
        if let Ok(r) = self.run(&["default-role", "show"]) {
            rows.push(default_role_row(&r));
        }
        // An older tinker-cli has no mail: the switches still show.
        if let Ok(m) = self.run(&["mail", "show"]) {
            rows.push(mail_row(&m));
        }
        // Likewise an older tinker-cli has no signin.
        if let Ok(v) = self.run(&["signin", "show"]) {
            rows.extend(signin_rows(&v));
        }
        // Nor clarifier-logins limits.
        if let Ok(v) = self.run(&["clarifier-logins", "limits"]) {
            rows.extend(clarifier_limit_rows(&v));
        }
        self.lists[SETTINGS].set(rows, None);
        Ok(())
    }

    /// What the Billing tab's current view shows; `/` narrows it here, whichever it is.
    fn load_billing(&mut self) -> Result<(), String> {
        let rows = match self.billing_view {
            USAGE_VIEW => {
                let (user, since, until) = (
                    self.billing_user.clone(),
                    self.billing_since.clone(),
                    self.billing_until.clone(),
                );
                let mut args = vec!["billing", "usage"];
                for (flag, value) in [("--user", &user), ("--since", &since), ("--until", &until)] {
                    if !value.is_empty() {
                        args.extend([flag, value.as_str()]);
                    }
                }
                let v = self.run(&args)?;
                self.billing_total = s(&v, "total_cost");
                Self::rows(&v, "usage")
            }
            PRICES_VIEW => Self::rows(&self.run(&["billing", "prices"])?, "prices"),
            _ => Self::rows(&self.run(&["billing", "balance"])?, "balances"),
        };
        let search = self.searches[BILLING].to_lowercase();
        let rows = rows
            .into_iter()
            .filter(|r| {
                search.is_empty()
                    || ["email", "model"]
                        .iter()
                        .any(|k| s(r, k).to_lowercase().contains(&search))
            })
            .collect();
        self.lists[BILLING].set(rows, None);
        Ok(())
    }

    fn load_overview(&mut self) {
        let mut o = Overview::default();
        let mut problem = |what: &str, e: String| o.problems.push(format!("{what}: {e}"));
        let mut lines = Vec::new();

        let state = program("systemctl", &["is-active", SERVICE]).unwrap_or_else(|e| e);
        lines.push(("service".into(), format!("{SERVICE}: {state}")));
        let url = std::env::var("TENKTS_HEALTH_URL")
            .unwrap_or_else(|_| "http://127.0.0.1:8787/v1/health".into());
        let health = program("curl", &["-fsS", "-m", "3", &url])
            .map(|body| match serde_json::from_str::<Value>(&body) {
                Ok(v) => one_line(&v),
                Err(_) => body,
            })
            .unwrap_or_else(|e| format!("no answer ({e})"));
        lines.push(("health".into(), health));

        let data = self.cli.data_shown();
        let db = std::path::Path::new(&data).join("tinker.sqlite");
        let size = match (std::fs::metadata(&db), &self.cli.run_as) {
            (Ok(m), _) => bytes(m.len()),
            // The folder is the service account's: ask as it.
            (Err(_), Some(user)) => program(
                "sudo",
                &[
                    "-n",
                    "-u",
                    user,
                    "--",
                    "stat",
                    "-c",
                    "%s",
                    &db.to_string_lossy(),
                ],
            )
            .ok()
            .and_then(|n| n.trim().parse().ok())
            .map(bytes)
            .unwrap_or_else(|| "size unknown".into()),
            (Err(e), None) => e.to_string(),
        };
        lines.push(("database".into(), format!("{}  ({size})", db.display())));

        match self.run(&["users", "list"]) {
            Ok(v) => {
                let users = Self::rows(&v, "users");
                let blocked = users.iter().filter(|u| u["blocked"] == true).count();
                o.active = users
                    .iter()
                    .filter(|u| u["blocked"] != true)
                    .filter_map(|u| {
                        let idle = u["idle_secs"].as_i64()?;
                        (idle <= ACTIVE_SECS).then(|| (who(u), s(u, "role"), idle))
                    })
                    .collect();
                o.active.sort_by_key(|a| a.2);
                // `created` is an ISO time, so its text sorts by time.
                let mut newest: Vec<&Value> = users.iter().collect();
                newest.sort_by_key(|u| std::cmp::Reverse(s(u, "created")));
                o.newest = newest
                    .into_iter()
                    .take(NEWEST_USERS)
                    .map(|u| (who(u), s(u, "role"), s(u, "created")))
                    .collect();
                let online = users
                    .iter()
                    .filter(|u| u["sessions"].as_i64().unwrap_or(0) > 0)
                    .count();
                let mut roles: Vec<String> = ROLES
                    .iter()
                    .map(|r| {
                        let n = users.iter().filter(|u| u["role"] == *r).count();
                        format!("{n} {r}")
                    })
                    .collect();
                roles.retain(|r| !r.starts_with("0 "));
                lines.push((
                    "accounts".into(),
                    format!(
                        "{} ({blocked} blocked, {online} signed in somewhere; {})",
                        users.len(),
                        roles.join(", ")
                    ),
                ));
            }
            Err(e) => problem("accounts", e),
        }
        match self.run(&["model-logins", "list"]) {
            Ok(v) => {
                let logins = Self::rows(&v, "model_logins");
                let default = logins
                    .iter()
                    .find(|l| l["default"] == true)
                    .map(|l| {
                        format!(
                            "{} ({}, {})",
                            s(l, "name"),
                            s(l, "provider"),
                            or_dash(&s(l, "model"))
                        )
                    })
                    .unwrap_or_else(|| "none".into());
                lines.push((
                    "model logins".into(),
                    format!("{} - default {default}", logins.len()),
                ));
            }
            Err(e) => problem("model logins", e),
        }
        match self.run(&["clarifier-logins", "list"]) {
            Ok(v) => lines.push((
                "Class. Models".into(),
                clarifier_text(&Self::rows(&v, "clarifier_logins")),
            )),
            Err(e) => problem("Class. Models", e),
        }
        match self.run(&["errors", "summary"]) {
            Ok(v) => lines.push((
                "errors".into(),
                format!(
                    "{} in the last 24h, {} kept (newest {})",
                    v["last_24h"],
                    v["total"],
                    v["last"].as_str().map(short_at).unwrap_or("-".into())
                ),
            )),
            Err(e) => problem("errors", e),
        }
        match self.run(&["feedback", "summary"]) {
            Ok(v) => lines.push((
                "feedback".into(),
                format!(
                    "{} in the last 24h, {} in all, average {} stars",
                    v["last_24h"],
                    v["total"],
                    v["average"]
                        .as_f64()
                        .map(|a| format!("{a:.2}"))
                        .unwrap_or("-".into())
                ),
            )),
            Err(e) => problem("feedback", e),
        }
        match self.run(&["release", "show"]) {
            Ok(v) => {
                // A tinker-cli from before phones had releases only says the desktop's.
                let all = if v["releases"].is_object() {
                    v["releases"].clone()
                } else {
                    let mut r = v["release"].clone();
                    if r.is_object() {
                        r["set"] = v["set"].clone();
                    }
                    serde_json::json!({ "desktop": r })
                };
                for (p, label) in PLATFORMS {
                    let r = &all[p];
                    let text = if r.is_object() {
                        let minimum = s(r, "minimum");
                        format!(
                            "{} announced {}{}  (v: a new one, V: stop)",
                            s(r, "latest"),
                            short_at(&s(r, "set")),
                            if minimum.is_empty() {
                                String::new()
                            } else {
                                format!(", required below {minimum}")
                            }
                        )
                    } else {
                        "no release announced here (v announces one)".into()
                    };
                    lines.push((label.into(), text));
                }
                o.release = all;
            }
            Err(e) => problem("release", e),
        }
        match self.run(&["upload-limit", "show"]) {
            Ok(v) => {
                let text = match v["max_upload"].as_u64() {
                    Some(b) => format!(
                        "{} set {}  (u: change, U: the default)",
                        bytes(b),
                        short_at(&s(&v, "set"))
                    ),
                    None => {
                        "the server's default: TENKTS_SERVER_MAX_UPLOAD_MB, else 3 MB  (u sets one)"
                            .into()
                    }
                };
                lines.push(("largest file".into(), text));
                o.upload_limit = v["max_upload"].clone();
            }
            Err(e) => problem("upload-limit", e),
        }
        match self.run(&["backups", "list"]) {
            Ok(v) => {
                let list = Self::rows(&v, "backups");
                let newest = list
                    .first()
                    .map(|b| short_at(&s(b, "at")))
                    .unwrap_or("-".into());
                lines.push((
                    "backups".into(),
                    format!("{} (newest {newest}) in {}", list.len(), s(&v, "dir")),
                ));
            }
            Err(e) => problem("backups", e),
        }
        match self.run(&["errors", "summary", "--since", "7d"]) {
            Ok(v) => o.top = Self::rows(&v, "top"),
            Err(e) => problem("error summary", e),
        }
        o.lines = lines;
        self.overview = o;
    }

    // ------------------------------------------------------------ changing

    fn apply(&mut self, c: Cmd) {
        match self.cli.run(&c.args, c.stdin.as_deref()) {
            Ok(v) => {
                let backup = v["backup"]
                    .as_str()
                    .and_then(|b| b.rsplit(['/', '\\']).next())
                    .map(|b| format!("  (backup {b})"))
                    .unwrap_or_default();
                // `billing setup` says what the server still needs before it can sell.
                let missing = match v["problems"].as_array() {
                    Some(p) if v["ready"] == false && !p.is_empty() => format!(
                        "; not ready yet: {}",
                        p.iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("; ")
                    ),
                    _ => String::new(),
                };
                self.say(format!("{}{missing}{backup}", c.done));
                // What changed may show on other tabs too.
                self.loaded = [false; TABS.len()];
                self.reload();
            }
            Err(e) => {
                self.fail(e.clone());
                self.modal = Some(Modal::Message {
                    title: "tinker-cli refused".into(),
                    text: e,
                });
            }
        }
    }

    fn confirm(&mut self, text: String, c: Cmd) {
        self.modal = Some(Modal::Confirm { text, cmd: c });
    }

    // ------------------------------------------------------------ keys

    pub fn key(&mut self, k: KeyEvent) {
        if k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        if let Some(m) = self.modal.take() {
            let next = self.modal_key(m, k);
            // Unless what the key did opened another (a failure, say).
            if self.modal.is_none() {
                self.modal = next;
            }
            return;
        }
        match k.code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            KeyCode::Char('?') => self.modal = Some(Modal::Help),
            KeyCode::Tab | KeyCode::Right => self.show((self.tab + 1) % TABS.len()),
            KeyCode::BackTab | KeyCode::Left => self.show((self.tab + TABS.len() - 1) % TABS.len()),
            KeyCode::Char(c @ '1'..='9') => self.show(c as usize - '1' as usize),
            KeyCode::Char('0') => self.show(SETTINGS),
            KeyCode::Char('B') => self.show(BILLING),
            KeyCode::Char('P') => self.show(PROMPTS),
            KeyCode::Char('I') => self.show(INVITES),
            KeyCode::Char('r') | KeyCode::F(5) => {
                self.reload();
                if !matches!(self.status, Some((_, true))) {
                    self.say("refreshed");
                }
            }
            KeyCode::Down | KeyCode::Char('j') => self.moving().step(1),
            KeyCode::Up | KeyCode::Char('k') => self.moving().step(-1),
            KeyCode::PageDown => self.moving().step(15),
            KeyCode::PageUp => self.moving().step(-15),
            KeyCode::Home | KeyCode::Char('g') => self.moving().step(-1_000_000),
            KeyCode::End | KeyCode::Char('G') => self.moving().step(1_000_000),
            KeyCode::Char('/')
                if matches!(
                    self.tab,
                    USERS | HANDLES | ERRORS | FEEDBACK | AUDIT | BILLING | PROMPTS | INVITES
                ) =>
            {
                self.modal = Some(Modal::Search {
                    input: self.searches[self.tab].clone(),
                })
            }
            _ => match self.tab {
                OVERVIEW => self.overview_key(k.code),
                USERS => self.users_key(k.code),
                HANDLES => self.handles_key(k.code),
                ERRORS => self.errors_key(k.code),
                MODELS => self.models_key(k.code),
                JEV => self.jev_key(k.code),
                FEEDBACK => self.feedback_key(k.code),
                AUDIT => self.audit_key(k.code),
                SETTINGS => self.settings_key(k.code),
                BILLING => self.billing_key(k.code),
                PROMPTS => self.prompts_key(k.code),
                INVITES => self.invites_key(k.code),
                _ => self.backups_key(k.code),
            },
        }
    }

    /// Which app to announce a release of (`stop`: to stop announcing one of).
    fn release_pick(&mut self, stop: bool) {
        let platforms: Vec<(&str, &str)> = PLATFORMS
            .into_iter()
            .filter(|(p, _)| !stop || self.overview.release[*p].is_object())
            .collect();
        if platforms.is_empty() {
            return self.say("no release is announced");
        }
        let options = platforms
            .iter()
            .map(|(p, label)| match s(&self.overview.release[*p], "latest") {
                v if v.is_empty() => format!("{label}  (nothing announced)"),
                v => format!("{label}  (announced: {v})"),
            })
            .collect();
        self.modal = Some(Modal::Pick {
            title: if stop {
                "Stop announcing the release of which app?".into()
            } else {
                "Announce a new release of which app?".into()
            },
            options,
            at: 0,
            what: PickFor::Release {
                stop,
                platforms: platforms.iter().map(|(p, _)| p.to_string()).collect(),
            },
        });
    }

    /// Ask before no longer announcing `platform`'s release.
    fn release_stop(&mut self, platform: &str) {
        let label = PLATFORMS
            .iter()
            .find(|(p, _)| *p == platform)
            .map_or(platform, |(_, l)| l);
        let latest = s(&self.overview.release[platform], "latest");
        let unless = if platform == "desktop" {
            " (unless the server has TENKTS_SERVER_LATEST_VERSION)"
        } else {
            ""
        };
        let mut args = vec!["release", "clear"];
        if platform != "desktop" {
            args.extend(["--platform", platform]);
        }
        self.confirm(
            format!(
                "Stop announcing release {latest} of the {label}?\n\nOlder copies stop being asked to update{unless}."
            ),
            cmd(
                &args,
                format!("the {label} release is no longer announced"),
            ),
        );
    }

    /// Tell the server about a new release of the `platform` app. For the
    /// desktop the version starts as this build's (after `update.sh`, the new
    /// one) when newer than what is announced; the page and the minimum as they were.
    fn release_form(&mut self, platform: &str) {
        let label = PLATFORMS
            .iter()
            .find(|(p, _)| *p == platform)
            .map_or(platform, |(_, l)| l);
        let r = self.overview.release[platform].clone();
        let announced = s(&r, "latest");
        let built = env!("CARGO_PKG_VERSION");
        let version = if platform != "desktop" {
            // The phones have their own version numbers; this build says nothing of them.
            announced.clone()
        } else if announced.is_empty() || newer(built, &announced) {
            built.to_string()
        } else {
            announced.clone()
        };
        let now = if announced.is_empty() {
            "nothing announced yet".to_string()
        } else {
            format!("announced now: {announced}")
        };
        let page = if platform == "desktop" {
            "the https page to get it from"
        } else {
            "its https store page (App Store, Google Play)"
        };
        self.modal = Some(Modal::Form {
            title: format!("Announce a new release of the {label}"),
            fields: vec![
                Field::text("version", format!("the new version, e.g. 0.5.0 ({now})"))
                    .with(&version),
                Field::text("download", page).with(&s(&r, "url")),
                Field::text("minimum", "older copies must update; empty: none must")
                    .with(&s(&r, "minimum")),
                Field::text("notes", "optional: a line on what is new"),
            ],
            focus: 0,
            submit: Submit::Release(platform.to_string()),
            error: None,
        });
    }

    /// Set the largest file people may add to their files themselves.
    fn upload_limit_form(&mut self) {
        let now = match self.overview.upload_limit.as_u64() {
            Some(b) => format!("{}", (b as f64 / 1048576.0 * 10.0).round() / 10.0),
            None => String::new(),
        };
        self.modal = Some(Modal::Form {
            title: "The largest file people may add to their files themselves".into(),
            fields: vec![
                Field::text("megabytes", "above 0, at most 25 (e.g. 10 or 2.5)").with(&now),
            ],
            focus: 0,
            submit: Submit::UploadLimit,
            error: None,
        });
    }

    fn overview_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char('l') => {
                let text = program_or_sudo(
                    self.cli.run_as.is_some(),
                    "journalctl",
                    &[
                        "-u",
                        SERVICE,
                        "-n",
                        "400",
                        "--no-pager",
                        "-o",
                        "short-iso",
                    ],
                )
                .unwrap_or_else(|e| {
                    let me = std::env::var("USER").unwrap_or_else(|_| "tenkts".into());
                    format!(
                        "journalctl failed: {e}\n\nTo read the service log, the {me} account needs to be in the systemd-journal (or adm) group:\n  sudo usermod -aG systemd-journal {me}\nor run tinker-tui as yourself with run-tui-admin.sh."
                    )
                });
                self.modal = Some(Modal::Detail {
                    title: format!("{SERVICE} log (last 400 lines)"),
                    text: format!("{SERVICE} log, newest last:\n\n{text}"),
                    scroll: u16::MAX,
                    file: "tenkts-server-log".into(),
                });
            }
            KeyCode::Char('s') => self.errors_summary(),
            KeyCode::Char('d') => self.pick_default(),
            KeyCode::Char('v') => self.release_pick(false),
            KeyCode::Char('u') => self.upload_limit_form(),
            KeyCode::Char('U') => {
                if self.overview.upload_limit.is_null() {
                    return self.say("no upload limit is set here");
                }
                self.confirm(
                    "Forget the upload limit set here?

The server's TENKTS_SERVER_MAX_UPLOAD_MB, else 3 MB, applies again."
                        .into(),
                    cmd(
                        &["upload-limit", "clear"],
                        "the upload limit is the server's default again",
                    ),
                );
            }
            KeyCode::Char('V') => self.release_pick(true),
            _ => {}
        }
    }

    /// Choose the default model login from a list.
    fn pick_default(&mut self) {
        match self.run(&["model-logins", "list"]) {
            Ok(v) => {
                let logins = Self::rows(&v, "model_logins");
                if logins.is_empty() {
                    return self.fail("no model logins yet: add one on the Model logins tab");
                }
                let options: Vec<String> = logins
                    .iter()
                    .map(|l| {
                        let model = s(l, "model");
                        if model.is_empty() {
                            format!("{}  ({})", s(l, "name"), s(l, "provider"))
                        } else {
                            format!("{}  ({}, {model})", s(l, "name"), s(l, "provider"))
                        }
                    })
                    .collect();
                let at = logins
                    .iter()
                    .position(|l| l["default"] == true)
                    .unwrap_or(0);
                self.modal = Some(Modal::Pick {
                    title: "Default model login (new accounts and anyone without one)".into(),
                    options,
                    at,
                    what: PickFor::Default,
                });
            }
            Err(e) => self.fail(e),
        }
    }

    fn users_key(&mut self, code: KeyCode) {
        if code == KeyCode::Char('a') {
            self.modal = Some(Modal::Form {
                title: "Add an account (the address must be on TENKTS_SERVER_ALLOW to sign in)"
                    .into(),
                fields: vec![
                    Field::text("email", ""),
                    Field::text("name", "how the others see them"),
                    Field::secret("password", "10 to 200 characters; Ctrl-G makes one"),
                    Field::secret("again", ""),
                    Field::choice("role", &ROLES, "user"),
                ],
                focus: 0,
                submit: Submit::AddUser,
                error: None,
            });
            return;
        }
        if code == KeyCode::Char('f') {
            self.blocked_only = !self.blocked_only;
            self.reload();
            return;
        }
        let Some(u) = self.lists[USERS].selected().cloned() else {
            return;
        };
        let email = s(&u, "email");
        match code {
            KeyCode::Enter => {
                self.modal = Some(Modal::Detail {
                    title: email.clone(),
                    text: user_text(&u),
                    scroll: 0,
                    file: format!("user-{email}"),
                })
            }
            KeyCode::Char('p') => {
                let ways = u["sign_in"].as_array().cloned().unwrap_or_default();
                if !ways.iter().any(|w| w == "password") {
                    self.fail(format!(
                        "{email} signs in with {} and has no password to change",
                        ways.iter().map(|w| s(w, "")).collect::<Vec<_>>().join(", ")
                    ));
                    return;
                }
                self.modal = Some(Modal::Form {
                    title: format!("New password for {email} (signs them out everywhere)"),
                    fields: vec![
                        Field::secret("password", "10 to 200 characters; Ctrl-G makes one"),
                        Field::secret("again", ""),
                    ],
                    focus: 0,
                    submit: Submit::SetPassword(email),
                    error: None,
                });
            }
            KeyCode::Char('b') => {
                if u["blocked"] == true {
                    self.confirm(
                        format!("Unblock {email}? They can sign in again."),
                        cmd(&["users", "unblock", &email], format!("{email} unblocked")),
                    );
                } else {
                    self.confirm(
                        format!(
                            "Block {email}?\n\nThey are signed out at once and cannot sign in again until unblocked. Their library stays."
                        ),
                        cmd(&["users", "block", &email], format!("{email} blocked")),
                    );
                }
            }
            KeyCode::Char('v') => {
                if u["email_verified"] != false {
                    self.fail(format!("{email} is verified already"));
                    return;
                }
                self.confirm(
                    format!(
                        "Verify {email}?

You vouch that the address is theirs: they get their model and class. model when they press Verified! in the app, or it starts again. Do this only when you know it is theirs."
                    ),
                    cmd(&["users", "verify", &email], format!("{email} verified")),
                );
            }
            KeyCode::Char('s') => self.confirm(
                format!("Sign {email} out everywhere? Each computer has to sign in again."),
                cmd(
                    &["users", "sign-out", &email],
                    format!("{email} signed out"),
                ),
            ),
            KeyCode::Char('o') => {
                let at = ROLES.iter().position(|r| u["role"] == *r).unwrap_or(0);
                self.modal = Some(Modal::Pick {
                    title: format!("Role of {email}"),
                    options: ROLES.iter().map(|r| r.to_string()).collect(),
                    at,
                    what: PickFor::Role(email),
                });
            }
            KeyCode::Char('m') => match self.run(&["model-logins", "list"]) {
                Ok(v) => {
                    let options: Vec<String> = Self::rows(&v, "model_logins")
                        .iter()
                        .map(|l| s(l, "name"))
                        .collect();
                    if options.is_empty() {
                        self.fail("no model logins yet: add one on the Model logins tab");
                        return;
                    }
                    let current = u["model_login"].as_str().unwrap_or("");
                    let at = options.iter().position(|o| o == current).unwrap_or(0);
                    self.modal = Some(Modal::Pick {
                        title: format!("Model login for {email}"),
                        options,
                        at,
                        what: PickFor::Model(email),
                    });
                }
                Err(e) => self.fail(e),
            },
            KeyCode::Char('J') => match self.run(&["clarifier-logins", "list"]) {
                Ok(v) => {
                    let options: Vec<String> = Self::rows(&v, "clarifier_logins")
                        .iter()
                        .map(|l| s(l, "name"))
                        .collect();
                    if options.is_empty() {
                        self.fail("no class. models yet: add one on the Class. Models tab");
                        return;
                    }
                    let current = u["clarifier_login"].as_str().unwrap_or("");
                    let at = options.iter().position(|o| o == current).unwrap_or(0);
                    self.modal = Some(Modal::Pick {
                        title: format!("Class. model for {email}"),
                        options,
                        at,
                        what: PickFor::Jev(email),
                    });
                }
                Err(e) => self.fail(e),
            },
            KeyCode::Char('D') => {
                self.modal = Some(Modal::TypeToConfirm {
                    text: format!(
                        "Delete {email} and everything that is theirs: sign-ins, sessions, their whole library (apps, versions, files, prompts, settings, connectors) and ratings. Their error reports stay.\n\nA backup of the database is made first; it is the only way back. To keep the library, block them instead.\n\nType the email to delete:"
                    ),
                    expect: email.clone(),
                    input: String::new(),
                    cmd: cmd(&["users", "delete", &email], format!("{email} deleted")),
                });
            }
            KeyCode::Char('c') => {
                self.copy = Some(user_text(&u));
                self.say("copied the account to the clipboard");
            }
            _ => {}
        }
    }

    fn handles_key(&mut self, code: KeyCode) {
        if code == KeyCode::Char('t') {
            self.themes_focus = !self.themes_focus;
            return;
        }
        if self.themes_focus {
            return self.themes_key(code);
        }
        let Some(h) = self.lists[HANDLES].selected().cloned() else {
            return;
        };
        let handle = s(&h, "handle");
        let pages = h["pages"].as_array().cloned().unwrap_or_default();
        match code {
            KeyCode::Enter => {
                self.modal = Some(Modal::Detail {
                    title: handle.clone(),
                    text: handle_text(&h),
                    scroll: 0,
                    file: format!("handle-{handle}"),
                })
            }
            KeyCode::Char('u') => {
                if pages.is_empty() {
                    self.fail(format!("{handle} has nothing published"));
                    return;
                }
                self.modal = Some(Modal::Pick {
                    title: format!("Unpublish which page of {handle}?"),
                    options: pages
                        .iter()
                        .map(|p| {
                            format!(
                                "{}  \"{}\"  {}  {}",
                                s(p, "name"),
                                s(p, "title"),
                                bytes(p["bytes"].as_u64().unwrap_or(0)),
                                short_at(&s(p, "published"))
                            )
                        })
                        .collect(),
                    at: 0,
                    what: PickFor::Page(handle, pages.iter().map(|p| s(p, "name")).collect()),
                });
            }
            KeyCode::Char('D') => {
                self.modal = Some(Modal::TypeToConfirm {
                    text: format!(
                        "Delete the handle {handle} and all {} page(s) published under it.\n\nThe pages go offline at once. The owner ({}) keeps their apps and can choose a new handle and publish again; {handle} becomes free for anyone. A backup of the database is made first.\n\nType the handle to delete:",
                        pages.len(),
                        s(&h, "owner")
                    ),
                    expect: handle.clone(),
                    input: String::new(),
                    cmd: cmd(
                        &["handles", "delete", &handle],
                        format!("handle {handle} and its pages deleted"),
                    ),
                });
            }
            KeyCode::Char('c') => {
                self.copy = Some(handle_text(&h));
                self.say("copied the handle to the clipboard");
            }
            _ => {}
        }
    }

    /// The keys of the Handles tab while they act on the public themes.
    fn themes_key(&mut self, code: KeyCode) {
        let Some(t) = self.themes.selected().cloned() else {
            return;
        };
        let (id, name, owner) = (s(&t, "id"), s(&t, "name"), s(&t, "owner"));
        match code {
            KeyCode::Enter => {
                self.modal = Some(Modal::Detail {
                    title: name.clone(),
                    text: theme_text(&t),
                    scroll: 0,
                    file: format!("theme-{id}"),
                })
            }
            KeyCode::Char('u') => self.confirm(
                format!(
                    "Unpublish the theme \"{name}\" ({id}) of {owner}?

It stays in their themes, but no one else can choose it any more (the server may list it for up to a minute). They can make it public again. A backup of the database is made first."
                ),
                cmd(
                    &["themes", "unpublish", &owner, &id],
                    format!("theme \"{name}\" of {owner} unpublished"),
                ),
            ),
            KeyCode::Char('c') => {
                self.copy = Some(theme_text(&t));
                self.say("copied the theme to the clipboard");
            }
            _ => {}
        }
    }

    fn errors_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char('f') => {
                self.kind = (self.kind + 1) % KINDS.len();
                self.reload();
            }
            KeyCode::Char('t') => {
                self.since = (self.since + 1) % SINCE.len();
                self.reload();
            }
            KeyCode::Char('x') => {
                self.kind = 0;
                self.since = 0;
                self.searches[ERRORS].clear();
                self.reload();
            }
            KeyCode::Char('s') => self.errors_summary(),
            KeyCode::Enter | KeyCode::Char('c') | KeyCode::Char('v') | KeyCode::Char('w') => {
                let Some(id) = self.lists[ERRORS].selected().and_then(|e| e["id"].as_i64()) else {
                    return;
                };
                let report = match self.run(&["errors", "show", &id.to_string()]) {
                    Ok(v) => v,
                    Err(e) => return self.fail(e),
                };
                let text = error_text(&report);
                let file = format!("tinker-error-{id}");
                match code {
                    KeyCode::Char('c') => {
                        self.copy = Some(text);
                        self.say(format!("copied report #{id} to the clipboard"));
                    }
                    KeyCode::Char('v') => self.plain = Some(text),
                    KeyCode::Char('w') => self.save(&file, &text),
                    _ => {
                        self.modal = Some(Modal::Detail {
                            title: format!("Error report #{id}"),
                            text,
                            scroll: 0,
                            file,
                        })
                    }
                }
            }
            _ => {}
        }
    }

    fn errors_summary(&mut self) {
        let mut args = vec!["errors", "summary"];
        if self.kind > 0 {
            args.extend(["--kind", KINDS[self.kind]]);
        }
        let since = if self.since > 0 {
            SINCE[self.since]
        } else {
            "7d"
        };
        args.extend(["--since", since]);
        let search = self.searches[ERRORS].clone();
        if !search.is_empty() {
            args.extend(["--search", &search]);
        }
        match self.run(&args) {
            Ok(v) => {
                self.modal = Some(Modal::Detail {
                    title: format!("Error summary, last {since}"),
                    text: summary_text(&v, since),
                    scroll: 0,
                    file: format!("tinker-errors-summary-{since}"),
                })
            }
            Err(e) => self.fail(e),
        }
    }

    /// The names taken among the logins of this kind.
    fn login_names(&self, provider: &str) -> Vec<String> {
        let tab = if provider == JEV_PROVIDER {
            JEV
        } else {
            MODELS
        };
        self.lists[tab].rows.iter().map(|l| s(l, "name")).collect()
    }

    /// `provider`, or `provider-2`, `-3`... when that name is taken.
    fn free_name(&self, provider: &str) -> String {
        let taken = self.login_names(provider);
        let base = provider.split(':').next_back().unwrap_or(provider);
        (1..)
            .map(|n| {
                if n == 1 {
                    base.to_string()
                } else {
                    format!("{base}-{n}")
                }
            })
            .find(|n| !taken.contains(n))
            .unwrap_or_default()
    }

    /// Step one of a new login: which provider.
    fn pick_provider(&mut self) {
        self.load_providers();
        if self.providers.is_empty() {
            return self.fail("tinker-cli gave no providers; is it the current one?");
        }
        let keys: Vec<String> = self.providers.iter().map(|p| s(p, "key")).collect();
        let options = self
            .providers
            .iter()
            .map(|p| {
                let url = s(p, "base_url");
                format!(
                    "{}  ({})",
                    s(p, "name"),
                    if url.is_empty() {
                        "any OpenAI-compatible address".into()
                    } else {
                        url
                    }
                )
            })
            .collect();
        self.modal = Some(Modal::Pick {
            title: "Add a model login: which provider?".into(),
            options,
            at: 0,
            what: PickFor::Provider(keys),
        });
    }

    /// Step two: the name, the key and the address, to connect with.
    fn connect_form(&mut self, c: Connection) {
        let label = self.provider_name(&c.provider);
        let has_key = c.was.as_ref().is_some_and(|l| l["has_api_key"] == true);
        let key_hint = if has_key {
            "empty: keep the current key".to_string()
        } else if self.needs_key(&c.provider) {
            "needed; kept sealed on the server, never shown again".to_string()
        } else {
            "usually none".to_string()
        };
        let usual = self.provider_url(&c.provider);
        let url_hint = if usual.is_empty() {
            "needed: the OpenAI-compatible address, e.g. https://host/v1".to_string()
        } else {
            format!("empty: {usual}")
        };
        let title = match &c.was {
            Some(l) => format!(
                "Change {} ({label}) - Enter connects and lists its models",
                s(l, "name")
            ),
            None => format!("Connect to {label} - Enter connects and lists its models"),
        };
        // Start where something is needed: the key, else an address without a usual one.
        let focus = if c.was.is_none() && !self.needs_key(&c.provider) && usual.is_empty() {
            2
        } else {
            1
        };
        self.modal = Some(Modal::Form {
            title,
            fields: vec![
                Field::text("name", "what the Users tab and the audit log call it").with(&c.name),
                Field::secret("API key", key_hint).with(&c.api_key),
                Field::text("base url", url_hint).with(&c.base_url),
            ],
            focus,
            submit: Submit::Connect(c),
            error: None,
        });
    }

    /// Connect with what the form holds and list the provider's models (step
    /// three). When it cannot list them, the list says why and offers what it
    /// can; a model id can always be typed.
    fn connect(&mut self, mut c: Connection, fields: &[Field]) -> Result<(), String> {
        c.name = fields[0].value.trim().to_string();
        c.api_key = fields[1].value.trim().to_string();
        c.base_url = fields[2].value.trim().trim_end_matches('/').to_string();
        let old_name = c.was.as_ref().map(|l| s(l, "name"));
        if c.name.is_empty() {
            return Err("a login needs a name".into());
        }
        if old_name.as_deref() != Some(c.name.as_str())
            && self.login_names(&c.provider).contains(&c.name)
        {
            return Err(format!(
                "there is already a login named {}: pick another name",
                c.name
            ));
        }
        if c.base_url.is_empty() && self.provider_url(&c.provider).is_empty() {
            return Err("this provider needs its base url".into());
        }
        if c.was.is_none() && c.api_key.is_empty() && self.needs_key(&c.provider) {
            return Err(format!(
                "{} needs an API key",
                self.provider_name(&c.provider)
            ));
        }
        let jev = c.provider == JEV_PROVIDER;
        let thing = if jev {
            "clarifier-logins"
        } else {
            "model-logins"
        };
        let mut args: Vec<String> = vec![thing.into(), "models".into()];
        match &c.was {
            // The saved login, with what was typed in its place.
            Some(l) => {
                args.push(s(l, "name"));
                if c.base_url != s(l, "base_url") {
                    args.extend(["--base-url".into(), c.base_url.clone()]);
                }
            }
            None => {
                if !jev {
                    args.extend(["--provider".into(), c.provider.clone()]);
                }
                if !c.base_url.is_empty() {
                    args.extend(["--base-url".into(), c.base_url.clone()]);
                }
            }
        }
        let key = (!c.api_key.is_empty()).then(|| c.api_key.clone());
        if key.is_some() {
            args.extend(["--api-key".into(), "-".into()]);
        }
        let (models, note) = match self.cli.run(&args, key.as_deref()) {
            Ok(v) => (model_list(&v["models"]), None),
            Err(e) => (
                self.fallback_models(&c.provider),
                Some(format!("Could not list the models: {e}")),
            ),
        };
        // A new login starts on the provider's first model (a Jev login on the
        // latest); a saved one on its own.
        let current = match &c.was {
            Some(l) => s(l, "model"),
            None if jev => String::new(),
            None => models.first().map(|m| m.0.clone()).unwrap_or_default(),
        };
        let title = format!("Model for {} ({})", c.name, self.provider_name(&c.provider));
        self.models_modal(title, note, models, &current, Then::Save(c));
        Ok(())
    }

    fn models_modal(
        &mut self,
        title: String,
        note: Option<String>,
        models: Vec<(String, String)>,
        current: &str,
        then: Then,
    ) {
        let none = match &then {
            Then::SetJevModel(_) => "(none: jev-latest)",
            Then::Save(c) if c.provider == JEV_PROVIDER => "(none: jev-latest)",
            _ => "(none: people pick their own)",
        };
        let mut list = vec![(String::new(), none.to_string())];
        list.extend(models);
        let at = list
            .iter()
            .position(|m| m.0 == current)
            .unwrap_or(1.min(list.len() - 1));
        self.modal = Some(Modal::Models {
            title,
            note,
            models: list,
            filter: String::new(),
            at,
            then,
        });
    }

    /// The change that saves `c` with `model`; `None` when nothing changed.
    fn save_cmd(&self, c: &Connection, model: &str, window: u64) -> Option<Cmd> {
        let key = (!c.api_key.is_empty()).then(|| c.api_key.clone());
        let jev = c.provider == JEV_PROVIDER;
        let what = if jev { "class. model" } else { "model login" };
        let thing = if jev {
            "clarifier-logins"
        } else {
            "model-logins"
        };
        let mut args: Vec<String> = vec![thing.into()];
        let done = match &c.was {
            None => {
                args.extend(["add".into(), c.name.clone()]);
                if !jev {
                    args.extend(["--provider".into(), c.provider.clone()]);
                }
                for (flag, v) in [("--model", model), ("--base-url", &c.base_url)] {
                    if !v.is_empty() {
                        args.extend([flag.into(), v.to_string()]);
                    }
                }
                if window > 0 {
                    args.extend(["--context-window".into(), window.to_string()]);
                }
                format!("{what} {} added", c.name)
            }
            Some(old) => {
                args.extend(["edit".into(), s(old, "name")]);
                // Only what changed, so the audit log says what was done.
                for (flag, now, was) in [
                    ("--rename", c.name.as_str(), s(old, "name")),
                    ("--base-url", c.base_url.as_str(), s(old, "base_url")),
                    ("--model", model, s(old, "model")),
                ] {
                    if now != was {
                        args.extend([flag.into(), now.to_string()]);
                    }
                }
                if !jev && window != old["context_window"].as_u64().unwrap_or(0) {
                    args.extend(["--context-window".into(), window_arg(window)]);
                }
                if args.len() == 3 && key.is_none() {
                    return None;
                }
                format!("{what} {} changed", c.name)
            }
        };
        if key.is_some() {
            args.extend(["--api-key".into(), "-".into()]);
        }
        Some(Cmd {
            args,
            stdin: key,
            done,
        })
    }

    /// A model was chosen from the list: for a model login, ask next how many
    /// tokens the model reads.
    fn chosen(&mut self, then: Then, model: String) {
        let was = match &then {
            Then::Save(c) if c.provider == JEV_PROVIDER => return self.chosen_with(then, model, 0),
            Then::SetJevModel(_) => return self.chosen_with(then, model, 0),
            // A new login starts at 1m tokens.
            Then::Save(c) => c.was.as_ref().map_or(NEW_LOGIN_WINDOW, |o| {
                o["context_window"].as_u64().unwrap_or(0)
            }),
            Then::SetModel(name) => self.lists[MODELS]
                .rows
                .iter()
                .find(|l| s(l, "name") == *name)
                .map_or(0, |l| l["context_window"].as_u64().unwrap_or(0)),
        };
        let shown = if was == 0 {
            String::new()
        } else {
            was.to_string()
        };
        let of = if model.is_empty() {
            "the model people pick".to_string()
        } else {
            model.clone()
        };
        self.modal = Some(Modal::Form {
            title: format!("Context window of {of}"),
            fields: vec![Field::text(
                "Tokens",
                "how much the model reads at once, e.g. 200k or 1m; empty: the app's usual figure",
            )
            .with(&shown)],
            focus: 0,
            submit: Submit::Window(then, model),
            error: None,
        });
    }

    /// Save the model chosen for `then`, with its context window (0: the usual one).
    fn chosen_with(&mut self, then: Then, model: String, window: u64) {
        match then {
            Then::Save(c) => match self.save_cmd(&c, &model, window) {
                Some(cmd) => self.apply(cmd),
                None => self.say("nothing changed"),
            },
            Then::SetModel(name) => {
                let w = window_arg(window);
                self.apply(cmd(
                    &[
                        "model-logins",
                        "edit",
                        &name,
                        "--model",
                        &model,
                        "--context-window",
                        &w,
                    ],
                    if model.is_empty() {
                        format!("{name}: people pick their own model")
                    } else {
                        format!("{name} now uses {model} ({})", window_label(window))
                    },
                ))
            }
            Then::SetJevModel(name) => self.apply(cmd(
                &["clarifier-logins", "edit", &name, "--model", &model],
                if model.is_empty() {
                    format!("{name} now uses jev-latest")
                } else {
                    format!("{name} now uses {model}")
                },
            )),
        }
    }

    fn jev_key(&mut self, code: KeyCode) {
        if code == KeyCode::Char('a') {
            return self.connect_form(Connection {
                name: self.free_name(JEV_PROVIDER),
                provider: JEV_PROVIDER.into(),
                base_url: String::new(),
                api_key: String::new(),
                was: None,
            });
        }
        let Some(l) = self.lists[JEV].selected().cloned() else {
            return;
        };
        let name = s(&l, "name");
        match code {
            // Nothing is lost by it (and there is a backup): no question asked.
            KeyCode::Char('d') | KeyCode::Char(' ') => {
                if l["default"] == true {
                    return self.say(format!("{name} is already the default"));
                }
                self.apply(cmd(
                    &["clarifier-logins", "set-default", &name],
                    format!("{name} is now the default class. model"),
                ));
            }
            KeyCode::Enter | KeyCode::Char('e') => self.connect_form(Connection {
                name: name.clone(),
                provider: JEV_PROVIDER.into(),
                base_url: s(&l, "base_url"),
                api_key: String::new(),
                was: Some(l),
            }),
            KeyCode::Char('m') => {
                let (models, note) = match self.run(&["clarifier-logins", "models", &name]) {
                    Ok(v) => (model_list(&v["models"]), None),
                    Err(e) => (
                        self.fallback_models(JEV_PROVIDER),
                        Some(format!("Could not list the models: {e}")),
                    ),
                };
                let title = format!("Model for {name} ({})", self.provider_name(JEV_PROVIDER));
                self.models_modal(
                    title,
                    note,
                    models,
                    &s(&l, "model"),
                    Then::SetJevModel(name),
                );
            }
            KeyCode::Char('k') => {
                self.modal = Some(Modal::Form {
                    title: format!("New API key for {name}"),
                    fields: vec![Field::secret("API key", "kept sealed on the server")],
                    focus: 0,
                    submit: Submit::SetJevKey(name),
                    error: None,
                });
            }
            KeyCode::Char('o') => {
                if l["enabled"] == true {
                    self.apply(cmd(
                        &["clarifier-logins", "off", &name],
                        format!("{name} off: the people on it use the coach's own rules from their next start or sign-in"),
                    ));
                } else {
                    self.apply(cmd(
                        &["clarifier-logins", "on", &name],
                        format!(
                            "{name} on: the people on it get it from their next start or sign-in"
                        ),
                    ));
                }
            }
            KeyCode::Char('t') => {
                let text = match self.run(&["clarifier-logins", "test", &name]) {
                    Ok(v) => format!(
                        "The key works and {} is among the account's models:\n\n{}",
                        s(&v, "model"),
                        v["models"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|m| format!("  {}", s(m, "")))
                            .collect::<Vec<_>>()
                            .join("\n")
                    ),
                    Err(e) => format!("The test failed:\n\n{e}"),
                };
                self.modal = Some(Modal::Message {
                    title: format!("Test of {name}"),
                    text,
                });
            }
            KeyCode::Char('x') => {
                let last = self.lists[JEV].rows.len() == 1;
                if l["default"] == true && !last {
                    return self
                        .fail("the default cannot be removed; make another the default first");
                }
                let people = self.jev_people.get(&name).map_or(0, Vec::len);
                let then = if last {
                    format!("It is the last one: its {people} people use the coach's own rules from their next start or sign-in. To stop it for a while instead, switch it off (o): that keeps the key.")
                } else {
                    format!("Its {people} people move to the default.")
                };
                self.confirm(
                    format!("Remove the class. model {name}, key and all?\n\n{then}"),
                    cmd(
                        &["clarifier-logins", "remove", &name],
                        format!("{name} removed"),
                    ),
                );
            }
            _ => {}
        }
    }

    fn models_key(&mut self, code: KeyCode) {
        if code == KeyCode::Char('a') {
            return self.pick_provider();
        }
        let Some(l) = self.lists[MODELS].selected().cloned() else {
            return;
        };
        let name = s(&l, "name");
        match code {
            // Nothing is lost by it (and there is a backup): no question asked.
            KeyCode::Char('d') | KeyCode::Char(' ') => {
                if l["default"] == true {
                    return self.say(format!("{name} is already the default"));
                }
                self.apply(cmd(
                    &["model-logins", "set-default", &name],
                    format!("{name} is now the default model login"),
                ));
            }
            KeyCode::Enter | KeyCode::Char('e') => self.connect_form(Connection {
                name: name.clone(),
                provider: s(&l, "provider"),
                base_url: s(&l, "base_url"),
                api_key: String::new(),
                was: Some(l),
            }),
            KeyCode::Char('m') => {
                let provider = s(&l, "provider");
                let (models, note) = match self.run(&["model-logins", "models", &name]) {
                    Ok(v) => (model_list(&v["models"]), None),
                    Err(e) => (
                        self.fallback_models(&provider),
                        Some(format!("Could not list the models: {e}")),
                    ),
                };
                let title = format!("Model for {name} ({})", self.provider_name(&provider));
                self.models_modal(title, note, models, &s(&l, "model"), Then::SetModel(name));
            }
            KeyCode::Char('p') => {
                // This login's own price, starting from what it pays now.
                let model = s(&l, "model");
                let price = self.price_of(&model, &name).map(|(p, _)| p.clone());
                self.price_form(&model, &name, price.as_ref());
            }
            KeyCode::Char('k') => {
                self.modal = Some(Modal::Form {
                    title: format!("New API key for {name}"),
                    fields: vec![Field::secret("API key", "kept sealed on the server")],
                    focus: 0,
                    submit: Submit::SetKey(name),
                    error: None,
                });
            }
            KeyCode::Char('x') => {
                if l["default"] == true {
                    return self
                        .fail("the default cannot be removed; make another the default first");
                }
                let people = self.people.get(&name).map_or(0, Vec::len);
                self.confirm(
                    format!(
                        "Remove the model login {name}?\n\nIts {people} people move to the default."
                    ),
                    cmd(
                        &["model-logins", "remove", &name],
                        format!("{name} removed"),
                    ),
                );
            }
            _ => {}
        }
    }

    fn billing_key(&mut self, code: KeyCode) {
        if code == KeyCode::Char('S') {
            return self.paddle_setup_form();
        }
        if code == KeyCode::Char('v') {
            self.billing_view = (self.billing_view + 1) % BILLING_VIEWS.len();
            self.lists[BILLING].state.select(Some(0));
            return self.reload();
        }
        match self.billing_view {
            USAGE_VIEW => self.usage_key(code),
            PRICES_VIEW => self.prices_key(code),
            _ => self.credit_key(code),
        }
    }

    fn credit_key(&mut self, code: KeyCode) {
        if code == KeyCode::Char('A') {
            // The list is every account, unless `/` narrowed it.
            let title = match self.searches[BILLING].is_empty() {
                true => format!(
                    "Add to the credit of all {} accounts",
                    self.lists[BILLING].rows.len()
                ),
                false => "Add to the credit of every account (not only those found)".into(),
            };
            self.modal = Some(Modal::Form {
                title,
                fields: vec![
                    Field::text("dollars", "e.g. 5; added to what each has now"),
                    Field::text("notes", "optional: why, say; kept with each"),
                ],
                focus: 0,
                submit: Submit::CreditAll,
                error: None,
            });
            return;
        }
        let Some(row) = self.lists[BILLING].selected() else {
            return;
        };
        let (email, balance) = (s(row, "email"), s(row, "balance"));
        match code {
            KeyCode::Enter | KeyCode::Char('a') => {
                self.modal = Some(Modal::Form {
                    title: format!("Credit of {email}: {balance} now"),
                    fields: vec![
                        Field::text("dollars", "e.g. 20; below zero takes credit away"),
                        Field::text("notes", "optional: an invoice number, say; kept with it"),
                    ],
                    focus: 0,
                    submit: Submit::Credit(email),
                    error: None,
                });
            }
            KeyCode::Char('u') => {
                self.billing_user = email;
                self.billing_view = USAGE_VIEW;
                self.lists[BILLING].state.select(Some(0));
                self.reload();
            }
            _ => {}
        }
    }

    fn usage_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char('t') => {
                let at = SINCE
                    .iter()
                    .position(|p| *p == self.billing_since)
                    .unwrap_or(0);
                // `SINCE` starts with "all", which is no `--since` at all.
                let next = SINCE[(at + 1) % SINCE.len()];
                self.billing_since = if next == "all" {
                    String::new()
                } else {
                    next.into()
                };
                self.billing_until.clear();
                self.reload();
            }
            KeyCode::Char('p') => {
                self.modal = Some(Modal::Form {
                    title: "The period the usage covers".into(),
                    fields: vec![
                        Field::text("from", "2026-10-01, 7d or 24h; empty: from the start")
                            .with(&self.billing_since),
                        Field::text("to", "the same; empty: until now").with(&self.billing_until),
                    ],
                    focus: 0,
                    submit: Submit::BillingPeriod,
                    error: None,
                });
            }
            KeyCode::Char('x') => {
                self.billing_user.clear();
                self.billing_since.clear();
                self.billing_until.clear();
                self.searches[BILLING].clear();
                self.reload();
            }
            KeyCode::Enter | KeyCode::Char('s') => {
                let rows = &self.lists[BILLING].rows;
                let shown: Vec<Value> = if code == KeyCode::Enter {
                    self.lists[BILLING]
                        .selected()
                        .cloned()
                        .into_iter()
                        .collect()
                } else {
                    rows.clone()
                };
                if shown.is_empty() {
                    return;
                }
                // The total is tinker-cli's, so not when `/` left some lines out.
                let total = (code != KeyCode::Enter && self.searches[BILLING].is_empty())
                    .then(|| self.billing_total.clone());
                self.modal = Some(Modal::Detail {
                    title: "Model usage".into(),
                    text: usage_text(&shown, &self.billing_period(), total.as_deref()),
                    scroll: 0,
                    file: "billing-usage".into(),
                });
            }
            _ => {}
        }
    }

    /// The form that sets up selling through Paddle (`S` on the Billing tab), filled in
    /// with what is set now: the Paddle settings, a line per credit pack and a line per
    /// plan, as `billing pack-set` and `billing plan-set` take them. Saved with one
    /// `billing setup`.
    fn paddle_setup_form(&mut self) {
        let now = (|| -> Result<(Value, Value, Value), String> {
            Ok((
                self.run(&["billing", "paddle"])?,
                self.run(&["billing", "packs"])?,
                self.run(&["billing", "plans"])?,
            ))
        })();
        self.modal = Some(match now {
            Ok((paddle, packs, plans)) => paddle_setup_modal(&paddle, &packs, &plans),
            Err(e) => Modal::Message {
                title: "Paddle setup".into(),
                text: format!("{e}\n\nThe server's tinker-cli may be older than this TUI."),
            },
        });
    }

    fn prices_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char('a') => self.price_form("", "", None),
            KeyCode::Enter | KeyCode::Char('e') => {
                if let Some(row) = self.lists[BILLING].selected().cloned() {
                    self.price_form(&s(&row, "model"), &s(&row, "login"), Some(&row));
                }
            }
            KeyCode::Char('x') => {
                if let Some(row) = self.lists[BILLING].selected().cloned() {
                    let (model, login) = (s(&row, "model"), s(&row, "login"));
                    let (text, done) = if login.is_empty() {
                        (
                            format!("Forget the price of {model}? Its logins without their own become free."),
                            format!("{model} has no price now"),
                        )
                    } else {
                        (
                            format!("Forget the price {login} has of its own for {model}? It pays the model's again."),
                            format!("{login} pays the price of {model} again"),
                        )
                    };
                    let mut args = vec!["billing", "clear-price", &model];
                    if !login.is_empty() {
                        args.extend(["--login", &login]);
                    }
                    let c = cmd(&args, done);
                    self.confirm(text, c);
                }
            }
            _ => {}
        }
    }

    /// What `login` pays for `model`: its own price (true) or the model's (false).
    pub fn price_of(&self, model: &str, login: &str) -> Option<(&Value, bool)> {
        let key = |l: &str| (model.to_string(), l.to_string());
        self.model_prices
            .get(&key(login))
            .map(|p| (p, !login.is_empty()))
            .or_else(|| self.model_prices.get(&key("")).map(|p| (p, false)))
    }

    /// The form that sets a model's price: from the Billing tab's prices, and
    /// from the Model tab for the selected login (its own price). `login` empty
    /// is the model's price on every login without its own. `row` is the price now.
    fn price_form(&mut self, model: &str, login: &str, row: Option<&Value>) {
        let rate = |key: &str| row.map_or(String::new(), |r| s(r, key).replace('$', ""));
        let per = "dollars per million tokens";
        self.modal = Some(Modal::Form {
            title: "What people pay for a model, from now on".into(),
            fields: vec![
                Field::text("model", "its id, exactly as the provider names it").with(model),
                Field::text(
                    "login",
                    "a model login for its own price; empty for every login",
                )
                .with(login),
                Field::text("input", per).with(&rate("input")),
                Field::text("output", per).with(&rate("output")),
                Field::text("cache read", per).with(&rate("cache_read")),
                Field::text("cache write", per).with(&rate("cache_write")),
            ],
            // Straight to the prices when the model is known.
            focus: if model.is_empty() { 0 } else { 2 },
            submit: Submit::Price,
            error: None,
        });
    }

    /// The period of the usage shown, in words.
    pub fn billing_period(&self) -> String {
        match (self.billing_since.as_str(), self.billing_until.as_str()) {
            ("", "") => "all time".into(),
            (since, "") => format!("since {since}"),
            ("", until) => format!("until {until}"),
            (since, until) => format!("{since} to {until}"),
        }
    }

    /// Use the period the form holds, if tinker-cli can read it.
    fn set_billing_period(&mut self, fields: &[Field]) -> Result<(), String> {
        let was = (self.billing_since.clone(), self.billing_until.clone());
        self.billing_since = fields[0].value.trim().to_string();
        self.billing_until = fields[1].value.trim().to_string();
        self.load_billing().inspect_err(|_| {
            (self.billing_since, self.billing_until) = was;
        })
    }

    fn feedback_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char('f') => {
                self.stars = (self.stars + 1) % STARS.len();
                self.reload();
            }
            KeyCode::Enter | KeyCode::Char('c') => {
                let Some(f) = self.lists[FEEDBACK].selected().cloned() else {
                    return;
                };
                let text = feedback_text(&f);
                if code == KeyCode::Char('c') {
                    self.copy = Some(text);
                    self.say("copied to the clipboard");
                } else {
                    self.modal = Some(Modal::Detail {
                        title: format!("Feedback #{}", f["id"]),
                        text,
                        scroll: 0,
                        file: format!("tinker-feedback-{}", f["id"]),
                    })
                }
            }
            _ => {}
        }
    }

    fn audit_key(&mut self, code: KeyCode) {
        if code == KeyCode::Enter {
            if let Some(e) = self.lists[AUDIT].selected() {
                self.modal = Some(Modal::Detail {
                    title: format!("Change #{}", e["id"]),
                    text: pretty(e),
                    scroll: 0,
                    file: format!("tinker-audit-{}", e["id"]),
                });
            }
        }
    }

    fn prompts_key(&mut self, code: KeyCode) {
        if code == KeyCode::Enter {
            if let Some(r) = self.lists[PROMPTS].selected() {
                self.modal = Some(Modal::Detail {
                    title: format!(
                        "A call of {} to {} · b blocks them",
                        s(r, "email"),
                        s(r, "model")
                    ),
                    text: pretty(r),
                    scroll: 0,
                    file: "tinker-model-call".into(),
                });
            }
        }
    }

    /// Block the person who made a call, after asking, as the Users tab's `b` does.
    fn block_from_call(&mut self, email: String) {
        self.confirm(
            format!(
                "Block {email}?\n\nThey are signed out at once and cannot sign in again until unblocked (Users tab, b). Their library stays."
            ),
            cmd(&["users", "block", &email], format!("{email} blocked")),
        );
    }

    /// The Invites tab: a new batch, a batch's codes, or withdraw it.
    fn invites_key(&mut self, code: KeyCode) {
        if code == KeyCode::Char('a') {
            self.modal = Some(Modal::Form {
                title: "New invite codes: each makes a power user with model credit".into(),
                fields: vec![
                    Field::text("name", "to tell the batch apart, e.g. Beta testers; empty: the account's address"),
                    Field::text("for", "the address of an account, to pass them on to friends; empty: for you to hand out"),
                    Field::text("codes", "how many, 1 to 1000").with("10"),
                    Field::text("days", "how long they work, 1 to 3650").with("30"),
                    Field::text("credit", "dollars of model credit each account starts with")
                        .with("100"),
                ],
                focus: 0,
                submit: Submit::Invites,
                error: None,
            });
            return;
        }
        let Some(b) = self.lists[INVITES].selected().cloned() else {
            return;
        };
        let (id, name) = (s(&b, "id"), s(&b, "name"));
        match code {
            KeyCode::Enter => match self.run(&["invites", "show", &id]) {
                Ok(v) => {
                    self.modal = Some(Modal::Detail {
                        title: format!("Invite batch #{id} \"{name}\""),
                        text: invite_codes_text(&v),
                        scroll: 0,
                        file: format!("tinker-invites-{id}"),
                    })
                }
                Err(e) => self.fail(e),
            },
            KeyCode::Char('x') => {
                if b["revoked"].is_string() {
                    return self.fail(format!("batch #{id} is withdrawn already"));
                }
                let unused = b["codes"].as_i64().unwrap_or(0) - b["used"].as_i64().unwrap_or(0);
                self.confirm(
                    format!(
                        "Withdraw invite batch #{id} \"{name}\"?\n\nIts {unused} unused codes stop working at once. Accounts already made with its codes keep their role and credit."
                    ),
                    cmd(
                        &["invites", "revoke", &id],
                        format!("batch #{id} withdrawn: its unused codes no longer work"),
                    ),
                );
            }
            _ => {}
        }
    }

    /// Make a batch, then write its codes to a new file in /tmp made by this
    /// program (not by tinker-cli, which may run as another account through
    /// sudo), readable by its owner only. tinker-cli shows them this once only.
    fn new_invites(&mut self, fields: &[Field]) -> Result<(), String> {
        let args = invites_args(fields)?;
        let v = self.cli.run(&args, None)?;
        let batch = &v["batch"];
        let codes: Vec<String> = v["codes"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| s(c, ""))
            .collect();
        let text = invite_file(batch, &codes);
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let dest = std::env::temp_dir().join(invite_file_name(batch, secs));
        let what = match batch["owner"].as_str() {
            Some(o) => format!("{} codes for {o}, \"{}\"", codes.len(), s(batch, "name")),
            None => format!("{} codes, \"{}\"", codes.len(), s(batch, "name")),
        };
        let once = "tinker-cli shows the codes only this once (the audit log keeps only that the batch was made): delete the file when you have them.";
        match write_private(&dest, &text) {
            Ok(()) => {
                let path = dest.display().to_string();
                let get = format!("download it with FileZilla or\n  scp <server>:{path} .");
                let text = match &self.cli.run_as {
                    Some(_) => format!("{path}\n{what}, yours and readable by you only: {get}"),
                    // This program runs as the service account: so is the file.
                    None => {
                        let me = std::env::var("USER").unwrap_or_else(|_| "this account".into());
                        format!(
                            "{path}\n{what}, readable by {me} only: the account this TUI runs as made it. When that is your own login, {get}\n\nWhen it is the service account (through sudo), your login cannot read it; copy it out first:\n  sudo cat {path} > ~/invites.txt"
                        )
                    }
                };
                self.modal = Some(Modal::Message {
                    title: "New invite codes".into(),
                    text: format!("{text}\n\n{once}"),
                });
                self.say(format!("batch #{} made: {what} in {path}", s(batch, "id")));
            }
            Err(e) => {
                // The codes are lost unless shown: show them, to copy or save.
                self.modal = Some(Modal::Detail {
                    title: "New invite codes: copy them now (c)".into(),
                    text: format!("{e}\n\n{once}\n\n{text}"),
                    scroll: 0,
                    file: format!("tinker-invites-{}", s(batch, "id")),
                });
                self.fail(format!("batch #{} made, but {e}", s(batch, "id")));
            }
        }
        self.loaded = [false; TABS.len()];
        self.reload();
        Ok(())
    }

    fn backups_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char('n') => self.apply(cmd(&["backups", "create"], "backup made")),
            KeyCode::Char('e') => self.export(),
            KeyCode::Char('p') => {
                self.modal = Some(Modal::Form {
                    title: "Keep only the newest backups".into(),
                    fields: vec![Field::text("keep", "how many to keep").with("20")],
                    focus: 0,
                    submit: Submit::Prune,
                    error: None,
                })
            }
            KeyCode::Enter => {
                if let Some(b) = self.lists[BACKUPS].selected() {
                    let path = s(b, "path");
                    let data = self.cli.data_shown();
                    self.modal = Some(Modal::Detail {
                        title: s(b, "name"),
                        text: format!(
                            "{path}\n{} made {}\n\nTo go back to it (it undoes every change made since, libraries too):\n\n  sudo systemctl stop {SERVICE}\n  sudo -u tenkts cp {path} {data}/tinker.sqlite\n  sudo -u tenkts rm -f {data}/tinker.sqlite-wal {data}/tinker.sqlite-shm\n  sudo systemctl start {SERVICE}\n",
                            bytes(b["bytes"].as_u64().unwrap_or(0)),
                            s(b, "at")
                        ),
                        scroll: 0,
                        file: "tinker-restore".into(),
                    });
                }
            }
            _ => {}
        }
    }

    /// Turn the capability under the cursor on or off for everyone, after asking.
    fn settings_key(&mut self, code: KeyCode) {
        let Some(c) = self.lists[SETTINGS].selected().cloned() else {
            return;
        };
        if c["key"] == MAIL_KEY {
            return self.mail_key(code, &c["mail"]);
        }
        if c["key"] == DEFAULT_ROLE_KEY {
            return self.default_role_key(code, &c);
        }
        if is_signin_row(&c) {
            return self.signin_key(code, &c["signin"]);
        }
        if is_clarifier_limit_row(&c) {
            return self.clarifier_limit_key(code, &c);
        }
        if !matches!(code, KeyCode::Enter | KeyCode::Char(' ' | 'o')) {
            return;
        }
        let (key, label) = (s(&c, "key"), s(&c, "label"));
        let word = if c["on"] == true { "off" } else { "on" };
        self.confirm(
            format!(
                "Turn {label} {word} for everyone on this server?\n\n{}\n\nOpen desktop apps follow when they next start.",
                s(&c, "about")
            ),
            cmd(
                &["capabilities", word, &key],
                format!("{label} is now {word} for everyone"),
            ),
        );
    }

    /// The New accounts' role row: Enter/e/o choose it, x clear.
    fn default_role_key(&mut self, code: KeyCode, c: &Value) {
        let role = s(c, "role");
        match code {
            KeyCode::Enter | KeyCode::Char('e' | 'o' | ' ') => {
                let at = ROLES.iter().position(|r| *r == role).unwrap_or(3);
                self.modal = Some(Modal::Pick {
                    title: "Role of new accounts (the very first one is always an administrator)"
                        .into(),
                    options: ROLES.iter().map(|r| r.to_string()).collect(),
                    at,
                    what: PickFor::DefaultRole,
                });
            }
            KeyCode::Char('x') if c["on"] == true => self.confirm(
                format!(
                    "Forget the role of new accounts set here ({role})?

The server's TENKTS_SERVER_DEFAULT_ROLE, else user, applies again. Accounts already made keep their role."
                ),
                cmd(&["default-role", "clear"], "the role of new accounts is forgotten"),
            ),
            _ => {}
        }
    }

    /// A clarifier calls row (a minute, a day): Enter/e change, x back to the usual.
    fn clarifier_limit_key(&mut self, code: KeyCode, c: &Value) {
        let (which, label) = (s(c, "limit"), s(c, "label"));
        let usual = c["usual"].as_u64().unwrap_or(0);
        match code {
            KeyCode::Enter | KeyCode::Char('e') => {
                let now = c["value"]
                    .as_u64()
                    .map(|n| n.to_string())
                    .unwrap_or_default();
                self.modal = Some(Modal::Form {
                    title: format!(
                        "{label}: how many one person may make before being told to wait"
                    ),
                    fields: vec![Field::text(
                        "calls",
                        format!("a whole number; 0: no limit; the usual is {usual}"),
                    )
                    .with(&now)],
                    focus: 0,
                    submit: Submit::ClarifierLimit(which),
                    error: None,
                });
            }
            KeyCode::Char('x') if c["on"] == true => self.confirm(
                format!(
                    "Go back to the usual {label} ({usual})?\n\nIt applies from the next call."
                ),
                cmd(
                    &["clarifier-logins", "set-limit", &which, "default"],
                    format!("{label}: back to the usual {usual}"),
                ),
            ),
            _ => {}
        }
    }

    /// A Sign in with Google / GitHub / Apple row: e/Enter change, x clear.
    fn signin_key(&mut self, code: KeyCode, p: &Value) {
        let name = s(p, "provider");
        let set = !p["set"].is_null();
        let label = provider_label(&name);
        match code {
            KeyCode::Enter | KeyCode::Char('e') => {
                let kept = |what: &str| {
                    if p["secret_set"] == true {
                        "empty keeps the one set".to_string()
                    } else {
                        what.to_string()
                    }
                };
                let callback = format!("TENKTS_SERVER_PUBLIC_URL/v1/auth/callback/{name}");
                let fields = if name == "apple" {
                    vec![
                        Field::text("services id", "the client ID, e.g. com.example.tinker.signin")
                            .with(&s(p, "client_id")),
                        Field::text("team id", "top right of the Apple developer page").with(&s(p, "team_id")),
                        Field::text("key id", "the Sign in with Apple key's ID").with(&s(p, "key_id")),
                        Field::text("key file", kept("the .p8 file on this machine, e.g. ~/AuthKey_ABC123.p8")),
                    ]
                } else {
                    vec![
                        Field::text("client id", "from the provider's console").with(&s(p, "client_id")),
                        Field::secret("client secret", kept("from the provider's console")),
                    ]
                };
                self.modal = Some(Modal::Form {
                    title: format!("{label}: register {callback} with it"),
                    fields,
                    focus: 0,
                    submit: Submit::Signin(name),
                    error: None,
                });
            }
            KeyCode::Char('x') if set => self.confirm(
                format!(
                    "Forget the {label} sign-in set here?\n\nThe server's TENKTS_SERVER_{}_* apply again; without them the button is greyed out in the apps. Accounts made with it stay.",
                    name.to_uppercase()
                ),
                cmd(&["signin", "clear", &name], format!("the {label} sign-in is forgotten")),
            ),
            _ => {}
        }
    }

    /// The Email (SMTP) row: e/Enter change, t send a test, x clear.
    fn mail_key(&mut self, code: KeyCode, m: &Value) {
        match code {
            KeyCode::Enter | KeyCode::Char('e') => {
                let port = m["port"].as_u64().map(|p| p.to_string()).unwrap_or_default();
                let limit = m["daily_limit"].as_i64().map(|n| n.to_string()).unwrap_or_default();
                let security = m["security"].as_str().unwrap_or("starttls");
                let kept = if m["password_set"] == true {
                    "empty keeps the one set"
                } else {
                    "with the user; empty for a relay that needs none"
                };
                self.modal = Some(Modal::Form {
                    title: "The SMTP server that sends email (confirmation links, Send by email)".into(),
                    fields: vec![
                        Field::text("host", "e.g. smtp.example.com").with(&s(m, "host")),
                        Field::choice("security", &SECURITY, security),
                        Field::text("port", "empty: 587, 465 or 25 to match").with(&port),
                        Field::text("user", "empty for a relay that needs no sign-in").with(&s(m, "user")),
                        Field::secret("password", kept),
                        Field::text("from", "e.g. Tinker <no-reply@example.com>").with(&s(m, "from")),
                        Field::text("daily limit", "emails one account may send a day; empty: 50").with(&limit),
                    ],
                    focus: 0,
                    submit: Submit::Mail,
                    error: None,
                });
            }
            KeyCode::Char('t') if m.is_object() => {
                self.modal = Some(Modal::Form {
                    title: format!("Send a test message through {}", s(m, "host")),
                    fields: vec![Field::text("to", "an address you can read")],
                    focus: 0,
                    submit: Submit::MailTest,
                    error: None,
                });
            }
            KeyCode::Char('t') => self.fail("set the mail settings first (e or Enter)"),
            KeyCode::Char('x') if m.is_object() => self.confirm(
                format!(
                    "Forget the mail settings ({})?\n\nThe server's TENKTS_SERVER_SMTP_* apply again; without them it sends no email, and people confirm no addresses by mail.",
                    s(m, "host")
                ),
                cmd(&["mail", "clear"], "the mail settings are forgotten"),
            ),
            _ => {}
        }
    }

    /// A copy of the database to take away, in /tmp. Run as an administrator
    /// (`--as`), the file is made by this program, so it is yours and scp or
    /// FileZilla can fetch it; run as the service account, it is that
    /// account's, and this says how to get one that is yours.
    fn export(&mut self) {
        let warning = "It holds everything (libraries, password hashes, sealed API keys): delete it when done.";
        if self.cli.run_as.is_some() {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let dest = std::env::temp_dir().join(format!("tinker-{secs}.sqlite"));
            match self.cli.export_to(&dest) {
                Ok(size) => {
                    let path = dest.display().to_string();
                    self.loaded[AUDIT] = false;
                    self.modal = Some(Modal::Message {
                        title: "Copy of the database".into(),
                        text: format!(
                            "{path}\n{}, yours and readable by you only: download it with FileZilla or\n  scp <server>:{path} .\n\n{warning}",
                            bytes(size)
                        ),
                    });
                    self.say(format!("copy of the database: {path}"));
                }
                Err(e) => self.fail(e),
            }
            return;
        }
        match self.run(&["backups", "export"]) {
            Ok(v) => {
                let path = s(&v, "export");
                self.loaded[AUDIT] = false;
                self.modal = Some(Modal::Message {
                    title: "Copy of the database".into(),
                    text: format!(
                        "{path}\n{}, readable by {} only: your own login (scp, FileZilla) cannot read it.\n\nFor a copy that is yours, run tinker-tui with run-tui-admin.sh and press e, or in a shell:\n  sudo -u tenkts tinker-cli backups export --to - > /tmp/tinker.sqlite\n\n{warning}",
                        bytes(v["bytes"].as_u64().unwrap_or(0)),
                        std::env::var("USER").unwrap_or_else(|_| "this account".into())
                    ),
                });
                self.say(format!("copy of the database: {path}"));
            }
            Err(e) => self.fail(e),
        }
    }

    /// Save `text` to the temporary folder, for `scp` or `cat`.
    fn save(&mut self, stem: &str, text: &str) {
        let path = std::env::temp_dir().join(format!("{stem}.md"));
        match std::fs::write(&path, text) {
            Ok(()) => self.say(format!("saved to {}", path.display())),
            Err(e) => self.fail(format!("cannot write {}: {e}", path.display())),
        }
    }

    // ------------------------------------------------------------ modal keys

    /// The modal after `k`; `None` closes it.
    fn modal_key(&mut self, m: Modal, k: KeyEvent) -> Option<Modal> {
        let code = k.code;
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match m {
            Modal::Help | Modal::Message { .. } => match code {
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') | KeyCode::Char('?') => None,
                _ => Some(m),
            },
            Modal::Confirm { text, cmd } => match code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    self.apply(cmd);
                    None
                }
                KeyCode::Char('n') | KeyCode::Esc | KeyCode::Char('q') => {
                    self.say("nothing changed");
                    None
                }
                _ => Some(Modal::Confirm { text, cmd }),
            },
            Modal::TypeToConfirm {
                text,
                expect,
                mut input,
                cmd,
            } => match code {
                KeyCode::Esc => {
                    self.say("nothing changed");
                    None
                }
                KeyCode::Enter if input.trim().eq_ignore_ascii_case(&expect) => {
                    self.apply(cmd);
                    None
                }
                _ => {
                    edit(&mut input, code, ctrl);
                    Some(Modal::TypeToConfirm {
                        text,
                        expect,
                        input,
                        cmd,
                    })
                }
            },
            Modal::Search { mut input } => match code {
                KeyCode::Esc => None,
                KeyCode::Enter => {
                    self.searches[self.tab] = input.trim().to_string();
                    self.lists[self.tab].state.select(Some(0));
                    self.reload();
                    None
                }
                _ => {
                    edit(&mut input, code, ctrl);
                    Some(Modal::Search { input })
                }
            },
            Modal::Pick {
                title,
                options,
                mut at,
                what,
            } => match code {
                KeyCode::Esc | KeyCode::Char('q') => None,
                KeyCode::Up | KeyCode::Char('k') => {
                    at = at.saturating_sub(1);
                    Some(Modal::Pick {
                        title,
                        options,
                        at,
                        what,
                    })
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    at = (at + 1).min(options.len().saturating_sub(1));
                    Some(Modal::Pick {
                        title,
                        options,
                        at,
                        what,
                    })
                }
                KeyCode::Enter => {
                    let choice = options[at].clone();
                    let change = match what {
                        PickFor::Page(handle, names) => {
                            let name = names[at].clone();
                            self.confirm(
                                format!(
                                    "Unpublish {handle}/{name}?\n\nThe page goes offline at once (the site may keep showing it for up to 30 seconds). The owner's app stays in their library and they can publish it again."
                                ),
                                cmd(
                                    &["pages", "take-down", &handle, &name],
                                    format!("{handle}/{name} unpublished"),
                                ),
                            );
                            return None;
                        }
                        PickFor::Role(email) => cmd(
                            &["users", "set-role", &email, &choice],
                            format!("{email} is now {choice}"),
                        ),
                        PickFor::DefaultRole => {
                            let warn = if choice == "administrator" || choice == "power-user" {
                                "

Anyone who signs up gets the Tools menu"
                                    .to_string()
                                    + if choice == "administrator" {
                                        ", the Model menu and the system prompts."
                                    } else {
                                        "."
                                    }
                            } else {
                                String::new()
                            };
                            self.confirm(
                                format!(
                                    "Make new accounts {choice}?

The very first account on the server is always an administrator; this is the role of every account made after it (signing up with a password, Google, GitHub or Apple, or added here). Accounts already made keep theirs.{warn}"
                                ),
                                cmd(
                                    &["default-role", "set", &choice],
                                    format!("new accounts are now {choice}"),
                                ),
                            );
                            return None;
                        }
                        PickFor::Model(email) => cmd(
                            &["model-logins", "assign", &email, &choice],
                            format!("{email} now uses {choice}"),
                        ),
                        PickFor::Jev(email) => cmd(
                            &["clarifier-logins", "assign", &email, &choice],
                            format!("{email} now uses the class. model {choice}"),
                        ),
                        PickFor::Default => {
                            // The option reads "name  (provider, model)".
                            let name = choice.split("  (").next().unwrap_or(&choice);
                            cmd(
                                &["model-logins", "set-default", name],
                                format!("{name} is now the default model login"),
                            )
                        }
                        PickFor::Provider(keys) => {
                            let provider = keys[at].clone();
                            self.connect_form(Connection {
                                name: self.free_name(&provider),
                                provider,
                                base_url: String::new(),
                                api_key: String::new(),
                                was: None,
                            });
                            return None;
                        }
                        PickFor::Release { stop, platforms } => {
                            let p = platforms[at].clone();
                            if stop {
                                self.release_stop(&p);
                            } else {
                                self.release_form(&p);
                            }
                            return None;
                        }
                    };
                    self.apply(change);
                    None
                }
                _ => Some(Modal::Pick {
                    title,
                    options,
                    at,
                    what,
                }),
            },
            Modal::Models {
                title,
                note,
                models,
                mut filter,
                mut at,
                then,
            } => {
                let n = shown_models(&models, &filter).len();
                match code {
                    KeyCode::Esc => {
                        // Back to the connection, to fix a key or an address.
                        if let Then::Save(c) = then {
                            self.connect_form(c);
                        }
                        return None;
                    }
                    KeyCode::Enter | KeyCode::Tab => {
                        let typed = filter.trim().to_string();
                        let picked = shown_models(&models, &filter).get(at).map(|m| m.0.clone());
                        // Tab, or nothing listed matches: what was typed is the id.
                        let model = match picked {
                            Some(id) if code == KeyCode::Enter => Some(id),
                            _ if !typed.is_empty() => Some(typed),
                            other => other,
                        };
                        if let Some(model) = model {
                            self.chosen(then, model);
                            return None;
                        }
                    }
                    KeyCode::Down => at = (at + 1).min(n.saturating_sub(1)),
                    KeyCode::Up => at = at.saturating_sub(1),
                    KeyCode::PageDown => at = (at + 10).min(n.saturating_sub(1)),
                    KeyCode::PageUp => at = at.saturating_sub(10),
                    _ => {
                        edit(&mut filter, code, ctrl);
                        at = 0;
                    }
                }
                Some(Modal::Models {
                    title,
                    note,
                    models,
                    filter,
                    at,
                    then,
                })
            }
            Modal::Detail {
                title,
                text,
                mut scroll,
                file,
            } => {
                match code {
                    KeyCode::Esc | KeyCode::Char('q') | KeyCode::Enter => return None,
                    KeyCode::Down | KeyCode::Char('j') => scroll = scroll.saturating_add(1),
                    KeyCode::Up | KeyCode::Char('k') => scroll = scroll.saturating_sub(1),
                    KeyCode::PageDown | KeyCode::Char(' ') => scroll = scroll.saturating_add(20),
                    KeyCode::PageUp => scroll = scroll.saturating_sub(20),
                    KeyCode::Home | KeyCode::Char('g') => scroll = 0,
                    KeyCode::End | KeyCode::Char('G') => scroll = u16::MAX,
                    KeyCode::Char('c') => {
                        self.copy = Some(text.clone());
                        self.say("copied to the clipboard");
                    }
                    KeyCode::Char('v') => self.plain = Some(text.clone()),
                    KeyCode::Char('w') => self.save(&file, &text),
                    // A call on the Prompts tab: block the person who made it.
                    KeyCode::Char('b') if self.tab == PROMPTS => {
                        if let Some(email) = self.lists[PROMPTS].selected().map(|r| s(r, "email")) {
                            self.block_from_call(email);
                            return None;
                        }
                    }
                    _ => {}
                }
                Some(Modal::Detail {
                    title,
                    text,
                    scroll,
                    file,
                })
            }
            Modal::Form {
                title,
                mut fields,
                mut focus,
                submit,
                error,
            } => {
                let mut error = error;
                match code {
                    KeyCode::Esc => return None,
                    KeyCode::Tab | KeyCode::Down => focus = (focus + 1) % fields.len(),
                    KeyCode::BackTab | KeyCode::Up => {
                        focus = (focus + fields.len() - 1) % fields.len()
                    }
                    KeyCode::Enter => {
                        let done = match &submit {
                            Submit::Connect(c) => self.connect(c.clone(), &fields),
                            Submit::Window(then, model) => parse_window(&fields[0].value)
                                .map(|w| self.chosen_with(then.clone(), model.clone(), w)),
                            Submit::BillingPeriod => self.set_billing_period(&fields),
                            Submit::Invites => self.new_invites(&fields),
                            _ => self.form_cmd(&submit, &fields).map(|c| self.apply(c)),
                        };
                        match done {
                            Ok(()) => return None,
                            Err(e) => error = Some(e),
                        }
                    }
                    KeyCode::Char('g') if ctrl && fields[focus].secret => {
                        let p = new_password();
                        for f in fields.iter_mut().filter(|f| f.secret) {
                            f.value = p.clone();
                            f.shown = true;
                        }
                        error = Some("a new password; note it down before you press Enter".into());
                    }
                    KeyCode::Char('r') if ctrl => {
                        for f in fields.iter_mut().filter(|f| f.secret) {
                            f.shown = !f.shown;
                        }
                    }
                    KeyCode::Left | KeyCode::Right if !fields[focus].choices.is_empty() => {
                        let f = &mut fields[focus];
                        let n = f.choices.len();
                        let at = f.choices.iter().position(|c| *c == f.value).unwrap_or(0);
                        let at = if code == KeyCode::Right {
                            (at + 1) % n
                        } else {
                            (at + n - 1) % n
                        };
                        f.value = f.choices[at].clone();
                    }
                    _ if fields[focus].choices.is_empty() => {
                        edit(&mut fields[focus].value, code, ctrl)
                    }
                    _ => {}
                }
                Some(Modal::Form {
                    title,
                    fields,
                    focus,
                    submit,
                    error,
                })
            }
        }
    }

    fn form_cmd(&self, submit: &Submit, fields: &[Field]) -> Result<Cmd, String> {
        let v = |i: usize| fields[i].value.trim().to_string();
        let password = |i: usize| -> Result<String, String> {
            let p = fields[i].value.clone();
            let n = p.chars().count();
            if !(10..=200).contains(&n) {
                return Err("the password needs 10 to 200 characters".into());
            }
            if p != fields[i + 1].value {
                return Err("the two passwords differ".into());
            }
            Ok(p)
        };
        match submit {
            Submit::AddUser => {
                let email = v(0).to_lowercase();
                if !email.contains('@') {
                    return Err("an email address, please".into());
                }
                let p = password(2)?;
                let mut args = vec!["users", "add", &email, "-", "--role"];
                let role = v(4);
                args.push(&role);
                let name = v(1);
                if name.is_empty() {
                    return Err("a name, please".into());
                }
                args.extend(["--name", &name]);
                Ok(Cmd {
                    stdin: Some(p),
                    ..cmd(&args, format!("{email} added as {role}"))
                })
            }
            Submit::SetPassword(email) => Ok(Cmd {
                stdin: Some(password(0)?),
                ..cmd(
                    &["users", "set-password", email, "-"],
                    format!("password changed for {email}; they are signed out everywhere"),
                )
            }),
            Submit::Connect(_) => Err("connect first".into()),
            Submit::BillingPeriod => Err("nothing to change".into()),
            Submit::PaddleSetup { packs } => paddle_setup_cmd(fields, *packs),
            Submit::Invites => Err("made apart, to write the codes down".into()),
            Submit::Window(..) => Err("choose the model first".into()),
            Submit::Credit(email) => {
                let (dollars, notes) = (v(0), v(1));
                let amount = usd(&dollars).ok_or("an amount in dollars, like 20 or -5.50")?;
                if amount
                    .trim_start_matches('-')
                    .chars()
                    .all(|c| matches!(c, '0' | '.'))
                {
                    return Err("an amount other than zero".into());
                }
                let mut args = vec!["billing", "credit", email, &amount];
                if !notes.is_empty() {
                    args.extend(["--notes", &notes]);
                }
                let done = match amount.strip_prefix('-') {
                    Some(taken) => format!("${taken} taken from the credit of {email}"),
                    None => format!("${amount} added to the credit of {email}"),
                };
                Ok(cmd(&args, done))
            }
            Submit::CreditAll => {
                let (dollars, notes) = (v(0), v(1));
                let amount = usd(&dollars)
                    .filter(|a| !a.starts_with('-') && a.chars().any(|c| matches!(c, '1'..='9')))
                    .ok_or("an amount in dollars above zero, like 5 or 2.50")?;
                let mut args = vec!["billing", "credit-all", &amount];
                if !notes.is_empty() {
                    args.extend(["--notes", &notes]);
                }
                Ok(cmd(
                    &args,
                    format!("${amount} added to the credit of every account"),
                ))
            }
            Submit::Price => {
                let model = v(0);
                if model.is_empty() {
                    return Err("the model's id".into());
                }
                let login = v(1);
                let rate = |i: usize, what: &str| {
                    usd(&v(i)).filter(|a| !a.starts_with('-')).ok_or(format!(
                        "the {what} price in dollars per million tokens, like 2.50"
                    ))
                };
                let (input, output) = (rate(2, "input")?, rate(3, "output")?);
                let (read, write) = (rate(4, "cache read")?, rate(5, "cache write")?);
                let mut args = vec!["billing", "set-price", &model];
                if !login.is_empty() {
                    args.extend(["--login", &login]);
                }
                args.extend([
                    "--input",
                    &input,
                    "--output",
                    &output,
                    "--cache-read",
                    &read,
                    "--cache-write",
                    &write,
                ]);
                let on = if login.is_empty() {
                    String::new()
                } else {
                    format!(" on {login}")
                };
                Ok(cmd(
                    &args,
                    format!("{model} has a new price{on}, from now on"),
                ))
            }
            Submit::SetKey(name) => {
                let key = v(0);
                if key.is_empty() {
                    return Err("type or paste the key".into());
                }
                Ok(Cmd {
                    stdin: Some(key),
                    ..cmd(
                        &["model-logins", "edit", name, "--api-key", "-"],
                        format!("new API key saved for {name}"),
                    )
                })
            }
            Submit::SetJevKey(name) => {
                let key = v(0);
                if key.is_empty() {
                    return Err("type or paste the key".into());
                }
                Ok(Cmd {
                    stdin: Some(key),
                    ..cmd(
                        &["clarifier-logins", "edit", name, "--api-key", "-"],
                        format!("new API key saved for {name}"),
                    )
                })
            }
            Submit::Release(platform) => {
                let (version, url, minimum, notes) = (v(0), v(1), v(2), v(3));
                if version.is_empty() {
                    return Err("the version, e.g. 0.5.0".into());
                }
                if !url.starts_with("https://") {
                    return Err("the download page must be an https:// address".into());
                }
                let mut args = vec![
                    "release",
                    "set",
                    &version,
                    "--url",
                    &url,
                    "--minimum",
                    &minimum,
                ];
                if !notes.is_empty() {
                    args.extend(["--notes", &notes]);
                }
                // Without --platform, the desktop's, as tinker-cli did before phones had releases.
                if platform != "desktop" {
                    args.extend(["--platform", platform]);
                }
                let what = match platform.as_str() {
                    "desktop" => String::new(),
                    p => format!("{p} "),
                };
                Ok(cmd(
                    &args,
                    format!("{what}release {version} announced: older copies are asked to update"),
                ))
            }
            Submit::ClarifierLimit(which) => {
                let n: u64 = v(0)
                    .parse()
                    .map_err(|_| "a whole number of calls; 0 for no limit".to_string())?;
                let n = n.to_string();
                let done = match n.as_str() {
                    "0" => format!("clarifier calls {which}: no limit, from the next call"),
                    _ => format!("clarifier calls {which}: at most {n}, from the next call"),
                };
                Ok(cmd(&["clarifier-logins", "set-limit", which, &n], done))
            }
            Submit::UploadLimit => {
                let mb: f64 = v(0)
                    .parse()
                    .map_err(|_| "the megabytes, as a number".to_string())?;
                if !(mb > 0.0 && mb <= 25.0) {
                    return Err("above 0 and at most 25".into());
                }
                let mb = mb.to_string();
                Ok(cmd(
                    &["upload-limit", "set", &mb],
                    format!("people may now add files up to {mb} MB"),
                ))
            }
            Submit::Mail => {
                let (host, security, port, user, from, limit) =
                    (v(0), v(1), v(2), v(3), v(5), v(6));
                if host.is_empty() {
                    return Err("the SMTP server's host name, e.g. smtp.example.com".into());
                }
                if !from.contains('@') {
                    return Err(
                        "the address the email comes from, e.g. Tinker <no-reply@example.com>"
                            .into(),
                    );
                }
                let mut args = vec![
                    "mail",
                    "set",
                    "--host",
                    &host,
                    "--security",
                    &security,
                    "--from",
                    &from,
                ];
                if !port.is_empty() {
                    args.extend(["--port", &port]);
                }
                if !limit.is_empty() {
                    args.extend(["--daily-limit", &limit]);
                }
                let password = fields[4].value.clone();
                let stdin = if user.is_empty() {
                    // No sign-in: forget a password set before.
                    args.extend(["--password", ""]);
                    None
                } else {
                    args.extend(["--smtp-user", &user]);
                    if password.is_empty() {
                        None
                    } else {
                        args.extend(["--password", "-"]);
                        Some(password)
                    }
                };
                Ok(Cmd {
                    stdin,
                    ..cmd(
                        &args,
                        format!("email now goes through {host}; t sends a test"),
                    )
                })
            }
            Submit::Signin(name) => {
                let label = provider_label(name);
                let id = v(0);
                if id.is_empty() {
                    return Err(if name == "apple" {
                        "the Services ID, e.g. com.example.tinker.signin".into()
                    } else {
                        format!("the {label} client ID")
                    });
                }
                let mut args = vec!["signin", "set", name.as_str(), "--client-id", &id];
                let apple = name == "apple";
                // Apple's form has four fields, Google's and GitHub's two.
                let (team, key_id) = if apple {
                    (v(1), v(2))
                } else {
                    Default::default()
                };
                let secret = if apple {
                    if team.is_empty() || key_id.is_empty() {
                        return Err("the team ID and the key ID too".into());
                    }
                    args.extend(["--team-id", &team, "--key-id", &key_id]);
                    // Read here, by whoever runs the TUI (you with run-tui-admin.sh), and sent on stdin.
                    let path = v(3);
                    if path.is_empty() {
                        None
                    } else {
                        let path = match path.strip_prefix("~/") {
                            Some(rest) => {
                                format!("{}/{rest}", std::env::var("HOME").unwrap_or_default())
                            }
                            None => path,
                        };
                        let key = std::fs::read_to_string(&path)
                            .map_err(|e| format!("cannot read {path}: {e}"))?;
                        args.extend(["--key", "-"]);
                        Some(key)
                    }
                } else {
                    let secret = fields[1].value.trim().to_string();
                    if secret.is_empty() {
                        None
                    } else {
                        args.extend(["--client-secret", "-"]);
                        Some(secret)
                    }
                };
                Ok(Cmd {
                    stdin: secret,
                    ..cmd(&args, format!("people can now sign in with {label}"))
                })
            }
            Submit::MailTest => {
                let to = v(0);
                if !to.contains('@') {
                    return Err("an email address, please".into());
                }
                Ok(cmd(
                    &["mail", "test", &to],
                    format!("sent a test message to {to}"),
                ))
            }
            Submit::Prune => {
                let keep: usize = v(0)
                    .parse()
                    .map_err(|_| "how many to keep, as a number".to_string())?;
                let keep = keep.to_string();
                Ok(cmd(
                    &["backups", "prune", "--keep", &keep],
                    format!("pruned to the newest {keep} backups"),
                ))
            }
        }
    }
}

/// An amount as tinker-cli reads it: whole millionths of a dollar at most. Without
/// any dollar sign, and `None` when it is not an amount.
fn usd(text: &str) -> Option<String> {
    let t = text.trim().replacen('$', "", 1);
    let digits = t.strip_prefix('-').unwrap_or(&t);
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    let good = !(whole.is_empty() && part.is_empty())
        && part.len() <= 6
        && whole
            .chars()
            .chain(part.chars())
            .all(|c| c.is_ascii_digit());
    good.then_some(t)
}

/// The Paddle setup form, filled in from `billing paddle`, `billing packs` and
/// `billing plans`: the settings, at least three pack lines and at least three plan lines
/// (six of each at most), as `billing pack-set` and `billing plan-set` take them.
fn paddle_setup_modal(paddle: &Value, packs: &Value, plans: &Value) -> Modal {
    let setting = |key: &str| {
        paddle["settings"]
            .as_array()
            .and_then(|l| l.iter().find(|row| row["setting"] == key))
            .map(|row| s(row, "value"))
            .unwrap_or_default()
    };
    let kept = |key: &str, what: &str| match setting(key) {
        v if v.is_empty() => format!("{what}; not set yet"),
        v => format!("empty keeps the one set ({v}); {what}"),
    };
    let dollars = |v: &Value, key: &str| s(v, key).trim_start_matches('$').to_string();
    let environment = match setting("environment") {
        e if e == "live" => "live".to_string(),
        _ => "sandbox".to_string(),
    };
    let mut fields = vec![
        Field::choice("paddle", &["sandbox", "live"], &environment),
        Field::secret(
            "api key",
            kept("api-key", "Developer tools > Authentication"),
        ),
        Field::secret(
            "webhook",
            kept(
                "webhook-secret",
                "the notification destination's pdl_ntfset_… secret",
            ),
        ),
        Field::text("token", "the client-side token: test_… in the sandbox")
            .with(&setting("client-token")),
        Field::text(
            "checkout",
            "the default payment link, e.g. https://store.tinker.click/pay",
        )
        .with(&setting("checkout-url")),
    ];
    let rows = |v: &Value, key: &str| v[key].as_array().cloned().unwrap_or_default();
    let (packs, plans) = (rows(packs, "packs"), rows(plans, "plans"));
    const PACK_LABELS: [&str; 6] = ["pack 1", "pack 2", "pack 3", "pack 4", "pack 5", "pack 6"];
    const PLAN_LABELS: [&str; 6] = ["plan 1", "plan 2", "plan 3", "plan 4", "plan 5", "plan 6"];
    let pack_lines = packs.len().clamp(3, PACK_LABELS.len());
    for (i, label) in PACK_LABELS.iter().enumerate().take(pack_lines) {
        let line = packs.get(i).map_or(String::new(), |p| {
            format!(
                "{} {} {} {}",
                s(p, "key"),
                s(p, "price_id"),
                dollars(p, "credit"),
                s(p, "name")
            )
        });
        fields.push(
            Field::text(
                label,
                "key pri_… dollars [name], e.g. usd-10 pri_01… 10 $10; empty: none",
            )
            .with(line.trim()),
        );
    }
    for (i, label) in PLAN_LABELS
        .iter()
        .enumerate()
        .take(plans.len().clamp(3, PLAN_LABELS.len()))
    {
        let line = plans.get(i).map_or(String::new(), |p| {
            let login = match s(p, "model_login") {
                l if l.is_empty() => "-".to_string(),
                l => l,
            };
            format!(
                "{} {} {} {login} {}",
                s(p, "key"),
                s(p, "price_id"),
                dollars(p, "monthly_credit"),
                s(p, "name")
            )
        });
        fields.push(
            Field::text(
                label,
                "key pri_… $/month login|- [name], e.g. plus pri_01… 30 - Plus",
            )
            .with(line.trim()),
        );
    }
    Modal::Form {
        title: "Set up Paddle: settings, credit packs and plans".into(),
        fields,
        focus: 0,
        submit: Submit::PaddleSetup { packs: pack_lines },
        error: None,
    }
}

/// `billing setup -` from the Paddle setup form: the settings (an empty secret keeps the
/// one set), then `packs` lines of packs (`key pri_… dollars [name]`) and lines of plans
/// (`key pri_… monthly-dollars model-login|- [name]`). Empty lines are left out; the packs
/// and plans written replace every one on sale.
fn paddle_setup_cmd(fields: &[Field], packs: usize) -> Result<Cmd, String> {
    let v = |i: usize| fields[i].value.trim().to_string();
    let mut setup = serde_json::Map::new();
    setup.insert("environment".into(), v(0).into());
    for (i, key) in [(1, "api_key"), (2, "webhook_secret")] {
        if !v(i).is_empty() {
            setup.insert(key.into(), v(i).into());
        }
    }
    setup.insert("client_token".into(), v(3).into());
    setup.insert("checkout_url".into(), v(4).into());
    let (mut pack_list, mut plan_list) = (Vec::new(), Vec::new());
    for (n, f) in fields[5..].iter().enumerate() {
        let line = f.value.trim();
        if line.is_empty() {
            continue;
        }
        let is_pack = n < packs;
        let mut words = line.split_whitespace();
        let (key, price, money) = (words.next(), words.next(), words.next());
        let (Some(key), Some(price), Some(money)) = (key, price, money) else {
            return Err(format!(
                "{}: {}",
                f.label,
                if is_pack {
                    "key, price id and dollars, e.g. usd-10 pri_01… 10 $10"
                } else {
                    "key, price id, monthly dollars and model login (- for the default), e.g. plus pri_01… 30 - Plus"
                }
            ));
        };
        let amount = usd(money).filter(|a| !a.starts_with('-')).ok_or_else(|| {
            format!(
                "{}: \"{money}\" is not an amount in dollars, like 10 or 2.50",
                f.label
            )
        })?;
        if is_pack {
            let name = words.collect::<Vec<_>>().join(" ");
            pack_list.push(serde_json::json!({ "key": key, "price_id": price, "credit": amount, "name": name }));
        } else {
            let login = words.next().ok_or_else(|| {
                format!(
                    "{}: the model login after the dollars, or - for the server's default",
                    f.label
                )
            })?;
            let name = words.collect::<Vec<_>>().join(" ");
            plan_list.push(serde_json::json!({
                "key": key, "price_id": price, "monthly_credit": amount,
                "model_login": if login == "-" { "" } else { login }, "name": name,
            }));
        }
    }
    let said = format!(
        "Paddle set up: {} packs and {} plans on sale; the Paddle settings saved",
        pack_list.len(),
        plan_list.len()
    );
    setup.insert("packs".into(), pack_list.into());
    setup.insert("plans".into(), plan_list.into());
    Ok(Cmd {
        stdin: Some(Value::Object(setup).to_string()),
        ..cmd(&["billing", "setup", "-"], said)
    })
}

/// What `invites new` takes, from the new-batch form: name, the account they
/// are for, codes, days, credit.
fn invites_args(fields: &[Field]) -> Result<Vec<String>, String> {
    let v = |i: usize| fields[i].value.trim().to_string();
    let (name, owner) = (v(0), v(1));
    if name.is_empty() && owner.is_empty() {
        return Err("a name, to tell the batch apart later, or the account they are for".into());
    }
    if name.chars().count() > 100 {
        return Err("a name of at most 100 characters".into());
    }
    if !owner.is_empty() && (!owner.contains('@') || owner.contains(char::is_whitespace)) {
        return Err("the account they are for: its address, like ann@example.com".into());
    }
    let count: u32 = v(2)
        .parse()
        .ok()
        .filter(|n| (1..=1000).contains(n))
        .ok_or("how many codes: 1 to 1000")?;
    let days: u32 = v(3)
        .parse()
        .ok()
        .filter(|n| (1..=3650).contains(n))
        .ok_or("how many days they work: 1 to 3650")?;
    let credit = usd(&v(4))
        .filter(|a| !a.starts_with('-'))
        .ok_or("the credit in dollars, like 100 or 12.50")?;
    let (count, days) = (count.to_string(), days.to_string());
    let mut args = vec!["invites", "new"];
    if !name.is_empty() {
        args.extend(["--name", &name]);
    }
    if !owner.is_empty() {
        args.extend(["--user", &owner]);
    }
    args.extend(["--count", &count, "--days", &days, "--credit", &credit]);
    Ok(cmd(&args, "").args)
}

/// The name of a new batch's file: `tinker-invites-<name>-<secs>.txt`, and for an
/// account's batch `...-<secs>-<its address>.txt` (without the name when that is
/// the address too).
fn invite_file_name(batch: &Value, secs: u64) -> String {
    let (name, owner) = (s(batch, "name"), s(batch, "owner"));
    if owner.is_empty() {
        return format!("tinker-invites-{}-{secs}.txt", slug(&name));
    }
    // Only what is safe in a file name anywhere: an address is mostly that already.
    let safe: String = owner
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "@._+-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.eq_ignore_ascii_case(&owner) {
        format!("tinker-invites-{secs}-{safe}.txt")
    } else {
        format!("tinker-invites-{}-{secs}-{safe}.txt", slug(&name))
    }
}

/// The file of a new batch, to hand out: a header that says what the codes
/// are, then one per line (as `tinker-cli invites new --to` writes it).
pub fn invite_file(batch: &Value, codes: &[String]) -> String {
    let expires = s(batch, "expires");
    let mut out = format!(
        "# TenKts invites: \"{}\", {} codes\n# Each code: a power-user account with ${} of model credit. It works once, when\n# creating an account, until {}.\n",
        s(batch, "name"),
        codes.len(),
        s(batch, "credit"),
        expires.get(..10).unwrap_or(&expires)
    );
    if let Some(o) = batch["owner"].as_str() {
        out.push_str(&format!("# For {o}, to pass on to friends.\n"));
    }
    for c in codes {
        out.push_str(c);
        out.push('\n');
    }
    out
}

/// A name as part of a file name: lower case letters and digits, `-` between.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out: String = out.trim_end_matches('-').chars().take(40).collect();
    match out.trim_end_matches('-') {
        "" => "batch".into(),
        t => t.into(),
    }
}

/// `text` into a new file at `dest`, readable by its owner only.
fn write_private(dest: &std::path::Path, text: &str) -> Result<(), String> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options
        .open(dest)
        .map_err(|e| format!("cannot make {}: {e}", dest.display()))?;
    std::io::Write::write_all(&mut file, text.as_bytes()).map_err(|e| {
        // Only what this made: half a file of codes helps no one.
        let _ = std::fs::remove_file(dest);
        format!("cannot write {}: {e}", dest.display())
    })
}

/// Where a batch stands: `until 2026-12-09`, `expired 2026-12-09` or `withdrawn`.
pub fn invite_state(b: &Value) -> String {
    let expires = s(b, "expires");
    let day = expires.get(..10).unwrap_or(&expires);
    if b["revoked"].is_string() {
        "withdrawn".into()
    } else if b["expired"] == true {
        format!("expired {day}")
    } else {
        format!("until {day}")
    }
}

/// `invites show`: the batch, then each code by its last four characters.
fn invite_codes_text(v: &Value) -> String {
    let b = &v["batch"];
    let mut text = format!(
        "batch      #{} \"{}\"\nused       {} of {}\ncredit     ${} each\nworks      {}\nmade       {} by {}\n",
        s(b, "id"),
        s(b, "name"),
        s(b, "used"),
        s(b, "codes"),
        s(b, "credit"),
        invite_state(b),
        short_at(&s(b, "created")),
        s(b, "created_by")
    );
    if let Some(o) = b["owner"].as_str() {
        text.push_str(&format!("for        {o}, to pass on\n"));
    }
    if let Some(at) = b["revoked"].as_str() {
        text.push_str(&format!("withdrawn  {}\n", short_at(at)));
    }
    text.push_str("\nThe codes, by their last four characters (only their owner has the rest):\n");
    for c in v["codes"].as_array().into_iter().flatten() {
        let what = if c["used"].is_string() {
            format!("used by {} on {}", s(c, "used_by"), short_at(&s(c, "used")))
        } else if c["revoked"].is_string() {
            "withdrawn".into()
        } else {
            "unused".into()
        };
        text.push_str(&format!("  …{}  {what}\n", s(c, "ends")));
    }
    text
}

/// `[{"id", "name"}]` as `(id, name)`s.
fn model_list(v: &Value) -> Vec<(String, String)> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = m["id"].as_str()?.to_string();
            let name = m["name"].as_str().unwrap_or(&id).to_string();
            Some((id, name))
        })
        .collect()
}

/// Whether version `a` is newer than `b` (`0.10.0` > `0.9.1`; a leading `v`
/// and anything after `-` are ignored).
fn newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> {
        v.trim()
            .trim_start_matches(['v', 'V'])
            .split(['-', '+'])
            .next()
            .unwrap_or("")
            .split('.')
            .map(|p| p.parse().unwrap_or(0))
            .collect()
    };
    let (a, b) = (parts(a), parts(b));
    (0..3)
        .map(|i| a.get(i).copied().unwrap_or(0))
        .cmp((0..3).map(|i| b.get(i).copied().unwrap_or(0)))
        == std::cmp::Ordering::Greater
}

/// A line of text being typed.
fn edit(text: &mut String, code: KeyCode, ctrl: bool) {
    match code {
        KeyCode::Backspace => {
            text.pop();
        }
        KeyCode::Char('u') if ctrl => text.clear(),
        KeyCode::Char('w') if ctrl => {
            let keep = text.trim_end().rfind(' ').map(|i| i + 1).unwrap_or(0);
            text.truncate(keep);
        }
        KeyCode::Char(c) if !ctrl => text.push(c),
        _ => {}
    }
}

/// 16 characters from the system's random source, without look-alikes.
fn new_password() -> String {
    const SET: &[u8] = b"abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut bytes = [0u8; 16];
    let random = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut bytes));
    if random.is_err() {
        // No /dev/urandom (Windows): the standard library's random hash keys.
        use std::hash::{BuildHasher, Hasher};
        for chunk in bytes.chunks_mut(8) {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u128(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0),
            );
            chunk.copy_from_slice(&h.finish().to_le_bytes()[..chunk.len()]);
        }
    }
    bytes
        .iter()
        .map(|b| SET[*b as usize % SET.len()] as char)
        .collect()
}

// ------------------------------------------------------------ text

/// A string field of a row ("" when missing).
pub fn s(v: &Value, key: &str) -> String {
    let v = if key.is_empty() { v } else { &v[key] };
    match v {
        Value::String(t) => t.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

pub fn or_dash(t: &str) -> String {
    if t.is_empty() {
        "-".into()
    } else {
        t.into()
    }
}

/// `2026-10-15T12:34:56Z` as `2026-10-15 12:34`.
pub fn short_at(at: &str) -> String {
    at.get(..16).unwrap_or(at).replace('T', " ")
}

pub fn bytes(n: u64) -> String {
    match n {
        n if n >= 1 << 30 => format!("{:.1} GB", n as f64 / (1u64 << 30) as f64),
        n if n >= 1 << 20 => format!("{:.1} MB", n as f64 / (1u64 << 20) as f64),
        n if n >= 1 << 10 => format!("{:.1} KB", n as f64 / 1024.0),
        n => format!("{n} bytes"),
    }
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

fn one_line(v: &Value) -> String {
    match v.as_object() {
        Some(o) => o
            .iter()
            .map(|(k, v)| format!("{k}={}", s(v, "")))
            .collect::<Vec<_>>()
            .join("  "),
        None => v.to_string(),
    }
}

fn theme_text(t: &Value) -> String {
    format!(
        "theme    {}
id       {}
owner    {} ({}){}
about    {}
",
        s(t, "name"),
        s(t, "id"),
        s(t, "owner"),
        or_dash(&s(t, "owner_name")),
        if t["blocked"] == true {
            ", blocked"
        } else {
            ""
        },
        or_dash(&s(t, "about")),
    )
}

fn handle_text(h: &Value) -> String {
    let mut text = format!(
        "handle   {}\nowner    {} ({}){}\npages    {}\n",
        s(h, "handle"),
        s(h, "owner"),
        or_dash(&s(h, "owner_name")),
        if h["blocked"] == true {
            ", blocked"
        } else {
            ""
        },
        h["page_count"]
    );
    for p in h["pages"].as_array().into_iter().flatten() {
        text.push_str(&format!(
            "\n  {}  \"{}\"  {}  {}",
            s(p, "name"),
            s(p, "title"),
            bytes(p["bytes"].as_u64().unwrap_or(0)),
            short_at(&s(p, "published"))
        ));
    }
    text.push('\n');
    text
}

/// The Jev logins in a line: `clarifier-logins list`'s `clarifier_logins`.
pub fn clarifier_text(logins: &[Value]) -> String {
    let Some(default) = logins.iter().find(|l| l["default"] == true) else {
        return "none: the coach's own rules (Class. Models tab, a adds one)".into();
    };
    let on = logins.iter().filter(|l| l["enabled"] == true).count();
    let model = s(default, "model");
    format!(
        "{} ({on} on) - default {} ({})",
        logins.len(),
        s(default, "name"),
        if model.is_empty() {
            "jev-latest"
        } else {
            &model
        }
    )
}

/// The Settings tab's row for the role of new accounts (`default-role show`).
pub const DEFAULT_ROLE_KEY: &str = "default_role";

fn default_role_row(v: &Value) -> Value {
    let set = v["default_role"].is_string();
    let role = if set {
        s(v, "default_role")
    } else {
        String::new()
    };
    let about = if set {
        format!("{role}; the very first account is always an administrator")
    } else {
        "not set here: the server's TENKTS_SERVER_DEFAULT_ROLE, else user, applies; the very first account is always an administrator".into()
    };
    serde_json::json!({ "key": DEFAULT_ROLE_KEY, "label": "New accounts' role", "on": set,
        "set": v["set"], "about": about, "role": role })
}

/// The Settings tab's row for the mail settings (`mail show`), among the capabilities.
pub const MAIL_KEY: &str = "mail";

fn mail_row(v: &Value) -> Value {
    let m = &v["mail"];
    let about = if m.is_object() {
        let sign_in = match m["user"].as_str() {
            Some(u) if !u.is_empty() => format!("signs in as {u}"),
            _ => "no sign-in".into(),
        };
        format!(
            "{}:{} ({}), from {}, {sign_in}, at most {} a day each",
            s(m, "host"),
            m["port"],
            s(m, "security"),
            s(m, "from"),
            m["daily_limit"]
        )
    } else {
        "not set here: the server's TENKTS_SERVER_SMTP_* apply, if any".into()
    };
    serde_json::json!({ "key": MAIL_KEY, "label": "Email (SMTP)", "on": m.is_object(),
        "set": v["set"], "about": about, "mail": m })
}

/// The Settings tab's rows for sign-in with Google, GitHub and Apple (`signin show`).
fn signin_rows(v: &Value) -> Vec<Value> {
    v["signin"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| {
            let name = s(p, "provider");
            let set = !p["set"].is_null();
            let about = if set {
                let mut about = format!("client {}", s(p, "client_id"));
                if name == "apple" {
                    about += &format!(", team {}, key {}", s(p, "team_id"), s(p, "key_id"));
                }
                about + "; offered when the server has TENKTS_SERVER_PUBLIC_URL"
            } else {
                format!(
                    "not set here: the server's TENKTS_SERVER_{}_* apply, if any",
                    name.to_uppercase()
                )
            };
            serde_json::json!({ "key": format!("signin.{name}"),
                "label": format!("Sign in with {}", provider_label(&name)), "on": set,
                "set": p["set"], "about": about, "signin": p })
        })
        .collect()
}

/// The Settings tab's rows for the clarifier's limits (`clarifier-logins limits`).
fn clarifier_limit_rows(v: &Value) -> Vec<Value> {
    [
        (
            "per_minute",
            "per-minute",
            "Class. calls a minute",
            "a minute",
        ),
        ("per_day", "per-day", "Class. calls a day", "a day (UTC)"),
    ]
    .into_iter()
    .map(|(field, which, label, span)| {
        let set = &v[format!("{field}_set")];
        let (value, usual) = (v[field].as_u64(), v[format!("{field}_usual")].as_u64());
        let limit = match value {
            Some(0) => format!("no limit {span}"),
            Some(n) => format!("{n} {span} for each person"),
            None => "?".into(),
        };
        let about = match (set.is_null(), usual) {
            (true, _) => format!("{limit}: the usual"),
            (false, Some(u)) => format!("{limit}, set here (usual {u})"),
            (false, None) => format!("{limit}, set here"),
        };
        serde_json::json!({ "key": format!("clarifier.{field}"), "label": label,
            "on": !set.is_null(), "set": set, "about": about, "limit": which,
            "value": value, "usual": usual })
    })
    .collect()
}

pub fn is_clarifier_limit_row(c: &Value) -> bool {
    c["key"]
        .as_str()
        .is_some_and(|k| k.starts_with("clarifier."))
}

pub fn is_signin_row(c: &Value) -> bool {
    c["key"].as_str().is_some_and(|k| k.starts_with("signin."))
}

fn provider_label(name: &str) -> String {
    match name {
        "google" => "Google".into(),
        "github" => "GitHub".into(),
        "apple" => "Apple".into(),
        other => other.into(),
    }
}

/// One app a person uses, as "0.9.1 · windows x86_64".
fn client_line(c: &Value) -> String {
    let parts: Vec<String> = [s(c, "app_version"), s(c, "os")]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect();
    parts.join(" · ")
}

/// The app the person used last, with "+1" when they have others signed in; empty
/// when none has said (apps too old to say, or not signed in).
pub fn client_summary(u: &Value) -> String {
    let all = u["clients"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    match all {
        [] => String::new(),
        [one] => client_line(one),
        [first, rest @ ..] => format!("{} +{}", client_line(first), rest.len()),
    }
}

fn user_text(u: &Value) -> String {
    let ways: Vec<String> = u["sign_in"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|w| s(w, ""))
        .collect();
    format!(
        "email:        {}\nname:         {}\nrole:         {}\nstatus:       {}\naddress:      {}\nsigns in with {}\nsessions:     {}\napps:         {}\nturns:        {}\nmodel login:  {}\nclass. model: {}\ncreated:      {}\nlast sign-in: {}\n",
        s(u, "email"),
        s(u, "name"),
        s(u, "role"),
        if u["blocked"] == true { "blocked" } else { "active" },
        if u["email_verified"] == false { "not verified (v verifies)" } else { "verified" },
        ways.join(", "),
        u["sessions"],
        u["apps"],
        u["turns"],
        u["model_login"].as_str().unwrap_or("(the default)"),
        u["clarifier_login"].as_str().unwrap_or("(the default)"),
        s(u, "created"),
        u["last_sign_in"].as_str().unwrap_or("never"),
    ) + &apps_text(u)
}

/// "uses:" and one line per version and system the person is signed in on, most
/// recently used first.
fn apps_text(u: &Value) -> String {
    let all = u["clients"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if all.is_empty() {
        return "uses:         (not known)\n".into();
    }
    let mut t = String::from("uses:\n");
    for c in all {
        let seen = c["seen"].as_str().map(short_at).unwrap_or_default();
        t += &format!("  {:<40} {seen}\n", client_line(c));
    }
    t
}

/// An error report as text to paste into Claude: what, where and when, then the
/// message and the stack verbatim in code blocks.
pub fn error_text(e: &Value) -> String {
    let mut t = format!(
        "Error report #{} from TenKts (kind \"{}\")\n\n",
        e["id"],
        s(e, "kind")
    );
    for (label, key) in [
        ("received", "at"),
        ("app version", "app_version"),
        ("os", "os"),
        ("context", "context"),
    ] {
        let value = s(e, key);
        if !value.is_empty() {
            t += &format!("- {label}: {value}\n");
        }
    }
    t += &format!(
        "- user: {}\n",
        e["user"]
            .as_str()
            .or(e["user_id"].as_str())
            .unwrap_or("(signed out)")
    );
    t += &format!("\nMessage:\n```\n{}\n```\n", s(e, "message").trim_end());
    let stack = s(e, "stack");
    if !stack.trim().is_empty() {
        t += &format!("\nStack:\n```\n{}\n```\n", stack.trim_end());
    }
    t
}

fn summary_text(v: &Value, since: &str) -> String {
    let mut t = format!(
        "TenKts error reports, last {since}: {} ({} in the last 24h), {} to {}\n",
        v["total"],
        v["last_24h"],
        v["first"].as_str().unwrap_or("-"),
        v["last"].as_str().unwrap_or("-")
    );
    for (title, key) in [("By kind", "by_kind"), ("By app version", "by_version")] {
        t += &format!("\n{title}:\n");
        for g in v[key].as_array().into_iter().flatten() {
            t += &format!("  {:>6}  {}\n", g["count"], s(g, "value"));
        }
    }
    t += "\nMost frequent (same kind and message):\n";
    for g in v["top"].as_array().into_iter().flatten() {
        t += &format!(
            "  {:>6}x  [{}] {}\n          ids {}..{}, first {}, last {}\n",
            g["count"],
            s(g, "kind"),
            s(g, "message").replace('\n', " "),
            g["first_id"],
            g["last_id"],
            s(g, "first"),
            s(g, "last")
        );
    }
    t
}

/// Lines of `billing usage` as text to read, copy or save.
fn usage_text(rows: &[Value], period: &str, total: Option<&str>) -> String {
    let mut out = format!("Model usage, {period}\n");
    for r in rows {
        out.push_str(&format!(
            "\n{}  {}\n  calls {} ({} estimated)  input {}  output {}  cache read {}  cache write {}\n  cost {}\n",
            s(r, "email"),
            s(r, "model"),
            s(r, "calls"),
            s(r, "estimated_calls"),
            s(r, "input"),
            s(r, "output"),
            s(r, "cache_read"),
            s(r, "cache_write"),
            s(r, "cost"),
        ));
    }
    if let Some(total) = total {
        out.push_str(&format!("\nTotal {total}\n"));
    }
    out
}

fn feedback_text(f: &Value) -> String {
    let stars = f["stars"].as_i64().unwrap_or(0).clamp(0, 5) as usize;
    format!(
        "Feedback #{} from TenKts\n- received: {}\n- stars: {}\n- app version: {}\n- os: {}\n- user: {}\n\n{}\n",
        f["id"],
        s(f, "at"),
        if stars == 0 { "none".to_string() } else { format!("{stars} of 5") },
        s(f, "app_version"),
        s(f, "os"),
        f["user"].as_str().unwrap_or("(signed out)"),
        s(f, "message")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};
    use serde_json::json;

    /// The Paddle setup form's fields with these values: the five settings, then the lines.
    fn setup_fields(values: &[&str]) -> Vec<Field> {
        values
            .iter()
            .map(|v| Field::text("line", "").with(v))
            .collect()
    }

    #[test]
    fn the_paddle_setup_form_becomes_one_billing_setup() {
        let fields = setup_fields(&[
            "sandbox",
            "",
            "pdl_ntfset_01x",
            "test_abc",
            "https://store.tinker.click/pay",
            "usd-10 pri_10 10 $10 pack",
            "",
            "usd-50 pri_50 $50",
            "plus pri_plus 30 - Plus",
            "pro pri_pro 60.50 better-login Pro plan",
        ]);
        let c = paddle_setup_cmd(&fields, 3).unwrap();
        assert_eq!(c.args, ["billing", "setup", "-"]);
        let v: Value = serde_json::from_str(c.stdin.as_deref().unwrap()).unwrap();
        assert_eq!(v["environment"], "sandbox");
        assert!(
            v.get("api_key").is_none(),
            "an empty secret keeps the one set"
        );
        assert_eq!(v["webhook_secret"], "pdl_ntfset_01x");
        assert_eq!(
            v["packs"],
            json!([{ "key": "usd-10", "price_id": "pri_10", "credit": "10", "name": "$10 pack" },
                   { "key": "usd-50", "price_id": "pri_50", "credit": "50", "name": "" }])
        );
        assert_eq!(
            v["plans"][0]["model_login"], "",
            "- is the server's default login"
        );
        assert_eq!(v["plans"][1]["model_login"], "better-login");
        assert_eq!(v["plans"][1]["monthly_credit"], "60.50");
        assert_eq!(v["plans"][1]["name"], "Pro plan");
    }

    #[test]
    fn a_paddle_setup_line_that_is_short_or_not_dollars_says_what_it_needs() {
        let base = ["sandbox", "", "", "", ""];
        let with = |line: &str, packs: usize| {
            let mut v = base.to_vec();
            v.push(line);
            paddle_setup_cmd(&setup_fields(&v), packs).unwrap_err()
        };
        assert!(with("usd-10 pri_10", 1).contains("key, price id and dollars"));
        assert!(with("usd-10 pri_10 ten", 1).contains("not an amount"));
        assert!(with("plus pri_plus 30", 0).contains("model login"));
    }

    #[test]
    fn a_user_shows_the_app_they_used_last_and_how_many_others() {
        let mut u = json!({ "email": "ann@x.com", "clients": [] });
        assert_eq!(client_summary(&u), "");
        assert!(user_text(&u).contains("uses:         (not known)"));
        u["clients"] = json!([
            { "app_version": "0.9.1", "os": "windows x86_64", "seen": "2026-11-12T09:00:00Z" },
            { "app_version": "0.9.0", "os": "iOS 18.1", "seen": "2026-11-10T08:00:00Z" },
            { "app_version": "", "os": "Android 15 (Google Pixel 8)", "seen": null } ]);
        assert_eq!(client_summary(&u), "0.9.1 · windows x86_64 +2");
        let t = user_text(&u);
        assert!(t.contains("0.9.0 · iOS 18.1"), "{t}");
        assert!(t.contains("2026-11-12 09:00"), "{t}");
        assert!(t.contains("  Android 15 (Google Pixel 8)"), "{t}");
        assert_eq!(client_summary(&json!({})), ""); // a tinker-cli too old to say
    }

    fn app() -> App {
        let mut a = App::new(Cli {
            bin: "no-such-tinker-cli".into(),
            data: None,
            run_as: None,
            sudo_expired: Default::default(),
        });
        a.loaded = [true; TABS.len()];
        let user = json!({ "email": "ann@x.com", "name": "Ann", "role": "user", "blocked": true,
            "sign_in": ["password"], "sessions": 2, "apps": 3, "turns": 17, "model_login": null, "clarifier_login": null,
            "created": "2026-10-15T12:34:56Z", "last_sign_in": null });
        let error = json!({ "id": 7, "at": "2026-10-15T12:34:56Z", "kind": "panic",
            "message": "boom\nline two", "context": "screen=library", "app_version": "0.4.0",
            "os": "windows", "user_id": "u1", "user": "ann@x.com", "stack": "at a\nat b" });
        let login = json!({ "name": "official", "provider": "anthropic", "model": "",
            "base_url": "", "has_api_key": true, "default": true });
        let jev = json!({ "name": "jev", "enabled": true, "model": "", "base_url": "",
            "has_api_key": true, "default": true });
        let fb = json!({ "id": 3, "at": "2026-10-15T12:34:56Z", "stars": 2, "message": "hm",
            "app_version": "0.4.0", "os": "macos", "user_id": null, "user": null });
        let audit = json!({ "id": 1, "at": "2026-10-15T12:34:56Z", "actor": "ze",
            "action": "users.block", "target": "ann@x.com", "detail": { "blocked": true },
            "backup": "tinker-x.sqlite" });
        let backup = json!({ "name": "tinker-x.sqlite", "path": "/b/tinker-x.sqlite",
            "bytes": 123456, "at": "2026-10-15T12:34:56Z" });
        let capability = json!({ "key": "chat", "label": "Ask a question", "about": "the chat",
            "on": true, "set": null });
        let handle = json!({ "handle": "ann", "owner": "ann@x.com", "owner_name": "Ann",
            "blocked": false, "page_count": 2, "pages": [
                { "name": "Pong", "title": "Pong", "bytes": 2048, "published": "2026-10-15T12:34:56Z" },
                { "name": "Clock", "title": "Clock", "bytes": 512, "published": "2026-10-14T08:00:00Z" } ] });
        for (tab, row) in [
            (USERS, user),
            (HANDLES, handle),
            (ERRORS, error),
            (MODELS, login),
            (JEV, jev),
            (FEEDBACK, fb),
            (AUDIT, audit),
            (BACKUPS, backup),
            (SETTINGS, capability),
            (
                BILLING,
                json!({ "email": "ann@x.com", "balance": "$20.00" }),
            ),
            (
                PROMPTS,
                json!({ "at": "2026-10-15T12:34:56Z", "email": "ann@x.com", "model": "m",
                    "prompt": "make me a habit tracker", "streamed_ms": 12_400,
                    "complete": false, "charged": true }),
            ),
            (
                INVITES,
                json!({ "id": 4, "name": "Beta testers", "created_by": "ze",
                    "created": "2026-11-09T10:00:00Z", "expires": "2026-12-09T10:00:00Z",
                    "expired": false, "credit": "100.00", "revoked": null, "codes": 10, "used": 3 }),
            ),
        ] {
            a.lists[tab].set(vec![row], None);
        }
        a.overview.lines = vec![("service".into(), "active".into())];
        a
    }

    impl App {
        fn modal_key_test(&mut self, code: KeyCode) {
            self.key(KeyEvent::new(code, KeyModifiers::NONE));
        }
    }

    fn draw(a: &mut App, w: u16, h: u16) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| crate::ui::draw(f, a)).unwrap();
        format!("{:?}", t.backend().buffer())
    }

    #[test]
    fn the_paddle_setup_form_is_filled_in_with_what_is_set() {
        // As `tinker-cli billing paddle`, `packs` and `plans` print them.
        let paddle = json!({ "ready": true, "problems": [], "settings": [
            { "setting": "environment", "value": "sandbox", "set_at": 1 },
            { "setting": "api-key", "value": "…xyz9", "set_at": 1 },
            { "setting": "webhook-secret", "value": "", "set_at": null },
            { "setting": "client-token", "value": "test_abc", "set_at": 1 },
            { "setting": "checkout-url", "value": "https://store.tinker.click/pay", "set_at": 1 }] });
        let packs = json!({ "packs": [{ "key": "usd-10", "name": "$10", "price_id": "pri_10", "credit": "$10.00" }] });
        let plans = json!({ "plans": [{ "key": "plus", "name": "Plus", "price_id": "pri_plus",
                                        "model_login": "", "monthly_credit": "$30.00" }] });
        let modal = paddle_setup_modal(&paddle, &packs, &plans);
        let Modal::Form {
            fields,
            submit: Submit::PaddleSetup { packs: 3 },
            ..
        } = &modal
        else {
            panic!("not the setup form")
        };
        let values: Vec<&str> = fields.iter().map(|f| f.value.as_str()).collect();
        assert_eq!(
            values,
            [
                "sandbox",
                "",
                "",
                "test_abc",
                "https://store.tinker.click/pay",
                "usd-10 pri_10 10.00 $10",
                "",
                "",
                "plus pri_plus 30.00 - Plus",
                "",
                ""
            ]
        );
        assert!(fields[1].hint.contains("empty keeps the one set (…xyz9)"));
        assert!(fields[2].hint.contains("not set yet"));
        // Saving it unchanged writes the same packs and plans back.
        let back: Value =
            serde_json::from_str(&paddle_setup_cmd(fields, 3).unwrap().stdin.unwrap()).unwrap();
        assert_eq!(back["packs"][0]["credit"], "10.00");
        assert_eq!(back["plans"][0]["model_login"], "");
        // It fits a 120 by 40 terminal; drawn with --nocapture to look at.
        let mut a = app();
        a.modal = Some(modal);
        let shown = draw(&mut a, 120, 40);
        for line in shown.lines().filter(|l| l.trim_start().starts_with('"')) {
            println!("{}", line.trim().trim_matches(|c| c == '"' || c == ','));
        }
        assert!(shown.contains("Set up Paddle"));
        assert!(shown.contains("plan 3"), "every line fits");
        assert!(shown.contains("Tab/↑↓ move"), "and the keys below them");
        let hints = shown.lines().filter(|l| l.contains("e.g.")).count();
        // The checkout's, three packs' and three plans', each on a line of its own.
        assert_eq!(hints, 7, "no hint wraps onto a second line");
    }

    #[test]
    fn every_tab_and_box_draws_at_any_size() {
        let mut a = app();
        let modals = || {
            vec![
                Modal::Help,
                Modal::Message {
                    title: "t".into(),
                    text: "x".repeat(500),
                },
                Modal::Confirm {
                    text: "sure?".into(),
                    cmd: cmd(&["x"], ""),
                },
                Modal::TypeToConfirm {
                    text: "type".into(),
                    expect: "a".into(),
                    input: "a".into(),
                    cmd: cmd(&["x"], ""),
                },
                Modal::Search { input: "q".into() },
                Modal::Pick {
                    title: "p".into(),
                    options: ROLES.iter().map(|r| r.to_string()).collect(),
                    at: 1,
                    what: PickFor::Role("a".into()),
                },
                Modal::Form {
                    title: "f".into(),
                    fields: vec![
                        Field::text("email", "h").with("a@b.c"),
                        Field::secret("password", "h").with("secret-pass"),
                        Field::choice("role", &ROLES, "user"),
                    ],
                    focus: 1,
                    submit: Submit::AddUser,
                    error: Some("e".into()),
                },
                Modal::Models {
                    title: "m".into(),
                    note: Some("Could not list the models: refused".into()),
                    models: (0..80)
                        .map(|i| (format!("model-{i}"), format!("Model {i}")))
                        .collect(),
                    filter: String::new(),
                    at: 60,
                    then: Then::SetModel("x".into()),
                },
                Modal::Models {
                    title: "m".into(),
                    note: None,
                    models: vec![(String::new(), "(none)".into())],
                    filter: "nothing-matches".into(),
                    at: 0,
                    then: Then::SetModel("x".into()),
                },
                Modal::Detail {
                    title: "d".into(),
                    text: "line\n".repeat(300),
                    scroll: u16::MAX,
                    file: "f".into(),
                },
            ]
        };
        for (w, h) in [(120, 40), (30, 8), (1, 1)] {
            for tab in 0..TABS.len() {
                a.tab = tab;
                a.modal = None;
                draw(&mut a, w, h);
                for m in modals() {
                    a.modal = Some(m);
                    draw(&mut a, w, h);
                }
            }
            a.tab = BILLING;
            a.modal = None;
            for view in [USAGE_VIEW, PRICES_VIEW, CREDIT_VIEW] {
                a.billing_view = view;
                draw(&mut a, w, h);
            }
        }
        a.tab = USERS;
        a.modal = None;
        let screen = draw(&mut a, 140, 20);
        assert!(screen.contains("ann@x.com") && screen.contains("blocked"));
    }

    #[test]
    fn a_handle_is_deleted_or_a_page_unpublished_after_confirming() {
        let mut a = app();
        a.tab = HANDLES;
        let screen = draw(&mut a, 140, 20);
        assert!(screen.contains("ann@x.com") && screen.contains("Handles"));

        a.handles_key(KeyCode::Char('D'));
        let Some(Modal::TypeToConfirm { expect, cmd, .. }) = &a.modal else {
            panic!("no confirmation");
        };
        assert_eq!(
            (expect.as_str(), &cmd.args[..]),
            (
                "ann",
                &["handles".to_string(), "delete".into(), "ann".into()][..]
            )
        );

        // Unpublish: choose the second page, then confirm.
        a.modal = None;
        a.handles_key(KeyCode::Char('u'));
        a.modal_key_test(KeyCode::Down);
        a.modal_key_test(KeyCode::Enter);
        let Some(Modal::Confirm { text, cmd }) = &a.modal else {
            panic!("no confirmation");
        };
        assert!(text.contains("ann/Clock"));
        assert_eq!(cmd.args, ["pages", "take-down", "ann", "Clock"]);

        // A handle with nothing published has nothing to unpublish.
        a.modal = None;
        a.lists[HANDLES].rows[0]["pages"] = json!([]);
        a.handles_key(KeyCode::Char('u'));
        assert!(a.modal.is_none() && matches!(a.status, Some((_, true))));
    }

    #[test]
    fn a_public_theme_is_listed_under_the_handles_and_unpublished_after_confirming() {
        let mut a = app();
        a.tab = HANDLES;
        a.themes.set(
            vec![
                json!({ "owner": "ann@x.com", "owner_name": "Ann", "blocked": false,
                        "id": "custom-dusk", "name": "Dusk", "about": "warm" }),
                json!({ "owner": "bob@x.com", "owner_name": "Bob", "blocked": true,
                        "id": "custom-sea", "name": "Sea", "about": "" }),
            ],
            None,
        );
        let screen = draw(&mut a, 140, 30);
        assert!(screen.contains("public themes") && screen.contains("custom-dusk"));

        // The moving keys stay on the handles until `t` turns to the themes.
        a.key(KeyEvent::from(KeyCode::Char('t')));
        assert!(a.themes_focus);
        a.key(KeyEvent::from(KeyCode::Down));
        assert_eq!(a.themes.state.selected(), Some(1));
        a.key(KeyEvent::from(KeyCode::Char('u')));
        let Some(Modal::Confirm { text, cmd }) = &a.modal else {
            panic!("no confirmation");
        };
        assert!(text.contains("\"Sea\"") && text.contains("bob@x.com"));
        assert_eq!(cmd.args, ["themes", "unpublish", "bob@x.com", "custom-sea"]);

        a.modal = None;
        a.key(KeyEvent::from(KeyCode::Char('t')));
        assert!(!a.themes_focus);
    }

    #[test]
    fn an_error_report_reads_well_in_claude() {
        let mut a = app();
        let e = a.lists[ERRORS].selected().unwrap().clone();
        let t = error_text(&e);
        assert!(t.starts_with("Error report #7 from TenKts (kind \"panic\")"));
        assert!(t.contains("- user: ann@x.com"));
        assert!(t.contains("Message:\n```\nboom\nline two\n```"));
        assert!(t.contains("Stack:\n```\nat a\nat b\n```"));
        // A detail box keeps its scroll within the text once drawn.
        a.modal = Some(Modal::Detail {
            title: "d".into(),
            text: t,
            scroll: u16::MAX,
            file: "f".into(),
        });
        draw(&mut a, 80, 40);
        assert!(matches!(a.modal, Some(Modal::Detail { scroll: 0, .. })));
    }

    #[test]
    fn forms_check_before_tinker_cli_runs() {
        let a = app();
        let named = |n: &str, p: &str, q: &str| {
            vec![
                Field::text("email", "").with("Ann@X.com"),
                Field::text("name", "").with(n),
                Field::secret("password", "").with(p),
                Field::secret("again", "").with(q),
                Field::choice("role", &ROLES, "guest"),
            ]
        };
        let f = |p: &str, q: &str| named("Ann", p, q);
        assert!(a.form_cmd(&Submit::AddUser, &f("short", "short")).is_err());
        assert!(a
            .form_cmd(&Submit::AddUser, &named(" ", "long-enough-1", "long-enough-1"))
            .is_err());
        assert!(a
            .form_cmd(&Submit::AddUser, &f("long-enough-1", "long-enough-2"))
            .is_err());
        let c = a
            .form_cmd(&Submit::AddUser, &f("long-enough-1", "long-enough-1"))
            .unwrap();
        // The password goes on stdin, never on the command line.
        assert_eq!(
            c.args,
            ["users", "add", "ann@x.com", "-", "--role", "guest", "--name", "Ann"]
        );
        assert_eq!(c.stdin.as_deref(), Some("long-enough-1"));

        let p = new_password();
        assert_eq!(p.chars().count(), 16);
        assert_ne!(p, new_password());
    }

    fn providers() -> Vec<Value> {
        vec![
            json!({ "key": "anthropic", "name": "Anthropic (Claude)", "base_url": "https://api.anthropic.com",
                    "needs_key": true, "models": [{ "id": "claude-opus-5-5", "name": "Claude Opus 5.5" }] }),
            json!({ "key": "local", "name": "Local", "base_url": "http://localhost:1234/v1",
                    "needs_key": false, "models": [] }),
            json!({ "key": "custom", "name": "Custom", "base_url": "", "needs_key": false, "models": [] }),
        ]
    }

    fn connect_fields(a: &App) -> (Vec<Field>, Connection) {
        match &a.modal {
            Some(Modal::Form {
                fields,
                submit: Submit::Connect(c),
                ..
            }) => (
                fields
                    .iter()
                    .map(|f| Field::text(f.label, f.hint.clone()).with(&f.value))
                    .collect(),
                c.clone(),
            ),
            _ => panic!("no connect form"),
        }
    }

    #[test]
    fn a_new_login_connects_first_then_offers_the_models() {
        let mut a = app();
        a.providers = providers();
        a.tab = MODELS;
        // Step one: the provider.
        a.models_key(KeyCode::Char('a'));
        assert!(matches!(&a.modal, Some(Modal::Pick { options, .. }) if options.len() == 3));
        a.modal_key_test(KeyCode::Enter);
        // Step two: the connection; the name is the provider's while free.
        let (mut fields, c) = connect_fields(&a);
        assert_eq!(
            (fields[0].value.as_str(), c.provider.as_str()),
            ("anthropic", "anthropic")
        );
        assert!(a
            .connect(c.clone(), &fields)
            .unwrap_err()
            .contains("needs an API key"));
        fields[0].value = "official".into();
        fields[1].value = "sk-1".into();
        assert!(a
            .connect(c.clone(), &fields)
            .unwrap_err()
            .contains("already"));
        fields[0].value = "work".into();
        // There is no tinker-cli here, so the list cannot come: it says why,
        // offers what the provider is known for, and a typed id still works.
        a.connect(c, &fields).unwrap();
        let Some(Modal::Models {
            note,
            models,
            at,
            then,
            ..
        }) = &a.modal
        else {
            panic!("no list of models");
        };
        assert!(note
            .as_deref()
            .unwrap()
            .starts_with("Could not list the models"));
        assert_eq!(models[1].0, "claude-opus-5-5");
        assert_eq!(*at, 1);
        let Then::Save(c) = then else { panic!() };
        let cmd = a.save_cmd(c, "claude-opus-5-5", 0).unwrap();
        // The key goes on stdin, never on the command line.
        assert_eq!(
            cmd.args,
            [
                "model-logins",
                "add",
                "work",
                "--provider",
                "anthropic",
                "--model",
                "claude-opus-5-5",
                "--api-key",
                "-"
            ]
        );
        assert_eq!(cmd.stdin.as_deref(), Some("sk-1"));
        assert_eq!(shown_models(models, "OPUS").len(), 1);
        assert!(shown_models(models, "gpt").is_empty());

        // A custom provider needs its address.
        a.lists[MODELS].rows.push(json!({ "name": "anthropic" }));
        assert_eq!(a.free_name("anthropic"), "anthropic-2");
        let custom = Connection {
            name: "mine".into(),
            provider: "custom".into(),
            base_url: String::new(),
            api_key: String::new(),
            was: None,
        };
        a.connect_form(custom.clone());
        let (fields, _) = connect_fields(&a);
        assert!(a.connect(custom, &fields).unwrap_err().contains("base url"));
    }

    #[test]
    fn changing_a_login_keeps_its_key_and_sends_only_what_changed() {
        let mut a = app();
        a.providers = providers();
        a.tab = MODELS;
        a.models_key(KeyCode::Enter);
        let (fields, c) = connect_fields(&a);
        // No key typed: none is needed, the saved one stays.
        a.connect(c, &fields).unwrap();
        let Some(Modal::Models {
            then: Then::Save(c),
            ..
        }) = &a.modal
        else {
            panic!("no list of models");
        };
        assert!(a.save_cmd(c, "", 0).is_none(), "nothing changed");
        let cmd = a.save_cmd(c, "claude-sonnet-5-5", 0).unwrap();
        assert_eq!(
            cmd.args,
            [
                "model-logins",
                "edit",
                "official",
                "--model",
                "claude-sonnet-5-5"
            ]
        );
        assert!(cmd.stdin.is_none());
        // A context window is sent only when it changed; 0 goes back to the usual one.
        let cmd = a.save_cmd(c, "", 200_000).unwrap();
        assert_eq!(
            cmd.args,
            [
                "model-logins",
                "edit",
                "official",
                "--context-window",
                "200000"
            ]
        );
    }

    #[test]
    fn choosing_a_model_asks_for_its_context_window() {
        let mut a = app();
        a.lists[MODELS].rows = vec![json!({ "name": "official", "context_window": 256000 })];
        a.chosen(Then::SetModel("official".into()), "kimi-k2".into());
        let Some(Modal::Form {
            title,
            fields,
            submit: Submit::Window(_, model),
            ..
        }) = &a.modal
        else {
            panic!("no context window form");
        };
        assert_eq!(title, "Context window of kimi-k2");
        assert_eq!(fields[0].value, "256000", "what the login has");
        assert_eq!(model, "kimi-k2");
        // A new login starts at 1m tokens.
        let new = Connection {
            name: "new".into(),
            provider: "anthropic".into(),
            base_url: String::new(),
            api_key: "sk".into(),
            was: None,
        };
        a.chosen(Then::Save(new), "claude-opus-5-5".into());
        let Some(Modal::Form { fields, .. }) = &a.modal else {
            panic!("no context window form")
        };
        assert_eq!(fields[0].value, "1000000");
        // A Jev model has no window to set.
        a.modal = None;
        a.chosen(Then::SetJevModel("jev".into()), "jev-1".into());
        assert!(!matches!(a.modal, Some(Modal::Form { .. })));

        assert_eq!(parse_window(""), Ok(0));
        assert_eq!(parse_window("auto"), Ok(0));
        assert_eq!(parse_window("200k"), Ok(200_000));
        assert_eq!(parse_window("1.5m"), Ok(1_500_000));
        assert_eq!(parse_window("128,000"), Ok(128_000));
        assert!(parse_window("12").is_err());
        assert!(parse_window("lots").is_err());
        assert_eq!(window_label(200_000), "200k tokens");
    }

    #[test]
    fn jev_logins_are_added_and_changed_on_their_own_tab() {
        let mut a = app();
        a.tab = JEV;
        // Connecting works as for a model login, without a provider to pick.
        a.jev_key(KeyCode::Char('a'));
        let (mut fields, c) = connect_fields(&a);
        assert_eq!(fields[0].value, "jev-2", "the first name is taken");
        assert_eq!(c.provider, JEV_PROVIDER);
        assert!(a
            .connect(c.clone(), &fields)
            .unwrap_err()
            .contains("API key"));
        fields[1].value = "ts-key".into();
        a.connect(c, &fields).unwrap();
        let Some(Modal::Models {
            models,
            at,
            then: Then::Save(c),
            ..
        }) = &a.modal
        else {
            panic!("no list of models");
        };
        assert_eq!(models[0].1, "(none: jev-latest)");
        assert_eq!(models[1].0, "jev-latest", "what is offered without a list");
        assert_eq!(*at, 0);
        let cmd = a.save_cmd(c, "jev-1.13.0", 0).unwrap();
        assert_eq!(
            cmd.args,
            [
                "clarifier-logins",
                "add",
                "jev-2",
                "--model",
                "jev-1.13.0",
                "--api-key",
                "-"
            ]
        );
        assert_eq!(cmd.stdin.as_deref(), Some("ts-key"));

        // Changing one keeps its key and sends only what changed.
        a.modal = None;
        a.jev_key(KeyCode::Enter);
        let (fields, c) = connect_fields(&a);
        a.connect(c, &fields).unwrap();
        let Some(Modal::Models {
            then: Then::Save(c),
            ..
        }) = &a.modal
        else {
            panic!("no list of models");
        };
        assert!(a.save_cmd(c, "", 0).is_none(), "nothing changed");
        let cmd = a.save_cmd(c, "jev-1.13.0", 0).unwrap();
        assert_eq!(
            cmd.args,
            ["clarifier-logins", "edit", "jev", "--model", "jev-1.13.0"]
        );
        assert!(cmd.stdin.is_none());

        // A new key goes on stdin, never on the command line.
        let mut key = Field::secret("API key", "");
        key.value = "ts-new".into();
        let cmd = a
            .form_cmd(&Submit::SetJevKey("jev".into()), &[key])
            .unwrap();
        assert_eq!(
            cmd.args,
            ["clarifier-logins", "edit", "jev", "--api-key", "-"]
        );
        assert_eq!(cmd.stdin.as_deref(), Some("ts-new"));

        // The same name as a model login is free here, and the other way round.
        a.lists[MODELS].rows = vec![json!({ "name": "jev" })];
        a.lists[JEV].rows = vec![];
        assert_eq!(a.free_name(JEV_PROVIDER), "jev");

        let rows = [
            json!({ "name": "a", "enabled": true, "model": "jev-1.13.0", "default": true }),
            json!({ "name": "b", "enabled": false, "model": "", "default": false }),
        ];
        assert_eq!(clarifier_text(&rows), "2 (1 on) - default a (jev-1.13.0)");
        assert!(clarifier_text(&[]).starts_with("none"));
    }

    #[test]
    fn the_jev_tab_shows_each_login_and_who_is_on_it() {
        let mut a = app();
        a.tab = JEV;
        a.jev_people.insert("jev".into(), vec!["ann@x.com".into()]);
        let screen = draw(&mut a, 120, 30);
        assert!(screen.contains("6 Class. Models"), "{screen}");
        assert!(screen.contains("1 class. models"), "{screen}");
        assert!(screen.contains("jev-latest"), "{screen}");
        assert!(screen.contains("ann@x.com"), "{screen}");
        a.lists[JEV].rows.clear();
        a.lists[JEV].state.select(None);
        let screen = draw(&mut a, 120, 30);
        assert!(screen.contains("No class. models yet"), "{screen}");
    }

    fn form_of(a: &App) -> (&Vec<Field>, &Submit) {
        let Some(Modal::Form { fields, submit, .. }) = &a.modal else {
            panic!("no form");
        };
        (fields, submit)
    }

    #[test]
    fn credit_is_added_or_taken_from_the_billing_tab() {
        let mut a = app();
        a.modal_key_test(KeyCode::Char('B'));
        assert_eq!(a.tab, BILLING);
        let screen = draw(&mut a, 140, 30);
        assert!(
            screen.contains("B Billing") && screen.contains("$20.00"),
            "{screen}"
        );

        a.modal_key_test(KeyCode::Char('a'));
        let submit = Submit::Credit("ann@x.com".into());
        let filled = |amount: &str, notes: &str| {
            vec![
                Field::text("dollars", "").with(amount),
                Field::text("notes", "").with(notes),
            ]
        };
        assert!(matches!(form_of(&a).1, Submit::Credit(e) if e == "ann@x.com"));
        for bad in ["", "abc", "1.0000001", "0", "-0.00"] {
            assert!(a.form_cmd(&submit, &filled(bad, "")).is_err(), "{bad}");
        }
        let c = a.form_cmd(&submit, &filled("$20", "invoice 1042")).unwrap();
        assert_eq!(
            &c.args[..],
            [
                "billing",
                "credit",
                "ann@x.com",
                "20",
                "--notes",
                "invoice 1042"
            ]
        );
        let c = a.form_cmd(&submit, &filled("-5.5", "")).unwrap();
        assert_eq!(&c.args[..], ["billing", "credit", "ann@x.com", "-5.5"]);
        assert!(c.done.contains("taken"), "{}", c.done);
    }

    #[test]
    fn credit_is_added_to_everyone_in_one_go() {
        let mut a = app();
        a.modal_key_test(KeyCode::Char('B'));
        a.modal = None;
        a.key(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT));
        let Some(Modal::Form { title, submit, .. }) = &a.modal else {
            panic!("no form");
        };
        assert!(matches!(submit, Submit::CreditAll));
        assert!(title.contains("all 1 accounts"), "{title}");
        let filled = |amount: &str| {
            vec![
                Field::text("dollars", "").with(amount),
                Field::text("notes", "").with("welcome"),
            ]
        };
        for bad in ["", "abc", "0", "0.00", "-5"] {
            assert!(
                a.form_cmd(&Submit::CreditAll, &filled(bad)).is_err(),
                "{bad}"
            );
        }
        let c = a.form_cmd(&Submit::CreditAll, &filled("$5")).unwrap();
        assert_eq!(
            &c.args[..],
            ["billing", "credit-all", "5", "--notes", "welcome"]
        );
    }

    #[test]
    fn a_price_is_set_with_all_four_rates_and_changed_from_what_it_was() {
        let mut a = app();
        a.tab = BILLING;
        a.billing_view = PRICES_VIEW;
        a.lists[BILLING].set(
            vec![
                json!({ "model": "m", "since": 1, "input": "$5.00", "output": "$25.00",
                "cache_read": "$0.50", "cache_write": "$6.25" }),
            ],
            None,
        );
        assert!(draw(&mut a, 120, 20).contains("$25.00"));
        a.prices_key(KeyCode::Enter);
        let (fields, submit) = form_of(&a);
        assert_eq!(fields[3].value, "25.00");
        let c = a.form_cmd(submit, fields).unwrap();
        assert_eq!(
            &c.args[..],
            [
                "billing",
                "set-price",
                "m",
                "--input",
                "5.00",
                "--output",
                "25.00",
                "--cache-read",
                "0.50",
                "--cache-write",
                "6.25"
            ]
        );

        a.modal = None;
        a.prices_key(KeyCode::Char('a'));
        let (fields, submit) = form_of(&a);
        assert!(a.form_cmd(submit, fields).unwrap_err().contains("model"));
        let mut filled: Vec<Field> = ["m", "", "1", "-2", "0", "0"]
            .iter()
            .map(|v| Field::text("x", "").with(v))
            .collect();
        assert!(a
            .form_cmd(&Submit::Price, &filled)
            .unwrap_err()
            .contains("output"));
        filled[3].value = "2".into();
        assert!(a.form_cmd(&Submit::Price, &filled).is_ok());

        // A login's own price, and forgetting it.
        filled[1].value = "vip".into();
        let c = a.form_cmd(&Submit::Price, &filled).unwrap();
        assert_eq!(&c.args[..4], ["billing", "set-price", "m", "--login"]);
        assert_eq!(c.args[4], "vip");
        a.modal = None;
        a.lists[BILLING].set(
            vec![
                json!({ "model": "m", "login": "vip", "since": 1, "input": "$1", "output": "$2",
                "cache_read": "$0", "cache_write": "$0" }),
            ],
            None,
        );
        assert!(draw(&mut a, 120, 20).contains("vip"));
        a.prices_key(KeyCode::Char('x'));
        let Some(Modal::Confirm { cmd, .. }) = &a.modal else {
            panic!("no confirmation");
        };
        assert_eq!(
            &cmd.args[..],
            ["billing", "clear-price", "m", "--login", "vip"]
        );
    }

    #[test]
    fn the_model_tab_shows_and_changes_its_models_price() {
        let mut a = app();
        a.tab = MODELS;
        a.lists[MODELS].set(
            vec![
                json!({ "name": "official", "provider": "anthropic", "model": "m", "base_url": "",
                    "has_api_key": true, "default": true }),
                json!({ "name": "other", "provider": "anthropic", "model": "n", "base_url": "",
                    "has_api_key": true, "default": false }),
            ],
            None,
        );
        a.model_prices.insert(
            ("m".into(), "".into()),
            json!({ "model": "m", "login": "", "input": "$3", "output": "$15", "cache_read": "$0.30", "cache_write": "$3.75" }),
        );
        let screen = draw(&mut a, 160, 30);
        assert!(screen.contains("$3 in · $15 out"), "{screen}");
        assert!(screen.contains("the model's"), "{screen}");

        // p sets this login's own price, starting from the model's.
        a.models_key(KeyCode::Char('p'));
        let Some(Modal::Form {
            fields,
            submit,
            focus,
            ..
        }) = &a.modal
        else {
            panic!("no price form");
        };
        assert!(matches!(submit, Submit::Price));
        let values: Vec<&str> = fields.iter().map(|f| f.value.as_str()).collect();
        assert_eq!(values, ["m", "official", "3", "15", "0.30", "3.75"]);
        assert_eq!(*focus, 2, "straight to the prices");

        // Its own price wins over the model's.
        a.modal = None;
        a.model_prices.insert(
            ("m".into(), "official".into()),
            json!({ "model": "m", "login": "official", "input": "$9", "output": "$99", "cache_read": "$0", "cache_write": "$0" }),
        );
        let screen = draw(&mut a, 160, 30);
        assert!(screen.contains("$9 in · $99 out"), "{screen}");
        assert!(screen.contains("its own"), "{screen}");

        // A model without a price says so, and its form starts empty.
        a.modal = None;
        a.lists[MODELS].state.select(Some(1));
        let screen = draw(&mut a, 160, 30);
        assert!(screen.contains("none: free for everyone"), "{screen}");
        a.models_key(KeyCode::Char('p'));
        let Some(Modal::Form { fields, .. }) = &a.modal else {
            panic!("no price form");
        };
        assert_eq!(fields[0].value, "n");
        assert_eq!(fields[1].value, "other");
        assert!(fields[2..].iter().all(|f| f.value.is_empty()));
    }

    #[test]
    fn the_prompts_tab_shows_the_latest_calls() {
        let mut a = app();
        a.key(KeyEvent::from(KeyCode::Char('P')));
        assert_eq!(a.tab, PROMPTS);
        let screen = draw(&mut a, 160, 20);
        for want in [
            "ann@x.com",
            "make me a habit tracker",
            "12.4s cut",
            "P Prompts",
        ] {
            assert!(screen.contains(want), "{want}: {screen}");
        }
        a.prompts_key(KeyCode::Enter);
        assert!(matches!(a.modal, Some(Modal::Detail { .. })));

        // From the call, b asks to block the person who made it.
        a.modal_key_test(KeyCode::Char('b'));
        let Some(Modal::Confirm { text, cmd }) = &a.modal else {
            panic!("no question: {:?}", a.modal.is_some());
        };
        assert!(text.contains("Block ann@x.com?"), "{text}");
        assert_eq!(&cmd.args[..], ["users", "block", "ann@x.com"]);
        // Elsewhere b in a detail page does nothing.
        a.tab = AUDIT;
        a.modal = Some(Modal::Detail {
            title: "x".into(),
            text: "y".into(),
            scroll: 0,
            file: "z".into(),
        });
        a.modal_key_test(KeyCode::Char('b'));
        assert!(matches!(a.modal, Some(Modal::Detail { .. })));
    }

    #[test]
    fn usage_shows_a_period_and_a_statement_to_take_away() {
        let mut a = app();
        a.tab = BILLING;
        a.billing_view = USAGE_VIEW;
        a.billing_total = "$3.50".into();
        a.lists[BILLING].set(
            vec![json!({ "email": "ann@x.com", "model": "m", "calls": 3, "estimated_calls": 1,
                "input": 1000, "output": 200, "cache_read": 5000, "cache_write": 10, "cost": "$3.50" })],
            None,
        );
        let screen = draw(&mut a, 140, 20);
        assert!(
            screen.contains("since 30d") && screen.contains("$3.50"),
            "{screen}"
        );

        a.usage_key(KeyCode::Char('s'));
        let Some(Modal::Detail { text, .. }) = &a.modal else {
            panic!("no statement");
        };
        assert!(
            text.contains("since 30d") && text.contains("Total $3.50"),
            "{text}"
        );
        assert!(text.contains("3 (1 estimated)"), "{text}");

        // A line alone has no total, and neither has a list `/` narrowed.
        a.modal = None;
        a.usage_key(KeyCode::Enter);
        let Some(Modal::Detail { text, .. }) = &a.modal else {
            panic!("no line");
        };
        assert!(!text.contains("Total"), "{text}");

        // There is no tinker-cli here: a period it cannot read leaves things as they were.
        a.modal = None;
        let period = [Field::text("from", "").with("bad"), Field::text("to", "")];
        assert!(a.set_billing_period(&period).is_err());
        assert_eq!(a.billing_since, "30d");
    }

    #[test]
    fn the_billing_views_turn_and_a_person_leads_to_their_usage() {
        let mut a = app();
        a.tab = BILLING;
        a.credit_key(KeyCode::Char('u'));
        assert_eq!(
            (a.billing_view, a.billing_user.as_str()),
            (USAGE_VIEW, "ann@x.com")
        );
        // Past the last it comes round.
        a.billing_view = PRICES_VIEW;
        a.billing_key(KeyCode::Char('v'));
        assert_eq!(a.billing_view, CREDIT_VIEW);
        a.billing_view = USAGE_VIEW;
        // The presets, and then all time.
        a.billing_since = "7d".into();
        a.usage_key(KeyCode::Char('t'));
        assert_eq!(a.billing_since, "30d");
        a.usage_key(KeyCode::Char('t'));
        assert_eq!(
            (a.billing_since.as_str(), a.billing_period().as_str()),
            ("", "all time")
        );
        a.usage_key(KeyCode::Char('t'));
        assert_eq!(a.billing_since, "24h");
    }

    #[test]
    fn the_new_accounts_role_row_picks_a_role_and_clears_it() {
        let mut a = app();
        let shown = json!({ "default_role": "guest", "set": "2026-11-03T12:00:00Z" });
        a.lists[SETTINGS].set(vec![default_role_row(&shown)], None);
        a.show(SETTINGS);
        let screen = draw(&mut a, 160, 30);
        assert!(
            screen.contains("New accounts' role") && screen.contains("guest;"),
            "{screen}"
        );

        a.settings_key(KeyCode::Enter);
        let Some(Modal::Pick { at, .. }) = &a.modal else {
            panic!("no choice of role");
        };
        assert_eq!(ROLES[*at], "guest");
        a.modal_key_test(KeyCode::Up);
        a.modal_key_test(KeyCode::Enter);
        let Some(Modal::Confirm { text, cmd }) = &a.modal else {
            panic!("no confirmation");
        };
        assert!(text.contains("Make new accounts user?"), "{text}");
        assert_eq!(&cmd.args[..], ["default-role", "set", "user"]);

        a.modal = None;
        a.settings_key(KeyCode::Char('x'));
        let Some(Modal::Confirm { cmd, .. }) = &a.modal else {
            panic!("no confirmation");
        };
        assert_eq!(&cmd.args[..], ["default-role", "clear"]);

        // Not set here: nothing to clear, and the pick starts on user.
        a.modal = None;
        a.lists[SETTINGS].set(
            vec![default_role_row(
                &json!({ "default_role": null, "set": null }),
            )],
            None,
        );
        a.settings_key(KeyCode::Char('x'));
        assert!(a.modal.is_none());
        a.settings_key(KeyCode::Char('e'));
        let Some(Modal::Pick { at, .. }) = &a.modal else {
            panic!("no choice of role");
        };
        assert_eq!(ROLES[*at], "user");
    }

    #[test]
    fn the_clarifier_limit_rows_change_and_clear_a_limit() {
        let mut a = app();
        let shown = json!({ "per_minute": 120, "per_minute_set": null, "per_minute_usual": 120,
            "per_day": 0, "per_day_set": "2026-11-23T07:00:00Z", "per_day_usual": 3000 });
        a.lists[SETTINGS].set(clarifier_limit_rows(&shown), None);
        a.show(SETTINGS);
        let screen = draw(&mut a, 160, 30);
        assert!(screen.contains("Class. calls a minute"), "{screen}");
        assert!(
            screen.contains("120 a minute for each person: the usual"),
            "{screen}"
        );
        assert!(
            screen.contains("no limit a day (UTC), set here (usual 3000)"),
            "{screen}"
        );

        // The usual one has nothing to clear; it can be changed.
        a.settings_key(KeyCode::Char('x'));
        assert!(a.modal.is_none());
        a.settings_key(KeyCode::Enter);
        let Some(Modal::Form {
            mut fields, submit, ..
        }) = a.modal.take()
        else {
            panic!("no form");
        };
        assert_eq!(fields[0].value, "120");
        fields[0].value = "many".into();
        assert!(a.form_cmd(&submit, &fields).is_err());
        fields[0].value = " 60 ".into();
        let c = a.form_cmd(&submit, &fields).unwrap();
        assert_eq!(
            &c.args[..],
            ["clarifier-logins", "set-limit", "per-minute", "60"]
        );

        // One set here goes back to the usual, after asking.
        a.lists[SETTINGS].state.select(Some(1));
        a.settings_key(KeyCode::Char('x'));
        let Some(Modal::Confirm { text, cmd }) = &a.modal else {
            panic!("no confirmation");
        };
        assert!(text.contains("(3000)"), "{text}");
        assert_eq!(
            &cmd.args[..],
            ["clarifier-logins", "set-limit", "per-day", "default"]
        );
    }

    #[test]
    fn the_email_row_sets_smtp_with_the_password_on_stdin() {
        let mut a = app();
        let shown = json!({ "mail": { "host": "smtp.x.com", "port": 587, "security": "starttls",
            "user": "me", "password_set": true, "from": "T <t@x.com>", "daily_limit": 50 },
            "set": "2026-11-03T12:00:00Z" });
        a.lists[SETTINGS].set(vec![mail_row(&shown)], None);
        a.show(SETTINGS);
        let screen = draw(&mut a, 160, 30);
        assert!(
            screen.contains("Email (SMTP)") && screen.contains("smtp.x.com:587"),
            "{screen}"
        );

        a.settings_key(KeyCode::Char('e'));
        let Some(Modal::Form { mut fields, .. }) = a.modal.take() else {
            panic!("no form");
        };
        assert_eq!(fields[0].value, "smtp.x.com");
        // The password field starts empty: the one set is kept.
        let c = a.form_cmd(&Submit::Mail, &fields).unwrap();
        assert!(
            c.stdin.is_none() && !c.args.contains(&"--password".to_string()),
            "{:?}",
            c.args
        );
        fields[4].value = "new secret".into();
        let c = a.form_cmd(&Submit::Mail, &fields).unwrap();
        assert_eq!(c.stdin.as_deref(), Some("new secret"));
        assert!(
            !c.args.iter().any(|w| w.contains("new secret")),
            "never on the command line"
        );
        // No user: no sign-in, and the old password goes.
        fields[3].value.clear();
        let c = a.form_cmd(&Submit::Mail, &fields).unwrap();
        assert!(c.stdin.is_none());
        assert!(c
            .args
            .windows(2)
            .any(|w| w[0] == "--password" && w[1].is_empty()));

        a.settings_key(KeyCode::Char('x'));
        let Some(Modal::Confirm { cmd, .. }) = &a.modal else {
            panic!("no confirmation");
        };
        assert_eq!(&cmd.args[..], ["mail", "clear"]);
        a.modal = None;
        a.settings_key(KeyCode::Char('t'));
        assert!(matches!(
            &a.modal,
            Some(Modal::Form {
                submit: Submit::MailTest,
                ..
            })
        ));
    }

    #[test]
    fn the_signin_rows_set_providers_with_the_secret_on_stdin() {
        let mut a = app();
        let shown = json!({ "signin": [
            { "provider": "google", "client_id": "g-id", "team_id": "", "key_id": "",
              "secret_set": true, "set": "2026-11-05T12:00:00Z" },
            { "provider": "github", "set": null },
            { "provider": "apple", "set": null } ] });
        a.lists[SETTINGS].set(signin_rows(&shown), None);
        a.show(SETTINGS);
        let screen = draw(&mut a, 160, 30);
        assert!(
            screen.contains("Sign in with Google") && screen.contains("client g-id"),
            "{screen}"
        );
        assert!(screen.contains("Sign in with Apple"), "{screen}");

        // Google: the secret set is kept when left empty, and a new one goes on stdin.
        a.settings_key(KeyCode::Char('e'));
        let Some(Modal::Form {
            mut fields, submit, ..
        }) = a.modal.take()
        else {
            panic!("no form");
        };
        assert_eq!(fields[0].value, "g-id");
        let c = a.form_cmd(&submit, &fields).unwrap();
        assert!(
            c.stdin.is_none() && !c.args.contains(&"--client-secret".to_string()),
            "{:?}",
            c.args
        );
        fields[1].value = "new secret".into();
        let c = a.form_cmd(&submit, &fields).unwrap();
        assert_eq!(c.stdin.as_deref(), Some("new secret"));
        assert!(
            !c.args.iter().any(|w| w.contains("new secret")),
            "never on the command line"
        );

        a.settings_key(KeyCode::Char('x'));
        let Some(Modal::Confirm { cmd, .. }) = &a.modal else {
            panic!("no confirmation");
        };
        assert_eq!(&cmd.args[..], ["signin", "clear", "google"]);
        a.modal = None;

        // Apple: the .p8 file is read here and sent on stdin.
        let key = std::env::temp_dir().join("tinker-tui-test-apple.p8");
        std::fs::write(&key, "-----BEGIN PRIVATE KEY-----").unwrap();
        a.lists[SETTINGS].state.select(Some(2));
        a.settings_key(KeyCode::Enter);
        let Some(Modal::Form {
            mut fields, submit, ..
        }) = a.modal.take()
        else {
            panic!("no form");
        };
        fields[0].value = "com.x.signin".into();
        assert!(
            a.form_cmd(&submit, &fields).is_err(),
            "the team and key IDs are needed"
        );
        fields[1].value = "TEAM".into();
        fields[2].value = "KEY".into();
        fields[3].value = key.display().to_string();
        let c = a.form_cmd(&submit, &fields).unwrap();
        assert_eq!(c.stdin.as_deref(), Some("-----BEGIN PRIVATE KEY-----"));
        assert!(
            c.args.windows(2).any(|w| w[0] == "--key" && w[1] == "-"),
            "{:?}",
            c.args
        );
        let _ = std::fs::remove_file(&key);
    }

    #[test]
    fn an_unverified_address_is_verified_after_confirming() {
        let mut a = app();
        a.show(USERS);
        a.users_key(KeyCode::Char('v'));
        assert!(a.modal.is_none(), "verified already");

        a.lists[USERS].rows[0]["email_verified"] = json!(false);
        a.lists[USERS].rows[0]["blocked"] = json!(false);
        let screen = draw(&mut a, 160, 30);
        assert!(screen.contains("unverified"), "{screen}");
        a.users_key(KeyCode::Char('v'));
        let Some(Modal::Confirm { text, cmd }) = &a.modal else {
            panic!("no confirmation");
        };
        assert!(text.contains("Verify ann@x.com?"), "{text}");
        assert_eq!(&cmd.args[..], ["users", "verify", "ann@x.com"]);
    }

    #[test]
    fn the_settings_tab_turns_a_capability_off_after_confirming() {
        let mut a = app();
        a.modal_key_test(KeyCode::Char('0'));
        assert_eq!(a.tab, SETTINGS);
        let screen = draw(&mut a, 120, 30);
        assert!(screen.contains("0 Settings"), "{screen}");
        assert!(screen.contains("Ask a question"), "{screen}");

        a.modal_key_test(KeyCode::Enter);
        let Some(Modal::Confirm { text, cmd }) = &a.modal else {
            panic!("no confirmation");
        };
        assert!(text.contains("Ask a question off for everyone"), "{text}");
        assert_eq!(&cmd.args[..], ["capabilities", "off", "chat"]);

        a.modal = None;
        a.lists[SETTINGS].rows[0]["on"] = json!(false);
        a.settings_key(KeyCode::Char(' '));
        let Some(Modal::Confirm { cmd, .. }) = &a.modal else {
            panic!("no confirmation");
        };
        assert_eq!(&cmd.args[..], ["capabilities", "on", "chat"]);
    }

    #[test]
    fn a_release_is_announced_from_the_overview() {
        let mut a = app();
        assert!(newer("0.10.0", "0.9.1") && newer("v1.0", "0.99.9") && !newer("0.4.0", "0.4.0"));
        a.overview.release = json!({
            "desktop": { "latest": "0.0.1", "minimum": "", "url": "https://x/dl" },
            "ios": { "latest": "2.0.0", "minimum": "", "url": "https://apps.apple.com/app/id1" },
            "android": null,
        });
        a.overview_key(KeyCode::Char('v'));
        let Some(Modal::Pick { options, .. }) = &a.modal else {
            panic!("no choice of app");
        };
        assert_eq!(options.len(), 3);
        a.modal_key_test(KeyCode::Enter);
        let Some(Modal::Form { fields, submit, .. }) = &a.modal else {
            panic!("no form");
        };
        // This build is newer than what is announced, so it is the version offered.
        assert_eq!(fields[0].value, env!("CARGO_PKG_VERSION"));
        assert_eq!(fields[1].value, "https://x/dl");
        let c = a.form_cmd(submit, fields).unwrap();
        assert_eq!(
            c.args,
            [
                "release",
                "set",
                env!("CARGO_PKG_VERSION"),
                "--url",
                "https://x/dl",
                "--minimum",
                ""
            ]
        );

        // The iOS app: its own version and store page, never this build's version.
        a.modal = None;
        a.overview_key(KeyCode::Char('v'));
        a.modal_key_test(KeyCode::Down);
        a.modal_key_test(KeyCode::Enter);
        let Some(Modal::Form { fields, submit, .. }) = &a.modal else {
            panic!("no form");
        };
        assert_eq!(fields[0].value, "2.0.0");
        assert_eq!(fields[1].value, "https://apps.apple.com/app/id1");
        let c = a.form_cmd(submit, fields).unwrap();
        assert_eq!(&c.args[c.args.len() - 2..], ["--platform", "ios"]);

        // Only what is announced can be stopped.
        a.modal = None;
        a.overview_key(KeyCode::Char('V'));
        let Some(Modal::Pick { options, .. }) = &a.modal else {
            panic!("no choice of app");
        };
        assert_eq!(options.len(), 2, "{options:?}");
    }

    #[test]
    fn the_invites_tab_shows_each_batch_and_withdraws_one_after_confirming() {
        let mut a = app();
        a.show(INVITES);
        let screen = draw(&mut a, 160, 20);
        for want in [
            "I Invites",
            "#4",
            "Beta testers",
            "3/10",
            "$100.00",
            "until 2026-12-09",
            "x withdraw",
        ] {
            assert!(screen.contains(want), "{want}: {screen}");
        }

        a.invites_key(KeyCode::Char('x'));
        let Some(Modal::Confirm { text, cmd }) = &a.modal else {
            panic!("no confirmation");
        };
        assert!(
            text.contains("7 unused codes stop working")
                && text.contains("keep their role and credit"),
            "{text}"
        );
        assert_eq!(&cmd.args[..], ["invites", "revoke", "4"]);

        // Withdrawn already: nothing to ask.
        a.modal = None;
        let mut b = a.lists[INVITES].rows[0].clone();
        b["revoked"] = json!("2026-11-10T08:00:00Z");
        a.lists[INVITES].set(vec![b], None);
        assert!(draw(&mut a, 160, 20).contains("withdrawn"));
        a.invites_key(KeyCode::Char('x'));
        assert!(a.modal.is_none());
        assert!(matches!(&a.status, Some((t, true)) if t.contains("withdrawn already")));
    }

    #[test]
    fn a_new_batch_of_invites_is_asked_for_and_checked() {
        let mut a = app();
        a.show(INVITES);
        a.invites_key(KeyCode::Char('a'));
        let Some(Modal::Form { fields, submit, .. }) = &mut a.modal else {
            panic!("no form");
        };
        assert!(matches!(submit, Submit::Invites));
        let values: Vec<&str> = fields.iter().map(|f| f.value.as_str()).collect();
        assert_eq!(values, ["", "", "10", "30", "100"]);
        assert!(invites_args(fields).unwrap_err().contains("name"));

        fields[0].value = "  Beta testers ".into();
        assert_eq!(
            invites_args(fields).unwrap(),
            [
                "invites",
                "new",
                "--name",
                "Beta testers",
                "--count",
                "10",
                "--days",
                "30",
                "--credit",
                "100"
            ]
        );
        fields[4].value = "$12.50".into();
        assert_eq!(invites_args(fields).unwrap()[9], "12.50");
        // For an account: the name may go.
        fields[0].value = String::new();
        fields[1].value = " ann@y.co ".into();
        fields[2].value = "5".into();
        assert_eq!(
            invites_args(fields).unwrap(),
            [
                "invites", "new", "--user", "ann@y.co", "--count", "5", "--days", "30", "--credit",
                "12.50"
            ]
        );
        fields[0].value = "Ann's friends".into();
        assert_eq!(
            &invites_args(fields).unwrap()[2..6],
            ["--name", "Ann's friends", "--user", "ann@y.co"]
        );
        for (i, bad) in [
            (1, "ann"),
            (1, "a nn@y.co"),
            (2, "0"),
            (2, "1001"),
            (2, "ten"),
            (3, "0"),
            (3, "3651"),
            (4, "-5"),
            (4, "lots"),
        ] {
            let was = std::mem::replace(&mut fields[i].value, bad.into());
            assert!(invites_args(fields).is_err(), "{i} {bad}");
            fields[i].value = was;
        }

        // tinker-cli cannot run here: the form stays, with why.
        a.modal_key_test(KeyCode::Enter);
        let Some(Modal::Form { error: Some(e), .. }) = &a.modal else {
            panic!("the form closed");
        };
        assert!(e.contains("cannot run"), "{e}");
    }

    #[test]
    fn the_invite_file_says_what_the_codes_are_then_one_per_line() {
        let batch = json!({ "id": 4, "name": "Beta testers", "credit": "100.00",
            "expires": "2026-12-09T10:00:00Z" });
        let codes = ["K7QM-4XHT-9RWD".to_string(), "AB12-CD34-EF56".to_string()];
        assert_eq!(
            invite_file(&batch, &codes),
            "# TenKts invites: \"Beta testers\", 2 codes\n\
             # Each code: a power-user account with $100.00 of model credit. It works once, when\n\
             # creating an account, until 2026-12-09.\n\
             K7QM-4XHT-9RWD\n\
             AB12-CD34-EF56\n"
        );
        assert_eq!(slug("Beta testers (Nov)!"), "beta-testers-nov");
        assert_eq!(
            invite_file_name(&batch, 7),
            "tinker-invites-beta-testers-7.txt"
        );
        let ann = json!({ "name": "ann@y.co", "owner": "ann@y.co", "credit": "100.00",
            "expires": "2026-12-09T10:00:00Z" });
        assert_eq!(invite_file_name(&ann, 7), "tinker-invites-7-ann@y.co.txt");
        assert!(invite_file(&ann, &codes).contains("# For ann@y.co, to pass on to friends.\nK7QM"));
        let named = json!({ "name": "Ann's friends", "owner": "an/n@y.co" });
        assert_eq!(
            invite_file_name(&named, 7),
            "tinker-invites-ann-s-friends-7-an_n@y.co.txt"
        );
        assert_eq!(slug("  ..  "), "batch");

        let _dir_tmp = tempfile::tempdir().unwrap();

        let dir = _dir_tmp.path().to_path_buf();
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("invites.txt");
        let _ = std::fs::remove_file(&file);
        write_private(&file, "x\n").unwrap();
        // Never over a file already there.
        assert!(write_private(&file, "y\n").is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "x\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn a_batch_shows_each_code_by_its_last_four_characters() {
        let v = json!({
            "batch": { "id": 4, "name": "Beta testers", "created_by": "ze",
                "created": "2026-11-09T10:00:00Z", "expires": "2026-12-09T10:00:00Z",
                "expired": false, "credit": "100.00", "revoked": null, "codes": 3, "used": 1 },
            "codes": [
                { "ends": "9RWD", "used_by": "ann@x.com", "used": "2026-11-10T08:00:00Z", "revoked": null },
                { "ends": "EF56", "used_by": null, "used": null, "revoked": "2026-11-11T08:00:00Z" },
                { "ends": "ZZ99", "used_by": null, "used": null, "revoked": null } ] });
        let text = invite_codes_text(&v);
        for want in [
            "#4 \"Beta testers\"",
            "1 of 3",
            "$100.00 each",
            "until 2026-12-09",
            "…9RWD  used by ann@x.com on 2026-11-10 08:00",
            "…EF56  withdrawn",
            "…ZZ99  unused",
        ] {
            assert!(text.contains(want), "{want}: {text}");
        }
    }

    #[test]
    fn as_an_administrator_only_tinker_cli_runs_as_the_service_account() {
        let mut cli = Cli {
            bin: "/usr/local/bin/tinker-cli".into(),
            data: Some("/var/lib/tenkts".into()),
            run_as: None,
            sudo_expired: Default::default(),
        };
        let words = |c: &std::process::Command| -> Vec<String> {
            std::iter::once(c.get_program())
                .chain(c.get_args())
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        let args = ["users".to_string(), "list".to_string()];
        assert_eq!(
            words(&cli.command(&args)),
            [
                "/usr/local/bin/tinker-cli",
                "users",
                "list",
                "--json",
                "--data",
                "/var/lib/tenkts"
            ]
        );
        cli.run_as = Some("tenkts".into());
        let w = words(&cli.command(&args));
        // Never a password prompt from under the screen: -n.
        assert_eq!(w[..5], ["sudo", "-n", "-u", "tenkts", "--"]);
        assert_eq!(
            w[w.len() - 6..],
            [
                "/usr/local/bin/tinker-cli",
                "users",
                "list",
                "--json",
                "--data",
                "/var/lib/tenkts"
            ]
        );
    }
}
