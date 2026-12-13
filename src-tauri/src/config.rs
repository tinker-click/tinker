//! Persistent, non-secret settings (provider, model, base URLs, effort).
//! API keys never live here; see `secrets.rs`.

use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};
use tenkts_store::api::Role;

pub use tinker_core::provider::ProviderId;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProviderSettings {
    /// Display name (custom providers only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Most model calls per request. Unset: `tinker_core::agent::MAX_STEPS`. Set in `/model-login`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_steps: Option<usize>,
    /// Context windows set for this provider's models, in tokens, by model id.
    /// A model not here gets the usual one for it. Set in `/model`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub context_windows: BTreeMap<String, usize>,
}

/// A prompt clarifier login on this computer. Any provider that answers
/// `POST {endpoint}/v1/systemone` as TypeSafe's Jev does.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClarifierSettings {
    pub name: String,
    pub endpoint: String,
    pub model: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// The provider above was picked with `/model-login` and wins over the
    /// model login the server gives. Cleared by `/model-logout`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_login: bool,
    /// `own_login` holds for anyone, not only an administrator. Picks from before
    /// that was so lack this: made offline, they were never meant to replace a
    /// server's login for someone who is not an administrator.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_login_any_role: bool,
    #[serde(default = "default_effort")]
    pub effort: String,
    /// Several tasks at once: the one in front fills the stage, the others are
    /// parked in a rail on the left. On by default; toggled with `/mode`.
    #[serde(default = "default_true")]
    pub multitask: bool,
    /// When the app on screen throws an error, send it to the model to fix,
    /// without asking. Toggled with `/auto-fix`.
    #[serde(default = "default_true")]
    pub auto_fix: bool,
    /// Offer the prompt coach's questions for a short first request (the ✎
    /// suggestion). Toggled with `/coach`.
    #[serde(default = "default_true")]
    pub coach: bool,
    /// How the coach offers its questions: off, as the ✎ suggestion while
    /// typing; on, as buttons above the message box when a short first request
    /// is sent, which must be answered (or skipped with "Do it anyway") before
    /// it goes. Set in `/settings`.
    #[serde(default)]
    pub coach_ask: bool,
    /// The coach asks the prompt clarifier (`tinker_core::clarify`) which of its
    /// questions fit a request, while typing and on sending; off, its own rules
    /// decide and the request is not sent anywhere for it. Off unless turned on
    /// in `/settings`.
    #[serde(default)]
    pub coach_clarifier: bool,
    /// Send long pictures written into an app's code to the model as short
    /// placeholders, put back in what it writes (`tinker_core::llm::stubs`).
    /// Off unless turned on in `/settings`.
    #[serde(default)]
    pub stub_app_images: bool,
    /// Send errors to the library's server (`report.rs`). A local library never
    /// sends any, whatever this says. Set in `/settings` and when creating an account.
    #[serde(default = "default_true")]
    pub error_reports: bool,
    /// Windows beside the app fill rows of this many columns (as many rows as
    /// needed). Read when a screen opens its first extra window.
    #[serde(default = "default_columns")]
    pub window_columns: usize,
    /// How often, in minutes, the inbox on the library's server is checked for
    /// apps people sent you (a notification for each new one). At least
    /// `INBOX_CHECK_MIN`. Set in `/settings`.
    #[serde(default = "default_inbox_check")]
    pub inbox_check_minutes: u32,
    /// The largest a picture the model fetches from the web may be, in KB, when it
    /// goes into the model's context: larger ones are scaled down and re-encoded
    /// to fit (`tools::image_fit`). Between `image_fit::WEB_IMAGE_KB_MIN` and `_MAX`.
    /// Set in `/settings`.
    #[serde(default = "default_web_image_kb")]
    pub web_image_kb: u32,
    /// Interface language chosen in `/settings` (`en`, `de`). Unset: follow the
    /// operating system's language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// The SoundFont every app plays through `tk.synth`, by id (`soundfonts.rs`).
    /// Unset: the built-in one. Picked in `/soundfonts`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soundfont: Option<String>,
    /// The speech model apps listen with, by id (`speech.rs`). Unset until one is
    /// installed (the first is chosen then). Picked in `/speech`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speech_model: Option<String>,
    /// The voice model apps speak with, by id. Unset: the system's voices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_model: Option<String>,
    #[serde(default)]
    pub providers: BTreeMap<String, ProviderSettings>,
    /// The prompt clarifier set up with `/classification-login`: for whoever may
    /// change the model, it wins over the server's. Its key is in the keychain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clarifier: Option<ClarifierSettings>,
    /// Where the library is kept. Absent: the SQLite file on this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage: Option<Storage>,
}

/// Where the library (apps, versions, prompts, files, settings) lives. The
/// default, `api`, keeps it on a `tenkts-server` (the public one when no
/// `api_url` is set); the access token comes from `TENKTS_API_TOKEN` or the OS
/// keychain, never from this file. `local` needs no network, and is used only
/// when the person picks it in the app or starts it with `--host-local`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Storage {
    #[serde(default)]
    pub mode: StorageMode,
    /// Base address of the server, e.g. `https://tenkts.example.com`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_url: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StorageMode {
    Local,
    #[default]
    Api,
}

fn default_effort() -> String {
    "high".into()
}

fn default_true() -> bool {
    true
}

fn default_columns() -> usize {
    crate::screen::DEFAULT_COLUMNS
}

/// The shortest and longest wait between inbox checks, in minutes.
pub const INBOX_CHECK_MIN: u32 = 3;
pub const INBOX_CHECK_MAX: u32 = 24 * 60;

fn default_inbox_check() -> u32 {
    10
}

pub fn clamp_inbox_check(minutes: u32) -> u32 {
    minutes.clamp(INBOX_CHECK_MIN, INBOX_CHECK_MAX)
}

/// Holds a web picture's size limit between `image_fit::WEB_IMAGE_KB_MIN` and `_MAX`.
pub use tinker_core::image_fit::clamp_web_image_kb;

fn default_web_image_kb() -> u32 {
    tinker_core::image_fit::WEB_IMAGE_KB_DEFAULT
}

/// The most model calls a request can be allowed.
pub const MAX_STEPS_LIMIT: usize = 1000;

/// A context window in the range the app accepts.
pub fn clamp_context_window(tokens: usize) -> usize {
    use tinker_core::llm::context::{MAX_WINDOW, MIN_WINDOW};
    tokens.clamp(MIN_WINDOW, MAX_WINDOW)
}

pub fn clamp_max_steps(steps: usize) -> usize {
    steps.clamp(1, MAX_STEPS_LIMIT)
}

impl Default for Config {
    fn default() -> Self {
        Self {
            provider: None,
            own_login: false,
            own_login_any_role: false,
            effort: default_effort(),
            multitask: true,
            auto_fix: true,
            coach: true,
            coach_ask: false,
            coach_clarifier: false,
            stub_app_images: false,
            error_reports: true,
            window_columns: default_columns(),
            inbox_check_minutes: default_inbox_check(),
            web_image_kb: default_web_image_kb(),
            language: None,
            soundfont: None,
            speech_model: None,
            voice_model: None,
            providers: BTreeMap::new(),
            clarifier: None,
            storage: None,
        }
    }
}

/// `TENKTS_HOME` relocates settings and the app library (handy for development).
pub fn home_override() -> Option<PathBuf> {
    std::env::var_os("TENKTS_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

pub use tinker_core::provider::EFFORTS;

pub use tinker_core::prompt::LANGUAGES;

/// Name of the per-user folder under the OS config/data directory.
pub const APP_DIR: &str = "Tinker";

/// `<base>/Tinker`, first renaming a `<base>/TenKts` folder left by an older
/// version so settings and the library carry over.
pub fn app_dir_in(base: PathBuf) -> PathBuf {
    let new = base.join(APP_DIR);
    let old = base.join("TenKts");
    if !new.exists() && old.is_dir() {
        let _ = std::fs::rename(&old, &new);
    }
    new
}

impl Config {
    /// The `[storage]` section, or the web library when it is absent: a new
    /// installation (or one reset) starts in web mode.
    pub fn storage_or_default(&self) -> Storage {
        self.storage.clone().unwrap_or_default()
    }

    pub fn path() -> PathBuf {
        home_override()
            .or_else(|| dirs::config_dir().map(app_dir_in))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("config.toml")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, toml::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn provider(&self) -> Option<ProviderId> {
        self.provider.as_deref().and_then(ProviderId::from_key)
    }

    pub fn settings(&self, p: ProviderId) -> ProviderSettings {
        self.providers.get(p.key()).cloned().unwrap_or_default()
    }

    pub fn settings_mut(&mut self, p: ProviderId) -> &mut ProviderSettings {
        self.providers.entry(p.key().to_string()).or_default()
    }

    /// Every custom provider the user has defined, in key order.
    pub fn custom_providers(&self) -> Vec<ProviderId> {
        self.providers
            .keys()
            .filter(|k| k.as_str() == "custom" || k.starts_with("custom:"))
            .filter_map(|k| ProviderId::from_key(k))
            .collect()
    }

    /// All providers to offer: the built-ins, then the custom ones.
    pub fn all_providers(&self) -> Vec<ProviderId> {
        let mut all = ProviderId::BUILTIN.to_vec();
        all.extend(self.custom_providers());
        all
    }

    pub fn label(&self, p: ProviderId) -> String {
        match p {
            ProviderId::Custom(_) => self
                .settings(p)
                .name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| p.label().to_string()),
            _ => p.label().to_string(),
        }
    }

    /// A fresh config key for a custom provider called `name`.
    pub fn new_custom_key(&self, name: &str) -> String {
        let slug: String = name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect::<String>()
            .split('-')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let slug = if slug.is_empty() {
            "provider".into()
        } else {
            slug
        };
        let mut key = format!("custom:{slug}");
        let mut n = 2;
        while self.providers.contains_key(&key) {
            key = format!("custom:{slug}-{n}");
            n += 1;
        }
        key
    }

    pub fn base_url(&self, p: ProviderId) -> String {
        self.settings(p)
            .base_url
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| p.default_base_url().to_string())
            .trim_end_matches('/')
            .to_string()
    }

    pub fn model(&self, p: ProviderId) -> Option<String> {
        self.settings(p)
            .model
            .filter(|m| !m.trim().is_empty())
            .or_else(|| p.default_model().map(str::to_string))
    }

    /// The provider picked with `/model-login` wins over the server's model login.
    pub fn own_login_wins(&self, role: Role) -> bool {
        self.own_login
            && self.provider().is_some()
            && (role.changes_model() || (role.picks_provider() && self.own_login_any_role))
    }

    /// The context window set for `model`; 0: the usual one for it.
    pub fn context_window(&self, p: ProviderId, model: &str) -> usize {
        self.settings(p)
            .context_windows
            .get(model.trim())
            .copied()
            .unwrap_or(0)
    }

    /// Set (0: clear) the context window of `model`.
    pub fn set_context_window(&mut self, p: ProviderId, model: &str, tokens: usize) {
        let windows = &mut self.settings_mut(p).context_windows;
        match tokens {
            0 => windows.remove(model.trim()),
            n => windows.insert(model.trim().to_string(), clamp_context_window(n)),
        };
    }

    /// A hand-edited config may hold a limit out of range.
    pub fn max_steps(&self, p: ProviderId) -> usize {
        self.settings(p)
            .max_steps
            .map_or(tinker_core::agent::MAX_STEPS, clamp_max_steps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_provider_picked_by_an_earlier_version_stays_an_administrators_only() {
        let old: Config = toml::from_str("provider = \"anthropic\"\nown_login = true").unwrap();
        assert!(old.own_login_wins(Role::Administrator));
        assert!(!old.own_login_wins(Role::User));
        assert!(!old.own_login_wins(Role::PowerUser));

        let mut c = old;
        c.own_login_any_role = true;
        assert!(c.own_login_wins(Role::User));
        assert!(!c.own_login_wins(Role::Guest));
        c.own_login = false;
        assert!(!c.own_login_wins(Role::Administrator));
        c.own_login = true;
        c.provider = None;
        assert!(!c.own_login_wins(Role::Administrator));
    }

    #[test]
    fn context_windows_are_per_model_and_kept_in_range() {
        let mut c = Config::default();
        let p = ProviderId::OpenCodeGo;
        assert_eq!(c.context_window(p, "kimi-k2"), 0);
        c.set_context_window(p, "kimi-k2", 256_000);
        c.set_context_window(p, "glm-5", 10);
        c.set_context_window(p, "openai/gpt-5.1", 400_000);
        let back: Config = toml::from_str(&toml::to_string_pretty(&c).unwrap()).unwrap();
        assert_eq!(back.context_window(p, "kimi-k2"), 256_000);
        assert_eq!(
            back.context_window(p, "glm-5"),
            tinker_core::llm::context::MIN_WINDOW
        );
        assert_eq!(back.context_window(p, "openai/gpt-5.1"), 400_000);
        assert_eq!(back.context_window(ProviderId::Anthropic, "kimi-k2"), 0);
        c.set_context_window(p, "kimi-k2", 0);
        assert_eq!(c.context_window(p, "kimi-k2"), 0);
    }

    #[test]
    fn max_steps_is_per_provider_and_kept_in_range() {
        let mut c = Config::default();
        assert_eq!(c.max_steps(ProviderId::OpenCodeGo), 30);
        c.settings_mut(ProviderId::OpenCodeGo).max_steps = Some(300);
        let back: Config = toml::from_str(&toml::to_string_pretty(&c).unwrap()).unwrap();
        assert_eq!(back.max_steps(ProviderId::OpenCodeGo), 300);
        assert_eq!(back.max_steps(ProviderId::Anthropic), 30);
        c.settings_mut(ProviderId::OpenCodeGo).max_steps = Some(0);
        assert_eq!(c.max_steps(ProviderId::OpenCodeGo), 1);
        c.settings_mut(ProviderId::OpenCodeGo).max_steps = Some(1_000_000);
        assert_eq!(c.max_steps(ProviderId::OpenCodeGo), MAX_STEPS_LIMIT);
    }

    #[test]
    fn roundtrips_through_toml() {
        let mut c = Config {
            provider: Some("opencode-go".into()),
            ..Default::default()
        };
        c.settings_mut(ProviderId::OpenCodeGo).model = Some("kimi-k2".into());
        let back: Config = toml::from_str(&toml::to_string_pretty(&c).unwrap()).unwrap();
        assert_eq!(back.provider(), Some(ProviderId::OpenCodeGo));
        assert_eq!(
            back.model(ProviderId::OpenCodeGo).as_deref(),
            Some("kimi-k2")
        );
        assert_eq!(
            back.base_url(ProviderId::OpenCodeGo),
            "https://opencode.ai/zen/go/v1"
        );
    }

    #[test]
    fn a_clarifier_login_roundtrips_without_its_key() {
        let login = ClarifierSettings {
            name: "Jev".into(),
            endpoint: "https://api.typesafe.ai".into(),
            model: "jev-latest".into(),
        };
        let c = Config {
            clarifier: Some(login.clone()),
            ..Default::default()
        };
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(!text.contains("api_key"));
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.clarifier, Some(login));
        // An older config has none.
        let old: Config = toml::from_str("provider = \"anthropic\"").unwrap();
        assert!(old.clarifier.is_none());
    }

    #[test]
    fn anthropic_has_default_model() {
        let c = Config::default();
        assert_eq!(
            c.model(ProviderId::Anthropic).as_deref(),
            Some("claude-opus-5-5")
        );
        assert_eq!(c.model(ProviderId::OpenAi), None);
    }

    #[test]
    fn storage_defaults_to_web_and_reads_the_sections() {
        // No [storage] section at all: the library on the server.
        let c: Config = toml::from_str("provider = \"anthropic\"").unwrap();
        assert!(c.storage.is_none());
        assert_eq!(c.storage_or_default().mode, StorageMode::Api);
        // Local only when it was chosen.
        let c: Config = toml::from_str("[storage]\nmode = \"local\"").unwrap();
        assert_eq!(c.storage_or_default().mode, StorageMode::Local);
        // An old [remote_db] section is ignored, not an error.
        let c: Config = toml::from_str(
            "[remote_db]
host = \"h\"
database = \"d\"
user = \"u\"",
        )
        .unwrap();
        assert!(c.storage.is_none());

        let c: Config = toml::from_str(
            "[storage]
mode = \"api\"
api_url = \"https://x.example\"",
        )
        .unwrap();
        let st = c.storage.unwrap();
        assert_eq!(st.mode, StorageMode::Api);
        assert_eq!(st.api_url.as_deref(), Some("https://x.example"));
    }
}
