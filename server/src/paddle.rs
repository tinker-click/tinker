//! Paddle Billing, the payment provider (`docs/PAYMENTS-DESIGN.md`): the check of the
//! signature on each webhook, the events it carries, and the few API calls the server
//! makes. Paddle has no Rust SDK; this talks to its REST API with `reqwest`.
//!
//! Sandbox and live are separate Paddle accounts with separate keys and addresses
//! (`Environment`). What is bought, and for whom, is kept by `auth::billing`.

use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use std::time::Duration;

/// How far a webhook's signed time may be from ours. Paddle's own SDKs allow 5 seconds,
/// which a clock a little off would fail; replays are stopped by the event id instead
/// (`auth::billing`), so a few minutes is safe.
pub const SIGNATURE_TOLERANCE: i64 = 5 * 60;

/// Which of the two Paddle accounts the server talks to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Environment {
    Sandbox,
    Live,
}

impl Environment {
    pub fn from_key(key: &str) -> Option<Self> {
        match key.trim() {
            "sandbox" => Some(Self::Sandbox),
            "live" => Some(Self::Live),
            _ => None,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Sandbox => "sandbox",
            Self::Live => "live",
        }
    }

    /// The address of Paddle's API for this account.
    pub fn api_base(self) -> &'static str {
        match self {
            Self::Sandbox => "https://sandbox-api.paddle.com",
            Self::Live => "https://api.paddle.com",
        }
    }
}

/// Why a webhook was not taken.
#[derive(Debug, PartialEq, Eq)]
pub enum SignatureError {
    /// No `Paddle-Signature` header, or one that is not `ts=…;h1=…`.
    Malformed,
    /// Signed too long ago or too far ahead (`SIGNATURE_TOLERANCE`).
    Stale,
    /// Not signed with our secret, or the body was changed.
    Mismatch,
}

/// Check the `Paddle-Signature` header (`ts=<unix seconds>;h1=<hex>`) of a webhook:
/// an HMAC-SHA256, keyed with the notification destination's secret, of
/// `ts + ":" + body`, the body exactly as it came. `h1` can appear more than once
/// while Paddle rotates a secret; one match is enough.
pub fn verify_signature(
    header: &str,
    body: &[u8],
    secret: &str,
    now: i64,
) -> Result<(), SignatureError> {
    let mut ts = None;
    let mut signatures = Vec::new();
    for part in header.split(';') {
        match part.trim().split_once('=') {
            Some(("ts", v)) => ts = Some(v.trim()),
            Some(("h1", v)) => signatures.push(v.trim()),
            _ => {}
        }
    }
    let ts_text = ts.ok_or(SignatureError::Malformed)?;
    let signed_at: i64 = ts_text.parse().map_err(|_| SignatureError::Malformed)?;
    if signatures.is_empty() || secret.is_empty() {
        return Err(SignatureError::Malformed);
    }
    if (now - signed_at).abs() > SIGNATURE_TOLERANCE {
        return Err(SignatureError::Stale);
    }
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).map_err(|_| SignatureError::Malformed)?;
    mac.update(ts_text.as_bytes());
    mac.update(b":");
    mac.update(body);
    // `verify_slice` compares in constant time.
    let matched = signatures
        .iter()
        .filter_map(|s| from_hex(s))
        .any(|given| mac.clone().verify_slice(&given).is_ok());
    if matched {
        Ok(())
    } else {
        Err(SignatureError::Mismatch)
    }
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

/// One webhook from Paddle: what happened (`transaction.completed`, …), when, and to
/// what (`data`, the entity as it was then).
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// `evt_…`: the same for every delivery of one event, so it is applied once.
    pub id: String,
    pub kind: String,
    /// RFC 3339, as Paddle sends it. Paddle does not promise the order of delivery.
    pub occurred_at: String,
    pub data: Value,
}

impl Event {
    /// The event in a webhook's body, or why it is not one.
    pub fn parse(body: &[u8]) -> Result<Self, String> {
        let v: Value =
            serde_json::from_slice(body).map_err(|e| format!("not a Paddle event: {e}"))?;
        let text = |key: &str| {
            v.get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .ok_or_else(|| format!("a Paddle event needs {key}"))
        };
        Ok(Self {
            id: text("event_id")?,
            kind: text("event_type")?,
            occurred_at: text("occurred_at")?,
            data: v.get("data").cloned().unwrap_or(Value::Null),
        })
    }
}

/// A transaction just made: Paddle's id, and the page the person pays on (the
/// default payment link with `?_ptxn=txn_…`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout {
    pub transaction_id: String,
    pub url: String,
}

/// Paddle's API, for one account.
#[derive(Clone)]
pub struct Client {
    base: String,
    api_key: String,
    http: reqwest::Client,
}

impl Client {
    pub fn new(environment: Environment, api_key: &str) -> Self {
        Self::at(environment.api_base(), api_key)
    }

    /// A client of an API at another address: a stand-in, in tests.
    pub fn at(base: &str, api_key: &str) -> Self {
        Self {
            base: base.trim_end_matches('/').to_string(),
            api_key: api_key.to_string(),
            http: reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(30))
                .build()
                .expect("the HTTP client"),
        }
    }

    /// The Paddle customer with this email: a new one, or the one Paddle already has.
    /// `custom_data` goes on a new customer only.
    pub async fn customer_for(&self, email: &str, custom_data: Value) -> Result<String, String> {
        let made = self
            .send(
                reqwest::Method::POST,
                "/customers",
                Some(json!({ "email": email, "custom_data": custom_data })),
            )
            .await;
        match made {
            Ok(v) => customer_id(&v),
            Err(Refused { code, .. }) if code == "customer_already_exists" => {
                let found = self
                    .send(
                        reqwest::Method::GET,
                        &format!("/customers?email={}", query_value(email)),
                        None,
                    )
                    .await
                    .map_err(|r| r.message)?;
                found
                    .get("data")
                    .and_then(Value::as_array)
                    .and_then(|list| list.first())
                    .and_then(|c| c.get("id"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .ok_or_else(|| format!("Paddle has a customer for {email} but did not list it"))
            }
            Err(r) => Err(r.message),
        }
    }

    /// A transaction for these prices (`pri_…`, each with its quantity), for a customer,
    /// carrying `custom_data` back in its webhooks. Paddle collects payment on the page
    /// it returns.
    pub async fn create_transaction(
        &self,
        items: &[(&str, u32)],
        customer_id: &str,
        custom_data: Value,
    ) -> Result<Checkout, String> {
        let v = self
            .send(
                reqwest::Method::POST,
                "/transactions",
                Some(transaction_body(items, customer_id, custom_data)),
            )
            .await
            .map_err(|r| r.message)?;
        checkout(&v)
    }

    /// What moving a subscription to another price costs now, prorated over the rest of
    /// the period (`PATCH /subscriptions/{id}/preview`). Nothing changes.
    pub async fn preview_change(
        &self,
        subscription_id: &str,
        price_id: &str,
    ) -> Result<Money, String> {
        let v = self
            .send(
                reqwest::Method::PATCH,
                &format!("/subscriptions/{subscription_id}/preview"),
                Some(change_body(price_id)),
            )
            .await
            .map_err(|r| r.message)?;
        Ok(due_now(&v))
    }

    /// Move a subscription to another price now, prorated: Paddle charges or credits the
    /// difference for the rest of the period. If the charge fails, nothing changes
    /// (`on_payment_failure: prevent_change`). The change arrives as webhooks.
    pub async fn change_subscription(
        &self,
        subscription_id: &str,
        price_id: &str,
    ) -> Result<(), String> {
        self.send(
            reqwest::Method::PATCH,
            &format!("/subscriptions/{subscription_id}"),
            Some(change_body(price_id)),
        )
        .await
        .map(|_| ())
        .map_err(|r| r.message)
    }

    /// A signed-in page of Paddle's customer portal, where the person changes their card,
    /// sees invoices and cancels. Made fresh each time: the link expires.
    pub async fn portal_session(&self, customer_id: &str) -> Result<String, String> {
        let v = self
            .send(
                reqwest::Method::POST,
                &format!("/customers/{customer_id}/portal-sessions"),
                Some(json!({})),
            )
            .await
            .map_err(|r| r.message)?;
        v.pointer("/data/urls/general/overview")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| "Paddle gave no customer portal address".to_string())
    }

    async fn send(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, Refused> {
        let mut req = self
            .http
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(&self.api_key);
        if let Some(body) = body {
            req = req.json(&body);
        }
        let resp = req.send().await.map_err(|e| Refused {
            code: String::new(),
            message: format!("cannot reach Paddle: {e}"),
        })?;
        let status = resp.status();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        if status.is_success() {
            Ok(v)
        } else {
            Err(refused(status.as_u16(), &v))
        }
    }
}

/// An answer of Paddle's that was not a success: its error code and what to say.
struct Refused {
    code: String,
    message: String,
}

fn refused(status: u16, v: &Value) -> Refused {
    let error = v.get("error");
    let field = |key: &str| {
        error
            .and_then(|e| e.get(key))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let code = field("code");
    let detail = field("detail");
    let message = match (code.is_empty(), detail.is_empty()) {
        (true, true) => format!("Paddle answered {status}"),
        (false, true) => format!("Paddle answered {status}: {code}"),
        (_, false) => format!("Paddle answered {status}: {detail}"),
    };
    Refused { code, message }
}

fn transaction_body(items: &[(&str, u32)], customer_id: &str, custom_data: Value) -> Value {
    let items: Vec<Value> = items
        .iter()
        .map(|(price, quantity)| json!({ "price_id": price, "quantity": quantity }))
        .collect();
    json!({
        "items": items,
        "customer_id": customer_id,
        "collection_mode": "automatic",
        "custom_data": custom_data,
    })
}

/// An amount as Paddle gives it: a string of the currency's smallest unit (`"1050"` is
/// $10.50) and the currency's code.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Money {
    pub amount: String,
    pub currency: String,
}

impl Money {
    /// `12.34 USD`, as people read it. Every currency is shown with two decimals.
    pub fn shown(&self) -> String {
        let n: i64 = self.amount.parse().unwrap_or(0);
        let sign = if n < 0 { "-" } else { "" };
        let n = n.unsigned_abs();
        format!("{sign}{}.{:02} {}", n / 100, n % 100, self.currency)
    }
}

fn change_body(price_id: &str) -> Value {
    json!({
        "items": [{ "price_id": price_id, "quantity": 1 }],
        "proration_billing_mode": "prorated_immediately",
        "on_payment_failure": "prevent_change",
    })
}

/// What a preview says the change comes to now: its `update_summary.result`, a charge,
/// or a credit (below zero) that Paddle keeps toward the next payments. Without a
/// summary, the immediate transaction's total, or nothing.
fn due_now(v: &Value) -> Money {
    if let Some(result) = v.pointer("/data/update_summary/result") {
        let amount = result.get("amount").and_then(Value::as_str).unwrap_or("0");
        let currency = result
            .get("currency_code")
            .and_then(Value::as_str)
            .unwrap_or("");
        let credit = result.get("action").and_then(Value::as_str) == Some("credit");
        let amount = match (credit, amount.strip_prefix('-')) {
            (true, None) if amount != "0" => format!("-{amount}"),
            _ => amount.to_string(),
        };
        return Money {
            amount,
            currency: currency.to_string(),
        };
    }
    let amount = v
        .pointer("/data/immediate_transaction/details/totals/grand_total")
        .and_then(Value::as_str)
        .unwrap_or("0");
    let currency = v
        .pointer("/data/immediate_transaction/currency_code")
        .or_else(|| v.pointer("/data/currency_code"))
        .and_then(Value::as_str)
        .unwrap_or("");
    Money {
        amount: amount.to_string(),
        currency: currency.to_string(),
    }
}

/// Unix seconds of an RFC 3339 time as Paddle writes them (`2026-11-12T10:00:00.123456Z`,
/// or with an offset such as `+01:00`).
pub fn unix_time(text: &str) -> Option<i64> {
    let (date, time) = text.trim().split_once(['T', 't', ' '])?;
    let mut d = date.split('-');
    let (y, m, day): (i64, i64, i64) = (
        d.next()?.parse().ok()?,
        d.next()?.parse().ok()?,
        d.next()?.parse().ok()?,
    );
    let (clock, offset) = if let Some(c) = time.strip_suffix(['Z', 'z']) {
        (c, 0)
    } else {
        let at = time.rfind(['+', '-'])?;
        let (c, o) = time.split_at(at);
        let sign = if o.starts_with('-') { -1 } else { 1 };
        let (oh, om) = o[1..].split_once(':')?;
        (
            c,
            sign * (oh.parse::<i64>().ok()? * 3600 + om.parse::<i64>().ok()? * 60),
        )
    };
    let mut c = clock.split(':');
    let (h, min): (i64, i64) = (c.next()?.parse().ok()?, c.next()?.parse().ok()?);
    let s: i64 = c.next()?.split('.').next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) {
        return None;
    }
    // Days from 1970-01-01 of a civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + min * 60 + s - offset)
}

fn customer_id(v: &Value) -> Result<String, String> {
    v.pointer("/data/id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "Paddle made a customer without an id".to_string())
}

fn checkout(v: &Value) -> Result<Checkout, String> {
    let transaction_id = v
        .pointer("/data/id")
        .and_then(Value::as_str)
        .ok_or("Paddle made a transaction without an id")?;
    let url = v
        .pointer("/data/checkout/url")
        .and_then(Value::as_str)
        .filter(|u| !u.is_empty())
        .ok_or("Paddle made a transaction without a checkout address: is the default payment link set?")?;
    Ok(Checkout {
        transaction_id: transaction_id.to_string(),
        url: url.to_string(),
    })
}

/// A value for a query string: everything but letters, digits and `-._~` escaped.
fn query_value(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "pdl_ntfset_01test_secret";

    fn sign(ts: i64, body: &[u8], secret: &str) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{ts}:").as_bytes());
        mac.update(body);
        let hex: String = mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        format!("ts={ts};h1={hex}")
    }

    #[test]
    fn a_body_signed_with_our_secret_is_taken() {
        let body = br#"{"event_id":"evt_1"}"#;
        let header = sign(1_700_000_000, body, SECRET);
        assert_eq!(
            verify_signature(&header, body, SECRET, 1_700_000_003),
            Ok(())
        );
    }

    #[test]
    fn a_changed_body_or_another_secret_is_refused() {
        let body = br#"{"event_id":"evt_1"}"#;
        let header = sign(1_700_000_000, body, SECRET);
        assert_eq!(
            verify_signature(&header, br#"{"event_id":"evt_2"}"#, SECRET, 1_700_000_000),
            Err(SignatureError::Mismatch)
        );
        assert_eq!(
            verify_signature(&header, body, "pdl_ntfset_other", 1_700_000_000),
            Err(SignatureError::Mismatch)
        );
    }

    #[test]
    fn one_matching_signature_of_several_is_enough() {
        let body = b"{}";
        let good = sign(1_700_000_000, body, SECRET);
        let h1 = good.split("h1=").nth(1).unwrap();
        let header = format!("ts=1700000000;h1={};h1={h1}", "ab".repeat(32));
        assert_eq!(
            verify_signature(&header, body, SECRET, 1_700_000_000),
            Ok(())
        );
    }

    #[test]
    fn an_old_or_malformed_signature_is_refused() {
        let body = b"{}";
        let header = sign(1_700_000_000, body, SECRET);
        assert_eq!(
            verify_signature(
                &header,
                body,
                SECRET,
                1_700_000_000 + SIGNATURE_TOLERANCE + 1
            ),
            Err(SignatureError::Stale)
        );
        for bad in ["", "h1=00", "ts=soon;h1=00", "ts=1700000000"] {
            assert_eq!(
                verify_signature(bad, body, SECRET, 1_700_000_000),
                Err(SignatureError::Malformed),
                "{bad}"
            );
        }
        assert_eq!(
            verify_signature(&header, body, "", 1_700_000_000),
            Err(SignatureError::Malformed)
        );
    }

    #[test]
    fn an_event_is_read_from_its_body() {
        let body = br#"{"event_id":"evt_01","event_type":"transaction.completed",
            "occurred_at":"2026-11-12T10:00:00.000000Z","notification_id":"ntf_01",
            "data":{"id":"txn_01"}}"#;
        let e = Event::parse(body).unwrap();
        assert_eq!(e.id, "evt_01");
        assert_eq!(e.kind, "transaction.completed");
        assert_eq!(e.data["id"], "txn_01");
        assert!(Event::parse(br#"{"event_type":"x","occurred_at":"y"}"#).is_err());
        assert!(Event::parse(b"not json").is_err());
    }

    #[test]
    fn a_transaction_asks_for_automatic_collection_of_its_prices() {
        let body = transaction_body(&[("pri_10", 1)], "ctm_1", json!({ "user_id": "u1" }));
        assert_eq!(
            body["items"][0],
            json!({ "price_id": "pri_10", "quantity": 1 })
        );
        assert_eq!(body["customer_id"], "ctm_1");
        assert_eq!(body["collection_mode"], "automatic");
        assert_eq!(body["custom_data"]["user_id"], "u1");
    }

    #[test]
    fn a_transaction_without_a_checkout_address_is_an_error() {
        let made = json!({ "data": { "id": "txn_1",
            "checkout": { "url": "https://store.tinker.click/pay?_ptxn=txn_1" } } });
        assert_eq!(
            checkout(&made).unwrap(),
            Checkout {
                transaction_id: "txn_1".into(),
                url: "https://store.tinker.click/pay?_ptxn=txn_1".into()
            }
        );
        let no_link = json!({ "data": { "id": "txn_1", "checkout": null } });
        assert!(checkout(&no_link)
            .unwrap_err()
            .contains("default payment link"));
    }

    #[test]
    fn paddle_errors_say_their_detail() {
        let r = refused(
            409,
            &json!({ "error": { "type": "request_error", "code": "customer_already_exists",
                                "detail": "customer email conflicts with customer of id ctm_1" } }),
        );
        assert_eq!(r.code, "customer_already_exists");
        assert!(r.message.contains("ctm_1"));
        assert_eq!(refused(502, &Value::Null).message, "Paddle answered 502");
    }

    #[test]
    fn paddle_times_are_read_as_unix_seconds() {
        assert_eq!(unix_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            unix_time("2026-11-12T10:00:00.123456Z"),
            Some(1_794_477_600)
        );
        assert_eq!(unix_time("2026-11-12T11:00:00+01:00"), Some(1_794_477_600));
        assert_eq!(unix_time("2024-02-29T00:00:00Z"), Some(1_709_164_800));
        assert_eq!(unix_time("soon"), None);
        assert_eq!(unix_time("2026-13-01T00:00:00Z"), None);
    }

    #[test]
    fn a_change_is_prorated_now_and_its_cost_read_from_the_preview() {
        let body = change_body("pri_pro");
        assert_eq!(body["proration_billing_mode"], "prorated_immediately");
        assert_eq!(body["on_payment_failure"], "prevent_change");
        assert_eq!(
            body["items"],
            json!([{ "price_id": "pri_pro", "quantity": 1 }])
        );
        let preview = json!({ "data": { "currency_code": "USD", "immediate_transaction":
            { "currency_code": "USD", "details": { "totals": { "grand_total": "1550" } } } } });
        assert_eq!(due_now(&preview).shown(), "15.50 USD");
        let none = json!({ "data": { "currency_code": "EUR", "immediate_transaction": null } });
        assert_eq!(due_now(&none).shown(), "0.00 EUR");
        // A downgrade: the immediate transaction is zero, the summary says the credit.
        let down = json!({ "data": {
            "immediate_transaction": { "currency_code": "USD", "details": { "totals": { "grand_total": "0" } } },
            "update_summary": { "result": { "action": "credit", "amount": "1500", "currency_code": "USD" } } } });
        assert_eq!(due_now(&down).shown(), "-15.00 USD");
        let up = json!({ "data": {
            "update_summary": { "result": { "action": "charge", "amount": "1550", "currency_code": "USD" } } } });
        assert_eq!(due_now(&up).shown(), "15.50 USD");
    }

    #[test]
    fn query_values_are_escaped() {
        assert_eq!(query_value("a+b@x.com"), "a%2Bb%40x.com");
    }
}
