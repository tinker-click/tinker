//! Error reports: panics and uncaught page errors are sent to the app server
//! (`POST /v1/errors`), which keeps them in its database. The server is the
//! library's own; with a local library nothing is reported.
//!
//! Reports are best effort and never fail the app (a startup failure waits a few seconds to be sent). Only the error, a
//! stack, the app version and the OS go out; set `TENKTS_NO_ERROR_REPORTS=1`
//! to send nothing.

use serde_json::json;
use std::{
    collections::HashSet,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::Duration,
};
use tenkts_store::ApiStore;

/// A run reports at most this many errors, and each distinct one once, so a
/// loop that keeps failing cannot flood the server.
const MAX_PER_RUN: usize = 20;

struct Reporter {
    url: String,
    /// Sent along so the server knows who was signed in (it is optional there).
    /// Set once the library is open; a startup failure goes out without it.
    api: Mutex<Option<Arc<ApiStore>>>,
    sent: Mutex<HashSet<String>>,
}

static REPORTER: OnceLock<Reporter> = OnceLock::new();

/// The person's choice ("Send error reports" in `/my-account`); off sends nothing,
/// the `/debug` feed still shows every error.
static ENABLED: AtomicBool = AtomicBool::new(true);

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// Start reporting to `url` and report panics from now on.
pub fn init(url: &str) {
    if std::env::var_os("TENKTS_NO_ERROR_REPORTS").is_some() {
        return;
    }
    let _ = REPORTER.set(Reporter {
        url: format!("{}/v1/errors", url.trim_end_matches('/')),
        api: Mutex::new(None),
        sent: Mutex::new(HashSet::new()),
    });
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        previous(info);
        let place = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic".into());
        let stack = std::backtrace::Backtrace::force_capture().to_string();
        report("panic", &format!("{message} ({place})"), &stack, "");
    }));
}

/// The library is open: send who is signed in along with later reports.
pub fn set_api(api: Option<Arc<ApiStore>>) {
    if let Some(r) = REPORTER.get() {
        *r.api.lock().unwrap() = api;
    }
}

/// Report an error. `kind` says where it came from (`panic`, `ui`, `llm`, ...).
pub fn report(kind: &str, message: &str, stack: &str, context: &str) {
    show(kind, message, stack, context);
    if let Some(send) = prepare(kind, message, stack, context) {
        // A panic can happen on any thread, so use the runtime Tauri owns.
        tauri::async_runtime::spawn(send);
    }
}

/// Like `report`, but wait for the answer (up to a few seconds): for errors
/// that end the app, which would exit before a background send.
pub fn report_and_wait(kind: &str, message: &str, stack: &str, context: &str) {
    show(kind, message, stack, context);
    if let Some(send) = prepare(kind, message, stack, context) {
        tauri::async_runtime::block_on(send);
    }
}

/// Every error also goes to the `/debug` feed as it happens: repeats too, and
/// with reports turned off.
fn show(kind: &str, message: &str, stack: &str, context: &str) {
    crate::debug::log(
        "local_error",
        json!({ "kind": kind, "message": message, "stack": stack, "context": context }),
    );
}

fn prepare(
    kind: &str,
    message: &str,
    stack: &str,
    context: &str,
) -> Option<impl std::future::Future<Output = ()>> {
    let r = REPORTER.get()?;
    if !ENABLED.load(Ordering::Relaxed) {
        return None;
    }
    {
        let mut sent = r.sent.lock().unwrap();
        if sent.len() >= MAX_PER_RUN || !sent.insert(format!("{kind}\n{message}")) {
            return None;
        }
    }
    let body = json!({
        "kind": kind,
        "message": message,
        "stack": stack,
        "context": context,
        "app_version": env!("CARGO_PKG_VERSION"),
        "os": format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
    });
    let url = r.url.clone();
    let token = r
        .api
        .lock()
        .unwrap()
        .as_ref()
        .map(|a| a.token())
        .unwrap_or_default();
    Some(async move {
        let Ok(client) = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
        else {
            return;
        };
        let send = |token: &str| {
            let mut req = client.post(&url).json(&body);
            if !token.is_empty() {
                req = req.bearer_auth(token);
            }
            req.send()
        };
        // An ended session is refused; the report is still wanted, so try again signed out.
        match send(&token).await {
            Ok(r) if r.status() == reqwest::StatusCode::UNAUTHORIZED && !token.is_empty() => {
                let _ = send("").await;
            }
            _ => {}
        }
    })
}

/// Send what someone thinks of the app (its "Send feedback" dialog) to the app
/// server, the public one with a local library (`POST /v1/feedback`). Unlike error reports this is
/// asked for, so it is sent even with `TENKTS_NO_ERROR_REPORTS`, and a failure is
/// told to the person.
pub async fn send_feedback(
    api: Option<Arc<ApiStore>>,
    stars: i64,
    message: String,
) -> Result<(), String> {
    let url = format!(
        "{}/v1/feedback",
        crate::state::report_url().trim_end_matches('/')
    );
    let body = json!({
        "stars": stars,
        "message": message,
        "app_version": env!("CARGO_PKG_VERSION"),
        "os": format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
    });
    let token = api.map(|a| a.token()).unwrap_or_default();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    let send = |token: &str| {
        let mut req = client.post(&url).json(&body);
        if !token.is_empty() {
            req = req.bearer_auth(token);
        }
        req.send()
    };
    let failed = |e: reqwest::Error| format!("Could not send the feedback: {e}");
    let mut resp = send(&token).await.map_err(failed)?;
    // An ended session is refused; the feedback is still wanted, so send it signed out.
    if resp.status() == reqwest::StatusCode::UNAUTHORIZED && !token.is_empty() {
        resp = send("").await.map_err(failed)?;
    }
    if resp.status().is_success() {
        return Ok(());
    }
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    Err(
        if text.trim().is_empty() || status == reqwest::StatusCode::NOT_FOUND {
            format!("Could not send the feedback (the server said {status}).")
        } else {
            format!("Could not send the feedback: {}", text.trim())
        },
    )
}
