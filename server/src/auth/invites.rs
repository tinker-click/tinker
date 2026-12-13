//! Invite codes. An administrator makes a batch of them (`tinker-cli invites new`, the
//! TUI's Invites tab) and hands them out. A code works once, when someone creates an
//! account with it, by password or with Google, GitHub or Apple: the account is a
//! power user from the start, gets the batch's model credit, counts its address as
//! confirmed, and is admitted whatever TENKTS_SERVER_ALLOW says, then and at every
//! later sign-in. Signing in to an account that exists leaves the code alone.
//!
//! Only the SHA-256 of each code is kept, with its last four characters to tell the
//! codes of a batch apart in a list; the codes themselves are shown once, when made.

use super::{err, hash, metering, now, Auth};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use tenkts_store::api::Role;

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS invite_batches (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT NOT NULL,
    created_by TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    credit     INTEGER NOT NULL,
    revoked_at INTEGER,
    -- The account the codes are for, to pass on to friends; its address is kept too, so the
    -- batch still says whose it was when the account goes.
    owner_id    TEXT,
    owner_email TEXT
);
-- `used_email` is kept when the account goes, so the batch still tells who came in with it.
CREATE TABLE IF NOT EXISTS invites (
    code_hash  TEXT PRIMARY KEY,
    batch_id   INTEGER NOT NULL REFERENCES invite_batches(id) ON DELETE CASCADE,
    hint       TEXT NOT NULL,
    used_by    TEXT,
    used_email TEXT,
    used_at    INTEGER,
    revoked_at INTEGER
);
CREATE INDEX IF NOT EXISTS invites_batch ON invites (batch_id);
";

/// The role an invited account gets (the very first account on a server still administers).
pub const INVITE_ROLE: Role = Role::PowerUser;
/// Model credit an invite gives unless the batch says otherwise: 100 USD, in millionths.
pub const DEFAULT_CREDIT: i64 = 100_000_000;
/// How long the codes of a new batch work unless it says otherwise.
pub const DEFAULT_DAYS: i64 = 30;
/// Codes in one batch at most.
pub const MAX_BATCH: usize = 1000;

/// What the app shows when a code does not work (`ui/js/core/i18n.js` translates them).
pub const UNKNOWN: &str = "That invite code does not exist.";
pub const USED: &str = "That invite code has already been used.";
pub const EXPIRED: &str = "That invite code has expired.";
pub const REVOKED: &str = "That invite code has been withdrawn.";

/// Crockford's base 32: no I, L, O or U, so nothing is read as something else.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const LENGTH: usize = 12;

/// A new code, 12 characters (60 random bits). Each character takes the low five bits of
/// one random byte of a UUID v4, skipping the bytes that carry its version and variant.
fn new_code() -> String {
    let b = uuid::Uuid::new_v4().into_bytes();
    [0, 1, 2, 3, 4, 5, 9, 10, 11, 12, 13, 14]
        .iter()
        .map(|&i| ALPHABET[(b[i] & 31) as usize] as char)
        .collect()
}

/// `K7QM4XHT9RWD` as it is handed out: `K7QM-4XHT-9RWD`.
pub fn shown(code: &str) -> String {
    code.as_bytes()
        .chunks(4)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join("-")
}

/// A code as typed or pasted, in its stored form: case, dashes and spaces do not matter,
/// and O, I and L count as 0, 1 and 1. `None` when it cannot be a code at all.
pub fn normalize(typed: &str) -> Option<String> {
    let code: String = typed
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        })
        .collect();
    (code.len() == LENGTH && code.bytes().all(|b| ALPHABET.contains(&b))).then_some(code)
}

/// A batch of codes, for the lists.
#[derive(Debug, Clone, Serialize)]
pub struct InviteBatch {
    pub id: i64,
    pub name: String,
    pub created_by: String,
    pub created_at: i64,
    pub expires_at: i64,
    /// Millionths of a dollar.
    pub credit: i64,
    pub revoked_at: Option<i64>,
    /// The address of the account the codes are for, if any.
    pub owner: Option<String>,
    pub codes: i64,
    pub used: i64,
}

/// What a valid code gives, found before the account is made.
pub(super) struct Grant {
    code_hash: String,
    batch_id: i64,
    batch_name: String,
    credit: i64,
}

impl Grant {
    pub(super) fn batch_id(&self) -> i64 {
        self.batch_id
    }
}

/// The code's grant, or why it does not work (one of the messages above).
pub(super) fn find(db: &Connection, typed: &str) -> Result<Grant, String> {
    let Some(code) = normalize(typed) else {
        return Err(UNKNOWN.into());
    };
    let found: Option<(i64, String, i64, i64, bool, bool)> = db
        .query_row(
            "SELECT b.id, b.name, b.credit, b.expires_at,
                    i.revoked_at IS NOT NULL OR b.revoked_at IS NOT NULL, i.used_at IS NOT NULL
             FROM invites i JOIN invite_batches b ON b.id = i.batch_id
             WHERE i.code_hash = ?1",
            params![hash(&code)],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .optional()
        .map_err(err)?;
    let Some((batch_id, batch_name, credit, expires_at, revoked, used)) = found else {
        return Err(UNKNOWN.into());
    };
    if revoked {
        return Err(REVOKED.into());
    }
    if used {
        return Err(USED.into());
    }
    if expires_at <= now() {
        return Err(EXPIRED.into());
    }
    Ok(Grant {
        code_hash: hash(&code),
        batch_id,
        batch_name,
        credit,
    })
}

/// Use the code up for the account just made (in the same transaction as the account) and
/// add its credit. Two sign-ups racing for one code: the second finds it used.
pub(super) fn redeem(
    db: &Connection,
    grant: &Grant,
    user_id: &str,
    email: &str,
) -> Result<(), String> {
    let n = db
        .execute(
            "UPDATE invites SET used_by = ?2, used_email = ?3, used_at = ?4
             WHERE code_hash = ?1 AND used_at IS NULL AND revoked_at IS NULL",
            params![grant.code_hash, user_id, email, now()],
        )
        .map_err(err)?;
    if n == 0 {
        return Err(USED.into());
    }
    if grant.credit > 0 {
        metering::credit_in(
            db,
            user_id,
            grant.credit,
            &format!("invite: {}", grant.batch_name),
        )?;
    }
    Ok(())
}

/// Did this account come in with an invite? Then the allow list does not keep it out.
pub(super) fn invited_in(db: &Connection, email: &str) -> bool {
    db.query_row(
        "SELECT invite_batch_id IS NOT NULL FROM users WHERE email = ?1",
        params![email],
        |r| r.get(0),
    )
    .unwrap_or(false)
}

/// One code of a batch, as a list shows it: never the code, only its last four characters.
#[derive(Debug, Clone, Serialize)]
pub struct InviteCode {
    pub ends: String,
    /// The address of the account made with it (kept when the account goes).
    pub used_by: Option<String>,
    pub used_at: Option<i64>,
    /// When it stopped working: withdrawn on its own or with its batch, unless it was used.
    pub revoked_at: Option<i64>,
}

/// The owner is the account's address now, or the one it had when it went.
const BATCH_SQL: &str = "SELECT b.id, b.name, b.created_by, b.created_at, b.expires_at, b.credit,
        b.revoked_at, COUNT(i.code_hash), COUNT(i.used_at), COALESCE(u.email, b.owner_email)
     FROM invite_batches b LEFT JOIN invites i ON i.batch_id = b.id
     LEFT JOIN users u ON u.id = b.owner_id";

fn batch_row(r: &rusqlite::Row) -> rusqlite::Result<InviteBatch> {
    Ok(InviteBatch {
        id: r.get(0)?,
        name: r.get(1)?,
        created_by: r.get(2)?,
        created_at: r.get(3)?,
        expires_at: r.get(4)?,
        credit: r.get(5)?,
        revoked_at: r.get(6)?,
        codes: r.get(7)?,
        used: r.get(8)?,
        owner: r.get(9)?,
    })
}

/// Every batch, newest first, or only those for the account at `owner` (whatever the case).
/// Shared by `tinker-cli invites list` (on a read-only copy) and `Auth::invite_batches`.
pub fn batches(db: &Connection, owner: Option<&str>) -> rusqlite::Result<Vec<InviteBatch>> {
    db.prepare(&format!(
        "{BATCH_SQL} WHERE ?1 IS NULL OR COALESCE(u.email, b.owner_email) = ?1 COLLATE NOCASE
         GROUP BY b.id ORDER BY b.id DESC"
    ))?
    .query_map(params![owner], batch_row)?
    .collect()
}

/// One batch and its codes, the used ones first; `None` when there is no such batch.
pub fn batch(db: &Connection, id: i64) -> rusqlite::Result<Option<(InviteBatch, Vec<InviteCode>)>> {
    let Some(batch) = db
        .query_row(
            &format!("{BATCH_SQL} WHERE b.id = ?1 GROUP BY b.id"),
            params![id],
            batch_row,
        )
        .optional()?
    else {
        return Ok(None);
    };
    let codes = db
        .prepare(
            // A code of a withdrawn batch is withdrawn too, unless it was used.
            "SELECT i.hint, i.used_email, i.used_at,
                    CASE WHEN i.used_at IS NULL THEN COALESCE(i.revoked_at, b.revoked_at) END
             FROM invites i JOIN invite_batches b ON b.id = i.batch_id WHERE i.batch_id = ?1
             ORDER BY i.used_at IS NULL, i.used_at, i.hint",
        )?
        .query_map(params![id], |r| {
            Ok(InviteCode {
                ends: r.get(0)?,
                used_by: r.get(1)?,
                used_at: r.get(2)?,
                revoked_at: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Some((batch, codes)))
}

/// A unix time as `2026-12-09T10:00:00Z` (Howard Hinnant's civil-from-days).
pub fn iso(t: i64) -> String {
    let (days, secs) = (t.div_euclid(86400), t.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

impl InviteBatch {
    /// The batch as `tinker-cli invites list` and `/v1/admin/invites` give it: times as
    /// ISO 8601, the credit in dollars as text (`"100.00"`).
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id,
            "name": self.name,
            "created_by": self.created_by,
            "created": iso(self.created_at),
            "expires": iso(self.expires_at),
            "expired": self.expires_at <= now(),
            "credit": metering::format_usd(self.credit).trim_start_matches('$').to_string(),
            "revoked": self.revoked_at.map(iso),
            "codes": self.codes,
            "used": self.used,
            "owner": self.owner,
        })
    }
}

impl InviteCode {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "ends": self.ends,
            "used_by": self.used_by,
            "used": self.used_at.map(iso),
            "revoked": self.revoked_at.map(iso),
        })
    }
}

impl Auth {
    /// `batches`, on the server's own database.
    pub fn invite_batches(&self, owner: Option<&str>) -> Result<Vec<InviteBatch>, String> {
        batches(&self.db.lock().unwrap(), owner).map_err(err)
    }

    /// `batch`, on the server's own database; an error when there is no such batch.
    pub fn invite_batch(&self, id: i64) -> Result<(InviteBatch, Vec<InviteCode>), String> {
        batch(&self.db.lock().unwrap(), id)
            .map_err(err)?
            .ok_or_else(|| format!("no invite batch {id}"))
    }

    /// Make a batch of `count` codes that work for `days` days and give `credit`
    /// (millionths of a dollar). The codes, as handed out, are returned here and never again.
    pub fn create_invites(
        &self,
        name: &str,
        count: usize,
        days: i64,
        credit: i64,
        created_by: &str,
    ) -> Result<(InviteBatch, Vec<String>), String> {
        self.create_invites_for(name, count, days, credit, created_by, "")
    }

    /// `create_invites`, for the account at `owner` (an address; empty for no one) to
    /// pass on. Such a batch may go without a name: it is then called after the account.
    pub fn create_invites_for(
        &self,
        name: &str,
        count: usize,
        days: i64,
        credit: i64,
        created_by: &str,
        owner: &str,
    ) -> Result<(InviteBatch, Vec<String>), String> {
        let owner = owner.trim();
        let owner_typed = owner;
        let name = match name.trim() {
            "" => owner,
            n => n,
        };
        if name.is_empty() {
            return Err("give the batch a name, to tell it apart later".into());
        }
        if name.chars().count() > 100 {
            return Err("use a name of at most 100 characters".into());
        }
        if !(1..=MAX_BATCH).contains(&count) {
            return Err(format!("a batch has 1 to {MAX_BATCH} codes"));
        }
        if !(1..=3650).contains(&days) {
            return Err("codes work for 1 to 3650 days".into());
        }
        if credit < 0 {
            return Err("the credit cannot be below zero".into());
        }
        let mut db = self.db.lock().unwrap();
        let owner: Option<(String, String)> = match owner {
            "" => None,
            o => Some(
                db.query_row(
                    "SELECT id, email FROM users WHERE email = ?1 COLLATE NOCASE",
                    params![o],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(err)?
                .ok_or_else(|| format!("no account {o}"))?,
            ),
        };
        let name = match &owner {
            Some((_, email)) if name == owner_typed => email.as_str(),
            _ => name,
        };
        let tx = db.transaction().map_err(err)?;
        let at = now();
        let expires_at = at + days * 86_400;
        tx.execute(
            "INSERT INTO invite_batches (name, created_by, created_at, expires_at, credit, owner_id, owner_email)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                name,
                created_by,
                at,
                expires_at,
                credit,
                owner.as_ref().map(|o| &o.0),
                owner.as_ref().map(|o| &o.1)
            ],
        )
        .map_err(err)?;
        let id = tx.last_insert_rowid();
        let mut codes = Vec::with_capacity(count);
        while codes.len() < count {
            let code = new_code();
            // A repeat (one in 2^60) is simply drawn again.
            let added = tx
                .execute(
                    "INSERT OR IGNORE INTO invites (code_hash, batch_id, hint) VALUES (?1, ?2, ?3)",
                    params![hash(&code), id, &code[LENGTH - 4..]],
                )
                .map_err(err)?;
            if added == 1 {
                codes.push(shown(&code));
            }
        }
        tx.commit().map_err(err)?;
        Ok((
            InviteBatch {
                id,
                name: name.to_string(),
                created_by: created_by.to_string(),
                created_at: at,
                expires_at,
                credit,
                revoked_at: None,
                owner: owner.map(|o| o.1),
                codes: count as i64,
                used: 0,
            },
            codes,
        ))
    }

    /// Withdraw a whole batch: its unused codes stop working. Accounts made with it keep
    /// what they got. How many unused codes it had; an error when there is no such batch.
    pub fn revoke_invite_batch(&self, id: i64) -> Result<i64, String> {
        let db = self.db.lock().unwrap();
        let n = db
            .execute(
                "UPDATE invite_batches SET revoked_at = COALESCE(revoked_at, ?2) WHERE id = ?1",
                params![id, now()],
            )
            .map_err(err)?;
        if n == 0 {
            return Err(format!("no invite batch {id}"));
        }
        db.query_row(
            "SELECT COUNT(*) FROM invites WHERE batch_id = ?1 AND used_at IS NULL AND revoked_at IS NULL",
            params![id],
            |r| r.get(0),
        )
        .map_err(err)
    }

    /// Withdraw one code (as handed out). Its batch's name; an error when the code is
    /// unknown or already used.
    pub fn revoke_invite(&self, typed: &str) -> Result<String, String> {
        let code = normalize(typed).ok_or(UNKNOWN)?;
        let db = self.db.lock().unwrap();
        let found: Option<(String, bool)> = db
            .query_row(
                "SELECT b.name, i.used_at IS NOT NULL FROM invites i
                 JOIN invite_batches b ON b.id = i.batch_id WHERE i.code_hash = ?1",
                params![hash(&code)],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)?;
        match found {
            None => Err(UNKNOWN.into()),
            Some((_, true)) => Err(USED.into()),
            Some((batch, false)) => {
                db.execute(
                    "UPDATE invites SET revoked_at = COALESCE(revoked_at, ?2) WHERE code_hash = ?1",
                    params![hash(&code), now()],
                )
                .map_err(err)?;
                Ok(batch)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{Allow, Profile};

    fn auth() -> Auth {
        let a = Auth::in_memory(vec![], "", Allow::parse("admin@x.co"));
        // The first account administers; the invited ones come after it.
        a.register("admin@x.co", "longenoughpw", "Admin").unwrap();
        a
    }

    fn google(email: &str, subject: &str) -> Profile {
        Profile {
            provider: "google".into(),
            subject: subject.into(),
            email: Some(email.into()),
            email_verified: true,
            name: "G".into(),
            login: None,
        }
    }

    fn balance(a: &Auth, email: &str) -> i64 {
        a.db.lock()
            .unwrap()
            .query_row(
                "SELECT COALESCE((SELECT balance FROM model_credit c JOIN users u ON u.id = c.user_id WHERE u.email = ?1), 0)",
                params![email],
                |r| r.get(0),
            )
            .unwrap()
    }

    #[test]
    fn codes_are_typed_loosely() {
        let code = new_code();
        assert_eq!(code.len(), 12);
        assert_eq!(normalize(&shown(&code)).as_deref(), Some(code.as_str()));
        assert_eq!(
            normalize(" k7qm-4xht 9rwd ").as_deref(),
            Some("K7QM4XHT9RWD")
        );
        assert_eq!(normalize("O1IL-0000-0000").as_deref(), Some("011100000000"));
        assert_eq!(normalize("K7QM-4XHT"), None);
        assert_eq!(normalize("U7QM-4XHT-9RWD"), None);
    }

    #[test]
    fn a_password_sign_up_with_a_code_is_a_confirmed_power_user_with_credit() {
        let a = auth();
        let (_, codes) = a
            .create_invites("Beta", 2, 30, DEFAULT_CREDIT, "ze")
            .unwrap();
        // Not on the allow list: the code lets them in.
        let (_, user) = a
            .register_with_invite("ann@y.co", "longenoughpw", "Ann", &codes[0].to_lowercase())
            .unwrap();
        assert_eq!(user.role, Role::PowerUser);
        assert_eq!(balance(&a, "ann@y.co"), DEFAULT_CREDIT);
        let verified: bool =
            a.db.lock()
                .unwrap()
                .query_row(
                    "SELECT email_verified FROM users WHERE email = 'ann@y.co'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
        assert!(verified);
        // And at the next sign-in too.
        a.sign_in_with_password("ann@y.co", "longenoughpw").unwrap();
        // Once only.
        let again = a.register_with_invite("bob@y.co", "longenoughpw", "Bob", &codes[0]);
        assert_eq!(again.unwrap_err().message(), USED);
        let bob: i64 =
            a.db.lock()
                .unwrap()
                .query_row(
                    "SELECT COUNT(*) FROM users WHERE email = 'bob@y.co'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
        assert_eq!(bob, 0);
    }

    #[test]
    fn a_wrong_code_refuses_the_sign_up_even_for_someone_allowed() {
        let a = Auth::in_memory(vec![], "", Allow::parse("*"));
        let r = a.register_with_invite("ann@y.co", "longenoughpw", "Ann", "K7QM-4XHT-9RWD");
        assert_eq!(r.unwrap_err().message(), UNKNOWN);
        let r = a.register_with_invite("ann@y.co", "longenoughpw", "Ann", "nonsense");
        assert_eq!(r.unwrap_err().message(), UNKNOWN);
        // No code at all: an ordinary account, as before.
        let (_, user) = a
            .register_with_invite("ann@y.co", "longenoughpw", "Ann", " ")
            .unwrap();
        assert_eq!(user.role, Role::Administrator); // the first one
        let (_, user) = a.register("bob@y.co", "longenoughpw", "Bob").unwrap();
        assert_eq!(user.role, Role::User);
        assert_eq!(balance(&a, "bob@y.co"), 0);
    }

    #[test]
    fn a_server_that_requires_codes_refuses_new_accounts_without_one() {
        use crate::auth::NEEDS_INVITE;
        let a = Auth::in_memory(vec![], "", Allow::parse("*")).with_invites_required(true);
        // The first account administers; nobody could have given it a code.
        let (_, user) = a.register("ann@y.co", "longenoughpw", "Ann").unwrap();
        assert_eq!(user.role, Role::Administrator);
        // After it, no code, no account, whatever the allow list says: by password ...
        let r = a.register_with_invite("bob@y.co", "longenoughpw", "Bob", " ");
        assert_eq!(r.unwrap_err().message(), NEEDS_INVITE);
        // ... or through a provider.
        let r = a.account(&google("cy@y.co", "g-cy"));
        assert_eq!(r.unwrap_err(), NEEDS_INVITE);
        assert_eq!(a.user_count(), 1);
        // Accounts that exist sign in as before.
        a.sign_in_with_password("ann@y.co", "longenoughpw").unwrap();
        // A good code still opens the door.
        let (_, codes) = a.create_invites("Beta", 2, 30, DEFAULT_CREDIT, "ze").unwrap();
        let (_, user) = a
            .register_with_invite("bob@y.co", "longenoughpw", "Bob", &codes[0])
            .unwrap();
        assert_eq!(user.role, Role::PowerUser);
        let user = a.account_with_invite(&google("cy@y.co", "g-cy"), &codes[1]).unwrap();
        assert_eq!(user.role, Role::PowerUser);
        // And once in, a provider account signs in again without one.
        a.account(&google("cy@y.co", "g-cy")).unwrap();
    }

    #[test]
    fn expired_and_withdrawn_codes_do_not_work() {
        let a = auth();
        let (batch, codes) = a.create_invites("Old", 3, 1, DEFAULT_CREDIT, "ze").unwrap();
        a.db.lock()
            .unwrap()
            .execute(
                "UPDATE invite_batches SET expires_at = ?1",
                params![now() - 1],
            )
            .unwrap();
        let r = a.register_with_invite("a@y.co", "longenoughpw", "A", &codes[0]);
        assert_eq!(r.unwrap_err().message(), EXPIRED);

        let (batch2, codes2) = a
            .create_invites("New", 3, 30, DEFAULT_CREDIT, "ze")
            .unwrap();
        assert_eq!(a.revoke_invite(&codes2[0]).unwrap(), "New");
        let r = a.register_with_invite("a@y.co", "longenoughpw", "A", &codes2[0]);
        assert_eq!(r.unwrap_err().message(), REVOKED);
        assert_eq!(a.revoke_invite_batch(batch2.id).unwrap(), 2);
        let r = a.register_with_invite("a@y.co", "longenoughpw", "A", &codes2[1]);
        assert_eq!(r.unwrap_err().message(), REVOKED);
        assert!(a.revoke_invite_batch(batch.id + 99).is_err());
    }

    #[test]
    fn google_sign_up_with_a_code_and_a_later_sign_in_without_one() {
        let a = auth();
        let (_, codes) = a.create_invites("Beta", 1, 30, 5_000_000, "ze").unwrap();
        // Not allowed without a code.
        assert!(a.account(&google("gil@y.co", "g1")).is_err());
        let user = a
            .account_with_invite(&google("gil@y.co", "g1"), &codes[0])
            .unwrap();
        assert_eq!(user.role, Role::PowerUser);
        assert_eq!(balance(&a, "gil@y.co"), 5_000_000);
        // Back later, no code: still admitted, nothing added.
        a.account(&google("gil@y.co", "g1")).unwrap();
        assert_eq!(balance(&a, "gil@y.co"), 5_000_000);
    }

    #[test]
    fn signing_in_to_an_existing_account_leaves_the_code_unused() {
        let a = auth();
        let (_, codes) = a
            .create_invites("Beta", 1, 30, DEFAULT_CREDIT, "ze")
            .unwrap();
        // The administrator presses Google on the create card with a code typed in.
        let user = a
            .account_with_invite(&google("admin@x.co", "g9"), &codes[0])
            .unwrap();
        assert_eq!(user.role, Role::Administrator);
        assert_eq!(balance(&a, "admin@x.co"), 0);
        // So the code still works for someone new.
        let (_, ann) = a
            .register_with_invite("ann@y.co", "longenoughpw", "Ann", &codes[0])
            .unwrap();
        assert_eq!(ann.role, Role::PowerUser);
    }

    #[test]
    fn the_first_account_still_administers_with_a_code() {
        let a = Auth::in_memory(vec![], "", Allow::parse("nobody@x.co"));
        let (_, codes) = a.create_invites("Me", 1, 30, DEFAULT_CREDIT, "ze").unwrap();
        let (_, user) = a
            .register_with_invite("me@y.co", "longenoughpw", "Me", &codes[0])
            .unwrap();
        assert_eq!(user.role, Role::Administrator);
        assert_eq!(balance(&a, "me@y.co"), DEFAULT_CREDIT);
    }

    #[test]
    fn a_batch_can_be_for_an_account_to_pass_on() {
        let a = auth();
        let (_, first) = a
            .create_invites("Beta", 1, 30, DEFAULT_CREDIT, "ze")
            .unwrap();
        a.register_with_invite("ann@y.co", "longenoughpw", "Ann", &first[0])
            .unwrap();
        // No name: it is called after the account, found whatever the case.
        let (batch, codes) = a
            .create_invites_for("", 5, 30, DEFAULT_CREDIT, "ze", "Ann@Y.co")
            .unwrap();
        assert_eq!(batch.owner.as_deref(), Some("ann@y.co"));
        assert_eq!(batch.name, "ann@y.co");
        assert_eq!(codes.len(), 5);
        let owner: Option<String> =
            a.db.lock()
                .unwrap()
                .query_row(
                    "SELECT owner_id FROM invite_batches WHERE id = ?1",
                    params![batch.id],
                    |r| r.get(0),
                )
                .unwrap();
        assert!(owner.is_some());
        // A friend of hers signs up with one like any other code.
        let (_, friend) = a
            .register_with_invite("fay@y.co", "longenoughpw", "Fay", &codes[0])
            .unwrap();
        assert_eq!(friend.role, Role::PowerUser);
        // No such account: no batch.
        assert_eq!(
            a.create_invites_for("x", 1, 30, 0, "ze", "nobody@y.co")
                .unwrap_err(),
            "no account nobody@y.co"
        );
        // Neither a name nor an account.
        assert!(a.create_invites_for(" ", 1, 30, 0, "ze", " ").is_err());
    }

    #[test]
    fn batches_are_checked() {
        let a = auth();
        assert!(a.create_invites(" ", 1, 30, 0, "ze").is_err());
        assert!(a.create_invites("B", 0, 30, 0, "ze").is_err());
        assert!(a.create_invites("B", MAX_BATCH + 1, 30, 0, "ze").is_err());
        assert!(a.create_invites("B", 1, 0, 0, "ze").is_err());
        assert!(a.create_invites("B", 1, 30, -1, "ze").is_err());
        let (_, codes) = a.create_invites("B", 50, 30, 0, "ze").unwrap();
        let mut unique = codes.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), 50);
    }
}
