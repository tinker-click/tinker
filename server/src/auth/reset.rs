//! Forgot the password: the owner of a password account asks for a link, mailed to the
//! address, that opens a page to set a new one. Only someone who reads that mailbox can use
//! it. Setting the new password ends every session of the account (as `tinker-cli users
//! set-password` does) and counts as confirming the address, since the link proved it.
//!
//! The request never tells whether an address has an account: the app always hears
//! "if there is an account, a link is on its way", and the mail goes out in the background.

use super::{err, hash, now, random, Auth, MAX_PASSWORD, MIN_PASSWORD};
use rusqlite::{params, OptionalExtension};

/// How long a link works.
const LINK_SECS: i64 = 3600;
/// A new link is made at most this often per account.
const RESEND_SECS: i64 = 120;

impl Auth {
    /// Whether this server can mail reset links: it sends mail and knows its own address.
    pub fn mails_resets(&self) -> bool {
        !self.public_url.is_empty() && self.mailer().is_some()
    }

    /// A new link for the owner of `email` to set a new password, with the address to mail
    /// it to. `None` when there is no password account for it that may sign in, when one
    /// went out moments ago, or when the server does not know its own address.
    pub fn reset_link(&self, email: &str) -> Result<Option<(String, String)>, String> {
        let email = email.trim().to_lowercase();
        if self.public_url.is_empty() || email.is_empty() || email.len() > 254 {
            return Ok(None);
        }
        if !self.passwords || !self.password_allowed(&email) {
            return Ok(None);
        }
        let db = self.db.lock().unwrap();
        let user: Option<String> = db
            .query_row(
                "SELECT id FROM users WHERE email = ?1 AND password_hash IS NOT NULL AND disabled = 0",
                params![email],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        let Some(user) = user else {
            return Ok(None);
        };
        let sent: Option<i64> = db
            .query_row(
                "SELECT sent_at FROM password_resets WHERE user_id = ?1",
                params![user],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        if sent.is_some_and(|at| now() - at < RESEND_SECS) {
            return Ok(None);
        }
        let token = random(32);
        db.execute(
            "INSERT INTO password_resets (user_id, token_hash, expires_at, sent_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (user_id) DO UPDATE SET token_hash = ?2, expires_at = ?3, sent_at = ?4",
            params![user, hash(&token), now() + LINK_SECS, now()],
        )
        .map_err(err)?;
        Ok(Some((
            email,
            format!("{}/v1/auth/reset?token={token}", self.public_url),
        )))
    }

    /// Whether this link can still set a password.
    pub fn reset_link_open(&self, token: &str) -> bool {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT 1 FROM password_resets WHERE token_hash = ?1 AND expires_at > ?2",
                params![hash(token), now()],
                |_| Ok(()),
            )
            .is_ok()
    }

    /// Set the new password the link's page sent. A link works once. Blocking (hashes).
    /// An `Err` is a message for the page.
    pub fn reset_password(&self, token: &str, password: &str) -> Result<(), String> {
        let n = password.chars().count();
        if n < MIN_PASSWORD {
            return Err(format!(
                "Use a password of at least {MIN_PASSWORD} characters."
            ));
        }
        if n > MAX_PASSWORD {
            return Err(format!(
                "Use a password of at most {MAX_PASSWORD} characters."
            ));
        }
        let expired = || {
            "This link has expired or was already used. Ask Tinker for a new one: Forgot password? on the sign-in card.".to_string()
        };
        if !self.reset_link_open(token) {
            return Err(expired());
        }
        // Hashed outside the lock: it takes a moment.
        let new_hash = Self::hash_password(password).map_err(|r| r.message().to_string())?;
        let db = self.db.lock().unwrap();
        // Taken and used in one go, so two presses cannot both set a password.
        let found: Option<(String, String)> = db
            .query_row(
                "DELETE FROM password_resets WHERE token_hash = ?1 AND expires_at > ?2
                 RETURNING user_id, (SELECT email FROM users WHERE id = user_id)",
                params![hash(token), now()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)?;
        let Some((user, email)) = found else {
            return Err(expired());
        };
        db.execute(
            "UPDATE users SET password_hash = ?2, email_verified = 1 WHERE id = ?1 AND password_hash IS NOT NULL",
            params![user, new_hash],
        )
        .map_err(err)?;
        db.execute(
            "DELETE FROM email_verifications WHERE user_id = ?1",
            params![user],
        )
        .map_err(err)?;
        db.execute("DELETE FROM sessions WHERE user_id = ?1", params![user])
            .map_err(err)?;
        drop(db);
        // Wrong guesses before the reset no longer hold the account back.
        self.forget_wrong_passwords(&email);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::auth::{Allow, Auth, Profile};

    fn auth() -> Auth {
        Auth::in_memory(vec![], "https://tenkts.test/", Allow::parse("*"))
    }

    fn token_of(link: &str) -> &str {
        link.strip_prefix("https://tenkts.test/v1/auth/reset?token=")
            .unwrap()
    }

    #[test]
    fn a_mailed_link_sets_a_new_password_once() {
        let auth = auth();
        let (session, ann) = auth.register("ann@x.co", "first-password", "Ann").unwrap();
        let (to, link) = auth.reset_link(" ANN@x.co ").unwrap().unwrap();
        assert_eq!(to, "ann@x.co");
        let token = token_of(&link);
        assert!(auth.reset_link_open(token));
        assert!(auth.reset_password(token, "short").is_err());
        assert!(
            auth.reset_link_open(token),
            "a refused password keeps the link"
        );
        assert!(auth
            .reset_password("not the token", "second-password")
            .is_err());
        auth.reset_password(token, "second-password").unwrap();
        assert!(!auth.reset_link_open(token));
        assert!(
            auth.reset_password(token, "third-password-x").is_err(),
            "a link works once"
        );
        assert!(auth
            .sign_in_with_password("ann@x.co", "first-password")
            .is_err());
        auth.sign_in_with_password("ann@x.co", "second-password")
            .unwrap();
        assert!(
            auth.user_for_token(&session).is_none(),
            "the old sessions end"
        );
        assert!(auth.email_verified(&ann.id), "the link proved the address");
    }

    #[test]
    fn only_password_accounts_get_a_link_and_not_twice_in_a_row() {
        let auth = auth();
        assert!(auth.reset_link("nobody@x.co").unwrap().is_none());
        let google = Profile {
            provider: "google".into(),
            subject: "s".into(),
            email: Some("g@x.co".into()),
            email_verified: true,
            name: "G".into(),
            login: None,
        };
        auth.account(&google).unwrap();
        assert!(auth.reset_link("g@x.co").unwrap().is_none());
        auth.register("bob@x.co", "longenoughpw", "Bob").unwrap();
        let (_, first) = auth.reset_link("bob@x.co").unwrap().unwrap();
        assert!(
            auth.reset_link("bob@x.co").unwrap().is_none(),
            "one went out moments ago"
        );
        auth.db
            .lock()
            .unwrap()
            .execute("UPDATE password_resets SET sent_at = sent_at - 600", [])
            .unwrap();
        let (_, second) = auth.reset_link("bob@x.co").unwrap().unwrap();
        assert!(
            !auth.reset_link_open(token_of(&first)),
            "the new link replaces it"
        );
        assert!(auth.reset_link_open(token_of(&second)));
        auth.db
            .lock()
            .unwrap()
            .execute("UPDATE password_resets SET expires_at = 0", [])
            .unwrap();
        assert!(auth
            .reset_password(token_of(&second), "another-password")
            .is_err());
    }

    #[test]
    fn a_server_without_its_own_address_makes_no_link() {
        let auth = Auth::in_memory(vec![], "", Allow::parse("*"));
        auth.register("ann@x.co", "longenoughpw", "Ann").unwrap();
        assert!(auth.reset_link("ann@x.co").unwrap().is_none());
    }
}
