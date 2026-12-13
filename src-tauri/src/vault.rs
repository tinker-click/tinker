//! Encryption for secrets kept in the library database (connector passwords,
//! tokens). Each secret is sealed with XChaCha20-Poly1305 before it is written,
//! so a copy of `library.sqlite` alone reveals nothing.
//!
//! Where the key comes from is the user's choice (`/security`):
//!
//! - **Keychain** (default): a random 256-bit key held in the OS credential
//!   store. No prompt; protects against someone who only gets the database file.
//! - **Password**: the key is derived from a password with Argon2id and exists
//!   only in memory. The app asks for the password at startup, and nothing
//!   about the key is stored anywhere (only a salt and a check value).

use base64::Engine;
use serde::Serialize;
use std::sync::Mutex;
use tenkts_store::Store;
use tinker_core::vault::{b64, key_from_text, new_password, Key, META_CHECK, META_MODE, META_SALT};
pub use tinker_core::vault::{open_with, random_key, seal_with, Mode};

const KEYCHAIN_SERVICE: &str = "com.gepsoft.tinker";
/// The keychain service of older versions: the vault key is carried over from it.
const OLD_KEYCHAIN_SERVICE: &str = "dev.tenkts.app";
const KEYCHAIN_USER: &str = "vault-key";

#[derive(Clone, Debug, Serialize)]
pub struct VaultStatus {
    pub mode: Mode,
    /// Password mode and not yet unlocked, or the keychain is unusable.
    pub locked: bool,
    /// Why secrets can't be stored right now, if that is the case.
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Vault {
    key: Mutex<Option<Key>>,
    error: Mutex<Option<String>>,
    /// The stored mode, once read: on a server library each read is a request,
    /// and every command checks the lock.
    mode: Mutex<Option<Mode>>,
}

fn keychain() -> keyring::Result<keyring::Entry> {
    keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_USER)
}

/// The keychain key, created on first use. `TENKTS_VAULT_KEY` (the same key,
/// base64) supplies it instead, for running with secrets from a secret
/// manager such as Bitwarden (`run-bitwarden.sh`).
fn keychain_key() -> Result<Key, String> {
    if let Ok(v) = std::env::var("TENKTS_VAULT_KEY") {
        return key_from_text(&v).ok_or_else(|| {
            "TENKTS_VAULT_KEY is not a valid key (base64 of 32 bytes).".to_string()
        });
    }
    if crate::secrets::keychain_off() {
        return Err(
            "TENKTS_NO_KEYCHAIN is set, so TENKTS_VAULT_KEY must hold the vault key.".into(),
        );
    }
    let entry = keychain().map_err(|e| e.to_string())?;
    match entry.get_password() {
        Ok(s) => b64()
            .decode(s)
            .ok()
            .and_then(|v| Key::try_from(v.as_slice()).ok())
            .ok_or_else(|| "The key in the OS keychain is damaged.".to_string()),
        Err(keyring::Error::NoEntry) => {
            // A key made by an older version (under the old service name) is still the one that opens the library.
            let old = keyring::Entry::new(OLD_KEYCHAIN_SERVICE, KEYCHAIN_USER)
                .and_then(|e| e.get_password())
                .ok()
                .filter(|s| {
                    b64()
                        .decode(s)
                        .is_ok_and(|v| Key::try_from(v.as_slice()).is_ok())
                });
            if let Some(s) = old {
                entry.set_password(&s).map_err(|e| e.to_string())?;
                return b64()
                    .decode(s)
                    .ok()
                    .and_then(|v| Key::try_from(v.as_slice()).ok())
                    .ok_or_else(|| "The key in the OS keychain is damaged.".to_string());
            }
            let k = random_key();
            entry
                .set_password(&b64().encode(k))
                .map_err(|e| e.to_string())?;
            Ok(k)
        }
        Err(e) => Err(e.to_string()),
    }
}

impl Vault {
    fn mode(cache: &dyn Store) -> Mode {
        Mode::stored(cache.meta_get(META_MODE).as_deref())
    }

    /// `mode`, read from the store only the first time.
    fn cached_mode(&self, cache: &dyn Store) -> Mode {
        *self
            .mode
            .lock()
            .unwrap()
            .get_or_insert_with(|| Self::mode(cache))
    }

    fn remember_mode(&self, mode: Option<Mode>) {
        *self.mode.lock().unwrap() = mode;
    }

    /// A vault with a fresh random key, without touching the OS keychain.
    #[cfg(test)]
    pub fn with_random_key() -> Self {
        let v = Self::default();
        v.set_key(Some(random_key()));
        v
    }

    fn set_key(&self, key: Option<Key>) {
        *self.key.lock().unwrap() = key;
    }

    fn key(&self) -> Result<Key, String> {
        (*self.key.lock().unwrap()).ok_or_else(|| {
            self.error
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| "The vault is locked.".into())
        })
    }

    /// Load the key for the stored mode. In password mode the vault stays
    /// locked until `unlock`.
    pub fn init(&self, cache: &dyn Store) {
        self.set_key(None);
        *self.error.lock().unwrap() = None;
        let mode = Self::mode(cache);
        self.remember_mode(Some(mode));
        if mode == Mode::Keychain {
            match keychain_key() {
                Ok(k) => self.set_key(Some(k)),
                Err(e) => {
                    *self.error.lock().unwrap() = Some(format!(
                        "The OS keychain is not available ({e}). Set a password in /security to store secrets."
                    ))
                }
            }
        }
    }

    pub fn status(&self, cache: &dyn Store) -> VaultStatus {
        let mode = self.cached_mode(cache);
        let unlocked = self.key.lock().unwrap().is_some();
        VaultStatus {
            mode,
            locked: !unlocked && mode == Mode::Password,
            error: self.error.lock().unwrap().clone().filter(|_| !unlocked),
        }
    }

    /// True when the app must ask for the password before anything else.
    pub fn is_locked(&self, cache: &dyn Store) -> bool {
        // With a key loaded it is open whatever the mode: no need to look it up.
        self.key.lock().unwrap().is_none() && self.cached_mode(cache) == Mode::Password
    }

    pub fn seal(&self, aad: &str, plain: &str) -> Result<String, String> {
        seal_with(&self.key()?, aad, plain)
    }

    pub fn open(&self, aad: &str, sealed: &str) -> Result<String, String> {
        open_with(&self.key()?, aad, sealed)
    }

    /// Check the password against the stored check value and keep the key.
    pub fn unlock(&self, cache: &dyn Store, password: &str) -> Result<(), String> {
        if Self::mode(cache) != Mode::Password {
            return Ok(());
        }
        let key = Self::password_key(cache, password)?;
        self.set_key(Some(key));
        Ok(())
    }

    fn password_key(cache: &dyn Store, password: &str) -> Result<Key, String> {
        tinker_core::vault::password_key(
            cache.meta_get(META_SALT).as_deref(),
            cache.meta_get(META_CHECK).as_deref(),
            password,
        )
    }

    /// Switch to a password (or change it). Existing secrets are re-sealed.
    /// `current` is required when a password is already set.
    pub fn set_password(&self, cache: &dyn Store, current: &str, new: &str) -> Result<(), String> {
        let made = new_password(new)?;
        let old = self.authorize(cache, current)?;
        let (key, salt, check) = (made.key, made.salt, made.check);
        cache
            .reseal_secrets(
                &|aad, s| {
                    let plain = open_with(&old, aad, s)?;
                    seal_with(&key, aad, &plain)
                },
                &[
                    (META_MODE, "password"),
                    (META_SALT, &salt),
                    (META_CHECK, &check),
                ],
            )
            .map_err(|e| e.to_string())?;
        self.set_key(Some(key));
        self.remember_mode(Some(Mode::Password));
        *self.error.lock().unwrap() = None;
        Ok(())
    }

    /// Go back to the keychain key. Needs the current password.
    pub fn remove_password(&self, cache: &dyn Store, current: &str) -> Result<(), String> {
        if Self::mode(cache) != Mode::Password {
            return Ok(());
        }
        let old = Self::password_key(cache, current)?;
        let key = keychain_key().map_err(|e| format!("The OS keychain is not available ({e})."))?;
        cache
            .reseal_secrets(
                &|aad, s| {
                    let plain = open_with(&old, aad, s)?;
                    seal_with(&key, aad, &plain)
                },
                &[(META_MODE, "keychain")],
            )
            .map_err(|e| e.to_string())?;
        cache.meta_delete(META_SALT);
        cache.meta_delete(META_CHECK);
        self.set_key(Some(key));
        self.remember_mode(Some(Mode::Keychain));
        *self.error.lock().unwrap() = None;
        Ok(())
    }

    /// For a forgotten password: erase every saved connector (their secrets
    /// can't be recovered) and the password itself. The library is untouched.
    pub fn reset(&self, cache: &dyn Store) {
        cache.delete_all_connectors();
        for k in [META_MODE, META_SALT, META_CHECK] {
            cache.meta_delete(k);
        }
        self.init(cache);
    }

    /// The key for the current state, verified against `current` when a
    /// password is set.
    fn authorize(&self, cache: &dyn Store, current: &str) -> Result<Key, String> {
        match Self::mode(cache) {
            Mode::Password => Self::password_key(cache, current),
            Mode::Keychain => self.key(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_lifecycle_reseals_secrets() {
        let cache = tenkts_store::SqliteStore::in_memory();
        let vault = Vault::default();
        // Start from a known key without touching the OS keychain.
        let k0 = random_key();
        vault.set_key(Some(k0));
        cache
            .set_connector_values(
                "email",
                &[(
                    "password".into(),
                    seal_with(&k0, "email/password", "pw1").unwrap(),
                    true,
                )],
            )
            .unwrap();

        vault.set_password(&cache, "", "correct horse").unwrap();
        assert_eq!(vault.status(&cache).mode, Mode::Password);
        let stored = cache.connector_values("email");
        assert_eq!(vault.open("email/password", &stored[0].1).unwrap(), "pw1");

        // A fresh process starts locked and needs the password.
        let again = Vault::default();
        again.init(&cache);
        assert!(again.is_locked(&cache));
        assert!(again.unlock(&cache, "wrong").is_err());
        again.unlock(&cache, "correct horse").unwrap();
        assert!(!again.is_locked(&cache));
        assert_eq!(again.open("email/password", &stored[0].1).unwrap(), "pw1");

        // Changing the password needs the old one.
        assert!(again
            .set_password(&cache, "nope", "another long one")
            .is_err());
        again
            .set_password(&cache, "correct horse", "another long one")
            .unwrap();
        assert!(Vault::password_key(&cache, "correct horse").is_err());
        let stored = cache.connector_values("email");
        assert_eq!(again.open("email/password", &stored[0].1).unwrap(), "pw1");
    }
}
