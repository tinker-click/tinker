//! What the terminal UI remembers between runs, in `eval.json` in Tinker's
//! folder (next to the desktop's `config.toml`): the model logins (a name, a
//! provider, its endpoint and the models picked for it), the prompts written
//! here, and what was ticked last. API keys never go in the file: each login's
//! key is in the OS keychain, and a login without one can use the key the
//! desktop app keeps for its provider. With `TENKTS_NO_KEYCHAIN` set the
//! keychain is left alone and keys last until the UI quits.

use crate::prompts::Prompt;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tinker_core::provider::ProviderId;

/// The eval's own keychain entries, one per login name.
const SERVICE: &str = "com.gepsoft.tinker.eval";
/// Where the desktop app keeps its key for each provider.
const DESKTOP_SERVICE: &str = "com.gepsoft.tinker";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Login {
    pub name: String,
    /// A provider key (`anthropic`, `local`, `custom:<name>`, …).
    pub provider: String,
    /// Empty: the provider's default endpoint.
    #[serde(default)]
    pub base_url: String,
    /// Model ids added by hand (the provider may not list them).
    #[serde(default)]
    pub models: Vec<String>,
    /// The models ticked for the next run.
    #[serde(default)]
    pub ticked: Vec<String>,
    /// Left out of the next run (its models stay ticked).
    #[serde(default)]
    pub off: bool,
    #[serde(skip)]
    pub key: String,
    #[serde(skip)]
    pub key_from: KeyFrom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyFrom {
    #[default]
    None,
    /// The login's own keychain entry.
    Keychain,
    /// The desktop app's key for the provider.
    Desktop,
    /// Typed this session, not kept (no keychain).
    Memory,
}

impl Login {
    pub fn provider_id(&self) -> Option<ProviderId> {
        ProviderId::from_key(&self.provider)
    }

    pub fn needs_key(&self) -> bool {
        self.provider_id().is_some_and(ProviderId::needs_key)
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default)]
    pub logins: Vec<Login>,
    /// Prompts written or put together in the UI.
    #[serde(default)]
    pub prompts: Vec<Prompt>,
    /// Prompt files added to the list.
    #[serde(default)]
    pub prompt_files: Vec<String>,
    /// Ids of the prompts ticked last.
    #[serde(default)]
    pub ticked_prompts: Vec<String>,
    /// System prompt files added to the list.
    #[serde(default)]
    pub system_files: Vec<String>,
    /// Ids of the system prompts ticked last.
    #[serde(default)]
    pub ticked_systems: Vec<String>,
}

/// The file and the keychain. `path` and `keychain` are off in tests.
pub struct Store {
    path: Option<PathBuf>,
    keychain: bool,
}

/// Tinker's folder: `TENKTS_HOME`, else `Tinker` in the OS config folder.
pub fn app_dir() -> PathBuf {
    std::env::var_os("TENKTS_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::config_dir().map(|d| d.join("Tinker")))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn keychain_off() -> bool {
    std::env::var("TENKTS_NO_KEYCHAIN").is_ok_and(|v| !v.trim().is_empty() && v.trim() != "0")
}

impl Store {
    pub fn open() -> Store {
        Store {
            path: Some(app_dir().join("eval.json")),
            keychain: !keychain_off(),
        }
    }

    /// Nothing read or written: for tests.
    #[cfg(test)]
    pub fn memory() -> Store {
        Store {
            path: None,
            keychain: false,
        }
    }

    pub fn keychain(&self) -> bool {
        self.keychain
    }

    pub fn path(&self) -> Option<&PathBuf> {
        self.path.as_ref()
    }

    /// The saved state with each login's key looked up.
    pub fn load(&self) -> Saved {
        let mut saved: Saved = self
            .path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        for l in &mut saved.logins {
            self.find_key(l);
        }
        saved
    }

    pub fn save(&self, saved: &Saved) -> Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(saved)?)
            .with_context(|| format!("saving {}", path.display()))
    }

    /// The login's own key, else the desktop app's for its provider.
    pub fn find_key(&self, l: &mut Login) {
        if !self.keychain {
            return;
        }
        if let Some(k) = get(SERVICE, &l.name) {
            l.key = k;
            l.key_from = KeyFrom::Keychain;
        } else if let Some(k) = l
            .provider_id()
            .filter(|p| p.needs_key())
            .and_then(|p| get(DESKTOP_SERVICE, p.key()))
        {
            l.key = k;
            l.key_from = KeyFrom::Desktop;
        } else {
            l.key.clear();
            l.key_from = KeyFrom::None;
        }
    }

    /// Keep `key` as the login's own (an empty key removes it, and the
    /// desktop's key is used again if there is one).
    pub fn set_key(&self, l: &mut Login, key: &str) -> Result<()> {
        if !self.keychain {
            l.key = key.to_string();
            l.key_from = if key.is_empty() {
                KeyFrom::None
            } else {
                KeyFrom::Memory
            };
            return Ok(());
        }
        let entry = keyring::Entry::new(SERVICE, &l.name)?;
        if key.is_empty() {
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => {}
                Err(e) => return Err(e.into()),
            }
        } else {
            entry.set_password(key)?;
        }
        self.find_key(l);
        Ok(())
    }

    /// Move the login's own key to its new name.
    pub fn rename(&self, l: &mut Login, name: &str) -> Result<()> {
        let own = (l.key_from == KeyFrom::Keychain).then(|| l.key.clone());
        if own.is_some() {
            self.set_key(l, "")?;
        }
        l.name = name.to_string();
        match own {
            Some(k) => self.set_key(l, &k),
            None => Ok(()),
        }
    }

    /// Forget the login's own key.
    pub fn forget(&self, l: &mut Login) -> Result<()> {
        if l.key_from == KeyFrom::Keychain {
            self.set_key(l, "")?;
        }
        Ok(())
    }
}

fn get(service: &str, user: &str) -> Option<String> {
    keyring::Entry::new(service, user)
        .ok()?
        .get_password()
        .ok()
        .filter(|k| !k.is_empty())
}
