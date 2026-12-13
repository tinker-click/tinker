//! What accounts spend on the model (every call through `llm_proxy`): the prices the
//! administrator sets, each person's prepaid credit and a row for every model
//! call. Amounts are whole millionths of a dollar, so a sum never drifts. Providers
//! people set up themselves never reach the server and are not counted.

use super::{err, now, Auth};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;

/// `login` is a model login's name, for a price of that login alone; empty, the
/// price of the model on every login without its own.
pub(super) const PRICES_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS model_prices (
    model       TEXT NOT NULL,
    login       TEXT NOT NULL DEFAULT '',
    since       INTEGER NOT NULL,
    input       INTEGER NOT NULL,
    output      INTEGER NOT NULL,
    cache_read  INTEGER NOT NULL,
    cache_write INTEGER NOT NULL,
    PRIMARY KEY (model, login, since)
);
";

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS model_credit (
    user_id TEXT PRIMARY KEY,
    balance INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS model_credit_log (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id    TEXT NOT NULL,
    amount     INTEGER NOT NULL,
    balance    INTEGER NOT NULL,
    note       TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS model_usage (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id       TEXT NOT NULL,
    login         TEXT NOT NULL,
    provider      TEXT NOT NULL,
    model         TEXT NOT NULL,
    input_tokens  INTEGER NOT NULL,
    output_tokens INTEGER NOT NULL,
    cache_read    INTEGER NOT NULL,
    cache_write   INTEGER NOT NULL,
    cost          INTEGER NOT NULL,
    complete      INTEGER NOT NULL,
    request_id    TEXT NOT NULL DEFAULT '',
    started_at    INTEGER NOT NULL,
    ended_at      INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS model_usage_user ON model_usage (user_id, started_at);
CREATE TABLE IF NOT EXISTS model_holds (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id    TEXT NOT NULL,
    amount     INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS model_holds_user ON model_holds (user_id);
CREATE TABLE IF NOT EXISTS model_recent (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id     TEXT NOT NULL,
    model       TEXT NOT NULL,
    prompt      TEXT NOT NULL,
    started_at  INTEGER NOT NULL,
    streamed_ms INTEGER NOT NULL,
    complete    INTEGER NOT NULL,
    charged     INTEGER NOT NULL
);
";

/// How many of the latest calls through the server `model_recent` keeps, with the
/// start of their prompt; older ones are deleted as new ones come.
pub const RECENT_CALLS: i64 = 30;

/// The most output tokens a call's hold counts, when it asks for more or sets no limit:
/// more than any model writes in one answer.
const HELD_OUTPUT_TOKENS: u64 = 1_000_000;

/// How long a call's hold lasts if the call never ends: its process stopped, or it
/// was dropped without `finish_model_call` or `cancel_model_call`. Longer than any
/// call streams for.
const HOLD_SECS: i64 = 3600;

/// Token counts for one call. `input` excludes cached tokens, as in `tinker_core::llm`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

/// What a model costs people: millionths of a dollar per million tokens, so
/// one dollar per million tokens is 1,000,000.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Price {
    pub model: String,
    /// The model login it is for; empty for every login of the model without its own.
    pub login: String,
    pub since: i64,
    pub input: i64,
    pub output: i64,
    pub cache_read: i64,
    pub cache_write: i64,
}

impl Price {
    /// The cost of these tokens, rounded up to a whole millionth of a dollar.
    pub fn cost(&self, t: Tokens) -> i64 {
        let total = t.input as i128 * self.input as i128
            + t.output as i128 * self.output as i128
            + t.cache_read as i128 * self.cache_read as i128
            + t.cache_write as i128 * self.cache_write as i128;
        ((total + 999_999) / 1_000_000) as i64
    }
}

/// A model call under way: its credit is held until `finish_model_call`.
pub struct MeteredCall {
    user_id: String,
    login: String,
    provider: String,
    model: String,
    price: Price,
    /// The row of its hold in `model_holds`; `None` when it holds nothing.
    hold: Option<i64>,
    started_at: i64,
}

/// Why a charged call may not start.
#[derive(Debug, PartialEq, Eq)]
pub enum CallRefused {
    NoCredit,
    /// The server charges for models, and has no price for this one.
    NoPrice,
    Failed(String),
}

/// One person's use of one model over a period.
#[derive(Clone, Debug, Serialize)]
pub struct UsageLine {
    pub email: String,
    pub model: String,
    pub calls: i64,
    pub estimated_calls: i64,
    pub input: i64,
    pub output: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub cost: i64,
}

/// One of the latest calls through the server (`RECENT_CALLS`), charged or not.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RecentCall {
    /// The person's email; their id once the account is deleted.
    pub email: String,
    pub model: String,
    /// The start of the person's last message.
    pub prompt: String,
    /// Unix seconds.
    pub started_at: i64,
    /// From the provider's first answer to the end of the stream.
    pub streamed_ms: i64,
    /// The provider finished; false when it was cut off (stop pressed, say).
    pub complete: bool,
    pub charged: bool,
}

/// `12`, `0.30` or `-5.5` dollars as millionths of a dollar. Never through a float.
pub fn parse_usd(text: &str) -> Option<i64> {
    let text = text.trim().trim_start_matches('$');
    let (negative, text) = match text.strip_prefix('-') {
        Some(t) => (true, t),
        None => (false, text),
    };
    let (whole, part) = text.split_once('.').unwrap_or((text, ""));
    if (whole.is_empty() && part.is_empty())
        || part.len() > 6
        || !whole
            .chars()
            .chain(part.chars())
            .all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let whole: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let part: i64 = format!("{part:0<6}").parse().ok()?;
    let amount = whole.checked_mul(1_000_000)?.checked_add(part)?;
    Some(if negative { -amount } else { amount })
}

/// Millionths of a dollar as `$1.25` (or `-$0.000001`).
pub fn format_usd(amount: i64) -> String {
    let sign = if amount < 0 { "-" } else { "" };
    let n = amount.unsigned_abs();
    let part = format!("{:06}", n % 1_000_000);
    let part = part.trim_end_matches('0');
    format!("{sign}${}.{part:0<2}", n / 1_000_000)
}

/// Add `amount` to the credit of the account `user_id` on a connection the caller holds
/// (in its transaction), with its line in the credit log. Returns the new balance.
pub(super) fn credit_in(
    db: &rusqlite::Connection,
    user_id: &str,
    amount: i64,
    note: &str,
) -> Result<i64, String> {
    let balance: i64 = db
        .query_row(
            "INSERT INTO model_credit (user_id, balance) VALUES (?1, ?2)
             ON CONFLICT(user_id) DO UPDATE SET balance = balance + ?2
             RETURNING balance",
            params![user_id, amount],
            |r| r.get(0),
        )
        .map_err(err)?;
    db.execute(
        "INSERT INTO model_credit_log (user_id, amount, balance, note, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![user_id, amount, balance, note, now()],
    )
    .map_err(err)?;
    Ok(balance)
}

/// Set the plan credit of `user_id` to `amount` (a subscription's monthly credit, or 0
/// when it ends), on a connection the caller holds, with its line in the credit log
/// (`bucket = 'plan'`, the change as the amount). Bought credit is left as it is.
pub(super) fn set_plan_credit(
    db: &rusqlite::Connection,
    user_id: &str,
    amount: i64,
    note: &str,
) -> Result<(), String> {
    let before: i64 = db
        .query_row(
            "SELECT COALESCE((SELECT plan_balance FROM model_credit WHERE user_id = ?1), 0)",
            params![user_id],
            |r| r.get(0),
        )
        .map_err(err)?;
    db.execute(
        "INSERT INTO model_credit (user_id, balance, plan_balance) VALUES (?1, 0, ?2)
         ON CONFLICT(user_id) DO UPDATE SET plan_balance = ?2",
        params![user_id, amount],
    )
    .map_err(err)?;
    if amount != before {
        db.execute(
            "INSERT INTO model_credit_log (user_id, amount, balance, note, created_at, bucket)
             VALUES (?1, ?2, ?3, ?4, ?5, 'plan')",
            params![user_id, amount - before, amount, note, now()],
        )
        .map_err(err)?;
    }
    Ok(())
}

impl Auth {
    /// The price of a model from now on, on one login (`price.login`) or on all of
    /// them that have none of their own. Calls already made keep what they cost.
    pub fn set_model_price(&self, price: &Price) -> Result<(), String> {
        let model = price.model.trim();
        let login = price.login.trim();
        if model.is_empty() {
            return Err("a price needs a model".into());
        }
        if [
            price.input,
            price.output,
            price.cache_read,
            price.cache_write,
        ]
        .iter()
        .any(|p| *p < 0)
        {
            return Err("a price cannot be below zero".into());
        }
        let db = self.db.lock().unwrap();
        if !login.is_empty() {
            let known: bool = db
                .query_row(
                    "SELECT COUNT(*) > 0 FROM model_logins WHERE name = ?1",
                    params![login],
                    |r| r.get(0),
                )
                .map_err(err)?;
            if !known {
                return Err(format!("no model login named {login}"));
            }
        }
        db.execute(
                "INSERT OR REPLACE INTO model_prices (model, login, since, input, output, cache_read, cache_write)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    model,
                    login,
                    now(),
                    price.input,
                    price.output,
                    price.cache_read,
                    price.cache_write
                ],
            )
            .map_err(err)?;
        Ok(())
    }

    /// Forget a price: the model's own (`login` empty), so its logins without one
    /// are free, or one login's, so it pays the model's again. Returns whether
    /// there was one.
    pub fn clear_model_price(&self, model: &str, login: &str) -> Result<bool, String> {
        let gone = self
            .db
            .lock()
            .unwrap()
            .execute(
                "DELETE FROM model_prices WHERE model = ?1 AND login = ?2",
                params![model.trim(), login.trim()],
            )
            .map_err(err)?;
        Ok(gone > 0)
    }

    /// The price each model has now, and each login with its own, by model then
    /// login (the model's own first).
    pub fn model_prices(&self) -> Result<Vec<Price>, String> {
        let db = self.db.lock().unwrap();
        let mut q = db
            .prepare(
                "SELECT model, login, MAX(since), input, output, cache_read, cache_write
                 FROM model_prices GROUP BY model, login ORDER BY model, login",
            )
            .map_err(err)?;
        let rows = q.query_map([], price_row).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    /// Add to someone's credit (or take from it, below zero). Returns the new balance.
    pub fn add_model_credit(&self, email: &str, amount: i64, note: &str) -> Result<i64, String> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let user: Option<String> = tx
            .query_row(
                "SELECT id FROM users WHERE lower(email) = lower(?1)",
                params![email.trim()],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        let Some(user) = user else {
            return Err(format!("no account for {}", email.trim()));
        };
        let balance = credit_in(&tx, &user, amount, note)?;
        tx.commit().map_err(err)?;
        Ok(balance)
    }

    /// Add `amount` (above zero) to the credit of every account, on top of what each
    /// has, in one go: all of them or, on a failure, none. Each gets its line in the
    /// credit log. Returns how many accounts got it.
    pub fn add_model_credit_to_all(&self, amount: i64, note: &str) -> Result<usize, String> {
        if amount <= 0 {
            return Err("only an amount above zero is added to everyone".into());
        }
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        // `WHERE true`: SQLite's way to tell an upsert from a join after a SELECT.
        let accounts = tx
            .execute(
                "INSERT INTO model_credit (user_id, balance) SELECT id, ?1 FROM users WHERE true
                 ON CONFLICT(user_id) DO UPDATE SET balance = balance + ?1",
                params![amount],
            )
            .map_err(err)?;
        tx.execute(
            "INSERT INTO model_credit_log (user_id, amount, balance, note, created_at)
             SELECT u.id, ?1, c.balance, ?2, ?3 FROM users u
             JOIN model_credit c ON c.user_id = u.id",
            params![amount, note, now()],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(accounts)
    }

    /// Someone's credit in its two parts: (plan credit, bought credit). Plan credit comes
    /// with a subscription and is set anew each period; bought credit (packs, invites,
    /// an administrator's) is kept until spent.
    pub fn credit_of(&self, user_id: &str) -> Result<(i64, i64), String> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT plan_balance, balance FROM model_credit WHERE user_id = ?1",
                params![user_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)
            .map(|c| c.unwrap_or((0, 0)))
    }

    /// Everyone's credit, plan and bought together, by email; `email` narrows it to one person.
    pub fn model_balances(&self, email: Option<&str>) -> Result<Vec<(String, i64)>, String> {
        let db = self.db.lock().unwrap();
        let mut q = db
            .prepare(
                "SELECT u.email, COALESCE(c.balance + c.plan_balance, 0) FROM users u
                 LEFT JOIN model_credit c ON c.user_id = u.id
                 WHERE ?1 IS NULL OR lower(u.email) = lower(?1)
                 ORDER BY u.email",
            )
            .map_err(err)?;
        let rows = q
            .query_map(params![email.map(str::trim)], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    /// What people used in a period, per person and model. Someone whose account
    /// was deleted shows by id: the rows of what they were charged are kept.
    pub fn model_usage(
        &self,
        email: Option<&str>,
        since: Option<i64>,
        until: Option<i64>,
    ) -> Result<Vec<UsageLine>, String> {
        let db = self.db.lock().unwrap();
        let mut q = db
            .prepare(
                "SELECT COALESCE(u.email, m.user_id), m.model, COUNT(*), SUM(m.complete = 0),
                        SUM(m.input_tokens), SUM(m.output_tokens), SUM(m.cache_read),
                        SUM(m.cache_write), SUM(m.cost)
                 FROM model_usage m LEFT JOIN users u ON u.id = m.user_id
                 WHERE (?1 IS NULL OR lower(u.email) = lower(?1))
                   AND (?2 IS NULL OR m.started_at >= ?2)
                   AND (?3 IS NULL OR m.started_at <= ?3)
                 GROUP BY m.user_id, m.model
                 ORDER BY 1, 2",
            )
            .map_err(err)?;
        let rows = q
            .query_map(params![email.map(str::trim), since, until], |r| {
                Ok(UsageLine {
                    email: r.get(0)?,
                    model: r.get(1)?,
                    calls: r.get(2)?,
                    estimated_calls: r.get(3)?,
                    input: r.get(4)?,
                    output: r.get(5)?,
                    cache_read: r.get(6)?,
                    cache_write: r.get(7)?,
                    cost: r.get(8)?,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    /// Check a call may start and hold the most it can cost (its input, and all the
    /// output it may ask for), so calls made side by side cannot together spend more than
    /// the credit. A call the credit does not cover in full still runs, holding all that
    /// is left, but only alone: what one call may overspend, several at once must not.
    ///
    /// On a server that has no prices at all, models are free: no credit is needed, and
    /// calls are counted at $0. Once any model has a price, one without is refused:
    /// otherwise whoever may choose their model would choose one nobody priced. (A model
    /// meant to be free gets a price of 0.) The login's own price, when it has one, comes
    /// before the model's.
    pub fn begin_model_call(
        &self,
        user_id: &str,
        login: &str,
        provider: &str,
        model: &str,
        input_tokens: u64,
        max_output: u64,
    ) -> Result<MeteredCall, CallRefused> {
        let mut db = self.db.lock().unwrap();
        let failed = |e: rusqlite::Error| CallRefused::Failed(e.to_string());
        // Holds are rows of `model_holds`, so calls through several server processes on
        // one database count each other's. Immediate: the credit is read and the hold
        // written under one write lock.
        let db = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(failed)?;
        let price = db
            .query_row(
                "SELECT model, login, since, input, output, cache_read, cache_write FROM model_prices
                 WHERE model = ?1 AND login IN (?2, '')
                 ORDER BY login = '', since DESC LIMIT 1",
                params![model, login],
                price_row,
            )
            .optional()
            .map_err(failed)?;
        let Some(price) = price else {
            let charges: bool = db
                .query_row("SELECT COUNT(*) > 0 FROM model_prices", [], |r| r.get(0))
                .map_err(failed)?;
            if charges {
                return Err(CallRefused::NoPrice);
            }
            return Ok(MeteredCall {
                user_id: user_id.to_string(),
                login: login.to_string(),
                provider: provider.to_string(),
                model: model.to_string(),
                price: Price {
                    model: model.to_string(),
                    ..Price::default()
                },
                hold: None,
                started_at: now(),
            });
        };
        // Plan credit and bought credit both pay (`billing`).
        let balance: i64 = db
            .query_row(
                "SELECT COALESCE((SELECT balance + MAX(plan_balance, 0) FROM model_credit WHERE user_id = ?1), 0)",
                params![user_id],
                |r| r.get(0),
            )
            .map_err(failed)?;
        let t = now();
        db.execute("DELETE FROM model_holds WHERE expires_at <= ?1", params![t])
            .map_err(failed)?;
        let held: i64 = db
            .query_row(
                "SELECT COALESCE(SUM(amount), 0) FROM model_holds WHERE user_id = ?1",
                params![user_id],
                |r| r.get(0),
            )
            .map_err(failed)?;
        let most = price.cost(Tokens {
            input: input_tokens,
            output: max_output.min(HELD_OUTPUT_TOKENS),
            ..Tokens::default()
        });
        let left = balance - held;
        // No credit left is the answer however small the call.
        let amount = if left <= 0 {
            return Err(CallRefused::NoCredit);
        } else if left >= most {
            most
        } else if held == 0 {
            left
        } else {
            return Err(CallRefused::NoCredit);
        };
        let hold = if amount > 0 {
            db.execute(
                "INSERT INTO model_holds (user_id, amount, expires_at) VALUES (?1, ?2, ?3)",
                params![user_id, amount, t + HOLD_SECS],
            )
            .map_err(failed)?;
            Some(db.last_insert_rowid())
        } else {
            None
        };
        db.commit().map_err(failed)?;
        Ok(MeteredCall {
            user_id: user_id.to_string(),
            login: login.to_string(),
            provider: provider.to_string(),
            model: model.to_string(),
            price,
            hold,
            started_at: t,
        })
    }

    /// Let go of a call's hold without charging: the provider refused or never answered.
    pub fn cancel_model_call(&self, call: MeteredCall) {
        if let Some(id) = call.hold {
            let _ = self
                .db
                .lock()
                .unwrap()
                .execute("DELETE FROM model_holds WHERE id = ?1", params![id]);
        }
    }

    /// Charge a call that ran and keep its row. `complete` is false when the counts
    /// are partly an estimate (the stream ended before the provider's final count).
    /// Returns the cost.
    pub fn finish_model_call(
        &self,
        call: MeteredCall,
        tokens: Tokens,
        complete: bool,
        request_id: &str,
    ) -> Result<i64, String> {
        let cost = call.price.cost(tokens);
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        // The hold goes with the charge, in one transaction.
        if let Some(id) = call.hold {
            tx.execute("DELETE FROM model_holds WHERE id = ?1", params![id])
                .map_err(err)?;
        }
        tx.execute(
            "INSERT INTO model_usage (user_id, login, provider, model, input_tokens, output_tokens,
                 cache_read, cache_write, cost, complete, request_id, started_at, ended_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                call.user_id,
                call.login,
                call.provider,
                call.model,
                tokens.input as i64,
                tokens.output as i64,
                tokens.cache_read as i64,
                tokens.cache_write as i64,
                cost,
                complete,
                request_id,
                call.started_at,
                now()
            ],
        )
        .map_err(err)?;
        // Plan credit first, which expires at the end of the period; the rest from bought
        // credit. (Every expression of the update reads the row as it was.)
        tx.execute(
            "INSERT INTO model_credit (user_id, balance) VALUES (?1, -?2)
             ON CONFLICT(user_id) DO UPDATE SET
                 plan_balance = plan_balance - MIN(?2, MAX(plan_balance, 0)),
                 balance = balance - (?2 - MIN(?2, MAX(plan_balance, 0)))",
            params![call.user_id, cost],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(cost)
    }

    /// Keep a call that went through the server among the latest `RECENT_CALLS`.
    /// `call.email` is the person's id here.
    pub fn record_recent_call(&self, call: &RecentCall) -> Result<(), String> {
        let db = self.db.lock().unwrap();
        db.execute(
            "INSERT INTO model_recent
                (user_id, model, prompt, started_at, streamed_ms, complete, charged)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                call.email,
                call.model,
                call.prompt,
                call.started_at,
                call.streamed_ms,
                call.complete,
                call.charged
            ],
        )
        .map_err(err)?;
        db.execute(
            "DELETE FROM model_recent WHERE id NOT IN
                (SELECT id FROM model_recent ORDER BY id DESC LIMIT ?1)",
            params![RECENT_CALLS],
        )
        .map_err(err)?;
        Ok(())
    }

    /// The latest calls through the server, newest first.
    pub fn recent_calls(&self) -> Result<Vec<RecentCall>, String> {
        let db = self.db.lock().unwrap();
        let mut q = db
            .prepare(
                "SELECT COALESCE(u.email, r.user_id), r.model, r.prompt, r.started_at,
                        r.streamed_ms, r.complete, r.charged
                 FROM model_recent r LEFT JOIN users u ON u.id = r.user_id
                 ORDER BY r.id DESC LIMIT ?1",
            )
            .map_err(err)?;
        let rows = q
            .query_map(params![RECENT_CALLS], |r| {
                Ok(RecentCall {
                    email: r.get(0)?,
                    model: r.get(1)?,
                    prompt: r.get(2)?,
                    started_at: r.get(3)?,
                    streamed_ms: r.get(4)?,
                    complete: r.get(5)?,
                    charged: r.get(6)?,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    /// The address people reach the server at, when it was set.
    pub fn public_address(&self) -> Option<&str> {
        Some(self.public_url.as_str()).filter(|u| !u.is_empty())
    }
}

fn price_row(r: &rusqlite::Row) -> rusqlite::Result<Price> {
    Ok(Price {
        model: r.get(0)?,
        login: r.get(1)?,
        since: r.get(2)?,
        input: r.get(3)?,
        output: r.get(4)?,
        cache_read: r.get(5)?,
        cache_write: r.get(6)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Allow, Auth, Profile};

    fn account(auth: &Auth, name: &str) -> String {
        auth.session_for(&Profile {
            provider: "google".into(),
            subject: format!("sub-{name}"),
            email: Some(format!("{name}@x.com")),
            email_verified: true,
            name: name.into(),
            login: None,
        })
        .unwrap()
        .1
        .id
    }

    fn priced(auth: &Auth) {
        auth.set_model_price(&Price {
            model: "m".into(),
            input: 1_000_000,
            output: 10_000_000,
            cache_read: 100_000,
            cache_write: 2_000_000,
            ..Price::default()
        })
        .unwrap();
    }

    #[test]
    fn dollars_are_read_and_written_exactly() {
        assert_eq!(parse_usd("12"), Some(12_000_000));
        assert_eq!(parse_usd("$0.30"), Some(300_000));
        assert_eq!(parse_usd("-5.5"), Some(-5_500_000));
        assert_eq!(parse_usd(".000001"), Some(1));
        for bad in ["", ".", "abc", "1.0000001", "1.2.3"] {
            assert_eq!(parse_usd(bad), None, "{bad}");
        }
        assert_eq!(format_usd(1_250_000), "$1.25");
        assert_eq!(format_usd(5_000_000), "$5.00");
        assert_eq!(format_usd(-1), "-$0.000001");
    }

    #[test]
    fn each_kind_of_token_has_its_price_and_the_cost_rounds_up() {
        let p = Price {
            input: 1_000_000,
            output: 10_000_000,
            cache_read: 100_000,
            cache_write: 2_000_000,
            ..Price::default()
        };
        let t = Tokens {
            input: 1_000,
            output: 100,
            cache_read: 10_000,
            cache_write: 500,
        };
        assert_eq!(p.cost(t), 1_000 + 1_000 + 1_000 + 1_000);
        let tiny = Tokens {
            cache_read: 1,
            ..Tokens::default()
        };
        assert_eq!(p.cost(tiny), 1);
    }

    #[test]
    fn a_model_without_a_price_is_free_and_a_priced_one_needs_credit() {
        let auth = Auth::in_memory(vec![], "", Allow::parse("*"));
        let ann = account(&auth, "ann");
        let call =
            |model: &str| auth.begin_model_call(&ann, "official", "anthropic", model, 10, 10);
        // No price: free, with no credit at all, and it costs nothing.
        let free = call("m").unwrap();
        let tokens = Tokens {
            input: 1_000,
            output: 1_000,
            ..Tokens::default()
        };
        assert_eq!(auth.finish_model_call(free, tokens, true, "").unwrap(), 0);
        assert_eq!(auth.model_balances(Some("ann@x.com")).unwrap()[0].1, 0);
        // Once priced, it needs credit.
        priced(&auth);
        assert_eq!(call("m").err(), Some(CallRefused::NoCredit));
        auth.add_model_credit("ANN@x.com", 1_000, "test").unwrap();
        assert!(call("m").is_ok());
    }

    #[test]
    fn calls_side_by_side_cannot_spend_the_same_credit() {
        let auth = Auth::in_memory(vec![], "", Allow::parse("*"));
        let ann = account(&auth, "ann");
        priced(&auth);
        // One call holds 1,000 input tokens, 1,000: enough for one and no more.
        auth.add_model_credit("ann@x.com", 1_500, "").unwrap();
        let begin = || auth.begin_model_call(&ann, "official", "anthropic", "m", 1_000, 0);
        let first = begin().unwrap();
        assert_eq!(begin().err(), Some(CallRefused::NoCredit));
        auth.cancel_model_call(first);
        assert!(begin().is_ok(), "a cancelled call lets go of its hold");
    }

    #[test]
    fn a_call_the_credit_does_not_cover_runs_only_alone() {
        let auth = Auth::in_memory(vec![], "", Allow::parse("*"));
        let ann = account(&auth, "ann");
        priced(&auth);
        // $1 of credit; a call that may write 64,000 tokens can cost $0.64.
        auth.add_model_credit("ann@x.com", 1_000_000, "").unwrap();
        let begin = |output: u64| auth.begin_model_call(&ann, "official", "anthropic", "m", 0, output);
        let first = begin(64_000).unwrap();
        // What is left covers a small call beside it, and not another large one.
        let small = begin(1_000).unwrap();
        assert_eq!(begin(64_000).err(), Some(CallRefused::NoCredit));
        auth.cancel_model_call(first);
        auth.cancel_model_call(small);
        // A call with no limit of its own cannot be covered: it runs, and nothing beside it.
        let open = begin(u64::MAX).unwrap();
        assert_eq!(begin(1).err(), Some(CallRefused::NoCredit));
        auth.cancel_model_call(open);
        assert!(begin(1).is_ok());
    }

    #[test]
    fn once_the_server_charges_a_model_without_a_price_is_refused() {
        let auth = Auth::in_memory(vec![], "", Allow::parse("*"));
        let ann = account(&auth, "ann");
        auth.add_model_credit("ann@x.com", 1_000_000, "").unwrap();
        let begin = |model: &str| auth.begin_model_call(&ann, "official", "anthropic", model, 10, 10);
        assert!(begin("dear").is_ok(), "a server without prices charges nothing");
        priced(&auth);
        assert_eq!(begin("dear").err(), Some(CallRefused::NoPrice));
        // A model meant to be free has a price of 0.
        auth.set_model_price(&Price {
            model: "local".into(),
            ..Price::default()
        })
        .unwrap();
        let free = begin("local").unwrap();
        assert_eq!(auth.finish_model_call(free, Tokens { output: 1_000, ..Tokens::default() }, true, "").unwrap(), 0);
    }

    #[test]
    fn finishing_a_call_charges_it_and_keeps_its_row() {
        let auth = Auth::in_memory(vec![], "", Allow::parse("*"));
        let ann = account(&auth, "ann");
        priced(&auth);
        auth.add_model_credit("ann@x.com", 10_000, "").unwrap();
        let call = auth
            .begin_model_call(&ann, "official", "anthropic", "m", 10, 10)
            .unwrap();
        let tokens = Tokens {
            input: 1_000,
            output: 100,
            ..Tokens::default()
        };
        assert_eq!(
            auth.finish_model_call(call, tokens, false, "req-1"),
            Ok(2_000)
        );
        assert_eq!(
            auth.model_balances(Some("ann@x.com")).unwrap(),
            vec![("ann@x.com".to_string(), 8_000)]
        );
        let lines = auth.model_usage(Some("ann@x.com"), None, None).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(
            (lines[0].calls, lines[0].estimated_calls, lines[0].cost),
            (1, 1, 2_000)
        );
        // The next call starts from what is left, with no hold remaining.
        assert!(auth
            .begin_model_call(&ann, "official", "anthropic", "m", 8_000, 0)
            .is_ok());
    }

    #[test]
    fn a_new_price_applies_from_now_on() {
        let auth = Auth::in_memory(vec![], "", Allow::parse("*"));
        priced(&auth);
        assert_eq!(auth.model_prices().unwrap()[0].output, 10_000_000);
        assert!(auth
            .set_model_price(&Price {
                model: "m".into(),
                input: -1,
                ..Price::default()
            })
            .is_err());
    }

    fn model_login(auth: &Auth, name: &str) {
        auth.save_model_login(&crate::auth::ModelLogin {
            name: name.into(),
            provider: "anthropic".into(),
            api_key: "k".into(),
            base_url: String::new(),
            model: "m".into(),
            context_window: 0,
            is_default: false,
        })
        .unwrap();
    }

    #[test]
    fn a_login_can_have_its_own_price_for_the_same_model() {
        let auth = Auth::in_memory(vec![], "", Allow::parse("*"));
        let ann = account(&auth, "ann");
        auth.add_model_credit("ann@x.com", 1_000_000_000, "")
            .unwrap();
        model_login(&auth, "cheap");
        model_login(&auth, "dear");
        priced(&auth);
        let own = |login: &str, output: i64| Price {
            model: "m".into(),
            login: login.into(),
            output,
            ..Price::default()
        };
        auth.set_model_price(&own("dear", 50_000_000)).unwrap();
        assert!(
            auth.set_model_price(&own("nobody", 1)).is_err(),
            "only a login there is"
        );
        let cost = |login: &str| {
            let call = auth
                .begin_model_call(&ann, login, "anthropic", "m", 0, 0)
                .unwrap();
            let tokens = Tokens {
                output: 1_000_000,
                ..Tokens::default()
            };
            auth.finish_model_call(call, tokens, true, "").unwrap()
        };
        assert_eq!(cost("cheap"), 10_000_000, "the model's price");
        assert_eq!(cost("dear"), 50_000_000, "its own");
        let listed: Vec<(String, String)> = auth
            .model_prices()
            .unwrap()
            .into_iter()
            .map(|p| (p.model, p.login))
            .collect();
        assert_eq!(
            listed,
            [("m".into(), "".into()), ("m".into(), "dear".into())]
        );

        // Its price goes with it when it is renamed, and with it when it goes.
        auth.update_model_login(
            "dear",
            &crate::auth::ModelLoginChange {
                name: Some("dearer".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(cost("dearer"), 50_000_000);
        assert!(auth.clear_model_price("m", "dearer").unwrap());
        assert_eq!(cost("dearer"), 10_000_000, "the model's again");
        auth.set_model_price(&own("dearer", 1)).unwrap();
        auth.remove_model_login("dearer").unwrap();
        assert_eq!(auth.model_prices().unwrap().len(), 1);
    }

    #[test]
    fn prices_from_before_logins_had_their_own_become_the_models() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE model_prices (model TEXT NOT NULL, since INTEGER NOT NULL,
                 input INTEGER NOT NULL, output INTEGER NOT NULL, cache_read INTEGER NOT NULL,
                 cache_write INTEGER NOT NULL, PRIMARY KEY (model, since));
             INSERT INTO model_prices VALUES ('m', 1, 2, 3, 4, 5);",
        )
        .unwrap();
        let auth = Auth::with_connection(
            conn,
            vec![],
            "",
            Allow::parse("*"),
            crate::auth::Sealer::random(),
        )
        .unwrap();
        let prices = auth.model_prices().unwrap();
        assert_eq!(prices.len(), 1);
        assert_eq!((prices[0].login.as_str(), prices[0].output), ("", 3));
    }

    #[test]
    fn only_the_latest_calls_are_kept_newest_first() {
        let auth = Auth::in_memory(vec![], "", Allow::parse("*"));
        let ann = account(&auth, "ann");
        for n in 0..RECENT_CALLS + 5 {
            auth.record_recent_call(&RecentCall {
                email: ann.clone(),
                model: "m".into(),
                prompt: format!("prompt {n}"),
                started_at: n,
                streamed_ms: 1_500,
                complete: true,
                charged: true,
            })
            .unwrap();
        }
        let calls = auth.recent_calls().unwrap();
        assert_eq!(calls.len() as i64, RECENT_CALLS);
        assert_eq!(calls[0].prompt, format!("prompt {}", RECENT_CALLS + 4));
        assert_eq!(calls[0].email, "ann@x.com", "shown by email");
        let kept: i64 = auth
            .db
            .lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM model_recent", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            kept, RECENT_CALLS,
            "older prompts are deleted, not just hidden"
        );
    }

    #[test]
    fn credit_is_added_to_everyone_on_top_of_what_each_has() {
        let auth = Auth::in_memory(vec![], "", Allow::parse("*"));
        account(&auth, "ann");
        account(&auth, "bob");
        auth.add_model_credit("ann@x.com", 2_000_000, "").unwrap();
        assert!(auth.add_model_credit_to_all(0, "").is_err());
        assert!(auth.add_model_credit_to_all(-1, "").is_err());
        assert_eq!(
            auth.add_model_credit_to_all(5_000_000, "welcome").unwrap(),
            2
        );
        let balances = auth.model_balances(None).unwrap();
        assert_eq!(
            balances,
            [
                ("ann@x.com".to_string(), 7_000_000),
                ("bob@x.com".to_string(), 5_000_000)
            ]
        );
        let logged: i64 = auth
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM model_credit_log WHERE note = 'welcome' AND amount = 5000000",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(logged, 2, "a line in the credit log for each");
    }
}
