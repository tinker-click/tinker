//! What the engine did, for the iOS app's debug log (the desktop's /debug):
//! model requests, the raw events streamed back, tool calls and errors, kept
//! in memory (the last `MAX_ENTRIES`). Errors the engine reports are also
//! queued for the app to send to the server (the desktop's error reports).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, Once};
use std::time::{SystemTime, UNIX_EPOCH};
use tinker_core::trace::{self, Tracer};

const MAX_ENTRIES: usize = 2000;
/// Longest detail kept for one entry (a request body can be large).
const MAX_DETAIL: usize = 200 * 1024;
const MAX_REPORTS: usize = 20;

/// One thing the engine did.
#[derive(Clone, Debug, uniffi::Record)]
pub struct DebugEntry {
    pub id: u64,
    /// Unix seconds.
    pub time: f64,
    /// `request`, `sse`, `response`, `tool`, `error`, `report` …
    pub kind: String,
    /// One line.
    pub summary: String,
    /// Everything recorded (JSON or text).
    pub detail: String,
}

/// An error the engine reported, to send to the server (`POST /v1/errors`).
#[derive(Clone, Debug, uniffi::Record)]
pub struct EngineReport {
    pub kind: String,
    pub message: String,
    pub context: String,
}

static ENTRIES: Mutex<VecDeque<DebugEntry>> = Mutex::new(VecDeque::new());
static REPORTS: Mutex<Vec<EngineReport>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(1);
static RECORDING: AtomicBool = AtomicBool::new(false);
static INSTALL: Once = Once::new();

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn clip(mut s: String) -> String {
    if s.len() > MAX_DETAIL {
        let mut end = MAX_DETAIL;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
        s.push_str("\n…[truncated]");
    }
    s
}

fn push(kind: &str, summary: String, detail: String) -> u64 {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut e = ENTRIES.lock().unwrap();
    if e.len() >= MAX_ENTRIES {
        e.pop_front();
    }
    e.push_back(DebugEntry {
        id,
        time: now(),
        kind: kind.into(),
        summary,
        detail: clip(detail),
    });
    id
}

struct MobileTracer;

impl Tracer for MobileTracer {
    fn log(&self, kind: &str, data: serde_json::Value) {
        if RECORDING.load(Ordering::Relaxed) || kind == "error" {
            let summary: String = data.to_string().chars().take(160).collect();
            push(
                kind,
                summary,
                serde_json::to_string_pretty(&data).unwrap_or_default(),
            );
        }
    }

    fn request(&self, wire: &str, url: &str, model: &str, body: &serde_json::Value) -> u64 {
        if !RECORDING.load(Ordering::Relaxed) {
            return 0;
        }
        push(
            "request",
            format!("{wire} {model} → {url}"),
            serde_json::to_string_pretty(body).unwrap_or_default(),
        )
    }

    fn sse(&self, id: u64, event: &str, data: &str) {
        chatter_feed(id, data);
        if RECORDING.load(Ordering::Relaxed) {
            let head: String = data.chars().take(120).collect();
            push("sse", format!("#{id} {event} {head}"), data.to_string());
        }
    }

    fn report(&self, kind: &str, message: &str, context: &str) {
        push(
            "report",
            format!("{kind}: {message}"),
            format!("{message}\n\n{context}"),
        );
        let mut r = REPORTS.lock().unwrap();
        if r.len() < MAX_REPORTS {
            r.push(EngineReport {
                kind: kind.into(),
                message: message.into(),
                context: context.into(),
            });
        }
    }
}

/// What the model is streaming, for the chatter box (the desktop's `ui/js/stage/chatter.js`):
/// while the box is open, each streamed event's text goes into a few rows (a block of
/// thinking, text or a tool call each), keeping only the tail of each and only as many as
/// fit on screen, so a long answer costs nothing.
const CHATTER_ROWS: usize = 6;
const CHATTER_TAIL: usize = 1000;

struct Chatter {
    open: bool,
    version: u64,
    /// Oldest first: (request id + block key, row).
    rows: VecDeque<(String, ChatterRow)>,
}

static CHATTER: Mutex<Chatter> = Mutex::new(Chatter {
    open: false,
    version: 0,
    rows: VecDeque::new(),
});

/// One block of what the model is streaming.
#[derive(Clone, Debug, uniffi::Record)]
pub struct ChatterRow {
    /// `text`, `thinking` or `tool`.
    pub kind: String,
    /// A tool call's name.
    pub name: String,
    /// The tail of its text.
    pub text: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ChatterSnapshot {
    /// Changes whenever the rows do.
    pub version: u64,
    pub rows: Vec<ChatterRow>,
}

fn chatter_feed(id: u64, data: &str) {
    let mut c = CHATTER.lock().unwrap();
    if !c.open {
        return;
    }
    for d in trace::deltas(data) {
        let key = format!("{id}:{}{}", d.kind, d.key);
        let at = match c.rows.iter().position(|(k, _)| *k == key) {
            Some(i) => i,
            None => {
                c.rows.push_back((
                    key,
                    ChatterRow {
                        kind: d.kind.into(),
                        name: String::new(),
                        text: String::new(),
                    },
                ));
                if c.rows.len() > CHATTER_ROWS {
                    c.rows.pop_front();
                }
                c.rows.len() - 1
            }
        };
        let row = &mut c.rows[at].1;
        if let Some(n) = d.name {
            row.name = n;
        }
        row.text.push_str(&d.text);
        let len = row.text.chars().count();
        if len > 2 * CHATTER_TAIL {
            row.text = row.text.chars().skip(len - CHATTER_TAIL).collect();
        }
        c.version += 1;
    }
}

/// Open or close the chatter box. While it is open the engine keeps the stream's tail.
#[uniffi::export]
pub fn chatter_open(on: bool) {
    let mut c = CHATTER.lock().unwrap();
    c.open = on;
    c.rows.clear();
    c.version += 1;
}

/// A new turn begins: what the box showed is old.
#[uniffi::export]
pub fn chatter_new_turn() {
    let mut c = CHATTER.lock().unwrap();
    c.rows.clear();
    c.version += 1;
}

/// The rows, unless nothing changed since `version` (then none, with the same version).
#[uniffi::export]
pub fn chatter_rows(version: u64) -> ChatterSnapshot {
    let c = CHATTER.lock().unwrap();
    let rows = if c.version == version {
        Vec::new()
    } else {
        c.rows.iter().map(|(_, r)| r.clone()).collect()
    };
    ChatterSnapshot {
        version: c.version,
        rows,
    }
}

/// Start listening to the engine (once; later calls do nothing).
#[uniffi::export]
pub fn debug_install() {
    INSTALL.call_once(|| trace::set_tracer(Box::new(MobileTracer)));
}

/// Keep model requests and streamed events too (errors are always kept).
#[uniffi::export]
pub fn debug_set_recording(on: bool) {
    RECORDING.store(on, Ordering::Relaxed);
}

#[uniffi::export]
pub fn debug_is_recording() -> bool {
    RECORDING.load(Ordering::Relaxed)
}

/// Note something the app did (a tool it ran, an error it showed).
#[uniffi::export]
pub fn debug_note(kind: String, summary: String, detail: String) {
    if RECORDING.load(Ordering::Relaxed) || kind == "error" {
        push(&kind, summary, detail);
    }
}

/// The entries after `after` (0: all), oldest first.
#[uniffi::export]
pub fn debug_entries(after: u64) -> Vec<DebugEntry> {
    ENTRIES
        .lock()
        .unwrap()
        .iter()
        .filter(|e| e.id > after)
        .cloned()
        .collect()
}

#[uniffi::export]
pub fn debug_clear() {
    ENTRIES.lock().unwrap().clear();
}

/// The errors the engine reported since the last call.
#[uniffi::export]
pub fn take_engine_reports() -> Vec<EngineReport> {
    std::mem::take(&mut *REPORTS.lock().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chatter_keeps_the_tail_of_a_few_rows() {
        chatter_open(true);
        let v = chatter_rows(0).version;
        for i in 0..10 {
            let data = format!(
                r#"{{"type":"content_block_delta","index":{i},"delta":{{"type":"text_delta","text":"{}"}}}}"#,
                "x".repeat(900)
            );
            chatter_feed(1, &data);
        }
        let snap = chatter_rows(v);
        assert_eq!(snap.rows.len(), CHATTER_ROWS);
        assert!(chatter_rows(snap.version).rows.is_empty());
        chatter_new_turn();
        assert!(chatter_rows(0).rows.is_empty());
        chatter_open(false);
    }

    #[test]
    fn records_and_reports() {
        debug_install();
        trace::report("llm", "boom", "at x");
        assert!(take_engine_reports().iter().any(|r| r.message == "boom"));
        assert!(take_engine_reports().is_empty());
        debug_set_recording(true);
        let id = trace::request("openai", "http://x", "m", &serde_json::json!({"a": 1}));
        trace::sse(id, "message", "{}");
        let all = debug_entries(0);
        assert!(all.iter().any(|e| e.kind == "request"));
        assert!(debug_entries(all.last().unwrap().id).is_empty());
        debug_set_recording(false);
        debug_clear();
        assert!(debug_entries(0).is_empty());
    }
}
