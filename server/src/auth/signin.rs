//! Google, GitHub and Apple sign-in set in the database (`tinker-cli signin`, the Settings
//! tab of `tinker-tui`). Set there, a provider wins over its `TENKTS_SERVER_<NAME>_*`; it is
//! read on each use, so a change needs no restart. The client secret (for Apple, the `.p8`
//! key) is sealed like the API keys of the model logins. Every provider sends the browser
//! back to `TENKTS_SERVER_PUBLIC_URL`, so one set here is offered only when that is set.

use super::{err, now, AppleKey, Auth, Provider};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

/// The providers that can be set, in the order they are offered.
pub const NAMES: [&str; 3] = ["google", "github", "apple"];

/// The row in `server_settings` (`signin.<name>`): the secret sealed.
#[derive(Serialize, Deserialize)]
struct Stored {
    client_id: String,
    /// Google and GitHub: the client secret. Apple: the `.p8` key.
    secret: String,
    /// Apple only.
    #[serde(default)]
    team_id: String,
    /// Apple only.
    #[serde(default)]
    key_id: String,
}

/// What `set_signin` changes. `secret: None` keeps the one set before.
pub struct SigninChange {
    pub provider: String,
    pub client_id: String,
    pub secret: Option<String>,
    /// Apple only.
    pub team_id: String,
    /// Apple only.
    pub key_id: String,
}

fn key(name: &str) -> String {
    format!("signin.{name}")
}

fn known(name: &str) -> Result<&'static str, String> {
    NAMES
        .into_iter()
        .find(|n| *n == name)
        .ok_or_else(|| format!("the providers are google, github and apple, not \"{name}\""))
}

impl Auth {
    /// The sign-in with `name`: the one set in the database, else the environment's.
    pub fn provider(&self, name: &str) -> Option<Provider> {
        match self.stored_signin_row(name) {
            Ok(Some(raw)) => {
                if let Some(p) = self.cached_provider(name, &raw) {
                    return Some(p);
                }
            }
            Ok(None) => {}
            Err(e) => eprintln!("warning: cannot read the {name} sign-in settings: {e}"),
        }
        self.providers.iter().find(|p| p.name == name).cloned()
    }

    /// The providers people can sign in with now, in the order they are offered.
    pub fn active_providers(&self) -> Vec<Provider> {
        NAMES.iter().filter_map(|n| self.provider(n)).collect()
    }

    /// The provider built from a stored row; built once per row. `None` when it does not
    /// work, or when there is no public address for the provider to send the browser back to.
    fn cached_provider(&self, name: &str, raw: &str) -> Option<Provider> {
        let mut cache = self.signin_cache.lock().unwrap();
        if let Some((seen, p)) = cache.get(name) {
            if seen == raw {
                return p.clone();
            }
        }
        let built = if self.public_url.is_empty() {
            Err(
                "TENKTS_SERVER_PUBLIC_URL is not set, so the browser has nowhere to come back to"
                    .to_string(),
            )
        } else {
            self.provider_from(name, raw)
        };
        let p = built
            .map_err(|e| {
                eprintln!("warning: the {name} sign-in set in the database is not offered: {e}")
            })
            .ok();
        cache.insert(name.to_string(), (raw.to_string(), p.clone()));
        p
    }

    fn provider_from(&self, name: &str, raw: &str) -> Result<Provider, String> {
        let s: Stored = serde_json::from_str(raw)
            .map_err(|e| format!("the {name} sign-in settings are damaged: {e}"))?;
        let secret = self.sealer.open(&key(name), &s.secret).map_err(|_| {
            format!("cannot decrypt the {name} secret: wrong model-logins.key or TENKTS_SERVER_SECRET? Set it again")
        })?;
        build(known(name)?, s.client_id, secret, s.team_id, s.key_id)
    }

    /// Set a provider's sign-in. Checked as far as it can be without reaching the provider
    /// (Apple's key must be a `.p8` key). Returns the provider's name.
    pub fn set_signin(&self, change: SigninChange) -> Result<&'static str, String> {
        let name = known(change.provider.trim())?;
        let client_id = change.client_id.trim().to_string();
        let (team_id, key_id) = (
            change.team_id.trim().to_string(),
            change.key_id.trim().to_string(),
        );
        let secret = match change
            .secret
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            Some(s) => s,
            None => match self.stored_signin_row(name)? {
                Some(raw) => {
                    let s: Stored = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
                    self.sealer.open(&key(name), &s.secret).map_err(|_| {
                        format!("cannot decrypt the {name} secret set before: give it again")
                    })?
                }
                None => {
                    return Err(if name == "apple" {
                        "the Sign in with Apple key (.p8) is missing".into()
                    } else {
                        format!("the {name} client secret is missing")
                    })
                }
            },
        };
        // Built here so what cannot work is refused now, not at the first sign-in.
        build(
            name,
            client_id.clone(),
            secret.clone(),
            team_id.clone(),
            key_id.clone(),
        )?;
        let stored = Stored {
            client_id,
            secret: self.sealer.seal(&key(name), &secret)?,
            team_id,
            key_id,
        };
        let raw = serde_json::to_string(&stored).map_err(|e| e.to_string())?;
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO server_settings (key, value, set_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = ?2, set_at = ?3",
                params![key(name), raw, now()],
            )
            .map_err(err)?;
        Ok(name)
    }

    /// Forget a provider's sign-in set in the database: the environment's applies again.
    /// Whether there was one.
    pub fn clear_signin(&self, name: &str) -> Result<bool, String> {
        let name = known(name)?;
        self.db
            .lock()
            .unwrap()
            .execute("DELETE FROM server_settings WHERE key = ?1", [key(name)])
            .map(|n| n > 0)
            .map_err(err)
    }

    fn stored_signin_row(&self, name: &str) -> Result<Option<String>, String> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT value FROM server_settings WHERE key = ?1",
                [key(name)],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)
    }
}

/// The provider, or why it cannot work.
fn build(
    name: &'static str,
    client_id: String,
    secret: String,
    team_id: String,
    key_id: String,
) -> Result<Provider, String> {
    if client_id.is_empty() {
        return Err(if name == "apple" {
            "the Services ID is missing, e.g. com.example.tinker.signin".into()
        } else {
            format!("the {name} client ID is missing")
        });
    }
    match name {
        "google" => Ok(Provider::google(client_id, secret)),
        "github" => Ok(Provider::github(client_id, secret)),
        _ => {
            if team_id.is_empty() || key_id.is_empty() {
                return Err("Sign in with Apple needs the team ID and the key ID too".into());
            }
            let key = AppleKey::new(team_id, key_id, &secret)?;
            Ok(Provider::apple(client_id, key))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Allow;

    fn google(id: &str, secret: Option<&str>) -> SigninChange {
        SigninChange {
            provider: "google".into(),
            client_id: id.into(),
            secret: secret.map(Into::into),
            team_id: String::new(),
            key_id: String::new(),
        }
    }

    #[test]
    fn the_database_wins_over_the_environment_and_needs_no_restart() {
        let env = Provider::github("env-id".into(), "env-secret".into());
        let auth = Auth::in_memory(vec![env], "https://x", Allow::parse("*"));
        assert_eq!(auth.provider_names(), ["github", "password"]);

        assert_eq!(
            auth.set_signin(google("g-id", Some("g-secret"))).unwrap(),
            "google"
        );
        assert_eq!(auth.provider_names(), ["google", "github", "password"]);
        assert_eq!(auth.provider("google").unwrap().client_id, "g-id");
        assert!(auth.start("google").is_ok());

        let raw = auth.stored_signin_row("google").unwrap().unwrap();
        assert!(!raw.contains("g-secret"), "the secret is sealed: {raw}");

        // A new client ID keeps the secret when none is given.
        auth.set_signin(google("g-id-2", None)).unwrap();
        let p = auth.provider("google").unwrap();
        assert_eq!(
            (p.client_id.as_str(), p.client_secret.as_str()),
            ("g-id-2", "g-secret")
        );

        // Set here, GitHub wins over the environment's; cleared, the environment's is back.
        auth.set_signin(SigninChange {
            provider: "github".into(),
            ..google("db-id", Some("db-secret"))
        })
        .unwrap();
        assert_eq!(auth.provider("github").unwrap().client_id, "db-id");
        assert!(auth.clear_signin("github").unwrap());
        assert_eq!(auth.provider("github").unwrap().client_id, "env-id");
        assert!(!auth.clear_signin("github").unwrap());

        assert!(auth.clear_signin("google").unwrap());
        assert_eq!(auth.provider_names(), ["github", "password"]);
    }

    #[test]
    fn what_cannot_work_is_refused() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        assert!(auth.set_signin(google("", Some("s"))).is_err());
        assert!(
            auth.set_signin(google("id", None)).is_err(),
            "no secret yet"
        );
        assert!(auth
            .set_signin(SigninChange {
                provider: "facebook".into(),
                ..google("id", Some("s"))
            })
            .is_err());
        let apple = SigninChange {
            provider: "apple".into(),
            client_id: "com.example.signin".into(),
            secret: Some("not a key".into()),
            team_id: "TEAM".into(),
            key_id: "KEY".into(),
        };
        assert!(auth.set_signin(apple).is_err());
        assert_eq!(auth.provider_names(), ["password"]);
    }

    #[test]
    fn apple_takes_a_p8_key_and_keeps_it_sealed() {
        use p256::pkcs8::{EncodePrivateKey, LineEnding};
        let signing = p256::ecdsa::SigningKey::from_bytes(&[7u8; 32].into()).unwrap();
        let pem = signing.to_pkcs8_pem(LineEnding::LF).unwrap().to_string();
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        let apple = |secret: Option<String>| SigninChange {
            provider: "apple".into(),
            client_id: "com.example.signin".into(),
            secret,
            team_id: "TEAM".into(),
            key_id: "KEY".into(),
        };
        auth.set_signin(apple(Some(pem.clone()))).unwrap();
        let p = auth.provider("apple").unwrap();
        assert_eq!(p.apple.as_ref().map(|k| k.key_id.as_str()), Some("KEY"));
        let raw = auth.stored_signin_row("apple").unwrap().unwrap();
        assert!(!raw.contains("PRIVATE KEY"), "the key is sealed: {raw}");
        // Without a new key the one set is kept.
        auth.set_signin(apple(None)).unwrap();
        assert!(auth
            .start("apple")
            .unwrap()
            .url
            .contains("response_mode=form_post"));
    }

    #[test]
    fn without_a_public_address_one_set_here_is_not_offered() {
        let auth = Auth::in_memory(vec![], "", Allow::parse("*"));
        auth.set_signin(google("g-id", Some("g-secret"))).unwrap();
        assert!(auth.provider("google").is_none());
        assert_eq!(auth.provider_names(), ["password"]);
    }
}
