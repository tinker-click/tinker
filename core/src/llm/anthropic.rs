//! Anthropic Messages API (raw HTTP; there is no official Rust SDK).

use super::{
    check, parse_tool_input, sse::SseParser, Block, Client, Message, ModelInfo, OnEvent, Request,
    Response, Role, StopReason, StreamEvent, Usage,
};
use crate::provider::Wire;
use anyhow::{anyhow, bail, Result};
use futures_util::StreamExt;
use serde_json::{json, Value};

const API_VERSION: &str = "2023-06-01";

/// `https://api.anthropic.com` → `…/v1/messages`; a base that already ends in
/// `/v1` (e.g. `https://opencode.ai/zen/go/v1`) → `…/v1/messages`.
fn messages_url(base: &str) -> String {
    if base.ends_with("/v1") {
        format!("{base}/messages")
    } else {
        format!("{base}/v1/messages")
    }
}

/// Models that accept `output_config.effort`.
fn supports_effort(model: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "claude-opus-4-5",
        "claude-opus-4-6",
        "claude-opus-4-7",
        "claude-opus-4-8",
        "claude-opus-5",
        "claude-sonnet-4-6",
        "claude-sonnet-5",
        "claude-fable",
        "claude-mythos",
    ];
    PREFIXES.iter().any(|p| model.starts_with(p))
}

fn effort_for(model: &str, effort: &str) -> &'static str {
    let wanted = match effort {
        "low" => "low",
        "medium" => "medium",
        "xhigh" => "xhigh",
        "max" => "max",
        _ => "high",
    };
    // Opus 4.5 only knows low/medium/high; Opus/Sonnet 4.6 lack xhigh.
    if model.starts_with("claude-opus-4-5") && matches!(wanted, "xhigh" | "max") {
        return "high";
    }
    if (model.starts_with("claude-opus-4-6") || model.starts_with("claude-sonnet-4-6"))
        && wanted == "xhigh"
    {
        return "high";
    }
    wanted
}

/// The `thinking` setting that turns reasoning off, where the model allows it.
/// Opus 5.5, Fable and Mythos always think (low effort keeps it short);
/// Sonnet 5.5 uses `between_tools`; Claude 3 models never think.
fn thinking_off(model: &str) -> Option<Value> {
    const ALWAYS_ON: &[&str] = &[
        "claude-opus-5-5",
        "claude-fable",
        "claude-mythos",
        "claude-3",
    ];
    if ALWAYS_ON.iter().any(|p| model.starts_with(p)) {
        None
    } else if model.starts_with("claude-sonnet-5-5") {
        Some(json!({ "type": "between_tools" }))
    } else {
        Some(json!({ "type": "disabled" }))
    }
}

/// Models with safety classifiers that support server-side refusal fallbacks.
fn supports_fallbacks(model: &str) -> bool {
    matches!(
        model,
        "claude-fable-5-1" | "claude-opus-5-5" | "claude-opus-5" | "claude-sonnet-5-5"
    )
}

fn max_tokens_for(model: &str, requested: u32) -> u32 {
    if model.starts_with("claude-3") {
        requested.min(8_192)
    } else {
        requested.min(64_000)
    }
}

fn block_to_wire(b: &Block) -> Option<Value> {
    Some(match b {
        Block::Text { text } if text.is_empty() => return None,
        Block::Text { text } => json!({ "type": "text", "text": text }),
        Block::Image { media_type, data } => json!({
            "type": "image",
            "source": { "type": "base64", "media_type": media_type, "data": data },
        }),
        Block::ToolUse { id, name, input } => {
            json!({ "type": "tool_use", "id": id, "name": name, "input": input })
        }
        Block::ToolResult {
            tool_use_id,
            content,
            is_error,
        } => json!({
            "type": "tool_result",
            "tool_use_id": tool_use_id,
            "content": if content.is_empty() { "(empty)" } else { content.as_str() },
            "is_error": is_error,
        }),
        Block::Opaque {
            wire: Wire::Anthropic,
            value,
        } => value.clone(),
        Block::Opaque { .. } => return None,
    })
}

pub(super) fn wire_messages(msgs: &[Message]) -> Vec<Value> {
    msgs.iter()
        .filter_map(|m| {
            let content: Vec<Value> = m.content.iter().filter_map(block_to_wire).collect();
            (!content.is_empty()).then(|| {
                json!({
                    "role": if m.role == Role::User { "user" } else { "assistant" },
                    "content": content,
                })
            })
        })
        .collect()
}

/// `message_start` carries the input counts and `message_delta` the running
/// output count; keep whichever fields an event has.
fn read_usage(v: &Value, usage: &mut Usage) {
    for (key, slot) in [
        ("input_tokens", &mut usage.input),
        ("output_tokens", &mut usage.output),
        ("cache_read_input_tokens", &mut usage.cache_read),
        ("cache_creation_input_tokens", &mut usage.cache_write),
    ] {
        if let Some(n) = v[key].as_u64() {
            *slot = n;
        }
    }
}

enum Part {
    Empty,
    Text(String),
    Tool {
        id: String,
        name: String,
        json: String,
    },
    Thinking {
        thinking: String,
        signature: String,
    },
    Raw(Value),
}

/// Thinking signatures are bound to the system prompt they were made under.
/// A conversation moved to another machine (different OS, so a different
/// prompt) is rejected; replay it without its thinking blocks instead.
fn is_signature_error(e: &anyhow::Error) -> bool {
    let s = e.to_string();
    s.contains("signature") && s.contains("thinking")
}

fn strip_thinking(msgs: Vec<Value>) -> Vec<Value> {
    msgs.into_iter()
        .filter_map(|mut m| {
            let content = m["content"].as_array_mut()?;
            content
                .retain(|b| !matches!(b["type"].as_str(), Some("thinking" | "redacted_thinking")));
            (!content.is_empty()).then_some(m)
        })
        .collect()
}

pub async fn stream(c: &Client, req: &Request<'_>, on: &mut OnEvent<'_>) -> Result<Response> {
    match stream_once(c, req, on, false).await {
        Err(e) if is_signature_error(&e) => stream_once(c, req, on, true).await,
        r => r,
    }
}

async fn stream_once(
    c: &Client,
    req: &Request<'_>,
    on: &mut OnEvent<'_>,
    drop_thinking: bool,
) -> Result<Response> {
    let key = c
        .api_key
        .as_deref()
        .ok_or_else(|| anyhow!("No API key. Type /model-login to add one."))?;
    let claude = c.model.starts_with("claude");

    let messages = wire_messages(req.messages);
    let mut body = json!({
        "model": c.model,
        "max_tokens": max_tokens_for(&c.model, req.max_tokens),
        "stream": true,
        "system": system_field(req.system, claude),
        "messages": if drop_thinking { strip_thinking(messages) } else { messages },
    });
    if !req.tools.is_empty() {
        body["tools"] = req
            .tools
            .iter()
            .map(|t| {
                let mut v = json!({ "name": t.name, "description": t.description, "input_schema": t.schema });
                if t.eager {
                    v["eager_input_streaming"] = json!(true);
                }
                v
            })
            .collect();
    }
    if supports_effort(&c.model) {
        let effort = if req.quick {
            "low"
        } else {
            effort_for(&c.model, &c.effort)
        };
        body["output_config"] = json!({ "effort": effort });
    }
    if claude {
        // Automatic prompt caching: the history is a stable prefix within a
        // conversation (the system prompt's own breakpoint is in `system_field`).
        body["cache_control"] = json!({ "type": "ephemeral" });
    }
    if req.quick && claude {
        if let Some(thinking) = thinking_off(&c.model) {
            body["thinking"] = thinking;
        }
    }

    let rb = c
        .http
        .post(messages_url(&c.base_url))
        .header("x-api-key", key)
        .header("anthropic-version", API_VERSION);
    // Anthropic-compatible proxies (OpenCode Go) may expect bearer auth instead.
    let mut rb = c.decorate(rb, c.provider != crate::provider::ProviderId::Anthropic);
    if supports_fallbacks(&c.model) {
        // Re-run classifier refusals on the recommended fallback model, server side.
        body["fallbacks"] = json!("default");
        rb = rb.header("anthropic-beta", "server-side-fallback-2026-07-01");
    }

    let url = messages_url(&c.base_url);
    let req_id = crate::trace::request("anthropic", &url, &c.model, &body);
    let resp = check(rb.json(&body).send().await?).await?;
    let mut parts: Vec<Part> = Vec::new();
    let mut stop: Option<String> = None;
    let mut refusal = String::new();
    let mut usage = Usage::default();
    let mut parser = SseParser::default();
    let mut bytes = resp.bytes_stream();

    while let Some(chunk) = bytes.next().await {
        for ev in parser.push(&chunk?) {
            crate::trace::sse(req_id, &ev.event, &ev.data);
            let Ok(v) = serde_json::from_str::<Value>(&ev.data) else {
                continue;
            };
            let idx = v["index"].as_u64().unwrap_or(0) as usize;
            match v["type"].as_str().unwrap_or_default() {
                "content_block_start" => {
                    let cb = &v["content_block"];
                    let part = match cb["type"].as_str().unwrap_or_default() {
                        "text" => Part::Text(cb["text"].as_str().unwrap_or_default().to_string()),
                        "tool_use" => {
                            let name = cb["name"].as_str().unwrap_or_default().to_string();
                            on(StreamEvent::ToolStart(&name));
                            Part::Tool {
                                id: cb["id"].as_str().unwrap_or_default().to_string(),
                                name,
                                json: String::new(),
                            }
                        }
                        "thinking" => Part::Thinking {
                            thinking: cb["thinking"].as_str().unwrap_or_default().to_string(),
                            signature: cb["signature"].as_str().unwrap_or_default().to_string(),
                        },
                        _ => Part::Raw(cb.clone()),
                    };
                    while parts.len() <= idx {
                        parts.push(Part::Empty);
                    }
                    parts[idx] = part;
                }
                "content_block_delta" => {
                    let d = &v["delta"];
                    match (parts.get_mut(idx), d["type"].as_str().unwrap_or_default()) {
                        (Some(Part::Text(t)), "text_delta") => {
                            let s = d["text"].as_str().unwrap_or_default();
                            t.push_str(s);
                            on(StreamEvent::Text(s));
                        }
                        (Some(Part::Tool { json, name, .. }), "input_json_delta") => {
                            json.push_str(d["partial_json"].as_str().unwrap_or_default());
                            on(StreamEvent::ToolInput { name, json });
                        }
                        (Some(Part::Thinking { thinking, .. }), "thinking_delta") => {
                            let s = d["thinking"].as_str().unwrap_or_default();
                            thinking.push_str(s);
                            on(StreamEvent::Thinking);
                        }
                        (Some(Part::Thinking { signature, .. }), "signature_delta") => {
                            signature.push_str(d["signature"].as_str().unwrap_or_default());
                        }
                        _ => {}
                    }
                }
                "message_start" => read_usage(&v["message"]["usage"], &mut usage),
                "message_delta" => {
                    read_usage(&v["usage"], &mut usage);
                    if let Some(s) = v["delta"]["stop_reason"].as_str() {
                        stop = Some(s.to_string());
                    }
                    let details = &v["delta"]["stop_details"];
                    if !details.is_null() {
                        refusal = details["explanation"]
                            .as_str()
                            .or_else(|| details["category"].as_str())
                            .unwrap_or_default()
                            .to_string();
                    }
                }
                "error" => bail!(
                    "{}",
                    v["error"]["message"].as_str().unwrap_or("stream error")
                ),
                _ => {}
            }
        }
    }

    let stop = match stop.as_deref() {
        Some("end_turn") | Some("stop_sequence") | None => StopReason::EndTurn,
        Some("tool_use") => StopReason::ToolUse,
        Some("max_tokens") => StopReason::MaxTokens,
        // A refusal may arrive mid-stream: discard any partial output.
        Some("refusal") => {
            return Ok(Response {
                content: vec![],
                stop: StopReason::Refusal(refusal),
                usage,
            })
        }
        Some(other) => StopReason::Other(other.to_string()),
    };

    let content = parts
        .into_iter()
        .filter_map(|p| match p {
            Part::Empty => None,
            Part::Text(text) => (!text.is_empty()).then_some(Block::Text { text }),
            Part::Tool { id, name, json } => Some(Block::ToolUse {
                id,
                name,
                input: parse_tool_input(&json),
            }),
            // Thinking blocks are replayed unchanged on later turns.
            Part::Thinking {
                thinking,
                signature,
            } => Some(Block::Opaque {
                wire: Wire::Anthropic,
                value: json!({ "type": "thinking", "thinking": thinking, "signature": signature }),
            }),
            Part::Raw(value) => Some(Block::Opaque {
                wire: Wire::Anthropic,
                value,
            }),
        })
        .collect();

    Ok(Response {
        content,
        stop,
        usage,
    })
}

pub async fn list_models(c: &Client) -> Result<Vec<ModelInfo>> {
    let key = c
        .api_key
        .as_deref()
        .ok_or_else(|| anyhow!("No Anthropic API key."))?;
    let resp = c
        .http
        .get(format!("{}/v1/models?limit=100", c.base_url))
        .header("x-api-key", key)
        .header("anthropic-version", API_VERSION)
        .send()
        .await?;
    let v: Value = check(resp).await?.json().await?;
    Ok(v["data"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| {
                    let id = m["id"].as_str()?.to_string();
                    let name = m["display_name"].as_str().unwrap_or(&id).to_string();
                    Some(ModelInfo { id, name })
                })
                .collect()
        })
        .unwrap_or_default())
}

/// The system prompt, for Claude as a block with its own cache breakpoint:
/// automatic caching alone writes the cache at the end of the last message,
/// so a new conversation (a different first message) never reads it, and every
/// first message wrote the whole system prompt again. With the breakpoint,
/// the tools and system prompt are one cached prefix every conversation shares.
fn system_field(system: &str, claude: bool) -> Value {
    if !claude || system.is_empty() {
        return json!(system);
    }
    json!([{ "type": "text", "text": system, "cache_control": { "type": "ephemeral" } }])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_caches_the_system_prompt_on_its_own() {
        let v = system_field("You are Tinker.", true);
        assert_eq!(v[0]["text"], "You are Tinker.");
        assert_eq!(v[0]["cache_control"]["type"], "ephemeral");
        // Other models on the Anthropic wire, and no system prompt, stay plain.
        assert_eq!(
            system_field("You are Tinker.", false),
            json!("You are Tinker.")
        );
        assert_eq!(system_field("", true), json!(""));
    }

    #[test]
    fn effort_is_clamped_per_model() {
        assert!(supports_effort("claude-opus-5-5"));
        assert!(!supports_effort("claude-haiku-4-5"));
        assert_eq!(effort_for("claude-opus-4-5", "max"), "high");
        assert_eq!(effort_for("claude-opus-5-5", "xhigh"), "xhigh");
    }

    #[test]
    fn builds_messages_url_for_both_base_styles() {
        assert_eq!(
            messages_url("https://api.anthropic.com"),
            "https://api.anthropic.com/v1/messages"
        );
        assert_eq!(
            messages_url("https://opencode.ai/zen/go/v1"),
            "https://opencode.ai/zen/go/v1/messages"
        );
    }

    #[test]
    fn quick_mode_turns_thinking_off_where_allowed() {
        assert_eq!(thinking_off("claude-opus-5-5"), None);
        assert_eq!(
            thinking_off("claude-sonnet-5-5").unwrap()["type"],
            "between_tools"
        );
        assert_eq!(
            thinking_off("claude-haiku-4-5").unwrap()["type"],
            "disabled"
        );
    }

    #[test]
    fn opaque_blocks_only_replay_to_anthropic() {
        let msgs = [Message {
            role: Role::Assistant,
            content: vec![
                Block::Opaque {
                    wire: Wire::Anthropic,
                    value: json!({"type": "thinking", "thinking": "", "signature": "s"}),
                },
                Block::Opaque {
                    wire: Wire::OpenAi,
                    value: json!({"x": 1}),
                },
                Block::Text {
                    text: String::new(),
                },
                Block::Text { text: "hi".into() },
            ],
        }];
        let w = wire_messages(&msgs);
        assert_eq!(w[0]["content"].as_array().unwrap().len(), 2);
        assert_eq!(w[0]["content"][0]["signature"], "s");
    }

    #[test]
    fn pictures_are_base64_image_blocks() {
        let msgs = [Message {
            role: Role::User,
            content: vec![
                Block::Image {
                    media_type: "image/jpeg".into(),
                    data: "QUJD".into(),
                },
                Block::Text {
                    text: "what?".into(),
                },
            ],
        }];
        let w = wire_messages(&msgs);
        assert_eq!(w[0]["content"][0]["type"], "image");
        assert_eq!(w[0]["content"][0]["source"]["type"], "base64");
        assert_eq!(w[0]["content"][0]["source"]["media_type"], "image/jpeg");
        assert_eq!(w[0]["content"][0]["source"]["data"], "QUJD");
        assert_eq!(w[0]["content"][1]["text"], "what?");
    }
}
