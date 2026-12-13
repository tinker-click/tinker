//! Payments (`docs/PAYMENTS-DESIGN.md`): the server's Paddle settings, the plans and
//! credit packs on sale, and every webhook Paddle sends, kept once by its event id.
//!
//! People pay on a web page the app opens in the system browser; Paddle then tells
//! the server by webhook (`POST /v1/paddle/webhook`), which changes their credit and
//! plan. The webhook is checked against the destination's secret before anything is
//! kept (`crate::paddle::verify_signature`).

use super::{err, now, Auth};
use crate::paddle::{self, Environment, Event, SignatureError};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

pub(super) const SCHEMA: &str = "
-- The subscriptions on sale: each gives a model login (NULL: the server's default) and
-- a monthly credit. `payg` (pay as you go), the plan of everyone without a
-- subscription, has no row.
CREATE TABLE IF NOT EXISTS billing_plans (
    key            TEXT PRIMARY KEY,
    name           TEXT NOT NULL,
    price_id       TEXT NOT NULL UNIQUE,
    model_login_id INTEGER,
    monthly_credit INTEGER NOT NULL,
    sort           INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS billing_packs (
    key      TEXT PRIMARY KEY,
    name     TEXT NOT NULL,
    price_id TEXT NOT NULL,
    credit   INTEGER NOT NULL,
    sort     INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS paddle_customers (
    user_id     TEXT PRIMARY KEY,
    customer_id TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS paddle_subscriptions (
    subscription_id  TEXT PRIMARY KEY,
    user_id          TEXT NOT NULL,
    plan             TEXT NOT NULL,
    status           TEXT NOT NULL,
    period_starts_at TEXT NOT NULL DEFAULT '',
    period_ends_at   TEXT NOT NULL DEFAULT '',
    scheduled_change TEXT NOT NULL DEFAULT '',
    -- The `occurred_at` of the last subscription event applied: Paddle does not
    -- promise the order.
    occurred_at      TEXT NOT NULL DEFAULT '',
    -- The start of the billing period whose plan credit was given, so a period's
    -- payment resets the credit once, and the plan it was given for, so a change of
    -- plan in the period is prorated from it.
    credited_period  TEXT NOT NULL DEFAULT '',
    credited_plan    TEXT NOT NULL DEFAULT ''
);
-- Refunds and chargebacks, by Paddle's adjustment id: the credit they took back is
-- taken once, when Paddle approves them.
CREATE TABLE IF NOT EXISTS billing_adjustments (
    adjustment_id  TEXT PRIMARY KEY,
    transaction_id TEXT NOT NULL,
    user_id        TEXT NOT NULL,
    action         TEXT NOT NULL,
    amount         TEXT NOT NULL DEFAULT '',
    credit_taken   INTEGER NOT NULL,
    created_at     INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS paddle_subscriptions_user ON paddle_subscriptions (user_id);
CREATE TABLE IF NOT EXISTS billing_purchases (
    transaction_id TEXT PRIMARY KEY,
    user_id        TEXT NOT NULL,
    kind           TEXT NOT NULL,
    item           TEXT NOT NULL,
    credit         INTEGER NOT NULL DEFAULT 0,
    amount         TEXT NOT NULL DEFAULT '',
    currency       TEXT NOT NULL DEFAULT '',
    status         TEXT NOT NULL,
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS billing_purchases_user ON billing_purchases (user_id, created_at);
-- Every webhook taken, by Paddle's event id, so a second delivery changes nothing.
CREATE TABLE IF NOT EXISTS paddle_events (
    event_id    TEXT PRIMARY KEY,
    kind        TEXT NOT NULL,
    occurred_at TEXT NOT NULL,
    received_at INTEGER NOT NULL,
    payload     TEXT NOT NULL,
    applied_at  INTEGER,
    outcome     TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS paddle_events_received ON paddle_events (received_at);
-- The one-time links the app opens the billing page with (`link`), and the short
-- browser sessions they turn into (`session`). Only their SHA-256 is kept.
CREATE TABLE IF NOT EXISTS billing_links (
    token_hash TEXT PRIMARY KEY,
    user_id    TEXT NOT NULL,
    kind       TEXT NOT NULL CHECK (kind IN ('link', 'session')),
    expires_at INTEGER NOT NULL,
    used_at    INTEGER
);
";

/// How long the link the app opens works, unused.
pub const LINK_SECONDS: i64 = 10 * 60;
/// How long the billing page stays signed in once its link was opened.
pub const SESSION_SECONDS: i64 = 60 * 60;

/// The plan of everyone without a subscription.
pub const PAYG: &str = "payg";

/// Databases made before payments: everyone is on pay as you go.
pub(super) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let has_plan: bool = conn.query_row(
        "SELECT COUNT(*) > 0 FROM pragma_table_info('users') WHERE name = 'plan'",
        [],
        |r| r.get(0),
    )?;
    if !has_plan {
        conn.execute_batch("ALTER TABLE users ADD COLUMN plan TEXT NOT NULL DEFAULT 'payg'")?;
    }
    // Credit in two parts: `balance` is bought credit (packs, invites, an administrator's),
    // `plan_balance` the subscription's, set anew each period (`metering::set_plan_credit`).
    let has_plan_credit: bool = conn.query_row(
        "SELECT COUNT(*) > 0 FROM pragma_table_info('model_credit') WHERE name = 'plan_balance'",
        [],
        |r| r.get(0),
    )?;
    if !has_plan_credit {
        conn.execute_batch(
            "ALTER TABLE model_credit ADD COLUMN plan_balance INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE model_credit_log ADD COLUMN bucket TEXT NOT NULL DEFAULT 'bought';",
        )?;
    }
    // Plan credit a cheaper plan should have taken back, but that was spent already
    // (`plan_owed`): taken from the plan credit that comes next.
    let has_owed: bool = conn.query_row(
        "SELECT COUNT(*) > 0 FROM pragma_table_info('model_credit') WHERE name = 'plan_owed'",
        [],
        |r| r.get(0),
    )?;
    if !has_owed {
        conn.execute_batch(
            "ALTER TABLE model_credit ADD COLUMN plan_owed INTEGER NOT NULL DEFAULT 0",
        )?;
    }
    // The Paddle price a purchase was made for, to credit only what was paid for.
    let has_price: bool = conn.query_row(
        "SELECT COUNT(*) > 0 FROM pragma_table_info('billing_purchases') WHERE name = 'price_id'",
        [],
        |r| r.get(0),
    )?;
    if !has_price {
        conn.execute_batch(
            "ALTER TABLE billing_purchases ADD COLUMN price_id TEXT NOT NULL DEFAULT ''",
        )?;
    }
    Ok(())
}

/// The plan credit this person spent and a cheaper plan could not take back. Paddle
/// returned the money for it, so it comes out of the plan credit they get next: a dearer
/// plan in the same period, or the next period's, on this subscription or another.
/// Without it, moving up, spending and moving down again would be credit for nothing.
fn plan_owed(tx: &Connection, user_id: &str) -> Result<i64, String> {
    tx.query_row(
        "SELECT COALESCE((SELECT plan_owed FROM model_credit WHERE user_id = ?1), 0)",
        params![user_id],
        |r| r.get(0),
    )
    .map_err(err)
}

fn set_plan_owed(tx: &Connection, user_id: &str, owed: i64) -> Result<(), String> {
    tx.execute(
        "INSERT INTO model_credit (user_id, balance, plan_owed) VALUES (?1, 0, ?2)
         ON CONFLICT(user_id) DO UPDATE SET plan_owed = ?2",
        params![user_id, owed],
    )
    .map(|_| ())
    .map_err(err)
}

/// A subscription on sale.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Plan {
    pub key: String,
    pub name: String,
    /// Paddle's recurring price (`pri_…`).
    pub price_id: String,
    /// The model login its subscribers use; empty: the server's default.
    pub model_login: String,
    /// Millionths of a dollar, given anew every paid period.
    pub monthly_credit: i64,
    pub sort: i64,
}

/// Someone's subscription as the server last heard of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Subscription {
    pub subscription_id: String,
    pub plan: String,
    /// Paddle's: `active`, `trialing`, `past_due`, `paused` or `canceled`.
    pub status: String,
    pub period_ends_at: String,
    /// `cancel`, `pause` or `resume` at the end of the period; empty for none.
    pub scheduled_change: String,
}

impl Subscription {
    /// Whether it still stands, so another one may not be bought.
    pub fn standing(&self) -> bool {
        matches!(
            self.status.as_str(),
            "active" | "trialing" | "past_due" | "paused"
        )
    }
}

/// One of the server's Paddle settings, kept in `server_settings` as `paddle.<key>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaddleSetting {
    /// `sandbox` or `live`: which Paddle account, and its API address.
    Environment,
    /// The API key the server makes customers and transactions with. Sealed.
    ApiKey,
    /// The secret of the notification destination, which signs webhooks. Sealed.
    WebhookSecret,
    /// The client-side token the checkout page initialises Paddle.js with. Not secret:
    /// it is in the page.
    ClientToken,
    /// The checkout page (Paddle's default payment link), e.g.
    /// `https://store.tinker.click/pay`.
    CheckoutUrl,
}

impl PaddleSetting {
    pub const ALL: [Self; 5] = [
        Self::Environment,
        Self::ApiKey,
        Self::WebhookSecret,
        Self::ClientToken,
        Self::CheckoutUrl,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Environment => "environment",
            Self::ApiKey => "api-key",
            Self::WebhookSecret => "webhook-secret",
            Self::ClientToken => "client-token",
            Self::CheckoutUrl => "checkout-url",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == key)
    }

    fn secret(self) -> bool {
        matches!(self, Self::ApiKey | Self::WebhookSecret)
    }

    fn row(self) -> String {
        format!("paddle.{}", self.key())
    }

    /// What a value must look like; the environment's own rules are in `PaddleConfig::problems`.
    fn check(self, value: &str) -> Result<(), String> {
        match self {
            Self::Environment if Environment::from_key(value).is_none() => {
                Err(format!("the environment is sandbox or live, not \"{value}\""))
            }
            Self::WebhookSecret if !value.starts_with("pdl_ntfset_") => Err(
                "a webhook secret starts with pdl_ntfset_ (Paddle > Events > Notifications, edit the destination)"
                    .into(),
            ),
            Self::CheckoutUrl
                if !(value.starts_with("https://")
                    || value.starts_with("http://localhost")
                    || value.starts_with("http://127.0.0.1")) =>
            {
                Err("the checkout page is an https:// address".into())
            }
            _ if value.chars().any(char::is_whitespace) => {
                Err(format!("the {} has spaces in it", self.key()))
            }
            _ => Ok(()),
        }
    }
}

/// The server's Paddle settings, as far as they are set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaddleConfig {
    pub environment: Option<Environment>,
    pub api_key: String,
    pub webhook_secret: String,
    pub client_token: String,
    pub checkout_url: String,
    /// Another address for Paddle's API: a stand-in, in tests (`set_paddle_api_base`).
    pub api_base: String,
}

impl PaddleConfig {
    /// What is missing or does not belong with the environment; empty when the server
    /// can sell.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let Some(env) = self.environment else {
            return vec!["the environment is not set (sandbox or live)".into()];
        };
        for (value, setting) in [
            (&self.api_key, PaddleSetting::ApiKey),
            (&self.webhook_secret, PaddleSetting::WebhookSecret),
            (&self.client_token, PaddleSetting::ClientToken),
            (&self.checkout_url, PaddleSetting::CheckoutUrl),
        ] {
            if value.is_empty() {
                out.push(format!("the {} is not set", setting.key()));
            }
        }
        // Sandbox keys have `_sdbx` in them and sandbox tokens start with `test_`; Paddle
        // refuses one account's credentials on the other's address.
        let sandbox_key = self.api_key.contains("_sdbx");
        let test_token = self.client_token.starts_with("test_");
        if !self.api_key.is_empty() && sandbox_key != (env == Environment::Sandbox) {
            out.push(format!("the api-key is not a {} key", env.key()));
        }
        if !self.client_token.is_empty() && test_token != (env == Environment::Sandbox) {
            out.push(format!("the client-token is not a {} token", env.key()));
        }
        out
    }

    pub fn ready(&self) -> bool {
        self.problems().is_empty()
    }

    /// Paddle's API, when the server has an environment and a key.
    pub fn client(&self) -> Option<paddle::Client> {
        let env = self.environment?;
        if self.api_key.is_empty() {
            return None;
        }
        Some(if self.api_base.is_empty() {
            paddle::Client::new(env, &self.api_key)
        } else {
            paddle::Client::at(&self.api_base, &self.api_key)
        })
    }

    /// Where the billing pages are served: the checkout page's scheme and host, which
    /// Paddle approved (`https://store.tinker.click`).
    pub fn store_origin(&self) -> Option<String> {
        let (scheme, rest) = self.checkout_url.split_once("://")?;
        let host = rest
            .split(['/', '?', '#'])
            .next()
            .filter(|h| !h.is_empty())?;
        Some(format!("{scheme}://{host}"))
    }
}

/// A Paddle setting as `tinker-cli billing paddle` shows it: secrets by their end only.
#[derive(Clone, Debug, Serialize)]
pub struct ShownSetting {
    pub key: &'static str,
    pub value: String,
    pub set_at: Option<i64>,
}

/// What became of a webhook.
#[derive(Debug, PartialEq)]
pub enum Webhook {
    /// Kept, and not applied yet: the first delivery, or one after applying failed.
    Taken(Event),
    /// Paddle sent this event before and it was applied; nothing changed.
    Repeated,
}

/// A credit pack on sale: a one-time Paddle price and the credit it gives.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Pack {
    pub key: String,
    pub name: String,
    pub price_id: String,
    /// Millionths of a dollar, like all credit.
    pub credit: i64,
    pub sort: i64,
}

/// A purchase as kept from the moment its transaction was made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Purchase {
    pub transaction_id: String,
    pub user_id: String,
    pub email: String,
    /// `pack` (and `subscription`, from phase 3).
    pub kind: String,
    /// The pack's or plan's key.
    pub item: String,
    pub credit: i64,
    /// What Paddle charged, in the currency's smallest unit, once paid.
    pub amount: String,
    pub currency: String,
    /// `open` until Paddle says it was paid, then `completed`.
    pub status: String,
    pub created_at: i64,
}

const PURCHASE_COLUMNS: &str =
    "p.transaction_id, p.user_id, COALESCE(u.email, p.user_id), p.kind, p.item,
     p.credit, p.amount, p.currency, p.status, p.created_at";

fn purchase_row(r: &rusqlite::Row) -> rusqlite::Result<Purchase> {
    Ok(Purchase {
        transaction_id: r.get(0)?,
        user_id: r.get(1)?,
        email: r.get(2)?,
        kind: r.get(3)?,
        item: r.get(4)?,
        credit: r.get(5)?,
        amount: r.get(6)?,
        currency: r.get(7)?,
        status: r.get(8)?,
        created_at: r.get(9)?,
    })
}

/// Why a webhook was not kept. Paddle sends it again unless the answer is 2xx.
#[derive(Debug, PartialEq, Eq)]
pub enum WebhookRefused {
    /// The server has no webhook secret: Paddle was set up before the server was.
    NotSetUp,
    Signature(SignatureError),
    NotAnEvent(String),
    Failed(String),
}

impl Auth {
    /// Set a Paddle setting; an empty value clears it. Secrets are sealed.
    pub fn set_paddle_setting(&self, setting: PaddleSetting, value: &str) -> Result<(), String> {
        let db = self.db.lock().unwrap();
        put_setting(&db, &self.sealer, setting, value)
    }

    /// Set up selling in one go (`tinker-cli billing setup`, the TUI's Billing tab): the
    /// Paddle settings given, and, when given, every pack and every plan on sale, which
    /// replace the ones there are. A secret left out keeps the one set. Everything is
    /// checked and written in one transaction: all of it, or on a failure none.
    pub fn billing_setup(&self, setup: &BillingSetup) -> Result<(), String> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        for (setting, value) in &setup.settings {
            put_setting(&tx, &self.sealer, *setting, value)?;
        }
        if let Some(packs) = &setup.packs {
            tx.execute("DELETE FROM billing_packs", []).map_err(err)?;
            for (i, pack) in packs.iter().enumerate() {
                put_pack(
                    &tx,
                    &Pack {
                        sort: i as i64,
                        ..pack.clone()
                    },
                )
                .map_err(|e| format!("pack {}: {e}", i + 1))?;
            }
        }
        if let Some(plans) = &setup.plans {
            tx.execute("DELETE FROM billing_plans", []).map_err(err)?;
            for (i, plan) in plans.iter().enumerate() {
                put_plan(
                    &tx,
                    &Plan {
                        sort: i as i64,
                        ..plan.clone()
                    },
                )
                .map_err(|e| format!("plan {}: {e}", i + 1))?;
            }
        }
        tx.commit().map_err(err)
    }

    /// The Paddle settings, read on each call so a change needs no restart.
    pub fn paddle_config(&self) -> Result<PaddleConfig, String> {
        let mut config = PaddleConfig::default();
        for (setting, value, _) in self.paddle_rows()? {
            match setting {
                PaddleSetting::Environment => config.environment = Environment::from_key(&value),
                PaddleSetting::ApiKey => config.api_key = value,
                PaddleSetting::WebhookSecret => config.webhook_secret = value,
                PaddleSetting::ClientToken => config.client_token = value,
                PaddleSetting::CheckoutUrl => config.checkout_url = value,
            }
        }
        config.api_base = self
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT value FROM server_settings WHERE key = 'paddle-test.api-base'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?
            .unwrap_or_default();
        Ok(config)
    }

    /// Send Paddle API calls to a stand-in at `base` instead (tests); empty: Paddle's own.
    pub fn set_paddle_api_base(&self, base: &str) -> Result<(), String> {
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO server_settings (key, value, set_at) VALUES ('paddle-test.api-base', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = ?1, set_at = ?2",
                params![base, now()],
            )
            .map_err(err)?;
        Ok(())
    }

    /// Every Paddle setting, set or not, with the secrets shown by their last four characters.
    pub fn paddle_settings_shown(&self) -> Result<Vec<ShownSetting>, String> {
        let rows = self.paddle_rows()?;
        Ok(PaddleSetting::ALL
            .into_iter()
            .map(|setting| {
                let found = rows.iter().find(|(s, _, _)| *s == setting);
                let value = match found {
                    None => String::new(),
                    Some((_, v, _)) if setting.secret() => {
                        let tail: String = v
                            .chars()
                            .rev()
                            .take(4)
                            .collect::<Vec<_>>()
                            .into_iter()
                            .rev()
                            .collect();
                        format!("…{tail}")
                    }
                    Some((_, v, _)) => v.clone(),
                };
                ShownSetting {
                    key: setting.key(),
                    value,
                    set_at: found.map(|(_, _, at)| *at),
                }
            })
            .collect())
    }

    /// The settings that are set, secrets opened: (setting, value, when set).
    fn paddle_rows(&self) -> Result<Vec<(PaddleSetting, String, i64)>, String> {
        let rows: Vec<(String, String, i64)> = {
            let db = self.db.lock().unwrap();
            let mut q = db
                .prepare("SELECT key, value, set_at FROM server_settings WHERE key LIKE 'paddle.%'")
                .map_err(err)?;
            let rows = q
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map_err(err)?;
            rows.collect::<Result<_, _>>().map_err(err)?
        };
        let mut out = Vec::new();
        for (row, value, set_at) in rows {
            let Some(setting) = row
                .strip_prefix("paddle.")
                .and_then(PaddleSetting::from_key)
            else {
                continue;
            };
            let value = if setting.secret() {
                self.sealer.open(&row, &value).map_err(|_| {
                    format!(
                        "cannot decrypt the Paddle {}: was the server's secret changed? Set it again",
                        setting.key()
                    )
                })?
            } else {
                value
            };
            out.push((setting, value, set_at));
        }
        Ok(out)
    }

    /// Take a webhook from Paddle: check its signature against the webhook secret, then
    /// keep the event once. `now` is unix seconds.
    pub fn take_paddle_webhook(
        &self,
        signature: &str,
        body: &[u8],
        now: i64,
    ) -> Result<Webhook, WebhookRefused> {
        let config = self.paddle_config().map_err(WebhookRefused::Failed)?;
        if config.webhook_secret.is_empty() {
            return Err(WebhookRefused::NotSetUp);
        }
        paddle::verify_signature(signature, body, &config.webhook_secret, now)
            .map_err(WebhookRefused::Signature)?;
        let event = Event::parse(body).map_err(WebhookRefused::NotAnEvent)?;
        let payload = String::from_utf8_lossy(body);
        let db = self.db.lock().unwrap();
        db.execute(
            "INSERT OR IGNORE INTO paddle_events (event_id, kind, occurred_at, received_at, payload)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![event.id, event.kind, event.occurred_at, now, payload],
        )
        .map_err(|e| WebhookRefused::Failed(err(e)))?;
        let applied: bool = db
            .query_row(
                "SELECT applied_at IS NOT NULL FROM paddle_events WHERE event_id = ?1",
                params![event.id],
                |r| r.get(0),
            )
            .map_err(|e| WebhookRefused::Failed(err(e)))?;
        Ok(if applied {
            Webhook::Repeated
        } else {
            Webhook::Taken(event)
        })
    }

    /// Do what an event says, once, and mark it applied; returns what was done. Each
    /// change and the mark are one transaction, so a failure leaves the event to be
    /// applied when Paddle sends it again, and two deliveries at once cannot both credit.
    pub fn apply_paddle_event(&self, event: &Event) -> Result<String, String> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let applied: bool = tx
            .query_row(
                "SELECT applied_at IS NOT NULL FROM paddle_events WHERE event_id = ?1",
                params![event.id],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?
            .unwrap_or(false);
        if applied {
            return Ok("already applied".into());
        }
        let outcome = match event.kind.as_str() {
            "transaction.completed" => transaction_completed(&tx, event)?,
            k if k.starts_with("subscription.") => subscription_changed(&tx, event)?,
            "adjustment.created" | "adjustment.updated" => adjustment(&tx, event)?,
            _ => "not acted on".to_string(),
        };
        tx.execute(
            "UPDATE paddle_events SET applied_at = ?2, outcome = ?3 WHERE event_id = ?1",
            params![event.id, now(), outcome],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(outcome)
    }

    // ------------------------------------------------------------ plans

    /// Put a subscription plan on sale, or change one. `model_login` is a model login's
    /// name, or empty for the server's default. People already on it keep their credit
    /// until their next payment.
    pub fn set_billing_plan(&self, plan: &Plan) -> Result<(), String> {
        put_plan(&self.db.lock().unwrap(), plan)
    }

    /// Take a plan off sale. Its subscribers keep it until Paddle ends their subscription.
    pub fn remove_billing_plan(&self, key: &str) -> Result<(), String> {
        let n = self
            .db
            .lock()
            .unwrap()
            .execute("DELETE FROM billing_plans WHERE key = ?1", params![key])
            .map_err(err)?;
        if n == 0 {
            return Err(format!("no plan {key}"));
        }
        Ok(())
    }

    /// The plans on sale, in their order.
    pub fn billing_plans(&self) -> Result<Vec<Plan>, String> {
        let db = self.db.lock().unwrap();
        let mut q = db
            .prepare(
                "SELECT p.key, p.name, p.price_id, COALESCE(m.name, ''), p.monthly_credit, p.sort
                 FROM billing_plans p LEFT JOIN model_logins m ON m.id = p.model_login_id
                 ORDER BY p.sort, p.monthly_credit, p.key",
            )
            .map_err(err)?;
        let rows = q
            .query_map([], |r| {
                Ok(Plan {
                    key: r.get(0)?,
                    name: r.get(1)?,
                    price_id: r.get(2)?,
                    model_login: r.get(3)?,
                    monthly_credit: r.get(4)?,
                    sort: r.get(5)?,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    pub fn billing_plan(&self, key: &str) -> Result<Option<Plan>, String> {
        Ok(self.billing_plans()?.into_iter().find(|p| p.key == key))
    }

    /// Someone's latest subscription, ended or not.
    pub fn subscription_of(&self, user_id: &str) -> Result<Option<Subscription>, String> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT subscription_id, plan, status, period_ends_at, scheduled_change
                 FROM paddle_subscriptions WHERE user_id = ?1
                 ORDER BY status IN ('active', 'trialing', 'past_due', 'paused') DESC, period_ends_at DESC
                 LIMIT 1",
                params![user_id],
                |r| {
                    Ok(Subscription {
                        subscription_id: r.get(0)?,
                        plan: r.get(1)?,
                        status: r.get(2)?,
                        period_ends_at: r.get(3)?,
                        scheduled_change: r.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(err)
    }

    /// Every subscription the server heard of, by email; `email` narrows it to one person.
    pub fn subscriptions(
        &self,
        email: Option<&str>,
    ) -> Result<Vec<(String, Subscription)>, String> {
        let db = self.db.lock().unwrap();
        let mut q = db
            .prepare(
                "SELECT COALESCE(u.email, s.user_id), s.subscription_id, s.plan, s.status, s.period_ends_at,
                        s.scheduled_change
                 FROM paddle_subscriptions s LEFT JOIN users u ON u.id = s.user_id
                 WHERE ?1 IS NULL OR lower(u.email) = lower(?1)
                 ORDER BY 1, s.period_ends_at DESC",
            )
            .map_err(err)?;
        let rows = q
            .query_map(params![email.map(str::trim)], |r| {
                Ok((
                    r.get(0)?,
                    Subscription {
                        subscription_id: r.get(1)?,
                        plan: r.get(2)?,
                        status: r.get(3)?,
                        period_ends_at: r.get(4)?,
                        scheduled_change: r.get(5)?,
                    },
                ))
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    // ------------------------------------------------------------ packs

    /// Put a pack on sale, or change one. `credit` is in millionths of a dollar.
    pub fn set_billing_pack(&self, pack: &Pack) -> Result<(), String> {
        put_pack(&self.db.lock().unwrap(), pack)
    }

    /// Take a pack off sale. Purchases already made keep their credit.
    pub fn remove_billing_pack(&self, key: &str) -> Result<(), String> {
        let n = self
            .db
            .lock()
            .unwrap()
            .execute("DELETE FROM billing_packs WHERE key = ?1", params![key])
            .map_err(err)?;
        if n == 0 {
            return Err(format!("no pack {key}"));
        }
        Ok(())
    }

    /// The packs on sale, in their order.
    pub fn billing_packs(&self) -> Result<Vec<Pack>, String> {
        let db = self.db.lock().unwrap();
        let mut q = db
            .prepare("SELECT key, name, price_id, credit, sort FROM billing_packs ORDER BY sort, credit, key")
            .map_err(err)?;
        let rows = q
            .query_map([], |r| {
                Ok(Pack {
                    key: r.get(0)?,
                    name: r.get(1)?,
                    price_id: r.get(2)?,
                    credit: r.get(3)?,
                    sort: r.get(4)?,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    pub fn billing_pack(&self, key: &str) -> Result<Option<Pack>, String> {
        Ok(self.billing_packs()?.into_iter().find(|p| p.key == key))
    }

    // ------------------------------------------------------------ the billing page

    /// A link for the billing page, for the person signed in to the app: it works once,
    /// for `LINK_SECONDS`. The token is returned; only its hash is kept.
    pub fn new_billing_link(&self, user_id: &str) -> Result<String, String> {
        let token = super::random(32);
        let db = self.db.lock().unwrap();
        db.execute(
            "DELETE FROM billing_links WHERE expires_at < ?1",
            params![now()],
        )
        .map_err(err)?;
        db.execute(
            "INSERT INTO billing_links (token_hash, user_id, kind, expires_at) VALUES (?1, ?2, 'link', ?3)",
            params![super::hash(&token), user_id, now() + LINK_SECONDS],
        )
        .map_err(err)?;
        Ok(token)
    }

    /// Use a billing link: it stops working, and a browser session for the same person
    /// is returned in its place. `None` when it is unknown, used or expired.
    pub fn open_billing_link(&self, token: &str) -> Result<Option<String>, String> {
        if token.is_empty() {
            return Ok(None);
        }
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let used = tx
            .execute(
                "UPDATE billing_links SET used_at = ?2
                 WHERE token_hash = ?1 AND kind = 'link' AND used_at IS NULL AND expires_at > ?2",
                params![super::hash(token), now()],
            )
            .map_err(err)?;
        if used == 0 {
            return Ok(None);
        }
        let user_id: String = tx
            .query_row(
                "SELECT user_id FROM billing_links WHERE token_hash = ?1",
                params![super::hash(token)],
                |r| r.get(0),
            )
            .map_err(err)?;
        let session = super::random(32);
        tx.execute(
            "INSERT INTO billing_links (token_hash, user_id, kind, expires_at) VALUES (?1, ?2, 'session', ?3)",
            params![super::hash(&session), user_id, now() + SESSION_SECONDS],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(Some(session))
    }

    /// The person a billing page session belongs to, while it lasts and their account
    /// is not disabled.
    pub fn billing_session_user(&self, session: &str) -> Option<tenkts_store::api::AuthUser> {
        if session.is_empty() {
            return None;
        }
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT u.id, u.email, u.name, u.role FROM billing_links b JOIN users u ON u.id = b.user_id
                 WHERE b.token_hash = ?1 AND b.kind = 'session' AND b.expires_at > ?2 AND u.disabled = 0",
                params![super::hash(session), now()],
                |r| {
                    Ok(tenkts_store::api::AuthUser {
                        id: r.get(0)?,
                        email: r.get(1)?,
                        name: r.get(2)?,
                        role: super::role_of(&r.get::<_, String>(3)?),
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    // ------------------------------------------------------------ customers and purchases

    /// The Paddle customer of an account, once it has one.
    pub fn paddle_customer(&self, user_id: &str) -> Result<Option<String>, String> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT customer_id FROM paddle_customers WHERE user_id = ?1",
                params![user_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)
    }

    pub fn save_paddle_customer(&self, user_id: &str, customer_id: &str) -> Result<(), String> {
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO paddle_customers (user_id, customer_id) VALUES (?1, ?2)
                 ON CONFLICT(user_id) DO UPDATE SET customer_id = ?2",
                params![user_id, customer_id],
            )
            .map_err(err)?;
        Ok(())
    }

    /// Keep a transaction just made, with the Paddle price it is for and the credit that
    /// gives once paid. The credit is fixed now, so a pack changed while someone pays
    /// does not change what they get.
    pub fn record_purchase(
        &self,
        transaction_id: &str,
        user_id: &str,
        kind: &str,
        item: &str,
        price_id: &str,
        credit: i64,
    ) -> Result<(), String> {
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO billing_purchases (transaction_id, user_id, kind, item, credit, status, created_at, updated_at, price_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'open', ?6, ?6, ?7)",
                params![transaction_id, user_id, kind, item, credit, now(), price_id],
            )
            .map_err(err)?;
        Ok(())
    }

    /// Purchases, newest first; `email` narrows them to one person.
    pub fn purchases(&self, email: Option<&str>) -> Result<Vec<Purchase>, String> {
        let db = self.db.lock().unwrap();
        let mut q = db
            .prepare(&format!(
                "SELECT {PURCHASE_COLUMNS} FROM billing_purchases p LEFT JOIN users u ON u.id = p.user_id
                 WHERE ?1 IS NULL OR u.email = ?1 ORDER BY p.created_at DESC, p.transaction_id"
            ))
            .map_err(err)?;
        let rows = q
            .query_map(params![email.map(str::to_lowercase)], purchase_row)
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    /// Say what applying an event did (`outcome`), and that it is done.
    pub fn mark_paddle_event(&self, event_id: &str, outcome: &str) -> Result<(), String> {
        self.db
            .lock()
            .unwrap()
            .execute(
                "UPDATE paddle_events SET applied_at = ?2, outcome = ?3 WHERE event_id = ?1",
                params![event_id, now(), outcome],
            )
            .map_err(err)?;
        Ok(())
    }

    /// An event as kept: (kind, outcome, applied). `None` when it never came.
    pub fn paddle_event(&self, event_id: &str) -> Result<Option<(String, String, bool)>, String> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT kind, outcome, applied_at IS NOT NULL FROM paddle_events WHERE event_id = ?1",
                params![event_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(err)
    }

    /// Someone's plan: `payg` unless a subscription says otherwise.
    pub fn plan_of(&self, user_id: &str) -> Result<String, String> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT plan FROM users WHERE id = ?1",
                params![user_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?
            .ok_or_else(|| format!("no account {user_id}"))
    }
}

/// Selling set up in one go (`Auth::billing_setup`).
#[derive(Clone, Debug, Default)]
pub struct BillingSetup {
    /// The Paddle settings to set; an empty value clears one. Those left out are kept.
    pub settings: Vec<(PaddleSetting, String)>,
    /// Every pack on sale, in order, replacing the ones there are; `None` keeps them.
    pub packs: Option<Vec<Pack>>,
    /// Every plan on sale, in order, replacing the ones there are; `None` keeps them.
    pub plans: Option<Vec<Plan>>,
}

/// Set a Paddle setting on a connection the caller holds; an empty value clears it.
fn put_setting(
    db: &Connection,
    sealer: &super::Sealer,
    setting: PaddleSetting,
    value: &str,
) -> Result<(), String> {
    let value = value.trim();
    if value.is_empty() {
        db.execute(
            "DELETE FROM server_settings WHERE key = ?1",
            params![setting.row()],
        )
        .map_err(err)?;
        return Ok(());
    }
    setting.check(value)?;
    let stored = if setting.secret() {
        sealer.seal(&setting.row(), value)?
    } else {
        value.to_string()
    };
    db.execute(
        "INSERT INTO server_settings (key, value, set_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value = ?2, set_at = ?3",
        params![setting.row(), stored, now()],
    )
    .map_err(err)?;
    Ok(())
}

/// Put a pack on sale, or change one, on a connection the caller holds.
fn put_pack(db: &Connection, pack: &Pack) -> Result<(), String> {
    let key = pack.key.trim();
    if key.is_empty()
        || key
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || c == '-'))
    {
        return Err(format!(
            "a pack's key is letters, digits and dashes, like usd-10, not \"{key}\""
        ));
    }
    if !pack.price_id.starts_with("pri_") {
        return Err(format!(
            "a Paddle price id starts with pri_, not \"{}\"",
            pack.price_id
        ));
    }
    if pack.credit <= 0 {
        return Err("a pack gives credit above zero".into());
    }
    let name = if pack.name.trim().is_empty() {
        key
    } else {
        pack.name.trim()
    };
    db.execute(
        "INSERT INTO billing_packs (key, name, price_id, credit, sort) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(key) DO UPDATE SET name = ?2, price_id = ?3, credit = ?4, sort = ?5",
        params![key, name, pack.price_id, pack.credit, pack.sort],
    )
    .map_err(err)?;
    Ok(())
}

/// Put a plan on sale, or change one, on a connection the caller holds.
fn put_plan(db: &Connection, plan: &Plan) -> Result<(), String> {
    let key = plan.key.trim();
    if key.is_empty()
        || key == PAYG
        || key
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || c == '-'))
    {
        return Err(format!(
            "a plan's key is letters, digits and dashes, like plus, and not payg; not \"{key}\""
        ));
    }
    if !plan.price_id.starts_with("pri_") {
        return Err(format!(
            "a Paddle price id starts with pri_, not \"{}\"",
            plan.price_id
        ));
    }
    if plan.monthly_credit < 0 {
        return Err("a plan's monthly credit cannot be below zero".into());
    }
    let login: Option<i64> = if plan.model_login.trim().is_empty() {
        None
    } else {
        Some(
            db.query_row(
                "SELECT id FROM model_logins WHERE name = ?1",
                params![plan.model_login.trim()],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?
            .ok_or_else(|| format!("no model login {}", plan.model_login.trim()))?,
        )
    };
    let name = if plan.name.trim().is_empty() {
        key
    } else {
        plan.name.trim()
    };
    db.execute(
        "INSERT INTO billing_plans (key, name, price_id, model_login_id, monthly_credit, sort)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(key) DO UPDATE SET name = ?2, price_id = ?3, model_login_id = ?4,
             monthly_credit = ?5, sort = ?6",
        params![
            key,
            name,
            plan.price_id,
            login,
            plan.monthly_credit,
            plan.sort
        ],
    )
    .map_err(|e| {
        if e.to_string().contains("UNIQUE") {
            format!("another plan has the price {}", plan.price_id)
        } else {
            err(e)
        }
    })?;
    Ok(())
}

fn text<'a>(v: &'a serde_json::Value, pointer: &str) -> &'a str {
    v.pointer(pointer).and_then(|v| v.as_str()).unwrap_or("")
}

/// The plan whose Paddle price is one of these items' (`items[].price.id`), and its
/// model login's id.
fn plan_of_items(
    tx: &Connection,
    items: &serde_json::Value,
) -> Result<Option<(String, Option<i64>, i64)>, String> {
    let prices: Vec<&str> = items
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|i| i.pointer("/price/id").and_then(|v| v.as_str()))
                .collect()
        })
        .unwrap_or_default();
    for price in prices {
        let found = tx
            .query_row(
                "SELECT key, model_login_id, monthly_credit FROM billing_plans WHERE price_id = ?1",
                params![price],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(err)?;
        if found.is_some() {
            return Ok(found);
        }
    }
    Ok(None)
}

/// The credit of the packs these items paid for (`items[]`, each a price and a quantity),
/// and the prices among them that are no pack. The transaction was made for `price`,
/// giving `credit`; but the checkout runs in the buyer's browser, where its items can be
/// changed, so what counts is what Paddle says was paid for. Another pack gives its own
/// credit; anything else gives none.
fn packs_paid(
    tx: &Connection,
    items: &serde_json::Value,
    price: &str,
    credit: i64,
) -> Result<(i64, Vec<String>), String> {
    let (mut total, mut others) = (0i64, Vec::new());
    for item in items.as_array().map(Vec::as_slice).unwrap_or_default() {
        let paid = text(item, "/price/id");
        let quantity = item["quantity"].as_i64().unwrap_or(1).clamp(0, 100);
        let each = if !paid.is_empty() && paid == price {
            Some(credit)
        } else {
            tx.query_row(
                "SELECT credit FROM billing_packs WHERE price_id = ?1",
                params![paid],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?
        };
        match each {
            Some(c) => total = total.saturating_add(c.saturating_mul(quantity)),
            None => others.push(paid.to_string()),
        }
    }
    Ok((total, others))
}

/// Whose subscription this is: the account the server saved it for, else the one in its
/// `custom_data` (which this server set, and Paddle signed), else the Paddle customer's.
fn subscriber(
    tx: &Connection,
    subscription_id: &str,
    custom_user: &str,
    customer_id: &str,
) -> Result<Option<String>, String> {
    let saved: Option<String> = tx
        .query_row(
            "SELECT user_id FROM paddle_subscriptions WHERE subscription_id = ?1",
            params![subscription_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?;
    if saved.is_some() {
        return Ok(saved);
    }
    let named: Option<String> = tx
        .query_row(
            "SELECT id FROM users WHERE id = ?1",
            params![custom_user],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?;
    if named.is_some() {
        return Ok(named);
    }
    tx.query_row(
        "SELECT user_id FROM paddle_customers WHERE customer_id = ?1",
        params![customer_id],
        |r| r.get(0),
    )
    .optional()
    .map_err(err)
}

/// Put someone on a subscription's plan: its plan key and model login.
fn put_on_plan(
    tx: &Connection,
    user_id: &str,
    plan: &str,
    login: Option<i64>,
) -> Result<(), String> {
    tx.execute(
        "UPDATE users SET plan = ?2, model_login_id = ?3 WHERE id = ?1",
        params![user_id, plan, login],
    )
    .map_err(err)?;
    Ok(())
}

/// Back to pay as you go: the server's default model login, no plan credit. Bought
/// credit stays. Only someone on a subscription's plan is changed, so a model login an
/// administrator gave by hand is left alone.
fn drop_to_payg(tx: &Connection, user_id: &str, why: &str) -> Result<bool, String> {
    let changed = tx
        .execute(
            "UPDATE users SET plan = ?2, model_login_id = NULL WHERE id = ?1 AND plan != ?2",
            params![user_id, PAYG],
        )
        .map_err(err)?;
    super::metering::set_plan_credit(tx, user_id, 0, why)?;
    Ok(changed > 0)
}

/// A transaction was paid. A pack's credit goes to its buyer, once. A subscription's
/// payment (the first or a renewal) puts the subscriber on its plan and sets their plan
/// credit to the plan's monthly credit, once per billing period. A transaction this
/// server did not make and that belongs to no subscription changes nothing.
fn transaction_completed(tx: &Connection, event: &Event) -> Result<String, String> {
    let data = &event.data;
    let Some(id) = data.get("id").and_then(|v| v.as_str()) else {
        return Ok("a transaction without an id".into());
    };
    let found: Option<(String, String, String, i64, String, String)> = tx
        .query_row(
            "SELECT user_id, kind, item, credit, status, price_id FROM billing_purchases WHERE transaction_id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()
        .map_err(err)?;
    let subscription_id = text(data, "/subscription_id");
    if found.is_none() && subscription_id.is_empty() {
        crate::report_server_error(
            "billing",
            &format!("Paddle completed transaction {id}, which this server did not make"),
            "transaction.completed",
        );
        return Ok(format!("{id} is not a purchase of this server"));
    }
    if found.as_ref().is_some_and(|f| f.4 == "completed") {
        return Ok(format!("{id} was already credited"));
    }
    let amount = text(data, "/details/totals/grand_total");
    let currency = text(data, "/currency_code");
    if let Some((user_id, kind, item, credit, _, price)) = &found {
        tx.execute(
            "UPDATE billing_purchases SET status = 'completed', amount = ?2, currency = ?3, updated_at = ?4
             WHERE transaction_id = ?1",
            params![id, amount, currency, now()],
        )
        .map_err(err)?;
        if kind == "pack" {
            // A purchase from before prices were kept: the pack's price as it is now.
            let price = if price.is_empty() {
                tx.query_row(
                    "SELECT price_id FROM billing_packs WHERE key = ?1",
                    params![item],
                    |r| r.get::<_, String>(0),
                )
                .optional()
                .map_err(err)?
                .unwrap_or_default()
            } else {
                price.clone()
            };
            let (paid, others) = packs_paid(tx, &data["items"], &price, *credit)?;
            if paid != *credit || !others.is_empty() {
                crate::report_server_error(
                    "billing",
                    &format!(
                        "transaction {id} was made for {item} ({price}, {}) but paid for {}: credited {}",
                        super::metering::format_usd(*credit),
                        data["items"],
                        super::metering::format_usd(paid)
                    ),
                    "transaction.completed",
                );
                tx.execute(
                    "UPDATE billing_purchases SET credit = ?2 WHERE transaction_id = ?1",
                    params![id, paid],
                )
                .map_err(err)?;
            }
            if paid == 0 {
                return Ok(format!("{id} did not pay for {item}: no credit"));
            }
            let balance =
                super::metering::credit_in(tx, user_id, paid, &format!("bought {item} ({id})"))?;
            return Ok(format!(
                "credited {} for {item}; balance {}",
                super::metering::format_usd(paid),
                super::metering::format_usd(balance)
            ));
        }
    }
    // Only a renewal or the charge for a change of plan pays for a subscription's period.
    // Paddle also completes transactions for a card being updated (zero, and dated as
    // a period that starts and ends now) and for one-off charges: they give nothing.
    let origin = text(data, "/origin");
    if found.is_none() && !matches!(origin, "subscription_recurring" | "subscription_update") {
        return Ok(format!("{id}: {origin}, gives no credit"));
    }
    // A subscription's payment: the first one is the purchase this server made, for
    // its buyer; a renewal belongs to whoever has the subscription.
    let buyer = match &found {
        Some(f) => Some(f.0.clone()),
        None => subscriber(
            tx,
            subscription_id,
            text(data, "/custom_data/user_id"),
            text(data, "/customer_id"),
        )?,
    };
    let Some(user_id) = buyer else {
        crate::report_server_error(
            "billing",
            &format!("Paddle completed transaction {id} of subscription {subscription_id}, whose account is unknown"),
            "transaction.completed",
        );
        return Ok(format!("{id}: the account of {subscription_id} is unknown"));
    };
    let Some((plan, login, monthly)) = plan_of_items(tx, &data["items"])? else {
        crate::report_server_error(
            "billing",
            &format!("transaction {id} of {subscription_id} is for no plan on sale"),
            "transaction.completed",
        );
        return Ok(format!("{id} is for no plan on sale"));
    };
    // The prorated charge for a change of plan: kept among the purchases, but the credit
    // follows the change itself (`subscription_changed`), which a downgrade, charging
    // nothing, also sends.
    if found.is_none() && origin == "subscription_update" {
        tx.execute(
            "INSERT OR IGNORE INTO billing_purchases
                 (transaction_id, user_id, kind, item, credit, amount, currency, status, created_at, updated_at)
             VALUES (?1, ?2, 'change', ?3, 0, ?4, ?5, 'completed', ?6, ?6)",
            params![id, user_id, plan, amount, currency, now()],
        )
        .map_err(err)?;
        return Ok(format!("{id}: charged for the change to {plan}"));
    }
    if found.is_none() {
        // A renewal: kept among the purchases too.
        tx.execute(
            "INSERT OR IGNORE INTO billing_purchases
                 (transaction_id, user_id, kind, item, credit, amount, currency, status, created_at, updated_at)
             VALUES (?1, ?2, 'renewal', ?3, ?4, ?5, ?6, 'completed', ?7, ?7)",
            params![id, user_id, plan, monthly, amount, currency, now()],
        )
        .map_err(err)?;
    }
    let period_start = text(data, "/billing_period/starts_at");
    let period_end = text(data, "/billing_period/ends_at");
    let known: Option<(String, String, String)> = tx
        .query_row(
            "SELECT status, occurred_at, credited_period FROM paddle_subscriptions WHERE subscription_id = ?1",
            params![subscription_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(err)?;
    // A late payment of a subscription that has since ended does not bring it back.
    if let Some((status, occurred, _)) = &known {
        if status == "canceled" && occurred.as_str() > event.occurred_at.as_str() {
            return Ok(format!(
                "{id}: {subscription_id} was canceled after this payment"
            ));
        }
    }
    if known
        .as_ref()
        .is_some_and(|k| !period_start.is_empty() && k.2 == period_start)
    {
        return Ok(format!(
            "{id}: the plan credit of this period was already given"
        ));
    }
    tx.execute(
        "INSERT INTO paddle_subscriptions
             (subscription_id, user_id, plan, status, period_starts_at, period_ends_at, credited_period, credited_plan)
         VALUES (?1, ?2, ?3, 'active', ?4, ?5, ?4, ?3)
         ON CONFLICT(subscription_id) DO UPDATE SET
             plan = ?3, status = 'active', period_starts_at = ?4, period_ends_at = ?5,
             credited_period = ?4, credited_plan = ?3",
        params![subscription_id, user_id, plan, period_start, period_end],
    )
    .map_err(err)?;
    put_on_plan(tx, &user_id, &plan, login)?;
    // Less what a cheaper plan could not take back earlier (`plan_owed`).
    let owed = plan_owed(tx, &user_id)?;
    let credit = (monthly - owed).max(0);
    if owed > 0 {
        set_plan_owed(tx, &user_id, (owed - monthly).max(0))?;
    }
    super::metering::set_plan_credit(
        tx,
        &user_id,
        credit,
        &format!("{plan} from {period_start} ({id})"),
    )?;
    Ok(format!(
        "{plan}: plan credit set to {} until {period_end}",
        super::metering::format_usd(credit)
    ))
}

/// A refund or chargeback (`adjustment.created`, or `.updated` when Paddle approves one
/// it held). Once approved, the credit the purchase gave is taken back, once, in the
/// share of the purchase's amount it returns: from bought credit for a pack (which may
/// go below zero), from plan credit for a subscription payment (down to zero). A
/// chargeback is also reported, for an administrator to look at the account.
fn adjustment(tx: &Connection, event: &Event) -> Result<String, String> {
    let data = &event.data;
    let id = text(data, "/id");
    let action = text(data, "/action");
    let status = text(data, "/status");
    let txn = text(data, "/transaction_id");
    // A chargeback warning is refunded by Paddle at once, like a chargeback.
    let chargeback = matches!(action, "chargeback" | "chargeback_warning");
    if !chargeback && action != "refund" {
        if action.starts_with("chargeback") {
            crate::report_server_error(
                "billing",
                &format!("Paddle sent {action} {id} for {txn}"),
                &event.kind,
            );
        }
        return Ok(format!("{id}: {action}, not acted on"));
    }
    if status != "approved" {
        return Ok(format!(
            "{id}: {action} is {status}; acted on once approved"
        ));
    }
    let purchase: Option<(String, String, String, i64, String)> = tx
        .query_row(
            "SELECT user_id, kind, item, credit, amount FROM billing_purchases WHERE transaction_id = ?1",
            params![txn],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .map_err(err)?;
    let Some((user_id, kind, item, credit, paid)) = purchase else {
        crate::report_server_error(
            "billing",
            &format!(
                "Paddle approved {action} {id} for {txn}, which is not a purchase of this server"
            ),
            &event.kind,
        );
        return Ok(format!("{id}: {txn} is not a purchase of this server"));
    };
    let returned = text(data, "/totals/total");
    // The share of the purchase returned: all of it unless both amounts say otherwise.
    let take = match (returned.parse::<i128>(), paid.parse::<i128>()) {
        (Ok(r), Ok(p)) if text(data, "/type") == "partial" && p > 0 => {
            (credit as i128 * r.clamp(0, p) / p) as i64
        }
        _ => credit,
    };
    // Never more, over all its adjustments, than the purchase gave: a warning can be
    // followed by the chargeback itself, or a partial refund by a chargeback.
    let taken_before: i64 = tx
        .query_row(
            "SELECT COALESCE(SUM(credit_taken), 0) FROM billing_adjustments
             WHERE transaction_id = ?1 AND adjustment_id != ?2",
            params![txn, id],
            |r| r.get(0),
        )
        .map_err(err)?;
    let take = take.min((credit - taken_before).max(0));
    let added = tx
        .execute(
            "INSERT OR IGNORE INTO billing_adjustments
                 (adjustment_id, transaction_id, user_id, action, amount, credit_taken, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, txn, user_id, action, returned, take, now()],
        )
        .map_err(err)?;
    if added == 0 {
        return Ok(format!("{id}: already taken back"));
    }
    let note = format!("{action} of {item} ({txn})");
    match kind.as_str() {
        "pack" => {
            super::metering::credit_in(tx, &user_id, -take, &note)?;
        }
        _ => {
            let plan_credit: i64 = tx
                .query_row(
                    "SELECT COALESCE((SELECT plan_balance FROM model_credit WHERE user_id = ?1), 0)",
                    params![user_id],
                    |r| r.get(0),
                )
                .map_err(err)?;
            super::metering::set_plan_credit(tx, &user_id, (plan_credit - take).max(0), &note)?;
        }
    }
    let marked = if chargeback {
        "chargeback"
    } else if taken_before + take < credit {
        "partly refunded"
    } else {
        "refunded"
    };
    tx.execute(
        "UPDATE billing_purchases SET status = ?2, updated_at = ?3 WHERE transaction_id = ?1",
        params![txn, marked, now()],
    )
    .map_err(err)?;
    if chargeback {
        let email: String = tx
            .query_row(
                "SELECT email FROM users WHERE id = ?1",
                params![user_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?
            .unwrap_or_else(|| user_id.clone());
        crate::report_server_error(
            "billing",
            &format!(
                "{action} {id} on {txn} by {email}: its credit was taken back; look at the account"
            ),
            &event.kind,
        );
    }
    Ok(format!(
        "{id}: {action}, took back {}",
        super::metering::format_usd(take)
    ))
}

/// What moving from the plan `old` to one with `new_monthly` credit changes the plan
/// credit by, for the part of the period `[starts, ends)` left at `at`: the difference
/// in monthly credit times the share of the period left, as Paddle prorates the price.
/// Below zero for a cheaper plan. A plan taken off sale since counts as no credit.
fn prorate_change(
    tx: &Connection,
    old: &str,
    new_monthly: i64,
    starts: &str,
    ends: &str,
    at: &str,
) -> Result<i64, String> {
    let old_monthly: i64 = tx
        .query_row(
            "SELECT monthly_credit FROM billing_plans WHERE key = ?1",
            params![old],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?
        .unwrap_or(0);
    let (Some(s), Some(e), Some(t)) = (
        paddle::unix_time(starts),
        paddle::unix_time(ends),
        paddle::unix_time(at),
    ) else {
        return Ok(0);
    };
    if e <= s {
        return Ok(0);
    }
    let left = (e - t).clamp(0, e - s) as i128;
    Ok(((new_monthly - old_monthly) as i128 * left / (e - s) as i128) as i64)
}

/// A subscription was made or changed (`subscription.created`, `.updated`, `.canceled`,
/// `.past_due`, …; each carries the subscription as it is now). Kept unless an event
/// that happened later was applied already. Active, it keeps its subscriber on its plan;
/// past due, paused or canceled, the subscriber is back on pay as you go at once.
/// Credit comes only with a payment (`transaction_completed`).
fn subscription_changed(tx: &Connection, event: &Event) -> Result<String, String> {
    let data = &event.data;
    let id = text(data, "/id");
    if id.is_empty() {
        return Ok("a subscription without an id".into());
    }
    let Some(user_id) = subscriber(
        tx,
        id,
        text(data, "/custom_data/user_id"),
        text(data, "/customer_id"),
    )?
    else {
        crate::report_server_error(
            "billing",
            &format!(
                "Paddle sent {} for {id}, whose account is unknown",
                event.kind
            ),
            &event.kind,
        );
        return Ok(format!("the account of {id} is unknown"));
    };
    let last: Option<(String, String, String)> = tx
        .query_row(
            "SELECT occurred_at, credited_period, credited_plan FROM paddle_subscriptions WHERE subscription_id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(err)?;
    if last
        .as_ref()
        .is_some_and(|l| l.0.as_str() > event.occurred_at.as_str())
    {
        return Ok(format!("{id}: a later change was applied already"));
    }
    let (credited_period, credited_plan) = last.map(|l| (l.1, l.2)).unwrap_or_default();
    let status = text(data, "/status");
    let plan = plan_of_items(tx, &data["items"])?;
    let plan_key = plan.as_ref().map_or("", |p| p.0.as_str());
    tx.execute(
        "INSERT INTO paddle_subscriptions
             (subscription_id, user_id, plan, status, period_starts_at, period_ends_at, scheduled_change, occurred_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(subscription_id) DO UPDATE SET
             plan = CASE WHEN ?3 = '' THEN plan ELSE ?3 END, status = ?4,
             period_starts_at = ?5, period_ends_at = ?6, scheduled_change = ?7, occurred_at = ?8",
        params![
            id,
            user_id,
            plan_key,
            status,
            text(data, "/current_billing_period/starts_at"),
            text(data, "/current_billing_period/ends_at"),
            text(data, "/scheduled_change/action"),
            event.occurred_at
        ],
    )
    .map_err(err)?;
    match status {
        "active" | "trialing" => match plan {
            Some((key, login, monthly)) => {
                put_on_plan(tx, &user_id, &key, login)?;
                let start = text(data, "/current_billing_period/starts_at");
                if credited_plan.is_empty() || credited_plan == key || credited_period != start {
                    return Ok(format!("{id} is {status}, on {key}"));
                }
                // The plan changed in a period whose credit was given for the old one.
                let prorated = prorate_change(
                    tx,
                    &credited_plan,
                    monthly,
                    start,
                    text(data, "/current_billing_period/ends_at"),
                    &event.occurred_at,
                )?;
                let (now_credit,): (i64,) = tx
                    .query_row(
                        "SELECT COALESCE((SELECT plan_balance FROM model_credit WHERE user_id = ?1), 0)",
                        params![user_id],
                        |r| Ok((r.get(0)?,)),
                    )
                    .map_err(err)?;
                // What a cheaper plan cannot take back, because it was spent, is owed: a
                // dearer plan pays that off before it adds anything.
                let total = now_credit - plan_owed(tx, &user_id)? + prorated;
                let credit = total.max(0);
                set_plan_owed(tx, &user_id, (-total).max(0))?;
                super::metering::set_plan_credit(
                    tx,
                    &user_id,
                    credit,
                    &format!("{credited_plan} to {key} for the rest of the period ({id})"),
                )?;
                tx.execute(
                    "UPDATE paddle_subscriptions SET credited_plan = ?2 WHERE subscription_id = ?1",
                    params![id, key],
                )
                .map_err(err)?;
                Ok(format!(
                    "{id} changed from {credited_plan} to {key}: plan credit {}",
                    super::metering::format_usd(credit)
                ))
            }
            None => Ok(format!("{id} is {status}, for no plan on sale")),
        },
        "past_due" | "paused" | "canceled" => {
            drop_to_payg(tx, &user_id, &format!("subscription {status} ({id})"))?;
            Ok(format!("{id} is {status}: back on pay as you go"))
        }
        other => Ok(format!("{id} is {other}, not acted on")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Allow;
    use hmac::{Hmac, Mac};

    const SECRET: &str = "pdl_ntfset_01test";

    fn auth() -> Auth {
        Auth::in_memory(vec![], "http://localhost", Allow::parse("*"))
    }

    fn signed(body: &str, ts: i64) -> String {
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
        mac.update(format!("{ts}:{body}").as_bytes());
        let hex: String = mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        format!("ts={ts};h1={hex}")
    }

    fn sandbox(auth: &Auth) {
        for (s, v) in [
            (PaddleSetting::Environment, "sandbox"),
            (PaddleSetting::ApiKey, "pdl_sdbx_apikey_01abc"),
            (PaddleSetting::WebhookSecret, SECRET),
            (PaddleSetting::ClientToken, "test_0123"),
            (PaddleSetting::CheckoutUrl, "https://store.tinker.click/pay"),
        ] {
            auth.set_paddle_setting(s, v).unwrap();
        }
    }

    const EVENT: &str = r#"{"event_id":"evt_01","event_type":"transaction.completed","occurred_at":"2026-11-12T10:00:00.000000Z","data":{"id":"txn_01"}}"#;

    #[test]
    fn settings_are_kept_with_the_secrets_sealed() {
        let a = auth();
        assert_eq!(
            a.paddle_config().unwrap().problems(),
            vec!["the environment is not set (sandbox or live)".to_string()]
        );
        sandbox(&a);
        let c = a.paddle_config().unwrap();
        assert!(c.ready(), "{:?}", c.problems());
        assert_eq!(c.api_key, "pdl_sdbx_apikey_01abc");
        let stored: String =
            a.db.lock()
                .unwrap()
                .query_row(
                    "SELECT value FROM server_settings WHERE key = 'paddle.api-key'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
        assert!(!stored.contains("apikey"), "the key is stored sealed");
        let shown = a.paddle_settings_shown().unwrap();
        let key = shown.iter().find(|s| s.key == "api-key").unwrap();
        assert_eq!(key.value, "…1abc");
        a.set_paddle_setting(PaddleSetting::ApiKey, "").unwrap();
        assert_eq!(
            a.paddle_config().unwrap().problems(),
            vec!["the api-key is not set".to_string()]
        );
    }

    #[test]
    fn bad_values_and_mixed_accounts_are_caught() {
        let a = auth();
        assert!(a
            .set_paddle_setting(PaddleSetting::Environment, "prod")
            .is_err());
        assert!(a
            .set_paddle_setting(PaddleSetting::WebhookSecret, "whsec_1")
            .is_err());
        assert!(a
            .set_paddle_setting(PaddleSetting::CheckoutUrl, "store.tinker.click/pay")
            .is_err());
        sandbox(&a);
        a.set_paddle_setting(PaddleSetting::Environment, "live")
            .unwrap();
        let problems = a.paddle_config().unwrap().problems();
        assert_eq!(
            problems,
            vec![
                "the api-key is not a live key".to_string(),
                "the client-token is not a live token".to_string()
            ]
        );
    }

    #[test]
    fn a_webhook_is_kept_once() {
        let a = auth();
        sandbox(&a);
        let now = 1_800_000_000;
        let taken = a
            .take_paddle_webhook(&signed(EVENT, now), EVENT.as_bytes(), now)
            .unwrap();
        let Webhook::Taken(event) = taken else {
            panic!("not taken")
        };
        assert_eq!(event.id, "evt_01");
        // Not applied yet (applying failed, say): the next delivery is taken again.
        assert!(matches!(
            a.take_paddle_webhook(&signed(EVENT, now + 60), EVENT.as_bytes(), now + 60),
            Ok(Webhook::Taken(_))
        ));
        assert_eq!(
            a.paddle_event("evt_01").unwrap(),
            Some(("transaction.completed".into(), String::new(), false))
        );
        a.mark_paddle_event("evt_01", "credited").unwrap();
        assert_eq!(
            a.take_paddle_webhook(&signed(EVENT, now + 120), EVENT.as_bytes(), now + 120),
            Ok(Webhook::Repeated)
        );
        assert_eq!(
            a.paddle_event("evt_01").unwrap(),
            Some(("transaction.completed".into(), "credited".into(), true))
        );
    }

    fn account(a: &Auth, name: &str) -> String {
        a.session_for(&crate::Profile {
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

    fn balance(a: &Auth, name: &str) -> i64 {
        a.model_balances(Some(&format!("{name}@x.com"))).unwrap()[0].1
    }

    fn completed(event: &str, txn: &str) -> Event {
        Event {
            id: event.into(),
            kind: "transaction.completed".into(),
            occurred_at: "2026-11-12T10:00:00Z".into(),
            data: serde_json::json!({ "id": txn, "status": "completed", "currency_code": "USD",
                                      "items": [{ "price": { "id": "pri_10" }, "quantity": 1 }],
                                      "details": { "totals": { "grand_total": "1000" } } }),
        }
    }

    fn keep(a: &Auth, e: &Event) {
        a.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO paddle_events (event_id, kind, occurred_at, received_at, payload) VALUES (?1, ?2, '', 0, '')",
                params![e.id, e.kind],
            )
            .unwrap();
    }

    #[test]
    fn packs_are_put_on_sale_changed_and_taken_off() {
        let a = auth();
        let pack = |key: &str, price: &str, credit: i64| Pack {
            key: key.into(),
            name: String::new(),
            price_id: price.into(),
            credit,
            sort: 0,
        };
        a.set_billing_pack(&pack("usd-20", "pri_20", 20_000_000))
            .unwrap();
        a.set_billing_pack(&pack("usd-10", "pri_10", 10_000_000))
            .unwrap();
        assert!(a.set_billing_pack(&pack("usd 5", "pri_5", 1)).is_err());
        assert!(a.set_billing_pack(&pack("usd-5", "price_5", 1)).is_err());
        assert!(a.set_billing_pack(&pack("usd-5", "pri_5", 0)).is_err());
        let keys: Vec<String> = a
            .billing_packs()
            .unwrap()
            .into_iter()
            .map(|p| p.key)
            .collect();
        assert_eq!(keys, ["usd-10", "usd-20"]);
        assert_eq!(a.billing_pack("usd-10").unwrap().unwrap().name, "usd-10");
        a.set_billing_pack(&pack("usd-10", "pri_10b", 11_000_000))
            .unwrap();
        assert_eq!(
            a.billing_pack("usd-10").unwrap().unwrap().credit,
            11_000_000
        );
        a.remove_billing_pack("usd-10").unwrap();
        assert!(a.remove_billing_pack("usd-10").is_err());
        assert_eq!(a.billing_packs().unwrap().len(), 1);
    }

    #[test]
    fn a_billing_link_works_once_and_becomes_a_session() {
        let a = auth();
        let id = account(&a, "ann");
        let link = a.new_billing_link(&id).unwrap();
        assert_eq!(
            a.billing_session_user(&link),
            None,
            "a link is not a session"
        );
        let session = a.open_billing_link(&link).unwrap().expect("the link works");
        assert_eq!(a.open_billing_link(&link).unwrap(), None, "only once");
        assert_eq!(a.billing_session_user(&session).unwrap().id, id);
        assert_eq!(
            a.open_billing_link(&session).unwrap(),
            None,
            "a session is not a link"
        );
        assert_eq!(a.open_billing_link("nonsense").unwrap(), None);
        a.db.lock()
            .unwrap()
            .execute("UPDATE billing_links SET expires_at = 0", [])
            .unwrap();
        assert_eq!(a.billing_session_user(&session), None, "sessions end");
    }

    #[test]
    fn a_paid_pack_is_credited_once() {
        let a = auth();
        let id = account(&a, "ann");
        let before = balance(&a, "ann");
        a.record_purchase("txn_01", &id, "pack", "usd-10", "pri_10", 10_000_000)
            .unwrap();
        assert_eq!(a.purchases(None).unwrap()[0].status, "open");
        let first = completed("evt_01", "txn_01");
        keep(&a, &first);
        let outcome = a.apply_paddle_event(&first).unwrap();
        assert!(outcome.starts_with("credited $10.00"), "{outcome}");
        assert_eq!(balance(&a, "ann"), before + 10_000_000);
        // The same event again, and another event about the same transaction.
        assert_eq!(a.apply_paddle_event(&first).unwrap(), "already applied");
        let second = completed("evt_02", "txn_01");
        keep(&a, &second);
        assert!(a
            .apply_paddle_event(&second)
            .unwrap()
            .contains("already credited"));
        assert_eq!(balance(&a, "ann"), before + 10_000_000);
        let p = &a.purchases(Some("ann@x.com")).unwrap()[0];
        assert_eq!(
            (p.status.as_str(), p.amount.as_str(), p.currency.as_str()),
            ("completed", "1000", "USD")
        );
        assert_eq!(a.paddle_event("evt_01").unwrap().unwrap().2, true);
    }

    #[test]
    fn a_pack_gives_the_credit_of_what_was_paid_for_not_of_what_was_asked() {
        let a = auth();
        let id = account(&a, "ann");
        let before = balance(&a, "ann");
        for (key, price, credit) in [
            ("usd-10", "pri_10", 10_000_000),
            ("usd-100", "pri_100", 100_000_000),
        ] {
            a.set_billing_pack(&Pack {
                key: key.into(),
                name: String::new(),
                price_id: price.into(),
                credit,
                sort: 0,
            })
            .unwrap();
        }
        let buy = |txn: &str| {
            a.record_purchase(txn, &id, "pack", "usd-100", "pri_100", 100_000_000)
                .unwrap()
        };
        let pay = |event: &str, txn: &str, items: serde_json::Value| {
            let mut e = completed(event, txn);
            e.data["items"] = items;
            keep(&a, &e);
            a.apply_paddle_event(&e).unwrap()
        };
        let one = |price: &str| serde_json::json!([{ "price": { "id": price }, "quantity": 1 }]);
        // The $100 pack was asked for; in the checkout its items became the $10 pack.
        buy("txn_1");
        let swapped = pay("evt_1", "txn_1", one("pri_10"));
        assert!(swapped.starts_with("credited $10.00"), "{swapped}");
        assert_eq!(balance(&a, "ann"), before + 10_000_000);
        let kept = a.purchases(None).unwrap();
        let kept = kept.iter().find(|p| p.transaction_id == "txn_1").unwrap();
        assert_eq!(kept.credit, 10_000_000);
        // Something that is no pack, or nothing at all: no credit.
        buy("txn_2");
        let other = pay("evt_2", "txn_2", one("pri_sticker"));
        assert!(other.contains("no credit"), "{other}");
        buy("txn_3");
        assert!(pay("evt_3", "txn_3", serde_json::json!([])).contains("no credit"));
        assert_eq!(balance(&a, "ann"), before + 10_000_000);
        // What was asked for, paid: its credit, also when the pack was taken off sale meanwhile.
        buy("txn_4");
        a.remove_billing_pack("usd-100").unwrap();
        pay("evt_4", "txn_4", one("pri_100"));
        assert_eq!(balance(&a, "ann"), before + 110_000_000);
    }

    #[test]
    fn a_transaction_the_server_did_not_make_changes_nothing() {
        let a = auth();
        account(&a, "ann");
        let before = balance(&a, "ann");
        let e = completed("evt_01", "txn_unknown");
        keep(&a, &e);
        assert!(a.apply_paddle_event(&e).unwrap().contains("not a purchase"));
        let other = Event {
            kind: "customer.created".into(),
            id: "evt_02".into(),
            ..e
        };
        keep(&a, &other);
        assert_eq!(a.apply_paddle_event(&other).unwrap(), "not acted on");
        assert_eq!(balance(&a, "ann"), before);
    }

    const PLUS_LOGIN: i64 = 7;

    /// A model login `plus-login` and the plan `plus` ($30 a month) that gives it.
    fn plus(a: &Auth) {
        a.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO model_logins (id, name, provider, created_at) VALUES (?1, 'plus-login', 'anthropic', 0)",
                params![PLUS_LOGIN],
            )
            .unwrap();
        a.set_billing_plan(&Plan {
            key: "plus".into(),
            name: "Plus".into(),
            price_id: "pri_plus".into(),
            model_login: "plus-login".into(),
            monthly_credit: 30_000_000,
            sort: 0,
        })
        .unwrap();
    }

    /// Paddle's event that a subscription transaction was paid, for a period starting on `day`.
    fn paid(event: &str, txn: &str, day: u32, occurred: &str) -> Event {
        Event {
            id: event.into(),
            kind: "transaction.completed".into(),
            occurred_at: occurred.into(),
            data: serde_json::json!({
                "id": txn, "status": "completed", "subscription_id": "sub_1", "customer_id": "ctm_1",
                "origin": "subscription_recurring",
                "currency_code": "USD", "details": { "totals": { "grand_total": "3000" } },
                "items": [{ "price": { "id": "pri_plus" }, "quantity": 1 }],
                "billing_period": { "starts_at": format!("2026-{day:02}-01T00:00:00Z"),
                                    "ends_at": format!("2026-{:02}-01T00:00:00Z", day + 1) },
            }),
        }
    }

    fn changed(event: &str, kind: &str, status: &str, occurred: &str) -> Event {
        Event {
            id: event.into(),
            kind: kind.into(),
            occurred_at: occurred.into(),
            data: serde_json::json!({
                "id": "sub_1", "status": status, "customer_id": "ctm_1",
                "items": [{ "price": { "id": "pri_plus" }, "quantity": 1 }],
                "current_billing_period": { "starts_at": "2026-02-01T00:00:00Z", "ends_at": "2026-03-01T00:00:00Z" },
                "scheduled_change": null,
            }),
        }
    }

    fn apply(a: &Auth, e: &Event) -> String {
        keep(a, e);
        a.apply_paddle_event(e).unwrap()
    }

    fn login_of(a: &Auth, id: &str) -> Option<i64> {
        a.db.lock()
            .unwrap()
            .query_row(
                "SELECT model_login_id FROM users WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .unwrap()
    }

    #[test]
    fn plan_credit_is_spent_before_bought_credit() {
        let a = auth();
        let id = account(&a, "ann");
        a.set_model_price(&crate::auth::metering::Price {
            model: "m".into(),
            input: 1_000_000,
            output: 0,
            ..Default::default()
        })
        .unwrap();
        a.add_model_credit("ann@x.com", 10_000_000, "bought")
            .unwrap();
        let (_, start) = a.credit_of(&id).unwrap();
        {
            let db = a.db.lock().unwrap();
            crate::auth::metering::set_plan_credit(&db, &id, 5_000_000, "plan").unwrap();
        }
        let spend = |dollars: u64| {
            let call = a
                .begin_model_call(&id, "l", "anthropic", "m", dollars * 1_000_000, 0)
                .unwrap();
            let tokens = crate::auth::metering::Tokens {
                input: dollars * 1_000_000,
                ..Default::default()
            };
            a.finish_model_call(call, tokens, true, "").unwrap();
        };
        spend(3);
        assert_eq!(a.credit_of(&id).unwrap(), (2_000_000, start));
        spend(4);
        assert_eq!(a.credit_of(&id).unwrap(), (0, start - 2_000_000));
    }

    #[test]
    fn a_subscription_gives_its_plan_and_resets_its_credit_each_period() {
        let a = auth();
        plus(&a);
        let id = account(&a, "ann");
        let (_, bought) = a.credit_of(&id).unwrap();
        a.record_purchase("txn_s1", &id, "subscription", "plus", "pri_plus", 30_000_000)
            .unwrap();
        let first = apply(&a, &paid("evt_1", "txn_s1", 1, "2026-01-01T00:00:01Z"));
        assert!(
            first.starts_with("plus: plan credit set to $30.00"),
            "{first}"
        );
        assert_eq!(a.plan_of(&id).unwrap(), "plus");
        assert_eq!(login_of(&a, &id), Some(PLUS_LOGIN));
        assert_eq!(a.credit_of(&id).unwrap(), (30_000_000, bought));
        apply(
            &a,
            &changed(
                "evt_2",
                "subscription.created",
                "active",
                "2026-01-01T00:00:00Z",
            ),
        );
        let s = a.subscription_of(&id).unwrap().unwrap();
        assert_eq!((s.plan.as_str(), s.status.as_str()), ("plus", "active"));

        // Some is spent; the renewal sets the plan credit anew, not on top.
        {
            let db = a.db.lock().unwrap();
            crate::auth::metering::set_plan_credit(&db, &id, 12_000_000, "spent").unwrap();
        }
        let renewal = apply(&a, &paid("evt_3", "txn_s2", 2, "2026-02-01T00:00:01Z"));
        assert!(
            renewal.starts_with("plus: plan credit set to $30.00"),
            "{renewal}"
        );
        assert_eq!(a.credit_of(&id).unwrap(), (30_000_000, bought));
        let kinds: Vec<String> = a
            .purchases(None)
            .unwrap()
            .into_iter()
            .map(|p| p.kind)
            .collect();
        assert!(kinds.contains(&"renewal".to_string()), "{kinds:?}");
        // Another event about the same period's payment changes nothing.
        {
            let db = a.db.lock().unwrap();
            crate::auth::metering::set_plan_credit(&db, &id, 1_000_000, "spent").unwrap();
        }
        assert!(apply(&a, &paid("evt_4", "txn_s2", 2, "2026-02-01T00:00:02Z")).contains("already"));
        assert_eq!(a.credit_of(&id).unwrap().0, 1_000_000);
    }

    #[test]
    fn updating_the_card_or_a_one_off_charge_gives_no_plan_credit() {
        let a = auth();
        let id = on_plus_for_february(&a);
        {
            let db = a.db.lock().unwrap();
            crate::auth::metering::set_plan_credit(&db, &id, 4_000_000, "spent").unwrap();
        }
        let before = a.purchases(None).unwrap().len();
        // As Paddle sends it: zero, for a "period" that starts and ends now.
        let mut card = paid("evt_card", "txn_card", 2, "2026-02-10T00:00:00Z");
        card.data["origin"] = "subscription_payment_method_change".into();
        card.data["details"]["totals"]["grand_total"] = "0".into();
        card.data["billing_period"] = serde_json::json!({
            "starts_at": "2026-02-10T00:00:00Z", "ends_at": "2026-02-10T00:00:00Z" });
        assert!(apply(&a, &card).contains("gives no credit"));
        let mut charge = paid("evt_charge", "txn_charge", 2, "2026-02-11T00:00:00Z");
        charge.data["origin"] = "subscription_charge".into();
        assert!(apply(&a, &charge).contains("gives no credit"));
        assert_eq!(a.credit_of(&id).unwrap().0, 4_000_000);
        assert_eq!(
            a.purchases(None).unwrap().len(),
            before,
            "no renewal is made up"
        );
        let s = a.subscription_of(&id).unwrap().unwrap();
        assert_eq!(
            s.period_ends_at, "2026-03-01T00:00:00Z",
            "the period is left alone"
        );
    }

    #[test]
    fn a_failed_renewal_or_a_cancellation_drops_to_pay_as_you_go() {
        let a = auth();
        plus(&a);
        let id = account(&a, "ann");
        let (_, bought) = a.credit_of(&id).unwrap();
        a.record_purchase("txn_s1", &id, "subscription", "plus", "pri_plus", 30_000_000)
            .unwrap();
        apply(&a, &paid("evt_1", "txn_s1", 1, "2026-01-01T00:00:01Z"));
        let due = apply(
            &a,
            &changed(
                "evt_2",
                "subscription.past_due",
                "past_due",
                "2026-02-01T00:00:05Z",
            ),
        );
        assert!(due.contains("back on pay as you go"), "{due}");
        assert_eq!(a.plan_of(&id).unwrap(), PAYG);
        assert_eq!(login_of(&a, &id), None);
        assert_eq!(
            a.credit_of(&id).unwrap(),
            (0, bought),
            "bought credit stays"
        );
        // An older change arriving late does not undo it.
        assert!(apply(
            &a,
            &changed(
                "evt_3",
                "subscription.updated",
                "active",
                "2026-01-15T00:00:00Z"
            )
        )
        .contains("later change"));
        assert_eq!(a.plan_of(&id).unwrap(), PAYG);
        // The retried payment goes through: back on the plan, with its credit.
        apply(&a, &paid("evt_4", "txn_s2", 2, "2026-02-03T00:00:00Z"));
        assert_eq!(a.plan_of(&id).unwrap(), "plus");
        assert_eq!(a.credit_of(&id).unwrap().0, 30_000_000);
        // Canceled: back to pay as you go, and a late payment does not bring it back.
        apply(
            &a,
            &changed(
                "evt_5",
                "subscription.canceled",
                "canceled",
                "2026-03-01T00:00:00Z",
            ),
        );
        assert_eq!(a.plan_of(&id).unwrap(), PAYG);
        assert!(!a.subscription_of(&id).unwrap().unwrap().standing());
        assert!(
            apply(&a, &paid("evt_6", "txn_s3", 3, "2026-02-28T00:00:00Z")).contains("canceled")
        );
        assert_eq!(a.plan_of(&id).unwrap(), PAYG);
    }

    #[test]
    fn a_model_login_given_by_hand_survives_the_end_of_a_subscription_it_never_had() {
        let a = auth();
        plus(&a);
        let id = account(&a, "ann");
        a.db.lock()
            .unwrap()
            .execute(
                "UPDATE users SET model_login_id = ?2 WHERE id = ?1",
                params![id, PLUS_LOGIN],
            )
            .unwrap();
        a.save_paddle_customer(&id, "ctm_1").unwrap();
        apply(
            &a,
            &changed(
                "evt_1",
                "subscription.canceled",
                "canceled",
                "2026-03-01T00:00:00Z",
            ),
        );
        assert_eq!(login_of(&a, &id), Some(PLUS_LOGIN));
    }

    /// `plus` ($30) and `pro` ($60) on sale, and ann on plus, paid for February.
    fn on_plus_for_february(a: &Auth) -> String {
        plus(a);
        a.set_billing_plan(&Plan {
            key: "pro".into(),
            name: "Pro".into(),
            price_id: "pri_pro".into(),
            model_login: String::new(),
            monthly_credit: 60_000_000,
            sort: 0,
        })
        .unwrap();
        let id = account(a, "ann");
        a.record_purchase("txn_s1", &id, "subscription", "plus", "pri_plus", 30_000_000)
            .unwrap();
        apply(a, &paid("evt_paid", "txn_s1", 2, "2026-02-01T00:00:01Z"));
        id
    }

    /// The subscription, active on `price` in February, as of `occurred`.
    fn now_on(event: &str, price: &str, occurred: &str) -> Event {
        let mut e = changed(event, "subscription.updated", "active", occurred);
        e.data["items"] = serde_json::json!([{ "price": { "id": price }, "quantity": 1 }]);
        e
    }

    #[test]
    fn a_change_of_plan_in_the_period_prorates_the_plan_credit() {
        let a = auth();
        let id = on_plus_for_february(&a);
        {
            let db = a.db.lock().unwrap();
            crate::auth::metering::set_plan_credit(&db, &id, 20_000_000, "spent").unwrap();
        }
        // Halfway through February (28 days): half of the $30 difference is added.
        let up = apply(&a, &now_on("evt_up", "pri_pro", "2026-02-15T00:00:00Z"));
        assert!(up.contains("from plus to pro"), "{up}");
        assert_eq!(a.credit_of(&id).unwrap().0, 35_000_000);
        assert_eq!(a.plan_of(&id).unwrap(), "pro");
        // The charge for it is a purchase, and gives nothing by itself.
        let mut charge = paid("evt_charge", "txn_up", 2, "2026-02-15T00:00:01Z");
        charge.data["origin"] = "subscription_update".into();
        charge.data["items"] = serde_json::json!([{ "price": { "id": "pri_pro" }, "quantity": 1 }]);
        assert!(apply(&a, &charge).contains("charged for the change to pro"));
        assert_eq!(a.credit_of(&id).unwrap().0, 35_000_000);
        assert!(a
            .purchases(None)
            .unwrap()
            .iter()
            .any(|p| p.kind == "change"));
        // Another event saying the same changes nothing.
        apply(&a, &now_on("evt_up2", "pri_pro", "2026-02-15T00:00:02Z"));
        assert_eq!(a.credit_of(&id).unwrap().0, 35_000_000);
        // Back down with a quarter of the month left: a quarter of the difference goes.
        apply(&a, &now_on("evt_down", "pri_plus", "2026-02-22T00:00:00Z"));
        assert_eq!(a.credit_of(&id).unwrap().0, 27_500_000);
        assert_eq!(a.plan_of(&id).unwrap(), "plus");
        // The next renewal sets the credit of the plan, as always.
        apply(&a, &paid("evt_march", "txn_s2", 3, "2026-03-01T00:00:01Z"));
        assert_eq!(a.credit_of(&id).unwrap().0, 30_000_000);
    }

    #[test]
    fn moving_up_spending_and_moving_down_again_gives_no_credit_for_nothing() {
        let a = auth();
        let id = on_plus_for_february(&a);
        let spend_all = || {
            let db = a.db.lock().unwrap();
            crate::auth::metering::set_plan_credit(&db, &id, 0, "spent").unwrap();
        };
        let credit = || a.credit_of(&id).unwrap().0;
        // Up at the start of the period (Paddle charges $30), all $60 spent, down again
        // a moment later (Paddle gives the $30 back): nothing is left to take.
        apply(&a, &now_on("evt_up", "pri_pro", "2026-02-01T00:00:02Z"));
        assert_eq!(credit() / 1_000_000, 59);
        spend_all();
        apply(&a, &now_on("evt_down", "pri_plus", "2026-02-01T00:00:03Z"));
        assert_eq!(credit(), 0);
        // Up again: the $30 it would add pays for what could not be taken.
        apply(&a, &now_on("evt_up2", "pri_pro", "2026-02-01T00:00:04Z"));
        assert!(credit() < 100, "{}", credit());
        spend_all();
        apply(&a, &now_on("evt_down2", "pri_plus", "2026-02-01T00:00:05Z"));
        assert_eq!(credit(), 0);
        // What is still owed comes out of the next period's credit, once.
        apply(&a, &paid("evt_march", "txn_s2", 3, "2026-03-01T00:00:01Z"));
        assert!(credit() < 100, "{}", credit());
        apply(&a, &paid("evt_april", "txn_s3", 4, "2026-04-01T00:00:01Z"));
        assert_eq!(credit(), 30_000_000);
    }

    fn adjusted(
        event: &str,
        kind: &str,
        action: &str,
        status: &str,
        txn: &str,
        part: Option<&str>,
    ) -> Event {
        Event {
            id: event.into(),
            kind: kind.into(),
            occurred_at: "2026-02-10T00:00:00Z".into(),
            data: serde_json::json!({
                "id": "adj_1", "action": action, "status": status, "transaction_id": txn,
                "type": if part.is_some() { "partial" } else { "full" },
                "totals": { "total": part.unwrap_or("0") },
            }),
        }
    }

    #[test]
    fn an_approved_refund_takes_back_the_credit_once() {
        let a = auth();
        let id = account(&a, "ann");
        let (_, start) = a.credit_of(&id).unwrap();
        a.record_purchase("txn_p", &id, "pack", "usd-10", "pri_10", 10_000_000)
            .unwrap();
        apply(&a, &completed("evt_p", "txn_p"));
        assert_eq!(a.credit_of(&id).unwrap().1, start + 10_000_000);
        // Asked for: nothing until Paddle approves it.
        let held = apply(
            &a,
            &adjusted(
                "evt_a1",
                "adjustment.created",
                "refund",
                "pending_approval",
                "txn_p",
                None,
            ),
        );
        assert!(held.contains("once approved"), "{held}");
        assert_eq!(a.credit_of(&id).unwrap().1, start + 10_000_000);
        apply(
            &a,
            &adjusted(
                "evt_a2",
                "adjustment.updated",
                "refund",
                "approved",
                "txn_p",
                None,
            ),
        );
        assert_eq!(a.credit_of(&id).unwrap().1, start);
        assert_eq!(a.purchases(None).unwrap()[0].status, "refunded");
        assert!(apply(
            &a,
            &adjusted(
                "evt_a3",
                "adjustment.updated",
                "refund",
                "approved",
                "txn_p",
                None
            )
        )
        .contains("already taken back"));
        assert_eq!(a.credit_of(&id).unwrap().1, start);
    }

    #[test]
    fn a_partial_refund_or_chargeback_of_a_subscription_takes_plan_credit() {
        let a = auth();
        let id = on_plus_for_february(&a);
        // The February payment was 3000 cents; a third of it comes back.
        let part = apply(
            &a,
            &adjusted(
                "evt_a",
                "adjustment.created",
                "refund",
                "approved",
                "txn_s1",
                Some("1000"),
            ),
        );
        assert!(part.contains("took back $10.00"), "{part}");
        assert_eq!(a.credit_of(&id).unwrap().0, 20_000_000);
        assert_eq!(a.purchases(None).unwrap()[0].status, "partly refunded");
        let mut charged = adjusted(
            "evt_c",
            "adjustment.created",
            "chargeback",
            "approved",
            "txn_s1",
            None,
        );
        charged.data["id"] = "adj_2".into();
        apply(&a, &charged);
        assert_eq!(a.credit_of(&id).unwrap().0, 0, "plan credit stops at zero");
        assert_eq!(a.purchases(None).unwrap()[0].status, "chargeback");
        // The chargeback took the $20 left: a warning after it has nothing more to take.
        {
            let db = a.db.lock().unwrap();
            crate::auth::metering::set_plan_credit(&db, &id, 5_000_000, "more").unwrap();
        }
        let mut warned = adjusted(
            "evt_w",
            "adjustment.created",
            "chargeback_warning",
            "approved",
            "txn_s1",
            None,
        );
        warned.data["id"] = "adj_3".into();
        assert!(apply(&a, &warned).contains("took back $0.00"));
        assert_eq!(a.credit_of(&id).unwrap().0, 5_000_000);
    }

    #[test]
    fn a_chargeback_warning_takes_back_a_packs_credit() {
        let a = auth();
        let id = account(&a, "ann");
        let (_, start) = a.credit_of(&id).unwrap();
        a.record_purchase("txn_p", &id, "pack", "usd-10", "pri_10", 10_000_000)
            .unwrap();
        apply(&a, &completed("evt_p", "txn_p"));
        let warned = apply(
            &a,
            &adjusted(
                "evt_w",
                "adjustment.created",
                "chargeback_warning",
                "approved",
                "txn_p",
                None,
            ),
        );
        assert!(warned.contains("took back $10.00"), "{warned}");
        assert_eq!(a.credit_of(&id).unwrap().1, start);
        assert_eq!(a.purchases(None).unwrap()[0].status, "chargeback");
        // The chargeback that may follow takes nothing more.
        let mut charged = adjusted(
            "evt_c",
            "adjustment.created",
            "chargeback",
            "approved",
            "txn_p",
            None,
        );
        charged.data["id"] = "adj_2".into();
        apply(&a, &charged);
        assert_eq!(a.credit_of(&id).unwrap().1, start);
        // A reversal is only reported, for an administrator to give the credit back.
        let mut back = adjusted(
            "evt_r",
            "adjustment.created",
            "chargeback_warning_reverse",
            "approved",
            "txn_p",
            None,
        );
        back.data["id"] = "adj_r".into();
        assert!(apply(&a, &back).contains("not acted on"));
    }

    #[test]
    fn a_billing_setup_saves_everything_or_nothing() {
        let a = auth();
        plus(&a);
        sandbox(&a);
        let pack = |key: &str, price: &str| Pack {
            key: key.into(),
            name: String::new(),
            price_id: price.into(),
            credit: 10_000_000,
            sort: 0,
        };
        a.set_billing_pack(&pack("old", "pri_old")).unwrap();
        let plan = |key: &str, price: &str, login: &str| Plan {
            key: key.into(),
            name: String::new(),
            price_id: price.into(),
            model_login: login.into(),
            monthly_credit: 1,
            sort: 0,
        };
        // A plan naming no model login there is: nothing at all is saved.
        let bad = BillingSetup {
            settings: vec![(PaddleSetting::ClientToken, "test_new".into())],
            packs: Some(vec![pack("usd-10", "pri_10")]),
            plans: Some(vec![plan("pro", "pri_pro", "nope")]),
        };
        assert!(a
            .billing_setup(&bad)
            .unwrap_err()
            .contains("plan 1: no model login nope"));
        assert_eq!(a.paddle_config().unwrap().client_token, "test_0123");
        assert_eq!(a.billing_packs().unwrap()[0].key, "old");
        assert_eq!(a.billing_plans().unwrap()[0].key, "plus");
        // A good one replaces the packs and plans, and keeps the secrets it leaves out.
        let good = BillingSetup {
            settings: vec![(PaddleSetting::ClientToken, "test_new".into())],
            packs: Some(vec![pack("usd-20", "pri_20"), pack("usd-10", "pri_10")]),
            plans: Some(vec![plan("pro", "pri_pro", "plus-login")]),
        };
        a.billing_setup(&good).unwrap();
        let c = a.paddle_config().unwrap();
        assert_eq!(
            (c.client_token.as_str(), c.api_key.as_str()),
            ("test_new", "pdl_sdbx_apikey_01abc")
        );
        let keys: Vec<String> = a
            .billing_packs()
            .unwrap()
            .into_iter()
            .map(|p| p.key)
            .collect();
        assert_eq!(keys, ["usd-20", "usd-10"], "in the order given");
        let plans = a.billing_plans().unwrap();
        assert_eq!((plans.len(), plans[0].key.as_str()), (1, "pro"));
        // Packs and plans left out are kept.
        a.billing_setup(&BillingSetup::default()).unwrap();
        assert_eq!(a.billing_packs().unwrap().len(), 2);
    }

    #[test]
    fn plans_are_checked_when_put_on_sale() {
        let a = auth();
        plus(&a);
        let plan = |key: &str, price: &str, login: &str| Plan {
            key: key.into(),
            name: String::new(),
            price_id: price.into(),
            model_login: login.into(),
            monthly_credit: 1,
            sort: 0,
        };
        assert!(a.set_billing_plan(&plan("payg", "pri_x", "")).is_err());
        assert!(a
            .set_billing_plan(&plan("pro", "pri_plus", ""))
            .unwrap_err()
            .contains("another plan"));
        assert!(a
            .set_billing_plan(&plan("pro", "pri_pro", "nope"))
            .unwrap_err()
            .contains("no model login"));
        a.set_billing_plan(&plan("pro", "pri_pro", "")).unwrap();
        let plans = a.billing_plans().unwrap();
        assert_eq!(
            plans.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(),
            ["pro", "plus"]
        );
        assert_eq!(plans[1].model_login, "plus-login");
        a.remove_billing_plan("pro").unwrap();
        assert!(a.remove_billing_plan("pro").is_err());
    }

    #[test]
    fn a_webhook_that_is_not_signed_or_not_set_up_is_refused() {
        let a = auth();
        let now = 1_800_000_000;
        assert_eq!(
            a.take_paddle_webhook(&signed(EVENT, now), EVENT.as_bytes(), now),
            Err(WebhookRefused::NotSetUp)
        );
        sandbox(&a);
        assert_eq!(
            a.take_paddle_webhook("ts=1800000000;h1=00", EVENT.as_bytes(), now),
            Err(WebhookRefused::Signature(SignatureError::Mismatch))
        );
        let body = r#"{"event_type":"x"}"#;
        assert!(matches!(
            a.take_paddle_webhook(&signed(body, now), body.as_bytes(), now),
            Err(WebhookRefused::NotAnEvent(_))
        ));
        assert_eq!(a.paddle_event("evt_01").unwrap(), None);
    }

    #[test]
    fn everyone_starts_on_pay_as_you_go() {
        let a = auth();
        let id = a
            .session_for(&crate::Profile {
                provider: "google".into(),
                subject: "sub-x".into(),
                email: Some("x@x.com".into()),
                email_verified: true,
                name: "X".into(),
                login: None,
            })
            .unwrap()
            .1
            .id;
        assert_eq!(a.plan_of(&id).unwrap(), PAYG);
    }
}
