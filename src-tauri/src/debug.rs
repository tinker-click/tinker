//! Debug feed for the `/debug` window: everything that crosses the wire to the
//! model (requests, raw streamed events, errors) plus tool calls and the app's
//! own errors (see `report.rs`). Events are
//! kept in a bounded buffer so a window opened mid-conversation can catch up,
//! and are pushed live to the `debug` window while it exists.
//!
//! API keys and auth headers are never logged.

use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex, OnceLock,
    },
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager};

pub const WINDOW: &str = "debug";
const BUFFER: usize = 5_000;

struct Bus {
    app: AppHandle,
    seq: AtomicU64,
    requests: AtomicU64,
    buffer: Mutex<VecDeque<Value>>,
}

static BUS: OnceLock<Bus> = OnceLock::new();

/// The main window's chatter box (the busy spinner above the message box) is open:
/// each turn's start and its streamed events also go there, as `debug://peek`. Not the
/// requests: the box never shows them, and each carries the whole conversation.
static PEEK: AtomicBool = AtomicBool::new(false);
const PEEK_KINDS: [&str; 2] = ["user", "sse"];

pub fn init(app: AppHandle) {
    let _ = BUS.set(Bus {
        app,
        seq: AtomicU64::new(0),
        requests: AtomicU64::new(0),
        buffer: Mutex::new(VecDeque::new()),
    });
}

/// Record an event and forward it to the debug window if it is open.
pub fn log(kind: &str, data: Value) {
    let Some(bus) = BUS.get() else { return };
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let event = json!({
        "seq": bus.seq.fetch_add(1, Ordering::Relaxed),
        "ts": ts,
        "kind": kind,
        "data": data,
    });
    {
        let mut buf = bus.buffer.lock().unwrap();
        if buf.len() >= BUFFER {
            buf.pop_front();
        }
        buf.push_back(event.clone());
    }
    if bus.app.get_webview_window(WINDOW).is_some() {
        let _ = bus.app.emit_to(WINDOW, "debug://event", &event);
    }
    if PEEK.load(Ordering::Relaxed) && PEEK_KINDS.contains(&kind) {
        let _ = bus.app.emit_to("main", "debug://peek", event);
    }
}

/// A model request is about to be sent. Returns its id for the events that follow.
pub fn request(wire: &str, url: &str, model: &str, body: &Value) -> u64 {
    let id = BUS
        .get()
        .map(|b| b.requests.fetch_add(1, Ordering::Relaxed) + 1)
        .unwrap_or(0);
    let event = json!({ "id": id, "wire": wire, "url": url, "model": model, "body": body });
    if crate::log_requests() {
        save_request(id, wire, &event);
    }
    log("request", event);
    id
}

/// With `--log-requests`, each model request goes to its own timestamped file
/// in `requests/` under the data directory (`%APPDATA%\Tinker` on Windows).
fn save_request(id: u64, wire: &str, event: &Value) {
    let dir = crate::state::data_dir().join("requests");
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S%.3f");
    let path = dir.join(format!("{stamp}_{id:04}_{wire}.json"));
    let result = std::fs::create_dir_all(&dir)
        .and_then(|_| std::fs::write(&path, serde_json::to_vec_pretty(event).unwrap_or_default()));
    if let Err(e) = result {
        eprintln!("could not save request to {}: {e}", path.display());
    }
}

/// One raw server-sent event (or, for a non-streamed reply, the whole body).
pub fn sse(id: u64, event: &str, data: &str) {
    log("sse", json!({ "id": id, "event": event, "data": data }));
}

/// Forwards what the shared engine reports to this feed and to error reports.
pub struct CoreTracer;

impl tinker_core::trace::Tracer for CoreTracer {
    fn log(&self, kind: &str, data: Value) {
        log(kind, data);
    }

    fn request(&self, wire: &str, url: &str, model: &str, body: &Value) -> u64 {
        request(wire, url, model, body)
    }

    fn sse(&self, id: u64, event: &str, data: &str) {
        sse(id, event, data);
    }

    fn report(&self, kind: &str, message: &str, context: &str) {
        crate::report::report(kind, message, "", context);
    }
}

pub fn backlog() -> Vec<Value> {
    BUS.get()
        .map(|b| b.buffer.lock().unwrap().iter().cloned().collect())
        .unwrap_or_default()
}

/// Open or close the chatter box. Opening returns the latest turn so far
/// (from its prompt on), only what the box shows.
pub fn peek(on: bool) -> Vec<Value> {
    PEEK.store(on, Ordering::Relaxed);
    if !on {
        return Vec::new();
    }
    let Some(bus) = BUS.get() else {
        return Vec::new();
    };
    let buf = bus.buffer.lock().unwrap();
    let start = buf.iter().rposition(|e| e["kind"] == "user").unwrap_or(0);
    buf.iter()
        .skip(start)
        .filter(|e| PEEK_KINDS.iter().any(|k| e["kind"] == *k))
        .cloned()
        .collect()
}

pub fn clear() {
    if let Some(b) = BUS.get() {
        b.buffer.lock().unwrap().clear();
    }
}
