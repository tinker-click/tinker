//! Sending a prompt to a model and timing the stream.

use crate::prompts::Prompt;
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tinker_core::llm::{Block, Client, Message, Request, Role, StopReason, StreamEvent};
use tinker_core::tools::{RENDER_OPENUI, RENDER_UI};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelSpec {
    pub provider: String,
    pub model: String,
    /// The login it was reached through in the terminal UI, so two logins to
    /// the same provider stay apart.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub login: String,
}

/// A system prompt to run every prompt under.
#[derive(Clone, Debug)]
pub struct System {
    pub name: String,
    pub text: String,
}

pub struct Config {
    /// Every prompt runs under each of these in turn.
    pub systems: Vec<System>,
    pub effort: String,
    pub max_tokens: u32,
    pub runs: usize,
    pub timeout: Duration,
    pub keep_text: bool,
    /// Offer `render_ui` (and `render_openui` with the OpenUI prompt), so
    /// interfaces arrive as tool calls the way the app gets them.
    pub render_tools: bool,
    /// Set to stop before the next call; what ran so far is still returned.
    pub cancel: Arc<AtomicBool>,
}

/// A call about to start (`sample` is `None`) or just finished.
pub struct Progress {
    pub n: usize,
    pub total: usize,
    pub prompt: String,
    pub system: String,
    pub model: String,
    pub sample: Option<Sample>,
}

/// One call to one model.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Sample {
    pub prompt: usize,
    pub model: usize,
    /// Index into `Results::systems`.
    #[serde(default)]
    pub system: usize,
    pub run: usize,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Request sent until the first streamed event of any kind.
    pub first_event_ms: Option<f64>,
    /// Request sent until the first visible text (after any thinking).
    pub first_text_ms: Option<f64>,
    pub total_ms: f64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    /// Output tokens per second between the first text and the end.
    pub tokens_per_sec: Option<f64>,
    pub thinking: bool,
    pub chars: usize,
    pub stop: String,
    #[serde(default)]
    pub text: String,
    /// For an OpenUI app: what the app would report about its program
    /// (empty: it renders). Missing when it was not checked (see `openui_check`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub openui_errors: Option<Vec<String>>,
    /// The OpenUI program, kept for the check even when the text is not.
    #[serde(skip)]
    pub openui_code: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Results {
    /// UTC, `YYYY-MM-DDTHH:MM:SSZ`.
    pub created: String,
    /// The system prompts' names joined, or the one name.
    pub system: String,
    /// Each system prompt the prompts ran under (empty in results written
    /// before there could be several: then `system` is the one).
    #[serde(default)]
    pub systems: Vec<String>,
    pub effort: String,
    pub max_tokens: u32,
    pub runs: usize,
    pub models: Vec<ModelSpec>,
    pub prompts: Vec<Prompt>,
    pub samples: Vec<Sample>,
}

pub async fn run(
    specs: &[ModelSpec],
    clients: &[Client],
    prompts: &[Prompt],
    cfg: &Config,
    on: &mut (dyn FnMut(Progress) + Send),
) -> Results {
    let mut samples = Vec::new();
    let total = prompts.len() * cfg.systems.len() * specs.len() * cfg.runs;
    // Prompt by prompt, run by run, every system prompt and model in turn, so
    // a slow patch on the network hits them all alike.
    'all: for (pi, p) in prompts.iter().enumerate() {
        for run in 0..cfg.runs {
            for (si, system) in cfg.systems.iter().enumerate() {
                for (mi, client) in clients.iter().enumerate() {
                    if cfg.cancel.load(Ordering::Relaxed) {
                        break 'all;
                    }
                    let progress = |sample| Progress {
                        n: samples.len() + 1,
                        total,
                        prompt: p.id.clone(),
                        system: system.name.clone(),
                        model: format!("{}:{}", specs[mi].provider, specs[mi].model),
                        sample,
                    };
                    on(progress(None));
                    let mut s = one(client, &p.prompt, system, cfg).await;
                    s.prompt = pi;
                    s.model = mi;
                    s.system = si;
                    s.run = run;
                    on(progress(Some(s.clone())));
                    samples.push(s);
                }
            }
        }
    }
    let systems: Vec<String> = cfg.systems.iter().map(|s| s.name.clone()).collect();
    Results {
        created: now_utc(),
        system: systems.join(", "),
        systems,
        effort: cfg.effort.clone(),
        max_tokens: cfg.max_tokens,
        runs: cfg.runs,
        models: specs.to_vec(),
        prompts: prompts.to_vec(),
        samples,
    }
}

async fn one(client: &Client, prompt: &str, system: &System, cfg: &Config) -> Sample {
    let messages = [Message {
        role: Role::User,
        content: vec![Block::Text {
            text: prompt.to_string(),
        }],
    }];
    // The OpenUI prompt always gets its tools: it is written for them.
    let openui = system.name == tinker_core::prompts::OPENUI_ID;
    let mut tools = Vec::new();
    if cfg.render_tools || openui {
        let specs = tinker_core::tools::specs().into_iter();
        tools.extend(specs.filter(|s| s.name == RENDER_UI));
        if openui {
            tools.push(tinker_core::tools::openui_spec());
        }
    }
    let req = Request {
        system: &system.text,
        messages: &messages,
        tools: &tools,
        max_tokens: cfg.max_tokens,
        quick: false,
    };

    let start = Instant::now();
    let mut first_event: Option<Duration> = None;
    let mut first_text: Option<Duration> = None;
    let mut thinking = false;
    let outcome = tokio::time::timeout(
        cfg.timeout,
        client.stream(&req, &mut |ev| {
            let at = start.elapsed();
            first_event.get_or_insert(at);
            match ev {
                StreamEvent::Text(t) if !t.is_empty() => {
                    first_text.get_or_insert(at);
                }
                StreamEvent::Thinking => thinking = true,
                _ => {}
            }
        }),
    )
    .await;
    let total = start.elapsed();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;

    let mut s = Sample {
        total_ms: ms(total),
        first_event_ms: first_event.map(ms),
        first_text_ms: first_text.map(ms),
        thinking,
        ..Default::default()
    };
    match outcome {
        Err(_) => s.error = Some(format!("timed out after {}s", cfg.timeout.as_secs())),
        Ok(Err(e)) => s.error = Some(format!("{e:#}")),
        Ok(Ok(resp)) => {
            let msg = Message {
                role: Role::Assistant,
                content: resp.content,
            };
            // An interface sent as a tool call counts as the response: its
            // HTML or openui-lang, headed by the tool's name.
            let mut text = msg.text();
            for (_, name, input) in msg.tool_uses() {
                let body = match name.as_str() {
                    RENDER_UI => input["html"].as_str(),
                    RENDER_OPENUI => input["code"].as_str(),
                    _ => None,
                };
                if let Some(body) = body {
                    text.push_str(&format!("\n[{name}]\n{body}"));
                    if name == RENDER_OPENUI {
                        s.openui_code = Some(body.to_string());
                    }
                }
            }
            s.ok = true;
            s.input_tokens = resp.usage.input;
            s.output_tokens = resp.usage.output;
            s.cache_read_tokens = resp.usage.cache_read;
            s.cache_write_tokens = resp.usage.cache_write;
            s.chars = text.chars().count();
            s.stop = match resp.stop {
                StopReason::EndTurn => "end_turn".into(),
                StopReason::ToolUse => "tool_use".into(),
                StopReason::MaxTokens => "max_tokens".into(),
                StopReason::Refusal(w) => format!("refusal: {w}"),
                StopReason::Other(o) => o,
            };
            // Tokens streamed after the first one, over the time they took;
            // a one-token answer has no rate.
            if let Some(ft) = first_text {
                let gen = (total - ft).as_secs_f64();
                if gen > 0.05 && s.output_tokens > 1 {
                    s.tokens_per_sec = Some((s.output_tokens - 1) as f64 / gen);
                }
            }
            if cfg.keep_text {
                s.text = text;
            }
        }
    }
    s
}

/// ISO-8601 UTC from the system clock, without a date crate.
pub(crate) fn now_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamp_shape() {
        let t = now_utc();
        assert_eq!(t.len(), 20);
        assert!(t.starts_with("20") && t.ends_with('Z'));
    }
}
