//! Provider-neutral chat model client. Two wire formats are supported:
//! the Anthropic Messages API and OpenAI-compatible Chat Completions
//! (OpenAI, OpenCode Go, Mistral, OpenRouter, Ollama, LM Studio, llama.cpp, vLLM, ...).

mod anthropic;
pub mod context;
mod openai;
mod responses;
mod sse;
pub mod stubs;

use crate::provider::{ProviderId, Wire};
use anyhow::{anyhow, Result};
use serde::Serialize;
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Clone, Debug)]
pub enum Block {
    Text {
        text: String,
    },
    /// A picture the user attached: base64 data and its media type.
    Image {
        media_type: String,
        data: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
        content: String,
        is_error: bool,
    },
    /// A provider-specific block (e.g. Anthropic `thinking`) that must be
    /// replayed verbatim to the same wire format and is dropped for others.
    Opaque {
        wire: Wire,
        value: Value,
    },
}

#[derive(Clone, Debug)]
pub struct Message {
    pub role: Role,
    pub content: Vec<Block>,
}

impl Message {
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter_map(|b| match b {
                Block::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    pub fn tool_uses(&self) -> Vec<(String, String, Value)> {
        self.content
            .iter()
            .filter_map(|b| match b {
                Block::ToolUse { id, name, input } => {
                    Some((id.clone(), name.clone(), input.clone()))
                }
                _ => None,
            })
            .collect()
    }
}

#[derive(Clone)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
    /// Stream this tool's (potentially large) input as it is generated.
    pub eager: bool,
}

pub struct Request<'a> {
    pub system: &'a str,
    pub messages: &'a [Message],
    pub tools: &'a [ToolSpec],
    pub max_tokens: u32,
    /// Classification-style call: no (or minimal) thinking, lowest effort.
    pub quick: bool,
}

#[derive(Debug)]
pub enum StreamEvent<'a> {
    Text(&'a str),
    Thinking,
    ToolStart(&'a str),
    /// The arguments of the tool call being streamed, as far as they have
    /// arrived (unfinished JSON), after each new piece.
    ToolInput {
        name: &'a str,
        json: &'a str,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
    Refusal(String),
    Other(String),
}

/// Token counts for one model call. `input` excludes cached tokens, whatever
/// the wire format counts, so the four fields can simply be added up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl Usage {
    /// OpenAI-style `usage` object (Chat Completions or Responses). Their
    /// prompt counts include cached tokens, so those are split out.
    fn from_openai(v: &Value) -> Usage {
        let n = |v: &Value| v.as_u64().unwrap_or(0);
        let prompt = n(&v["prompt_tokens"]).max(n(&v["input_tokens"]));
        let cached = n(&v["prompt_tokens_details"]["cached_tokens"])
            .max(n(&v["input_tokens_details"]["cached_tokens"]));
        // Only OpenRouter reports these.
        let written = n(&v["prompt_tokens_details"]["cache_write_tokens"]);
        Usage {
            input: prompt.saturating_sub(cached).saturating_sub(written),
            output: n(&v["completion_tokens"]).max(n(&v["output_tokens"])),
            cache_read: cached,
            cache_write: written,
        }
    }

    pub fn add(&mut self, other: Usage) {
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
    }
}

#[derive(Debug)]
pub struct Response {
    pub content: Vec<Block>,
    pub stop: StopReason,
    pub usage: Usage,
}

#[derive(Clone, Debug, Serialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
}

/// Marker key put into a tool input whose JSON could not be parsed
/// (typically truncated by `max_tokens`).
pub const INVALID_JSON_KEY: &str = "__invalid_json";

pub type OnEvent<'a> = dyn for<'e> FnMut(StreamEvent<'e>) + Send + 'a;

#[derive(Clone)]
pub struct Client {
    pub http: reqwest::Client,
    pub provider: ProviderId,
    pub base_url: String,
    pub api_key: Option<String>,
    pub model: String,
    pub effort: String,
    /// Stable per-conversation id, sent as `x-opencode-session` (OpenCode Go
    /// requires it for routing and prompt caching).
    pub session: Option<String>,
    /// The model's context window in tokens, as set with the model; 0: the
    /// usual one for the model (`context::window`).
    pub context_window: usize,
}

impl Client {
    /// The context window requests are cut to fit.
    pub fn context_window(&self) -> usize {
        match self.context_window {
            0 => context::window(self.provider, &self.model),
            n => n.max(context::MIN_WINDOW),
        }
    }

    /// The API this request goes to. OpenCode Go serves each model on one of
    /// three endpoints (https://opencode.ai/docs/go/): MiniMax, Qwen and Claude on the
    /// Anthropic-style `/messages`, Grok, GPT and Muse on `/responses`, and the
    /// rest on `/chat/completions`.
    pub fn wire(&self) -> Wire {
        if self.provider != ProviderId::OpenCodeGo {
            return self.provider.wire();
        }
        let m = self.model.to_ascii_lowercase();
        if m.starts_with("minimax") || m.starts_with("qwen") || m.starts_with("claude") {
            Wire::Anthropic
        } else if m.starts_with("grok") || m.starts_with("gpt") || m.starts_with("muse") {
            Wire::Responses
        } else {
            Wire::OpenAi
        }
    }

    pub async fn stream(&self, req: &Request<'_>, on: &mut OnEvent<'_>) -> Result<Response> {
        let result = match self.wire() {
            Wire::Anthropic => anthropic::stream(self, req, on).await,
            Wire::OpenAi => openai::stream(self, req, on).await,
            Wire::Responses => responses::stream(self, req, on).await,
        };
        match &result {
            Ok(r) => crate::trace::log("response", json!({ "stop": format!("{:?}", r.stop) })),
            Err(e) => {
                crate::trace::log("error", json!({ "message": e.to_string() }));
                // Nothing went wrong: the person has to add credit.
                if e.downcast_ref::<OutOfCredit>().is_none() {
                    crate::trace::report(
                        "llm",
                        &e.to_string(),
                        &format!("{:?} {}", self.provider, self.model),
                    );
                }
            }
        }
        result
    }

    pub async fn list_models(&self) -> Result<Vec<ModelInfo>> {
        // Model listing is per provider, not per model.
        match self.provider.wire() {
            Wire::Anthropic => anthropic::list_models(self).await,
            _ => openai::list_models(self).await,
        }
    }

    /// Headers every request carries: bearer auth (unless the wire uses its
    /// own key header) and the session id.
    fn decorate(&self, mut rb: reqwest::RequestBuilder, bearer: bool) -> reqwest::RequestBuilder {
        if bearer {
            if let Some(key) = &self.api_key {
                rb = rb.bearer_auth(key);
            }
        }
        if let Some(session) = &self.session {
            rb = rb.header("x-opencode-session", session);
        }
        rb
    }

    /// One-shot, tool-less completion. Used by widgets via `tinker.ask()`.
    pub async fn complete(&self, system: &str, prompt: &str) -> Result<String> {
        self.one_shot(system, prompt, 16_000, false).await
    }

    /// `complete`, with `on_text` called with each piece of the answer as it is written.
    pub async fn complete_streaming(
        &self,
        system: &str,
        prompt: &str,
        on_text: &mut (dyn FnMut(&str) + Send),
    ) -> Result<String> {
        let messages = [Message {
            role: Role::User,
            content: vec![Block::Text {
                text: prompt.to_string(),
            }],
        }];
        self.answer_with(system, &messages, 16_000, false, &mut |e| {
            if let StreamEvent::Text(t) = e {
                on_text(t)
            }
        })
        .await
    }

    /// Short one-shot answer with thinking off (or as low as the model allows).
    pub async fn quick(&self, system: &str, prompt: &str) -> Result<String> {
        self.one_shot(system, prompt, 2_048, true).await
    }

    /// Tool-less answer to a conversation of text turns (user first, ending
    /// with the user's). Used by File > Ask a question.
    pub async fn converse(&self, system: &str, turns: &[(Role, String)]) -> Result<String> {
        let messages: Vec<Message> = turns
            .iter()
            .map(|(role, text)| Message {
                role: *role,
                content: vec![Block::Text { text: text.clone() }],
            })
            .collect();
        self.answer(system, &messages, 16_000, false).await
    }

    async fn one_shot(
        &self,
        system: &str,
        prompt: &str,
        max_tokens: u32,
        quick: bool,
    ) -> Result<String> {
        let messages = [Message {
            role: Role::User,
            content: vec![Block::Text {
                text: prompt.to_string(),
            }],
        }];
        self.answer(system, &messages, max_tokens, quick).await
    }

    async fn answer(
        &self,
        system: &str,
        messages: &[Message],
        max_tokens: u32,
        quick: bool,
    ) -> Result<String> {
        self.answer_with(system, messages, max_tokens, quick, &mut |_| {})
            .await
    }

    async fn answer_with(
        &self,
        system: &str,
        messages: &[Message],
        max_tokens: u32,
        quick: bool,
        on: &mut OnEvent<'_>,
    ) -> Result<String> {
        let req = Request {
            system,
            messages,
            tools: &[],
            max_tokens,
            quick,
        };
        let resp = self.stream(&req, on).await?;
        if let StopReason::Refusal(why) = resp.stop {
            return Err(anyhow!("The model declined: {why}"));
        }
        Ok(Message {
            role: Role::Assistant,
            content: resp.content,
        }
        .text())
    }
}

/// A server's metered model login refused a call for want of credit; the text is the server's.
#[derive(Debug)]
pub struct OutOfCredit(pub String);

impl std::fmt::Display for OutOfCredit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for OutOfCredit {}

/// Turn a non-2xx HTTP response into a readable error.
async fn check(resp: reqwest::Response) -> Result<reqwest::Response> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    let body = resp.text().await.unwrap_or_default();
    Err(refusal(status.as_u16(), &body))
}

/// The error for an answer of `status` with this body.
fn refusal(status: u16, body: &str) -> anyhow::Error {
    let v = serde_json::from_str::<Value>(body).ok();
    let msg = v
        .as_ref()
        .and_then(|v| {
            v["error"]["message"]
                .as_str()
                .or_else(|| v["error"].as_str())
                .or_else(|| v["message"].as_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| body.chars().take(500).collect());
    if status == 402 && v.is_some_and(|v| v["error"]["type"] == "insufficient_credit") {
        return OutOfCredit(msg).into();
    }
    if let Some(friendly) = at_capacity(status, &msg) {
        return anyhow!(friendly);
    }
    anyhow!("{status} {msg}")
}

/// What to tell the user when the provider refuses a request because it is full
/// (`429 ... [ttft_admission_refused] the cell is at capacity; retry shortly (after 7 s)`).
/// An overloaded provider (503, or Anthropic's 529) says nothing of how long to wait.
fn at_capacity(status: u16, msg: &str) -> Option<String> {
    if status == 503 || status == 529 {
        return Some(
            "The model is very busy right now and couldn't take your request. Please try again in a few seconds."
                .to_string(),
        );
    }
    if status != 429 || !(msg.contains("ttft_admission_refused") || msg.contains("at capacity")) {
        return None;
    }
    let digits: String = msg
        .rsplit("after ")
        .next()?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let wait = match digits.parse::<u64>() {
        Ok(1) => "about a second".to_string(),
        Ok(secs) => format!("about {secs} seconds"),
        Err(_) => "a few seconds".to_string(),
    };
    Some(format!(
        "The model is very busy right now and couldn't take your request. Please try again in {wait}."
    ))
}

fn parse_tool_input(raw: &str) -> Value {
    if raw.trim().is_empty() {
        return Value::Object(Default::default());
    }
    match serde_json::from_str::<Value>(raw) {
        Ok(v @ Value::Object(_)) => v,
        _ => serde_json::json!({ INVALID_JSON_KEY: raw.chars().take(200).collect::<String>() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openai_usage_splits_cached_tokens() {
        let chat = json!({"prompt_tokens": 1000, "completion_tokens": 50,
            "prompt_tokens_details": {"cached_tokens": 600}});
        assert_eq!(
            Usage::from_openai(&chat),
            Usage {
                input: 400,
                output: 50,
                cache_read: 600,
                cache_write: 0
            }
        );
        let openrouter = json!({"prompt_tokens": 1000, "completion_tokens": 50,
            "prompt_tokens_details": {"cached_tokens": 600, "cache_write_tokens": 300}});
        assert_eq!(
            Usage::from_openai(&openrouter),
            Usage {
                input: 100,
                output: 50,
                cache_read: 600,
                cache_write: 300
            }
        );
        let responses = json!({"input_tokens": 10, "output_tokens": 5});
        assert_eq!(Usage::from_openai(&responses).output, 5);
        assert_eq!(Usage::from_openai(&Value::Null), Usage::default());
    }

    #[test]
    fn running_out_of_credit_reads_as_the_server_said_it() {
        let body = json!({"type": "error", "error": {
            "type": "insufficient_credit", "message": "You are out of credit." }})
        .to_string();
        let e = refusal(402, &body);
        assert_eq!(e.to_string(), "You are out of credit.");
        assert!(e.downcast_ref::<OutOfCredit>().is_some());

        // A provider's own billing error is still an error, with its status.
        let e = refusal(
            402,
            r#"{"error": {"type": "billing", "message": "pay up"}}"#,
        );
        assert_eq!(e.to_string(), "402 pay up");
        assert!(e.downcast_ref::<OutOfCredit>().is_none());
    }

    #[test]
    fn a_full_provider_gets_a_friendly_message() {
        let refused = "Upstream request failed: [ttft_admission_refused] the cell is at capacity; retry shortly (after 7 s)";
        assert_eq!(
            at_capacity(429, refused).unwrap(),
            "The model is very busy right now and couldn't take your request. Please try again in about 7 seconds."
        );
        assert!(at_capacity(429, "the cell is at capacity")
            .unwrap()
            .ends_with("in a few seconds."));
        assert_eq!(at_capacity(429, "Too many requests"), None);
        assert_eq!(at_capacity(500, refused), None);
        let overloaded = "The backend is temporarily overloaded. Please retry.";
        for status in [503, 529] {
            assert!(at_capacity(status, overloaded)
                .unwrap()
                .ends_with("in a few seconds."));
        }
    }
}
