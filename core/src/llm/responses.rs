//! OpenAI Responses API (`/responses`). OpenCode Go serves some models
//! (Grok, GPT, Muse Spark) only through it.

use super::{
    check, parse_tool_input, sse::SseParser, Block, Client, Message, OnEvent, Request, Response,
    Role, StopReason, StreamEvent, Usage,
};
use anyhow::{bail, Result};
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Conversation → Responses `input` items. Reasoning items aren't replayed:
/// with `store: false` they would need encrypted content we don't keep.
pub(super) fn input_items(msgs: &[Message]) -> Vec<Value> {
    let mut items = Vec::new();
    for m in msgs {
        for b in &m.content {
            match (m.role, b) {
                (Role::User, Block::Text { text }) => items.push(
                    json!({ "role": "user", "content": [{ "type": "input_text", "text": text }] }),
                ),
                (Role::User, Block::Image { media_type, data }) => items.push(json!({
                    "role": "user",
                    "content": [{
                        "type": "input_image",
                        "image_url": format!("data:{media_type};base64,{data}"),
                    }],
                })),
                (
                    Role::User,
                    Block::ToolResult {
                        tool_use_id,
                        content,
                        ..
                    },
                ) => items.push(json!({
                    "type": "function_call_output",
                    "call_id": tool_use_id,
                    "output": content,
                })),
                (Role::Assistant, Block::Text { text }) if !text.is_empty() => items.push(json!({
                    "type": "message",
                    "role": "assistant",
                    "content": [{ "type": "output_text", "text": text }],
                })),
                (Role::Assistant, Block::ToolUse { id, name, input }) => items.push(json!({
                    "type": "function_call",
                    "call_id": id,
                    "name": name,
                    "arguments": input.to_string(),
                })),
                _ => {}
            }
        }
    }
    items
}

/// Final output items → our blocks.
fn blocks_from_output(output: &[Value]) -> Vec<Block> {
    let mut blocks = Vec::new();
    for item in output {
        match item["type"].as_str().unwrap_or_default() {
            "message" => {
                let text: String = item["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|c| c["type"] == "output_text")
                    .filter_map(|c| c["text"].as_str())
                    .collect();
                if !text.is_empty() {
                    blocks.push(Block::Text { text });
                }
            }
            "function_call" => blocks.push(Block::ToolUse {
                id: item["call_id"]
                    .as_str()
                    .or_else(|| item["id"].as_str())
                    .unwrap_or("call")
                    .to_string(),
                name: item["name"].as_str().unwrap_or_default().to_string(),
                input: parse_tool_input(item["arguments"].as_str().unwrap_or_default()),
            }),
            _ => {}
        }
    }
    blocks
}

fn stop_reason(status: &str, incomplete: &Value, blocks: &[Block]) -> StopReason {
    if blocks.iter().any(|b| matches!(b, Block::ToolUse { .. })) {
        return StopReason::ToolUse;
    }
    match status {
        "incomplete" if incomplete["reason"] == "content_filter" => {
            StopReason::Refusal("content filter".into())
        }
        "incomplete" => StopReason::MaxTokens,
        "completed" | "" => StopReason::EndTurn,
        other => StopReason::Other(other.to_string()),
    }
}

pub async fn stream(c: &Client, req: &Request<'_>, on: &mut OnEvent<'_>) -> Result<Response> {
    let mut body = json!({
        "model": c.model,
        "instructions": req.system,
        "input": input_items(req.messages),
        "stream": true,
        "store": false,
    });
    if !req.tools.is_empty() {
        body["tools"] = req
            .tools
            .iter()
            .map(|t| json!({ "type": "function", "name": t.name, "description": t.description, "parameters": t.schema }))
            .collect();
    }
    let url = format!("{}/responses", c.base_url);
    let req_id = crate::trace::request("responses", &url, &c.model, &body);
    let rb = c.http.post(&url).json(&body);
    let resp = check(c.decorate(rb, true).send().await?).await?;

    let is_json = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"));
    if is_json {
        let v: Value = resp.json().await?;
        crate::trace::sse(req_id, "", &v.to_string());
        let blocks = blocks_from_output(
            v["output"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default(),
        );
        let stop = stop_reason(
            v["status"].as_str().unwrap_or_default(),
            &v["incomplete_details"],
            &blocks,
        );
        return Ok(Response {
            content: blocks,
            stop,
            usage: Usage::from_openai(&v["usage"]),
        });
    }

    // Items as they finish, by output index; replaced by the final response if it has them.
    let mut items: BTreeMap<u64, Value> = BTreeMap::new();
    let mut final_response: Option<Value> = None;
    // Function calls being streamed, by output index: (name, arguments so far).
    let mut calls: BTreeMap<u64, (String, String)> = BTreeMap::new();
    let mut parser = SseParser::default();
    let mut bytes = resp.bytes_stream();
    'outer: while let Some(chunk) = bytes.next().await {
        for ev in parser.push(&chunk?) {
            crate::trace::sse(req_id, &ev.event, &ev.data);
            if ev.data.trim() == "[DONE]" {
                break 'outer;
            }
            let Ok(v) = serde_json::from_str::<Value>(&ev.data) else {
                continue;
            };
            let kind = v["type"].as_str().unwrap_or(ev.event.as_str()).to_string();
            match kind.as_str() {
                "response.output_text.delta" => {
                    if let Some(d) = v["delta"].as_str() {
                        on(StreamEvent::Text(d));
                    }
                }
                "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                    on(StreamEvent::Thinking)
                }
                "response.output_item.added" => {
                    let item = &v["item"];
                    match item["type"].as_str() {
                        Some("function_call") => {
                            let name = item["name"].as_str().unwrap_or_default();
                            on(StreamEvent::ToolStart(name));
                            let at = v["output_index"].as_u64().unwrap_or(0);
                            calls.insert(at, (name.to_string(), String::new()));
                        }
                        Some("reasoning") => on(StreamEvent::Thinking),
                        _ => {}
                    }
                }
                "response.function_call_arguments.delta" => {
                    let at = v["output_index"].as_u64().unwrap_or(0);
                    let delta = v["delta"].as_str();
                    if let (Some((name, json)), Some(d)) = (calls.get_mut(&at), delta) {
                        json.push_str(d);
                        on(StreamEvent::ToolInput { name, json });
                    }
                }
                "response.output_item.done" => {
                    items.insert(
                        v["output_index"].as_u64().unwrap_or(items.len() as u64),
                        v["item"].clone(),
                    );
                }
                "response.completed" | "response.incomplete" => {
                    final_response = Some(v["response"].clone());
                }
                "response.failed" => bail!(
                    "{}",
                    v["response"]["error"]["message"]
                        .as_str()
                        .unwrap_or("The response failed.")
                ),
                "error" => bail!(
                    "{}",
                    v["message"]
                        .as_str()
                        .or_else(|| v["error"]["message"].as_str())
                        .unwrap_or("stream error")
                ),
                _ => {}
            }
        }
    }

    let fin = final_response.unwrap_or(Value::Null);
    let output: Vec<Value> = match fin["output"].as_array() {
        Some(o) if !o.is_empty() => o.clone(),
        _ => items.into_values().collect(),
    };
    let blocks = blocks_from_output(&output);
    let stop = stop_reason(
        fin["status"].as_str().unwrap_or_default(),
        &fin["incomplete_details"],
        &blocks,
    );
    Ok(Response {
        content: blocks,
        stop,
        usage: Usage::from_openai(&fin["usage"]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_history_to_input_items() {
        let msgs = [
            Message {
                role: Role::User,
                content: vec![Block::Text { text: "hi".into() }],
            },
            Message {
                role: Role::Assistant,
                content: vec![
                    Block::Text { text: "ok".into() },
                    Block::ToolUse {
                        id: "c1".into(),
                        name: "render_ui".into(),
                        input: json!({"title": "x"}),
                    },
                ],
            },
            Message {
                role: Role::User,
                content: vec![Block::ToolResult {
                    tool_use_id: "c1".into(),
                    content: "done".into(),
                    is_error: false,
                }],
            },
        ];
        let items = input_items(&msgs);
        assert_eq!(items[0]["content"][0]["type"], "input_text");
        assert_eq!(items[1]["role"], "assistant");
        assert_eq!(items[2]["type"], "function_call");
        assert_eq!(items[2]["arguments"], "{\"title\":\"x\"}");
        assert_eq!(items[3]["type"], "function_call_output");
        assert_eq!(items[3]["call_id"], "c1");
    }

    #[test]
    fn reads_output_items() {
        let output = [
            json!({"type": "reasoning", "summary": []}),
            json!({"type": "message", "content": [{"type": "output_text", "text": "Hello"}]}),
            json!({"type": "function_call", "call_id": "call_9", "name": "open_url", "arguments": "{\"url\":\"a.com\"}"}),
        ];
        let blocks = blocks_from_output(&output);
        assert_eq!(blocks.len(), 2);
        assert!(
            matches!(&blocks[1], Block::ToolUse { id, input, .. } if id == "call_9" && input["url"] == "a.com")
        );
        assert_eq!(
            stop_reason("completed", &Value::Null, &blocks),
            StopReason::ToolUse
        );
        assert_eq!(
            stop_reason("incomplete", &json!({"reason": "max_output_tokens"}), &[]),
            StopReason::MaxTokens
        );
    }
}
