//! The prompt test (Model > Test… on the desktop, `/prompt-test` on iOS and
//! Android; administrators): one request under a system prompt sent whole
//! (the manual mode) and composed by the prompt clarifier (the automatic mode).
//! Each app builds its two prompts as a first request would (nothing on screen)
//! and fills in a [`Side`]; [`call`] makes the one model call each side gets,
//! and [`report`] is the page that compares them (shown on the stage like the
//! `/stats` report: not an app, never saved).

use crate::llm::{Block, Client, Message, Request, Role, StreamEvent, ToolSpec};
use crate::openui::RENDER_OPENUI;
use crate::tools::RENDER_UI;
use serde::Serialize;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// How long the prompt clarifier may take, as for a request.
pub const WAIT: Duration = Duration::from_millis(1200);

/// One side of the comparison.
#[derive(Serialize, Default)]
pub struct Side {
    pub name: &'static str,
    /// The prompt it got, or what it was composed from.
    pub prompt: String,
    pub system: String,
    pub tools: Vec<String>,
    /// The tools' definitions as the model gets them (description and schema).
    pub tools_chars: usize,
    /// The marked parts it kept and left out.
    pub sections: Vec<String>,
    pub left_out: Vec<String>,
    /// The prompt clarifier's decisions for the automatic side (`compose`).
    pub decisions: Value,
    /// Building the prompt, the prompt clarifier's queries included.
    pub prompt_ms: f64,
    pub first_text_ms: Option<f64>,
    pub model_ms: f64,
    pub total_ms: f64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub stop: String,
    pub error: Option<String>,
    pub text: String,
    pub app_title: String,
    /// The app the model showed, as a page that stands on its own.
    pub app_page: Option<String>,
    /// Its HTML or openui-lang program.
    pub app_source: Option<String>,
    pub openui: bool,
    /// Other tools it called: only one model call is made, so they are not run.
    pub calls: Vec<String>,
}

impl Side {
    pub fn new(auto: bool) -> Self {
        Self {
            name: if auto { "Automatic" } else { "Manual" },
            ..Default::default()
        }
    }

    /// The tools it offers, `render_ui` first, and the size of their definitions.
    pub fn set_tools(&mut self, specs: &mut [ToolSpec]) {
        specs.sort_by_key(|s| s.name != RENDER_UI);
        self.tools = specs.iter().map(|s| s.name.to_string()).collect();
        self.tools_chars = specs
            .iter()
            .map(|s| s.description.chars().count() + s.schema.to_string().chars().count())
            .sum();
    }
}

pub fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// One model call with the side's prompt and tools; the app is the
/// `render_ui` or `render_openui` call in its answer, made into a page that
/// stands on its own with `standalone` (each app has its own runtime).
pub async fn call(
    client: &Client,
    system: &str,
    specs: &[ToolSpec],
    text: &str,
    out: &mut Side,
    standalone: &(dyn Fn(&str) -> String + Sync),
) {
    let messages = [Message {
        role: Role::User,
        content: vec![Block::Text {
            text: text.to_string(),
        }],
    }];
    let req = Request {
        system,
        messages: &messages,
        tools: specs,
        max_tokens: crate::agent::MAX_TOKENS,
        quick: false,
    };
    let start = Instant::now();
    let mut first_text = None;
    let outcome = client
        .stream(&req, &mut |ev| {
            if matches!(ev, StreamEvent::Text(t) if !t.is_empty()) {
                first_text.get_or_insert(start.elapsed());
            }
        })
        .await;
    out.model_ms = ms(start.elapsed());
    out.first_text_ms = first_text.map(ms);
    let resp = match outcome {
        Err(e) => {
            out.error = Some(format!("{e:#}"));
            return;
        }
        Ok(r) => r,
    };
    out.input_tokens = resp.usage.input;
    out.output_tokens = resp.usage.output;
    out.cache_read_tokens = resp.usage.cache_read;
    out.stop = format!("{:?}", resp.stop);
    let msg = Message {
        role: Role::Assistant,
        content: resp.content,
    };
    out.text = msg.text();
    for (_, name, input) in msg.tool_uses() {
        let title = input["title"].as_str().unwrap_or_default().to_string();
        let page = match name.as_str() {
            RENDER_UI => input["html"]
                .as_str()
                .map(|h| (h.to_string(), h.to_string(), false)),
            RENDER_OPENUI => input["code"]
                .as_str()
                .map(|c| (c.to_string(), crate::openui::wrap(&title, c), true)),
            _ => None,
        };
        match page {
            Some((source, html, openui)) => {
                out.app_title = title;
                out.app_page = Some(standalone(&html));
                out.app_source = Some(source);
                out.openui = openui;
            }
            None => {
                let args = input.to_string();
                let args: String = args.chars().take(200).collect();
                out.calls.push(format!("{name} {args}"));
            }
        }
    }
}

/// What the test compared.
pub struct Report<'a> {
    pub request: &'a str,
    /// The system prompt's name.
    pub prompt: &'a str,
    pub client: &'a Client,
    /// The prompt clarifier's model, when there is one.
    pub clarifier: Option<&'a str>,
    pub parallel: bool,
}

/// The report page and a one-line summary.
pub fn report(r: &Report, manual: Side, auto: Side) -> (String, String) {
    let summary = format!(
        "Manual: {} characters, {} tools, {:.1} s. Automatic: {} characters, {} tools, {:.1} s.",
        manual.system.chars().count(),
        manual.tools.len(),
        manual.total_ms / 1000.0,
        auto.system.chars().count(),
        auto.tools.len(),
        auto.total_ms / 1000.0,
    );
    let data = json!({
        "request": r.request,
        "prompt": r.prompt,
        "model": format!("{}:{}", r.client.provider.key(), r.client.model),
        "clarifier": r.clarifier,
        "parallel": r.parallel,
        "sides": [manual, auto],
    });
    let data = data.to_string().replace("</", "<\\/");
    (
        include_str!("prompt_test.html").replace("/*DATA*/null", &data),
        summary,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_carries_both_sides_and_cannot_close_its_script() {
        let client = Client {
            http: reqwest::Client::new(),
            provider: crate::provider::ProviderId::Anthropic,
            base_url: String::new(),
            api_key: None,
            model: "m".into(),
            effort: String::new(),
            session: None,
            context_window: 0,
        };
        let mut manual = Side::new(false);
        manual.system = "abc".into();
        manual.text = "</script><b>".into();
        let auto = Side::new(true);
        let (html, summary) = report(
            &Report {
                request: "a timer",
                prompt: "Compact",
                client: &client,
                clarifier: None,
                parallel: true,
            },
            manual,
            auto,
        );
        assert!(summary.starts_with("Manual: 3 characters"));
        assert!(html.contains("\"Automatic\""));
        assert!(!html.contains("</script><b>"));
        assert!(!html.contains("/*DATA*/null"));
    }
}
