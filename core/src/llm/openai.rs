//! OpenAI-compatible Chat Completions. Works with OpenAI, OpenCode Go, Mistral, OpenRouter,
//! Ollama, LM Studio, llama.cpp server, vLLM and most proxies.

use super::{
    check, parse_tool_input, sse::SseParser, Block, Client, Message, ModelInfo, OnEvent, Request,
    Response, Role, StopReason, StreamEvent, Usage,
};
use crate::provider::{ProviderId, Wire};
use anyhow::{bail, Result};
use futures_util::StreamExt;
use serde_json::{json, Value};

/// `openrouter`: send kept `reasoning_details` back; other servers may refuse the field.
pub(super) fn wire_messages(system: &str, msgs: &[Message], openrouter: bool) -> Vec<Value> {
    let mut out = vec![json!({ "role": "system", "content": system })];
    for m in msgs {
        match m.role {
            Role::User => {
                let mut texts = Vec::new();
                let mut images = Vec::new();
                for b in &m.content {
                    match b {
                        // Tool results must directly follow the assistant tool calls.
                        Block::ToolResult {
                            tool_use_id,
                            content,
                            ..
                        } => out.push(json!({
                            "role": "tool",
                            "tool_call_id": tool_use_id,
                            "content": content,
                        })),
                        Block::Text { text } => texts.push(text.as_str()),
                        Block::Image { media_type, data } => images.push(json!({
                            "type": "image_url",
                            "image_url": { "url": format!("data:{media_type};base64,{data}") },
                        })),
                        _ => {}
                    }
                }
                if !images.is_empty() {
                    // Pictures need the list form of `content`: the text, then each picture.
                    let mut parts = vec![json!({ "type": "text", "text": texts.join("\n\n") })];
                    parts.extend(images);
                    out.push(json!({ "role": "user", "content": parts }));
                } else if !texts.is_empty() {
                    out.push(json!({ "role": "user", "content": texts.join("\n\n") }));
                }
            }
            Role::Assistant => {
                let calls: Vec<Value> = m
                    .tool_uses()
                    .into_iter()
                    .map(|(id, name, input)| {
                        json!({
                            "id": id,
                            "type": "function",
                            "function": { "name": name, "arguments": input.to_string() },
                        })
                    })
                    .collect();
                let mut v = json!({ "role": "assistant", "content": m.text() });
                if !calls.is_empty() {
                    v["tool_calls"] = Value::Array(calls);
                }
                if openrouter {
                    for b in &m.content {
                        if let Block::Opaque {
                            wire: Wire::OpenAi,
                            value,
                        } = b
                        {
                            v["reasoning_details"] = value.clone();
                        }
                    }
                }
                out.push(v);
            }
        }
    }
    out
}

#[derive(Default)]
struct Call {
    id: String,
    name: String,
    args: String,
}

pub async fn stream(c: &Client, req: &Request<'_>, on: &mut OnEvent<'_>) -> Result<Response> {
    if c.base_url.is_empty() {
        bail!("No base URL configured. Type /model-login to set one.");
    }
    let openrouter = c.provider == ProviderId::OpenRouter;
    let mut body = json!({
        "model": c.model,
        "stream": true,
        "messages": wire_messages(req.system, req.messages, openrouter),
    });
    // Mistral does not list `stream_options`; it sends the usage in the last chunk anyway.
    if c.provider != ProviderId::Mistral {
        body["stream_options"] = json!({ "include_usage": true });
    }
    // Claude only caches when asked to; OpenRouter's other models cache by themselves.
    if openrouter && c.model.trim_start_matches('~').starts_with("anthropic/") {
        body["cache_control"] = json!({ "type": "ephemeral" });
    }
    if !req.tools.is_empty() {
        body["tools"] = req
            .tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "function": { "name": t.name, "description": t.description, "parameters": t.schema },
                })
            })
            .collect();
    }

    let url = format!("{}/chat/completions", c.base_url);
    let req_id = crate::trace::request("openai", &url, &c.model, &body);
    let rb = c.http.post(&url).json(&body);
    let resp = check(c.decorate(rb, true).send().await?).await?;

    let mut text = ThinkFilter::default();
    let mut calls: Vec<Call> = Vec::new();
    let mut reasoning: Vec<Value> = Vec::new();
    let mut finish: Option<String> = None;
    let mut usage = Usage::default();

    let is_json = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"));

    if is_json {
        // Some servers ignore `stream: true` and answer in one piece.
        let v: Value = resp.json().await?;
        crate::trace::sse(req_id, "", &v.to_string());
        // A failure can still come as a 200 with no choices.
        if !v["error"].is_null() {
            bail!(
                "{}",
                v["error"]["message"].as_str().unwrap_or("model error")
            );
        }
        let choice = &v["choices"][0];
        apply_delta(&choice["message"], &mut text, &mut calls, on);
        merge_reasoning(&mut reasoning, &choice["message"]);
        finish = choice["finish_reason"].as_str().map(str::to_string);
        if v["usage"].is_object() {
            usage = Usage::from_openai(&v["usage"]);
        }
    } else {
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
                if !v["error"].is_null() {
                    bail!(
                        "{}",
                        v["error"]["message"].as_str().unwrap_or("stream error")
                    );
                }
                // The usage chunk (`include_usage`) has no choices.
                if v["usage"].is_object() {
                    usage = Usage::from_openai(&v["usage"]);
                }
                let choice = &v["choices"][0];
                apply_delta(&choice["delta"], &mut text, &mut calls, on);
                merge_reasoning(&mut reasoning, &choice["delta"]);
                if let Some(f) = choice["finish_reason"].as_str() {
                    finish = Some(f.to_string());
                }
            }
        }
    }

    let text = text.finish();
    let mut content = Vec::new();
    if !text.is_empty() {
        content.push(Block::Text { text });
    }
    let had_calls = !calls.is_empty();
    if openrouter && had_calls && !reasoning.is_empty() {
        content.push(Block::Opaque {
            wire: Wire::OpenAi,
            value: Value::Array(reasoning),
        });
    }
    for (i, call) in calls.into_iter().enumerate() {
        if call.name.is_empty() {
            continue;
        }
        let id = if call.id.is_empty() {
            format!("call_{i}")
        } else {
            call.id
        };
        content.push(Block::ToolUse {
            id,
            name: call.name,
            input: parse_tool_input(&call.args),
        });
    }

    let stop = match finish.as_deref() {
        _ if had_calls => StopReason::ToolUse,
        Some("length") => StopReason::MaxTokens,
        Some("content_filter") => StopReason::Refusal("content filter".into()),
        Some("stop") | None => StopReason::EndTurn,
        Some(other) => StopReason::Other(other.to_string()),
    };
    Ok(Response {
        content,
        stop,
        usage,
    })
}

const OPEN: &str = "<think>";
const CLOSE: &str = "</think>";

/// Keeps reasoning that some local models (Qwen, DeepSeek-R1 distills) write
/// inline as `<think>…</think>` out of the reply. When the chat template adds
/// the opening tag itself, only `</think>` arrives: everything before it was
/// reasoning, so the reply so far is dropped.
#[derive(Default)]
struct ThinkFilter {
    reply: String,
    inside: bool,
    /// A tail that may be the start of a tag split across chunks.
    pending: String,
}

impl ThinkFilter {
    fn push(&mut self, t: &str, on: &mut OnEvent<'_>) {
        self.pending.push_str(t);
        loop {
            if self.inside {
                if let Some(i) = self.pending.find(CLOSE) {
                    self.pending.drain(..i + CLOSE.len());
                    self.inside = false;
                    continue;
                }
                let keep = partial_tag(&self.pending);
                self.pending.drain(..self.pending.len() - keep);
                on(StreamEvent::Thinking);
                return;
            }
            let open = self.pending.find(OPEN);
            let close = self.pending.find(CLOSE);
            match (open, close) {
                (Some(o), c) if c.map_or(true, |c| o < c) => {
                    let before = self.pending[..o].to_string();
                    self.emit(&before, on);
                    self.pending.drain(..o + OPEN.len());
                    self.inside = true;
                    on(StreamEvent::Thinking);
                }
                (_, Some(c)) => {
                    // An unopened close tag: what came before was reasoning. The
                    // Thinking event also makes the UI restart its streamed text.
                    self.reply.clear();
                    self.pending.drain(..c + CLOSE.len());
                    on(StreamEvent::Thinking);
                }
                (None, None) => {
                    let keep = partial_tag(&self.pending);
                    let out: String = self.pending.drain(..self.pending.len() - keep).collect();
                    self.emit(&out, on);
                    return;
                }
                _ => unreachable!(),
            }
        }
    }

    fn emit(&mut self, s: &str, on: &mut OnEvent<'_>) {
        // The reply usually follows `</think>` after a blank line.
        let s = if self.reply.is_empty() {
            s.trim_start()
        } else {
            s
        };
        if !s.is_empty() {
            self.reply.push_str(s);
            on(StreamEvent::Text(s));
        }
    }

    fn finish(mut self) -> String {
        if !self.inside {
            let rest = std::mem::take(&mut self.pending);
            self.reply.push_str(if self.reply.is_empty() {
                rest.trim_start()
            } else {
                &rest
            });
        }
        self.reply
    }
}

/// Length of the longest suffix of `s` that could begin a think tag.
fn partial_tag(s: &str) -> usize {
    (1..CLOSE.len().min(s.len() + 1))
        .rev()
        .find(|&n| {
            s.is_char_boundary(s.len() - n) && {
                let tail = &s[s.len() - n..];
                OPEN.starts_with(tail) || CLOSE.starts_with(tail)
            }
        })
        .unwrap_or(0)
}

fn apply_delta(delta: &Value, text: &mut ThinkFilter, calls: &mut Vec<Call>, on: &mut OnEvent<'_>) {
    if let Some(t) = delta["content"].as_str() {
        if !t.is_empty() {
            text.push(t, on);
        }
    }
    // Mistral's reasoning models send a list of chunks instead: `thinking`
    // ones while they reason, then `text` ones with the reply.
    for chunk in delta["content"].as_array().into_iter().flatten() {
        match chunk["type"].as_str() {
            Some("text") => {
                if let Some(t) = chunk["text"].as_str().filter(|t| !t.is_empty()) {
                    text.push(t, on);
                }
            }
            Some("thinking") => on(StreamEvent::Thinking),
            _ => {}
        }
    }
    for key in ["reasoning_content", "reasoning"] {
        if delta[key].as_str().is_some_and(|t| !t.is_empty()) {
            on(StreamEvent::Thinking);
        }
    }
    let Some(arr) = delta["tool_calls"].as_array() else {
        return;
    };
    for tc in arr {
        let has_id = tc["id"].as_str().is_some_and(|s| !s.is_empty());
        let idx = tc["index"]
            .as_u64()
            .map(|i| i as usize)
            .unwrap_or(if has_id {
                calls.len()
            } else {
                calls.len().saturating_sub(1)
            });
        while calls.len() <= idx {
            calls.push(Call::default());
        }
        let call = &mut calls[idx];
        if let Some(id) = tc["id"].as_str() {
            call.id = id.to_string();
        }
        let f = &tc["function"];
        if let Some(name) = f["name"].as_str() {
            if call.name.is_empty() && !name.is_empty() {
                call.name = name.to_string();
                on(StreamEvent::ToolStart(name));
            }
        }
        match &f["arguments"] {
            Value::String(s) => call.args.push_str(s),
            // Some local servers send already-parsed arguments.
            v @ Value::Object(_) => call.args = v.to_string(),
            _ => continue,
        }
        if !call.name.is_empty() {
            on(StreamEvent::ToolInput {
                name: &call.name,
                json: &call.args,
            });
        }
    }
}

/// Adds the `reasoning_details` of a delta to those kept so far. OpenRouter
/// wants them back unchanged after a tool call, as whole blocks: a block streams
/// in pieces that share its `index` and `type`.
fn merge_reasoning(kept: &mut Vec<Value>, delta: &Value) {
    let Some(parts) = delta["reasoning_details"].as_array() else {
        return;
    };
    for part in parts {
        let block = kept
            .iter_mut()
            .find(|k| k["index"] == part["index"] && k["type"] == part["type"]);
        let (Some(block), Some(fields)) = (block, part.as_object()) else {
            kept.push(part.clone());
            continue;
        };
        for (key, value) in fields {
            match (key.as_str(), value.as_str()) {
                ("text" | "summary" | "data", Some(piece)) => {
                    let joined = format!("{}{piece}", block[key.as_str()].as_str().unwrap_or(""));
                    block[key.as_str()] = joined.into();
                }
                _ if !value.is_null() => block[key.as_str()] = value.clone(),
                _ => {}
            }
        }
    }
}

pub async fn list_models(c: &Client) -> Result<Vec<ModelInfo>> {
    // OpenRouter also lists models without tool calling, which cannot run a turn.
    let query = if c.provider == ProviderId::OpenRouter {
        "?supported_parameters=tools"
    } else {
        ""
    };
    let mut rb = c.http.get(format!("{}/models{query}", c.base_url));
    if let Some(key) = &c.api_key {
        rb = rb.bearer_auth(key);
    }
    let v: Value = check(rb.send().await?).await?.json().await?;
    Ok(parse_models(&v))
}

/// The models in a `/models` answer, by id. Mistral answers with a bare array
/// and also lists embedding, OCR and moderation models; only those that chat
/// and call tools can run a turn.
fn parse_models(v: &Value) -> Vec<ModelInfo> {
    let mut models: Vec<ModelInfo> = v["data"]
        .as_array()
        .or(v.as_array())
        .into_iter()
        .flatten()
        .filter(|m| {
            let caps = &m["capabilities"];
            !caps.is_object()
                || (caps["completion_chat"] != false && caps["function_calling"] != false)
        })
        .filter_map(|m| {
            let id = m["id"].as_str()?.to_string();
            Some(ModelInfo {
                name: m["name"].as_str().unwrap_or(&id).to_string(),
                id,
            })
        })
        .collect();
    models.sort_by(|a, b| a.id.cmp(&b.id));
    models
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_results_become_tool_messages_before_user_text() {
        let msgs = [
            Message {
                role: Role::Assistant,
                content: vec![Block::ToolUse {
                    id: "c1".into(),
                    name: "read_file".into(),
                    input: json!({"path": "a"}),
                }],
            },
            Message {
                role: Role::User,
                content: vec![
                    Block::ToolResult {
                        tool_use_id: "c1".into(),
                        content: "x".into(),
                        is_error: false,
                    },
                    Block::Text {
                        text: "next".into(),
                    },
                ],
            },
        ];
        let w = wire_messages("sys", &msgs, false);
        assert_eq!(
            w[1]["tool_calls"][0]["function"]["arguments"],
            "{\"path\":\"a\"}"
        );
        assert_eq!(w[2]["role"], "tool");
        assert_eq!(w[3]["role"], "user");
    }

    #[test]
    fn pictures_make_the_user_content_a_list() {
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
        let w = wire_messages("sys", &msgs, false);
        assert_eq!(w[1]["content"][0]["text"], "what?");
        assert_eq!(
            w[1]["content"][1]["image_url"]["url"],
            "data:image/jpeg;base64,QUJD"
        );
    }

    /// Answers one request with `reply` as an event stream; gives back the
    /// server's address and, once answered, the JSON body it was sent.
    async fn stub(reply: &'static str) -> (String, tokio::task::JoinHandle<Value>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let (mut got, mut buf) = (Vec::new(), [0u8; 4096]);
            let body = loop {
                let n = sock.read(&mut buf).await.unwrap();
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).to_string();
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    continue;
                };
                let len: usize = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length: ")?
                            .parse()
                            .ok()
                    })
                    .unwrap();
                if body.len() >= len {
                    break body.to_string();
                }
            };
            let head =
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
            sock.write_all(head.as_bytes()).await.unwrap();
            sock.write_all(reply.as_bytes()).await.unwrap();
            serde_json::from_str(&body).unwrap()
        });
        (url, server)
    }

    fn client(provider: ProviderId, base_url: String, model: &str) -> Client {
        Client {
            http: reqwest::Client::new(),
            provider,
            base_url,
            api_key: Some("k".into()),
            model: model.into(),
            effort: "high".into(),
            session: None,
            context_window: 0,
        }
    }

    fn ask(messages: &[Message]) -> Request<'_> {
        Request {
            system: "sys",
            messages,
            tools: &[],
            max_tokens: 100,
            quick: false,
        }
    }

    const TOOL_TURN: &str = concat!(
        ": OPENROUTER PROCESSING\n\n",
        r#"data: {"choices":[{"delta":{"reasoning_details":[{"type":"reasoning.text","index":0,"text":"Pl"}]}}]}"#,
        "\n\n",
        r#"data: {"choices":[{"delta":{"reasoning_details":[{"type":"reasoning.text","index":0,"text":"an","signature":"s"}]}}]}"#,
        "\n\n",
        r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"f","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}"#,
        "\n\n",
        r#"data: {"choices":[{"delta":{"content":""},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":10,"completion_tokens":2,"prompt_tokens_details":{"cached_tokens":4,"cache_write_tokens":5}}}"#,
        "\n\n",
        "data: [DONE]\n\n",
    );

    #[tokio::test]
    async fn openrouter_tool_turn_keeps_its_reasoning_for_the_next_request() {
        let msgs = [Message {
            role: Role::User,
            content: vec![Block::Text { text: "go".into() }],
        }];
        let (url, server) = stub(TOOL_TURN).await;
        let c = client(ProviderId::OpenRouter, url, "anthropic/claude-x");
        let resp = c.stream(&ask(&msgs), &mut |_| {}).await.unwrap();
        assert_eq!(server.await.unwrap()["cache_control"]["type"], "ephemeral");
        assert_eq!(resp.stop, StopReason::ToolUse);
        assert_eq!(resp.usage.input, 1);
        assert_eq!((resp.usage.cache_read, resp.usage.cache_write), (4, 5));

        // The next round sends the merged reasoning back with the tool call.
        let history = [
            msgs[0].clone(),
            Message {
                role: Role::Assistant,
                content: resp.content,
            },
        ];
        let (url, server) = stub("data: [DONE]\n\n").await;
        let c = client(ProviderId::OpenRouter, url, "google/gemini-x");
        c.stream(&ask(&history), &mut |_| {}).await.unwrap();
        let body = server.await.unwrap();
        let sent = &body["messages"][2];
        assert_eq!(sent["tool_calls"][0]["id"], "c1");
        assert_eq!(sent["reasoning_details"][0]["text"], "Plan");
        assert_eq!(sent["reasoning_details"][0]["signature"], "s");
        // Not a Claude model, so no cache request.
        assert!(body["cache_control"].is_null());
    }

    #[test]
    fn mistral_lists_only_models_that_chat_and_call_tools() {
        let v = json!([
            {"id": "mistral-large-latest", "capabilities": {"completion_chat": true, "function_calling": true}},
            {"id": "mistral-embed", "capabilities": {"completion_chat": false, "function_calling": false}},
            {"id": "mistral-ocr-latest", "capabilities": {"completion_chat": true, "function_calling": false}},
        ]);
        let ids: Vec<_> = parse_models(&v).into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["mistral-large-latest"]);
        let openai = json!({"data": [{"id": "b"}, {"id": "a", "name": "A"}]});
        let models = parse_models(&openai);
        assert_eq!((models[0].id.as_str(), models[0].name.as_str()), ("a", "A"));
        assert_eq!(models[1].name, "b");
    }

    #[tokio::test]
    async fn mistral_reasoning_chunks_become_thinking_then_the_reply() {
        let msgs = [Message {
            role: Role::User,
            content: vec![Block::Text { text: "go".into() }],
        }];
        let (url, server) = stub(concat!(
            r#"data: {"choices":[{"delta":{"content":[{"type":"thinking","thinking":[{"type":"text","text":"hmm"}]}]}}]}"#,
            "

",
            r#"data: {"choices":[{"delta":{"content":[{"type":"thinking","thinking":[]},{"type":"text","text":"Hel"}]}}]}"#,
            "

",
            r#"data: {"choices":[{"delta":{"content":"lo"},"finish_reason":"stop"}],"usage":{"prompt_tokens":3,"completion_tokens":2}}"#,
            "

",
            "data: [DONE]

",
        ))
        .await;
        let c = client(ProviderId::Mistral, url, "mistral-large-latest");
        let mut thought = false;
        let resp = c
            .stream(&ask(&msgs), &mut |e| {
                thought |= matches!(e, StreamEvent::Thinking)
            })
            .await
            .unwrap();
        assert!(thought);
        assert!(matches!(&resp.content[..], [Block::Text { text }] if text == "Hello"));
        assert_eq!(resp.usage.output, 2);
        // Mistral does not list `stream_options`.
        assert!(server.await.unwrap()["stream_options"].is_null());
    }

    #[tokio::test]
    async fn other_providers_get_no_openrouter_extras() {
        let msgs = [Message {
            role: Role::User,
            content: vec![Block::Text { text: "go".into() }],
        }];
        let (url, server) = stub(TOOL_TURN).await;
        let c = client(ProviderId::Local, url, "anthropic/claude-x");
        let resp = c.stream(&ask(&msgs), &mut |_| {}).await.unwrap();
        assert!(server.await.unwrap()["cache_control"].is_null());
        assert!(!resp
            .content
            .iter()
            .any(|b| matches!(b, Block::Opaque { .. })));
    }

    #[tokio::test]
    async fn an_error_in_the_middle_of_the_stream_fails_the_request() {
        let msgs = [Message {
            role: Role::User,
            content: vec![Block::Text { text: "go".into() }],
        }];
        let (url, _server) = stub(concat!(
            r#"data: {"error":{"code":"server_error","message":"Provider disconnected unexpectedly"},"choices":[{"index":0,"delta":{"content":""},"finish_reason":"error"}]}"#,
            "\n\n",
        ))
        .await;
        let c = client(ProviderId::OpenRouter, url, "m");
        let e = c.stream(&ask(&msgs), &mut |_| {}).await.unwrap_err();
        assert_eq!(e.to_string(), "Provider disconnected unexpectedly");
    }

    #[test]
    fn streamed_reasoning_details_become_whole_blocks() {
        let mut kept = Vec::new();
        for d in [
            json!({"reasoning_details": [{"type": "reasoning.text", "index": 0, "text": "Pla", "signature": null, "format": "f"}]}),
            json!({"content": "no details here"}),
            json!({"reasoning_details": [{"type": "reasoning.text", "index": 0, "text": "n.", "signature": "s"}]}),
            json!({"reasoning_details": [{"type": "reasoning.encrypted", "index": 1, "data": "x"}]}),
        ] {
            merge_reasoning(&mut kept, &d);
        }
        assert_eq!(
            Value::Array(kept),
            json!([
                {"type": "reasoning.text", "index": 0, "text": "Plan.", "signature": "s", "format": "f"},
                {"type": "reasoning.encrypted", "index": 1, "data": "x"},
            ])
        );
    }

    #[test]
    fn reasoning_details_go_back_only_to_openrouter() {
        let msgs = [Message {
            role: Role::Assistant,
            content: vec![
                Block::Opaque {
                    wire: Wire::OpenAi,
                    value: json!([{"type": "reasoning.encrypted", "data": "x"}]),
                },
                Block::Opaque {
                    wire: Wire::Anthropic,
                    value: json!({"type": "thinking"}),
                },
                Block::ToolUse {
                    id: "c1".into(),
                    name: "read_file".into(),
                    input: json!({}),
                },
            ],
        }];
        let w = wire_messages("sys", &msgs, true);
        assert_eq!(w[1]["reasoning_details"][0]["data"], "x");
        assert!(wire_messages("sys", &msgs, false)[1]["reasoning_details"].is_null());
    }

    #[test]
    fn accumulates_streamed_tool_calls() {
        let (mut text, mut calls) = (ThinkFilter::default(), Vec::new());
        let mut on = |_: StreamEvent<'_>| {};
        for d in [
            json!({"tool_calls": [{"index": 0, "id": "a", "function": {"name": "render_ui", "arguments": "{\"ti"}}]}),
            json!({"tool_calls": [{"index": 0, "function": {"arguments": "tle\":\"x\"}"}}]}),
        ] {
            apply_delta(&d, &mut text, &mut calls, &mut on);
        }
        assert_eq!(calls.len(), 1);
        assert_eq!(parse_tool_input(&calls[0].args)["title"], "x");
    }

    /// Feeds `chunks` through the filter; returns (streamed text, final reply).
    fn think(chunks: &[&str]) -> (String, String) {
        let mut f = ThinkFilter::default();
        let mut streamed = String::new();
        let mut on = |e: StreamEvent<'_>| match e {
            StreamEvent::Text(t) => streamed.push_str(t),
            // The UI restarts its streamed text after a Thinking activity.
            StreamEvent::Thinking => streamed.clear(),
            _ => {}
        };
        for c in chunks {
            f.push(c, &mut on);
        }
        let reply = f.finish();
        (streamed, reply)
    }

    #[test]
    fn strips_inline_think_blocks() {
        let r = think(&["<thi", "nk>Plan it.</th", "ink>\n\nHowdy!"]);
        assert_eq!(r, ("Howdy!".into(), "Howdy!".into()));
    }

    #[test]
    fn drops_reasoning_before_an_unopened_close_tag() {
        let r = think(&[
            "Howdy! What can I build",
            " for you today?\n</",
            "think>\n\nHowdy! What would you like to build?",
        ]);
        assert_eq!(r.1, "Howdy! What would you like to build?");
        assert_eq!(r.0, r.1);
    }

    #[test]
    fn plain_text_passes_through() {
        let r = think(&["a < b", " and x </t", "able>"]);
        assert_eq!(
            r,
            ("a < b and x </table>".into(), "a < b and x </table>".into())
        );
    }

    #[test]
    fn unclosed_think_hides_the_rest() {
        assert_eq!(think(&["Hi <think>still going"]).1, "Hi ");
    }
}
