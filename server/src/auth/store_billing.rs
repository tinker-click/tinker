//! Credit bought in the mobile apps, through the App Store and Google Play
//! (`docs/MOBILE-CREDIT-DESIGN.md`): the stores' settings, the packs each sells, the
//! token that ties a store purchase to an account, and crediting each purchase once.
//!
//! The server asks the store about every purchase itself (`crate::stores`) before
//! anything here is called; nothing the app says about a purchase is believed. A store
//! purchase is kept in `billing_purchases` (kind `store`) beside Paddle's, and a refund
//! in `billing_adjustments`, so `tinker-cli billing purchases` lists them all.

use super::{err, now, Auth};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

pub(super) const SCHEMA: &str = "
-- The credit packs each store sells: the store's product id and the credit it gives,
-- set here so it can change without an app update.
CREATE TABLE IF NOT EXISTS store_packs (
    store      TEXT NOT NULL CHECK (store IN ('apple', 'google')),
    product_id TEXT NOT NULL,
    name       TEXT NOT NULL,
    credit     INTEGER NOT NULL,
    sort       INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (store, product_id)
);
-- The random token the apps give the store with each purchase (`appAccountToken`,
-- `obfuscatedAccountId`): a purchase is credited only to the account whose token the
-- store reports, so a transaction id someone else sends is worth nothing.
CREATE TABLE IF NOT EXISTS store_accounts (
    user_id TEXT PRIMARY KEY,
    token   TEXT NOT NULL UNIQUE
);
";

/// Databases from before store purchases: the columns they need on `billing_purchases`.
pub(super) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    for (column, why) in [
        // Google's purchase token, which its voided purchases are listed by.
        ("store_token", "TEXT NOT NULL DEFAULT ''"),
        // `production`, `sandbox` (Apple) or `test` (a Google license tester).
        ("environment", "TEXT NOT NULL DEFAULT ''"),
    ] {
        let has: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('billing_purchases') WHERE name = ?1",
            params![column],
            |r| r.get(0),
        )?;
        if !has {
            conn.execute_batch(&format!(
                "ALTER TABLE billing_purchases ADD COLUMN {column} {why}"
            ))?;
        }
    }
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS billing_purchases_store_token
             ON billing_purchases (store_token) WHERE store_token != ''",
    )
}

/// The App Store or Google Play.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Store {
    Apple,
    Google,
}

impl Store {
    pub const ALL: [Self; 2] = [Self::Apple, Self::Google];

    pub fn key(self) -> &'static str {
        match self {
            Self::Apple => "apple",
            Self::Google => "google",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == key.trim())
    }

    /// As people know it, for the credit log.
    pub fn title(self) -> &'static str {
        match self {
            Self::Apple => "App Store",
            Self::Google => "Google Play",
        }
    }
}

/// One of a store's settings, kept in `server_settings` as `<store>.<key>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreSetting {
    /// App Store Connect's Issuer ID (Users and Access > Integrations > In-App Purchase).
    AppleIssuerId,
    /// The In-App Purchase key's Key ID.
    AppleKeyId,
    /// The In-App Purchase key itself (the `.p8` file). Sealed.
    ApplePrivateKey,
    /// The app's bundle id; a transaction for another app is refused.
    AppleBundleId,
    /// `sandbox` or `production`: production also looks in the sandbox (App Review).
    AppleEnvironment,
    /// The Android app's package name.
    GooglePackageName,
    /// The service account's JSON key, which reads and consumes purchases. Sealed.
    GoogleServiceAccount,
    /// The secret in the Pub/Sub push address (`?k=`). Sealed.
    GoogleNotifySecret,
}

impl StoreSetting {
    pub const ALL: [Self; 8] = [
        Self::AppleIssuerId,
        Self::AppleKeyId,
        Self::ApplePrivateKey,
        Self::AppleBundleId,
        Self::AppleEnvironment,
        Self::GooglePackageName,
        Self::GoogleServiceAccount,
        Self::GoogleNotifySecret,
    ];

    pub fn store(self) -> Store {
        match self {
            Self::AppleIssuerId
            | Self::AppleKeyId
            | Self::ApplePrivateKey
            | Self::AppleBundleId
            | Self::AppleEnvironment => Store::Apple,
            _ => Store::Google,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::AppleIssuerId => "issuer-id",
            Self::AppleKeyId => "key-id",
            Self::ApplePrivateKey => "private-key",
            Self::AppleBundleId => "bundle-id",
            Self::AppleEnvironment => "environment",
            Self::GooglePackageName => "package-name",
            Self::GoogleServiceAccount => "service-account",
            Self::GoogleNotifySecret => "notify-secret",
        }
    }

    pub fn of(store: Store) -> impl Iterator<Item = Self> {
        Self::ALL.into_iter().filter(move |s| s.store() == store)
    }

    pub fn from_key(store: Store, key: &str) -> Option<Self> {
        Self::of(store).find(|s| s.key() == key)
    }

    fn secret(self) -> bool {
        matches!(
            self,
            Self::ApplePrivateKey | Self::GoogleServiceAccount | Self::GoogleNotifySecret
        )
    }

    fn row(self) -> String {
        format!("{}.{}", self.store().key(), self.key())
    }

    /// What a value must look like. Keys are read as keys now, not on the first purchase.
    fn check(self, value: &str) -> Result<(), String> {
        match self {
            Self::ApplePrivateKey => crate::stores::apple_key(value).map(|_| ()),
            Self::GoogleServiceAccount => crate::stores::ServiceAccount::parse(value).map(|_| ()),
            Self::AppleEnvironment if !matches!(value, "sandbox" | "production") => Err(format!(
                "the environment is sandbox or production, not \"{value}\""
            )),
            Self::GoogleNotifySecret if value.len() < 16 => {
                Err("the notify-secret is at least 16 characters; make a random one".into())
            }
            _ if value.chars().any(char::is_whitespace) => {
                Err(format!("the {} has spaces in it", self.key()))
            }
            _ => Ok(()),
        }
    }
}

/// The App Store settings, as far as they are set.
#[derive(Clone, Debug, Default)]
pub struct AppleConfig {
    pub issuer_id: String,
    pub key_id: String,
    pub private_key: String,
    pub bundle_id: String,
    pub environment: String,
    /// Other addresses for Apple's API: stand-ins, in tests (`set_store_api_base`).
    pub production_base: String,
    pub sandbox_base: String,
}

impl AppleConfig {
    /// What is missing; empty when the server can check App Store purchases.
    pub fn problems(&self) -> Vec<String> {
        [
            (&self.issuer_id, StoreSetting::AppleIssuerId),
            (&self.key_id, StoreSetting::AppleKeyId),
            (&self.private_key, StoreSetting::ApplePrivateKey),
            (&self.bundle_id, StoreSetting::AppleBundleId),
            (&self.environment, StoreSetting::AppleEnvironment),
        ]
        .into_iter()
        .filter(|(v, _)| v.is_empty())
        .map(|(_, s)| format!("the apple {} is not set", s.key()))
        .collect()
    }

    pub fn client(&self) -> Option<crate::stores::Apple> {
        if !self.problems().is_empty() {
            return None;
        }
        crate::stores::Apple::new(
            &self.issuer_id,
            &self.key_id,
            &self.private_key,
            &self.bundle_id,
            self.environment == "production",
            &self.production_base,
            &self.sandbox_base,
        )
        .map_err(|e| crate::report_server_error("billing", &e, "apple key"))
        .ok()
    }
}

/// The Google Play settings, as far as they are set.
#[derive(Clone, Debug, Default)]
pub struct GoogleConfig {
    pub package_name: String,
    pub service_account: String,
    pub notify_secret: String,
    /// Other addresses for Google's API and token exchange: stand-ins, in tests.
    pub api_base: String,
    pub token_url: String,
}

impl GoogleConfig {
    /// What is missing; empty when the server can check Google Play purchases.
    pub fn problems(&self) -> Vec<String> {
        [
            (&self.package_name, StoreSetting::GooglePackageName),
            (&self.service_account, StoreSetting::GoogleServiceAccount),
            (&self.notify_secret, StoreSetting::GoogleNotifySecret),
        ]
        .into_iter()
        .filter(|(v, _)| v.is_empty())
        .map(|(_, s)| format!("the google {} is not set", s.key()))
        .collect()
    }

    pub fn client(&self) -> Option<crate::stores::Google> {
        if !self.problems().is_empty() {
            return None;
        }
        crate::stores::Google::new(
            &self.package_name,
            &self.service_account,
            &self.api_base,
            &self.token_url,
        )
        .map_err(|e| crate::report_server_error("billing", &e, "google service account"))
        .ok()
    }
}

/// The test stand-ins for the stores' addresses (`set_store_api_base`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreApi {
    AppleProduction,
    AppleSandbox,
    Google,
    GoogleToken,
}

impl StoreApi {
    fn row(self) -> &'static str {
        match self {
            Self::AppleProduction => "store-test.apple-production",
            Self::AppleSandbox => "store-test.apple-sandbox",
            Self::Google => "store-test.google-api",
            Self::GoogleToken => "store-test.google-token",
        }
    }
}

/// A pack a store sells: its product id there and the credit it gives here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StorePack {
    pub store: Store,
    pub product_id: String,
    pub name: String,
    /// Millionths of a dollar, like all credit.
    pub credit: i64,
    pub sort: i64,
}

/// A purchase the store has confirmed, to be credited.
#[derive(Clone, Debug)]
pub struct StorePurchase {
    pub store: Store,
    /// `apple:<transactionId>` or `google:<orderId>`: unique, so it is credited once.
    pub transaction_id: String,
    pub product_id: String,
    /// The account token the store has for it (`appAccountToken`, `obfuscatedExternalAccountId`).
    pub account_token: String,
    /// What the store charged, as it says it, and in what.
    pub amount: String,
    pub currency: String,
    pub environment: String,
    /// Google's purchase token; empty for Apple.
    pub store_token: String,
}

/// What crediting a store purchase came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Credited {
    /// Credited now, this much.
    Added(i64),
    /// Credited before, to this account.
    Already,
    /// Credited before, to someone else.
    OtherAccount,
    /// The store has another account's token for it, or none.
    WrongAccount,
    /// Not a pack this store sells.
    NoPack,
}

impl Auth {
    // ------------------------------------------------------------ settings

    /// Set a store setting; an empty value clears it. Secrets are sealed.
    pub fn set_store_setting(&self, setting: StoreSetting, value: &str) -> Result<(), String> {
        let value = value.trim();
        let db = self.db.lock().unwrap();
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
            self.sealer.seal(&setting.row(), value)?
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

    /// Send a store's API calls to a stand-in at `base` instead (tests); empty: the store's own.
    pub fn set_store_api_base(&self, api: StoreApi, base: &str) -> Result<(), String> {
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO server_settings (key, value, set_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = ?2, set_at = ?3",
                params![api.row(), base, now()],
            )
            .map_err(err)?;
        Ok(())
    }

    fn store_api_base(&self, api: StoreApi) -> Result<String, String> {
        Ok(self
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT value FROM server_settings WHERE key = ?1",
                params![api.row()],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?
            .unwrap_or_default())
    }

    /// A store's settings that are set, secrets opened: (setting, value, when set).
    fn store_rows(&self, store: Store) -> Result<Vec<(StoreSetting, String, i64)>, String> {
        let rows: Vec<(String, String, i64)> = {
            let db = self.db.lock().unwrap();
            let mut q = db
                .prepare("SELECT key, value, set_at FROM server_settings WHERE key LIKE ?1")
                .map_err(err)?;
            let rows = q
                .query_map(params![format!("{}.%", store.key())], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .map_err(err)?;
            rows.collect::<Result<_, _>>().map_err(err)?
        };
        let mut out = Vec::new();
        for (row, value, set_at) in rows {
            let Some(setting) = row
                .split_once('.')
                .and_then(|(_, k)| StoreSetting::from_key(store, k))
            else {
                continue;
            };
            let value = if setting.secret() {
                self.sealer.open(&row, &value).map_err(|_| {
                    format!(
                        "cannot decrypt the {} {}: was the server's secret changed? Set it again",
                        store.key(),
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

    /// The App Store settings, read on each call so a change needs no restart.
    pub fn apple_config(&self) -> Result<AppleConfig, String> {
        let mut c = AppleConfig::default();
        for (setting, value, _) in self.store_rows(Store::Apple)? {
            match setting {
                StoreSetting::AppleIssuerId => c.issuer_id = value,
                StoreSetting::AppleKeyId => c.key_id = value,
                StoreSetting::ApplePrivateKey => c.private_key = value,
                StoreSetting::AppleBundleId => c.bundle_id = value,
                StoreSetting::AppleEnvironment => c.environment = value,
                _ => {}
            }
        }
        c.production_base = self.store_api_base(StoreApi::AppleProduction)?;
        c.sandbox_base = self.store_api_base(StoreApi::AppleSandbox)?;
        Ok(c)
    }

    /// The Google Play settings, read on each call so a change needs no restart.
    pub fn google_config(&self) -> Result<GoogleConfig, String> {
        let mut c = GoogleConfig::default();
        for (setting, value, _) in self.store_rows(Store::Google)? {
            match setting {
                StoreSetting::GooglePackageName => c.package_name = value,
                StoreSetting::GoogleServiceAccount => c.service_account = value,
                StoreSetting::GoogleNotifySecret => c.notify_secret = value,
                _ => {}
            }
        }
        c.api_base = self.store_api_base(StoreApi::Google)?;
        c.token_url = self.store_api_base(StoreApi::GoogleToken)?;
        Ok(c)
    }

    /// What is missing for a store to be ready, `[]` when it is.
    pub fn store_problems(&self, store: Store) -> Result<Vec<String>, String> {
        Ok(match store {
            Store::Apple => self.apple_config()?.problems(),
            Store::Google => self.google_config()?.problems(),
        })
    }

    /// Every setting of a store, set or not, secrets by their last four characters (the
    /// JSON key and the `.p8`, which end alike, only as set).
    pub fn store_settings_shown(
        &self,
        store: Store,
    ) -> Result<Vec<super::billing::ShownSetting>, String> {
        let rows = self.store_rows(store)?;
        Ok(StoreSetting::of(store)
            .map(|setting| {
                let found = rows.iter().find(|(s, _, _)| *s == setting);
                let value = match found {
                    None => String::new(),
                    Some((StoreSetting::GoogleServiceAccount, v, _)) => {
                        crate::stores::ServiceAccount::parse(v)
                            .map(|a| format!("(set: {})", a.client_email))
                            .unwrap_or_else(|_| "(set)".into())
                    }
                    Some((StoreSetting::ApplePrivateKey, _, _)) => "(set)".into(),
                    Some((_, v, _)) if setting.secret() => {
                        let tail: Vec<char> = v.chars().rev().take(4).collect();
                        format!("…{}", tail.into_iter().rev().collect::<String>())
                    }
                    Some((_, v, _)) => v.clone(),
                };
                super::billing::ShownSetting {
                    key: setting.key(),
                    value,
                    set_at: found.map(|(_, _, at)| *at),
                }
            })
            .collect())
    }

    // ------------------------------------------------------------ packs

    /// Put a store pack on sale, or change one. A new one goes last; a changed one keeps
    /// its place.
    pub fn set_store_pack(
        &self,
        store: Store,
        product_id: &str,
        name: &str,
        credit: i64,
    ) -> Result<(), String> {
        let id = product_id.trim();
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.')
        {
            return Err(format!(
                "a store product id is lowercase letters, digits, _ and ., like tinker.credit.10, not \"{id}\""
            ));
        }
        if credit <= 0 {
            return Err("a pack gives credit above zero".into());
        }
        let name = if name.trim().is_empty() {
            id
        } else {
            name.trim()
        };
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO store_packs (store, product_id, name, credit, sort)
                 VALUES (?1, ?2, ?3, ?4,
                         (SELECT COALESCE(MAX(sort) + 1, 0) FROM store_packs WHERE store = ?1))
                 ON CONFLICT(store, product_id) DO UPDATE SET name = ?3, credit = ?4",
                params![store.key(), id, name, credit],
            )
            .map_err(err)?;
        Ok(())
    }

    /// Take a store pack off sale. Purchases already made keep their credit; one made
    /// and not yet sent by the app is refused (402), so take a product off the store first.
    pub fn remove_store_pack(&self, store: Store, product_id: &str) -> Result<(), String> {
        let n = self
            .db
            .lock()
            .unwrap()
            .execute(
                "DELETE FROM store_packs WHERE store = ?1 AND product_id = ?2",
                params![store.key(), product_id.trim()],
            )
            .map_err(err)?;
        if n == 0 {
            return Err(format!("no {} pack {product_id}", store.key()));
        }
        Ok(())
    }

    /// The packs on sale in a store, or in both (`None`), in their order.
    pub fn store_packs(&self, store: Option<Store>) -> Result<Vec<StorePack>, String> {
        let db = self.db.lock().unwrap();
        let mut q = db
            .prepare(
                "SELECT store, product_id, name, credit, sort FROM store_packs
                 WHERE ?1 IS NULL OR store = ?1 ORDER BY store, sort, credit, product_id",
            )
            .map_err(err)?;
        let rows = q
            .query_map(params![store.map(Store::key)], |r| {
                Ok(StorePack {
                    store: Store::from_key(&r.get::<_, String>(0)?).unwrap_or(Store::Apple),
                    product_id: r.get(1)?,
                    name: r.get(2)?,
                    credit: r.get(3)?,
                    sort: r.get(4)?,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    // ------------------------------------------------------------ purchases

    /// Someone's store account token: a random UUID, made the first time it is asked for.
    pub fn store_account(&self, user_id: &str) -> Result<String, String> {
        let db = self.db.lock().unwrap();
        db.execute(
            "INSERT OR IGNORE INTO store_accounts (user_id, token) VALUES (?1, ?2)",
            params![user_id, uuid::Uuid::new_v4().hyphenated().to_string()],
        )
        .map_err(err)?;
        db.query_row(
            "SELECT token FROM store_accounts WHERE user_id = ?1",
            params![user_id],
            |r| r.get(0),
        )
        .map_err(err)
    }

    /// Credit a purchase the store confirmed, once: in one transaction, the purchase is
    /// kept under its store transaction id (the primary key stops a second credit) and
    /// its pack's credit added to bought credit.
    pub fn credit_store_purchase(
        &self,
        user_id: &str,
        p: &StorePurchase,
    ) -> Result<Credited, String> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let owner: Option<String> = tx
            .query_row(
                "SELECT user_id FROM billing_purchases WHERE transaction_id = ?1",
                params![p.transaction_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        match owner {
            Some(o) if o == user_id => return Ok(Credited::Already),
            Some(_) => return Ok(Credited::OtherAccount),
            None => {}
        }
        let mine: Option<String> = tx
            .query_row(
                "SELECT token FROM store_accounts WHERE user_id = ?1",
                params![user_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        if !mine.is_some_and(|m| m.eq_ignore_ascii_case(p.account_token.trim())) {
            return Ok(Credited::WrongAccount);
        }
        let credit: Option<i64> = tx
            .query_row(
                "SELECT credit FROM store_packs WHERE store = ?1 AND product_id = ?2",
                params![p.store.key(), p.product_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        let Some(credit) = credit else {
            return Ok(Credited::NoPack);
        };
        tx.execute(
            "INSERT INTO billing_purchases
                 (transaction_id, user_id, kind, item, credit, amount, currency, status,
                  created_at, updated_at, store_token, environment)
             VALUES (?1, ?2, 'store', ?3, ?4, ?5, ?6, 'completed', ?7, ?7, ?8, ?9)",
            params![
                p.transaction_id,
                user_id,
                p.product_id,
                credit,
                p.amount,
                p.currency,
                now(),
                p.store_token,
                p.environment
            ],
        )
        .map_err(err)?;
        super::metering::credit_in(
            &tx,
            user_id,
            credit,
            &format!(
                "{} {} ({})",
                p.store.title(),
                p.product_id,
                p.transaction_id
            ),
        )?;
        tx.commit().map_err(err)?;
        Ok(Credited::Added(credit))
    }

    /// The store purchase a Google void is for: by its order id, else by its token.
    pub fn google_purchase_for(
        &self,
        order_id: &str,
        purchase_token: &str,
    ) -> Result<Option<String>, String> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT transaction_id FROM billing_purchases
                 WHERE kind = 'store' AND (transaction_id = ?1 OR (?2 != '' AND store_token = ?2))
                 ORDER BY transaction_id = ?1 DESC LIMIT 1",
                params![format!("google:{order_id}"), purchase_token],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)
    }

    /// Take back the credit of a store purchase the store refunded, once
    /// (`adjustment_id` is unique): all of it, from bought credit, which may go below
    /// zero, as for a Paddle pack. Returns what was done; a purchase that is not ours
    /// changes nothing.
    pub fn refund_store_purchase(
        &self,
        transaction_id: &str,
        adjustment_id: &str,
        action: &str,
    ) -> Result<String, String> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let found: Option<(String, String, i64)> = tx
            .query_row(
                "SELECT user_id, item, credit FROM billing_purchases
                 WHERE transaction_id = ?1 AND kind = 'store'",
                params![transaction_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(err)?;
        let Some((user_id, item, credit)) = found else {
            return Ok(format!("{transaction_id} is not a purchase of this server"));
        };
        let taken_before: i64 = tx
            .query_row(
                "SELECT COALESCE(SUM(credit_taken), 0) FROM billing_adjustments
                 WHERE transaction_id = ?1 AND adjustment_id != ?2",
                params![transaction_id, adjustment_id],
                |r| r.get(0),
            )
            .map_err(err)?;
        let take = (credit - taken_before).max(0);
        let added = tx
            .execute(
                "INSERT OR IGNORE INTO billing_adjustments
                     (adjustment_id, transaction_id, user_id, action, amount, credit_taken, created_at)
                 VALUES (?1, ?2, ?3, ?4, '', ?5, ?6)",
                params![adjustment_id, transaction_id, user_id, action, take, now()],
            )
            .map_err(err)?;
        if added == 0 {
            return Ok(format!("{adjustment_id}: already taken back"));
        }
        super::metering::credit_in(
            &tx,
            &user_id,
            -take,
            &format!("{action} of {item} ({transaction_id})"),
        )?;
        tx.execute(
            "UPDATE billing_purchases SET status = 'refunded', updated_at = ?2 WHERE transaction_id = ?1",
            params![transaction_id, now()],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(format!(
            "{adjustment_id}: took back {}",
            super::metering::format_usd(take)
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Allow, Auth};

    fn auth() -> Auth {
        Auth::in_memory(vec![], "https://tenkts.test", Allow::parse("*"))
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

    fn bought(a: &Auth, id: &str) -> i64 {
        a.credit_of(id).unwrap().1
    }

    fn purchase(token: &str) -> StorePurchase {
        StorePurchase {
            store: Store::Apple,
            transaction_id: "apple:1".into(),
            product_id: "tinker.credit.10".into(),
            account_token: token.into(),
            amount: "11990".into(),
            currency: "USD".into(),
            environment: "sandbox".into(),
            store_token: String::new(),
        }
    }

    #[test]
    fn a_store_purchase_is_credited_once_to_the_account_whose_token_it_carries() {
        let a = auth();
        let ann = account(&a, "ann");
        let bob = account(&a, "bob");
        a.set_store_pack(Store::Apple, "tinker.credit.10", "$10", 10_000_000)
            .unwrap();
        let token = a.store_account(&ann).unwrap();
        assert_eq!(token, a.store_account(&ann).unwrap(), "made once");
        assert_eq!(token.len(), 36);
        let before = bought(&a, &ann);
        assert_eq!(
            a.credit_store_purchase(&bob, &purchase(&token)).unwrap(),
            Credited::WrongAccount
        );
        assert_eq!(
            a.credit_store_purchase(&ann, &purchase(&token.to_uppercase()))
                .unwrap(),
            Credited::Added(10_000_000)
        );
        assert_eq!(
            a.credit_store_purchase(&ann, &purchase(&token)).unwrap(),
            Credited::Already
        );
        assert_eq!(
            a.credit_store_purchase(&bob, &purchase(&token)).unwrap(),
            Credited::OtherAccount
        );
        assert_eq!(bought(&a, &ann), before + 10_000_000);

        assert_eq!(
            a.refund_store_purchase("apple:1", "apple-refund:1", "refund")
                .unwrap(),
            "apple-refund:1: took back $10.00"
        );
        assert!(a
            .refund_store_purchase("apple:1", "apple-refund:1", "refund")
            .unwrap()
            .contains("already"));
        assert_eq!(bought(&a, &ann), before);
        let p = &a.purchases(Some("ann@x.com")).unwrap()[0];
        assert_eq!((p.kind.as_str(), p.status.as_str()), ("store", "refunded"));
    }

    #[test]
    fn store_settings_are_checked_and_their_secrets_sealed() {
        let a = auth();
        assert!(a
            .set_store_setting(StoreSetting::AppleEnvironment, "live")
            .is_err());
        assert!(a
            .set_store_setting(StoreSetting::ApplePrivateKey, "not a key")
            .is_err());
        a.set_store_setting(StoreSetting::GoogleNotifySecret, "0123456789abcdefXYZ")
            .unwrap();
        let raw: String =
            a.db.lock()
                .unwrap()
                .query_row(
                    "SELECT value FROM server_settings WHERE key = 'google.notify-secret'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
        assert!(raw.starts_with("enc1:"), "{raw}");
        assert_eq!(
            a.google_config().unwrap().notify_secret,
            "0123456789abcdefXYZ"
        );
        let shown = a.store_settings_shown(Store::Google).unwrap();
        assert_eq!(shown[2].value, "…fXYZ");
        assert_eq!(a.apple_config().unwrap().problems().len(), 5);
        assert!(a.set_store_pack(Store::Google, "Tinker-10", "", 1).is_err());
    }
}
