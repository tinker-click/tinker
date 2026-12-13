//! The mobile apps' in-app purchases (`docs/MOBILE-CREDIT-DESIGN.md`): the routes the
//! apps send a purchase to once the store took the payment, and the ones the stores
//! tell of refunds on.
//!
//! The server never believes the app about a purchase: it asks the store (`stores`),
//! checks that the purchase is a pack it sells, for this app and this account, and
//! credits it once (`auth::store_billing`). Retrying is always safe, so the apps send
//! a purchase again until they get an answer.

use crate::{
    auth::{
        metering::format_usd,
        store_billing::{Credited, Store, StorePurchase},
        Auth,
    },
    billing_pages::{may_buy, summary_of},
    blocking, failure, report_server_error,
    stores::{jws_payload, Lookup},
    App,
};
use axum::{
    body::Bytes,
    extract::{Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Extension, Json,
};
use base64::Engine as _;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use tenkts_store::api::AuthUser;

/// How far back the sweep asks Google for voided purchases: all Google keeps.
const VOIDED_DAYS: i64 = 30;
/// How often the sweep runs by itself while Google is set up.
const SWEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(60 * 60);

fn plain(status: StatusCode, text: &str) -> Response {
    (status, text.to_string()).into_response()
}

fn sha256_hex(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Compare without stopping at the first difference.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// The answer to a purchase the store confirmed: credit it once, then the billing
/// summary with what this call `added` (`$0.00` when it was credited before).
async fn credit(app: &App, user: AuthUser, purchase: StorePurchase) -> Response {
    let auth = app.auth.clone();
    let done = blocking(move || -> Result<Result<Value, Credited>, String> {
        let added = match auth.credit_store_purchase(&user.id, &purchase)? {
            Credited::Added(n) => n,
            Credited::Already => 0,
            other => {
                if other == Credited::WrongAccount {
                    report_server_error(
                        "billing",
                        &format!(
                            "{} was sent by {}, but the store has it for another account token (\"{}\")",
                            purchase.transaction_id, user.email, purchase.account_token
                        ),
                        "store purchase",
                    );
                }
                return Ok(Err(other));
            }
        };
        let mut v = summary_of(&auth, &user)?;
        v["added"] = json!(format_usd(added));
        Ok(Ok(v))
    })
    .await;
    match done {
        Ok(Ok(Ok(v))) => ([(header::CACHE_CONTROL, "no-store")], Json(v)).into_response(),
        Ok(Ok(Err(Credited::OtherAccount))) => plain(
            StatusCode::CONFLICT,
            "This purchase was already added to another Tinker account.",
        ),
        Ok(Ok(Err(Credited::WrongAccount))) => plain(
            StatusCode::PAYMENT_REQUIRED,
            "This purchase was not made for this Tinker account.",
        ),
        Ok(Ok(Err(_))) => plain(
            StatusCode::PAYMENT_REQUIRED,
            "Tinker does not sell this product.",
        ),
        Ok(Err(e)) => failure(e),
        Err(r) => r,
    }
}

/// Whether this person may buy, and the store's settings: `Err` is the answer.
// The error is a ready-made HTTP response, returned straight to the client.
#[allow(clippy::result_large_err)]
async fn setup<T: Send + 'static>(
    app: &App,
    user: &AuthUser,
    config: impl FnOnce(&Auth) -> Result<Option<T>, String> + Send + 'static,
    not_set_up: &'static str,
) -> Result<T, Response> {
    let (auth, app2, user) = (app.auth.clone(), app.clone(), user.clone());
    let found = blocking(move || -> Result<Result<Option<T>, &'static str>, String> {
        if let Err(why) = may_buy(&app2, &user) {
            return Ok(Err(why));
        }
        Ok(Ok(config(&auth)?))
    })
    .await?;
    match found {
        Ok(Ok(Some(client))) => Ok(client),
        Ok(Ok(None)) => Err(plain(StatusCode::SERVICE_UNAVAILABLE, not_set_up)),
        Ok(Err(why)) => Err(plain(StatusCode::FORBIDDEN, why)),
        Err(e) => Err(failure(e)),
    }
}

#[derive(Deserialize)]
pub(crate) struct AppleBody {
    #[serde(default)]
    transaction_id: String,
}

/// The checks of an App Store transaction, as Apple has it: the purchase to credit,
/// or why it is not one (402).
fn apple_purchase(
    t: &Value,
    id: &str,
    bundle_id: &str,
    environment: &str,
) -> Result<StorePurchase, &'static str> {
    let text = |k: &str| t[k].as_str().unwrap_or("").to_string();
    if text("transactionId") != id {
        return Err("The App Store sent another purchase.");
    }
    if text("bundleId") != bundle_id {
        return Err("This purchase is for another app.");
    }
    if text("type") != "Consumable" {
        return Err("This is not a Tinker credit pack.");
    }
    if !t["revocationDate"].is_null() {
        return Err("This purchase was refunded.");
    }
    Ok(StorePurchase {
        store: Store::Apple,
        transaction_id: format!("apple:{id}"),
        product_id: text("productId"),
        account_token: text("appAccountToken"),
        // Apple's price is in thousandths of the currency's unit.
        amount: t["price"]
            .as_i64()
            .map(|p| p.to_string())
            .unwrap_or_default(),
        currency: text("currency"),
        environment: environment.into(),
        store_token: String::new(),
    })
}

/// `POST /v1/billing/apple` `{transaction_id}`: credit an App Store purchase.
pub(crate) async fn apple(
    State(app): State<App>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<AppleBody>,
) -> Response {
    let id = body.transaction_id.trim().to_string();
    if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_digit()) {
        return plain(StatusCode::BAD_REQUEST, "a transaction_id is digits");
    }
    let found = setup(
        &app,
        &user,
        |auth| {
            let c = auth.apple_config()?;
            Ok(c.client().map(|client| (client, c.bundle_id)))
        },
        "This server does not sell credit through the App Store.",
    )
    .await;
    let (client, bundle_id) = match found {
        Ok(c) => c,
        Err(r) => return r,
    };
    let (t, environment) = match client.transaction(&id).await {
        Ok(Lookup::Found(t, env)) => (t, env),
        Ok(Lookup::Unknown) => {
            return plain(
                StatusCode::PAYMENT_REQUIRED,
                "The App Store does not know this purchase.",
            )
        }
        Err(e) => {
            report_server_error("billing", &e, "POST /v1/billing/apple");
            return plain(
                StatusCode::BAD_GATEWAY,
                "The App Store could not be reached. Try again later.",
            );
        }
    };
    match apple_purchase(&t, &id, &bundle_id, environment) {
        Ok(purchase) => credit(&app, user, purchase).await,
        Err(why) => plain(StatusCode::PAYMENT_REQUIRED, why),
    }
}

#[derive(Deserialize)]
pub(crate) struct GoogleBody {
    #[serde(default)]
    product_id: String,
    #[serde(default)]
    purchase_token: String,
}

/// `POST /v1/billing/google` `{product_id, purchase_token}`: credit a Google Play
/// purchase, then consume it, which a repeat of one already credited does again.
pub(crate) async fn google(
    State(app): State<App>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<GoogleBody>,
) -> Response {
    let product = body.product_id.trim().to_string();
    let token = body.purchase_token.trim().to_string();
    if product.is_empty() || token.is_empty() || token.len() > 4096 {
        return plain(
            StatusCode::BAD_REQUEST,
            "a product_id and a purchase_token are needed",
        );
    }
    let client = match setup(
        &app,
        &user,
        |auth| Ok(auth.google_config()?.client()),
        "This server does not sell credit through Google Play.",
    )
    .await
    {
        Ok(c) => c,
        Err(r) => return r,
    };
    let (p, environment) = match client.purchase(&product, &token).await {
        Ok(Lookup::Found(p, env)) => (p, env),
        Ok(Lookup::Unknown) => {
            return plain(
                StatusCode::PAYMENT_REQUIRED,
                "Google Play does not know this purchase.",
            )
        }
        Err(e) => {
            report_server_error("billing", &e, "POST /v1/billing/google");
            return plain(
                StatusCode::BAD_GATEWAY,
                "Google Play could not be reached. Try again later.",
            );
        }
    };
    match p["purchaseState"].as_i64() {
        Some(0) => {}
        // Paid for later (cash, a bank transfer): the app sends it again once it is.
        Some(2) => return (StatusCode::ACCEPTED, Json(json!({ "pending": true }))).into_response(),
        _ => return plain(StatusCode::PAYMENT_REQUIRED, "This purchase was cancelled."),
    }
    if p["productId"].as_str().is_some_and(|id| id != product) {
        return plain(
            StatusCode::PAYMENT_REQUIRED,
            "Google Play has this purchase for another product.",
        );
    }
    let text = |k: &str| p[k].as_str().unwrap_or("").to_string();
    let order = text("orderId");
    let purchase = StorePurchase {
        store: Store::Google,
        transaction_id: if order.is_empty() {
            format!("google:{}", sha256_hex(&token))
        } else {
            format!("google:{order}")
        },
        product_id: product.clone(),
        account_token: text("obfuscatedExternalAccountId"),
        // Google's purchase does not say what was paid.
        amount: String::new(),
        currency: String::new(),
        environment: environment.into(),
        store_token: token.clone(),
    };
    let answer = credit(&app, user, purchase).await;
    // Consumed once credited, also on a repeat whose consuming failed before. If it
    // fails again the credit stays, and the app sends it again on its next launch.
    if answer.status() == StatusCode::OK && p["consumptionState"].as_i64() != Some(1) {
        if let Err(e) = client.consume(&product, &token).await {
            report_server_error("billing", &e, "consume");
        }
    }
    answer
}

#[derive(Deserialize)]
struct AppleNotice {
    #[serde(default, rename = "signedPayload")]
    signed_payload: String,
}

/// `POST /v1/apple/notifications`: App Store Server Notifications V2. The payload is
/// read without trusting it, only to learn which transaction to ask Apple about; a
/// refund is acted on only when Apple itself shows the transaction revoked. Always
/// 200, so Apple does not keep sending it.
pub(crate) async fn apple_notification(State(app): State<App>, body: Bytes) -> Response {
    if let Err(e) = apple_notice(&app.auth, &body).await {
        report_server_error("billing", &e, "POST /v1/apple/notifications");
    }
    StatusCode::OK.into_response()
}

async fn apple_notice(auth: &Arc<Auth>, body: &[u8]) -> Result<(), String> {
    let notice: AppleNotice =
        serde_json::from_slice(body).map_err(|e| format!("not an App Store notification: {e}"))?;
    let payload =
        jws_payload(&notice.signed_payload).ok_or("an App Store notification without a payload")?;
    let kind = payload["notificationType"].as_str().unwrap_or("");
    let id = payload["data"]["signedTransactionInfo"]
        .as_str()
        .and_then(jws_payload)
        .and_then(|t| t["transactionId"].as_str().map(str::to_string))
        .unwrap_or_default();
    match kind {
        "REFUND" | "REVOKE" if !id.is_empty() => {}
        // Apple gave the money back to us: the credit was taken back and is not given
        // again by itself, as for Paddle's reversals.
        "REFUND_REVERSED" => {
            report_server_error(
                "billing",
                &format!("Apple reversed the refund of apple:{id}; its credit was taken back, so look at the account"),
                "REFUND_REVERSED",
            );
            return Ok(());
        }
        // CONSUMPTION_REQUEST is answered with nothing, which Apple allows.
        _ => return Ok(()),
    }
    let a = auth.clone();
    let config = tokio::task::spawn_blocking(move || a.apple_config())
        .await
        .map_err(|e| e.to_string())??;
    let Some(client) = config.client() else {
        return Err(format!(
            "App Store {kind} for {id}, but the App Store is not set up"
        ));
    };
    let Lookup::Found(t, _) = client.transaction(&id).await? else {
        return Err(format!(
            "App Store {kind} for {id}, which Apple does not know"
        ));
    };
    if t["revocationDate"].is_null() || t["bundleId"].as_str() != Some(config.bundle_id.as_str()) {
        return Ok(());
    }
    let a = auth.clone();
    tokio::task::spawn_blocking(move || {
        a.refund_store_purchase(
            &format!("apple:{id}"),
            &format!("apple-refund:{id}"),
            "App Store refund",
        )
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(())
}

#[derive(Deserialize)]
pub(crate) struct GoogleQuery {
    #[serde(default)]
    k: String,
}

/// `POST /v1/google/notifications?k=<notify-secret>`: Google Play's real-time developer
/// notifications, pushed by Pub/Sub. A voided purchase wakes the sweep, which asks
/// Google for the voids itself; what the notice says is not trusted on its own.
pub(crate) async fn google_notification(
    State(app): State<App>,
    Query(q): Query<GoogleQuery>,
    body: Bytes,
) -> Response {
    let auth = app.auth.clone();
    let secret = blocking(move || auth.google_config().map(|c| c.notify_secret)).await;
    let secret = match secret {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return failure(e),
        Err(r) => return r,
    };
    if secret.is_empty() || !same(&secret, &q.k) {
        return plain(StatusCode::FORBIDDEN, "not a notification for this server");
    }
    let notice = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|v| {
            base64::engine::general_purpose::STANDARD
                .decode(v["message"]["data"].as_str()?)
                .ok()
        })
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .unwrap_or(Value::Null);
    if !notice["voidedPurchaseNotification"].is_null() {
        if let Err(e) = google_sweep(app.auth.clone()).await {
            report_server_error("billing", &e, "voided purchases");
        }
    }
    StatusCode::OK.into_response()
}

/// Ask Google for the one-time purchases voided in the last 30 days, and take back the
/// credit of each we credited, once. Returns how many were taken back now.
pub async fn google_sweep(auth: Arc<Auth>) -> Result<usize, String> {
    let a = auth.clone();
    let config = tokio::task::spawn_blocking(move || a.google_config())
        .await
        .map_err(|e| e.to_string())??;
    let Some(client) = config.client() else {
        return Ok(0);
    };
    let voided = client
        .voided_since(crate::auth::now() - VOIDED_DAYS * 86400)
        .await?;
    tokio::task::spawn_blocking(move || -> Result<usize, String> {
        let mut taken = 0;
        for v in voided {
            let Some(txn) = auth.google_purchase_for(&v.order_id, &v.purchase_token)? else {
                continue;
            };
            let void_id = if v.order_id.is_empty() {
                sha256_hex(&v.purchase_token)
            } else {
                v.order_id.clone()
            };
            let done = auth.refund_store_purchase(
                &txn,
                &format!("google-void:{void_id}"),
                "Google Play void",
            )?;
            if done.contains("took back") {
                taken += 1;
            }
        }
        Ok(taken)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Sweep Google's voided purchases every hour while Google Play is set up (checked each
/// time, so setting it up needs no restart). The notifications only make it sooner.
pub fn start_store_sweeps(auth: Arc<Auth>) {
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        loop {
            let a = auth.clone();
            let ready = tokio::task::spawn_blocking(move || {
                a.google_config().map(|c| c.problems().is_empty())
            })
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or(false);
            if ready {
                if let Err(e) = google_sweep(auth.clone()).await {
                    report_server_error("billing", &e, "voided purchases");
                }
            }
            tokio::time::sleep(SWEEP_EVERY).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_apple_transaction_is_checked_before_it_is_credited() {
        let good = json!({ "transactionId": "7", "bundleId": "com.x", "type": "Consumable",
                           "productId": "tinker.credit.10", "appAccountToken": "t", "price": 11990,
                           "currency": "USD" });
        let p = apple_purchase(&good, "7", "com.x", "sandbox").unwrap();
        assert_eq!(p.transaction_id, "apple:7");
        assert_eq!(
            (p.amount.as_str(), p.account_token.as_str()),
            ("11990", "t")
        );
        let with = |k: &str, v: Value| {
            let mut t = good.clone();
            t[k] = v;
            apple_purchase(&t, "7", "com.x", "sandbox").unwrap_err()
        };
        assert!(with("bundleId", json!("com.y")).contains("another app"));
        assert!(with("type", json!("Auto-Renewable Subscription")).contains("not"));
        assert!(with("revocationDate", json!(1)).contains("refunded"));
        assert!(with("transactionId", json!("8")).contains("another"));
    }
}
