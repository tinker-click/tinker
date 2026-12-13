//! Groups of people on the same server (the Groups menu; `docs/GROUPS-DESIGN.md`).
//!
//! The person who makes a group is its owner: they invite people by address, answer
//! requests to join, rename and delete it. An invitation is kept by address, so one to
//! someone without an account waits until an account with that (confirmed) address
//! exists. Anyone can ask to join a group by its name and its owner's address; the answer
//! is the same whether the group exists or not, so nobody can find out which do.
//!
//! Blocking someone is silent and one way: nothing of theirs reaches the one who blocked
//! them any more (invitations, requests to join, apps sent with Send to…), and they are
//! told nothing.

use super::{err, now, Auth};
use rusqlite::{params, OptionalExtension, Transaction};
use tenkts_store::{
    BlockedPerson, GroupCreated, GroupDetail, GroupInbox, GroupInvitation, GroupInviteOutcome,
    GroupJoinRequest, GroupMember, GroupPendingInvite, GroupSummary,
};

/// Most groups one person owns.
pub const MAX_OWNED: i64 = 50;
/// Most people in one group, its owner included.
pub const MAX_MEMBERS: i64 = 200;
/// Most addresses in one invitation.
pub const MAX_ADDRESSES: usize = 20;
/// Most invitations of one group waiting for an answer.
pub const MAX_PENDING: i64 = 50;
/// Most requests to join one person has waiting for an answer.
pub const MAX_REQUESTS_OUT: i64 = 20;
/// How long an invitation waits, in days; inviting the same address again within that
/// time does nothing.
pub const INVITE_DAYS: i64 = 30;
/// Most apps in one group's gallery.
pub const MAX_GROUP_APPS: i64 = 300;
const MAX_NAME: usize = 60;
const MAX_MESSAGE: usize = 1000;
const MAX_NOTE: usize = 500;

/// `groups` is an SQL keyword, hence `user_groups`. Invitations keep the address
/// (lower case), not the account: the account may not exist yet.
pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS user_groups (
    id         TEXT PRIMARY KEY,
    owner_id   TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name       TEXT NOT NULL,
    name_key   TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    -- Changes to who is in it the chat on GUN has not been told of yet (`sync_group_chat`).
    chat_dirty INTEGER NOT NULL DEFAULT 1,
    UNIQUE (owner_id, name_key)
);
CREATE TABLE IF NOT EXISTS group_members (
    group_id  TEXT NOT NULL REFERENCES user_groups(id) ON DELETE CASCADE,
    user_id   TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    role      TEXT NOT NULL,
    joined_at INTEGER NOT NULL,
    PRIMARY KEY (group_id, user_id)
);
CREATE INDEX IF NOT EXISTS group_members_user ON group_members (user_id);
CREATE TABLE IF NOT EXISTS group_invites (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    group_id   TEXT NOT NULL REFERENCES user_groups(id) ON DELETE CASCADE,
    from_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    to_email   TEXT NOT NULL,
    message    TEXT NOT NULL DEFAULT '',
    sent_at    INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    UNIQUE (group_id, to_email)
);
CREATE INDEX IF NOT EXISTS group_invites_to ON group_invites (to_email);
CREATE TABLE IF NOT EXISTS group_requests (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    group_id TEXT NOT NULL REFERENCES user_groups(id) ON DELETE CASCADE,
    from_id  TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    note     TEXT NOT NULL DEFAULT '',
    sent_at  INTEGER NOT NULL,
    UNIQUE (group_id, from_id)
);
-- The group's gallery: apps its members shared, read from their libraries as they are now.
CREATE TABLE IF NOT EXISTS group_apps (
    group_id  TEXT NOT NULL REFERENCES user_groups(id) ON DELETE CASCADE,
    owner_id  TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    app_id    INTEGER NOT NULL,
    shared_at INTEGER NOT NULL,
    PRIMARY KEY (group_id, owner_id, app_id)
);
CREATE TABLE IF NOT EXISTS user_blocks (
    user_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    blocked_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    at         INTEGER NOT NULL,
    PRIMARY KEY (user_id, blocked_id)
);
";

/// Databases made before groups had a chat.
pub(super) fn migrate(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    let has: bool = conn.query_row(
        "SELECT COUNT(*) > 0 FROM pragma_table_info('user_groups') WHERE name = 'chat_dirty'",
        [],
        |r| r.get(0),
    )?;
    if !has {
        conn.execute_batch(
            "ALTER TABLE user_groups ADD COLUMN chat_dirty INTEGER NOT NULL DEFAULT 1",
        )?;
    }
    Ok(())
}

/// The chat of a group: a space of its owner's on GUN (`docs/GROUPS-DESIGN.md` §3.4).
pub fn chat_uid(group: &str) -> String {
    format!("group-{group}")
}

/// Who is in the group changed: its chat must be told (`Auth::sync_group_chats`).
fn chat_changed(tx: &rusqlite::Connection, group: &str) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE user_groups SET chat_dirty = chat_dirty + 1 WHERE id = ?1",
        params![group],
    )
    .map(|_| ())
}

/// Why a group call did not happen.
#[derive(Debug, PartialEq, Eq)]
pub enum GroupError {
    /// No such group, invitation or request, or not one this person may see (404).
    NotFound,
    /// Refused, with the reason to show (422).
    Refused(String),
    /// The database failed (500).
    Failed(String),
}

impl From<rusqlite::Error> for GroupError {
    fn from(e: rusqlite::Error) -> Self {
        GroupError::Failed(err(e))
    }
}

fn refused<T>(why: &str) -> Result<T, GroupError> {
    Err(GroupError::Refused(why.into()))
}

/// The answer to an invitation or a request to join.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Accept the invitation, or let the person in.
    Yes,
    /// Refuse it; nothing else happens.
    No,
    /// Refuse it and block whoever sent it.
    Block,
}

impl Answer {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "accept" | "approve" => Some(Answer::Yes),
            "refuse" | "decline" => Some(Answer::No),
            "block" => Some(Answer::Block),
            _ => None,
        }
    }
}

/// A group's name as kept: spaces collapsed, 1 to 60 characters, no control characters.
fn clean_name(name: &str) -> Result<String, GroupError> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return refused("Give the group a name.");
    }
    if name.chars().count() > MAX_NAME {
        return refused("A group's name can have at most 60 characters.");
    }
    if name.chars().any(char::is_control) {
        return refused("A group's name cannot have control characters.");
    }
    Ok(name)
}

/// What makes two names the same group of one owner.
fn name_key(clean: &str) -> String {
    clean.to_lowercase()
}

/// An address as kept, or `None` when it cannot be one.
fn clean_email(email: &str) -> Option<String> {
    let e = email.trim().to_lowercase();
    let (user, host) = e.split_once('@')?;
    let ok = !user.is_empty()
        && host.contains('.')
        && !host.starts_with('.')
        && !host.ends_with('.')
        && !host.contains('@')
        && e.len() <= 254
        && !e.chars().any(|c| c.is_whitespace() || c.is_control());
    ok.then_some(e)
}

fn trimmed(s: &str, max: usize) -> String {
    s.trim().chars().take(max).collect()
}

const SUMMARY: &str = "
SELECT g.id, g.name, o.name, o.email, m.role,
       (SELECT COUNT(*) FROM group_members mm JOIN users uu ON uu.id = mm.user_id
        WHERE mm.group_id = g.id AND uu.disabled = 0),
       CASE WHEN m.role = 'owner' THEN
           (SELECT COUNT(*) FROM group_requests r JOIN users ru ON ru.id = r.from_id
            WHERE r.group_id = g.id AND ru.disabled = 0)
       ELSE 0 END,
       g.created_at
FROM user_groups g
JOIN group_members m ON m.group_id = g.id AND m.user_id = ?1
JOIN users o ON o.id = g.owner_id";

fn summary_row(r: &rusqlite::Row) -> rusqlite::Result<GroupSummary> {
    Ok(GroupSummary {
        id: r.get(0)?,
        name: r.get(1)?,
        owner_name: r.get(2)?,
        owner_email: r.get(3)?,
        role: r.get(4)?,
        members: r.get(5)?,
        requests: r.get(6)?,
        created_at: r.get(7)?,
    })
}

fn summary_in(
    tx: &rusqlite::Connection,
    user: &str,
    group: &str,
) -> Result<GroupSummary, GroupError> {
    tx.query_row(
        &format!("{SUMMARY} WHERE g.id = ?2"),
        params![user, group],
        summary_row,
    )
    .optional()?
    .ok_or(GroupError::NotFound)
}

/// This person's role in the group, `None` when they are not in it.
fn role_in(tx: &rusqlite::Connection, group: &str, user: &str) -> rusqlite::Result<Option<String>> {
    tx.query_row(
        "SELECT role FROM group_members WHERE group_id = ?1 AND user_id = ?2",
        params![group, user],
        |r| r.get(0),
    )
    .optional()
}

/// Only the owner may: `NotFound` for someone outside the group, refused for a member.
fn must_own(tx: &rusqlite::Connection, group: &str, user: &str) -> Result<(), GroupError> {
    match role_in(tx, group, user)?.as_deref() {
        None => Err(GroupError::NotFound),
        Some("owner") => Ok(()),
        Some(_) => refused("Only the group's owner can do that."),
    }
}

fn members_in(tx: &rusqlite::Connection, group: &str) -> rusqlite::Result<i64> {
    tx.query_row(
        "SELECT COUNT(*) FROM group_members WHERE group_id = ?1",
        params![group],
        |r| r.get(0),
    )
}

/// Does a group let this address onto a server whose allow list does not name it? Yes
/// while an invitation to it waits, or while its account is in a group. Out of every
/// group, the allow list decides again.
pub(super) fn admits(db: &rusqlite::Connection, email: &str) -> bool {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM group_invites WHERE to_email = lower(?1) AND expires_at > ?2)
             OR EXISTS (SELECT 1 FROM group_members m JOIN users u ON u.id = m.user_id
                        WHERE lower(u.email) = lower(?1))",
        params![email, now()],
        |r| r.get(0),
    )
    .unwrap_or(false)
}

/// `who` blocked `whom`.
fn blocked(tx: &rusqlite::Connection, who: &str, whom: &str) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT COUNT(*) > 0 FROM user_blocks WHERE user_id = ?1 AND blocked_id = ?2",
        params![who, whom],
        |r| r.get(0),
    )
}

/// `user` blocks `other`, and what `other` already sent them goes.
fn block_in(tx: &Transaction, user: &str, other: &str) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO user_blocks (user_id, blocked_id, at) VALUES (?1, ?2, ?3)",
        params![user, other, now()],
    )?;
    tx.execute(
        "DELETE FROM group_invites WHERE from_id = ?2
         AND to_email = (SELECT lower(email) FROM users WHERE id = ?1)",
        params![user, other],
    )?;
    tx.execute(
        "DELETE FROM group_requests WHERE from_id = ?2
         AND group_id IN (SELECT id FROM user_groups WHERE owner_id = ?1)",
        params![user, other],
    )?;
    tx.execute(
        "DELETE FROM sent_apps WHERE from_id = ?2 AND to_id = ?1",
        params![user, other],
    )?;
    Ok(())
}

fn join_in(tx: &Transaction, group: &str, user: &str) -> Result<(), GroupError> {
    if role_in(tx, group, user)?.is_some() {
        return Ok(());
    }
    if members_in(tx, group)? >= MAX_MEMBERS {
        return refused("This group is full.");
    }
    tx.execute(
        "INSERT INTO group_members (group_id, user_id, role, joined_at) VALUES (?1, ?2, 'member', ?3)",
        params![group, user, now()],
    )?;
    chat_changed(tx, group)?;
    tx.execute(
        "DELETE FROM group_requests WHERE group_id = ?1 AND from_id = ?2",
        params![group, user],
    )?;
    tx.execute(
        "DELETE FROM group_invites WHERE group_id = ?1
         AND to_email = (SELECT lower(email) FROM users WHERE id = ?2)",
        params![group, user],
    )?;
    Ok(())
}

/// Invite these addresses to the group, as `from`. Someone who blocked `from` is told
/// nothing, and `from` is told they were invited, as for anyone else.
fn invite_in(
    tx: &Transaction,
    from: &str,
    group: &str,
    emails: &[String],
    message: &str,
) -> Result<Vec<GroupInviteOutcome>, GroupError> {
    if emails.len() > MAX_ADDRESSES {
        return refused("Invite at most 20 people at a time.");
    }
    let message = trimmed(message, MAX_MESSAGE);
    let mine: String = tx.query_row(
        "SELECT lower(email) FROM users WHERE id = ?1",
        params![from],
        |r| r.get(0),
    )?;
    let t = now();
    let mut pending: i64 = tx.query_row(
        "SELECT COUNT(*) FROM group_invites WHERE group_id = ?1 AND expires_at > ?2",
        params![group, t],
        |r| r.get(0),
    )?;
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for raw in emails {
        let Some(email) = clean_email(raw) else {
            if !raw.trim().is_empty() {
                out.push(GroupInviteOutcome {
                    email: raw.trim().into(),
                    outcome: "invalid".into(),
                });
            }
            continue;
        };
        if !seen.insert(email.clone()) {
            continue;
        }
        let outcome = |o: &str| GroupInviteOutcome {
            email: email.clone(),
            outcome: o.into(),
        };
        if email == mine {
            out.push(outcome("yourself"));
            continue;
        }
        let member: bool = tx.query_row(
            "SELECT COUNT(*) > 0 FROM group_members m JOIN users u ON u.id = m.user_id
             WHERE m.group_id = ?1 AND lower(u.email) = ?2",
            params![group, email],
            |r| r.get(0),
        )?;
        if member {
            out.push(outcome("member"));
            continue;
        }
        let waiting: Option<i64> = tx
            .query_row(
                "SELECT expires_at FROM group_invites WHERE group_id = ?1 AND to_email = ?2",
                params![group, email],
                |r| r.get(0),
            )
            .optional()?;
        match waiting {
            Some(until) if until > t => {
                out.push(outcome("already"));
                continue;
            }
            Some(_) => {
                tx.execute(
                    "DELETE FROM group_invites WHERE group_id = ?1 AND to_email = ?2",
                    params![group, email],
                )?;
            }
            None => {}
        }
        if pending >= MAX_PENDING {
            out.push(outcome("full"));
            continue;
        }
        let user: Option<String> = tx
            .query_row(
                "SELECT id FROM users WHERE lower(email) = ?1 AND disabled = 0",
                params![email],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(user) = &user {
            if blocked(tx, user, from)? {
                out.push(outcome("invited"));
                continue;
            }
        }
        tx.execute(
            "INSERT INTO group_invites (group_id, from_id, to_email, message, sent_at, expires_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![group, from, email, message, t, t + INVITE_DAYS * 86_400],
        )?;
        pending += 1;
        out.push(outcome(if user.is_some() { "invited" } else { "waiting" }));
    }
    Ok(out)
}

/// The invitation `id`, if it waits for this person: (group, who sent it).
fn invitation_for(
    tx: &rusqlite::Connection,
    user: &str,
    id: i64,
) -> rusqlite::Result<Option<(String, String)>> {
    tx.query_row(
        "SELECT i.group_id, i.from_id FROM group_invites i
         JOIN users u ON u.id = i.from_id
         JOIN users me ON me.id = ?1
         WHERE i.id = ?2 AND i.to_email = lower(me.email) AND me.email_verified = 1
           AND i.expires_at > ?3 AND u.disabled = 0
           AND NOT EXISTS (SELECT 1 FROM user_blocks b WHERE b.user_id = me.id AND b.blocked_id = i.from_id)",
        params![user, id, now()],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
}

impl Auth {
    /// Make a group owned by `owner` and invite these addresses to it.
    pub fn create_group(
        &self,
        owner: &str,
        name: &str,
        emails: &[String],
        message: &str,
    ) -> Result<GroupCreated, GroupError> {
        let name = clean_name(name)?;
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let owned: i64 = tx.query_row(
            "SELECT COUNT(*) FROM user_groups WHERE owner_id = ?1",
            params![owner],
            |r| r.get(0),
        )?;
        if owned >= MAX_OWNED {
            return refused("You have made as many groups as one person can (50).");
        }
        let taken: bool = tx.query_row(
            "SELECT COUNT(*) > 0 FROM user_groups WHERE owner_id = ?1 AND name_key = ?2",
            params![owner, name_key(&name)],
            |r| r.get(0),
        )?;
        if taken {
            return Err(GroupError::Refused(format!(
                "You already have a group called {name}."
            )));
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let t = now();
        tx.execute(
            "INSERT INTO user_groups (id, owner_id, name, name_key, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, owner, name, name_key(&name), t],
        )?;
        tx.execute(
            "INSERT INTO group_members (group_id, user_id, role, joined_at) VALUES (?1, ?2, 'owner', ?3)",
            params![id, owner, t],
        )?;
        let invites = invite_in(&tx, owner, &id, emails, message)?;
        let group = summary_in(&tx, owner, &id)?;
        tx.commit()?;
        Ok(GroupCreated { group, invites })
    }

    /// The groups this person is in, by name.
    pub fn groups_of(&self, user: &str) -> Result<Vec<GroupSummary>, GroupError> {
        let db = self.db.lock().unwrap();
        let mut st = db.prepare(&format!("{SUMMARY} ORDER BY lower(g.name), g.created_at"))?;
        let rows = st.query_map(params![user], summary_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// One group with who is in it; for its owner, also the invitations not answered yet.
    pub fn group(&self, user: &str, group: &str) -> Result<GroupDetail, GroupError> {
        let db = self.db.lock().unwrap();
        let summary = summary_in(&db, user, group)?;
        let mut st = db.prepare(
            "SELECT u.id, u.name, u.email, m.role, m.joined_at
             FROM group_members m JOIN users u ON u.id = m.user_id
             WHERE m.group_id = ?1 AND u.disabled = 0
             ORDER BY m.role = 'owner' DESC, lower(u.name), u.email",
        )?;
        let members = st
            .query_map(params![group], |r| {
                Ok(GroupMember {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    email: r.get(2)?,
                    role: r.get(3)?,
                    joined_at: r.get(4)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        let invites = if summary.role == "owner" {
            let mut st = db.prepare(
                "SELECT i.id, i.to_email, i.sent_at,
                        NOT EXISTS (SELECT 1 FROM users u WHERE lower(u.email) = i.to_email AND u.disabled = 0)
                 FROM group_invites i WHERE i.group_id = ?1 AND i.expires_at > ?2
                 ORDER BY i.sent_at DESC, i.id DESC",
            )?;
            let rows = st.query_map(params![group, now()], |r| {
                Ok(GroupPendingInvite {
                    id: r.get(0)?,
                    email: r.get(1)?,
                    sent_at: r.get(2)?,
                    external: r.get(3)?,
                })
            })?;
            rows.collect::<Result<_, _>>()?
        } else {
            Vec::new()
        };
        // The chat's space, once the server can keep it and the owner has a key.
        let chat = if self.gun_config().is_some() {
            db.query_row(
                "SELECT k.pub FROM user_groups g JOIN gun_keys k ON k.user_id = g.owner_id WHERE g.id = ?1",
                params![group],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .map(|owner| format!("{owner}/{}", chat_uid(group)))
        } else {
            None
        };
        Ok(GroupDetail {
            group: summary,
            members,
            invites,
            chat,
        })
    }

    /// Give the group another name (its owner only).
    pub fn rename_group(
        &self,
        user: &str,
        group: &str,
        name: &str,
    ) -> Result<GroupSummary, GroupError> {
        let name = clean_name(name)?;
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        must_own(&tx, group, user)?;
        let taken: bool = tx.query_row(
            "SELECT COUNT(*) > 0 FROM user_groups WHERE owner_id = ?1 AND name_key = ?2 AND id <> ?3",
            params![user, name_key(&name), group],
            |r| r.get(0),
        )?;
        if taken {
            return Err(GroupError::Refused(format!(
                "You already have a group called {name}."
            )));
        }
        tx.execute(
            "UPDATE user_groups SET name = ?2, name_key = ?3 WHERE id = ?1",
            params![group, name, name_key(&name)],
        )?;
        let s = summary_in(&tx, user, group)?;
        tx.commit()?;
        Ok(s)
    }

    /// Delete the group, with its members, invitations and requests (its owner only).
    pub fn delete_group(&self, user: &str, group: &str) -> Result<(), GroupError> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        must_own(&tx, group, user)?;
        tx.execute("DELETE FROM user_groups WHERE id = ?1", params![group])?;
        tx.commit()?;
        drop(db);
        self.take_down_group_chat(user, group);
        Ok(())
    }

    /// Invite more people (the group's owner only).
    pub fn invite_to_group(
        &self,
        user: &str,
        group: &str,
        emails: &[String],
        message: &str,
    ) -> Result<Vec<GroupInviteOutcome>, GroupError> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        must_own(&tx, group, user)?;
        let out = invite_in(&tx, user, group, emails, message)?;
        tx.commit()?;
        Ok(out)
    }

    /// Take back an invitation not answered yet (the group's owner only).
    pub fn cancel_group_invite(
        &self,
        user: &str,
        group: &str,
        invite: i64,
    ) -> Result<(), GroupError> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        must_own(&tx, group, user)?;
        let n = tx.execute(
            "DELETE FROM group_invites WHERE id = ?1 AND group_id = ?2",
            params![invite, group],
        )?;
        if n == 0 {
            return Err(GroupError::NotFound);
        }
        tx.commit()?;
        Ok(())
    }

    /// Take someone out of the group: its owner takes out a member, or a member leaves.
    /// The owner cannot leave; they delete the group instead.
    pub fn remove_from_group(
        &self,
        user: &str,
        group: &str,
        member: &str,
    ) -> Result<(), GroupError> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let Some(role) = role_in(&tx, group, user)? else {
            return Err(GroupError::NotFound);
        };
        if member == user {
            if role == "owner" {
                return refused("The owner cannot leave the group; delete it instead.");
            }
        } else {
            if role != "owner" {
                return refused("Only the group's owner can do that.");
            }
            if role_in(&tx, group, member)?.is_none() {
                return Err(GroupError::NotFound);
            }
        }
        tx.execute(
            "DELETE FROM group_members WHERE group_id = ?1 AND user_id = ?2",
            params![group, member],
        )?;
        // What they shared leaves with them.
        tx.execute(
            "DELETE FROM group_apps WHERE group_id = ?1 AND owner_id = ?2",
            params![group, member],
        )?;
        chat_changed(&tx, group)?;
        tx.commit()?;
        Ok(())
    }

    /// Put one of `user`'s apps in the group's gallery (any member). The caller checks
    /// that the app is in their library. Sharing it again does nothing.
    pub fn share_to_group(&self, user: &str, group: &str, app: i64) -> Result<(), GroupError> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        if role_in(&tx, group, user)?.is_none() {
            return Err(GroupError::NotFound);
        }
        let n: i64 = tx.query_row(
            "SELECT COUNT(*) FROM group_apps WHERE group_id = ?1",
            params![group],
            |r| r.get(0),
        )?;
        if n >= MAX_GROUP_APPS {
            return refused("This group's gallery is full (300 apps).");
        }
        tx.execute(
            "INSERT OR IGNORE INTO group_apps (group_id, owner_id, app_id, shared_at) VALUES (?1, ?2, ?3, ?4)",
            params![group, user, app, now()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Take an app out of the group's gallery: whoever shared it, or the group's owner.
    pub fn unshare_from_group(
        &self,
        user: &str,
        group: &str,
        owner: &str,
        app: i64,
    ) -> Result<(), GroupError> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let Some(role) = role_in(&tx, group, user)? else {
            return Err(GroupError::NotFound);
        };
        if owner != user && role != "owner" {
            return refused("Only whoever shared it, or the group's owner, can take it out.");
        }
        let n = tx.execute(
            "DELETE FROM group_apps WHERE group_id = ?1 AND owner_id = ?2 AND app_id = ?3",
            params![group, owner, app],
        )?;
        if n == 0 {
            return Err(GroupError::NotFound);
        }
        tx.commit()?;
        Ok(())
    }

    /// The apps in the group's gallery, newest first, for a member: (who shared it,
    /// their name, the app's id in their library, when). Only from members whose accounts
    /// are not disabled; the caller leaves out apps no longer in their library.
    pub fn group_app_refs(
        &self,
        user: &str,
        group: &str,
    ) -> Result<Vec<(String, String, i64, i64)>, GroupError> {
        let db = self.db.lock().unwrap();
        if role_in(&db, group, user)?.is_none() {
            return Err(GroupError::NotFound);
        }
        let mut st = db.prepare(
            "SELECT a.owner_id, u.name, a.app_id, a.shared_at FROM group_apps a
             JOIN users u ON u.id = a.owner_id
             JOIN group_members m ON m.group_id = a.group_id AND m.user_id = a.owner_id
             WHERE a.group_id = ?1 AND u.disabled = 0
             ORDER BY a.shared_at DESC, a.app_id DESC",
        )?;
        let rows = st.query_map(params![group], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Is this app in the group's gallery, for this member to open? `NotFound` otherwise.
    pub fn group_app_visible(
        &self,
        user: &str,
        group: &str,
        owner: &str,
        app: i64,
    ) -> Result<(), GroupError> {
        let db = self.db.lock().unwrap();
        if role_in(&db, group, user)?.is_none() {
            return Err(GroupError::NotFound);
        }
        let there: bool = db.query_row(
            "SELECT COUNT(*) > 0 FROM group_apps a
             JOIN users u ON u.id = a.owner_id
             JOIN group_members m ON m.group_id = a.group_id AND m.user_id = a.owner_id
             WHERE a.group_id = ?1 AND a.owner_id = ?2 AND a.app_id = ?3 AND u.disabled = 0",
            params![group, owner, app],
            |r| r.get(0),
        )?;
        if there {
            Ok(())
        } else {
            Err(GroupError::NotFound)
        }
    }

    /// The invitations waiting for this person and the requests to join their groups,
    /// newest first. Nothing from people they blocked or from disabled accounts; no
    /// invitations until their address is confirmed.
    pub fn group_inbox(&self, user: &str) -> Result<GroupInbox, GroupError> {
        let db = self.db.lock().unwrap();
        let mut st = db.prepare(
            "SELECT i.id, g.id, g.name, u.name, u.email, i.message, i.sent_at
             FROM group_invites i
             JOIN user_groups g ON g.id = i.group_id
             JOIN users u ON u.id = i.from_id
             JOIN users me ON me.id = ?1
             WHERE i.to_email = lower(me.email) AND me.email_verified = 1
               AND i.expires_at > ?2 AND u.disabled = 0
               AND NOT EXISTS (SELECT 1 FROM user_blocks b WHERE b.user_id = me.id AND b.blocked_id = i.from_id)
               AND NOT EXISTS (SELECT 1 FROM group_members m WHERE m.group_id = g.id AND m.user_id = me.id)
             ORDER BY i.sent_at DESC, i.id DESC",
        )?;
        let invitations = st
            .query_map(params![user, now()], |r| {
                Ok(GroupInvitation {
                    id: r.get(0)?,
                    group_id: r.get(1)?,
                    group_name: r.get(2)?,
                    from_name: r.get(3)?,
                    from_email: r.get(4)?,
                    message: r.get(5)?,
                    sent_at: r.get(6)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        let mut st = db.prepare(
            "SELECT r.id, g.id, g.name, u.name, u.email, r.note, r.sent_at
             FROM group_requests r
             JOIN user_groups g ON g.id = r.group_id
             JOIN users u ON u.id = r.from_id
             WHERE g.owner_id = ?1 AND u.disabled = 0
               AND NOT EXISTS (SELECT 1 FROM user_blocks b WHERE b.user_id = ?1 AND b.blocked_id = r.from_id)
             ORDER BY r.sent_at DESC, r.id DESC",
        )?;
        let requests = st
            .query_map(params![user], |r| {
                Ok(GroupJoinRequest {
                    id: r.get(0)?,
                    group_id: r.get(1)?,
                    group_name: r.get(2)?,
                    from_name: r.get(3)?,
                    from_email: r.get(4)?,
                    note: r.get(5)?,
                    sent_at: r.get(6)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(GroupInbox {
            invitations,
            requests,
        })
    }

    /// Answer an invitation waiting for this person. Accepting gives the group they are
    /// now in.
    pub fn answer_group_invitation(
        &self,
        user: &str,
        id: i64,
        answer: Answer,
    ) -> Result<Option<GroupSummary>, GroupError> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let Some((group, from)) = invitation_for(&tx, user, id)? else {
            return Err(GroupError::NotFound);
        };
        let joined = match answer {
            Answer::Yes => {
                join_in(&tx, &group, user)?;
                Some(summary_in(&tx, user, &group)?)
            }
            Answer::No => {
                tx.execute("DELETE FROM group_invites WHERE id = ?1", params![id])?;
                None
            }
            Answer::Block => {
                tx.execute("DELETE FROM group_invites WHERE id = ?1", params![id])?;
                block_in(&tx, user, &from)?;
                None
            }
        };
        tx.commit()?;
        Ok(joined)
    }

    /// Ask to join the group of this name whose owner has this address. Whether there is
    /// such a group or not, the answer is the same; the owner sees the request only if
    /// there is, and they have not blocked the person asking.
    pub fn request_to_join(
        &self,
        user: &str,
        name: &str,
        owner_email: &str,
        note: &str,
    ) -> Result<(), GroupError> {
        let name = clean_name(name)?;
        let Some(owner_email) = clean_email(owner_email) else {
            return refused("Write the email address of the person who made the group.");
        };
        let note = trimmed(note, MAX_NOTE);
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let out: i64 = tx.query_row(
            "SELECT COUNT(*) FROM group_requests WHERE from_id = ?1",
            params![user],
            |r| r.get(0),
        )?;
        if out >= MAX_REQUESTS_OUT {
            return refused("You have asked to join too many groups that have not answered yet.");
        }
        let found: Option<(String, String)> = tx
            .query_row(
                "SELECT g.id, g.owner_id FROM user_groups g JOIN users o ON o.id = g.owner_id
                 WHERE lower(o.email) = ?1 AND o.disabled = 0 AND g.name_key = ?2",
                params![owner_email, name_key(&name)],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((group, owner)) = found else {
            return Ok(());
        };
        if role_in(&tx, &group, user)?.is_some() || blocked(&tx, &owner, user)? {
            return Ok(());
        }
        tx.execute(
            "INSERT INTO group_requests (group_id, from_id, note, sent_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (group_id, from_id) DO UPDATE SET note = excluded.note, sent_at = excluded.sent_at",
            params![group, user, note, now()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The owner answers a request to join one of their groups.
    pub fn answer_join_request(
        &self,
        user: &str,
        id: i64,
        answer: Answer,
    ) -> Result<(), GroupError> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let found: Option<(String, String)> = tx
            .query_row(
                "SELECT r.group_id, r.from_id FROM group_requests r
                 JOIN user_groups g ON g.id = r.group_id
                 JOIN users u ON u.id = r.from_id
                 WHERE r.id = ?1 AND g.owner_id = ?2 AND u.disabled = 0",
                params![id, user],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((group, from)) = found else {
            return Err(GroupError::NotFound);
        };
        match answer {
            Answer::Yes => join_in(&tx, &group, &from)?,
            Answer::No => {
                tx.execute("DELETE FROM group_requests WHERE id = ?1", params![id])?;
            }
            Answer::Block => {
                tx.execute("DELETE FROM group_requests WHERE id = ?1", params![id])?;
                block_in(&tx, user, &from)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// The people this person blocked, the latest first.
    pub fn blocked_people(&self, user: &str) -> Result<Vec<BlockedPerson>, GroupError> {
        let db = self.db.lock().unwrap();
        let mut st = db.prepare(
            "SELECT u.id, u.name, u.email, b.at FROM user_blocks b JOIN users u ON u.id = b.blocked_id
             WHERE b.user_id = ?1 ORDER BY b.at DESC",
        )?;
        let rows = st.query_map(params![user], |r| {
            Ok(BlockedPerson {
                id: r.get(0)?,
                name: r.get(1)?,
                email: r.get(2)?,
                at: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Stop blocking someone. `false` when they were not blocked.
    pub fn unblock(&self, user: &str, other: &str) -> Result<bool, GroupError> {
        let db = self.db.lock().unwrap();
        let n = db.execute(
            "DELETE FROM user_blocks WHERE user_id = ?1 AND blocked_id = ?2",
            params![user, other],
        )?;
        Ok(n > 0)
    }

    /// Someone registered their GUN key: the chats of their groups can let them in now.
    pub fn group_chats_need(&self, user: &str) {
        let _ = self.db.lock().unwrap().execute(
            "UPDATE user_groups SET chat_dirty = chat_dirty + 1
             WHERE id IN (SELECT group_id FROM group_members WHERE user_id = ?1)",
            params![user],
        );
    }

    /// Did `who` block `whom`? (Send to… drops what a blocked person sends.)
    pub fn has_blocked(&self, who: &str, whom: &str) -> Result<bool, String> {
        blocked(&self.db.lock().unwrap(), who, whom).map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Allow;

    struct People {
        auth: Auth,
        ann: String,
        bob: String,
        cat: String,
    }

    fn people() -> People {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        let (_, a) = auth.register("ann@x.co", "longenoughpw", "Ann").unwrap();
        let (_, b) = auth.register("bob@x.co", "longenoughpw", "Bob").unwrap();
        let (_, c) = auth.register("cat@x.co", "longenoughpw", "Cat").unwrap();
        for e in ["ann@x.co", "bob@x.co", "cat@x.co"] {
            auth.set_email_verified(e).unwrap();
        }
        People {
            auth,
            ann: a.id,
            bob: b.id,
            cat: c.id,
        }
    }

    fn emails(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn outcomes(v: &[GroupInviteOutcome]) -> Vec<(&str, &str)> {
        v.iter()
            .map(|o| (o.email.as_str(), o.outcome.as_str()))
            .collect()
    }

    #[test]
    fn a_group_is_made_with_its_owner_and_invitations() {
        let p = people();
        let made = p
            .auth
            .create_group(
                &p.ann,
                "  Book   club ",
                &emails(&["BOB@x.co", "new@y.org", "bob@x.co", "ann@x.co", "nope", ""]),
                "Come read",
            )
            .unwrap();
        assert_eq!(made.group.name, "Book club");
        assert_eq!((made.group.role.as_str(), made.group.members), ("owner", 1));
        assert_eq!(
            outcomes(&made.invites),
            vec![
                ("bob@x.co", "invited"),
                ("new@y.org", "waiting"),
                ("ann@x.co", "yourself"),
                ("nope", "invalid")
            ]
        );
        let detail = p.auth.group(&p.ann, &made.group.id).unwrap();
        assert_eq!(detail.members.len(), 1);
        let pending: Vec<_> = detail
            .invites
            .iter()
            .map(|i| (i.email.as_str(), i.external))
            .collect();
        assert!(pending.contains(&("bob@x.co", false)) && pending.contains(&("new@y.org", true)));
        // Bob is not in it yet, so he cannot see it.
        assert_eq!(
            p.auth.group(&p.bob, &made.group.id),
            Err(GroupError::NotFound)
        );
        // The same name, in any case, is refused for the same owner; another owner may use it.
        assert!(matches!(
            p.auth.create_group(&p.ann, "BOOK CLUB", &[], ""),
            Err(GroupError::Refused(_))
        ));
        p.auth.create_group(&p.bob, "Book club", &[], "").unwrap();
        assert!(matches!(
            p.auth.create_group(&p.ann, "   ", &[], ""),
            Err(GroupError::Refused(_))
        ));
        assert!(matches!(
            p.auth.create_group(&p.ann, &"x".repeat(61), &[], ""),
            Err(GroupError::Refused(_))
        ));
    }

    #[test]
    fn an_accepted_invitation_makes_a_member() {
        let p = people();
        let g = p
            .auth
            .create_group(&p.ann, "Club", &emails(&["bob@x.co"]), "hi")
            .unwrap()
            .group;
        let inbox = p.auth.group_inbox(&p.bob).unwrap();
        assert_eq!(inbox.invitations.len(), 1);
        let inv = &inbox.invitations[0];
        assert_eq!(
            (
                inv.group_name.as_str(),
                inv.from_email.as_str(),
                inv.message.as_str()
            ),
            ("Club", "ann@x.co", "hi")
        );
        assert!(p.auth.group_inbox(&p.cat).unwrap().invitations.is_empty());
        assert_eq!(
            p.auth.answer_group_invitation(&p.cat, inv.id, Answer::Yes),
            Err(GroupError::NotFound),
            "only the person invited answers"
        );
        let joined = p
            .auth
            .answer_group_invitation(&p.bob, inv.id, Answer::Yes)
            .unwrap()
            .unwrap();
        assert_eq!((joined.role.as_str(), joined.members), ("member", 2));
        assert!(p.auth.group_inbox(&p.bob).unwrap().invitations.is_empty());
        assert_eq!(p.auth.groups_of(&p.bob).unwrap().len(), 1);
        let detail = p.auth.group(&p.bob, &g.id).unwrap();
        assert_eq!(
            detail
                .members
                .iter()
                .map(|m| m.email.as_str())
                .collect::<Vec<_>>(),
            ["ann@x.co", "bob@x.co"]
        );
        assert!(
            detail.invites.is_empty(),
            "members do not see the invitations"
        );
        // Inviting a member again says so.
        assert_eq!(
            outcomes(
                &p.auth
                    .invite_to_group(&p.ann, &g.id, &emails(&["bob@x.co"]), "")
                    .unwrap()
            ),
            vec![("bob@x.co", "member")]
        );
        // A member cannot invite, rename or delete.
        for r in [
            p.auth
                .invite_to_group(&p.bob, &g.id, &emails(&["cat@x.co"]), "")
                .map(|_| ()),
            p.auth.rename_group(&p.bob, &g.id, "Mine").map(|_| ()),
            p.auth.delete_group(&p.bob, &g.id),
        ] {
            assert!(matches!(r, Err(GroupError::Refused(_))));
        }
    }

    #[test]
    fn a_refused_invitation_goes_and_inviting_again_waits() {
        let p = people();
        let g = p
            .auth
            .create_group(&p.ann, "Club", &emails(&["bob@x.co"]), "")
            .unwrap()
            .group;
        assert_eq!(
            outcomes(
                &p.auth
                    .invite_to_group(&p.ann, &g.id, &emails(&["bob@x.co"]), "")
                    .unwrap()
            ),
            vec![("bob@x.co", "already")]
        );
        let id = p.auth.group_inbox(&p.bob).unwrap().invitations[0].id;
        assert_eq!(
            p.auth
                .answer_group_invitation(&p.bob, id, Answer::No)
                .unwrap(),
            None
        );
        assert!(p.auth.group_inbox(&p.bob).unwrap().invitations.is_empty());
        assert_eq!(p.auth.groups_of(&p.bob).unwrap().len(), 0);
        assert!(!p.auth.has_blocked(&p.bob, &p.ann).unwrap());
        // The owner can take back an invitation.
        p.auth
            .invite_to_group(&p.ann, &g.id, &emails(&["cat@x.co"]), "")
            .unwrap();
        let inv = p.auth.group(&p.ann, &g.id).unwrap().invites[0].id;
        assert_eq!(
            p.auth.cancel_group_invite(&p.bob, &g.id, inv),
            Err(GroupError::NotFound)
        );
        p.auth.cancel_group_invite(&p.ann, &g.id, inv).unwrap();
        assert!(p.auth.group_inbox(&p.cat).unwrap().invitations.is_empty());
    }

    #[test]
    fn blocking_the_inviter_hides_everything_of_theirs() {
        let p = people();
        let g = p
            .auth
            .create_group(&p.ann, "Club", &emails(&["bob@x.co"]), "")
            .unwrap()
            .group;
        let w = tenkts_store::screen::Windows::default();
        let sent = crate::auth::inbox::Outgoing {
            title: "Pong",
            prompt: "",
            html: "<p>1</p>",
            windows: &w,
            thumb: None,
            note: "",
            gun: None,
        };
        p.auth.send_app(&p.ann, "bob@x.co", &sent).unwrap();
        let id = p.auth.group_inbox(&p.bob).unwrap().invitations[0].id;
        p.auth
            .answer_group_invitation(&p.bob, id, Answer::Block)
            .unwrap();
        assert!(p.auth.has_blocked(&p.bob, &p.ann).unwrap());
        assert!(
            p.auth.inbox(&p.bob).unwrap().is_empty(),
            "the app she sent before goes too"
        );
        // What she sends now is dropped, and she is told it went.
        p.auth.send_app(&p.ann, "bob@x.co", &sent).unwrap();
        assert!(p.auth.inbox(&p.bob).unwrap().is_empty());
        let g2 = p
            .auth
            .create_group(&p.ann, "Other", &emails(&["bob@x.co"]), "")
            .unwrap();
        assert_eq!(outcomes(&g2.invites), vec![("bob@x.co", "invited")]);
        assert!(p.auth.group_inbox(&p.bob).unwrap().invitations.is_empty());
        let blocked = p.auth.blocked_people(&p.bob).unwrap();
        assert_eq!(
            blocked.iter().map(|b| b.email.as_str()).collect::<Vec<_>>(),
            ["ann@x.co"]
        );
        // Unblocking lets new things through (not the dropped ones).
        assert!(p.auth.unblock(&p.bob, &p.ann).unwrap());
        assert!(!p.auth.unblock(&p.bob, &p.ann).unwrap());
        p.auth
            .invite_to_group(&p.ann, &g.id, &emails(&["bob@x.co"]), "")
            .unwrap();
        assert_eq!(p.auth.group_inbox(&p.bob).unwrap().invitations.len(), 1);
    }

    #[test]
    fn asking_to_join_answers_the_same_whether_the_group_exists_or_not() {
        let p = people();
        let g = p.auth.create_group(&p.ann, "Chess", &[], "").unwrap().group;
        p.auth
            .request_to_join(&p.bob, "chess", "ANN@x.co", "let me in")
            .unwrap();
        p.auth
            .request_to_join(&p.bob, "Nothing", "ann@x.co", "")
            .unwrap();
        p.auth
            .request_to_join(&p.bob, "Chess", "nobody@x.co", "")
            .unwrap();
        p.auth
            .request_to_join(&p.ann, "Chess", "ann@x.co", "")
            .unwrap();
        assert!(matches!(
            p.auth.request_to_join(&p.bob, "Chess", "nope", ""),
            Err(GroupError::Refused(_))
        ));
        let inbox = p.auth.group_inbox(&p.ann).unwrap();
        assert_eq!(inbox.requests.len(), 1);
        let r = &inbox.requests[0];
        assert_eq!(
            (
                r.from_email.as_str(),
                r.note.as_str(),
                r.group_name.as_str()
            ),
            ("bob@x.co", "let me in", "Chess")
        );
        assert_eq!(p.auth.groups_of(&p.ann).unwrap()[0].requests, 1);
        // Asking again replaces the note; only the owner answers.
        p.auth
            .request_to_join(&p.bob, "Chess", "ann@x.co", "please")
            .unwrap();
        let inbox = p.auth.group_inbox(&p.ann).unwrap();
        assert_eq!(
            (inbox.requests.len(), inbox.requests[0].note.as_str()),
            (1, "please")
        );
        assert_eq!(
            p.auth
                .answer_join_request(&p.bob, inbox.requests[0].id, Answer::Yes),
            Err(GroupError::NotFound)
        );
        p.auth
            .answer_join_request(&p.ann, inbox.requests[0].id, Answer::Yes)
            .unwrap();
        assert_eq!(p.auth.group(&p.bob, &g.id).unwrap().group.role, "member");
        assert!(p.auth.group_inbox(&p.ann).unwrap().requests.is_empty());
        // Refusing and blocking.
        p.auth
            .request_to_join(&p.cat, "Chess", "ann@x.co", "")
            .unwrap();
        let id = p.auth.group_inbox(&p.ann).unwrap().requests[0].id;
        p.auth
            .answer_join_request(&p.ann, id, Answer::Block)
            .unwrap();
        assert!(p.auth.has_blocked(&p.ann, &p.cat).unwrap());
        p.auth
            .request_to_join(&p.cat, "Chess", "ann@x.co", "again")
            .unwrap();
        assert!(p.auth.group_inbox(&p.ann).unwrap().requests.is_empty());
    }

    #[test]
    fn members_leave_and_owners_take_them_out() {
        let p = people();
        let g = p
            .auth
            .create_group(&p.ann, "Club", &emails(&["bob@x.co", "cat@x.co"]), "")
            .unwrap()
            .group;
        for who in [&p.bob, &p.cat] {
            let id = p.auth.group_inbox(who).unwrap().invitations[0].id;
            p.auth
                .answer_group_invitation(who, id, Answer::Yes)
                .unwrap();
        }
        assert!(matches!(
            p.auth.remove_from_group(&p.bob, &g.id, &p.cat),
            Err(GroupError::Refused(_))
        ));
        assert!(matches!(
            p.auth.remove_from_group(&p.ann, &g.id, &p.ann),
            Err(GroupError::Refused(_))
        ));
        p.auth.remove_from_group(&p.bob, &g.id, &p.bob).unwrap();
        p.auth.remove_from_group(&p.ann, &g.id, &p.cat).unwrap();
        assert_eq!(
            p.auth.remove_from_group(&p.ann, &g.id, &p.cat),
            Err(GroupError::NotFound)
        );
        assert_eq!(p.auth.groups_of(&p.ann).unwrap()[0].members, 1);
        assert!(p.auth.groups_of(&p.bob).unwrap().is_empty());
        p.auth.rename_group(&p.ann, &g.id, "Renamed").unwrap();
        p.auth.delete_group(&p.ann, &g.id).unwrap();
        assert!(p.auth.groups_of(&p.ann).unwrap().is_empty());
        assert_eq!(p.auth.group(&p.ann, &g.id), Err(GroupError::NotFound));
    }

    #[test]
    fn an_invitation_waits_for_an_account_with_its_address() {
        let p = people();
        p.auth
            .create_group(&p.ann, "Club", &emails(&["dan@x.co"]), "join us")
            .unwrap();
        let (_, dan) = p.auth.register("Dan@X.co", "longenoughpw", "Dan").unwrap();
        assert!(
            p.auth.group_inbox(&dan.id).unwrap().invitations.is_empty(),
            "not before the address is confirmed"
        );
        p.auth.set_email_verified("dan@x.co").unwrap();
        let inbox = p.auth.group_inbox(&dan.id).unwrap();
        assert_eq!(inbox.invitations.len(), 1);
        assert_eq!(inbox.invitations[0].message, "join us");
    }

    #[test]
    fn an_invitation_lets_its_address_past_the_allow_list() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("ann@x.co"));
        let (_, ann) = auth.register("ann@x.co", "longenoughpw", "Ann").unwrap();
        auth.set_email_verified("ann@x.co").unwrap();
        assert!(auth.register("dan@y.org", "longenoughpw", "Dan").is_err());
        auth.create_group(&ann.id, "Club", &emails(&["dan@y.org"]), "")
            .unwrap();
        let (_, dan) = auth.register("dan@y.org", "longenoughpw", "Dan").unwrap();
        assert!(
            auth.group_inbox(&dan.id).unwrap().invitations.is_empty(),
            "not before confirming"
        );
        assert!(
            auth.register("eve@y.org", "longenoughpw", "Eve").is_err(),
            "only the invited address"
        );
    }

    #[test]
    fn deleting_an_account_takes_its_groups_and_memberships() {
        let p = people();
        let g = p
            .auth
            .create_group(&p.ann, "Club", &emails(&["bob@x.co"]), "")
            .unwrap()
            .group;
        let id = p.auth.group_inbox(&p.bob).unwrap().invitations[0].id;
        p.auth
            .answer_group_invitation(&p.bob, id, Answer::Yes)
            .unwrap();
        p.auth
            .create_group(&p.bob, "His", &emails(&["ann@x.co"]), "")
            .unwrap();
        p.auth.delete_user("ann@x.co").unwrap();
        assert!(p
            .auth
            .groups_of(&p.bob)
            .unwrap()
            .iter()
            .all(|s| s.id != g.id));
        assert_eq!(p.auth.groups_of(&p.bob).unwrap()[0].members, 1);
    }

    #[test]
    fn limits_hold() {
        let p = people();
        let many: Vec<String> = (0..21).map(|i| format!("p{i}@x.co")).collect();
        assert!(matches!(
            p.auth.create_group(&p.ann, "Big", &many, ""),
            Err(GroupError::Refused(_))
        ));
        let g = p
            .auth
            .create_group(&p.ann, "Big", &many[..20], "")
            .unwrap()
            .group;
        let more: Vec<String> = (20..51).map(|i| format!("p{i}@x.co")).collect();
        let out = p
            .auth
            .invite_to_group(&p.ann, &g.id, &more[..20], "")
            .unwrap();
        assert!(out.iter().all(|o| o.outcome == "waiting"));
        let out = p
            .auth
            .invite_to_group(&p.ann, &g.id, &more[20..], "")
            .unwrap();
        assert_eq!(
            out.iter().filter(|o| o.outcome == "full").count(),
            1,
            "50 waiting at most"
        );
        for i in 0..MAX_OWNED - 1 {
            p.auth
                .create_group(&p.ann, &format!("g{i}"), &[], "")
                .unwrap();
        }
        assert!(matches!(
            p.auth.create_group(&p.ann, "one more", &[], ""),
            Err(GroupError::Refused(_))
        ));
        for i in 0..MAX_REQUESTS_OUT {
            p.auth
                .request_to_join(&p.bob, &format!("g{i}"), "ann@x.co", "")
                .unwrap();
        }
        assert!(matches!(
            p.auth.request_to_join(&p.bob, "Big", "ann@x.co", ""),
            Err(GroupError::Refused(_))
        ));
    }

    #[test]
    fn members_share_apps_into_the_gallery_and_take_them_out() {
        let p = people();
        let g = p
            .auth
            .create_group(&p.ann, "Club", &emails(&["bob@x.co"]), "")
            .unwrap()
            .group;
        let id = p.auth.group_inbox(&p.bob).unwrap().invitations[0].id;
        p.auth
            .answer_group_invitation(&p.bob, id, Answer::Yes)
            .unwrap();
        assert_eq!(
            p.auth.share_to_group(&p.cat, &g.id, 1),
            Err(GroupError::NotFound),
            "not a member"
        );
        p.auth.share_to_group(&p.bob, &g.id, 7).unwrap();
        p.auth.share_to_group(&p.bob, &g.id, 7).unwrap();
        p.auth.share_to_group(&p.ann, &g.id, 3).unwrap();
        assert_eq!(p.auth.group_app_refs(&p.ann, &g.id).unwrap().len(), 2);
        assert!(p.auth.group_app_visible(&p.ann, &g.id, &p.bob, 7).is_ok());
        assert_eq!(
            p.auth.group_app_visible(&p.cat, &g.id, &p.bob, 7),
            Err(GroupError::NotFound)
        );
        assert_eq!(
            p.auth.group_app_refs(&p.cat, &g.id),
            Err(GroupError::NotFound)
        );
        // Bob cannot take out what Ann shared; Ann, the owner, can take out anything.
        assert!(matches!(
            p.auth.unshare_from_group(&p.bob, &g.id, &p.ann, 3),
            Err(GroupError::Refused(_))
        ));
        p.auth.unshare_from_group(&p.ann, &g.id, &p.ann, 3).unwrap();
        assert_eq!(
            p.auth.unshare_from_group(&p.ann, &g.id, &p.ann, 3),
            Err(GroupError::NotFound)
        );
        // Leaving takes what Bob shared with him.
        p.auth.remove_from_group(&p.bob, &g.id, &p.bob).unwrap();
        assert!(p.auth.group_app_refs(&p.ann, &g.id).unwrap().is_empty());
    }

    #[test]
    fn answers_parse() {
        assert_eq!(Answer::parse("accept"), Some(Answer::Yes));
        assert_eq!(Answer::parse("approve"), Some(Answer::Yes));
        assert_eq!(Answer::parse("refuse"), Some(Answer::No));
        assert_eq!(Answer::parse("block"), Some(Answer::Block));
        assert_eq!(Answer::parse("maybe"), None);
    }
}
