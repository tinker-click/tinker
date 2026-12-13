//! Apps sent from one person to another on the same server (Share > Send to…). The
//! sender's app is kept here as it was when sent; it reaches the receiver's library
//! only when they accept it from their inbox, and declining throws the copy away.

use super::{err, now, Auth};
use rusqlite::{params, OptionalExtension};
use tenkts_store::{screen::Windows, InboxApp, InboxItem};

/// Largest app that can be sent, pictures included (the same as a published page).
pub const MAX_HTML: usize = super::site::MAX_HTML;
/// Most apps one inbox holds; past that the receiver has to accept or decline some first.
pub const MAX_INBOX: i64 = 100;
const MAX_NOTE: usize = 500;
const MAX_THUMB: usize = 300_000;

/// What is sent: a snapshot of one app of the sender's library.
pub struct Outgoing<'a> {
    pub title: &'a str,
    pub prompt: &'a str,
    pub html: &'a str,
    pub windows: &'a Windows,
    pub thumb: Option<&'a str>,
    pub note: &'a str,
    /// The sender's data space on GUN (`<owner>/<uid>`, checked to be theirs), when the
    /// app's data is shared with the receiver.
    pub gun: Option<&'a str>,
}

impl Auth {
    /// Put a copy of an app in the inbox of the person with this address. Sending the
    /// same app to the same person again, before they answer, replaces the first one.
    pub fn send_app(&self, from: &str, to_email: &str, app: &Outgoing) -> Result<(), String> {
        let to_email = to_email.trim();
        if to_email.is_empty() || !to_email.contains('@') {
            return Err("Write the email address of the person to send it to.".into());
        }
        if app.html.len() > MAX_HTML {
            return Err(format!(
                "This app is too large to send (more than {} MB).",
                MAX_HTML / 1024 / 1024
            ));
        }
        let note: String = app.note.trim().chars().take(MAX_NOTE).collect();
        if let Some(link) = app.gun {
            let (owner, _) = super::gun::check_link(link)?;
            if self.gun_keys_of(from)?.map(|k| k.pub_key).as_deref() != Some(owner.as_str()) {
                return Err("Only the owner of an app's data can share it.".into());
            }
        }
        let thumb = app
            .thumb
            .filter(|t| t.starts_with("data:image/") && t.len() <= MAX_THUMB);
        let windows = serde_json::to_string(app.windows).map_err(err)?;
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let to: Option<String> = tx
            .query_row(
                "SELECT id FROM users WHERE lower(email) = lower(?1) AND disabled = 0",
                params![to_email],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        let Some(to) = to else {
            return Err(format!(
                "No one with the address {to_email} uses this server."
            ));
        };
        if to == from {
            return Err("That is your own address.".into());
        }
        // Someone who blocked the sender gets nothing, and the sender is not told.
        let blocked: bool = tx
            .query_row(
                "SELECT COUNT(*) > 0 FROM user_blocks WHERE user_id = ?1 AND blocked_id = ?2",
                params![to, from],
                |r| r.get(0),
            )
            .map_err(err)?;
        if blocked {
            return Ok(());
        }
        let again: Option<i64> = tx
            .query_row(
                "SELECT id FROM sent_apps WHERE from_id = ?1 AND to_id = ?2 AND html = ?3",
                params![from, to, app.html],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        if let Some(id) = again {
            tx.execute(
                "UPDATE sent_apps SET title = ?2, prompt = ?3, windows = ?4, thumb = ?5, note = ?6, sent_at = ?7, gun = ?8
                 WHERE id = ?1",
                params![id, app.title, app.prompt, windows, thumb, note, now(), app.gun],
            )
            .map_err(err)?;
        } else {
            let n: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM sent_apps WHERE to_id = ?1",
                    params![to],
                    |r| r.get(0),
                )
                .map_err(err)?;
            if n >= MAX_INBOX {
                return Err(format!("The inbox of {to_email} is full."));
            }
            tx.execute(
                "INSERT INTO sent_apps (from_id, to_id, title, prompt, html, windows, thumb, note, sent_at, gun)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![from, to, app.title, app.prompt, app.html, windows, thumb, note, now(), app.gun],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(err)
    }

    /// The apps waiting in someone's inbox, newest first, without the apps themselves.
    /// Apps from disabled accounts are left out.
    pub fn inbox(&self, user: &str) -> Result<Vec<InboxItem>, String> {
        self.inbox_items(user, true)
    }

    /// The picture of one app of someone's inbox. `None` when it has none, or is not theirs.
    pub fn inbox_thumb(&self, user: &str, id: i64) -> Result<Option<String>, String> {
        let db = self.db.lock().unwrap();
        db.query_row(
            "SELECT s.thumb FROM sent_apps s JOIN users u ON u.id = s.from_id
             WHERE s.id = ?1 AND s.to_id = ?2 AND u.disabled = 0",
            params![id, user],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()
        .map(Option::flatten)
        .map_err(err)
    }

    /// `inbox`, with their pictures or without: checking for new ones needs none.
    pub fn inbox_items(&self, user: &str, pictures: bool) -> Result<Vec<InboxItem>, String> {
        let db = self.db.lock().unwrap();
        let thumb = if pictures { "s.thumb" } else { "NULL" };
        let mut st = db
            .prepare(&format!(
                "SELECT s.id, u.name, u.email, s.title, s.prompt, s.note, s.sent_at, {thumb}, s.gun
                 FROM sent_apps s JOIN users u ON u.id = s.from_id
                 WHERE s.to_id = ?1 AND u.disabled = 0
                 ORDER BY s.sent_at DESC, s.id DESC"
            ))
            .map_err(err)?;
        let rows = st
            .query_map(params![user], |r| {
                Ok(InboxItem {
                    id: r.get(0)?,
                    from_name: r.get(1)?,
                    from_email: r.get(2)?,
                    title: r.get(3)?,
                    prompt: r.get(4)?,
                    note: r.get(5)?,
                    sent_at: r.get(6)?,
                    thumb: r.get(7)?,
                    gun: r.get(8)?,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    /// One app of someone's inbox, with its HTML. `None` when it is not theirs or gone.
    pub fn inbox_app(&self, user: &str, id: i64) -> Result<Option<InboxApp>, String> {
        let db = self.db.lock().unwrap();
        db.query_row(
            "SELECT s.id, u.name, u.email, s.title, s.prompt, s.note, s.sent_at, s.thumb, s.html, s.windows, s.gun
             FROM sent_apps s JOIN users u ON u.id = s.from_id
             WHERE s.id = ?1 AND s.to_id = ?2 AND u.disabled = 0",
            params![id, user],
            |r| {
                let windows: String = r.get(9)?;
                Ok(InboxApp {
                    item: InboxItem {
                        id: r.get(0)?,
                        from_name: r.get(1)?,
                        from_email: r.get(2)?,
                        title: r.get(3)?,
                        prompt: r.get(4)?,
                        note: r.get(5)?,
                        sent_at: r.get(6)?,
                        thumb: r.get(7)?,
                        gun: r.get(10)?,
                    },
                    html: r.get(8)?,
                    windows: serde_json::from_str(&windows).unwrap_or_default(),
                })
            },
        )
        .optional()
        .map_err(err)
    }

    /// Take an app out of someone's inbox (once accepted, or to decline it). `false` when
    /// it was not there.
    pub fn inbox_remove(&self, user: &str, id: i64) -> bool {
        self.db
            .lock()
            .unwrap()
            .execute(
                "DELETE FROM sent_apps WHERE id = ?1 AND to_id = ?2",
                params![id, user],
            )
            .map(|n| n > 0)
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Allow;

    fn two() -> (Auth, String, String) {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        let (_, a) = auth.register("ann@x.co", "longenoughpw", "Ann").unwrap();
        let (_, b) = auth.register("bob@x.co", "longenoughpw", "Bob").unwrap();
        (auth, a.id, b.id)
    }

    fn app<'a>(html: &'a str, windows: &'a Windows) -> Outgoing<'a> {
        Outgoing {
            title: "Pong",
            prompt: "a game of pong",
            html,
            windows,
            thumb: None,
            note: "  try this  ",
            gun: None,
        }
    }

    #[test]
    fn an_app_can_carry_its_shared_data_only_from_its_owner() {
        let (auth, ann, bob) = two();
        let w = Windows::default();
        const PUB: &str = "PowQqzMVPdcYScnt1bBe60WqYVt9G5_Hbu8hjuquwAs.IpTHX7GhwDKXg2bPgfWsXJwxMXUrOqSgeW4x5taZWyI";
        let link = format!("{PUB}/app1");
        let with = |html| Outgoing {
            gun: Some(&link),
            ..app(html, &w)
        };
        // Ann has no GUN key yet, so the space cannot be hers.
        assert!(auth.send_app(&ann, "bob@x.co", &with("<p>1</p>")).is_err());
        auth.set_gun_keys(&ann, PUB, PUB).unwrap();
        auth.send_app(&ann, "bob@x.co", &with("<p>1</p>")).unwrap();
        let item = &auth.inbox(&bob).unwrap()[0];
        assert_eq!(item.gun.as_deref(), Some(link.as_str()));
        assert_eq!(
            auth.inbox_app(&bob, item.id)
                .unwrap()
                .unwrap()
                .item
                .gun
                .as_deref(),
            Some(link.as_str())
        );
        // Bob cannot pass Ann's data on as his own.
        assert!(auth.send_app(&bob, "ann@x.co", &with("<p>2</p>")).is_err());
    }

    #[test]
    fn an_app_waits_in_the_inbox_until_taken_out() {
        let (auth, ann, bob) = two();
        let w = Windows::default();
        auth.send_app(&ann, " BOB@x.co ", &app("<p>1</p>", &w))
            .unwrap();
        assert!(
            auth.inbox(&ann).unwrap().is_empty(),
            "the sender's inbox is empty"
        );
        let items = auth.inbox(&bob).unwrap();
        assert_eq!(items.len(), 1);
        let it = &items[0];
        assert_eq!(
            (
                it.from_name.as_str(),
                it.from_email.as_str(),
                it.title.as_str(),
                it.note.as_str()
            ),
            ("Ann", "ann@x.co", "Pong", "try this")
        );
        assert!(
            auth.inbox_app(&ann, it.id).unwrap().is_none(),
            "only the receiver reads it"
        );
        assert_eq!(
            auth.inbox_app(&bob, it.id).unwrap().unwrap().html,
            "<p>1</p>"
        );
        assert!(
            !auth.inbox_remove(&ann, it.id),
            "only the receiver removes it"
        );
        assert!(auth.inbox_remove(&bob, it.id));
        assert!(auth.inbox(&bob).unwrap().is_empty());
    }

    #[test]
    fn sending_again_replaces_and_bad_addresses_are_refused() {
        let (auth, ann, bob) = two();
        let w = Windows::default();
        auth.send_app(&ann, "bob@x.co", &app("<p>1</p>", &w))
            .unwrap();
        auth.send_app(&ann, "bob@x.co", &app("<p>1</p>", &w))
            .unwrap();
        auth.send_app(&ann, "bob@x.co", &app("<p>2</p>", &w))
            .unwrap();
        assert_eq!(auth.inbox(&bob).unwrap().len(), 2);
        assert!(auth
            .send_app(&ann, "nobody@x.co", &app("<p>1</p>", &w))
            .is_err());
        assert!(auth
            .send_app(&ann, "ann@x.co", &app("<p>1</p>", &w))
            .is_err());
        assert!(auth.send_app(&ann, "", &app("<p>1</p>", &w)).is_err());
        auth.set_disabled("ann@x.co", true).unwrap();
        assert!(
            auth.inbox(&bob).unwrap().is_empty(),
            "apps from disabled accounts are hidden"
        );
        assert!(auth
            .send_app(&bob, "ann@x.co", &app("<p>1</p>", &w))
            .is_err());
    }
}
