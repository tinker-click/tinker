//! The server between the app and the model provider for everyone who uses one of this
//! server's model logins, whatever their role (`/v1/llm/...`). The app is given this
//! address and its own session token in place of the provider's address and key
//! (`GET /v1/model-login`), so it needs nothing else to change, and the key stays on the
//! server. Each call's tokens are read from the stream as it passes and charged when it
//! ends (`auth::metering`). Only providers people set up themselves (`/model-login`) are
//! called directly, and those calls never reach this server.

use crate::{
    auth::metering::{CallRefused, RecentCall, Tokens},
    blocking, report_server_error, Auth, ModelLogin,
};
use axum::{
    body::{Body, Bytes},
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::{
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};
use tinker_core::provider::ProviderId;

/// Headers of the app's request that the provider needs.
const FORWARDED: [&str; 3] = ["anthropic-version", "anthropic-beta", "x-opencode-session"];
/// How long a provider may stay silent in the middle of an answer.
const STALL: Duration = Duration::from_secs(300);
/// Said when a call has no credit behind it. The desktop app shows its own wording for
/// this text, in the person's language (`ERROR_TEXTS` in `ui/js/core/i18n.js`).
pub const OUT_OF_CREDIT: &str = "You are out of Tinker credit. Ask your administrator to add more.";
/// A string this long is an attachment, not text: it does not count in full when
/// estimating the tokens of a call that was cut off.
const LONG_STRING: usize = 64 * 1024;
/// How much of a prompt the latest calls keep (`auth::metering::RecentCall`).
const PROMPT_CHARS: usize = 200;

fn http() -> reqwest::Client {
    static HTTP: OnceLock<reqwest::Client> = OnceLock::new();
    HTTP.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(STALL)
            .build()
            .expect("the HTTP client")
    })
    .clone()
}

/// An error in the shape every wire's client reads (`error.message`).
fn refuse(status: StatusCode, kind: &str, message: &str) -> Response {
    (
        status,
        Json(json!({ "type": "error", "error": { "type": kind, "message": message } })),
    )
        .into_response()
}

/// The three ways of asking a model, each counting tokens its own way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wire {
    Messages,
    Chat,
    Responses,
}

/// Where a request goes at the provider: its address and, for a model call, its
/// wire. `None` for anything but asking a model and listing models.
fn route(
    method: &Method,
    rest: &str,
    base: &str,
    anthropic: bool,
) -> Option<(String, Option<Wire>)> {
    let path = rest.strip_prefix("v1/").unwrap_or(rest);
    let versioned = |p: &str| {
        if base.ends_with("/v1") {
            format!("{base}/{p}")
        } else {
            format!("{base}/v1/{p}")
        }
    };
    if *method == Method::POST {
        match path {
            "messages" => Some((versioned(path), Some(Wire::Messages))),
            "chat/completions" => Some((format!("{base}/{path}"), Some(Wire::Chat))),
            "responses" => Some((format!("{base}/{path}"), Some(Wire::Responses))),
            _ => None,
        }
    } else if *method == Method::GET && path == "models" {
        let url = if anthropic {
            versioned(path)
        } else {
            format!("{base}/{path}")
        };
        Some((url, None))
    } else {
        None
    }
}

/// The address the calls of someone charged go to, as the person reaches this server.
pub fn proxy_address(auth: &Auth, headers: &HeaderMap) -> String {
    format!("{}/v1/llm", server_address(auth, headers))
}

/// This server as the person reaches it: its public address, else the one the request
/// came to. No `/` at the end. Shared with the clarifier's proxy (`clarifier_proxy`).
pub fn server_address(auth: &Auth, headers: &HeaderMap) -> String {
    auth.public_address()
        .map(str::to_string)
        .unwrap_or_else(|| {
            let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
            format!(
                "{}://{}",
                text("x-forwarded-proto").unwrap_or("http"),
                text("host").unwrap_or("localhost")
            )
        })
        .trim_end_matches('/')
        .to_string()
}

/// Forward one request of the person holding this session to their model login, and
/// charge it to them: everyone who uses the server's model login is charged.
pub async fn forward(
    auth: Arc<Auth>,
    method: Method,
    rest: String,
    query: Option<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // The Anthropic wire sends its key in `x-api-key`; the others as a bearer token.
    let token = headers
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_else(|| crate::bearer(&headers))
        .to_string();
    let who = auth.clone();
    let found = blocking(move || {
        let Some(user) = who.user_for_token(&token) else {
            return Ok(None);
        };
        // As `/v1/model-login`: no model for a guest, nor before the address is confirmed.
        if !user.role.uses_model() || who.awaits_verification(&user.id) {
            return Ok(Some((user.id, None)));
        }
        who.model_login_for(&user.id).map(|l| Some((user.id, l)))
    })
    .await;
    let (user, login) = match found {
        Ok(Ok(Some(found))) => found,
        Ok(Ok(None)) => {
            return refuse(
                StatusCode::UNAUTHORIZED,
                "authentication_error",
                "not signed in",
            )
        }
        Ok(Err(e)) => return crate::failure(e),
        Err(response) => return response,
    };
    let Some(login) = login else {
        return refuse(
            StatusCode::FORBIDDEN,
            "permission_error",
            "Your account has no model login on this server.",
        );
    };
    let Some(provider) = ProviderId::from_key(&login.provider) else {
        return crate::failure(format!(
            "the model login {} names an unknown provider",
            login.name
        ));
    };
    let base = match login.base_url.as_str() {
        "" => provider.default_base_url(),
        url => url,
    }
    .trim_end_matches('/')
    .to_string();
    let anthropic = provider == ProviderId::Anthropic;
    let Some((url, wire)) = route(&method, &rest, &base, anthropic) else {
        return refuse(
            StatusCode::NOT_FOUND,
            "not_found_error",
            "no such model API",
        );
    };
    let url = match &query {
        Some(q) => format!("{url}?{q}"),
        None => url,
    };

    let mut request = http().request(method, &url);
    for name in FORWARDED {
        if let Some(v) = headers.get(name) {
            request = request.header(name, v);
        }
    }
    if !login.api_key.is_empty() {
        if anthropic || wire == Some(Wire::Messages) {
            request = request.header("x-api-key", &login.api_key);
        }
        if !anthropic {
            request = request.bearer_auth(&login.api_key);
        }
    }
    let Some(wire) = wire else {
        return pass_through(request.send().await).await;
    };
    model_call(auth, user, login, wire, request, &body).await
}

/// A call that is not charged (the list of models), as the provider answers it.
async fn pass_through(sent: reqwest::Result<reqwest::Response>) -> Response {
    let sent = match sent {
        Ok(r) => r,
        Err(e) => return unreachable_provider(e),
    };
    let status = sent.status();
    let kind = content_type(&sent);
    match sent.bytes().await {
        Ok(body) => (status, [(header::CONTENT_TYPE, kind)], body).into_response(),
        Err(e) => unreachable_provider(e),
    }
}

/// Sends `request`, and once more after a second when the provider says it is
/// overloaded (503 or 529): a short hiccup there need not reach the person.
/// Nothing has been streamed or charged by then, so trying again is safe.
async fn send_once_more_if_busy(
    request: reqwest::RequestBuilder,
) -> reqwest::Result<reqwest::Response> {
    let again = request.try_clone();
    let first = request.send().await?;
    let Some(again) = again.filter(|_| provider_busy(first.status())) else {
        return Ok(first);
    };
    drop(first);
    tokio::time::sleep(BUSY_RETRY_AFTER).await;
    again.send().await
}

const BUSY_RETRY_AFTER: Duration = Duration::from_secs(1);

/// The provider is overloaded for now (Anthropic says 529, most others 503).
fn provider_busy(status: StatusCode) -> bool {
    status == StatusCode::SERVICE_UNAVAILABLE || status.as_u16() == 529
}

fn unreachable_provider(e: reqwest::Error) -> Response {
    report_server_error("llm", &e.without_url().to_string(), "model proxy");
    refuse(
        StatusCode::BAD_GATEWAY,
        "api_error",
        "The model provider could not be reached.",
    )
}

fn content_type(r: &reqwest::Response) -> String {
    r.headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/json")
        .to_string()
}

/// A model call of `user` (their id), streamed back as it comes and charged to them.
/// Kept among the latest calls when it ends.
async fn model_call(
    auth: Arc<Auth>,
    user: String,
    login: ModelLogin,
    wire: Wire,
    request: reqwest::RequestBuilder,
    body: &Bytes,
) -> Response {
    let Ok(mut sent) = serde_json::from_slice::<Value>(body) else {
        return refuse(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "the request is not JSON",
        );
    };
    let model = sent["model"].as_str().unwrap_or("").to_string();
    // The model is the login's when it names one, whatever the request says.
    if !login.model.is_empty() && model != login.model {
        return refuse(
            StatusCode::FORBIDDEN,
            "permission_error",
            &format!("This account uses the model {}.", login.model),
        );
    }
    // Without this a Chat Completions stream reports no usage at all.
    if wire == Wire::Chat && sent["stream"] == json!(true) {
        sent["stream_options"]["include_usage"] = json!(true);
    }
    let asked_input = text_len(&sent).div_ceil(4) as u64;
    let prompt = prompt_start(wire, &sent);
    let max_output = ["max_tokens", "max_output_tokens", "max_completion_tokens"]
        .iter()
        .find_map(|k| sent[k].as_u64())
        .unwrap_or(u64::MAX);

    let who = auth.clone();
    let (name, key, m) = (login.name.clone(), login.provider.clone(), model.clone());
    let uid = user.clone();
    let begun =
        blocking(move || who.begin_model_call(&uid, &name, &key, &m, asked_input, max_output))
            .await;
    let call = match begun {
        Ok(Ok(call)) => call,
        Ok(Err(CallRefused::NoCredit)) => {
            return refuse(
                StatusCode::PAYMENT_REQUIRED,
                "insufficient_credit",
                OUT_OF_CREDIT,
            )
        }
        Ok(Err(CallRefused::NoPrice)) => {
            report_server_error(
                "llm",
                &format!("{model} was asked for and has no price: it is refused until it has one"),
                "model proxy",
            );
            return refuse(
                StatusCode::FORBIDDEN,
                "permission_error",
                &format!("This server has no price for the model {model} yet, so it cannot be used. Ask your administrator."),
            );
        }
        Ok(Err(CallRefused::Failed(e))) => return crate::failure(e),
        Err(response) => return response,
    };

    let request = request
        .header(header::CONTENT_TYPE, "application/json")
        .json(&sent);
    let upstream = match send_once_more_if_busy(request).await {
        Ok(r) => r,
        Err(e) => {
            auth.cancel_model_call(call);
            return unreachable_provider(e);
        }
    };
    let status = upstream.status();
    let kind = content_type(&upstream);
    // The provider refused: it charges nothing, and neither do we.
    if !status.is_success() {
        auth.cancel_model_call(call);
        let text = upstream.bytes().await.unwrap_or_default();
        return (status, [(header::CONTENT_TYPE, kind)], text).into_response();
    }
    let request_id = ["request-id", "x-request-id"]
        .iter()
        .find_map(|h| upstream.headers().get(*h)?.to_str().ok())
        .unwrap_or("")
        .to_string();

    // On its own task, so the call is charged even if the person goes away.
    let (tx, rx) = tokio::sync::mpsc::channel::<reqwest::Result<Bytes>>(16);
    let mut meter = Meter::new(wire, kind.contains("event-stream"), asked_input);
    let (started_at, streaming) = (crate::auth::now(), Instant::now());
    tokio::spawn(async move {
        let mut chunks = upstream.bytes_stream();
        while let Some(chunk) = chunks.next().await {
            let stop = chunk.is_err();
            if let Ok(bytes) = &chunk {
                meter.feed(bytes);
            }
            if tx.send(chunk).await.is_err() || stop {
                break;
            }
        }
        // Dropping `chunks` above ends a call the person left, so the provider stops too.
        drop(chunks);
        let (tokens, complete) = meter.finish();
        let recent = RecentCall {
            email: user,
            model,
            prompt,
            started_at,
            streamed_ms: streaming.elapsed().as_millis() as i64,
            complete,
            charged: true,
        };
        let charged = tokio::task::spawn_blocking(move || {
            if let Err(e) = auth.record_recent_call(&recent) {
                report_server_error("llm", &e, "model proxy: the latest calls");
            }
            auth.finish_model_call(call, tokens, complete, &request_id)
        })
        .await;
        if !matches!(charged, Ok(Ok(_))) {
            report_server_error(
                "llm",
                &format!("could not charge a model call of {tokens:?}"),
                "model proxy",
            );
        }
    });

    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|chunk| (chunk, rx))
    });
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, kind)
        .header(header::CACHE_CONTROL, "no-cache")
        .header("x-accel-buffering", "no")
        .body(Body::from_stream(stream))
        .unwrap_or_else(|e| crate::failure(e.to_string()))
}

/// The start of the person's last message with text in it (not a tool's result), on
/// one line and at most `PROMPT_CHARS` long.
fn prompt_start(wire: Wire, v: &Value) -> String {
    // The text of a message's content: a string, or the text parts of a list.
    fn text(content: &Value) -> String {
        match content {
            Value::String(s) => s.clone(),
            Value::Array(parts) => parts
                .iter()
                .filter(|p| matches!(p["type"].as_str(), Some("text" | "input_text") | None))
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join(" "),
            _ => String::new(),
        }
    }
    let messages = match wire {
        Wire::Responses => match &v["input"] {
            Value::String(s) => return shorten(s),
            input => input,
        },
        Wire::Messages | Wire::Chat => &v["messages"],
    };
    let last = messages
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .filter(|m| m["role"] == "user")
        .map(|m| text(&m["content"]))
        .find(|t| !t.trim().is_empty())
        .unwrap_or_default();
    shorten(&last)
}

fn shorten(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(PROMPT_CHARS) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

/// The length of the text in a request, for an estimate of its tokens.
fn text_len(v: &Value) -> usize {
    match v {
        Value::String(s) if s.len() > LONG_STRING => LONG_STRING,
        Value::String(s) => s.len(),
        Value::Array(a) => a.iter().map(text_len).sum(),
        Value::Object(o) => o.values().map(text_len).sum(),
        _ => 0,
    }
}

/// Reads the tokens of one call from what the provider sends.
struct Meter {
    wire: Wire,
    stream: bool,
    /// The stream's current unfinished line, or a whole answer that is not a stream.
    pending: Vec<u8>,
    tokens: Tokens,
    /// The provider said the answer is over, so the counts are its final ones.
    done: bool,
    /// Something came back: a call that got nothing is not charged.
    answered: bool,
    /// Generated text seen so far, for the estimate if the final count never comes.
    chars: usize,
    asked_input: u64,
}

impl Meter {
    fn new(wire: Wire, stream: bool, asked_input: u64) -> Self {
        Meter {
            wire,
            stream,
            pending: Vec::new(),
            tokens: Tokens::default(),
            done: false,
            answered: false,
            chars: 0,
            asked_input,
        }
    }

    fn feed(&mut self, bytes: &[u8]) {
        self.pending.extend_from_slice(bytes);
        if !self.stream {
            return;
        }
        while let Some(end) = self.pending.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            let Some(data) = line.strip_prefix(b"data:") else {
                continue;
            };
            let data = data.trim_ascii();
            if data == b"[DONE]" {
                self.done = true;
            } else if let Ok(v) = serde_json::from_slice::<Value>(data) {
                self.answered = true;
                self.event(&v);
            }
        }
    }

    fn event(&mut self, v: &Value) {
        let kind = v["type"].as_str().unwrap_or("");
        match self.wire {
            Wire::Messages => match kind {
                "message_start" => self.anthropic(&v["message"]["usage"]),
                "message_delta" => self.anthropic(&v["usage"]),
                "message_stop" => self.done = true,
                "content_block_delta" => {
                    for key in ["text", "partial_json", "thinking"] {
                        self.chars += v["delta"][key].as_str().map_or(0, str::len);
                    }
                }
                _ => {}
            },
            Wire::Responses => match kind {
                "response.completed" | "response.incomplete" | "response.failed" => {
                    self.openai(&v["response"]["usage"]);
                    self.done = true;
                }
                k if k.ends_with(".delta") => {
                    self.chars += v["delta"].as_str().map_or(0, str::len);
                }
                _ => {}
            },
            Wire::Chat => {
                if v["usage"].is_object() {
                    self.openai(&v["usage"]);
                }
                for choice in v["choices"].as_array().into_iter().flatten() {
                    let delta = &choice["delta"];
                    for key in ["content", "reasoning_content", "reasoning"] {
                        self.chars += delta[key].as_str().map_or(0, str::len);
                    }
                    for call in delta["tool_calls"].as_array().into_iter().flatten() {
                        self.chars += call["function"]["arguments"].as_str().map_or(0, str::len);
                    }
                }
            }
        }
    }

    /// `message_start` has the input counts and `message_delta` the running
    /// output count; keep whichever fields an event has.
    fn anthropic(&mut self, usage: &Value) {
        for (key, slot) in [
            ("input_tokens", &mut self.tokens.input),
            ("output_tokens", &mut self.tokens.output),
            ("cache_read_input_tokens", &mut self.tokens.cache_read),
            ("cache_creation_input_tokens", &mut self.tokens.cache_write),
        ] {
            if let Some(n) = usage[key].as_u64() {
                *slot = n;
            }
        }
    }

    /// OpenAI's prompt counts include cached tokens, so those are split out.
    fn openai(&mut self, usage: &Value) {
        let n = |v: &Value| v.as_u64().unwrap_or(0);
        let prompt = n(&usage["prompt_tokens"]).max(n(&usage["input_tokens"]));
        let cached = n(&usage["prompt_tokens_details"]["cached_tokens"])
            .max(n(&usage["input_tokens_details"]["cached_tokens"]));
        self.tokens = Tokens {
            input: prompt.saturating_sub(cached),
            output: n(&usage["completion_tokens"]).max(n(&usage["output_tokens"])),
            cache_read: cached,
            cache_write: 0,
        };
    }

    /// The tokens to charge, and whether they are the provider's final count. A call
    /// cut off before that is charged an estimate of what it generated, so stopping
    /// just before the end is not free.
    fn finish(mut self) -> (Tokens, bool) {
        if !self.stream {
            if let Ok(v) = serde_json::from_slice::<Value>(&self.pending) {
                self.answered = true;
                let usage = v["usage"].clone();
                if usage.is_object() {
                    match self.wire {
                        Wire::Messages => self.anthropic(&usage),
                        Wire::Chat | Wire::Responses => self.openai(&usage),
                    }
                    self.done = true;
                }
            }
        }
        if !self.answered {
            return (Tokens::default(), false);
        }
        if self.done {
            return (self.tokens, true);
        }
        let mut tokens = self.tokens;
        tokens.output = tokens.output.max(self.chars.div_ceil(4) as u64);
        if tokens.input + tokens.cache_read + tokens.cache_write == 0 {
            tokens.input = self.asked_input;
        }
        (tokens, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_overloaded_provider_is_tried_again() {
        assert!(provider_busy(StatusCode::SERVICE_UNAVAILABLE));
        assert!(provider_busy(StatusCode::from_u16(529).unwrap()));
        assert!(!provider_busy(StatusCode::TOO_MANY_REQUESTS));
        assert!(!provider_busy(StatusCode::BAD_GATEWAY));
        assert!(!provider_busy(StatusCode::PAYMENT_REQUIRED));
    }

    fn sse(events: &[Value]) -> Vec<u8> {
        events
            .iter()
            .map(|e| format!("event: x\ndata: {e}\n\n"))
            .collect::<String>()
            .into_bytes()
    }

    #[test]
    fn requests_go_to_the_providers_own_addresses() {
        let post = Method::POST;
        assert_eq!(
            route(&post, "v1/messages", "https://api.anthropic.com", true),
            Some((
                "https://api.anthropic.com/v1/messages".into(),
                Some(Wire::Messages)
            ))
        );
        assert_eq!(
            route(&post, "v1/messages", "https://opencode.ai/zen/go/v1", false),
            Some((
                "https://opencode.ai/zen/go/v1/messages".into(),
                Some(Wire::Messages)
            ))
        );
        assert_eq!(
            route(
                &post,
                "chat/completions",
                "https://api.openai.com/v1",
                false
            ),
            Some((
                "https://api.openai.com/v1/chat/completions".into(),
                Some(Wire::Chat)
            ))
        );
        assert_eq!(
            route(&post, "responses", "https://api.openai.com/v1", false),
            Some((
                "https://api.openai.com/v1/responses".into(),
                Some(Wire::Responses)
            ))
        );
        assert_eq!(
            route(&Method::GET, "v1/models", "https://api.anthropic.com", true),
            Some(("https://api.anthropic.com/v1/models".into(), None))
        );
        assert_eq!(
            route(&Method::GET, "models", "https://api.openai.com/v1", false),
            Some(("https://api.openai.com/v1/models".into(), None))
        );
        assert_eq!(
            route(&post, "v1/files", "https://api.anthropic.com", true),
            None
        );
        assert_eq!(route(&Method::DELETE, "messages", "https://x", true), None);
    }

    #[test]
    fn an_anthropic_stream_is_counted_even_when_split_anywhere() {
        let bytes = sse(&[
            json!({"type": "message_start", "message": {"usage": {
                "input_tokens": 10, "output_tokens": 1,
                "cache_read_input_tokens": 200, "cache_creation_input_tokens": 30}}}),
            json!({"type": "content_block_delta", "delta": {"text": "hello"}}),
            json!({"type": "message_delta", "usage": {"output_tokens": 42}}),
            json!({"type": "message_stop"}),
        ]);
        let mut m = Meter::new(Wire::Messages, true, 999);
        for piece in bytes.chunks(7) {
            m.feed(piece);
        }
        assert_eq!(
            m.finish(),
            (
                Tokens {
                    input: 10,
                    output: 42,
                    cache_read: 200,
                    cache_write: 30
                },
                true
            )
        );
    }

    #[test]
    fn a_chat_stream_splits_out_its_cached_tokens() {
        let mut bytes = sse(&[
            json!({"choices": [{"delta": {"content": "hi"}}]}),
            json!({"choices": [], "usage": {"prompt_tokens": 1000, "completion_tokens": 50,
                "prompt_tokens_details": {"cached_tokens": 600}}}),
        ]);
        bytes.extend_from_slice(b"data: [DONE]\n\n");
        let mut m = Meter::new(Wire::Chat, true, 999);
        m.feed(&bytes);
        assert_eq!(
            m.finish(),
            (
                Tokens {
                    input: 400,
                    output: 50,
                    cache_read: 600,
                    cache_write: 0
                },
                true
            )
        );
    }

    #[test]
    fn a_responses_stream_has_its_count_at_the_end() {
        let mut m = Meter::new(Wire::Responses, true, 999);
        m.feed(&sse(&[
            json!({"type": "response.output_text.delta", "delta": "hello"}),
            json!({"type": "response.completed", "response": {"usage": {
                "input_tokens": 10, "output_tokens": 5}}}),
        ]));
        let (tokens, complete) = m.finish();
        assert!(complete);
        assert_eq!((tokens.input, tokens.output), (10, 5));
    }

    #[test]
    fn a_call_cut_off_is_charged_an_estimate() {
        // Anthropic has said the input and only a running count of the output.
        let mut m = Meter::new(Wire::Messages, true, 999);
        m.feed(&sse(&[
            json!({"type": "message_start", "message": {"usage": {"input_tokens": 10, "output_tokens": 1}}}),
            json!({"type": "content_block_delta", "delta": {"text": "x".repeat(400)}}),
        ]));
        let (tokens, complete) = m.finish();
        assert!(!complete);
        assert_eq!((tokens.input, tokens.output), (10, 100));

        // Chat Completions says nothing until the end, so the input is estimated too.
        let mut m = Meter::new(Wire::Chat, true, 999);
        m.feed(&sse(&[
            json!({"choices": [{"delta": {"content": "x".repeat(40)}}]}),
        ]));
        let (tokens, complete) = m.finish();
        assert!(!complete);
        assert_eq!((tokens.input, tokens.output), (999, 10));
    }

    #[test]
    fn a_call_that_got_no_answer_costs_nothing() {
        let (tokens, _) = Meter::new(Wire::Chat, true, 999).finish();
        assert_eq!(tokens, Tokens::default());
    }

    #[test]
    fn an_answer_that_is_not_a_stream_is_counted_too() {
        let mut m = Meter::new(Wire::Messages, false, 999);
        m.feed(br#"{"usage": {"input_tokens": 3,"#);
        m.feed(br#" "output_tokens": 4}}"#);
        let (tokens, complete) = m.finish();
        assert!(complete);
        assert_eq!((tokens.input, tokens.output), (3, 4));
    }

    #[test]
    fn the_prompt_is_the_start_of_the_last_message_with_text() {
        let anthropic = json!({ "messages": [
            { "role": "user", "content": "first" },
            { "role": "assistant", "content": "ok" },
            { "role": "user", "content": [
                { "type": "image", "source": {} },
                { "type": "text", "text": "make   me\na tracker" } ] },
            { "role": "assistant", "content": [{ "type": "tool_use" }] },
            { "role": "user", "content": [{ "type": "tool_result", "content": "done" }] },
        ]});
        assert_eq!(
            prompt_start(Wire::Messages, &anthropic),
            "make me a tracker"
        );
        let chat = json!({ "messages": [
            { "role": "system", "content": "be kind" },
            { "role": "user", "content": "hello there" } ]});
        assert_eq!(prompt_start(Wire::Chat, &chat), "hello there");
        let responses = json!({ "input": [
            { "role": "user", "content": [{ "type": "input_text", "text": "hi" }] } ]});
        assert_eq!(prompt_start(Wire::Responses, &responses), "hi");
        assert_eq!(
            prompt_start(Wire::Responses, &json!({ "input": "plain" })),
            "plain"
        );
        assert_eq!(prompt_start(Wire::Chat, &json!({})), "");

        let long = json!({ "messages": [{ "role": "user", "content": "é".repeat(500) }] });
        let start = prompt_start(Wire::Chat, &long);
        assert_eq!(start.chars().count(), PROMPT_CHARS + 1);
        assert!(start.ends_with('…'));
    }

    #[test]
    fn attachments_do_not_count_in_full_in_an_estimate() {
        let v = json!({"messages": [{"text": "abcd", "image": "x".repeat(5_000_000)}], "max_tokens": 9});
        assert_eq!(text_len(&v), 4 + LONG_STRING);
    }
}
