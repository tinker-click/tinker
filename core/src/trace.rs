//! Where the core reports what it does: model requests, raw streamed events,
//! errors. A host installs a `Tracer` once at startup (the desktop forwards to
//! its `/debug` window and error reports); without one, nothing is recorded.

use serde_json::Value;
use std::sync::OnceLock;

pub trait Tracer: Send + Sync {
    /// Record an event (`response`, `error`, `tool`, ...).
    fn log(&self, kind: &str, data: Value);
    /// A model request is about to be sent. Returns its id for the events that follow.
    fn request(&self, wire: &str, url: &str, model: &str, body: &Value) -> u64;
    /// One raw server-sent event (or, for a non-streamed reply, the whole body).
    fn sse(&self, id: u64, event: &str, data: &str);
    /// An error worth reporting. `kind` says where it came from (`llm`, ...).
    fn report(&self, kind: &str, message: &str, context: &str);
}

static TRACER: OnceLock<Box<dyn Tracer>> = OnceLock::new();

/// Install the tracer. Only the first call has an effect.
pub fn set_tracer(tracer: Box<dyn Tracer>) {
    let _ = TRACER.set(tracer);
}

pub fn log(kind: &str, data: Value) {
    if let Some(t) = TRACER.get() {
        t.log(kind, data);
    }
}

pub fn request(wire: &str, url: &str, model: &str, body: &Value) -> u64 {
    TRACER
        .get()
        .map(|t| t.request(wire, url, model, body))
        .unwrap_or(0)
}

pub fn sse(id: u64, event: &str, data: &str) {
    if let Some(t) = TRACER.get() {
        t.sse(id, event, data);
    }
}

pub fn report(kind: &str, message: &str, context: &str) {
    if let Some(t) = TRACER.get() {
        t.report(kind, message, context);
    }
}

/// One piece of what the model is streaming (the chatter box shows these).
#[derive(Clone, Debug, PartialEq)]
pub struct Delta {
    /// `text`, `thinking` or `tool`.
    pub kind: &'static str,
    /// Tells the blocks of one request apart.
    pub key: String,
    pub text: String,
    /// A tool call's name, when this event names it.
    pub name: Option<String>,
}

/// The human-readable deltas in one raw streamed event, whichever wire it came
/// over (Anthropic, the Responses API or chat completions). The desktop's
/// `ui/js/core/wire.js` `extract` does the same for its /debug window.
pub fn deltas(data: &str) -> Vec<Delta> {
    let Ok(v) = serde_json::from_str::<Value>(data) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut add = |kind, key: String, text: &str, name: Option<&str>| {
        out.push(Delta {
            kind,
            key,
            text: text.to_string(),
            name: name.map(str::to_string),
        });
    };
    let s = |x: &Value| x.as_str().unwrap_or("").to_string();
    let t = v["type"].as_str().unwrap_or("");
    let index = v["index"].as_i64().unwrap_or(0);
    if t == "content_block_start" && v["content_block"]["type"] == "tool_use" {
        add(
            "tool",
            format!("a{index}"),
            "",
            v["content_block"]["name"].as_str(),
        );
    } else if t == "content_block_delta" {
        let d = &v["delta"];
        match d["type"].as_str().unwrap_or("") {
            "text_delta" => add("text", format!("a{index}"), &s(&d["text"]), None),
            "thinking_delta" => add("thinking", format!("a{index}"), &s(&d["thinking"]), None),
            "input_json_delta" => add("tool", format!("a{index}"), &s(&d["partial_json"]), None),
            _ => {}
        }
    } else if t == "response.output_text.delta" {
        add(
            "text",
            format!("r{}", s(&v["item_id"])),
            &s(&v["delta"]),
            None,
        );
    } else if t.starts_with("response.reasoning") && t.ends_with(".delta") {
        add(
            "thinking",
            format!("r{}", s(&v["item_id"])),
            &s(&v["delta"]),
            None,
        );
    } else if t == "response.function_call_arguments.delta" {
        add(
            "tool",
            format!("r{}", s(&v["item_id"])),
            &s(&v["delta"]),
            None,
        );
    } else if t == "response.output_item.added" && v["item"]["type"] == "function_call" {
        add(
            "tool",
            format!("r{}", s(&v["item"]["id"])),
            "",
            v["item"]["name"].as_str(),
        );
    } else if v.get("choices").is_some() {
        let c = &v["choices"][0];
        let d = if c["delta"].is_object() {
            &c["delta"]
        } else {
            &c["message"]
        };
        if let Some(x) = d["content"].as_str().filter(|x| !x.is_empty()) {
            add("text", "o".into(), x, None);
        }
        let think = ["reasoning_content", "reasoning"]
            .iter()
            .find_map(|k| d[*k].as_str().filter(|x| !x.is_empty()));
        if let Some(x) = think {
            add("thinking", "o".into(), x, None);
        }
        for tc in d["tool_calls"].as_array().into_iter().flatten() {
            let n = tc["index"].as_i64().unwrap_or(0);
            add(
                "tool",
                format!("o{n}"),
                tc["function"]["arguments"].as_str().unwrap_or(""),
                tc["function"]["name"].as_str(),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_wire() {
        let a = deltas(
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"hi"}}"#,
        );
        assert_eq!(
            (a[0].kind, a[0].key.as_str(), a[0].text.as_str()),
            ("text", "a1", "hi")
        );
        let r = deltas(
            r#"{"type":"response.output_item.added","item":{"type":"function_call","id":"x","name":"render_ui"}}"#,
        );
        assert_eq!(
            (r[0].kind, r[0].name.as_deref()),
            ("tool", Some("render_ui"))
        );
        let o = deltas(
            r#"{"choices":[{"delta":{"reasoning_content":"hm","tool_calls":[{"index":2,"function":{"arguments":"{"}}]}}]}"#,
        );
        assert_eq!((o[0].kind, o[1].key.as_str()), ("thinking", "o2"));
        assert!(deltas("not json").is_empty());
    }
}
