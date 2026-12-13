//! Tools the model asks for during a request: the prompt clarifier may leave
//! out a tool the request turns out to need, so the model gets two tools to
//! ask for more (`specs`), offered while some tool was left out:
//!
//! - `request_tools`: by name, when the model knows the tool (from the
//!   prompt, or an earlier turn). A tool left out is added; one turned off in
//!   `/model-tools` or unknown is not.
//! - `find_tools`: by purpose. The prompt clarifier (TypeSafe's Jev) is sent
//!   every request of the conversation so far, the model's purpose and the
//!   tools left out, and asked whether the purpose follows from what the
//!   person asked for (`REASONABLE`) and which tools serve it (`NEEDED`).
//!   Without an answer nothing is added.
//!
//! `run_command` (`PERSON_ONLY`) is never given automatically: `find_tools`
//! never offers it to Jev, and asked for by name it needs the person's yes
//! (the host asks; `person_needed`). A granted tool comes with the sections of
//! the prompt about it that were left out, in the tool's result, so the system
//! prompt (and its cache) stays as it was. The host hands the new tools to the
//! agent loop (`agent::Host::granted_tools`) for its next model call. Every
//! decision goes to the trace (the debug feed's `tool_request` event); the
//! desktop and the mobile apps share it.

use crate::guide::{self, Built};
use crate::llm::{Message, ToolSpec};
use serde_json::{json, Value};

pub const REQUEST_TOOLS: &str = "request_tools";
pub const FIND_TOOLS: &str = "find_tools";
/// The two tools that ask for more.
pub const ASKING: [&str; 2] = [REQUEST_TOOLS, FIND_TOOLS];

/// Never given without the person's yes, and never found by purpose.
pub const PERSON_ONLY: &str = "run_command";

/// From this chance on, Jev's view is that the purpose follows from the requests.
pub const REASONABLE: f64 = 0.5;
/// From this chance on, a tool serves the purpose (as the automatic prompt's cut).
pub const NEEDED: f64 = crate::compose::NEEDED;
/// At most this many tools are added for one purpose.
const MOST: usize = 4;
/// Each request shown to Jev is cut to this many characters, and a tool's description too.
const SAID_CHARS: usize = 300;
/// At most this many of the conversation's requests go to Jev, the latest ones.
const EARLIER: usize = 40;

/// The two tools that ask for more, as offered to the model.
pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: REQUEST_TOOLS,
            description: "Ask for tools you were not given for this request, by their exact names, when you know them and the request needs them. Tools added can be called from your next step; the result also gives their instructions. A tool the user turned off is not given.",
            schema: json!({
                "type": "object",
                "properties": {
                    "names": { "type": "array", "items": { "type": "string" }, "minItems": 1, "description": "The tools' exact names." },
                    "reason": { "type": "string", "description": "In one sentence, what in the request needs them." }
                },
                "required": ["names", "reason"]
            }),
            eager: false,
        },
        ToolSpec {
            name: FIND_TOOLS,
            description: "Ask whether there is a tool for something this request needs that none of your tools does, when you do not know its name. The purpose is checked against what the user asked for and may be refused. Tools found are added and can be called from your next step.",
            schema: json!({
                "type": "object",
                "properties": {
                    "purpose": { "type": "string", "description": "What the tool should do, in one sentence (\"save a text file to the user's computer\")." }
                },
                "required": ["purpose"]
            }),
            eager: false,
        },
    ]
}

/// The tools a request can still be given, and what it was given.
#[derive(Default)]
pub struct Grants {
    /// Left out of this request, and not turned off: what can be added.
    left_out: Vec<ToolSpec>,
    /// Offered from the start (or added since).
    offered: Vec<&'static str>,
    /// Turned off in `/model-tools`.
    off: Vec<String>,
    /// The prompt's parts, to give a granted tool's sections.
    parts: Vec<String>,
    /// The titles of the marked sections the model already has.
    sent: Vec<String>,
    /// Added since the agent loop last took them (`take_added`).
    added: Vec<ToolSpec>,
    /// Every tool added during the request, in order.
    granted: Vec<String>,
    /// Every `request_tools` and `find_tools` call of the request, in order,
    /// as the turn records them (`requests`).
    requests: Vec<Value>,
}

/// What `find_tools` found out, for the host to note.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// The text for the model.
    pub content: String,
    pub is_error: bool,
}

fn cut(text: &str, most: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text,
    }
}

impl Grants {
    /// `available`: every tool the request could have had (after the
    /// `/model-tools` switches); `offered`: those it got; `off`: those turned
    /// off; `parts` and `built`: the prompt's parts and what was sent of them.
    pub fn new(
        available: &[ToolSpec],
        offered: &[ToolSpec],
        off: &[String],
        parts: &[&str],
        built: &Built,
    ) -> Self {
        let offered: Vec<&'static str> = offered.iter().map(|s| s.name).collect();
        let left_out = available
            .iter()
            .filter(|s| !offered.contains(&s.name) && !ASKING.contains(&s.name))
            // Exactly one tool shows the app; the other is never added.
            .filter(|s| !crate::tools::SHOW_APP.contains(&s.name))
            .filter(|s| !off.iter().any(|o| o == s.name))
            .cloned()
            .collect();
        Self {
            left_out,
            offered,
            off: off.to_vec(),
            parts: parts.iter().map(|p| p.to_string()).collect(),
            sent: built.sections.clone(),
            added: Vec::new(),
            granted: Vec::new(),
            requests: Vec::new(),
        }
    }

    /// Every call asking for tools during the request, in order: what it asked
    /// (`tool`: `request_tools` or `find_tools`; `names` and `reason`, or
    /// `purpose`), how it ended (`outcome`: `granted`, `refused`, `none` or
    /// `invalid`) and why, and what was added (`granted`), with each name's
    /// decision or the prompt clarifier's scores. The turn keeps them in the
    /// library (`turns.tool_requests`), and the trace gets each one
    /// (`tool_request`).
    pub fn requests(&self) -> &[Value] {
        &self.requests
    }

    /// Note one call: kept for the turn, and in the trace.
    fn note(&mut self, entry: Value) {
        crate::trace::log("tool_request", entry.clone());
        self.requests.push(entry);
    }

    /// Whether anything can be added: the asking tools are offered only then.
    pub fn any(&self) -> bool {
        !self.left_out.is_empty()
    }

    /// The tools left out that can still be added, by name.
    pub fn left_out(&self) -> Vec<&'static str> {
        self.left_out.iter().map(|s| s.name).collect()
    }

    /// Every tool added during the request.
    pub fn granted(&self) -> &[String] {
        &self.granted
    }

    /// The tools added since the last call, for the agent loop's next model call.
    pub fn take_added(&mut self) -> Vec<ToolSpec> {
        std::mem::take(&mut self.added)
    }

    /// `PERSON_ONLY`, when a `request_tools` call asks for it and it can be
    /// added: the host asks the person before `by_name`.
    pub fn person_needed(&self, input: &Value) -> Option<&'static str> {
        (names(input).iter().any(|n| n == PERSON_ONLY)
            && self.left_out.iter().any(|s| s.name == PERSON_ONLY))
        .then_some(PERSON_ONLY)
    }

    /// Answer a `request_tools` call. `person_allowed`: the person said yes to
    /// `PERSON_ONLY` (`person_needed`).
    pub fn by_name(&mut self, input: &Value, person_allowed: bool) -> (String, bool) {
        let asked = names(input);
        let reason = input["reason"].as_str().unwrap_or_default().trim().to_string();
        if asked.is_empty() {
            self.note(json!({ "tool": REQUEST_TOOLS, "by": "name", "names": [], "reason": reason,
                "outcome": "invalid", "why": "no names given", "decisions": [], "granted": [] }));
            return ("Give the tools' names in `names`.".into(), true);
        }
        let mut lines = Vec::new();
        let mut added = Vec::new();
        let mut decisions = Vec::new();
        for name in &asked {
            let (line, why) = if self.offered.iter().any(|o| o == name) {
                (format!("`{name}` is already offered."), "already offered")
            } else if self.off.iter().any(|o| o == name) {
                (
                    format!("`{name}` is turned off by the user in /model-tools; only they can turn it on there."),
                    "turned off in /model-tools",
                )
            } else if !self.left_out.iter().any(|s| s.name == name) {
                (format!("There is no tool named `{name}` here."), "unknown")
            } else if name == PERSON_ONLY && !person_allowed {
                (
                    format!("The user did not allow `{name}` for this request."),
                    "the user said no",
                )
            } else {
                added.push(name.clone());
                let why = if name == PERSON_ONLY {
                    "the user said yes"
                } else {
                    "left out of this request"
                };
                (format!("Added `{name}`."), why)
            };
            decisions.push(json!({ "name": name, "added": added.contains(name), "why": why }));
            lines.push(line);
        }
        let guide = self.grant(&added);
        let (outcome, why) = if added.is_empty() {
            ("refused", "none of the tools asked for could be added")
        } else {
            ("granted", "left out of this request")
        };
        self.note(json!({ "tool": REQUEST_TOOLS, "by": "name", "names": asked, "reason": reason,
            "outcome": outcome, "why": why, "decisions": decisions, "granted": added }));
        (with_guide(lines, &guide), false)
    }

    /// Answer a `find_tools` call: ask the prompt clarifier, within `wait`,
    /// whether the purpose follows from the conversation's requests (`history`
    /// holds them; `request` is this one as typed) and which tools left out
    /// serve it. Without an answer nothing is added.
    #[cfg(feature = "llm")]
    #[allow(clippy::too_many_arguments)]
    pub async fn by_purpose(
        &mut self,
        clarifier: Option<&crate::clarify::Clarifier>,
        http: &reqwest::Client,
        history: &[Message],
        request: &str,
        lang: &str,
        input: &Value,
        wait: std::time::Duration,
    ) -> Found {
        let purpose = input["purpose"].as_str().unwrap_or_default().trim().to_string();
        let candidates: Vec<(&'static str, &'static str)> = self
            .left_out
            .iter()
            .filter(|s| s.name != PERSON_ONLY)
            .map(|s| (s.name, s.description))
            .collect();
        // One entry for the turn's record (`requests`).
        let entry = |outcome: &str, why: &str, extra: Value| {
            let mut t = json!({ "tool": FIND_TOOLS, "by": "purpose", "purpose": purpose,
                "outcome": outcome, "why": why, "granted": [],
                "candidates": candidates.iter().map(|c| c.0).collect::<Vec<_>>() });
            if let (Some(t), Some(e)) = (t.as_object_mut(), extra.as_object()) {
                t.extend(e.clone());
            }
            t
        };
        let no = |content: &str| Found {
            content: content.into(),
            is_error: false,
        };
        if purpose.is_empty() {
            self.note(entry("invalid", "no purpose given", json!({})));
            return Found {
                content: "Say what the tool should do in `purpose`.".into(),
                is_error: true,
            };
        }
        if candidates.is_empty() {
            self.note(entry("none", "no tool left to add", json!({})));
            return no("There are no other tools for this request.");
        }
        let Some(clarifier) = clarifier else {
            self.note(entry("none", "no prompt clarifier: nothing is added", json!({})));
            return no("Tools cannot be looked up by purpose now. If you know a tool's exact name, ask for it with request_tools.");
        };
        let earlier = earlier_requests(history, request);
        let sent = body(clarifier.model(), request, lang, &earlier, &purpose, &candidates);
        let asked = std::time::Instant::now();
        let answer = clarifier
            .answer(http, request, lang, "grant", sent, wait, |a, _| a.clone())
            .await;
        let ms = asked.elapsed().as_millis() as u64;
        let Some(answer) = answer else {
            self.note(entry(
                "none",
                "the prompt clarifier gave no answer (see its clarifier event): nothing is added",
                json!({ "ms": ms }),
            ));
            return no("Tools cannot be looked up by purpose now. If you know a tool's exact name, ask for it with request_tools.");
        };
        let decided = decide(&answer, &candidates);
        let picked: Vec<String> = decided.granted.iter().map(|s| s.to_string()).collect();
        let scored = json!({ "reasonable": decided.p_reasonable, "scores": decided.scores, "ms": ms });
        if !decided.reasonable {
            self.note(entry(
                "refused",
                "the prompt clarifier: the purpose does not follow from the requests",
                scored,
            ));
            return no("Refused: that purpose does not follow from what the user asked for, so no tool was added. Do what the request asks with the tools you have.");
        }
        if picked.is_empty() {
            self.note(entry("none", "the prompt clarifier: no tool serves the purpose", scored));
            return no("There is no tool for that purpose.");
        }
        let mut done = entry(
            "granted",
            "the prompt clarifier: the purpose follows from the requests",
            scored,
        );
        done["granted"] = json!(picked);
        let guide = self.grant(&picked);
        self.note(done);
        let lines = picked.iter().map(|n| format!("Added `{n}`.")).collect();
        Found {
            content: with_guide(lines, &guide),
            is_error: false,
        }
    }

    /// Add these tools (each left out): note them for the agent loop and
    /// return the sections of the prompt about them the model does not have.
    fn grant(&mut self, names: &[String]) -> Vec<String> {
        let mut guide = Vec::new();
        for name in names {
            let Some(at) = self.left_out.iter().position(|s| s.name == name) else {
                continue;
            };
            let spec = self.left_out.remove(at);
            self.offered.push(spec.name);
            self.granted.push(spec.name.to_string());
            guide.extend(self.sections_for(spec.name));
            self.added.push(spec);
        }
        guide
    }

    /// The marked sections about `tool` the model was not sent, each with the
    /// parts inside it, without their comments; they count as sent from now on.
    fn sections_for(&mut self, tool: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut taking: Option<usize> = None;
        let mut text = String::new();
        for part in &self.parts {
            match guide::head(part) {
                Some(s) => {
                    if let Some(level) = taking {
                        let inside = s.level > level
                            && s.marker.as_ref().map_or(true, |m| m.tools.is_empty() || m.covers(tool));
                        if inside {
                            text.push_str(&guide::without_comments(part));
                            continue;
                        }
                        out.push(std::mem::take(&mut text));
                        taking = None;
                    }
                    let about = s
                        .marker
                        .as_ref()
                        .is_some_and(|m| m.covers(tool) && !m.windows);
                    if about && !self.sent.contains(&s.title) {
                        self.sent.push(s.title.clone());
                        taking = Some(s.level);
                        text.push_str(&guide::without_comments(part));
                    }
                }
                // A part without a heading follows the part before it.
                None if taking.is_some() => text.push_str(&guide::without_comments(part)),
                None => {}
            }
        }
        if taking.is_some() {
            out.push(text);
        }
        out.into_iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect()
    }
}

/// The names a `request_tools` call asks for, each once.
fn names(input: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in input["names"].as_array().into_iter().flatten() {
        if let Some(n) = n.as_str().map(str::trim).filter(|n| !n.is_empty()) {
            if !out.iter().any(|o| o == n) {
                out.push(n.to_string());
            }
        }
    }
    out
}

/// The result's lines, then the instructions for what was added.
fn with_guide(lines: Vec<String>, guide: &[String]) -> String {
    let mut out = lines.join("\n");
    if !guide.is_empty() {
        out.push_str("\n\nInstructions for the tools added, from your guide:\n\n");
        out.push_str(&guide.join("\n\n"));
    }
    out
}

/// The conversation's requests before this one (`request`, the last), the
/// latest `EARLIER`.
#[cfg(feature = "llm")]
fn earlier_requests(history: &[Message], request: &str) -> Vec<String> {
    let mut all = crate::compose::earlier(history);
    // The history ends with this request (with its context after it).
    if all.last().is_some_and(|l| l.trim_start().starts_with(request.trim())) {
        all.pop();
    }
    let start = all.len().saturating_sub(EARLIER);
    all.split_off(start)
}

/// The key of a candidate tool's question.
fn tool_key(i: usize) -> String {
    format!("tool_{i}")
}

const REASONABLE_KEY: &str = "reasonable";

/// The body of the request to `POST /v1/systemone`: the conversation's
/// requests, the model's purpose, and whether it is reasonable and which of
/// the `tools` (name, description) serve it.
pub fn body(
    model: &str,
    request: &str,
    lang: &str,
    earlier: &[String],
    purpose: &str,
    tools: &[(&str, &str)],
) -> Value {
    let mut state = json!({
        "request": request.trim(),
        "language": lang,
        "situation": "A person asked an assistant that builds small apps on screen for something. While answering, the assistant says it needs a tool it was not given, for the purpose below. A tool should be given only for what the person asked for, in this request or the earlier ones, never for something else.",
        "assistant_purpose": cut(purpose, SAID_CHARS),
    });
    let earlier: Vec<String> = earlier
        .iter()
        .map(|m| cut(m, SAID_CHARS))
        .filter(|m| !m.is_empty())
        .collect();
    if !earlier.is_empty() {
        state["earlier_requests"] = earlier.join("\n").into();
    }
    let mut questions = serde_json::Map::new();
    questions.insert(
        REASONABLE_KEY.into(),
        json!({
            "type": "noul",
            "instructions": "Does the assistant's purpose follow from what the person asked for, in this request or the earlier ones?",
        }),
    );
    for (i, (name, about)) in tools.iter().enumerate() {
        questions.insert(
            tool_key(i),
            json!({
                "type": "noul",
                "instructions": format!("Does the tool {name} serve the assistant's purpose? {}", cut(about, SAID_CHARS)),
            }),
        );
    }
    json!({ "model": model, "state": state, "questions": questions })
}

/// What Jev's answer decides.
#[derive(Debug, Clone, PartialEq)]
struct Decided {
    reasonable: bool,
    p_reasonable: Option<f64>,
    /// Each candidate's chance, when Jev gave one.
    scores: Value,
    /// The tools to add, the likeliest first, at most `MOST`.
    granted: Vec<&'static str>,
}

/// Jev's chance for one question, if it answered it.
fn noul(answer: &crate::clarify::Answer, key: &str) -> Option<f64> {
    match answer.answers.get(key) {
        Some(crate::clarify::Typed::Noul { noul }) => Some(*noul),
        _ => None,
    }
}

/// The tools Jev's `answer` gives: none unless it says the purpose is
/// reasonable; those it scores at `NEEDED` or more.
fn decide(answer: &crate::clarify::Answer, tools: &[(&'static str, &'static str)]) -> Decided {
    let p_reasonable = noul(answer, REASONABLE_KEY);
    let reasonable = p_reasonable.is_some_and(|p| p >= REASONABLE);
    let mut scored: Vec<(&'static str, f64)> = Vec::new();
    let mut scores = serde_json::Map::new();
    for (i, (name, _)) in tools.iter().enumerate() {
        let p = noul(answer, &tool_key(i));
        scores.insert(name.to_string(), json!(p));
        if let Some(p) = p.filter(|p| *p >= NEEDED) {
            scored.push((*name, p));
        }
    }
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    let granted = if reasonable {
        scored.into_iter().take(MOST).map(|(n, _)| n).collect()
    } else {
        Vec::new()
    };
    Decided {
        reasonable,
        p_reasonable,
        scores: Value::Object(scores),
        granted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clarify::{Answer, Typed};

    fn spec(name: &'static str) -> ToolSpec {
        ToolSpec {
            name,
            description: "Does a thing.",
            schema: json!({ "type": "object" }),
            eager: false,
        }
    }

    const PARTS: [&str; 5] = [
        "You build apps.\n",
        "# Your tools\n<!-- tools: write_file, run_command -->\nAsk first.\n",
        "## Writing\nWrite carefully.\n",
        "# Themes\n<!-- tools: create_theme -->\nColours.\n",
        "# Games\nLoops.\n",
    ];

    fn grants(offered: &[&'static str], off: &[&str]) -> Grants {
        let all = ["render_ui", "write_file", "run_command", "create_theme"];
        let available: Vec<ToolSpec> = all.iter().map(|n| spec(*n)).collect();
        let offered: Vec<ToolSpec> = offered.iter().map(|n| spec(*n)).collect();
        let off: Vec<String> = off.iter().map(|o| o.to_string()).collect();
        let names: Vec<&str> = offered.iter().map(|s| s.name).collect();
        let built = guide::whole_parts_offered(&PARTS, &names, false);
        Grants::new(&available, &offered, &off, &PARTS, &built)
    }

    #[test]
    fn a_tool_left_out_is_added_by_name_with_its_section() {
        let mut g = grants(&["render_ui"], &[]);
        assert!(g.any());
        let (out, err) = g.by_name(&json!({ "names": ["write_file"], "reason": "save it" }), false);
        assert!(!err);
        assert!(out.contains("Added `write_file`."));
        // The section about it, with the part inside it, without the comment.
        assert!(out.contains("# Your tools\nAsk first."));
        assert!(out.contains("## Writing"));
        assert!(!out.contains("<!--"));
        assert_eq!(g.take_added().iter().map(|s| s.name).collect::<Vec<_>>(), ["write_file"]);
        assert!(g.take_added().is_empty());
        assert_eq!(g.granted(), ["write_file"]);
        // Asked again: already offered, and no section twice.
        let (out, _) = g.by_name(&json!({ "names": ["write_file"] }), false);
        assert_eq!(out, "`write_file` is already offered.");
        // Both calls are kept for the turn's record.
        let r = g.requests();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0]["tool"], REQUEST_TOOLS);
        assert_eq!(r[0]["outcome"], "granted");
        assert_eq!(r[0]["reason"], "save it");
        assert_eq!(r[0]["granted"], json!(["write_file"]));
        assert_eq!(r[1]["outcome"], "refused");
        assert_eq!(r[1]["decisions"][0]["why"], "already offered");
    }

    #[tokio::test]
    async fn find_tools_without_a_clarifier_adds_nothing_and_is_recorded() {
        let mut g = grants(&["render_ui"], &[]);
        let http = reqwest::Client::new();
        let wait = std::time::Duration::from_millis(10);
        let f = g.by_purpose(None, &http, &[], "a notes app", "en", &json!({ "purpose": "save to disk" }), wait).await;
        assert!(!f.is_error && f.content.contains("request_tools"));
        let f = g.by_purpose(None, &http, &[], "a notes app", "en", &json!({}), wait).await;
        assert!(f.is_error);
        assert!(g.take_added().is_empty());
        let r = g.requests();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0]["tool"], FIND_TOOLS);
        assert_eq!(r[0]["purpose"], "save to disk");
        assert_eq!(r[0]["outcome"], "none");
        // run_command is never a candidate.
        assert!(!r[0]["candidates"].as_array().unwrap().iter().any(|c| c == PERSON_ONLY));
        assert_eq!(r[1]["outcome"], "invalid");
    }

    #[test]
    fn a_section_the_model_has_is_not_sent_again() {
        let mut g = grants(&["render_ui", "write_file"], &["run_command"]);
        let (out, _) = g.by_name(&json!({ "names": ["create_theme"] }), false);
        assert!(out.contains("# Themes"));
        assert!(!out.contains("# Your tools"));
    }

    #[test]
    fn run_command_needs_the_person_and_tools_turned_off_are_not_given() {
        let mut g = grants(&["render_ui"], &[]);
        let ask = json!({ "names": ["run_command", "nope"] });
        assert_eq!(g.person_needed(&ask), Some(PERSON_ONLY));
        let (out, _) = g.by_name(&ask, false);
        assert!(out.contains("did not allow `run_command`"));
        assert!(out.contains("no tool named `nope`"));
        assert!(g.take_added().is_empty());
        let (out, _) = g.by_name(&ask, true);
        assert!(out.contains("Added `run_command`."));

        let mut g = grants(&["render_ui"], &["run_command"]);
        assert!(g.person_needed(&ask).is_none());
        let (out, _) = g.by_name(&json!({ "names": ["run_command"] }), true);
        assert!(out.contains("turned off by the user in /model-tools"));
        assert!(g.take_added().is_empty());
    }

    #[test]
    fn nothing_left_out_offers_no_asking_tools() {
        let g = grants(&["render_ui", "write_file", "run_command", "create_theme"], &[]);
        assert!(!g.any());
        let g = grants(&["render_ui", "write_file", "create_theme"], &["run_command"]);
        assert!(!g.any());
    }

    fn answer(pairs: &[(&str, f64)]) -> Answer {
        Answer {
            model: "jev".into(),
            answers: pairs
                .iter()
                .map(|(k, p)| (k.to_string(), Typed::Noul { noul: *p }))
                .collect(),
        }
    }

    const CANDIDATES: [(&str, &str); 3] = [
        ("write_file", "Write a file."),
        ("create_theme", "Make a theme."),
        ("export_pdf", "Print to PDF."),
    ];

    #[test]
    fn jev_gives_the_tools_it_scores_only_for_a_reasonable_purpose() {
        let a = answer(&[("reasonable", 0.9), ("tool_0", 0.8), ("tool_1", 0.1), ("tool_2", 0.4)]);
        let d = decide(&a, &CANDIDATES);
        assert!(d.reasonable);
        assert_eq!(d.granted, ["write_file", "export_pdf"]);
        let a = answer(&[("reasonable", 0.2), ("tool_0", 0.9)]);
        assert!(decide(&a, &CANDIDATES).granted.is_empty());
        // Not said: refused.
        let a = answer(&[("tool_0", 0.9)]);
        assert!(decide(&a, &CANDIDATES).granted.is_empty());
    }

    #[test]
    fn the_body_asks_about_the_purpose_and_each_tool() {
        let b = body("jev", "a notes app", "en", &["make it blue".into()], "save the notes to disk", &CANDIDATES);
        assert_eq!(b["state"]["assistant_purpose"], "save the notes to disk");
        assert_eq!(b["state"]["earlier_requests"], "make it blue");
        assert!(b["questions"]["reasonable"].is_object());
        assert!(b["questions"]["tool_2"]["instructions"].as_str().unwrap().contains("export_pdf"));
        assert!(b["questions"]["tool_3"].is_null());
    }

    #[test]
    fn the_earlier_requests_leave_out_this_one() {
        use crate::llm::{Block, Role};
        let user = |t: &str| Message {
            role: Role::User,
            content: vec![Block::Text { text: t.into() }],
        };
        let history = vec![user("a timer"), user("make it red\n\n(context)")];
        assert_eq!(earlier_requests(&history, "make it red"), ["a timer"]);
    }
}
