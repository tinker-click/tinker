//! The billing pages and the app's routes to them (`docs/PAYMENTS-DESIGN.md`).
//!
//! The app asks for a one-time link (`POST /v1/billing/link`) and opens it in the system
//! browser. The link signs the browser in to the billing page for a while (a cookie),
//! where the person picks a plan or a credit pack. The server makes the Paddle transaction and
//! sends the browser to Paddle's checkout on `/pay`, the account's default payment link.
//! What was bought is credited when Paddle's webhook says it was paid (`auth::billing`),
//! never from the browser.
//!
//! The pages are served from the checkout page's host (`store.tinker.click`), which
//! Paddle approved; the server answers to it as to any other address.

use crate::{
    auth::{
        billing::{PaddleConfig, SESSION_SECONDS},
        metering::format_usd,
        store_billing::Store,
        Auth,
    },
    blocking, escape, failure, page, App,
};
use axum::{
    extract::{Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Extension, Form, Json,
};
use serde::Deserialize;
use serde_json::json;
use tenkts_store::api::AuthUser;

const COOKIE: &str = "tinker_billing";
/// Over https: a cookie no other host on the domain can set.
const COOKIE_HOST: &str = "__Host-tinker_billing";

/// Said when the server does not sell anything.
const NOT_SET_UP: &str = "This server does not take payments.";

fn plain(status: StatusCode, text: &str) -> Response {
    (status, text.to_string()).into_response()
}

/// Whether this person may buy credit: they use the model, and their address is
/// confirmed when the server asks for that.
pub(crate) fn may_buy(app: &App, user: &AuthUser) -> Result<(), &'static str> {
    if !user.role.uses_model() {
        return Err("Guest accounts do not use the model, so they need no credit.");
    }
    if app.auth.awaits_verification(&user.id) {
        return Err("Confirm your email address before buying credit.");
    }
    Ok(())
}

/// `GET /v1/billing`: what the app shows of someone's plan and credit, and whether the
/// server sells anything: through Paddle (`payments`), and in the mobile apps through
/// each store (`stores`, with the account token the app gives the store).
pub(crate) async fn summary(
    State(app): State<App>,
    Extension(user): Extension<AuthUser>,
) -> Response {
    let auth = app.auth.clone();
    match blocking(move || summary_of(&auth, &user)).await {
        Ok(Ok(v)) => ([(header::CACHE_CONTROL, "no-store")], Json(v)).into_response(),
        Ok(Err(e)) => failure(e),
        Err(r) => r,
    }
}

/// The body of `GET /v1/billing`, which the store purchase routes answer with too.
pub(crate) fn summary_of(auth: &Auth, user: &AuthUser) -> Result<serde_json::Value, String> {
    let payments = auth.paddle_config()?.ready();
    let plan = auth.plan_of(&user.id)?;
    let (plan_credit, bought) = auth.credit_of(&user.id)?;
    let subscription = auth.subscription_of(&user.id)?;
    let plans = auth.billing_plans()?;
    let packs = auth.billing_packs()?;
    let packs: Vec<_> = packs
        .iter()
        .map(|p| json!({ "key": p.key, "name": p.name, "credit": format_usd(p.credit) }))
        .collect();
    let plans: Vec<_> = plans
        .iter()
        .map(|p| json!({ "key": p.key, "name": p.name, "monthly_credit": format_usd(p.monthly_credit) }))
        .collect();
    let subscription = subscription.map(|s| {
        json!({ "plan": s.plan, "status": s.status, "period_ends_at": s.period_ends_at,
                "scheduled_change": s.scheduled_change })
    });
    let store_packs = auth.store_packs(None)?;
    let mut stores = serde_json::Map::new();
    for store in Store::ALL {
        let packs: Vec<_> = store_packs
            .iter()
            .filter(|p| p.store == store)
            .map(|p| json!({ "product_id": p.product_id, "name": p.name, "credit": format_usd(p.credit) }))
            .collect();
        // A guest uses no model, so needs no credit.
        let ready = user.role.uses_model()
            && !packs.is_empty()
            && auth.store_problems(store)?.is_empty();
        stores.insert(store.key().into(), json!({ "ready": ready, "packs": packs }));
    }
    let balance = plan_credit.max(0) + bought;
    Ok(json!({
        "payments": payments,
        "plan": plan,
        "balance": format_usd(balance),
        "balance_micros": balance,
        "plan_credit": format_usd(plan_credit),
        "bought_credit": format_usd(bought),
        "subscription": subscription,
        "plans": plans,
        "packs": packs,
        "store_account": auth.store_account(&user.id)?,
        "stores": stores,
    }))
}

/// `POST /v1/billing/link`: a link that opens the billing page, signed in as the person
/// asking, once. 503 when the server does not take payments.
pub(crate) async fn link(State(app): State<App>, Extension(user): Extension<AuthUser>) -> Response {
    let made = blocking(
        move || -> Result<Result<String, (StatusCode, &'static str)>, String> {
            let config = app.auth.paddle_config()?;
            let Some(origin) = config.store_origin().filter(|_| config.ready()) else {
                return Ok(Err((StatusCode::SERVICE_UNAVAILABLE, NOT_SET_UP)));
            };
            if let Err(why) = may_buy(&app, &user) {
                return Ok(Err((StatusCode::FORBIDDEN, why)));
            }
            let token = app.auth.new_billing_link(&user.id)?;
            Ok(Ok(format!("{origin}/billing?t={token}")))
        },
    )
    .await;
    match made {
        Ok(Ok(Ok(url))) => (
            [(header::CACHE_CONTROL, "no-store")],
            Json(json!({ "url": url })),
        )
            .into_response(),
        Ok(Ok(Err((status, why)))) => plain(status, why),
        Ok(Err(e)) => failure(e),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
pub(crate) struct LinkQuery {
    #[serde(default)]
    t: String,
}

fn session_cookie(headers: &HeaderMap) -> String {
    let Some(all) = headers.get(header::COOKIE).and_then(|v| v.to_str().ok()) else {
        return String::new();
    };
    let named = |want: &str| {
        all.split(';')
            .filter_map(|one| one.split_once('='))
            .find(|(name, _)| name.trim() == want)
            .map(|(_, value)| value.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    named(COOKIE_HOST)
        .or_else(|| named(COOKIE))
        .unwrap_or_default()
}

/// What every form of the billing pages sends back (`key`): made from the session, which
/// only this server and the browser's cookie jar know. The cookie alone is not enough to
/// buy or change a plan: a page elsewhere on the same site (a published app, say) can
/// make the browser post here with the cookie, but cannot read this.
fn form_key(session: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(format!("tinker billing form:{session}").as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Whether a form came from a billing page of this session. Without a session the answer
/// is yes: there is nobody to act for, and the person is told the link has expired.
fn from_our_page(session: &str, key: &str) -> bool {
    let want = form_key(session);
    session.is_empty()
        || (want.len() == key.len()
            && want
                .bytes()
                .zip(key.bytes())
                .fold(0u8, |acc, (x, y)| acc | (x ^ y))
                == 0)
}

fn not_our_page() -> Response {
    page(
        StatusCode::FORBIDDEN,
        "en",
        "That did not come from the billing page",
        "<p>Nothing changed. Choose Plan and credit in Tinker to open the page again.</p>",
    )
}

fn expired() -> Response {
    page(
        StatusCode::UNAUTHORIZED,
        "en",
        "This link does not work",
        "<p>It has expired or was already used. Choose Plan and credit in Tinker to open the page again.</p>",
    )
}

/// `GET /billing`: with `?t=` from the app, sign the browser in and come back without
/// it (so the link is not left in the address bar or the history); then the page.
pub(crate) async fn page_get(
    State(app): State<App>,
    headers: HeaderMap,
    Query(q): Query<LinkQuery>,
) -> Response {
    let auth = app.auth.clone();
    if !q.t.is_empty() {
        let token = q.t.clone();
        let opened = blocking(move || {
            let session = auth.open_billing_link(&token)?;
            Ok::<_, String>((session, auth.paddle_config()?))
        })
        .await;
        return match opened {
            Ok(Ok((Some(session), config))) => {
                let secure = config.checkout_url.starts_with("https://");
                let cookie = format!(
                    "{}={session}; Path=/; HttpOnly; SameSite=Lax; Max-Age={SESSION_SECONDS}{}",
                    if secure { COOKIE_HOST } else { COOKIE },
                    if secure { "; Secure" } else { "" }
                );
                let mut r =
                    (StatusCode::SEE_OTHER, [(header::LOCATION, "/billing")]).into_response();
                if let Ok(v) = HeaderValue::from_str(&cookie) {
                    r.headers_mut().insert(header::SET_COOKIE, v);
                }
                r.headers_mut()
                    .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                r
            }
            Ok(Ok((None, _))) => expired(),
            Ok(Err(e)) => failure(e),
            Err(r) => r,
        };
    }
    let session = session_cookie(&headers);
    let key_of_forms = form_key(&session);
    let shown = blocking(move || -> Result<Option<String>, String> {
        let Some(user) = auth.billing_session_user(&session) else {
            return Ok(None);
        };
        let (plan_credit, bought) = auth.credit_of(&user.id)?;
        let packs = auth.billing_packs()?;
        let plans = auth.billing_plans()?;
        let subscription = auth.subscription_of(&user.id)?.filter(|s| s.standing());
        let button = |field: &str, key: &str, label: String| {
            form_button("/billing/buy", field, key, &label, &key_of_forms)
        };
        let mut body = format!(
            "<p>{} has <b>{}</b> of credit",
            escape(&user.email),
            escape(&format_usd(plan_credit.max(0) + bought))
        );
        if plan_credit > 0 {
            body += &format!(
                ": {} from the plan, until it renews, and {} bought",
                escape(&format_usd(plan_credit)),
                escape(&format_usd(bought))
            );
        }
        body += ".</p>";
        match &subscription {
            Some(s) => {
                let name = plans.iter().find(|p| p.key == s.plan).map_or(s.plan.as_str(), |p| p.name.as_str());
                let when = s.period_ends_at.split('T').next().unwrap_or("");
                let state = match (s.status.as_str(), s.scheduled_change.as_str()) {
                    ("active", "cancel") => format!("ends on {when}"),
                    ("active", _) => format!("renews on {when}"),
                    (other, _) => other.replace('_', " "),
                };
                body += &format!("<p>Your plan: <b>{}</b>, {}.</p>", escape(name), escape(&state));
                if s.status == "active" {
                    let others: Vec<_> = plans.iter().filter(|p| p.key != s.plan).collect();
                    if !others.is_empty() {
                        body += "<h2>Change plan</h2>";
                    }
                    for p in others {
                        body += &form_button(
                            "/billing/change",
                            "plan",
                            &p.key,
                            &format!("Switch to {} \u{b7} {} of credit a month", p.name, format_usd(p.monthly_credit)),
                            &key_of_forms,
                        );
                    }
                }
                // A link, not a form: the portal is on Paddle's address, which `page`'s
                // policy lets a link reach but not a form.
                body += "<p><a href=\"/billing/portal\">Manage your subscription</a>: card, invoices, cancelling.</p>";
            }
            None if !plans.is_empty() => {
                body += "<h2>Subscribe</h2>";
                for p in &plans {
                    body += &button("plan", &p.key, format!("{} \u{b7} {} of credit a month", p.name, format_usd(p.monthly_credit)));
                }
            }
            None => {}
        }
        if !packs.is_empty() {
            body += "<h2>Buy credit</h2>";
            for p in &packs {
                body += &button("pack", &p.key, format!("{} \u{b7} {} of credit", p.name, format_usd(p.credit)));
            }
        }
        if packs.is_empty() && plans.is_empty() {
            body += "<p class=\"muted\">Nothing is on sale yet.</p>";
        }
        body += "<p class=\"muted\">Payments are taken by Paddle, our reseller. Credit is added to your account when the payment goes through. \
A plan's credit is set anew each month; bought credit is kept until you use it.</p>";
        Ok(Some(body))
    })
    .await;
    match shown {
        Ok(Ok(Some(body))) => page(StatusCode::OK, "en", "Buy Tinker credit", &body),
        Ok(Ok(None)) => expired(),
        Ok(Err(e)) => failure(e),
        Err(r) => r,
    }
}

/// A button that posts `field=value` to `action`, with the session's `form_key`.
fn form_button(action: &str, field: &str, value: &str, label: &str, key: &str) -> String {
    format!(
        "<form method=\"post\" action=\"{action}\"><input type=\"hidden\" name=\"{field}\" value=\"{}\">\
<input type=\"hidden\" name=\"key\" value=\"{}\"><button type=\"submit\">{}</button></form>",
        escape(value),
        escape(key),
        escape(label)
    )
}

#[derive(Deserialize)]
pub(crate) struct Change {
    plan: String,
    /// Set by the confirmation page's button: change it now. Without it, the cost is shown.
    #[serde(default)]
    confirm: String,
    /// The session's `form_key`.
    #[serde(default)]
    key: String,
}

/// `POST /billing/change`: move an active subscription to another plan. The first press
/// shows what it costs now, prorated over the rest of the period; the second makes the
/// change. The new plan, its model login and its credit come with Paddle's webhooks.
pub(crate) async fn change(
    State(app): State<App>,
    headers: HeaderMap,
    Form(form): Form<Change>,
) -> Response {
    let session = session_cookie(&headers);
    if !from_our_page(&session, &form.key) {
        return not_our_page();
    }
    let key_of_forms = form_key(&session);
    let auth = app.auth.clone();
    let key = form.plan.clone();
    type Ready = (PaddleConfig, crate::auth::billing::Plan, String);
    let ready = blocking(move || -> Result<Result<Ready, Response>, String> {
        let Some(user) = auth.billing_session_user(&session) else {
            return Ok(Err(expired()));
        };
        let config = auth.paddle_config()?;
        let Some(plan) = auth.billing_plan(&key)? else {
            return Ok(Err(page(StatusCode::NOT_FOUND, "en", "That plan is not on sale", "<p>Go back and choose another.</p>")));
        };
        let Some(sub) = auth.subscription_of(&user.id)?.filter(|s| s.status == "active") else {
            return Ok(Err(page(
                StatusCode::CONFLICT,
                "en",
                "No active plan to change",
                "<p>Only an active subscription can change plan. Go back to the billing page to see yours.</p>",
            )));
        };
        if sub.plan == plan.key {
            return Ok(Err(page(StatusCode::CONFLICT, "en", "That is your plan already", "<p>Go back and choose another.</p>")));
        }
        Ok(Ok((config, plan, sub.subscription_id)))
    })
    .await;
    let (config, plan, subscription) = match ready {
        Ok(Ok(Ok(r))) => r,
        Ok(Ok(Err(r))) => return r,
        Ok(Err(e)) => return failure(e),
        Err(r) => return r,
    };
    let Some(paddle) = config.client().filter(|_| config.ready()) else {
        return page(
            StatusCode::SERVICE_UNAVAILABLE,
            "en",
            "Payments are off",
            &format!("<p>{NOT_SET_UP}</p>"),
        );
    };
    let paddle_failed = |e: String| {
        crate::report_server_error("billing", &e, "change plan");
        page(
            StatusCode::BAD_GATEWAY,
            "en",
            "The plan could not change",
            "<p>Paddle did not answer as expected, or the payment was refused. Nothing changed. Try again in a minute.</p>",
        )
    };
    if form.confirm.is_empty() {
        return match paddle.preview_change(&subscription, &plan.price_id).await {
            Ok(mut due) => {
                let credit = due.amount.starts_with('-');
                if credit {
                    due.amount.remove(0);
                }
                let now = if credit {
                    format!(
                        "You get a credit of <b>{}</b> for the rest of this billing period, which Paddle takes off your next payments",
                        escape(&due.shown())
                    )
                } else {
                    format!(
                        "You pay <b>{}</b> now for the rest of this billing period",
                        escape(&due.shown())
                    )
                };
                page(
                    StatusCode::OK,
                    "en",
                    &format!("Switch to {}?", plan.name),
                    &format!(
                        "<p>{now}; after that, the plan's usual price. \
Your plan credit changes by the same share of the difference.</p>\
<form method=\"post\" action=\"/billing/change\"><input type=\"hidden\" name=\"plan\" value=\"{}\">\
<input type=\"hidden\" name=\"confirm\" value=\"1\"><input type=\"hidden\" name=\"key\" value=\"{}\"><button type=\"submit\">Switch to {}</button></form>\
<p class=\"muted\"><a href=\"/billing\">Keep my plan</a></p>",
                        escape(&plan.key),
                        escape(&key_of_forms),
                        escape(&plan.name)
                    ),
                )
            }
            Err(e) => paddle_failed(e),
        };
    }
    match paddle.change_subscription(&subscription, &plan.price_id).await {
        Ok(()) => page(
            StatusCode::OK,
            "en",
            &format!("You are moving to {}", plan.name),
            "<p>Your plan, its model and its credit change as soon as Paddle confirms, usually within a minute. Go back to Tinker; you can close this page.</p>",
        ),
        Err(e) => paddle_failed(e),
    }
}

/// `GET /billing/portal`: Paddle's customer portal for the person signed in to the
/// billing page, where they change their card, see invoices and cancel.
pub(crate) async fn portal(State(app): State<App>, headers: HeaderMap) -> Response {
    let session = session_cookie(&headers);
    let auth = app.auth.clone();
    let found = blocking(
        move || -> Result<Option<(PaddleConfig, Option<String>)>, String> {
            let Some(user) = auth.billing_session_user(&session) else {
                return Ok(None);
            };
            Ok(Some((
                auth.paddle_config()?,
                auth.paddle_customer(&user.id)?,
            )))
        },
    )
    .await;
    let (config, customer) = match found {
        Ok(Ok(Some(r))) => r,
        Ok(Ok(None)) => return expired(),
        Ok(Err(e)) => return failure(e),
        Err(r) => return r,
    };
    let Some(customer) = customer else {
        return page(
            StatusCode::NOT_FOUND,
            "en",
            "Nothing to manage yet",
            "<p>You have not bought anything through Paddle yet.</p>",
        );
    };
    let Some(paddle) = config.client() else {
        return page(
            StatusCode::SERVICE_UNAVAILABLE,
            "en",
            "Payments are off",
            &format!("<p>{NOT_SET_UP}</p>"),
        );
    };
    match paddle.portal_session(&customer).await {
        Ok(url) => (
            StatusCode::SEE_OTHER,
            [
                (header::LOCATION, url),
                (header::CACHE_CONTROL, "no-store".to_string()),
            ],
        )
            .into_response(),
        Err(e) => {
            crate::report_server_error("billing", &e, "portal");
            page(
                StatusCode::BAD_GATEWAY,
                "en",
                "The portal could not open",
                "<p>Paddle did not answer as expected. Try again in a minute.</p>",
            )
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct Buy {
    #[serde(default)]
    pack: String,
    #[serde(default)]
    plan: String,
    /// The session's `form_key`.
    #[serde(default)]
    key: String,
}

/// What a checkout is for: its kind (`pack` or `subscription`), key, Paddle price and
/// the credit it gives.
struct Item {
    kind: &'static str,
    key: String,
    price_id: String,
    credit: i64,
}

/// `POST /billing/buy`: make the Paddle transaction for a pack or a plan and go to its
/// checkout. Someone whose subscription still stands cannot buy a second one.
pub(crate) async fn buy(
    State(app): State<App>,
    headers: HeaderMap,
    Form(form): Form<Buy>,
) -> Response {
    let session = session_cookie(&headers);
    if !from_our_page(&session, &form.key) {
        return not_our_page();
    }
    let auth = app.auth.clone();
    type Ready = (AuthUser, PaddleConfig, Item, Option<String>);
    let ready = blocking(move || -> Result<Result<Ready, Response>, String> {
        let Some(user) = auth.billing_session_user(&session) else {
            return Ok(Err(expired()));
        };
        let config = auth.paddle_config()?;
        if !config.ready() {
            return Ok(Err(page(
                StatusCode::SERVICE_UNAVAILABLE,
                "en",
                "Payments are off",
                &format!("<p>{NOT_SET_UP}</p>"),
            )));
        }
        let gone = || {
            page(
                StatusCode::NOT_FOUND,
                "en",
                "That is not on sale",
                "<p>Go back and choose another.</p>",
            )
        };
        let item = if !form.plan.is_empty() {
            let Some(plan) = auth.billing_plan(&form.plan)? else {
                return Ok(Err(gone()));
            };
            if let Some(s) = auth.subscription_of(&user.id)?.filter(|s| s.standing()) {
                return Ok(Err(page(
                    StatusCode::CONFLICT,
                    "en",
                    "You already have a plan",
                    &format!(
                        "<p>Your {} plan is {}. Go back to the billing page to see it.</p>",
                        escape(&s.plan),
                        escape(&s.status.replace('_', " "))
                    ),
                )));
            }
            Item {
                kind: "subscription",
                key: plan.key,
                price_id: plan.price_id,
                credit: plan.monthly_credit,
            }
        } else {
            let Some(pack) = auth.billing_pack(&form.pack)? else {
                return Ok(Err(gone()));
            };
            Item {
                kind: "pack",
                key: pack.key,
                price_id: pack.price_id,
                credit: pack.credit,
            }
        };
        let customer = auth.paddle_customer(&user.id)?;
        Ok(Ok((user, config, item, customer)))
    })
    .await;
    let (user, config, item, customer) = match ready {
        Ok(Ok(Ok(r))) => r,
        Ok(Ok(Err(r))) => return r,
        Ok(Err(e)) => return failure(e),
        Err(r) => return r,
    };
    if let Err(why) = may_buy(&app, &user) {
        return page(
            StatusCode::FORBIDDEN,
            "en",
            "You cannot buy credit",
            &format!("<p>{}</p>", escape(why)),
        );
    }
    let Some(paddle) = config.client() else {
        return failure("the Paddle settings changed".into());
    };
    let paddle_failed = |e: String| {
        crate::report_server_error("billing", &e, "buy");
        page(
            StatusCode::BAD_GATEWAY,
            "en",
            "The payment could not start",
            "<p>Paddle did not answer as expected. Try again in a minute.</p>",
        )
    };
    let customer = match customer {
        Some(c) => c,
        None => match paddle
            .customer_for(&user.email, json!({ "user_id": user.id }))
            .await
        {
            Ok(c) => {
                let (auth, id, c2) = (app.auth.clone(), user.id.clone(), c.clone());
                if let Ok(Err(e)) = blocking(move || auth.save_paddle_customer(&id, &c2)).await {
                    return failure(e);
                }
                c
            }
            Err(e) => return paddle_failed(e),
        },
    };
    let made = paddle
        .create_transaction(
            &[(&item.price_id, 1)],
            &customer,
            // A subscription copies this to its own custom_data, so renewals carry it too.
            json!({ "user_id": user.id, "kind": item.kind, "item": item.key }),
        )
        .await;
    let checkout = match made {
        Ok(c) => c,
        Err(e) => return paddle_failed(e),
    };
    let (auth, id, txn) = (
        app.auth.clone(),
        user.id.clone(),
        checkout.transaction_id.clone(),
    );
    match blocking(move || auth.record_purchase(&txn, &id, item.kind, &item.key, &item.price_id, item.credit)).await
    {
        Ok(Ok(())) => (StatusCode::SEE_OTHER, [(header::LOCATION, checkout.url)]).into_response(),
        Ok(Err(e)) => failure(e),
        Err(r) => r,
    }
}

/// `GET /pay`: Paddle's checkout, for the transaction in `?_ptxn=`. Paddle.js opens it by
/// itself once initialised, and comes back to `/pay/done` when it is paid. The page loads
/// Paddle's script and frames, so it has a policy of its own, looser than `page`'s.
pub(crate) async fn pay(State(app): State<App>) -> Response {
    let auth = app.auth.clone();
    let config = match blocking(move || auth.paddle_config()).await {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => return failure(e),
        Err(r) => return r,
    };
    let (Some(env), Some(origin)) = (config.environment, config.store_origin()) else {
        return page(
            StatusCode::SERVICE_UNAVAILABLE,
            "en",
            "Payments are off",
            &format!("<p>{NOT_SET_UP}</p>"),
        );
    };
    let sandbox = if env == crate::paddle::Environment::Sandbox {
        "Paddle.Environment.set(\"sandbox\");"
    } else {
        ""
    };
    // As JSON, so nothing in a setting can end the script.
    let token = serde_json::to_string(&config.client_token)
        .unwrap_or_default()
        .replace('<', "\\u003c");
    let done = serde_json::to_string(&format!("{origin}/pay/done"))
        .unwrap_or_default()
        .replace('<', "\\u003c");
    let html = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"robots\" content=\"noindex\">\
<title>Checkout \u{b7} Tinker click</title>\
<style>body{{font:15px/1.55 system-ui,sans-serif;text-align:center;padding:48px 16px;background:#eee9e2;color:#121212}}\
@media (prefers-color-scheme:dark){{body{{background:#0e0e0f;color:#eee9e2}}}}</style></head>\
<body><p>Opening the checkout\u{2026}</p><noscript><p>The checkout needs JavaScript.</p></noscript>\
<script src=\"https://cdn.paddle.com/paddle/v2/paddle.js\"></script>\
<script>{sandbox}Paddle.Initialize({{token:{token},checkout:{{settings:{{successUrl:{done}}}}}}});</script>\
</body></html>"
    );
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_FRAME_OPTIONS, "DENY"),
            (header::CONTENT_SECURITY_POLICY, "frame-ancestors 'none'"),
        ],
        html,
    )
        .into_response()
}

/// `GET /pay/done`: where Paddle sends the browser after paying.
pub(crate) async fn done() -> Response {
    page(
        StatusCode::OK,
        "en",
        "Thank you",
        "<p>Your credit is added as soon as Paddle confirms the payment, usually within a minute. Go back to Tinker; you can close this page.</p>",
    )
}
