//! What several server processes on one database must agree on, kept in the database
//! rather than in each process: wrong passwords per address, password attempts per
//! network, and which process runs the background jobs (`take_lease`). Sign-ins under
//! way (`sign_ins`) are in `auth.rs`, beside their flow; credit held by model calls
//! (`model_holds`) is in `metering`.
//!
//! Every row here is short-lived: each table is swept as it is written.

use super::{err, now, Auth, LOCKOUT, MAX_FAILURES};
use rusqlite::{params, OptionalExtension, TransactionBehavior};

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sign_ins (
    login_id    TEXT PRIMARY KEY,
    provider    TEXT NOT NULL,
    invite      TEXT NOT NULL DEFAULT '',
    poll_key    TEXT NOT NULL,
    code        TEXT NOT NULL,
    confirm_key TEXT NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL,
    stage       TEXT NOT NULL DEFAULT 'waiting',
    user_id     TEXT NOT NULL DEFAULT '',
    message     TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS password_failures (
    email TEXT PRIMARY KEY,
    count INTEGER NOT NULL,
    since INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS password_attempts (
    network TEXT PRIMARY KEY,
    count   INTEGER NOT NULL,
    since   INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS server_leases (
    name   TEXT PRIMARY KEY,
    holder TEXT NOT NULL,
    until  INTEGER NOT NULL
);
";

impl Auth {
    // ------------------------------------------------------------ wrong passwords

    /// Whether `email` had `MAX_FAILURES` wrong passwords within `LOCKOUT`.
    pub(super) fn password_locked(&self, email: &str) -> bool {
        let cutoff = now() - LOCKOUT.as_secs() as i64;
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT count FROM password_failures WHERE email = ?1 AND since > ?2",
                params![email, cutoff],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .ok()
            .flatten()
            .is_some_and(|n| n >= MAX_FAILURES as i64)
    }

    /// One more wrong password for `email`. The count starts again once `LOCKOUT` has
    /// passed since its first.
    pub(super) fn count_wrong_password(&self, email: &str) {
        let (t, cutoff) = (now(), now() - LOCKOUT.as_secs() as i64);
        let db = self.db.lock().unwrap();
        let _ = db.execute(
            "DELETE FROM password_failures WHERE since <= ?1",
            params![cutoff],
        );
        let _ = db.execute(
            "INSERT INTO password_failures (email, count, since) VALUES (?1, 1, ?2)
             ON CONFLICT(email) DO UPDATE SET count = count + 1",
            params![email, t],
        );
    }

    /// The right password, or a new one: earlier wrong ones no longer hold `email` back.
    pub(super) fn forget_wrong_passwords(&self, email: &str) {
        let _ = self.db.lock().unwrap().execute(
            "DELETE FROM password_failures WHERE email = ?1",
            params![email],
        );
    }

    /// Addresses with wrong passwords counted, for tests.
    #[cfg(test)]
    pub(super) fn wrong_password_count(&self) -> i64 {
        self.db
            .lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM password_failures", [], |r| r.get(0))
            .unwrap()
    }

    // ------------------------------------------------------------ attempts per network

    /// Count a password attempt from `network` (an address, or an IPv6 /64); false when
    /// it is the `limit + 1`th within `window_secs`. If the database cannot answer, the
    /// attempt is let through: the per-address lockout still holds.
    pub fn count_password_attempt(&self, network: &str, limit: u32, window_secs: i64) -> bool {
        let (t, cutoff) = (now(), now() - window_secs);
        let mut db = self.db.lock().unwrap();
        let mut attempt = || -> rusqlite::Result<i64> {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute(
                "DELETE FROM password_attempts WHERE since <= ?1",
                params![cutoff],
            )?;
            let n = tx.query_row(
                "INSERT INTO password_attempts (network, count, since) VALUES (?1, 1, ?2)
                 ON CONFLICT(network) DO UPDATE SET count = count + 1
                 RETURNING count",
                params![network, t],
                |r| r.get(0),
            )?;
            tx.commit()?;
            Ok(n)
        };
        attempt().map_or(true, |n| n <= limit as i64)
    }

    // ------------------------------------------------------------ leases

    /// Take, or keep, the lease called `name` for `secs` seconds as `holder` (one id per
    /// process). True when `holder` has it: no one held it, their lease ran out, or it
    /// was `holder`'s already. Jobs that should run in one process at a time take a lease
    /// before each round, for longer than the time between rounds, so another process
    /// takes over within that time once the holder stops.
    pub fn take_lease(&self, name: &str, holder: &str, secs: i64) -> Result<bool, String> {
        let t = now();
        let changed = self
            .db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO server_leases (name, holder, until) VALUES (?1, ?2, ?3)
                 ON CONFLICT(name) DO UPDATE SET holder = ?2, until = ?3
                 WHERE server_leases.holder = ?2 OR server_leases.until <= ?4",
                params![name, holder, t + secs, t],
            )
            .map_err(err)?;
        Ok(changed > 0)
    }
}

#[cfg(test)]
mod tests {
    use crate::{Allow, Auth};

    fn auth() -> Auth {
        Auth::in_memory(vec![], "", Allow::parse("*"))
    }

    /// Two server processes on one database file, as `Auth::open` makes them.
    fn two_on_one_file() -> (tempfile::TempDir, Auth, Auth) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tinker.sqlite");
        let open = || {
            let github = crate::auth::Provider::github("id".into(), "secret".into());
            Auth::open(
                &path,
                vec![github],
                "https://example.test",
                Allow::parse("*"),
            )
            .unwrap()
        };
        let a = open();
        let b = open();
        (dir, a, b)
    }

    #[test]
    fn processes_on_one_database_share_holds_sign_ins_lockouts_and_leases() {
        use crate::auth::metering::{CallRefused, Price};
        use tenkts_store::api::{PollRequest, SignInPoll};
        let (_dir, a, b) = two_on_one_file();

        // Credit held by a call through one process is held for the other too.
        let ann = a
            .session_for(&crate::Profile {
                provider: "github".into(),
                subject: "sub-ann".into(),
                email: Some("ann@x.com".into()),
                email_verified: true,
                name: "Ann".into(),
                login: None,
            })
            .unwrap()
            .1
            .id;
        a.set_model_price(&Price {
            model: "m".into(),
            input: 1_000_000,
            ..Price::default()
        })
        .unwrap();
        a.add_model_credit("ann@x.com", 1_000, "test").unwrap();
        let first = a
            .begin_model_call(&ann, "l", "anthropic", "m", 1_000, 0)
            .unwrap();
        assert_eq!(
            b.begin_model_call(&ann, "l", "anthropic", "m", 1, 0).err(),
            Some(CallRefused::NoCredit)
        );
        b.cancel_model_call(first);
        let second = b
            .begin_model_call(&ann, "l", "anthropic", "m", 500, 0)
            .unwrap();
        assert!(a
            .begin_model_call(&ann, "l", "anthropic", "m", 500, 0)
            .is_ok());
        b.finish_model_call(second, Default::default(), true, "")
            .unwrap();

        // A sign-in started on one process is confirmed and collected on the other.
        let start = a.start("github").unwrap();
        let poll = PollRequest {
            login_id: start.login_id.clone(),
            poll_key: start.poll_key.clone(),
        };
        assert!(matches!(b.poll(&poll), SignInPoll::Pending));
        // What `callback` writes once the provider vouched for the person.
        b.db.lock()
            .unwrap()
            .execute(
                "UPDATE sign_ins SET stage = 'authenticated', user_id = ?2, confirm_key = 'k'
                 WHERE login_id = ?1",
                rusqlite::params![start.login_id, ann],
            )
            .unwrap();
        assert!(a.confirm(&start.login_id, "wrong").is_err());
        b.confirm(&start.login_id, "k").unwrap();
        assert!(a.confirm(&start.login_id, "k").is_err(), "confirmed once");
        match a.poll(&poll) {
            SignInPoll::Ok { token, user } => {
                assert_eq!(user.id, ann);
                assert_eq!(b.user_for_token(&token).map(|u| u.id), Some(ann.clone()));
            }
            other => panic!("expected a session, got {other:?}"),
        }
        assert!(
            matches!(b.poll(&poll), SignInPoll::Error { .. }),
            "collected once"
        );

        // Wrong passwords counted by one process lock the address for both.
        for _ in 0..super::MAX_FAILURES {
            a.count_wrong_password("bob@x.co");
        }
        assert!(b.password_locked("bob@x.co"));

        // Attempts per network add up across processes.
        assert!(a.count_password_attempt("9.9.9.9", 1, 60));
        assert!(!b.count_password_attempt("9.9.9.9", 1, 60));

        // A lease taken by one is not the other's.
        assert!(a.take_lease("jobs", "a", 60).unwrap());
        assert!(!b.take_lease("jobs", "b", 60).unwrap());
    }

    #[test]
    fn a_lease_is_one_holders_until_it_runs_out() {
        let auth = auth();
        assert!(auth.take_lease("jobs", "a", 60).unwrap());
        assert!(!auth.take_lease("jobs", "b", 60).unwrap());
        // The holder keeps it.
        assert!(auth.take_lease("jobs", "a", 60).unwrap());
        // Another lease is another name.
        assert!(auth.take_lease("other", "b", 60).unwrap());
        // Run out: the next to ask has it.
        auth.db
            .lock()
            .unwrap()
            .execute("UPDATE server_leases SET until = until - 61", [])
            .unwrap();
        assert!(auth.take_lease("jobs", "b", 60).unwrap());
        assert!(!auth.take_lease("jobs", "a", 60).unwrap());
    }

    #[test]
    fn password_attempts_are_counted_per_network_within_the_window() {
        let auth = auth();
        for _ in 0..3 {
            assert!(auth.count_password_attempt("1.2.3.4", 3, 60));
        }
        assert!(!auth.count_password_attempt("1.2.3.4", 3, 60));
        assert!(auth.count_password_attempt("5.6.7.8", 3, 60));
        auth.db
            .lock()
            .unwrap()
            .execute("UPDATE password_attempts SET since = since - 60", [])
            .unwrap();
        assert!(auth.count_password_attempt("1.2.3.4", 3, 60));
    }

    #[test]
    fn wrong_passwords_lock_an_address_until_the_lockout_ends() {
        let auth = auth();
        for _ in 0..super::MAX_FAILURES {
            assert!(!auth.password_locked("ann@x.co"));
            auth.count_wrong_password("ann@x.co");
        }
        assert!(auth.password_locked("ann@x.co"));
        assert!(!auth.password_locked("bob@x.co"));
        auth.db
            .lock()
            .unwrap()
            .execute(
                "UPDATE password_failures SET since = since - ?1",
                [super::LOCKOUT.as_secs() as i64],
            )
            .unwrap();
        assert!(!auth.password_locked("ann@x.co"));
        auth.count_wrong_password("ann@x.co");
        assert!(!auth.password_locked("ann@x.co"));
        auth.forget_wrong_passwords("ann@x.co");
        assert_eq!(auth.wrong_password_count(), 0);
    }
}
