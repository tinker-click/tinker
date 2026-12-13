//! The HTTP side of groups (`auth/groups.rs`, `docs/GROUPS-DESIGN.md`). Every route
//! needs a signed-in account that may build apps; guests are refused. Making a group,
//! inviting to one and asking to join one also need a confirmed address. Refusals are 422
//! with the reason as plain text, as elsewhere; something that is not there, or not
//! yours to see, is 404.

use crate::{
    auth::groups::{Answer, GroupError},
    blocking, failure, unconfirmed, App, Mine,
};
use axum::{
    extract::{DefaultBodyLimit, Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Extension, Json, Router,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tenkts_store::{api::AuthUser, GroupApp, GroupInviteOutcome};

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/v1/groups", get(list).post(create))
        .route("/v1/groups/invitations", get(inbox))
        .route("/v1/groups/invitations/{id}", post(answer_invitation))
        .route("/v1/groups/join", post(join))
        .route("/v1/groups/requests/{id}", post(answer_request))
        // POST too: Android's HTTP client cannot send PATCH.
        .route(
            "/v1/groups/{id}",
            get(one).patch(rename).post(rename).delete(remove),
        )
        .route("/v1/groups/{id}/invites", post(invite))
        .route("/v1/groups/{id}/invites/{invite}", delete(cancel_invite))
        .route("/v1/groups/{id}/members/{user}", delete(remove_member))
        .route("/v1/groups/{id}/apps", get(gallery).post(share_app))
        .route(
            "/v1/groups/{id}/apps/{owner}/{app}",
            get(gallery_app).delete(unshare_app),
        )
        .route(
            "/v1/groups/{id}/apps/{owner}/{app}/thumb",
            get(gallery_thumb),
        )
        .route("/v1/blocks", get(blocks))
        .route("/v1/blocks/{user}", delete(unblock))
        .layer(DefaultBodyLimit::max(64 * 1024))
}

/// Turn what `Auth` answered into a response: `ok` makes the success.
fn reply<T>(
    done: Result<Result<T, GroupError>, Response>,
    ok: impl FnOnce(T) -> Response,
) -> Response {
    match done {
        Ok(Ok(v)) => ok(v),
        Ok(Err(GroupError::NotFound)) => StatusCode::NOT_FOUND.into_response(),
        Ok(Err(GroupError::Refused(why))) => {
            (StatusCode::UNPROCESSABLE_ENTITY, why).into_response()
        }
        Ok(Err(GroupError::Failed(e))) => failure(e),
        Err(r) => r,
    }
}

fn json<T: Serialize>(v: T) -> Response {
    ([(header::CACHE_CONTROL, "no-store")], Json(v)).into_response()
}

fn done(_: impl Sized) -> Response {
    StatusCode::NO_CONTENT.into_response()
}

/// Someone joined or left: tell the chats on GUN in the background (`sync_group_chats`), so
/// the answer does not wait on the super node. What fails is tried again every ten minutes.
fn resync(app: &App) {
    let auth = app.auth.clone();
    if auth.gun_config().is_some() {
        tokio::task::spawn_blocking(move || auth.sync_group_chats());
    }
}

fn guest() -> Response {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        "Your account cannot use groups.",
    )
        .into_response()
}

/// Run `f` with the server's accounts, unless the person is a guest.
#[allow(clippy::result_large_err)] // the refusal is the answer, as `blocking`'s is
async fn with<T: Send + 'static>(
    app: App,
    me: &AuthUser,
    f: impl FnOnce(&crate::Auth) -> Result<T, GroupError> + Send + 'static,
) -> Result<Result<T, GroupError>, Response> {
    if !me.role.creates_apps() {
        return Err(guest());
    }
    blocking(move || f(&app.auth)).await
}

async fn list(State(app): State<App>, Extension(me): Extension<AuthUser>) -> Response {
    let id = me.id.clone();
    reply(with(app, &me, move |a| a.groups_of(&id)).await, json)
}

#[derive(Deserialize)]
struct NewGroup {
    name: String,
    #[serde(default)]
    emails: Vec<String>,
    #[serde(default)]
    message: String,
    /// The app's language, for the emails to people without an account.
    #[serde(default)]
    lang: String,
}

async fn create(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    headers: HeaderMap,
    Json(req): Json<NewGroup>,
) -> Response {
    if let Some(refusal) = unconfirmed(&app, &me).await {
        return refusal;
    }
    let (id, auth) = (me.id.clone(), app.auth.clone());
    let (name, emails, message) = (req.name, req.emails, req.message.clone());
    let again = app.clone();
    let made = with(app, &me, move |a| {
        a.create_group(&id, &name, &emails, &message)
    })
    .await;
    if matches!(made, Ok(Ok(_))) {
        resync(&again);
    }
    let mut made = match made {
        Ok(Ok(v)) => v,
        other => return reply(other, |_| unreachable_reply()),
    };
    let lang = crate::confirm_mail::language(&req.lang, &headers);
    email_waiting(
        &auth,
        &me,
        &made.group.name,
        &req.message,
        lang,
        &mut made.invites,
    )
    .await;
    (StatusCode::CREATED, Json(made)).into_response()
}

fn unreachable_reply() -> Response {
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

/// Email every address the invitation waits for (no account with it yet), in the
/// inviter's name. Each `waiting` becomes `emailed`; `no_mail` when the server sends no
/// mail; `not_emailed` past the inviter's daily limit or when sending failed. The
/// invitation waits either way: the inviter can pass it on themselves.
async fn email_waiting(
    auth: &Arc<crate::Auth>,
    me: &AuthUser,
    group: &str,
    message: &str,
    lang: &'static str,
    outcomes: &mut [GroupInviteOutcome],
) {
    let waiting = outcomes.iter().any(|o| o.outcome == "waiting");
    if !waiting {
        return;
    }
    let Some(mailer) = auth.mailer() else {
        for o in outcomes.iter_mut().filter(|o| o.outcome == "waiting") {
            o.outcome = "no_mail".into();
        }
        return;
    };
    let limit = mailer.settings().daily_limit;
    let releases = auth.releases();
    let message: String = message.trim().chars().take(1000).collect();
    for o in outcomes.iter_mut().filter(|o| o.outcome == "waiting") {
        let (subject, body) = crate::group_mail::invitation_email(
            lang,
            &crate::group_mail::Invitation {
                inviter_name: &me.name,
                inviter_email: &me.email,
                group,
                message: &message,
                to: &o.email,
                server: auth.public_url(),
                releases: &releases,
                site: auth.site_url(),
                days: crate::auth::groups::INVITE_DAYS,
            },
        );
        o.outcome = "not_emailed".into();
        let Ok(mail) =
            crate::mail::Outgoing::check(std::slice::from_ref(&o.email), &subject, &body)
        else {
            continue;
        };
        let mail = Arc::new(mail);
        let (a, user, kept) = (auth.clone(), me.id.clone(), mail.clone());
        let Ok(Ok(id)) = blocking(move || a.reserve_email(&user, &kept, limit)).await else {
            continue;
        };
        match mailer.send(me, &mail).await {
            Ok(()) => o.outcome = "emailed".into(),
            Err(e) => {
                crate::report_server_error("mail", &e, &me.id);
                let a = auth.clone();
                let _ = blocking(move || a.forget_email(id)).await;
            }
        }
    }
}

async fn one(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path(group): Path<String>,
) -> Response {
    let id = me.id.clone();
    reply(with(app, &me, move |a| a.group(&id, &group)).await, json)
}

#[derive(Deserialize)]
struct Rename {
    name: String,
}

async fn rename(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path(group): Path<String>,
    Json(req): Json<Rename>,
) -> Response {
    let id = me.id.clone();
    reply(
        with(app, &me, move |a| a.rename_group(&id, &group, &req.name)).await,
        json,
    )
}

async fn remove(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path(group): Path<String>,
) -> Response {
    let id = me.id.clone();
    reply(
        with(app, &me, move |a| a.delete_group(&id, &group)).await,
        done,
    )
}

#[derive(Deserialize)]
struct Invite {
    emails: Vec<String>,
    #[serde(default)]
    message: String,
    #[serde(default)]
    lang: String,
}

async fn invite(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path(group): Path<String>,
    headers: HeaderMap,
    Json(req): Json<Invite>,
) -> Response {
    if let Some(refusal) = unconfirmed(&app, &me).await {
        return refusal;
    }
    let (id, auth) = (me.id.clone(), app.auth.clone());
    let (emails, message) = (req.emails, req.message.clone());
    let done = with(app, &me, move |a| {
        let out = a.invite_to_group(&id, &group, &emails, &message)?;
        let name = a.group(&id, &group)?.group.name;
        Ok((out, name))
    })
    .await;
    let (mut out, name) = match done {
        Ok(Ok(v)) => v,
        other => return reply(other, |_| unreachable_reply()),
    };
    let lang = crate::confirm_mail::language(&req.lang, &headers);
    email_waiting(&auth, &me, &name, &req.message, lang, &mut out).await;
    json(out)
}

async fn cancel_invite(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path((group, invite)): Path<(String, i64)>,
) -> Response {
    let id = me.id.clone();
    reply(
        with(app, &me, move |a| {
            a.cancel_group_invite(&id, &group, invite)
        })
        .await,
        done,
    )
}

async fn remove_member(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path((group, user)): Path<(String, String)>,
) -> Response {
    let again = app.clone();
    let id = me.id.clone();
    // `me`: leaving, without knowing your own id.
    let user = if user == "me" { id.clone() } else { user };
    let result = with(app, &me, move |a| a.remove_from_group(&id, &group, &user)).await;
    if matches!(result, Ok(Ok(_))) {
        resync(&again);
    }
    reply(result, done)
}

async fn inbox(State(app): State<App>, Extension(me): Extension<AuthUser>) -> Response {
    let id = me.id.clone();
    reply(with(app, &me, move |a| a.group_inbox(&id)).await, json)
}

#[derive(Deserialize)]
struct Answered {
    answer: String,
}

fn answer_of(s: &str) -> Result<Answer, GroupError> {
    Answer::parse(s).ok_or_else(|| GroupError::Refused(format!("Unknown answer: {s}")))
}

async fn answer_invitation(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path(invite): Path<i64>,
    Json(req): Json<Answered>,
) -> Response {
    let again = app.clone();
    let id = me.id.clone();
    let result = with(app, &me, move |a| {
        a.answer_group_invitation(&id, invite, answer_of(&req.answer)?)
    })
    .await;
    if matches!(result, Ok(Ok(_))) {
        resync(&again);
    }
    reply(result, |joined| match joined {
        Some(group) => json(group),
        None => done(()),
    })
}

#[derive(Deserialize)]
struct Join {
    name: String,
    owner_email: String,
    #[serde(default)]
    note: String,
}

/// Always 204 for a well-formed request, whether the group exists or not.
async fn join(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Json(req): Json<Join>,
) -> Response {
    if let Some(refusal) = unconfirmed(&app, &me).await {
        return refusal;
    }
    let id = me.id.clone();
    reply(
        with(app, &me, move |a| {
            a.request_to_join(&id, &req.name, &req.owner_email, &req.note)
        })
        .await,
        done,
    )
}

async fn answer_request(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path(request): Path<i64>,
    Json(req): Json<Answered>,
) -> Response {
    let again = app.clone();
    let id = me.id.clone();
    let result = with(app, &me, move |a| {
        a.answer_join_request(&id, request, answer_of(&req.answer)?)
    })
    .await;
    if matches!(result, Ok(Ok(_))) {
        resync(&again);
    }
    reply(result, done)
}

async fn blocks(State(app): State<App>, Extension(me): Extension<AuthUser>) -> Response {
    let id = me.id.clone();
    reply(with(app, &me, move |a| a.blocked_people(&id)).await, json)
}

async fn unblock(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path(user): Path<String>,
) -> Response {
    let id = me.id.clone();
    reply(
        with(app, &me, move |a| a.unblock(&id, &user)).await,
        |was| {
            if was {
                done(())
            } else {
                StatusCode::NOT_FOUND.into_response()
            }
        },
    )
}

/// The group's gallery, newest first: each app as it is now in the library of whoever
/// shared it. Apps they deleted since are left out.
async fn gallery(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path(group): Path<String>,
) -> Response {
    let (id, libraries) = (me.id.clone(), app.libraries.clone());
    let done = with(app, &me, move |a| {
        let refs = a.group_app_refs(&id, &group)?;
        let mut out = Vec::with_capacity(refs.len());
        let mut libs: std::collections::HashMap<String, Option<Arc<dyn tenkts_store::Store>>> =
            Default::default();
        for (owner, owner_name, app_id, shared_at) in refs {
            let lib = libs
                .entry(owner.clone())
                .or_insert_with(|| a.active_user(&owner).and_then(|u| libraries.of(&u).ok()));
            let Some(lib) = lib else { continue };
            let Ok(Some(found)) = lib.get(app_id) else {
                continue;
            };
            let description = lib
                .app_description(app_id)
                .ok()
                .flatten()
                .unwrap_or_default();
            out.push(GroupApp {
                mine: owner == id,
                owner_id: owner,
                owner_name,
                app_id,
                title: found.title,
                description,
                shared_at,
            });
        }
        Ok(out)
    })
    .await;
    reply(done, json)
}

#[derive(Deserialize)]
struct ShareApp {
    app: i64,
}

/// Put one of your apps in the group's gallery.
async fn share_app(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Extension(Mine(store)): Extension<Mine>,
    Path(group): Path<String>,
    Json(req): Json<ShareApp>,
) -> Response {
    let id = me.id.clone();
    let done = with(app, &me, move |a| {
        // Not in the group comes first: 404, whatever the app.
        a.group(&id, &group)?;
        if !matches!(store.get(req.app), Ok(Some(_))) {
            return Err(GroupError::Refused(
                "That app is no longer in your library.".into(),
            ));
        }
        a.share_to_group(&id, &group, req.app)
    })
    .await;
    reply(done, done_reply)
}

fn done_reply(_: ()) -> Response {
    StatusCode::NO_CONTENT.into_response()
}

async fn unshare_app(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path((group, owner, app_id)): Path<(String, String, i64)>,
) -> Response {
    let id = me.id.clone();
    reply(
        with(app, &me, move |a| {
            a.unshare_from_group(&id, &group, &owner, app_id)
        })
        .await,
        done_reply,
    )
}

/// The library of whoever shared an app the member may open, `NotFound` otherwise.
fn shared_library(
    a: &crate::Auth,
    libraries: &crate::Libraries,
    me: &str,
    group: &str,
    owner: &str,
    app: i64,
) -> Result<Arc<dyn tenkts_store::Store>, GroupError> {
    a.group_app_visible(me, group, owner, app)?;
    let user = a.active_user(owner).ok_or(GroupError::NotFound)?;
    libraries
        .of(&user)
        .map_err(|e| GroupError::Failed(e.to_string()))
}

/// One app of the group's gallery, with its HTML, to copy into your library.
async fn gallery_app(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path((group, owner, app_id)): Path<(String, String, i64)>,
) -> Response {
    let (id, libraries) = (me.id.clone(), app.libraries.clone());
    let done = with(app, &me, move |a| {
        let lib = shared_library(a, &libraries, &id, &group, &owner, app_id)?;
        lib.get(app_id)
            .map_err(|e| GroupError::Failed(e.to_string()))?
            .ok_or(GroupError::NotFound)
    })
    .await;
    reply(done, json)
}

/// The picture of one app of the group's gallery (an image data URL as plain text).
async fn gallery_thumb(
    State(app): State<App>,
    Extension(me): Extension<AuthUser>,
    Path((group, owner, app_id)): Path<(String, String, i64)>,
) -> Response {
    let (id, libraries) = (me.id.clone(), app.libraries.clone());
    let done = with(app, &me, move |a| {
        let lib = shared_library(a, &libraries, &id, &group, &owner, app_id)?;
        lib.app_thumb(app_id)
            .map_err(|e| GroupError::Failed(e.to_string()))?
            .ok_or(GroupError::NotFound)
    })
    .await;
    reply(done, |t| t.into_response())
}
