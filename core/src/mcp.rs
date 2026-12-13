//! Model Context Protocol servers as connectors: what the desktop's stdio client
//! (`src-tauri/src/connectors/mcp`) and the mobile apps' remote client share.
//!
//! Shared by both: how a server's tools become tools of the assistant (`parse_tool`,
//! `tool_name`) and how a call's answer is read (`call_result`). Only the mobile apps
//! use `HttpClient`, the protocol over HTTP: a phone cannot start a local program, so
//! it can talk only to servers reached by an address. It speaks streamable HTTP, and
//! the older HTTP+SSE transport (protocol 2024-11-05) with the servers that only know
//! that one, found the way the specification says: a POST of `initialize` is refused
//! with 400, 404 or 405, and a GET of the same address opens an event stream.

use crate::tools::truncate;
use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, ACCEPT, CONTENT_TYPE};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, Weak,
    },
    time::Duration,
};
use tokio::sync::oneshot;

/// Newest protocol version this client knows. A server answers with the one it speaks;
/// any version that uses `tools/list` and `tools/call` works.
pub const PROTOCOL: &str = "2025-03-26";
/// Most a tool's answer may be.
pub const MAX_RESULT_BYTES: usize = 200 * 1024;
pub const START_TIMEOUT: Duration = Duration::from_secs(60);
pub const CALL_TIMEOUT: Duration = Duration::from_secs(120);

/// A tool of a server, as the assistant sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolDef {
    /// `<id>_<tool>`, within what model providers accept.
    pub name: String,
    /// The server's own name for it.
    pub remote: String,
    pub title: String,
    pub description: String,
    pub schema: Value,
    /// The server says it only looks at data (`readOnlyHint`); every other tool counts as a change.
    pub read_only: bool,
}

/// `<id>_<name>`, within what model providers accept for a tool name.
pub fn tool_name(id: &str, remote: &str) -> String {
    let clean: String = remote
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut name = format!("{id}_{clean}");
    name.truncate(64);
    name
}

/// A server's id from the name the person gave it: lower-case letters, digits and `_`,
/// starting with a letter, at most 24 (what `mcp.toml` allows).
pub fn clean_id(name: &str) -> String {
    let mut id: String = name
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c
            } else {
                '_'
            }
        })
        .collect();
    id = id
        .split('_')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("_");
    if !id.starts_with(|c: char| c.is_ascii_lowercase()) {
        id = format!("mcp_{id}");
    }
    id.truncate(24);
    id.trim_end_matches('_').to_string()
}

/// One entry of a `tools/list` answer; `taken` holds the names already used, so two tools
/// never share one.
pub fn parse_tool(id: &str, t: &Value, taken: &mut Vec<String>) -> Option<ToolDef> {
    let remote = t.get("name")?.as_str()?.to_string();
    let mut name = tool_name(id, &remote);
    while taken.contains(&name) {
        name.truncate(60);
        name.push_str("_x");
    }
    taken.push(name.clone());
    let annotations = t.get("annotations");
    let read_only = annotations
        .and_then(|a| a.get("readOnlyHint"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let title = annotations
        .and_then(|a| a.get("title"))
        .and_then(Value::as_str)
        .or_else(|| t.get("title").and_then(Value::as_str))
        .unwrap_or(&remote);
    let description = t.get("description").and_then(Value::as_str).unwrap_or("");
    let mut schema = t
        .get("inputSchema")
        .filter(|s| s.is_object())
        .cloned()
        .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
    if schema.get("type").is_none() {
        schema["type"] = json!("object");
    }
    Some(ToolDef {
        name,
        title: truncate(title, 60),
        description: truncate(description, 2000),
        remote,
        schema,
        read_only,
    })
}

/// What a `tools/call` answered, as a value for the assistant.
pub fn call_result(r: &Value) -> Result<Value, String> {
    let mut text = String::new();
    for part in r
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let piece = match part.get("type").and_then(Value::as_str) {
            Some("text") => part
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            Some("image") => "[image not shown]".to_string(),
            Some("audio") => "[audio not shown]".to_string(),
            Some("resource") => part
                .pointer("/resource/text")
                .or_else(|| part.pointer("/resource/uri"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            Some("resource_link") => part
                .get("uri")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            _ => String::new(),
        };
        if !piece.is_empty() {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&piece);
        }
    }
    if r.get("isError").and_then(Value::as_bool) == Some(true) {
        return Err(if text.is_empty() {
            "The tool failed.".into()
        } else {
            truncate(&text, MAX_RESULT_BYTES)
        });
    }
    if text.is_empty() {
        if let Some(s) = r.get("structuredContent") {
            return Ok(s.clone());
        }
    }
    Ok(Value::String(truncate(&text, MAX_RESULT_BYTES)))
}

/// Is `url` an address a server can be reached at: `https`, or `http` (a server on a
/// private network or in testing), with a host and no user name or password in it.
pub fn check_url(url: &str) -> Result<String, String> {
    let url = url.trim();
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or("The address must start with https:// (or http:// for a server on your network).")?;
    let host_part = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host_part.is_empty() || host_part.contains('@') || host_part.contains(char::is_whitespace) {
        return Err("That is not a server address.".into());
    }
    Ok(url.to_string())
}

/// The protocol over HTTP. Over streamable HTTP every message is a POST to one address,
/// answered with a JSON message or an event stream that carries it; over the older
/// HTTP+SSE transport ([`Sse`]) a GET keeps an event stream open, messages are POSTed to
/// the address it names, and the answers come on the stream. Only what connectors need:
/// `initialize`, `tools/list` and `tools/call`.
pub struct HttpClient {
    http: reqwest::Client,
    url: String,
    headers: HeaderMap,
    /// The session the server opened at `initialize` (`Mcp-Session-Id`), if it keeps one.
    session: Mutex<Option<String>>,
    /// The protocol version the server chose.
    version: Mutex<String>,
    next: AtomicU64,
    /// The older transport, when the server speaks only that one.
    sse: Mutex<Option<Arc<Sse>>>,
    /// What the server says about itself and how to use it.
    pub name: String,
    pub instructions: String,
}

/// A connection over the older HTTP+SSE transport: the event stream the GET opened (read by
/// a task of its own, which hands each answer to the request waiting for it) and the address
/// the server named for the messages.
struct Sse {
    endpoint: String,
    pending: Mutex<HashMap<u64, oneshot::Sender<Value>>>,
    /// The stream ended: the next request opens another.
    closed: AtomicBool,
    reader: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Drop for Sse {
    fn drop(&mut self) {
        if let Some(r) = self.reader.lock().unwrap().take() {
            r.abort();
        }
    }
}

/// One event of a stream: its name (`message` when it has none) and its data.
fn take_event(buf: &mut String) -> Option<(String, String)> {
    let normal = buf.replace("\r\n", "\n");
    let end = normal.find("\n\n")?;
    let (block, rest) = (normal[..end].to_string(), normal[end + 2..].to_string());
    *buf = rest;
    let mut name = "message".to_string();
    let mut data = String::new();
    for line in block.lines() {
        if let Some(n) = line.strip_prefix("event:") {
            name = n.trim().to_string();
        } else if let Some(d) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(d.strip_prefix(' ').unwrap_or(d));
        }
    }
    Some((name, data))
}

/// Whether a refused `initialize` means the server may speak the older transport.
fn may_be_sse(e: &str) -> bool {
    ["400", "404", "405"]
        .iter()
        .any(|code| e.starts_with(&format!("The server answered {code}")))
}

impl HttpClient {
    /// Connect to the server at `url`, sending `headers` (an `Authorization` token, say) with every
    /// request, and complete the handshake.
    pub async fn connect(url: &str, headers: &[(String, String)]) -> Result<HttpClient, String> {
        let url = check_url(url)?;
        let mut map = HeaderMap::new();
        for (k, v) in headers
            .iter()
            .filter(|(k, v)| !k.trim().is_empty() && !v.is_empty())
        {
            let name = HeaderName::from_bytes(k.trim().as_bytes())
                .map_err(|_| format!("“{k}” is not a header name."))?;
            let mut value =
                HeaderValue::from_str(v).map_err(|_| format!("The value of {k} is not valid."))?;
            value.set_sensitive(true);
            map.insert(name, value);
        }
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        let mut client = HttpClient {
            http,
            url,
            headers: map,
            session: Mutex::new(None),
            version: Mutex::new(PROTOCOL.into()),
            next: AtomicU64::new(1),
            sse: Mutex::new(None),
            name: String::new(),
            instructions: String::new(),
        };
        let init = match client.initialize().await {
            Ok(init) => init,
            Err(e) if may_be_sse(&e) => {
                // The older transport, if the address opens an event stream; else the first answer stands.
                let sse = client.open_sse().await.map_err(|_| e)?;
                *client.sse.lock().unwrap() = Some(sse);
                client.initialize().await?
            }
            Err(e) => return Err(e),
        };
        client.name = init
            .pointer("/serverInfo/name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        client.instructions = truncate(
            init.get("instructions")
                .and_then(Value::as_str)
                .unwrap_or(""),
            2000,
        );
        Ok(client)
    }

    async fn initialize(&self) -> Result<Value, String> {
        *self.session.lock().unwrap() = None;
        let init = self
            .request(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL,
                    "capabilities": {},
                    "clientInfo": {"name": "tinker", "version": env!("CARGO_PKG_VERSION")},
                }),
                START_TIMEOUT,
            )
            .await?;
        if let Some(v) = init.get("protocolVersion").and_then(Value::as_str) {
            *self.version.lock().unwrap() = v.to_string();
        }
        let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        match self.sse() {
            Some(sse) => self
                .post_sse(&sse, &note, START_TIMEOUT)
                .await
                .map(|_| ())?,
            None => self.post(&note, START_TIMEOUT).await.map(|_| ())?,
        }
        Ok(init)
    }

    fn sse(&self) -> Option<Arc<Sse>> {
        self.sse.lock().unwrap().clone()
    }

    fn send_error(e: reqwest::Error, timeout: Duration) -> String {
        if e.is_timeout() {
            format!("The server did not answer within {}s.", timeout.as_secs())
        } else if e.is_connect() {
            "Could not reach the server.".to_string()
        } else {
            e.to_string()
        }
    }

    /// GET the address for the older transport's event stream, and wait for the `endpoint`
    /// event that names where messages go (on the same server: an endpoint elsewhere is refused).
    async fn open_sse(&self) -> Result<Arc<Sse>, String> {
        let resp = tokio::time::timeout(
            START_TIMEOUT,
            self.http
                .get(&self.url)
                .headers(self.headers.clone())
                .header(ACCEPT, "text/event-stream")
                .send(),
        )
        .await
        .map_err(|_| {
            format!(
                "The server did not answer within {}s.",
                START_TIMEOUT.as_secs()
            )
        })?
        .map_err(|e| Self::send_error(e, START_TIMEOUT))?;
        let status = resp.status().as_u16();
        if status == 401 || status == 403 {
            return Err(format!(
                "The server refused the sign-in ({status}). Check the token or header you gave it."
            ));
        }
        let stream = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.starts_with("text/event-stream"));
        if !(200..300).contains(&status) || !stream {
            return Err("The server does not speak MCP over HTTP.".into());
        }
        let mut body = resp.bytes_stream();
        let mut buf = String::new();
        let found = tokio::time::timeout(START_TIMEOUT, async {
            loop {
                while let Some((name, data)) = take_event(&mut buf) {
                    if name == "endpoint" {
                        return Some(data);
                    }
                }
                match body.next().await {
                    Some(Ok(chunk)) => buf.push_str(&String::from_utf8_lossy(&chunk)),
                    _ => return None,
                }
            }
        })
        .await
        .ok()
        .flatten()
        .ok_or("The server's event stream named no address for messages.")?;
        let base = reqwest::Url::parse(&self.url).map_err(|e| e.to_string())?;
        let endpoint = base
            .join(found.trim())
            .map_err(|_| "The server named a bad address for messages.")?;
        if endpoint.scheme() != base.scheme()
            || endpoint.host_str() != base.host_str()
            || endpoint.port_or_known_default() != base.port_or_known_default()
        {
            return Err("The server named an address for messages on another server.".into());
        }
        let sse = Arc::new(Sse {
            endpoint: endpoint.to_string(),
            pending: Mutex::new(HashMap::new()),
            closed: AtomicBool::new(false),
            reader: Mutex::new(None),
        });
        let weak: Weak<Sse> = Arc::downgrade(&sse);
        let reader = tokio::spawn(async move {
            loop {
                while let Some((name, data)) = take_event(&mut buf) {
                    let Some(sse) = weak.upgrade() else { return };
                    if name != "message" {
                        continue;
                    }
                    let Ok(msg) = serde_json::from_str::<Value>(&data) else {
                        continue;
                    };
                    let id = msg.get("id").and_then(Value::as_u64);
                    if let (Some(id), None) = (id, msg.get("method")) {
                        if let Some(tx) = sse.pending.lock().unwrap().remove(&id) {
                            let _ = tx.send(msg);
                        }
                    }
                }
                match body.next().await {
                    Some(Ok(chunk)) => buf.push_str(&String::from_utf8_lossy(&chunk)),
                    _ => break,
                }
            }
            // The stream ended: whoever waits hears so, and the next request opens another.
            if let Some(sse) = weak.upgrade() {
                sse.closed.store(true, Ordering::SeqCst);
                sse.pending.lock().unwrap().clear();
            }
        });
        *sse.reader.lock().unwrap() = Some(reader);
        Ok(sse)
    }

    /// POST one message to the older transport's address; the body, in case the server
    /// answers there instead of on the stream.
    async fn post_sse(&self, sse: &Sse, msg: &Value, timeout: Duration) -> Result<String, String> {
        let resp = self
            .http
            .post(&sse.endpoint)
            .headers(self.headers.clone())
            .header(CONTENT_TYPE, "application/json")
            .timeout(timeout)
            .body(msg.to_string())
            .send()
            .await
            .map_err(|e| Self::send_error(e, timeout))?;
        let status = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        match status {
            200..=299 => Ok(body),
            401 | 403 => Err(format!(
                "The server refused the sign-in ({status}). Check the token or header you gave it."
            )),
            404 => Err("SESSION_ENDED".into()),
            _ => Err(format!("The server answered {status}.")),
        }
    }

    /// A request over the older transport: its answer comes on the stream.
    async fn request_sse(
        &self,
        sse: &Sse,
        msg: &Value,
        id: u64,
        timeout: Duration,
    ) -> Result<Value, String> {
        let (tx, rx) = oneshot::channel();
        sse.pending.lock().unwrap().insert(id, tx);
        let body = match self.post_sse(sse, msg, timeout).await {
            Ok(b) => b,
            Err(e) => {
                sse.pending.lock().unwrap().remove(&id);
                return Err(e);
            }
        };
        if let Ok(v) = answer(&body, false, id) {
            sse.pending.lock().unwrap().remove(&id);
            return Ok(v);
        }
        let msg = tokio::time::timeout(timeout, rx)
            .await
            .map_err(|_| {
                sse.pending.lock().unwrap().remove(&id);
                format!("The server did not answer within {}s.", timeout.as_secs())
            })?
            .map_err(|_| "SESSION_ENDED".to_string())?;
        answer(&msg.to_string(), false, id)
    }

    /// POST one message; the answer's body and whether it was an event stream.
    async fn post(
        &self,
        msg: &Value,
        timeout: Duration,
    ) -> Result<(u16, String, bool, Option<String>), String> {
        let mut req = self
            .http
            .post(&self.url)
            .headers(self.headers.clone())
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json, text/event-stream")
            .header("MCP-Protocol-Version", self.version.lock().unwrap().clone())
            .timeout(timeout)
            .body(msg.to_string());
        if let Some(s) = self.session.lock().unwrap().as_ref() {
            req = req.header("Mcp-Session-Id", s);
        }
        let resp = req.send().await.map_err(|e| {
            if e.is_timeout() {
                format!("The server did not answer within {}s.", timeout.as_secs())
            } else if e.is_connect() {
                "Could not reach the server.".to_string()
            } else {
                e.to_string()
            }
        })?;
        let status = resp.status().as_u16();
        let session = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let stream = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.starts_with("text/event-stream"));
        let location = resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let body = resp.text().await.map_err(|e| e.to_string())?;
        if let Some(s) = session {
            *self.session.lock().unwrap() = Some(s);
        }
        match status {
            200..=299 => Ok((status, body, stream, None)),
            301 | 302 | 303 | 307 | 308 => Err(format!(
                "The server moved to {}. Use that address instead.",
                location.unwrap_or_else(|| "another address".into())
            )),
            401 | 403 => Err(format!(
                "The server refused the sign-in ({status}). Check the token or header you gave it."
            )),
            404 if self.session.lock().unwrap().is_some() => Err("SESSION_ENDED".into()),
            _ => Err(format!(
                "The server answered {status}{}",
                match body.trim() {
                    "" => ".".to_string(),
                    b => format!(": {}", truncate(b, 300)),
                }
            )),
        }
    }

    /// Send a request and wait for its answer (a session the server ended is started again once).
    pub async fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        let mut again = method != "initialize";
        loop {
            let id = self.next.fetch_add(1, Ordering::SeqCst);
            let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
            let sent = match self.sse() {
                Some(sse) if sse.closed.load(Ordering::SeqCst) => Err("SESSION_ENDED".to_string()),
                Some(sse) => self.request_sse(&sse, &msg, id, timeout).await,
                None => self
                    .post(&msg, timeout)
                    .await
                    .and_then(|(_, body, stream, _)| answer(&body, stream, id)),
            };
            match sent {
                Ok(v) => return Ok(v),
                Err(e) if e == "SESSION_ENDED" && again && self.sse().is_some() => {
                    // The older transport: a new stream, then the handshake again.
                    again = false;
                    let sse = self.open_sse().await?;
                    *self.sse.lock().unwrap() = Some(sse);
                    Box::pin(self.initialize()).await?;
                }
                Err(e) if e == "SESSION_ENDED" && again => {
                    again = false;
                    Box::pin(self.initialize()).await?;
                }
                Err(e) if e == "SESSION_ENDED" => {
                    return Err("The server ended the session.".into())
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Every tool the server offers (`tools/list` is paged), named `<id>_<tool>`.
    pub async fn list_tools(&self, id: &str) -> Result<Vec<ToolDef>, String> {
        let mut raw: Vec<Value> = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..20 {
            let params = cursor.as_ref().map_or(json!({}), |c| json!({"cursor": c}));
            let r = self.request("tools/list", params, START_TIMEOUT).await?;
            if let Some(list) = r.get("tools").and_then(Value::as_array) {
                raw.extend(list.iter().cloned());
            }
            cursor = r
                .get("nextCursor")
                .and_then(Value::as_str)
                .map(str::to_string);
            if cursor.is_none() {
                break;
            }
        }
        let mut taken = Vec::new();
        Ok(raw
            .iter()
            .filter_map(|t| parse_tool(id, t, &mut taken))
            .collect())
    }

    /// Call a tool by the server's own name for it.
    pub async fn call_tool(&self, remote: &str, args: &Value) -> Result<Value, String> {
        let args = if args.is_object() {
            args.clone()
        } else {
            json!({})
        };
        let r = self
            .request(
                "tools/call",
                json!({"name": remote, "arguments": args}),
                CALL_TIMEOUT,
            )
            .await?;
        call_result(&r)
    }
}

/// The result of request `id` from a response body: a JSON message, or the event stream's
/// message with that id (other messages in it, notifications and the server's own requests,
/// are not for us).
fn answer(body: &str, stream: bool, id: u64) -> Result<Value, String> {
    let messages: Vec<Value> = if stream {
        let mut out = Vec::new();
        let mut data = String::new();
        for line in body.lines().chain(std::iter::once("")) {
            if let Some(d) = line.strip_prefix("data:") {
                data.push_str(d.strip_prefix(' ').unwrap_or(d));
                data.push('\n');
            } else if line.is_empty() && !data.is_empty() {
                if let Ok(v) = serde_json::from_str::<Value>(data.trim_end()) {
                    out.push(v);
                }
                data.clear();
            }
        }
        out
    } else {
        match serde_json::from_str::<Value>(body) {
            Ok(Value::Array(list)) => list,
            Ok(v) => vec![v],
            Err(_) => return Err("The server's answer was not JSON.".into()),
        }
    };
    let msg = messages
        .iter()
        .find(|m| m.get("id").and_then(Value::as_u64) == Some(id) && m.get("method").is_none())
        .ok_or("The server sent no answer.")?;
    match msg.get("error") {
        Some(e) => Err(e
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("The server returned an error.")
            .to_string()),
        None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn names_and_ids_are_made_safe() {
        assert_eq!(tool_name("files", "read.file"), "files_read_file");
        assert_eq!(tool_name("files", &"x".repeat(100)).len(), 64);
        assert_eq!(clean_id("My Notes!"), "my_notes");
        assert_eq!(clean_id("1password"), "mcp_1password");
        assert_eq!(clean_id("!!!"), "mcp");
        assert!(clean_id(&"a".repeat(40)).len() <= 24);
    }

    #[test]
    fn tools_are_read_from_a_listing() {
        let mut taken = Vec::new();
        let echo = parse_tool(
            "fake",
            &json!({"name": "echo", "description": "Echo.", "annotations": {"readOnlyHint": true},
                    "inputSchema": {"properties": {"text": {"type": "string"}}}}),
            &mut taken,
        )
        .unwrap();
        assert_eq!(echo.name, "fake_echo");
        assert!(echo.read_only);
        assert_eq!(
            echo.schema["type"], "object",
            "a schema without a type gets one"
        );
        let same = parse_tool("fake", &json!({"name": "echo"}), &mut taken).unwrap();
        assert_eq!(same.name, "fake_echo_x");
        assert!(!same.read_only);
        assert!(parse_tool("fake", &json!({"description": "no name"}), &mut taken).is_none());
    }

    #[test]
    fn answers_are_read() {
        assert_eq!(
            call_result(&json!({"content": [{"type": "text", "text": "hi"}]})).unwrap(),
            json!("hi")
        );
        assert_eq!(
            call_result(&json!({"isError": true, "content": [{"type": "text", "text": "nope"}]}))
                .unwrap_err(),
            "nope"
        );
        assert_eq!(
            call_result(&json!({"structuredContent": {"a": 1}})).unwrap(),
            json!({"a": 1})
        );
    }

    #[test]
    fn addresses_are_checked() {
        assert!(check_url("https://example.com/mcp").is_ok());
        assert!(check_url("http://192.168.1.5:8080/mcp").is_ok());
        assert!(check_url("ftp://example.com").is_err());
        assert!(check_url("https://user:pw@example.com").is_err());
        assert!(check_url("example.com").is_err());
    }

    #[test]
    fn a_stream_carries_the_answer_among_other_messages() {
        let body = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\n\nevent: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":7,\"result\":{\"ok\":true}}\n\n";
        assert_eq!(answer(body, true, 7).unwrap(), json!({"ok": true}));
        assert!(answer(body, true, 8).is_err());
        let err = answer(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{\"code\":-1,\"message\":\"bad\"}}",
            false,
            1,
        );
        assert_eq!(err.unwrap_err(), "bad");
    }

    /// A tiny MCP server over HTTP: answers `tools/call` as an event stream, the rest as JSON,
    /// and wants `Authorization: Bearer secret` and the session it handed out.
    async fn serve(listener: TcpListener) {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let (head, body) = loop {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    if let Some(i) = text.find("\r\n\r\n") {
                        let head = text[..i].to_string();
                        let len = head
                            .lines()
                            .find_map(|l| {
                                l.to_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                            })
                            .unwrap_or(0);
                        if buf.len() >= i + 4 + len {
                            break (head, text[i + 4..i + 4 + len].to_string());
                        }
                    }
                };
                let lower = head.to_lowercase();
                let reply = |status: &str, ctype: &str, extra: &str, body: &str| {
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                };
                let out = if !lower.contains("authorization: bearer secret") {
                    reply("401 Unauthorized", "text/plain", "", "no")
                } else {
                    let m: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                    let method = m["method"].as_str().unwrap_or("");
                    let id = m["id"].clone();
                    if method == "initialize" {
                        let b = json!({"jsonrpc": "2.0", "id": id, "result": {"protocolVersion": PROTOCOL,
                            "serverInfo": {"name": "fake"}, "instructions": "Use echo."}});
                        reply(
                            "200 OK",
                            "application/json",
                            "Mcp-Session-Id: abc\r\n",
                            &b.to_string(),
                        )
                    } else if !lower.contains("mcp-session-id: abc") {
                        reply("404 Not Found", "text/plain", "", "no session")
                    } else if method.starts_with("notifications/") {
                        reply("202 Accepted", "text/plain", "", "")
                    } else if method == "tools/list" {
                        let b = json!({"jsonrpc": "2.0", "id": id, "result": {"tools": [
                            {"name": "echo", "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": true}}]}});
                        reply("200 OK", "application/json", "", &b.to_string())
                    } else {
                        let text = m["params"]["arguments"]["text"].as_str().unwrap_or("");
                        let b = json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": format!("echo: {text}")}]}});
                        reply(
                            "200 OK",
                            "text/event-stream",
                            "",
                            &format!("event: message\ndata: {b}\n\n"),
                        )
                    }
                };
                let _ = sock.write_all(out.as_bytes()).await;
            });
        }
    }

    #[tokio::test]
    async fn talks_to_a_server_over_http() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        tokio::spawn(serve(listener));

        let denied = HttpClient::connect(&url, &[]).await.err().unwrap();
        assert!(denied.contains("refused the sign-in"), "{denied}");

        let auth = [("Authorization".to_string(), "Bearer secret".to_string())];
        let c = HttpClient::connect(&url, &auth).await.unwrap();
        assert_eq!(c.name, "fake");
        assert_eq!(c.instructions, "Use echo.");
        let tools = c.list_tools("fake").await.unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "fake_echo");
        assert!(tools[0].read_only);
        let out = c.call_tool("echo", &json!({"text": "hi"})).await.unwrap();
        assert_eq!(out, json!("echo: hi"));
    }

    /// Read one request from `sock`: its head and body.
    async fn read_request(sock: &mut tokio::net::TcpStream) -> Option<(String, String)> {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = sock.read(&mut chunk).await.ok()?;
            if n == 0 {
                return None;
            }
            buf.extend_from_slice(&chunk[..n]);
            let text = String::from_utf8_lossy(&buf).to_string();
            if let Some(i) = text.find("\r\n\r\n") {
                let head = text[..i].to_string();
                let len = head
                    .lines()
                    .find_map(|l| {
                        l.to_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                    })
                    .unwrap_or(0);
                if buf.len() >= i + 4 + len {
                    return Some((head, text[i + 4..i + 4 + len].to_string()));
                }
            }
        }
    }

    /// A server of the older transport only: a POST to `/sse` is refused (405), a GET of it
    /// opens the stream and names `/messages`, and the answers to what is POSTed there come
    /// on the stream.
    async fn serve_sse(listener: TcpListener) {
        let stream: Arc<tokio::sync::Mutex<Option<tokio::sync::mpsc::UnboundedSender<String>>>> =
            Default::default();
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let stream = stream.clone();
            tokio::spawn(async move {
                let Some((head, body)) = read_request(&mut sock).await else {
                    return;
                };
                let first = head.lines().next().unwrap_or("").to_string();
                if first.starts_with("GET /sse") {
                    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
                    *stream.lock().await = Some(tx);
                    let _ = sock
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\nevent: endpoint\r\ndata: /messages?session=1\r\n\r\n")
                        .await;
                    while let Some(event) = rx.recv().await {
                        if sock.write_all(event.as_bytes()).await.is_err() {
                            return;
                        }
                    }
                } else if first.starts_with("POST /messages?session=1") {
                    let m: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                    let id = m["id"].clone();
                    let result = match m["method"].as_str().unwrap_or("") {
                        "initialize" => Some(
                            json!({"protocolVersion": "2024-11-05", "serverInfo": {"name": "old"}}),
                        ),
                        "tools/list" => Some(
                            json!({"tools": [{"name": "echo", "inputSchema": {"type": "object"}}]}),
                        ),
                        "tools/call" => Some(
                            json!({"content": [{"type": "text", "text": format!("old: {}", m["params"]["arguments"]["text"].as_str().unwrap_or(""))}]}),
                        ),
                        _ => None,
                    };
                    if let (Some(result), Some(tx)) = (result, stream.lock().await.as_ref()) {
                        let msg = json!({"jsonrpc": "2.0", "id": id, "result": result});
                        let _ = tx.send(format!("event: message\ndata: {msg}\n\n"));
                    }
                    let _ = sock.write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                } else {
                    let _ = sock.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                }
            });
        }
    }

    #[tokio::test]
    async fn talks_to_a_server_of_the_older_transport() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/sse", listener.local_addr().unwrap());
        tokio::spawn(serve_sse(listener));

        let c = HttpClient::connect(&url, &[]).await.unwrap();
        assert_eq!(c.name, "old");
        let tools = c.list_tools("old").await.unwrap();
        assert_eq!(tools[0].name, "old_echo");
        let out = c.call_tool("echo", &json!({"text": "hi"})).await.unwrap();
        assert_eq!(out, json!("old: hi"));
    }

    #[test]
    fn events_are_split_out_of_a_stream() {
        let mut buf =
            "event: endpoint\r\ndata: /m?s=1\r\n\r\ndata: {\"a\":\ndata: 1}\n\npartial".to_string();
        assert_eq!(
            take_event(&mut buf),
            Some(("endpoint".into(), "/m?s=1".into()))
        );
        assert_eq!(
            take_event(&mut buf),
            Some(("message".into(), "{\"a\":\n1}".into()))
        );
        assert_eq!(take_event(&mut buf), None);
        assert_eq!(buf, "partial");
        assert!(may_be_sse("The server answered 405."));
        assert!(!may_be_sse("The server answered 500."));
    }
}
