//! The emails people send through the server (Share > Send by email…), kept as sent:
//! who sent it, to whom, the subject and the message. They also count toward the
//! sender's daily limit.

use super::{err, now, Auth};
use crate::mail::Outgoing;
use rusqlite::params;

const DAY: i64 = 24 * 60 * 60;

/// One email someone sent, as kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentEmail {
    pub id: i64,
    pub recipients: String,
    pub subject: String,
    pub body: String,
    pub sent_at: i64,
}

impl Auth {
    /// Keep `mail` as sent by `from`, before it goes out, so two at once cannot both slip
    /// under the limit. Refused when they already sent `limit` in the last 24 hours.
    /// Returns its id, for `forget_email` when sending fails.
    pub fn reserve_email(&self, from: &str, mail: &Outgoing, limit: i64) -> Result<i64, String> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let sent: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM sent_emails WHERE from_id = ?1 AND sent_at > ?2",
                params![from, now() - DAY],
                |r| r.get(0),
            )
            .map_err(err)?;
        if sent >= limit {
            return Err(format!(
                "You have sent {limit} emails in the last 24 hours, the most this server allows. Try again later."
            ));
        }
        tx.execute(
            "INSERT INTO sent_emails (from_id, recipients, subject, body, sent_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![from, mail.recipients(), mail.subject, mail.body, now()],
        )
        .map_err(err)?;
        let id = tx.last_insert_rowid();
        tx.commit().map_err(err)?;
        Ok(id)
    }

    /// Drop an email kept by `reserve_email` that could not be sent.
    pub fn forget_email(&self, id: i64) -> Result<(), String> {
        let db = self.db.lock().unwrap();
        db.execute("DELETE FROM sent_emails WHERE id = ?1", params![id])
            .map_err(err)?;
        Ok(())
    }

    /// The emails someone sent, newest first.
    pub fn sent_emails(&self, from: &str) -> Result<Vec<SentEmail>, String> {
        let db = self.db.lock().unwrap();
        let mut st = db
            .prepare(
                "SELECT id, recipients, subject, body, sent_at FROM sent_emails
                 WHERE from_id = ?1 ORDER BY sent_at DESC, id DESC",
            )
            .map_err(err)?;
        let rows = st
            .query_map(params![from], |r| {
                Ok(SentEmail {
                    id: r.get(0)?,
                    recipients: r.get(1)?,
                    subject: r.get(2)?,
                    body: r.get(3)?,
                    sent_at: r.get(4)?,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Allow;

    #[test]
    fn emails_are_kept_and_limited_per_day() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        let (_, ann) = auth.register("ann@x.co", "longenoughpw", "Ann").unwrap();
        let (_, bob) = auth.register("bob@x.co", "longenoughpw", "Bob").unwrap();
        let mail = |subject: &str| {
            Outgoing::check(&["c@d.org".to_string()], subject, "Look at this").unwrap()
        };
        let first = auth.reserve_email(&ann.id, &mail("One"), 2).unwrap();
        auth.reserve_email(&ann.id, &mail("Two"), 2).unwrap();
        assert!(
            auth.reserve_email(&ann.id, &mail("Three"), 2).is_err(),
            "over the limit"
        );
        assert!(
            auth.reserve_email(&bob.id, &mail("Bob's"), 2).is_ok(),
            "the limit is per account"
        );
        let kept = auth.sent_emails(&ann.id).unwrap();
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[1].subject, "One");
        assert_eq!(kept[1].recipients, "c@d.org");
        assert_eq!(kept[1].body, "Look at this");
        // One that could not be sent is dropped and no longer counts.
        auth.forget_email(first).unwrap();
        assert_eq!(auth.sent_emails(&ann.id).unwrap().len(), 1);
        assert!(auth.reserve_email(&ann.id, &mail("Three"), 2).is_ok());
    }
}
