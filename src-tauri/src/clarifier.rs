//! The prompt clarifier on the desktop (see `tinker_core::clarify`): the login
//! the server gave, kept in memory only, or the one set up on this computer with
//! `/classification-login`. `AppState::clarifier_in_use` says which applies;
//! `coach_match` asks it first and falls back to the coach's own rules.

use crate::config::{ClarifierSettings, Config};
use crate::secrets;
use std::sync::Arc;
use tenkts_store::ApiStore;
use tinker_core::clarify::{Clarifier, Login};

/// Ask the server for its clarifier. `None` when it has none, has it off, or
/// could not be asked (said on stderr).
pub fn fetch(api: &ApiStore) -> Option<Arc<Clarifier>> {
    let login = api.clarifier_login().unwrap_or_else(|e| {
        eprintln!("tenkts: could not get the prompt clarifier: {e}");
        None
    })?;
    Some(Arc::new(Clarifier::new(Login {
        endpoint: login.endpoint,
        api_key: login.api_key,
        model: login.model,
    })))
}

/// The clarifier set up on this computer. `None` when there is none, or its key
/// is gone from the keychain.
pub fn own(cfg: &Config) -> Option<Arc<Clarifier>> {
    let c = cfg.clarifier.as_ref()?;
    Some(Arc::new(Clarifier::new(login(
        c,
        secrets::clarifier_key()?,
    ))))
}

/// Which clarifier to ask: the one on this computer counts only for whoever may
/// change the model, so someone else signing in here keeps the server's.
pub fn in_use<T>(changes_model: bool, own: Option<T>, server: Option<T>) -> Option<T> {
    own.filter(|_| changes_model).or(server)
}

pub fn login(c: &ClarifierSettings, api_key: String) -> Login {
    Login {
        endpoint: c.endpoint.clone(),
        api_key,
        model: c.model.clone(),
    }
}

/// The card's fields as settings, tidied. The address may be pasted with its
/// `/v1`, which `clarify::url` adds.
pub fn settings(name: &str, endpoint: &str, model: &str) -> Result<ClarifierSettings, String> {
    let endpoint = endpoint.trim().trim_end_matches('/');
    let endpoint = endpoint.strip_suffix("/v1").unwrap_or(endpoint);
    let c = ClarifierSettings {
        name: name.trim().to_string(),
        endpoint: endpoint.trim_end_matches('/').to_string(),
        model: model.trim().to_string(),
    };
    if c.name.is_empty() || c.endpoint.is_empty() || c.model.is_empty() {
        return Err("Fill in the name, address and model.".into());
    }
    let web = ["https://", "http://"].iter().any(|s| {
        c.endpoint
            .strip_prefix(s)
            .is_some_and(|host| !host.is_empty())
    });
    if !web {
        return Err("Enter the address as a web address, e.g. https://api.typesafe.ai".into());
    }
    Ok(c)
}

/// The stored key was given for the saved address: it is not sent to another
/// one unless the person types it again.
pub fn key_must_be_typed(saved: Option<&ClarifierSettings>, endpoint: &str) -> bool {
    saved.is_some_and(|s| s.endpoint != endpoint)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_login_here_wins_only_for_whoever_may_change_the_model() {
        assert_eq!(in_use(true, Some("own"), Some("server")), Some("own"));
        assert_eq!(in_use(false, Some("own"), Some("server")), Some("server"));
        assert_eq!(in_use(false, Some("own"), None), None);
        // After logging out: the server's again.
        assert_eq!(in_use(true, None, Some("server")), Some("server"));
    }

    #[test]
    fn the_cards_fields_are_tidied() {
        let c = settings(" Jev ", " https://api.typesafe.ai/v1/ ", " jev-latest ").unwrap();
        assert_eq!(c.name, "Jev");
        assert_eq!(c.endpoint, "https://api.typesafe.ai");
        assert_eq!(c.model, "jev-latest");
    }

    #[test]
    fn every_field_is_needed_and_the_address_must_be_a_web_address() {
        assert!(settings("", "https://a.example", "m").is_err());
        assert!(settings("n", "", "m").is_err());
        assert!(settings("n", "https://a.example", "").is_err());
        assert!(settings("n", "a.example", "m").is_err());
        assert!(settings("n", "https://", "m").is_err());
        assert!(settings("n", "file:///etc", "m").is_err());
        assert!(settings("n", "http://localhost:8080", "m").is_ok());
    }

    #[test]
    fn the_stored_key_stays_with_its_address() {
        let saved = settings("n", "https://a.example", "m").unwrap();
        assert!(!key_must_be_typed(None, "https://b.example"));
        assert!(!key_must_be_typed(Some(&saved), "https://a.example"));
        assert!(key_must_be_typed(Some(&saved), "https://b.example"));
    }
}
