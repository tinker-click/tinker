//! The SMTP server the mail goes through, set in the database (`tinker-cli mail`, the
//! Settings tab of `tinker-tui`). Set there, it wins over `TENKTS_SERVER_SMTP_*`; it is
//! read on each use, so a change needs no restart. The password is sealed like the API
//! keys of the model logins.

use super::{err, now, Auth};
use crate::mail::{MailSettings, Mailer, Security};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// The name the password is sealed under.
const SEAL: &str = "smtp";

/// The most messages one account may send in 24 hours, when not set.
pub const DEFAULT_DAILY_LIMIT: i64 = 50;

/// The row in `server_settings`: `MailSettings` with the password sealed.
#[derive(Serialize, Deserialize)]
struct Stored {
    host: String,
    port: u16,
    security: String,
    user: String,
    password: String,
    from: String,
    daily_limit: i64,
}

/// What `set_mail_settings` changes. `password: None` keeps the one set before.
pub struct MailChange {
    pub host: String,
    pub port: Option<u16>,
    pub security: Security,
    pub user: String,
    pub password: Option<String>,
    pub from: String,
    pub daily_limit: Option<i64>,
}

impl Auth {
    /// Sends mail for people: the SMTP server set in the database, else the
    /// environment's. `None` when neither is set up.
    pub fn mailer(&self) -> Option<Arc<Mailer>> {
        let raw = match self.stored_mail_row() {
            Ok(Some(raw)) => raw,
            Ok(None) => return self.mailer.clone(),
            Err(e) => {
                eprintln!("warning: cannot read the mail settings: {e}");
                return self.mailer.clone();
            }
        };
        let mut cache = self.mail_cache.lock().unwrap();
        if let Some((seen, mailer)) = cache.as_ref() {
            if *seen == raw {
                return mailer.clone();
            }
        }
        let mailer = match self
            .unsealed_mail(&raw)
            .and_then(|s| Mailer::new(s).map_err(|e| e.to_string()))
        {
            Ok(m) => Some(Arc::new(m)),
            Err(e) => {
                eprintln!("warning: the mail settings in the database do not work: {e}");
                None
            }
        };
        *cache = Some((raw, mailer.clone()));
        mailer
    }

    /// The mail settings set in the database, with the password, and when they were set.
    pub fn stored_mail(&self) -> Result<Option<(MailSettings, i64)>, String> {
        let found: Option<(String, i64)> = self
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT value, set_at FROM server_settings WHERE key = 'mail'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)?;
        found
            .map(|(raw, at)| Ok((self.unsealed_mail(&raw)?, at)))
            .transpose()
    }

    /// Set the SMTP server the mail goes through. Checked as far as it can be without
    /// reaching it (`tinker-cli mail test` does that).
    pub fn set_mail_settings(&self, change: MailChange) -> Result<MailSettings, String> {
        let host = change.host.trim().to_string();
        if host.is_empty() {
            return Err("the SMTP server's host name is missing, e.g. smtp.example.com".into());
        }
        let password = match change.password {
            Some(p) => p,
            None => self
                .stored_mail()?
                .map(|(s, _)| s.password)
                .unwrap_or_default(),
        };
        let user = change.user.trim().to_string();
        if user.is_empty() != password.is_empty() {
            return Err(
                "set both the SMTP user and password, or neither (a relay that needs no sign-in)"
                    .into(),
            );
        }
        let daily_limit = change.daily_limit.unwrap_or(DEFAULT_DAILY_LIMIT);
        if daily_limit < 1 {
            return Err("the daily limit must be above 0".into());
        }
        let settings = MailSettings {
            port: change.port.unwrap_or(change.security.default_port()),
            host,
            security: change.security,
            user,
            password,
            from: change.from.trim().to_string(),
            daily_limit,
        };
        Mailer::new(settings.clone()).map_err(|e| e.to_string())?;
        let stored = Stored {
            host: settings.host.clone(),
            port: settings.port,
            security: settings.security.key().into(),
            user: settings.user.clone(),
            password: self.sealer.seal(SEAL, &settings.password)?,
            from: settings.from.clone(),
            daily_limit: settings.daily_limit,
        };
        let raw = serde_json::to_string(&stored).map_err(|e| e.to_string())?;
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO server_settings (key, value, set_at) VALUES ('mail', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = ?1, set_at = ?2",
                params![raw, now()],
            )
            .map_err(err)?;
        Ok(settings)
    }

    /// Forget the mail settings set in the database: the environment's apply again.
    /// Whether there were any.
    pub fn clear_mail_settings(&self) -> Result<bool, String> {
        self.db
            .lock()
            .unwrap()
            .execute("DELETE FROM server_settings WHERE key = 'mail'", [])
            .map(|n| n > 0)
            .map_err(err)
    }

    fn stored_mail_row(&self) -> Result<Option<String>, String> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT value FROM server_settings WHERE key = 'mail'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)
    }

    fn unsealed_mail(&self, raw: &str) -> Result<MailSettings, String> {
        let s: Stored =
            serde_json::from_str(raw).map_err(|e| format!("the mail settings are damaged: {e}"))?;
        let password = self.sealer.open(SEAL, &s.password).map_err(|_| {
            "cannot decrypt the SMTP password: wrong model-logins.key or TENKTS_SERVER_SECRET? Set the mail settings again".to_string()
        })?;
        Ok(MailSettings {
            host: s.host,
            port: s.port,
            security: Security::parse(&s.security).unwrap_or(Security::StartTls),
            user: s.user,
            password,
            from: s.from,
            daily_limit: s.daily_limit,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Allow;

    fn change(host: &str) -> MailChange {
        MailChange {
            host: host.into(),
            port: None,
            security: Security::StartTls,
            user: "mailer".into(),
            password: Some("smtp-secret".into()),
            from: "Tinker <no-reply@example.com>".into(),
            daily_limit: None,
        }
    }

    #[test]
    fn the_database_wins_over_the_environment_and_needs_no_restart() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        assert!(auth.mailer().is_none());
        let set = auth.set_mail_settings(change("smtp.example.com")).unwrap();
        assert_eq!((set.port, set.daily_limit), (587, DEFAULT_DAILY_LIMIT));
        assert_eq!(auth.mailer().unwrap().settings().host, "smtp.example.com");

        let raw = auth.stored_mail_row().unwrap().unwrap();
        assert!(
            !raw.contains("smtp-secret"),
            "the password is sealed: {raw}"
        );

        // A new host keeps the password when none is given.
        auth.set_mail_settings(MailChange {
            password: None,
            ..change("smtp.other.com")
        })
        .unwrap();
        let m = auth.mailer().unwrap();
        assert_eq!(m.settings().host, "smtp.other.com");
        assert_eq!(m.settings().password, "smtp-secret");

        assert!(auth.clear_mail_settings().unwrap());
        assert!(
            auth.mailer().is_none(),
            "the environment's (none here) again"
        );
        assert!(!auth.clear_mail_settings().unwrap());
    }

    #[test]
    fn what_cannot_work_is_refused() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        assert!(auth.set_mail_settings(change(" ")).is_err());
        assert!(auth
            .set_mail_settings(MailChange {
                from: "not an address".into(),
                ..change("smtp.example.com")
            })
            .is_err());
        assert!(auth
            .set_mail_settings(MailChange {
                user: String::new(),
                ..change("smtp.example.com")
            })
            .is_err());
        assert!(auth
            .set_mail_settings(MailChange {
                security: Security::None,
                ..change("smtp.example.com")
            })
            .is_err());
        assert!(auth.stored_mail().unwrap().is_none());
    }
}
