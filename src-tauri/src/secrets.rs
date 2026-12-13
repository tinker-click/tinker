//! API keys live in the OS keychain (Windows Credential Manager, macOS Keychain,
//! Secret Service on Linux). Provider-specific environment variables win if set,
//! so a secret manager can supply them instead (`run-bitwarden.sh` starts
//! TenKts with them from Bitwarden). With `TENKTS_NO_KEYCHAIN=1` TenKts never
//! touches the keychain: keys come only from the environment.

use crate::config::ProviderId;
use keyring::Entry;
use std::sync::Mutex;

const SERVICE: &str = "com.gepsoft.tinker";

/// True when `TENKTS_NO_KEYCHAIN` is set (to anything but 0): secrets come
/// only from the environment, and nothing is read from or written to the keychain.
pub fn keychain_off() -> bool {
    std::env::var("TENKTS_NO_KEYCHAIN").is_ok_and(|v| !v.trim().is_empty() && v.trim() != "0")
}

const KEYCHAIN_OFF: &str = "Tinker is running without the keychain (TENKTS_NO_KEYCHAIN). Keep this key in your secret manager and pass it in the environment (see run-bitwarden.sh).";

/// A non-empty environment variable.
fn env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn entry(p: ProviderId) -> keyring::Result<Entry> {
    Entry::new(SERVICE, p.key())
}

pub fn get(p: ProviderId) -> Option<String> {
    if let Some(v) = p.env_key().and_then(env) {
        return Some(v);
    }
    if keychain_off() {
        return None;
    }
    entry(p).ok()?.get_password().ok().filter(|k| !k.is_empty())
}

pub fn set(p: ProviderId, key: &str) -> anyhow::Result<()> {
    anyhow::ensure!(!keychain_off(), KEYCHAIN_OFF);
    entry(p)?.set_password(key)?;
    Ok(())
}

pub fn delete(p: ProviderId) -> anyhow::Result<()> {
    if keychain_off() {
        return Ok(());
    }
    match entry(p)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// The key of the prompt clarifier set up with `/classification-login`.
/// `TENKTS_CLARIFIER_KEY` overrides it.
const CLARIFIER_KEY: &str = "clarifier";

pub fn clarifier_key() -> Option<String> {
    if let Some(v) = env("TENKTS_CLARIFIER_KEY") {
        return Some(v);
    }
    if keychain_off() {
        return None;
    }
    Entry::new(SERVICE, CLARIFIER_KEY)
        .ok()?
        .get_password()
        .ok()
        .filter(|k| !k.is_empty())
}

pub fn set_clarifier_key(key: &str) -> anyhow::Result<()> {
    anyhow::ensure!(!keychain_off(), KEYCHAIN_OFF);
    Entry::new(SERVICE, CLARIFIER_KEY)?.set_password(key)?;
    Ok(())
}

pub fn delete_clarifier_key() -> anyhow::Result<()> {
    if keychain_off() {
        return Ok(());
    }
    match Entry::new(SERVICE, CLARIFIER_KEY)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// Session token of the person signed in to the API server that keeps the
/// library (`[storage] mode = "api"`). `TENKTS_API_TOKEN` overrides it.
const API_TOKEN_KEY: &str = "api-token";
/// Without the keychain, a sign-in lasts until TenKts quits.
static SESSION: Mutex<Option<String>> = Mutex::new(None);

pub fn api_token() -> Option<String> {
    if let Some(v) = env("TENKTS_API_TOKEN") {
        return Some(v);
    }
    if keychain_off() {
        return SESSION.lock().unwrap().clone();
    }
    Entry::new(SERVICE, API_TOKEN_KEY)
        .ok()?
        .get_password()
        .ok()
        .filter(|k| !k.is_empty())
}

pub fn set_api_token(token: &str) -> anyhow::Result<()> {
    if keychain_off() {
        *SESSION.lock().unwrap() = Some(token.to_string());
        return Ok(());
    }
    Entry::new(SERVICE, API_TOKEN_KEY)?.set_password(token)?;
    Ok(())
}

/// A secret of our own under `name` (the GUN key pair of an account, say). Without the
/// keychain it lasts until Tinker quits.
static NAMED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

pub fn named(name: &str) -> Option<String> {
    if keychain_off() {
        return NAMED
            .lock()
            .unwrap()
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone());
    }
    Entry::new(SERVICE, name)
        .ok()?
        .get_password()
        .ok()
        .filter(|k| !k.is_empty())
}

pub fn set_named(name: &str, value: &str) -> anyhow::Result<()> {
    if keychain_off() {
        let mut kept = NAMED.lock().unwrap();
        kept.retain(|(n, _)| n != name);
        kept.push((name.to_string(), value.to_string()));
        return Ok(());
    }
    Entry::new(SERVICE, name)?.set_password(value)?;
    Ok(())
}

/// Session token of the person signed in to the public gallery server (a web account;
/// the library itself stays on this computer).
const WEB_TOKEN_KEY: &str = "web-token";
static WEB_SESSION: Mutex<Option<String>> = Mutex::new(None);

pub fn web_token() -> Option<String> {
    if keychain_off() {
        return WEB_SESSION.lock().unwrap().clone();
    }
    Entry::new(SERVICE, WEB_TOKEN_KEY)
        .ok()?
        .get_password()
        .ok()
        .filter(|k| !k.is_empty())
}

pub fn set_web_token(token: &str) -> anyhow::Result<()> {
    if keychain_off() {
        *WEB_SESSION.lock().unwrap() = Some(token.to_string());
        return Ok(());
    }
    Entry::new(SERVICE, WEB_TOKEN_KEY)?.set_password(token)?;
    Ok(())
}

pub fn delete_api_token() {
    *SESSION.lock().unwrap() = None;
    if keychain_off() {
        return;
    }
    if let Ok(e) = Entry::new(SERVICE, API_TOKEN_KEY) {
        let _ = e.delete_credential();
    }
}
