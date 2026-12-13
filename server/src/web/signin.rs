//! Signing in from the browser. The sign-in card is the desktop's own
//! (`ui/js/commands/signin.js`), so this answers the commands it already makes; the only
//! difference is that **creating an account here always needs an invite code**, even the
//! server's first (which the desktop may make without one).
//!
//! The work itself is `Auth`'s, called in this process rather than over the server's own
//! `/v1/auth/*` routes. What those routes add and this must not drop: password hashes go
//! through the same pool (`Web::hashing`), and the answer to "forgot password" never says
//! whether the address has an account.

use super::{Browser, Signed, Web};
use crate::auth::Refusal;
use axum::http::HeaderMap;
use serde_json::Value;
use std::sync::Arc;

// Said when the invite box is empty: the same words as the server's own refusal.
use crate::auth::NEEDS_INVITE;

/// Sign in, or create an account. Answers the address, which is what `web_auth_password`
/// gives the page; `auth_password` turns it into the whole status instead.
pub(super) async fn sign_in(
    web: &Arc<Web>,
    browser: &Arc<Browser>,
    args: &Value,
) -> Result<String, String> {
    let email = args["email"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_string();
    let password = args["password"].as_str().unwrap_or_default().to_string();
    let name = args["name"].as_str().unwrap_or_default().to_string();
    let invite = args["invite"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_string();
    let register = args["register"].as_bool().unwrap_or(false);
    if email.is_empty() || password.is_empty() {
        return Err("Enter your email address and password.".into());
    }
    if register && name.trim().is_empty() {
        return Err(crate::NEEDS_NAME.into());
    }
    if web.accounts_on_node {
        let language = args["language"].as_str().unwrap_or_default().to_string();
        return sign_in_on_node(
            web, browser, email, password, name, invite, register, language,
        )
        .await;
    }
    if register && invite.is_empty() {
        return Err(NEEDS_INVITE.into());
    }

    // The hashes are slow on purpose; one pool for the whole server, so signing in through
    // the page cannot crowd out signing in through the API.
    let permit = web
        .passwords
        .hashing
        .clone()
        .acquire_owned()
        .await
        .map_err(|e| e.to_string())?;
    let auth = web.auth.clone();
    let (token, user) = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        if register {
            // A code admits the account whatever the allow list says, makes it a power user
            // with the batch's credit, and counts as a confirmed address
            // (`server/src/auth/invites.rs`). It is spent here and only here: signing in
            // later leaves it alone.
            auth.register_with_invite(&email, &password, &name, &invite)
        } else {
            auth.sign_in_with_password(&email, &password)
        }
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(said)?;

    let store = web.library(&user)?;
    let email = user.email.clone();
    eprintln!(
        "Tinker for the web: {} signed in ({})",
        email,
        user.role.key()
    );
    *browser.signed.lock().unwrap() = Some(Signed {
        token,
        user,
        store,
        node: None,
        login: None,
    });
    Ok(email)
}

/// Sign in, or create an account, on the node (`TENKTS_WEB_ACCOUNTS=node`), the way the
/// desktop app does: the node checks the password, its own rules decide who may make an
/// account, and the session it hands back is this browser's library and model login.
#[allow(clippy::too_many_arguments)]
async fn sign_in_on_node(
    web: &Arc<Web>,
    browser: &Arc<Browser>,
    email: String,
    password: String,
    name: String,
    invite: String,
    register: bool,
    language: String,
) -> Result<String, String> {
    let url = web.node.url.clone();
    let (node, user, login) = tokio::task::spawn_blocking(move || {
        let node = tenkts_store::ApiStore::open(&url, None).map_err(|e| e.to_string())?;
        if !language.is_empty() {
            node.set_language(&language);
        }
        let user = if register {
            node.register_with_invite(&email, &password, &name, &invite)
        } else {
            node.sign_in_with_password(&email, &password)
        }
        .map_err(|e| node_said(&e.to_string()))?;
        // No model login is not a failure: the account still opens its library.
        let login = node.model_login().unwrap_or_else(|e| {
            eprintln!("Tinker for the web: no model login from {url}: {e}");
            None
        });
        Ok::<_, String>((node, user, login))
    })
    .await
    .map_err(|e| e.to_string())??;

    let node = Arc::new(node);
    let email = user.email.clone();
    eprintln!(
        "Tinker for the web: {} signed in on {} ({}, {})",
        email,
        web.node.url,
        user.role.key(),
        if login.is_some() {
            "with a model"
        } else {
            "no model"
        }
    );
    *browser.signed.lock().unwrap() = Some(Signed {
        token: node.token(),
        user,
        store: node.clone(),
        node: Some(node),
        login,
    });
    Ok(email)
}

/// The node's refusal as the page should read it. It answers either plain text or the
/// JSON string `rawErr()` would read; take the words out of the latter.
fn node_said(raw: &str) -> String {
    let raw = raw.trim();
    match serde_json::from_str::<Value>(raw) {
        Ok(Value::String(s)) => s,
        Ok(v) => v["error"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| raw.to_string()),
        Err(_) if raw.is_empty() => "The sign-in failed.".to_string(),
        Err(_) => raw.to_string(),
    }
}

/// Forget this browser's session, here and on the server.
pub(super) fn sign_out(web: &Arc<Web>, browser: &Arc<Browser>) -> Result<(), String> {
    let gone = browser.signed.lock().unwrap().take();
    match gone {
        Some(Signed {
            node: Some(node), ..
        }) => {
            // The node is asked to end the session; nothing waits on its answer.
            tokio::task::spawn_blocking(move || node.sign_out());
        }
        Some(signed) => web.auth.end_session(&signed.token),
        None => {}
    }
    // Whatever was on screen belonged to that account.
    browser.tasks.lock().unwrap().clear();
    Ok(())
}

/// Read the account again, for a role or an address confirmed since signing in.
pub(super) async fn refresh(web: &Arc<Web>, browser: &Arc<Browser>) -> Result<(), String> {
    if let Some(node) = browser.node() {
        // Who the session is now, and the model login, which an address confirmed since
        // signing in may only now come with.
        let (user, login) = tokio::task::spawn_blocking(move || {
            let user = node.me().map_err(|e| e.to_string())?;
            let login = match &user {
                Some(_) => node.model_login().unwrap_or(None),
                None => None,
            };
            Ok::<_, String>((user, login))
        })
        .await
        .map_err(|e| e.to_string())??;
        let mut signed = browser.signed.lock().unwrap();
        return match (user, signed.as_mut()) {
            (Some(user), Some(s)) => {
                s.user = user;
                s.login = login;
                Ok(())
            }
            _ => {
                *signed = None;
                Err("signed_out".into())
            }
        };
    }
    let known = browser
        .signed
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| s.token.clone());
    let Some(token) = known else {
        return Err("signed_out".into());
    };
    match web.auth.user_for_token(&token) {
        Some(user) => {
            if let Some(signed) = browser.signed.lock().unwrap().as_mut() {
                signed.user = user;
            }
            Ok(())
        }
        // The session was ended elsewhere (a password change, an administrator).
        None => {
            *browser.signed.lock().unwrap() = None;
            Err("signed_out".into())
        }
    }
}

/// Send the address-confirmation link again. An account made with an invite code is
/// confirmed already, and every account here is, so this is only reachable on a server
/// whose accounts came from somewhere else.
pub(super) async fn resend(web: &Arc<Web>, browser: &Arc<Browser>) -> Result<Value, String> {
    let user = browser.user().ok_or("signed_out")?;
    if let Some(node) = browser.node() {
        if !node.awaits_confirmation() {
            return Ok(Value::Null);
        }
        return tokio::task::spawn_blocking(move || node.resend_confirmation())
            .await
            .map_err(|e| e.to_string())?
            .map(|()| Value::Null)
            .map_err(|e| node_said(&e.to_string()));
    }
    if !web.auth.awaits_verification(&user.id) {
        return Ok(Value::Null);
    }
    web.auth
        .resend_link(&user.id)
        .map(Value::String)
        .map_err(said)
}

/// "Forgot password?": mail a link to set a new one. The answer is the same whether or not
/// the address has an account here, as `auth_forgot` in `server/src/lib.rs` is.
pub(super) async fn forgot(web: &Arc<Web>, args: &Value) -> Result<Value, String> {
    let email = args["email"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_string();
    // The page says which language it is in, so there are no request headers to fall back on.
    if web.accounts_on_node {
        // The node answers the same whether or not it knows the address.
        let url = web.node.url.clone();
        let language = args["language"].as_str().unwrap_or_default().to_string();
        return tokio::task::spawn_blocking(move || {
            let node = tenkts_store::ApiStore::open(&url, None).map_err(|e| e.to_string())?;
            if !language.is_empty() {
                node.set_language(&language);
            }
            node.forgot_password(&email)
                .map_err(|e| node_said(&e.to_string()))
        })
        .await
        .map_err(|e| e.to_string())?
        .map(|()| Value::Null);
    }
    let language = crate::confirm_mail::language(
        args["language"].as_str().unwrap_or_default(),
        &HeaderMap::new(),
    );
    let auth = web.auth.clone();
    let mails = tokio::task::spawn_blocking(move || auth.mails_resets())
        .await
        .map_err(|e| e.to_string())?;
    if !mails {
        return Err(
            "This server does not send email. Ask its administrator to set a new password.".into(),
        );
    }
    let auth = web.auth.clone();
    tokio::spawn(async move {
        let found = {
            let auth = auth.clone();
            let email = email.clone();
            tokio::task::spawn_blocking(move || auth.reset_link(&email)).await
        };
        let (to, link) = match found {
            Ok(Ok(Some(found))) => found,
            Ok(Ok(None)) | Err(_) => return,
            Ok(Err(e)) => return crate::report_server_error("mail", &e, "password reset"),
        };
        let Some(mailer) = auth.mailer() else {
            return;
        };
        let (subject, body) =
            crate::confirm_mail::reset_email(language, &crate::with_language(&link, language));
        if let Err(e) = mailer.send_notice(&to, subject, &body).await {
            crate::report_server_error("mail", &e, "password reset");
        }
    });
    Ok(Value::Null)
}

/// A refusal as the page reads it. The invite messages come through word for word, because
/// `ui/js/core/i18n.js` matches on them to show the translated wording.
fn said(r: Refusal) -> String {
    r.message().to_string()
}
