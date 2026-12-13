//! The server between the app and TypeSafe for everyone on one of this server's
//! clarifier logins (`POST /v1/clarifier/v1/systemone`). As with the model proxy
//! (`llm_proxy`), the app is given this address and its own session token in place of
//! TypeSafe's address and key (`GET /v1/clarifier-login`), and builds its calls as it
//! always has (`tinker_core::clarify::ask`), so released apps need no change and the key
//! never leaves the server. Each call is looked up afresh (a login switched off or a
//! person moved takes effect on the next call), limited per person and in all, counted
//! (`auth::clarifier_usage`), and answered with the statuses the app's breaker already
//! understands (`clarify::failure`). Nothing of what is asked or answered is kept or
//! logged, nor the key. A login an administrator set up on their own device is not
//! the server's and never comes here.
//!
//! See `docs/CLARIFIER-PROXY-DESIGN.md`.

use crate::{
    auth::clarifier_usage::{self, Counted},
    auth::ClarifierCall,
    blocking, report_server_error, Auth,
};
use axum::{
    body::Bytes,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tenkts_store::api::AuthUser;
use tokio::sync::Semaphore;

/// The largest body taken: the automatic prompt's (`compose`) is tens of KB.
pub const MAX_BODY: usize = 512 * 1024;
/// The most questions one call may ask.
const MOST_QUESTIONS: usize = 400;
/// Calls to TypeSafe in flight at once, for the whole server.
const IN_FLIGHT: usize = 64;
/// How long a login whose key TypeSafe refused is not tried again.
const PAUSE: Duration = Duration::from_secs(600);
/// The window of the per-minute limit.
const MINUTE: Duration = Duration::from_secs(60);
const CONNECT: Duration = Duration::from_secs(2);
/// The whole call. The app has given up well before this (600 ms while typing,
/// 1.2 s elsewhere), so there is no retry.
const WHOLE_CALL: Duration = Duration::from_secs(3);
/// Says how long the call spent at TypeSafe, to tell our hop from theirs.
const UPSTREAM_MS: &str = "x-tinker-upstream-ms";
/// The address the app is given: this server and this prefix.
pub const PREFIX: &str = "/v1/clarifier";

fn http() -> reqwest::Client {
    static HTTP: OnceLock<reqwest::Client> = OnceLock::new();
    // One client, kept alive between calls, so most calls skip the TLS handshake.
    HTTP.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(CONNECT)
            .timeout(WHOLE_CALL)
            .build()
            .expect("the HTTP client")
    })
    .clone()
}

/// What the proxy remembers between calls, in memory and for this process only.
pub struct Proxy {
    in_flight: Semaphore,
    /// Per user id: when their minute began and the calls in it.
    minutes: Mutex<HashMap<String, (Instant, u64)>>,
    /// Per login name: until when it is paused, and what the login was then.
    paused: Mutex<HashMap<String, (Instant, [u8; 32])>>,
}

impl Default for Proxy {
    fn default() -> Self {
        Proxy {
            in_flight: Semaphore::new(IN_FLIGHT),
            minutes: Mutex::default(),
            paused: Mutex::default(),
        }
    }
}

impl Proxy {
    /// Count a call in this person's minute; over `limit`, the seconds left in it.
    fn take_minute(&self, user: &str, limit: u64) -> Result<(), u64> {
        if limit == 0 {
            return Ok(());
        }
        let now = Instant::now();
        let mut minutes = self.minutes.lock().unwrap_or_else(|e| e.into_inner());
        if minutes.len() > 10_000 {
            minutes.retain(|_, (start, _)| now.duration_since(*start) < MINUTE);
        }
        let (start, calls) = minutes.entry(user.to_string()).or_insert((now, 0));
        if now.duration_since(*start) >= MINUTE {
            (*start, *calls) = (now, 0);
        }
        if *calls >= limit {
            let left = MINUTE.saturating_sub(now.duration_since(*start));
            return Err(left.as_secs_f64().ceil().max(1.0) as u64);
        }
        *calls += 1;
        Ok(())
    }

    /// Seconds left of this login's pause, if it is paused as it is now. A login
    /// whose key, address or model changed since is not.
    fn paused_for(&self, login: &ClarifierCall) -> Option<u64> {
        let mut paused = self.paused.lock().unwrap_or_else(|e| e.into_inner());
        let (until, was) = *paused.get(&login.name)?;
        let now = Instant::now();
        if until <= now || was != fingerprint(login) {
            paused.remove(&login.name);
            return None;
        }
        Some(until.duration_since(now).as_secs_f64().ceil().max(1.0) as u64)
    }

    /// Pause this login; false when it already was (so it is reported once).
    fn pause(&self, login: &ClarifierCall) -> bool {
        let mut paused = self.paused.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let mark = fingerprint(login);
        let was = paused
            .get(&login.name)
            .is_some_and(|(until, f)| *until > now && *f == mark);
        paused.insert(login.name.clone(), (now + PAUSE, mark));
        !was
    }
}

/// What a login is, to tell when it has changed, without keeping its key.
fn fingerprint(login: &ClarifierCall) -> [u8; 32] {
    let mut h = Sha256::new();
    for part in [&login.endpoint, &login.model, &login.api_key] {
        h.update(part.as_bytes());
        h.update([0]);
    }
    h.finalize().into()
}

/// Where the app sends its clarifier calls: this server as the person reaches it.
pub fn address(auth: &Auth, headers: &HeaderMap) -> String {
    format!(
        "{}{PREFIX}",
        crate::llm_proxy::server_address(auth, headers)
    )
}

/// An address without its path, query or anything else: `https://host[:port]`.
pub fn origin(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("https", url));
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    // Never a user or password written into the address.
    let host = host.rsplit('@').next().unwrap_or(host);
    format!("{scheme}://{host}")
}

/// An answer the server makes itself, in TypeSafe's shape (`{"detail": ...}`), which
/// the app's `clarify::failure` reads.
fn refuse(status: StatusCode, detail: &str) -> Response {
    let mut r = (status, Json(json!({ "detail": detail }))).into_response();
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

fn retry_after(mut r: Response, seconds: u64) -> Response {
    r.headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
    r
}

fn busy(detail: &str) -> Response {
    refuse(StatusCode::from_u16(529).expect("529"), detail)
}

/// The questions to send on: the app's body with the login's model, or why not.
fn checked_body(body: &[u8], model: &str) -> Result<Value, &'static str> {
    let Ok(Value::Object(mut body)) = serde_json::from_slice::<Value>(body) else {
        return Err("the request is not a JSON object");
    };
    if !body.get("state").is_some_and(Value::is_object) {
        return Err("the request has no state object");
    }
    match body.get("questions") {
        Some(Value::Object(q)) if q.is_empty() => return Err("the request asks no questions"),
        Some(Value::Object(q)) if q.len() > MOST_QUESTIONS => {
            return Err("the request asks too many questions")
        }
        Some(Value::Object(_)) => {}
        _ => return Err("the request has no questions object"),
    }
    // The app knows the model only from its login anyway.
    body.insert("model".into(), Value::String(model.into()));
    Ok(Value::Object(body))
}

/// Counts one call when it is dropped, on its own thread, so counting never holds up
/// the answer and a call the app left (its handler dropped) is counted too.
struct Count {
    auth: Arc<Auth>,
    user: String,
    login: String,
    counted: Counted,
}

impl Drop for Count {
    fn drop(&mut self) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let (auth, user, login, counted) = (
            self.auth.clone(),
            std::mem::take(&mut self.user),
            std::mem::take(&mut self.login),
            std::mem::take(&mut self.counted),
        );
        runtime.spawn_blocking(move || {
            if let Err(e) = auth.count_clarifier_call(&user, &login, &counted) {
                report_server_error("clarifier", &e, "clarifier proxy: counting a call");
            }
        });
    }
}

/// One clarifier call of `user`, sent on to their login at TypeSafe.
pub async fn ask(auth: Arc<Auth>, proxy: Arc<Proxy>, user: AuthUser, body: Bytes) -> Response {
    // 1. Who: as `/v1/clarifier-login`, looked up on every call.
    if !user.role.uses_model() {
        return refuse(
            StatusCode::FORBIDDEN,
            "this account does not use the clarifier",
        );
    }
    let who = auth.clone();
    let id = user.id.clone();
    let found = blocking(move || {
        if who.awaits_verification(&id) {
            return Ok(None);
        }
        let Some(login) = who.clarifier_call_for(&id)? else {
            return Ok(None);
        };
        let limits = who.clarifier_limits();
        let today = if limits.per_day > 0 {
            who.clarifier_calls_today(&id)?
        } else {
            0
        };
        Ok::<_, String>(Some((login, limits, today)))
    })
    .await;
    let (login, limits, today) = match found {
        Ok(Ok(Some(found))) => found,
        Ok(Ok(None)) => {
            return refuse(
                StatusCode::FORBIDDEN,
                "this account has no clarifier login on this server",
            )
        }
        Ok(Err(e)) => return crate::failure(e),
        Err(response) => return response,
    };

    // 2. Limits.
    if limits.per_day > 0 && today >= limits.per_day {
        let wait = clarifier_usage::until_midnight(crate::auth::now());
        return retry_after(
            refuse(
                StatusCode::TOO_MANY_REQUESTS,
                "this account has asked the clarifier enough for today",
            ),
            wait,
        );
    }
    if let Err(wait) = proxy.take_minute(&user.id, limits.per_minute) {
        return retry_after(
            refuse(
                StatusCode::TOO_MANY_REQUESTS,
                "this account asks the clarifier too often",
            ),
            wait,
        );
    }

    // 3. The body: ours, with the login's model, and nothing else of the caller's.
    let body = match checked_body(&body, &login.model) {
        Ok(body) => body,
        Err(why) => return refuse(StatusCode::BAD_REQUEST, why),
    };

    // 4. Send, unless the login is paused or too many calls are in flight.
    if let Some(wait) = proxy.paused_for(&login) {
        return retry_after(busy("the clarifier is paused on this server"), wait);
    }
    let Ok(_permit) = proxy.in_flight.try_acquire() else {
        return busy("the clarifier is busy on this server");
    };
    let mut count = Count {
        auth: auth.clone(),
        user: user.id.clone(),
        login: login.name.clone(),
        counted: Counted::default(),
    };
    let url = format!("{}/v1/systemone", login.endpoint.trim_end_matches('/'));
    let started = Instant::now();
    let sent = http()
        .post(&url)
        .bearer_auth(&login.api_key)
        .json(&body)
        .send()
        .await;
    let answer = match sent {
        Ok(r) => {
            let status = r.status();
            let kind = r.headers().get(header::CONTENT_TYPE).cloned();
            let wait = r.headers().get(header::RETRY_AFTER).cloned();
            r.bytes().await.map(|text| (status, kind, wait, text))
        }
        Err(e) => Err(e),
    };
    let upstream_ms = started.elapsed().as_millis() as u64;

    // 5. The answer, in the statuses the app already acts on.
    let (status, kind, wait, text) = match answer {
        Ok(answer) => answer,
        Err(e) if e.is_timeout() => {
            return timed(
                refuse(
                    StatusCode::GATEWAY_TIMEOUT,
                    "the clarifier did not answer in time",
                ),
                upstream_ms,
            )
        }
        Err(e) => {
            report_server_error(
                "clarifier",
                &format!(
                    "{} could not be reached: {}",
                    login.endpoint,
                    e.without_url()
                ),
                "clarifier proxy",
            );
            return timed(
                refuse(
                    StatusCode::BAD_GATEWAY,
                    "the clarifier could not be reached",
                ),
                upstream_ms,
            );
        }
    };
    let response = match status.as_u16() {
        200 => {
            count.counted = Counted {
                answered: true,
                input_tokens: serde_json::from_slice::<Value>(&text)
                    .ok()
                    .and_then(|v| v["usage"]["input_tokens"].as_u64())
                    .unwrap_or(0),
            };
            passed(status, kind, wait, text)
        }
        // The server's key is refused or its account cannot pay: not the person's
        // doing, so the app just falls back, and the server says so once.
        401..=403 => {
            if proxy.pause(&login) {
                report_server_error(
                    "clarifier",
                    &format!(
                        "{} refused the Jev login {} ({status}): it is paused for {} minutes; fix its key with tinker-cli clarifier-logins edit {} --api-key -",
                        login.endpoint,
                        login.name,
                        PAUSE.as_secs() / 60,
                        login.name
                    ),
                    "clarifier proxy",
                );
            }
            refuse(StatusCode::BAD_GATEWAY, "the clarifier refused this server")
        }
        500.. if status.as_u16() != 529 => {
            report_server_error(
                "clarifier",
                &format!("{} answered {status}", login.endpoint),
                "clarifier proxy",
            );
            refuse(StatusCode::BAD_GATEWAY, "the clarifier failed")
        }
        // 400, 413, 415, 422, 429, 529 and the rest: as TypeSafe said.
        _ => passed(status, kind, wait, text),
    };
    // 6. Counted as `count` is dropped.
    drop(count);
    timed(response, upstream_ms)
}

/// TypeSafe's answer as it came, never cached.
fn passed(
    status: reqwest::StatusCode,
    kind: Option<HeaderValue>,
    wait: Option<HeaderValue>,
    text: Bytes,
) -> Response {
    let status = StatusCode::from_u16(status.as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut r = (status, text).into_response();
    let headers = r.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        kind.unwrap_or_else(|| HeaderValue::from_static("application/json")),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Some(wait) = wait {
        headers.insert(header::RETRY_AFTER, wait);
    }
    r
}

fn timed(mut r: Response, ms: u64) -> Response {
    r.headers_mut().insert(UPSTREAM_MS, HeaderValue::from(ms));
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login(key: &str) -> ClarifierCall {
        ClarifierCall {
            name: "jev".into(),
            endpoint: "https://api.typesafe.ai".into(),
            api_key: key.into(),
            model: "jev-latest".into(),
        }
    }

    #[test]
    fn only_a_body_shaped_like_the_apps_goes_on_with_the_logins_model() {
        let ok = br#"{"model":"other","state":{"request":"a timer"},"questions":{"q":{}}}"#;
        let sent = checked_body(ok, "jev-latest").unwrap();
        assert_eq!(sent["model"], "jev-latest");
        assert_eq!(sent["state"]["request"], "a timer");
        for bad in [
            &b"[]"[..],
            b"not json",
            br#"{"questions":{"q":{}}}"#,
            br#"{"state":"x","questions":{"q":{}}}"#,
            br#"{"state":{},"questions":{}}"#,
            br#"{"state":{},"questions":[1]}"#,
        ] {
            assert!(
                checked_body(bad, "m").is_err(),
                "{}",
                String::from_utf8_lossy(bad)
            );
        }
        let many: serde_json::Map<String, Value> = (0..=MOST_QUESTIONS)
            .map(|i| (format!("q{i}"), json!({})))
            .collect();
        let body = json!({ "state": {}, "questions": many }).to_string();
        assert!(checked_body(body.as_bytes(), "m").is_err());
    }

    #[test]
    fn a_minute_has_so_many_calls_and_then_says_how_long_to_wait() {
        let p = Proxy::default();
        for _ in 0..3 {
            assert!(p.take_minute("ann", 3).is_ok());
        }
        let wait = p.take_minute("ann", 3).unwrap_err();
        assert!((1..=60).contains(&wait), "{wait}");
        assert!(p.take_minute("bob", 3).is_ok(), "each person has their own");
        assert!(p.take_minute("ann", 0).is_ok(), "0 is no limit");
    }

    #[test]
    fn a_pause_ends_when_the_login_changes() {
        let p = Proxy::default();
        assert!(p.paused_for(&login("k1")).is_none());
        assert!(p.pause(&login("k1")));
        assert!(!p.pause(&login("k1")), "already paused: not reported again");
        assert!(p.paused_for(&login("k1")).is_some());
        // A new key ends it.
        assert!(p.paused_for(&login("k2")).is_none());
        assert!(p.paused_for(&login("k1")).is_none(), "and it is gone");
    }

    #[test]
    fn upstream_is_only_scheme_and_host() {
        assert_eq!(origin("https://api.typesafe.ai"), "https://api.typesafe.ai");
        assert_eq!(origin("http://127.0.0.1:9/a/b?k=1"), "http://127.0.0.1:9");
        assert_eq!(origin("https://u:p@x.co/v1"), "https://x.co");
    }

    #[test]
    fn a_login_is_never_printed_with_its_key() {
        assert!(!format!("{:?}", login("secret-key")).contains("secret-key"));
    }
}
