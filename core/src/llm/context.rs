//! Keeping a request inside the model's context window.
//!
//! The host keeps the whole conversation; what is sent is a copy cut to fit:
//! first the bulk of older steps (tool results, superseded tool inputs,
//! pictures, long pasted text, replayed thinking) is replaced by short notes,
//! then, if that is not enough, the oldest whole exchanges are dropped.
//! Sizes are estimated (about three bytes a token, which errs on the large
//! side), so no tokenizer is needed.

use super::{Block, Message, Role, ToolSpec};
use crate::provider::ProviderId;
use serde_json::json;
use std::borrow::Cow;
use std::collections::HashMap;

/// What a picture is counted as, whatever its size.
const IMAGE_TOKENS: usize = 1_600;
/// Older tool results longer than this are replaced by a note.
const RESULT_KEEP: usize = 600;
/// Older tool inputs longer than this are replaced, unless they are the latest of their tool.
const INPUT_KEEP: usize = 2_000;
/// Older text longer than this is cut to its start.
const TEXT_KEEP: usize = 4_000;
/// The last messages, which are never shortened (the step the model is on).
const PROTECTED: usize = 2;
/// The smallest output allowance a request is sent with.
const MIN_OUTPUT: u32 = 4_096;

/// The smallest context window that can be set.
pub const MIN_WINDOW: usize = 8_192;

pub const TOO_LONG: &str = "This conversation is too long for the model to read at once. \
Start a new conversation, or remove large attachments or documents, and try again.";

const RESULT_NOTE: &str = "[Older result removed to fit the model's context.]";
const TEXT_NOTE: &str = "\n\n[…the rest was removed to fit the model's context.]";
const DROPPED_NOTE: &str =
    "[Earlier parts of this conversation were removed to fit the model's context.]";

/// The context window of `model`, in tokens. Conservative where unsure.
pub fn window(provider: ProviderId, model: &str) -> usize {
    let m = model.to_ascii_lowercase();
    let m = m.trim_start_matches('~');
    let has = |s: &str| m.contains(s);
    if has("gemini") || has("gpt-4.1") {
        1_000_000
    } else if has("gpt-5") {
        272_000
    } else if has("claude") || has("glm-4.6") || has("glm-4.7") || has("glm-5") {
        200_000
    } else if has("minimax") {
        196_000
    } else if has("kimi") || has("qwen3") || has("grok-4") || has("grok-code") {
        256_000
    } else if provider == ProviderId::Local {
        // Local servers often run with a small window and cut silently.
        32_768
    } else {
        128_000
    }
}

/// The largest context window that can be set.
pub const MAX_WINDOW: usize = 10_000_000;

/// A context window as typed: tokens (`200000`, `200k`, `1.5m`, `128,000`);
/// empty, `0` or `auto` is `Some(0)`, the usual one for the model. `None`
/// when it is not one, or out of range.
pub fn parse_tokens(typed: &str) -> Option<usize> {
    let v: String = typed
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| !matches!(c, ' ' | ',' | '_'))
        .collect();
    if v.is_empty() || v == "auto" || v == "0" {
        return Some(0);
    }
    let (digits, times) = match (v.strip_suffix('k'), v.strip_suffix('m')) {
        (Some(d), _) => (d, 1e3),
        (_, Some(d)) => (d, 1e6),
        _ => (v.as_str(), 1.0),
    };
    let n = digits.parse::<f64>().ok()? * times;
    (n >= MIN_WINDOW as f64 && n <= MAX_WINDOW as f64).then(|| n.round() as usize)
}

fn block_tokens(b: &Block) -> usize {
    match b {
        Block::Text { text } => text.len() / 3 + 4,
        Block::Image { .. } => IMAGE_TOKENS,
        Block::ToolUse { name, input, .. } => (name.len() + input.to_string().len()) / 3 + 12,
        Block::ToolResult { content, .. } => content.len() / 3 + 12,
        Block::Opaque { value, .. } => value.to_string().len() / 3,
    }
}

fn message_tokens(m: &Message) -> usize {
    4 + m.content.iter().map(block_tokens).sum::<usize>()
}

/// Estimated tokens of the system prompt and the tool definitions.
pub fn fixed_tokens(system: &str, tools: &[ToolSpec]) -> usize {
    system.len() / 3
        + tools
            .iter()
            .map(|t| (t.name.len() + t.description.len() + t.schema.to_string().len()) / 3 + 10)
            .sum::<usize>()
}

/// Estimated tokens of the conversation.
pub fn messages_tokens(messages: &[Message]) -> usize {
    messages.iter().map(message_tokens).sum()
}

/// A request's messages and output allowance, cut to fit.
pub struct Fit<'a> {
    pub messages: Cow<'a, [Message]>,
    pub max_tokens: u32,
    /// Estimated tokens of the whole request as sent (system, tools, messages).
    pub tokens: usize,
}

/// Fit `messages` (with the system prompt and tools taking `fixed` tokens)
/// into `window`, leaving room for up to `max_tokens` of output. `squeeze`
/// aims for half the usual room, for a retry after the model refused.
pub fn fit<'a>(
    window: usize,
    fixed: usize,
    messages: &'a [Message],
    max_tokens: u32,
    squeeze: bool,
) -> Fit<'a> {
    let usable = window - window / 20;
    let reserve = (max_tokens as usize).min(window / 3);
    let mut budget = usable.saturating_sub(reserve).saturating_sub(fixed);
    if squeeze {
        budget /= 2;
    }
    let messages = trim(messages, budget);
    let tokens = fixed + messages_tokens(&messages);
    let room = usable.saturating_sub(tokens).min(u32::MAX as usize) as u32;
    Fit {
        messages,
        max_tokens: max_tokens.min(room).max(MIN_OUTPUT),
        tokens,
    }
}

/// `messages` cut to about `budget` tokens; the same slice when it already fits.
pub fn trim(messages: &[Message], budget: usize) -> Cow<'_, [Message]> {
    let mut total = messages_tokens(messages);
    if total <= budget {
        return Cow::Borrowed(messages);
    }
    let before = total;
    let mut out = messages.to_vec();

    // The latest call of each tool keeps its input: it is what is on screen.
    let mut latest: HashMap<&str, (usize, usize)> = HashMap::new();
    for (i, m) in messages.iter().enumerate() {
        for (j, b) in m.content.iter().enumerate() {
            if let Block::ToolUse { name, .. } = b {
                latest.insert(name.as_str(), (i, j));
            }
        }
    }
    let keep: Vec<(usize, usize)> = latest.into_values().collect();

    // 1. Shorten older messages, oldest first, until it fits.
    let shortenable = out.len().saturating_sub(PROTECTED);
    for (i, m) in out.iter_mut().enumerate().take(shortenable) {
        if total <= budget {
            break;
        }
        let was = message_tokens(m);
        let content = std::mem::take(&mut m.content);
        m.content = content
            .into_iter()
            .enumerate()
            .filter_map(|(j, b)| shorten(b, keep.contains(&(i, j))))
            .collect();
        if m.content.is_empty() {
            m.content.push(Block::Text {
                text: RESULT_NOTE.into(),
            });
        }
        total = total - was + message_tokens(m);
    }

    // 2. Drop the oldest exchanges, each up to the next request the person
    // typed, never past the latest one.
    let mut dropped = false;
    while total > budget {
        let last = out.iter().rposition(is_request).unwrap_or(0);
        if last == 0 {
            break;
        }
        let next = (1..=last).find(|&k| is_request(&out[k])).unwrap_or(last);
        total -= out[..next].iter().map(message_tokens).sum::<usize>();
        out.drain(..next);
        dropped = true;
    }
    if dropped {
        let note = Block::Text {
            text: DROPPED_NOTE.into(),
        };
        total += block_tokens(&note);
        out[0].content.insert(0, note);
    }

    crate::trace::log(
        "context",
        json!({ "budget": budget, "before": before, "after": total, "messages": [messages.len(), out.len()] }),
    );
    Cow::Owned(out)
}

/// A message the person sent (not tool results).
fn is_request(m: &Message) -> bool {
    m.role == Role::User
        && !m
            .content
            .iter()
            .any(|b| matches!(b, Block::ToolResult { .. }))
}

/// `b` with its bulk replaced by a note; `None` to drop it.
fn shorten(b: Block, latest: bool) -> Option<Block> {
    Some(match b {
        Block::ToolResult {
            tool_use_id,
            content,
            is_error,
        } if content.len() > RESULT_KEEP => Block::ToolResult {
            tool_use_id,
            content: RESULT_NOTE.into(),
            is_error,
        },
        Block::ToolUse { id, name, input } if !latest && input.to_string().len() > INPUT_KEEP => {
            Block::ToolUse {
                id,
                name,
                input: json!({ "omitted": "Older input removed to fit the model's context." }),
            }
        }
        Block::Text { text } if text.len() > TEXT_KEEP => {
            let mut cut = TEXT_KEEP / 2;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            Block::Text {
                text: format!("{}{TEXT_NOTE}", &text[..cut]),
            }
        }
        Block::Image { .. } => Block::Text {
            text: "[A picture was removed to fit the model's context.]".into(),
        },
        // Replayed thinking is only needed for the latest step.
        Block::Opaque { .. } => return None,
        b => b,
    })
}

/// Whether `err`, from a request of about `tokens` in a window of `window`,
/// is most likely the request being too long. Some gateways say so; others
/// drop the connection or answer with a body that cannot be read.
pub fn overflowed(err: &str, tokens: usize, window: usize) -> bool {
    let e = err.to_ascii_lowercase();
    let says = [
        "context length",
        "context_length",
        "context window",
        "maximum context",
        "prompt is too long",
        "input is too long",
        "too many tokens",
        "too many input tokens",
        "exceeds the context",
        "request too large",
        "413 ",
    ]
    .iter()
    .any(|s| e.contains(s));
    let transport = [
        "error sending request",
        "error decoding response body",
        "body error",
    ]
    .iter()
    .any(|s| e.contains(s));
    says || (transport && tokens > window / 2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn user(text: &str) -> Message {
        Message {
            role: Role::User,
            content: vec![Block::Text { text: text.into() }],
        }
    }

    fn step(id: &str, html: &str, result: &str) -> [Message; 2] {
        [
            Message {
                role: Role::Assistant,
                content: vec![Block::ToolUse {
                    id: id.into(),
                    name: "render_ui".into(),
                    input: json!({ "html": html }),
                }],
            },
            Message {
                role: Role::User,
                content: vec![Block::ToolResult {
                    tool_use_id: id.into(),
                    content: result.into(),
                    is_error: false,
                }],
            },
        ]
    }

    fn conversation(turns: usize) -> Vec<Message> {
        let big = "x".repeat(30_000);
        let mut m = Vec::new();
        for t in 0..turns {
            m.push(user(&format!("request {t}")));
            m.extend(step(&format!("c{t}"), &big, &big));
            m.push(Message {
                role: Role::Assistant,
                content: vec![Block::Text {
                    text: "done".into(),
                }],
            });
        }
        m
    }

    #[test]
    fn leaves_a_small_conversation_alone() {
        let m = conversation(1);
        assert!(matches!(trim(&m, 1_000_000), Cow::Borrowed(_)));
    }

    #[test]
    fn shortens_old_steps_first_and_keeps_the_latest_screen() {
        let m = conversation(4);
        let budget = messages_tokens(&m) / 2;
        let out = trim(&m, budget);
        assert!(messages_tokens(&out) <= budget);
        assert_eq!(
            out.len(),
            m.len(),
            "nothing dropped while shortening was enough"
        );
        let Block::ToolUse { input, .. } = &out[1].content[0] else {
            panic!()
        };
        assert!(input.get("omitted").is_some());
        // The last render_ui call keeps its html.
        let last = out.iter().rev().find_map(|m| match &m.content[0] {
            Block::ToolUse { input, .. } => Some(input.clone()),
            _ => None,
        });
        assert!(last.unwrap()["html"].as_str().unwrap().len() == 30_000);
    }

    #[test]
    fn drops_whole_exchanges_when_shortening_is_not_enough() {
        let mut m = conversation(3);
        m.push(user(&"y".repeat(9_000)));
        let out = trim(&m, 4_000);
        assert!(
            is_request(&out[0]),
            "starts with a request, not orphaned results"
        );
        assert!(out[0].text().contains("Earlier parts"));
        assert!(
            out.last().unwrap().text().contains(&"y".repeat(9_000)),
            "the new request is intact"
        );
        // No tool result without its call.
        let calls: Vec<String> = out
            .iter()
            .flat_map(|m| m.tool_uses())
            .map(|(id, ..)| id)
            .collect();
        for b in out.iter().flat_map(|m| &m.content) {
            if let Block::ToolResult { tool_use_id, .. } = b {
                assert!(calls.contains(tool_use_id));
            }
        }
    }

    #[test]
    fn output_room_shrinks_with_the_input() {
        let m = conversation(1);
        let f = fit(128_000, 1_000, &m, 64_000, false);
        assert!(f.tokens + f.max_tokens as usize <= 128_000);
        assert!(f.max_tokens >= MIN_OUTPUT);
    }

    #[test]
    fn recognises_overflow() {
        assert!(overflowed(
            "400 This model's maximum context length is 128000 tokens",
            10,
            128_000
        ));
        assert!(overflowed(
            "error sending request for url (https://x/responses)",
            100_000,
            128_000
        ));
        assert!(!overflowed(
            "error sending request for url (https://x/responses)",
            1_000,
            128_000
        ));
        assert!(!overflowed("401 invalid api key", 100_000, 128_000));
    }

    #[test]
    fn parses_typed_windows() {
        assert_eq!(parse_tokens(""), Some(0));
        assert_eq!(parse_tokens(" Auto "), Some(0));
        assert_eq!(parse_tokens("200k"), Some(200_000));
        assert_eq!(parse_tokens("1.5M"), Some(1_500_000));
        assert_eq!(parse_tokens("128,000"), Some(128_000));
        assert_eq!(parse_tokens("12"), None);
        assert_eq!(parse_tokens("20m"), None);
        assert_eq!(parse_tokens("lots"), None);
    }

    #[test]
    fn windows() {
        assert_eq!(window(ProviderId::OpenCodeGo, "claude-sonnet-5-5"), 200_000);
        assert_eq!(
            window(ProviderId::OpenRouter, "~anthropic/claude-opus-5-5"),
            200_000
        );
        assert_eq!(window(ProviderId::Local, "llama3"), 32_768);
        assert_eq!(window(ProviderId::OpenCodeGo, "something-new"), 128_000);
    }
}
