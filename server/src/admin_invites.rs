//! Invite codes over HTTP, for administrators only (`auth/invites.rs`,
//! `docs/INVITE-CODES-DESIGN.md`): what `tinker-cli invites` does, for an app made in
//! Tinker. The account's role is read with its token on every request, so someone who is
//! no longer an administrator is refused at once. Anyone else gets 403; a refusal is 422
//! with the reason as plain text, and a batch that is not there is 404.
//!
//! The codes of a new batch are in the answer to `POST /v1/admin/invites` and never again.
//! Each change is noted in the audit log like `tinker-cli`'s, without the codes.

use crate::{blocking, failure, App};
use axum::{
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Extension, Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use tenkts_store::api::{AuthUser, Role};

use crate::auth::invites::{self, normalize, DEFAULT_CREDIT, DEFAULT_DAYS};

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/v1/admin/invites", get(list).post(create))
        .route("/v1/admin/invites/revoke-code", post(revoke_code))
        .route("/v1/admin/invites/{id}", get(show))
        .route("/v1/admin/invites/{id}/revoke", post(revoke))
        .layer(DefaultBodyLimit::max(16 * 1024))
}

/// Codes in a new batch unless the request says otherwise, as `tinker-cli invites new`.
const DEFAULT_COUNT: usize = 10;

fn admin(me: &AuthUser) -> Result<(), Response> {
    if me.role == Role::Administrator {
        Ok(())
    } else {
        Err((
            StatusCode::FORBIDDEN,
            "Only an administrator can manage invite codes.",
        )
            .into_response())
    }
}

fn json(v: Value) -> Response {
    // The codes of a new batch are in an answer once: nothing on the way may keep them.
    ([(header::CACHE_CONTROL, "no-store")], Json(v)).into_response()
}

fn refused(why: String) -> Response {
    (StatusCode::UNPROCESSABLE_ENTITY, why).into_response()
}

/// Who made the change, in the audit log: `tinker-cli` notes the account on the machine,
/// this the administrator's address.
fn actor(me: &AuthUser) -> String {
    format!("web:{}", me.email)
}

/// Note the change; a failure to note it is reported but does not undo it.
fn audit(app: &App, me: &AuthUser, action: &str, target: &str, detail: &Value) {
    if let Err(e) = app
        .auth
        .record_audit(&actor(me), action, target, &detail.to_string(), "")
    {
        crate::report_server_error("server", &format!("cannot note {action}: {e}"), "audit");
    }
}

#[derive(Deserialize)]
struct ListQuery {
    /// Only the batches for this account (an address, whatever the case).
    user: Option<String>,
}

/// `GET /v1/admin/invites[?user=<email>]`: `{batches: [...]}`, newest first.
async fn list(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Query(q): Query<ListQuery>,
) -> Response {
    if let Err(r) = admin(&me) {
        return r;
    }
    let user = q.user.filter(|u| !u.trim().is_empty());
    match blocking(move || app.auth.invite_batches(user.as_deref().map(str::trim))).await {
        Ok(Ok(b)) => json(json!({ "batches": b.iter().map(|b| b.to_json()).collect::<Vec<_>>() })),
        Ok(Err(e)) => failure(format!("cannot read the invite batches: {e}")),
        Err(r) => r,
    }
}

/// `GET /v1/admin/invites/{id}`: `{batch, codes: [{ends, used_by, used, revoked}]}`.
async fn show(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path(id): Path<i64>,
) -> Response {
    if let Err(r) = admin(&me) {
        return r;
    }
    match blocking(move || app.auth.invite_batch(id)).await {
        Ok(Ok((batch, codes))) => json(json!({
            "batch": batch.to_json(),
            "codes": codes.iter().map(|c| c.to_json()).collect::<Vec<_>>(),
        })),
        Ok(Err(e)) if e.starts_with("no invite batch") => {
            (StatusCode::NOT_FOUND, e).into_response()
        }
        Ok(Err(e)) => failure(format!("cannot read the invite batch: {e}")),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct NewBatch {
    #[serde(default)]
    name: String,
    /// The account the codes are for, to pass on to friends (an address).
    #[serde(default)]
    user: String,
    count: Option<usize>,
    days: Option<i64>,
    /// Dollars, as a number (`100`, `12.5`) or as text (`"12.50"`).
    credit_usd: Option<Value>,
}

/// `POST /v1/admin/invites`: make a batch. `{batch, codes}`, the codes as handed out.
async fn create(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Json(b): Json<NewBatch>,
) -> Response {
    if let Err(r) = admin(&me) {
        return r;
    }
    let credit = match &b.credit_usd {
        None | Some(Value::Null) => DEFAULT_CREDIT,
        Some(v) => {
            let text = match v {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => String::new(),
            };
            match invites_credit(&text) {
                Some(c) => c,
                None => {
                    return refused(format!(
                        "credit_usd is dollars, like 100 or 12.50, not {v}"
                    ))
                }
            }
        }
    };
    if b.name.trim().is_empty() && b.user.trim().is_empty() {
        return refused("give the batch a name, or the account it is for".into());
    }
    let count = b.count.unwrap_or(DEFAULT_COUNT);
    let days = b.days.unwrap_or(DEFAULT_DAYS);
    let target = match (b.name.trim(), b.user.trim()) {
        (n, "") => n.to_string(),
        ("", o) => o.to_string(),
        (n, o) => format!("{n} (for {o})"),
    };
    let by = actor(&me);
    let a = app.clone();
    let made = blocking(move || {
        a.auth
            .create_invites_for(&b.name, count, days, credit, &by, &b.user)
    })
    .await;
    match made {
        Ok(Ok((batch, codes))) => {
            let batch = batch.to_json();
            audit(&app, &me, "invites.new", &target, &json!({ "batch": batch }));
            json(json!({ "batch": batch, "codes": codes }))
        }
        Ok(Err(e)) if e.starts_with("no account") => (StatusCode::NOT_FOUND, e).into_response(),
        Ok(Err(e)) => refused(e),
        Err(r) => r,
    }
}

/// Dollars as typed, in millionths; `None` below zero or when it is not an amount.
fn invites_credit(text: &str) -> Option<i64> {
    crate::auth::metering::parse_usd(text).filter(|c| *c >= 0)
}

/// `POST /v1/admin/invites/{id}/revoke`: the batch's unused codes stop working.
/// `{batch, unused}`: how many unused codes it had.
async fn revoke(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path(id): Path<i64>,
) -> Response {
    if let Err(r) = admin(&me) {
        return r;
    }
    let a = app.clone();
    match blocking(move || a.auth.revoke_invite_batch(id)).await {
        Ok(Ok(unused)) => {
            let detail = json!({ "batch": id, "unused": unused });
            audit(&app, &me, "invites.revoke", &id.to_string(), &detail);
            json(detail)
        }
        Ok(Err(e)) => (StatusCode::NOT_FOUND, e).into_response(),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct OneCode {
    code: String,
}

/// `POST /v1/admin/invites/revoke-code` `{code}`: one code stops working.
/// `{batch, ends}`: its batch's name and the code's last four characters.
async fn revoke_code(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Json(c): Json<OneCode>,
) -> Response {
    if let Err(r) = admin(&me) {
        return r;
    }
    // The audit log names the code by its last four characters only.
    let ends: String = normalize(&c.code)
        .map(|n| n[n.len() - 4..].to_string())
        .unwrap_or_default();
    let a = app.clone();
    match blocking(move || a.auth.revoke_invite(&c.code)).await {
        Ok(Ok(batch)) => {
            let detail = json!({ "batch": batch, "ends": ends });
            audit(&app, &me, "invites.revoke-code", &ends, &detail);
            json(detail)
        }
        Ok(Err(e)) if e == invites::UNKNOWN => (StatusCode::NOT_FOUND, e).into_response(),
        Ok(Err(e)) => refused(e),
        Err(r) => r,
    }
}
