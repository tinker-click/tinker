//! Proving that a password account's address is its owner's. Registering checks nothing,
//! so until then the account gets no model or clarifier login (their API keys are the
//! server's): the owner confirms by a link mailed to the address, or an administrator
//! does it with `tinker-cli users verify`. Google and GitHub accounts, accounts an
//! administrator made and accounts from before this are verified already.
//!
//! The link opens a page with a button, and only the button confirms: mail scanners open
//! links, and one must not confirm an account a stranger registered with someone's address.

use super::{err, hash, now, random, Auth, Refusal};
use rusqlite::{params, OptionalExtension};

/// How long a link works.
const LINK_DAYS: i64 = 7;
/// Signing in mails a new link, at most this often.
const RESEND_SECS: i64 = 3600;
/// Resend email in the app mails a new link, at most this often.
const RESEND_ASKED_SECS: i64 = 120;

/// Whether a new link was made for an account, and if not, why.
enum Link {
    New(String),
    Verified,
    Recent,
    /// The server does not know its own address, or asks for no confirmation.
    Off,
}

impl Auth {
    /// Whether this account's address is known to be its owner's.
    pub fn email_verified(&self, user: &str) -> bool {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT email_verified FROM users WHERE id = ?1",
                params![user],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }

    /// Whether this account is kept from the server's model and clarifier logins: its
    /// address is not confirmed, and the server asks for that (the `verification` capability).
    pub fn awaits_verification(&self, user: &str) -> bool {
        self.verification_enabled() && !self.email_verified(user)
    }

    /// A new link for this account to mail its owner. `None` when it needs none, when one
    /// went out within the hour, when the server does not know its own address, or when
    /// it does not ask for confirmed addresses.
    pub fn verify_link(&self, user: &str) -> Result<Option<String>, String> {
        Ok(match self.new_link(user, RESEND_SECS)? {
            Link::New(link) => Some(link),
            _ => None,
        })
    }

    /// A new link because the person asked for one (Resend email in the app).
    pub fn resend_link(&self, user: &str) -> Result<String, Refusal> {
        match self.new_link(user, RESEND_ASKED_SECS).map_err(Refusal::Bad)? {
            Link::New(link) => Ok(link),
            Link::Verified => Err(Refusal::Bad(
                "Your address is confirmed already: press Verified!".into(),
            )),
            Link::Recent => Err(Refusal::Throttled(
                "A link went out moments ago. Look for it, also among junk mail, or try again in a few minutes.".into(),
            )),
            Link::Off => Err(Refusal::Bad(
                "This server cannot mail a link. Ask its administrator to confirm your address.".into(),
            )),
        }
    }

    /// A new link, unless the account needs none or one went out less than `gap` seconds ago.
    fn new_link(&self, user: &str, gap: i64) -> Result<Link, String> {
        if self.public_url.is_empty() || !self.verification_enabled() {
            return Ok(Link::Off);
        }
        let db = self.db.lock().unwrap();
        let verified: bool = db
            .query_row(
                "SELECT email_verified FROM users WHERE id = ?1",
                params![user],
                |r| r.get(0),
            )
            .map_err(err)?;
        if verified {
            return Ok(Link::Verified);
        }
        let sent: Option<i64> = db
            .query_row(
                "SELECT sent_at FROM email_verifications WHERE user_id = ?1",
                params![user],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        if sent.is_some_and(|at| now() - at < gap) {
            return Ok(Link::Recent);
        }
        let token = random(32);
        db.execute(
            "INSERT INTO email_verifications (user_id, token_hash, expires_at, sent_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (user_id) DO UPDATE SET token_hash = ?2, expires_at = ?3, sent_at = ?4",
            params![user, hash(&token), now() + LINK_DAYS * 86_400, now()],
        )
        .map_err(err)?;
        Ok(Link::New(format!(
            "{}/v1/auth/verify?token={token}",
            self.public_url
        )))
    }

    /// Whether this link can still confirm an address.
    pub fn verify_link_open(&self, token: &str) -> bool {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT 1 FROM email_verifications WHERE token_hash = ?1 AND expires_at > ?2",
                params![hash(token), now()],
                |_| Ok(()),
            )
            .is_ok()
    }

    /// The owner of the address pressed the button. A link works once.
    pub fn confirm_email(&self, token: &str) -> Result<(), String> {
        let db = self.db.lock().unwrap();
        let user: Option<String> = db
            .query_row(
                "SELECT user_id FROM email_verifications WHERE token_hash = ?1 AND expires_at > ?2",
                params![hash(token), now()],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        let Some(user) = user else {
            return Err("This link has expired or was already used. Press Resend email in Tinker to get a new one.".into());
        };
        db.execute(
            "UPDATE users SET email_verified = 1 WHERE id = ?1",
            params![user],
        )
        .map_err(err)?;
        db.execute(
            "DELETE FROM email_verifications WHERE user_id = ?1",
            params![user],
        )
        .map_err(err)?;
        Ok(())
    }

    /// An administrator vouches for an address (`tinker-cli users verify`).
    pub fn set_email_verified(&self, email: &str) -> Result<(), String> {
        let email = email.trim().to_lowercase();
        let db = self.db.lock().unwrap();
        let n = db
            .execute(
                "UPDATE users SET email_verified = 1 WHERE email = ?1",
                params![email],
            )
            .map_err(err)?;
        if n == 0 {
            return Err(format!("no account for {email}"));
        }
        db.execute(
            "DELETE FROM email_verifications WHERE user_id IN (SELECT id FROM users WHERE email = ?1)",
            params![email],
        )
        .map_err(err)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::auth::{Allow, Auth, Profile, Refusal};

    fn auth() -> Auth {
        Auth::in_memory(vec![], "https://tenkts.test/", Allow::parse("*"))
    }

    fn token_of(link: &str) -> &str {
        link.strip_prefix("https://tenkts.test/v1/auth/verify?token=")
            .unwrap()
    }

    #[test]
    fn a_registered_address_counts_only_once_it_is_confirmed() {
        let auth = auth();
        let (_, ann) = auth.register("ann@x.co", "longenoughpw", "Ann").unwrap();
        assert!(!auth.email_verified(&ann.id));
        let link = auth.verify_link(&ann.id).unwrap().unwrap();
        // Signing in again within the hour mails nothing more, and the first link still works.
        assert!(auth.verify_link(&ann.id).unwrap().is_none());
        let token = token_of(&link);
        assert!(auth.verify_link_open(token));
        assert!(
            !auth.email_verified(&ann.id),
            "opening the page confirms nothing"
        );
        assert!(auth.confirm_email("not the token").is_err());
        auth.confirm_email(token).unwrap();
        assert!(auth.email_verified(&ann.id));
        assert!(!auth.verify_link_open(token));
        assert!(auth.confirm_email(token).is_err(), "a link works once");
        assert!(auth.verify_link(&ann.id).unwrap().is_none());
    }

    #[test]
    fn with_verification_off_an_unconfirmed_address_waits_for_nothing() {
        let auth = auth();
        let (_, ann) = auth.register("ann@x.co", "longenoughpw", "Ann").unwrap();
        assert!(auth.awaits_verification(&ann.id));
        auth.set_capability("verification", false).unwrap();
        assert!(!auth.awaits_verification(&ann.id));
        assert!(
            auth.verify_link(&ann.id).unwrap().is_none(),
            "no link is mailed"
        );
        assert!(
            !auth.email_verified(&ann.id),
            "the address stays unconfirmed"
        );
        auth.set_capability("verification", true).unwrap();
        assert!(auth.awaits_verification(&ann.id));
    }

    #[test]
    fn registering_with_verification_off_confirms_the_address() {
        let auth = auth();
        auth.set_capability("verification", false).unwrap();
        let (_, ann) = auth.register("ann@x.co", "longenoughpw", "Ann").unwrap();
        assert!(auth.email_verified(&ann.id));
        auth.set_capability("verification", true).unwrap();
        assert!(
            !auth.awaits_verification(&ann.id),
            "turning it on later asks nothing of her"
        );
    }

    #[test]
    fn a_link_asked_for_comes_unless_one_just_went_out_or_none_is_needed() {
        let auth = auth();
        let (_, ann) = auth.register("ann@x.co", "longenoughpw", "Ann").unwrap();
        let first = auth.resend_link(&ann.id).unwrap();
        assert!(matches!(
            auth.resend_link(&ann.id),
            Err(Refusal::Throttled(_))
        ));
        auth.db
            .lock()
            .unwrap()
            .execute("UPDATE email_verifications SET sent_at = sent_at - 600", [])
            .unwrap();
        let second = auth.resend_link(&ann.id).unwrap();
        assert_ne!(first, second);
        assert!(
            auth.confirm_email(token_of(&first)).is_err(),
            "the new link replaces it"
        );
        auth.confirm_email(token_of(&second)).unwrap();
        assert!(
            matches!(auth.resend_link(&ann.id), Err(Refusal::Bad(m)) if m.contains("confirmed already"))
        );

        let (_, bob) = auth.register("bob@x.co", "longenoughpw", "Bob").unwrap();
        auth.set_capability("verification", false).unwrap();
        assert!(
            matches!(auth.resend_link(&bob.id), Err(Refusal::Bad(m)) if m.contains("cannot mail"))
        );
    }

    #[test]
    fn providers_and_administrators_vouch_for_an_address() {
        let auth = auth();
        let google = Profile {
            provider: "google".into(),
            subject: "s".into(),
            email: Some("g@x.co".into()),
            email_verified: true,
            name: "G".into(),
            login: None,
        };
        let g = auth.account(&google).unwrap();
        assert!(auth.email_verified(&g.id));
        auth.create_user("made@x.co", "Made", "longenoughpw", None)
            .unwrap();
        let (_, made) = auth
            .sign_in_with_password("made@x.co", "longenoughpw")
            .unwrap();
        assert!(auth.email_verified(&made.id));
        let (_, cy) = auth.register("cy@x.co", "longenoughpw", "Cy").unwrap();
        assert!(auth.set_email_verified("nobody@x.co").is_err());
        auth.set_email_verified(" CY@x.co").unwrap();
        assert!(auth.email_verified(&cy.id));
    }

    #[test]
    fn what_was_never_accepted_is_refused_without_hashing_or_remembering_it() {
        let auth = auth();
        let long = format!("{}@x.co", "a".repeat(10_000));
        let wrong = Refusal::Denied("wrong email or password".into());
        assert_eq!(
            auth.sign_in_with_password(&long, "longenoughpw")
                .unwrap_err(),
            wrong
        );
        assert_eq!(
            auth.sign_in_with_password("ann@x.co", &"p".repeat(201))
                .unwrap_err(),
            wrong
        );
        assert_eq!(auth.wrong_password_count(), 0);
    }
}
