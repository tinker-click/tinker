//! How much each person asks the prompt clarifier through the server
//! (`clarifier_proxy`), and how much they may. One row per person, day and login,
//! added to on every call; nothing of what was asked or answered is kept. Calls to a
//! login people set up on their own device never reach the server and are not counted.

use super::{err, now, Auth};
use rusqlite::{params, Connection};
use serde::Serialize;

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS clarifier_usage (
    user_id      TEXT    NOT NULL,
    day          INTEGER NOT NULL,
    login        TEXT    NOT NULL,
    calls        INTEGER NOT NULL DEFAULT 0,
    answered     INTEGER NOT NULL DEFAULT 0,
    input_tokens INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (user_id, day, login)
);
";

/// Days of counts kept.
pub const KEEP_DAYS: i64 = 90;
/// The usual limits, when `server_settings` has none (`clarifier.per_minute`,
/// `clarifier.per_day`). 0 there means no limit.
pub const PER_MINUTE: u64 = 120;
pub const PER_DAY: u64 = 3000;
/// The `server_settings` keys of the limits.
pub const PER_MINUTE_KEY: &str = "clarifier.per_minute";
pub const PER_DAY_KEY: &str = "clarifier.per_day";

/// Days since the epoch, UTC.
pub fn day_of(t: i64) -> i64 {
    t.div_euclid(86_400)
}

/// Seconds until the next midnight UTC, at least 1.
pub fn until_midnight(t: i64) -> u64 {
    (86_400 - t.rem_euclid(86_400)).max(1) as u64
}

/// Drop the counts older than `KEEP_DAYS`.
pub(super) fn prune(db: &Connection) -> rusqlite::Result<usize> {
    db.execute(
        "DELETE FROM clarifier_usage WHERE day < ?1",
        params![day_of(now()) - KEEP_DAYS],
    )
}

/// The clarifier limits of one person, as set now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Limits {
    /// Calls a minute; 0: no limit.
    pub per_minute: u64,
    /// Calls a day (UTC); 0: no limit.
    pub per_day: u64,
}

/// One person's calls with one login over the days asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UsageLine {
    pub email: String,
    pub login: String,
    pub days: i64,
    pub calls: i64,
    pub answered: i64,
    pub input_tokens: i64,
}

/// What one call through the proxy adds.
#[derive(Clone, Debug, Default)]
pub struct Counted {
    pub answered: bool,
    pub input_tokens: u64,
}

impl Auth {
    /// The limits, read on each call so a change needs no restart.
    pub fn clarifier_limits(&self) -> Limits {
        let db = self.db.lock().unwrap();
        let read = |key: &str, usual: u64| {
            db.query_row(
                "SELECT value FROM server_settings WHERE key = ?1",
                params![key],
                |r| r.get::<_, String>(0),
            )
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(usual)
        };
        Limits {
            per_minute: read(PER_MINUTE_KEY, PER_MINUTE),
            per_day: read(PER_DAY_KEY, PER_DAY),
        }
    }

    /// When a limit (`PER_MINUTE_KEY` or `PER_DAY_KEY`) was set here; `None`: it is
    /// the usual one.
    pub fn clarifier_limit_set_at(&self, key: &str) -> Option<i64> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT set_at FROM server_settings WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .ok()
    }

    /// Set a limit (`PER_MINUTE_KEY` or `PER_DAY_KEY`); `None` goes back to the usual one.
    pub fn set_clarifier_limit(&self, key: &str, value: Option<u64>) -> Result<(), String> {
        if key != PER_MINUTE_KEY && key != PER_DAY_KEY {
            return Err(format!("no clarifier limit named {key}"));
        }
        let db = self.db.lock().unwrap();
        match value {
            Some(n) => db.execute(
                "INSERT INTO server_settings (key, value, set_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = ?2, set_at = ?3",
                params![key, n.to_string(), now()],
            ),
            None => db.execute("DELETE FROM server_settings WHERE key = ?1", params![key]),
        }
        .map_err(err)?;
        Ok(())
    }

    /// The calls this person made today (UTC), with every login.
    pub fn clarifier_calls_today(&self, user_id: &str) -> Result<u64, String> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT COALESCE(SUM(calls), 0) FROM clarifier_usage WHERE user_id = ?1 AND day = ?2",
                params![user_id, day_of(now())],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n.max(0) as u64)
            .map_err(err)
    }

    /// Count one call that was sent to TypeSafe.
    pub fn count_clarifier_call(
        &self,
        user_id: &str,
        login: &str,
        counted: &Counted,
    ) -> Result<(), String> {
        let tokens = i64::try_from(counted.input_tokens).unwrap_or(i64::MAX);
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO clarifier_usage (user_id, day, login, calls, answered, input_tokens)
                 VALUES (?1, ?2, ?3, 1, ?4, ?5)
                 ON CONFLICT(user_id, day, login) DO UPDATE SET
                    calls = calls + 1,
                    answered = answered + ?4,
                    input_tokens = input_tokens + ?5",
                params![
                    user_id,
                    day_of(now()),
                    login,
                    counted.answered as i64,
                    tokens
                ],
            )
            .map_err(err)?;
        Ok(())
    }

    /// The counts of the last `days` days (today included; all that is kept when
    /// `None`), per person and login, most calls first.
    pub fn clarifier_usage(&self, days: Option<i64>) -> Result<Vec<UsageLine>, String> {
        let days = days.unwrap_or(KEEP_DAYS).clamp(1, KEEP_DAYS);
        let since = day_of(now()) - days + 1;
        let db = self.db.lock().unwrap();
        let mut q = db
            .prepare(
                "SELECT COALESCE(u.email, c.user_id), c.login, COUNT(DISTINCT c.day),
                        SUM(c.calls), SUM(c.answered), SUM(c.input_tokens)
                 FROM clarifier_usage c LEFT JOIN users u ON u.id = c.user_id
                 WHERE c.day >= ?1
                 GROUP BY c.user_id, c.login
                 ORDER BY 4 DESC, 1, 2",
            )
            .map_err(err)?;
        let rows = q
            .query_map(params![since], |r| {
                Ok(UsageLine {
                    email: r.get(0)?,
                    login: r.get(1)?,
                    days: r.get(2)?,
                    calls: r.get(3)?,
                    answered: r.get(4)?,
                    input_tokens: r.get(5)?,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Allow;

    #[test]
    fn calls_add_up_per_person_day_and_login() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        let ann = auth
            .register("ann@x.co", "longenoughpw", "ann")
            .unwrap()
            .1
            .id;
        let answered = Counted {
            answered: true,
            input_tokens: 400,
        };
        auth.count_clarifier_call(&ann, "jev", &answered).unwrap();
        auth.count_clarifier_call(&ann, "jev", &answered).unwrap();
        auth.count_clarifier_call(&ann, "jev", &Counted::default())
            .unwrap();
        auth.count_clarifier_call(&ann, "other", &answered).unwrap();
        // An old row, from before the counts kept.
        auth.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO clarifier_usage VALUES (?1, ?2, 'jev', 5, 5, 5)",
                params![ann, day_of(now()) - KEEP_DAYS - 1],
            )
            .unwrap();
        assert_eq!(auth.clarifier_calls_today(&ann).unwrap(), 4);
        let lines = auth.clarifier_usage(None).unwrap();
        assert_eq!(
            lines[0],
            UsageLine {
                email: "ann@x.co".into(),
                login: "jev".into(),
                days: 1,
                calls: 3,
                answered: 2,
                input_tokens: 800,
            }
        );
        assert_eq!(lines.len(), 2);
        assert_eq!(prune(&auth.db.lock().unwrap()).unwrap(), 1);
    }

    #[test]
    fn the_limits_are_settings_with_usual_values() {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        let usual = Limits {
            per_minute: PER_MINUTE,
            per_day: PER_DAY,
        };
        assert_eq!(auth.clarifier_limits(), usual);
        auth.set_clarifier_limit(PER_MINUTE_KEY, Some(0)).unwrap();
        auth.set_clarifier_limit(PER_DAY_KEY, Some(7)).unwrap();
        assert_eq!(
            auth.clarifier_limits(),
            Limits {
                per_minute: 0,
                per_day: 7
            }
        );
        assert!(auth.clarifier_limit_set_at(PER_MINUTE_KEY).is_some());
        auth.set_clarifier_limit(PER_MINUTE_KEY, None).unwrap();
        assert_eq!(auth.clarifier_limits().per_minute, PER_MINUTE);
        assert!(auth.clarifier_limit_set_at(PER_MINUTE_KEY).is_none());
        assert!(auth
            .set_clarifier_limit("clarifier.other", Some(1))
            .is_err());
    }

    #[test]
    fn a_day_ends_at_midnight_utc() {
        assert_eq!(day_of(86_399), 0);
        assert_eq!(day_of(86_400), 1);
        assert_eq!(until_midnight(86_400 - 10), 10);
        assert_eq!(until_midnight(86_400), 86_400);
    }
}
