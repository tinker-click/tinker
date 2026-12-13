//! The app's My Account card (`ui/js/commands/my-account.js`): what someone used of the
//! model, a copy of all their data, and deleting their own account.
//!
//! - `GET /v1/account/usage`: this month by model, the last seven days by model (`week`),
//!   and the last twelve months.
//! - `GET /v1/account/data`: everything kept about them outside the library, as JSON.
//! - `GET /v1/account/library`: their library as a SQLite snapshot. `GET /v1/export`
//!   gives the same to those who may use the Tools menu; this one is for everyone, as
//!   anyone may have a copy of their own data.
//! - `GET`, `PUT` and `DELETE /v1/account/avatar`: their picture (`auth::avatar`), sent as
//!   the image's bytes. `GET` answers 204 when they have none: the app draws their letters.
//! - `DELETE /v1/account`: the account and all that is theirs (`Auth::delete_user`). The
//!   body repeats their email address, so a stray request cannot do it.

use crate::{auth::metering::format_usd, blocking, failure, temp_file, App, Mine};
use axum::{
    body::Bytes,
    extract::State,
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Extension, Json,
};
use serde::Deserialize;
use serde_json::json;
use tenkts_store::api::AuthUser;

/// The first second of this calendar month, UTC.
fn month_start(now: i64) -> i64 {
    let days = now.div_euclid(86_400);
    // Civil date from days since 1970 (Howard Hinnant's algorithm), back to day 1.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    (days - (d - 1)) * 86_400
}

/// Each model's calls, tokens and cost, as the app shows them.
fn by_model(models: &[crate::auth::account::ModelUse]) -> Vec<serde_json::Value> {
    models
        .iter()
        .map(|m| json!({ "model": m.model, "calls": m.calls, "input": m.input, "output": m.output, "cost": format_usd(m.cost) }))
        .collect()
}

pub(crate) async fn usage(
    State(app): State<App>,
    Extension(user): Extension<AuthUser>,
) -> Response {
    let auth = app.auth.clone();
    let now = crate::auth::now();
    let since = month_start(now);
    let week_since = now - 7 * 86_400;
    match blocking(move || auth.usage_of(&user.id, since, week_since)).await {
        Ok(Ok((models, week, months))) => {
            let calls: i64 = models.iter().map(|m| m.calls).sum();
            let cost: i64 = models.iter().map(|m| m.cost).sum();
            let models = by_model(&models);
            let week = json!({
                "since": week_since,
                "calls": week.iter().map(|m| m.calls).sum::<i64>(),
                "cost": format_usd(week.iter().map(|m| m.cost).sum()),
                "models": by_model(&week),
            });
            let months: Vec<_> = months
                .iter()
                .map(|m| json!({ "month": m.month, "calls": m.calls, "cost": format_usd(m.cost) }))
                .collect();
            (
                [(header::CACHE_CONTROL, "no-store")],
                Json(json!({ "since": since, "calls": calls, "cost": format_usd(cost), "models": models, "week": week, "months": months })),
            )
                .into_response()
        }
        Ok(Err(e)) => failure(e),
        Err(r) => r,
    }
}

pub(crate) async fn data(State(app): State<App>, Extension(user): Extension<AuthUser>) -> Response {
    let auth = app.auth.clone();
    let who = user.clone();
    match blocking(move || auth.account_data(&who.id)).await {
        Ok(Ok(tables)) => (
            [(header::CACHE_CONTROL, "no-store")],
            Json(json!({
                "account": { "id": user.id, "email": user.email, "name": user.name, "role": user.role },
                "exported_at": crate::auth::now(),
                "tables": tables,
            })),
        )
            .into_response(),
        Ok(Err(e)) => failure(e),
        Err(r) => r,
    }
}

pub(crate) async fn library(Extension(Mine(store)): Extension<Mine>) -> Response {
    let result = blocking(move || {
        let tmp = temp_file("account");
        let r = store.export_to(&tmp).and_then(|_| Ok(std::fs::read(&tmp)?));
        let _ = std::fs::remove_file(&tmp);
        r
    })
    .await;
    match result {
        Ok(Ok(bytes)) => {
            ([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response()
        }
        Ok(Err(e)) => failure(format!("export failed: {e}")),
        Err(resp) => resp,
    }
}

#[derive(Deserialize)]
pub(crate) struct DeleteAccount {
    email: String,
}

pub(crate) async fn delete(
    State(app): State<App>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<DeleteAccount>,
) -> Response {
    if !body.email.trim().eq_ignore_ascii_case(user.email.trim()) {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Type your email address exactly to delete your account.",
        )
            .into_response();
    }
    let auth = app.auth.clone();
    let libraries = app.libraries.clone();
    let found = blocking(move || -> Result<Result<(), &'static str>, String> {
        if let Some(why) = auth.may_delete_self(&user.id)? {
            return Ok(Err(why));
        }
        // A plan that still renews would go on being charged with no account to use it.
        if auth
            .subscription_of(&user.id)?
            .is_some_and(|s| s.standing() && s.scheduled_change != "cancel")
        {
            return Ok(Err(
                "Cancel your plan on the billing page first, so it is not charged again.",
            ));
        }
        auth.delete_user(&user.email)?;
        libraries.forget(&user.id);
        Ok(Ok(()))
    })
    .await;
    match found {
        Ok(Ok(Ok(()))) => StatusCode::NO_CONTENT.into_response(),
        Ok(Ok(Err(why))) => (StatusCode::CONFLICT, why).into_response(),
        Ok(Err(e)) => failure(e),
        Err(r) => r,
    }
}

#[cfg(test)]
mod tests {
    use super::month_start;

    #[test]
    fn the_month_starts_on_day_one() {
        // 2026-11-23 12:00 UTC → 2026-11-01 00:00 UTC.
        assert_eq!(month_start(1_795_435_200), 1_793_491_200);
        // 2024-03-01 00:00 UTC stays.
        assert_eq!(month_start(1_709_251_200), 1_709_251_200);
        // 2024-02-29 23:59:59 → 2024-02-01.
        assert_eq!(month_start(1_709_251_199), 1_706_745_600);
    }
}

/// The person's picture, or 204 when they have none.
pub(crate) async fn avatar(State(app): State<App>, Extension(user): Extension<AuthUser>) -> Response {
    let auth = app.auth.clone();
    match blocking(move || auth.avatar(&user.id)).await {
        Ok(Ok(Some((mime, bytes)))) => (
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "no-store".to_string()),
                (header::HeaderName::from_static("x-content-type-options"), "nosniff".to_string()),
            ],
            bytes,
        )
            .into_response(),
        Ok(Ok(None)) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(e)) => failure(e),
        Err(r) => r,
    }
}

/// Set the person's picture: the body is the image (PNG, JPEG or WebP).
pub(crate) async fn set_avatar(
    State(app): State<App>,
    Extension(user): Extension<AuthUser>,
    body: Bytes,
) -> Response {
    let auth = app.auth.clone();
    match blocking(move || auth.set_avatar(&user.id, &body)).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
        Err(r) => r,
    }
}

/// Back to the letters of their name.
pub(crate) async fn remove_avatar(
    State(app): State<App>,
    Extension(user): Extension<AuthUser>,
) -> Response {
    let auth = app.auth.clone();
    match blocking(move || auth.remove_avatar(&user.id)).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(e)) => failure(e),
        Err(r) => r,
    }
}
