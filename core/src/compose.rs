//! The automatic prompt: the prompt clarifier (TypeSafe's Jev, see `clarify`)
//! composes each request's whole system prompt, with no prompt picked first,
//! from the parts of every prompt (`pool`) and every tool, so a request gets
//! only what it needs. The prompt chosen as the default plays no part.
//!
//! One Jev request per model request asks one Noul (the chance of yes) per
//! part with a heading (its title and opening paragraph) and per tool (its
//! name and description). A part or a tool under `NEEDED` is left out. Some
//! things are decided without asking:
//!
//! - the text before the first heading is always sent, and so is the part
//!   saying when to show an app and when to answer in words (`RESPOND`);
//! - exactly one tool that shows an app is offered, `RENDER` (an HTML page) or
//!   `OPENUI` (an app from OpenUI's components), never both and never neither:
//!   the opening text tells the model the person sees what it shows and little
//!   of what it writes, so without one a long answer comes back as a page's
//!   source in words. Jev picks which (`SHOWN_WITH`, a Choice) unless it is
//!   settled (`shown_without_jev`): OpenUI asked for or on screen, or an HTML
//!   app already made in the conversation; without an answer it is `RENDER`.
//!   OpenUI's guide (the part marked `tools: render_openui`) goes with it;
//! - a tool the conversation already called stays, and so does a part about
//!   it, and so does a tool asked for with a command (`Request::keep`);
//! - a part marked `screen: windows` needs more than one window on screen,
//!   and a part marked `tools` needs one of its tools offered (after Jev's
//!   view of the tools);
//! - a part inside a part that is left out goes with it, and a part without
//!   a heading follows the part before it (`guide::pick_each`).
//!
//! Without an answer (no clarifier, the breaker open, too slow) the request
//! gets the usual prompt (`Pool::manual`) and every tool but those only Jev can
//! add (`Request::extra`, with the parts about them). Every decision and why
//! goes to the trace (the debug feed's `compose` event); the desktop and the
//! mobile apps share it.

use crate::blocks::{self, Part};
use crate::clarify::Said;
use crate::guide::{self, Built, Section};
use crate::prompts::{for_screen, Library, CHAT_ID, DEFAULT_ID, MULTIPLE_WINDOWS_ID};
use serde_json::{json, Value};

/// Below this chance that a request needs a part or a tool, it is left out.
pub const NEEDED: f64 = 0.3;

/// At most this many of the conversation's earlier messages are shown to
/// Jev, the latest ones, each cut to `SAID_CHARS`.
const EARLIER: usize = 6;
const SAID_CHARS: usize = 300;
/// A tool's description, for Jev, is cut to this many characters.
const ABOUT_CHARS: usize = 300;

/// What a request is, for the composer.
pub struct Request<'a> {
    /// What the person typed.
    pub text: &'a str,
    pub lang: &'a str,
    /// The conversation's earlier messages from the person, oldest first.
    pub earlier: &'a [String],
    /// The tools the conversation already called.
    pub called: &'a [String],
    /// Tools offered whatever Jev says: asked for with a command (`/scholar`,
    /// `/open-ui`) or needed by the app on screen.
    pub keep: &'a [&'a str],
    /// Tools only Jev can add: without its answer they are not offered (the
    /// manual prompt does not have them).
    pub extra: &'a [&'a str],
    /// More than one window on screen (or about to be, for this request).
    pub windows: bool,
    /// For each part, whether it goes without an answer (`Pool::manual`); a
    /// part past the end of this does.
    pub manual: &'a [bool],
}

/// One tool that could be offered: its name and description.
pub type Tool<'a> = (&'a str, &'a str);

/// The prompt and the tools for one request.
#[derive(Debug, Clone, PartialEq)]
pub struct Composed {
    pub built: Built,
    /// The tools not to offer.
    pub dropped: Vec<String>,
    /// For each part with a heading, whether it was kept on its own (before a
    /// part around it that is left out takes it along), for `reshown`.
    pub kept: Vec<bool>,
    /// What the prompt clarifier said of each tool, for the `/model-tools` review.
    pub tools_said: Vec<(String, Said)>,
    /// What it said of each part with a heading (by index; `None` for one
    /// without), for the `/prompt-select-system` review.
    pub parts_said: Vec<Option<Said>>,
    /// Every decision and why, as the trace's `compose` event has them (null
    /// until `compose` fills it in).
    pub decisions: Value,
}

/// A part or a tool and what was decided about it, for the trace.
#[cfg(any(feature = "llm", test))]
#[derive(Debug, Clone, PartialEq)]
struct Decision {
    name: String,
    kept: bool,
    /// Jev's chance that it is needed, when it was asked.
    p: Option<f64>,
    why: &'static str,
    /// The decision's code, for the reviews (`Said::note`).
    note: &'static str,
}

#[cfg(feature = "llm")]
impl Decision {
    fn json(&self) -> Value {
        json!({ "name": self.name, "kept": self.kept, "p": self.p, "why": self.why })
    }
}

/// What was decided of one part on its own: whether it is kept, Jev's chance,
/// why, and the code for the reviews (`Said::note`).
#[cfg(any(feature = "llm", test))]
type PartDecision = (bool, Option<f64>, &'static str, &'static str);

/// What Jev is asked about: the parts (index into the parts, section) and the
/// tools (index into the tools).
struct Asked {
    parts: Vec<(usize, Section)>,
    tools: Vec<usize>,
}

/// The tools that show an app: exactly one of them is offered.
const RENDER: &str = "render_ui";
const OPENUI: &str = crate::openui::RENDER_OPENUI;

/// The question that picks which of them shows the app.
const SHOWN_WITH: &str = "shown_with";

/// Which tool shows the app, when it is settled without asking Jev, and why:
/// only one of them could be offered, OpenUI is asked for or on screen
/// (`Request::keep`), or the conversation already made an app that is not an
/// OpenUI one (its follow-ups keep `render_ui`).
fn shown_without_jev(tools: &[Tool], r: &Request) -> Option<(&'static str, &'static str)> {
    let has = |name: &str| tools.iter().any(|t| t.0 == name);
    if !has(OPENUI) {
        Some((RENDER, "always offered: nothing can be shown without it"))
    } else if !has(RENDER) {
        Some((OPENUI, "the only tool here that shows an app"))
    } else if r.keep.contains(&OPENUI) {
        Some((
            OPENUI,
            "asked for with /open-ui, or an OpenUI app is on screen",
        ))
    } else if r.called.iter().any(|c| c == RENDER || c == OPENUI) {
        Some((
            RENDER,
            "the app on screen is not an OpenUI app: its follow-ups keep render_ui",
        ))
    } else {
        None
    }
}

/// Which tool shows the app (`RENDER` or `OPENUI`), given Jev's `answer`,
/// with Jev's chance for each (when it chose) and why.
#[cfg(any(feature = "llm", test))]
fn shown_with(
    answer: Option<&crate::clarify::Answer>,
    tools: &[Tool],
    r: &Request,
) -> (&'static str, Option<(f64, f64)>, &'static str) {
    if let Some((tool, why)) = shown_without_jev(tools, r) {
        return (tool, None, why);
    }
    let Some(answer) = answer else {
        return (
            RENDER,
            None,
            "no answer from the prompt clarifier: the usual prompt shows apps with render_ui",
        );
    };
    match answer.answers.get(SHOWN_WITH) {
        Some(crate::clarify::Typed::Choice {
            choice,
            probabilities,
            ..
        }) => {
            let p = |t: &str| probabilities.get(t).copied().unwrap_or(0.0);
            let ps = Some((p(RENDER), p(OPENUI)));
            if choice == OPENUI {
                (
                    OPENUI,
                    ps,
                    "prompt clarifier: an app from OpenUI's components",
                )
            } else {
                (RENDER, ps, "prompt clarifier: an HTML page")
            }
        }
        _ => (RENDER, None, "the prompt clarifier did not say: render_ui"),
    }
}

/// The block saying when to show an app and when to answer in words. The part
/// with its heading is always sent.
const RESPOND: &str = "how-to-respond";

/// Whether a part is the one that is always sent (`RESPOND`), by its heading.
fn always(s: &Section) -> bool {
    blocks::block(RESPOND)
        .and_then(guide::head)
        .is_some_and(|h| h.title == s.title)
}

fn part_key(i: usize) -> String {
    format!("part_{i}")
}

fn tool_key(i: usize) -> String {
    format!("tool_{i}")
}

/// Whether a part needs tools none of which is in `offered`.
fn without_its_tools(s: &Section, offered: &[&str]) -> bool {
    s.marker
        .as_ref()
        .is_some_and(|m| !m.tools.is_empty() && !offered.iter().any(|t| m.covers(t)))
}

/// Whether a tool is not asked about on its own: one that shows an app (see
/// `shown_with`), already called, or kept.
fn settled(name: &str, r: &Request) -> bool {
    name == RENDER || name == OPENUI || r.called.iter().any(|c| c == name) || r.keep.contains(&name)
}

/// Whether a part is about a tool that stays whatever Jev says.
fn about_called(s: &Section, r: &Request) -> bool {
    s.marker
        .as_ref()
        .is_some_and(|m| r.called.iter().any(|t| m.covers(t)) || r.keep.iter().any(|t| m.covers(t)))
}

/// What to ask Jev about: the parts with a heading that the screen and the
/// tools that could be offered allow, and are not about a tool already
/// called nor always sent; the tools but those that stay whatever it says.
/// OpenUI's guide is not asked about: it goes with `render_openui`.
fn asked(parts: &[&str], tools: &[Tool], r: &Request) -> Asked {
    let names: Vec<&str> = tools.iter().map(|t| t.0).filter(|t| *t != OPENUI).collect();
    let parts = parts
        .iter()
        .enumerate()
        .filter_map(|(i, p)| Some((i, guide::head(p)?)))
        .filter(|(_, s)| {
            !(s.marker.as_ref().is_some_and(|m| m.windows) && !r.windows)
                && !without_its_tools(s, &names)
                && !about_called(s, r)
                && !always(s)
        })
        .collect();
    let tools = tools
        .iter()
        .enumerate()
        .filter(|(_, (name, _))| !settled(name, r))
        .map(|(i, _)| i)
        .collect();
    Asked { parts, tools }
}

fn cut(text: &str, most: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text,
    }
}

/// The body of the request to `POST /v1/systemone`: the request, the
/// conversation so far, and one question per part and tool to decide.
pub fn body(model: &str, parts: &[&str], tools: &[Tool], r: &Request) -> Value {
    let a = asked(parts, tools, r);
    let mut state = json!({
        "request": r.text.trim(),
        "language": r.lang,
        "situation": "A request a person types to an assistant that builds small apps on screen, or answers in words. The assistant's guide is in parts and it has tools; it is sent only the parts and tools this request needs, so it should get each one that answering it, or building and changing the app it asks for, could need.",
    });
    let start = r.earlier.len().saturating_sub(EARLIER);
    let earlier: Vec<String> = r.earlier[start..]
        .iter()
        .map(|m| cut(m, SAID_CHARS))
        .filter(|m| !m.is_empty())
        .collect();
    if !earlier.is_empty() {
        state["earlier_requests"] = earlier.join("\n").into();
    }
    if !r.called.is_empty() {
        state["tools_already_used"] = r.called.join(", ").into();
    }
    let mut questions = serde_json::Map::new();
    if shown_without_jev(tools, r).is_none() {
        questions.insert(
            SHOWN_WITH.into(),
            json!({
                "type": "choice",
                "instructions": "How should the assistant build the app this request asks for, or the one it would show to answer it?",
                "criteria": {
                    RENDER: "As a complete HTML page with its own code: anything that needs drawing, animation, a running timer, drag and drop or free-form code, such as games, canvas, audio, camera, maps, editors, simulations, scientific and graphing calculators, a page of rich text, or an answer in words",
                    OPENUI: "From ready-made components: forms, calculators and converters, settings, checklists, to-do lists, trackers, boards and other apps that keep records, dashboards, tables and charts, lists, comparisons and summaries, questions to the person",
                },
            }),
        );
    }
    for (i, s) in &a.parts {
        let about = crate::clarify::opening(parts[*i]);
        questions.insert(
            part_key(*i),
            json!({
                "type": "noul",
                "instructions": format!(
                    "Does the assistant need this part of its guide for this request? {}: {}",
                    s.title.replace('`', ""),
                    if about.is_empty() { "(no description)".to_string() } else { about }
                ),
            }),
        );
    }
    for i in &a.tools {
        let (name, about) = tools[*i];
        questions.insert(
            tool_key(*i),
            json!({
                "type": "noul",
                "instructions": format!(
                    "The assistant shows every app on screen with {RENDER} or {OPENUI}, never as a file. Besides that, does this request need the tool {name}? {}",
                    cut(about, ABOUT_CHARS)
                ),
            }),
        );
    }
    json!({ "model": model, "state": state, "questions": questions })
}

/// Jev's chance for one question, if it answered it.
#[cfg(any(feature = "llm", test))]
fn noul(answer: &crate::clarify::Answer, key: &str) -> Option<f64> {
    match answer.answers.get(key) {
        Some(crate::clarify::Typed::Noul { noul }) => Some(*noul),
        _ => None,
    }
}

/// What to send, given Jev's `answer` (`None`: no answer, so the usual prompt
/// and every tool), with every decision for the trace.
#[cfg(any(feature = "llm", test))]
fn decide(
    answer: Option<&crate::clarify::Answer>,
    parts: &[&str],
    tools: &[Tool],
    r: &Request,
) -> (Composed, Vec<Decision>, Vec<Decision>) {
    let mut tool_log = Vec::new();
    let mut dropped = Vec::new();
    let (shown, shown_p, shown_why) = shown_with(answer, tools, r);
    for (i, (name, _)) in tools.iter().enumerate() {
        let mut p = answer.and_then(|a| noul(a, &tool_key(i)));
        let (kept, why, note) = if *name == RENDER || *name == OPENUI {
            p = shown_p.map(|(html, openui)| if *name == RENDER { html } else { openui });
            if *name == shown {
                (true, shown_why, "shows")
            } else {
                (
                    false,
                    "only one tool shows the app, and it is the other one",
                    "other_shows",
                )
            }
        } else if r.called.iter().any(|c| c == name) {
            (true, "already used in this conversation", "used")
        } else if r.keep.contains(name) {
            (true, "asked for, or needed by the app on screen", "kept")
        } else {
            match (answer, p) {
                (None, _) if r.extra.contains(name) => (
                    false,
                    "no answer from the prompt clarifier: not in the usual prompt",
                    "unanswered",
                ),
                (None, _) => (
                    true,
                    "no answer from the prompt clarifier: every tool is offered",
                    "unanswered",
                ),
                (Some(_), None) => (true, "the prompt clarifier did not say: offered", "silent"),
                (Some(_), Some(p)) if p >= NEEDED => (true, "prompt clarifier: needed", "needed"),
                (Some(_), Some(_)) => (false, "prompt clarifier: not needed", "not_needed"),
            }
        };
        if !kept {
            dropped.push(name.to_string());
        }
        tool_log.push(Decision {
            name: name.to_string(),
            kept,
            p,
            why,
            note,
        });
    }
    let offered: Vec<&str> = tools
        .iter()
        .map(|t| t.0)
        .filter(|t| !dropped.iter().any(|d| d == t))
        .collect();
    // Each part with a heading, decided on its own (`pick_each` then keeps a
    // part inside one left out out too).
    let part_decisions: Vec<Option<PartDecision>> = parts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let s = guide::head(p)?;
            let m = s.marker.clone().unwrap_or_default();
            let p = answer.and_then(|a| noul(a, &part_key(i)));
            Some(if m.windows && !r.windows {
                (false, None, "only with more than one window on screen", "windows")
            } else if without_its_tools(&s, &offered) {
                (false, p, "none of its tools is offered", "no_tools")
            } else if shown == OPENUI && m.covers(OPENUI) {
                (true, None, "the guide to render_openui, which shows the app", "guide")
            } else if about_called(&s, r) {
                (
                    true,
                    None,
                    "its tools were already used, asked for or needed",
                    "used",
                )
            } else if always(&s) {
                (
                    true,
                    None,
                    "always sent: when to show an app and when to answer in words",
                    "always",
                )
            } else {
                match (answer, p) {
                    (None, _) if m.auto_only || !r.manual.get(i).copied().unwrap_or(true) => (
                        false,
                        None,
                        "no answer from the prompt clarifier: as the usual prompt, which leaves it out",
                        "unanswered",
                    ),
                    (None, _) => (
                        true,
                        None,
                        "no answer from the prompt clarifier: as the usual prompt",
                        "unanswered",
                    ),
                    (Some(_), None) => (true, None, "the prompt clarifier did not say: sent", "silent"),
                    (Some(_), Some(p)) if p >= NEEDED => {
                        (true, Some(p), "prompt clarifier: needed", "needed")
                    }
                    (Some(_), Some(p)) => (false, Some(p), "prompt clarifier: not needed", "not_needed"),
                }
            })
        })
        .collect();
    let built = guide::pick_each(parts, |i, _| {
        part_decisions[i].is_some_and(|(kept, _, _, _)| kept)
    });
    let mut part_log = Vec::new();
    let mut parts_said = vec![None; parts.len()];
    for (i, d) in part_decisions.iter().enumerate() {
        let Some((kept, p, why, note)) = *d else {
            continue;
        };
        let title = guide::head(parts[i]).map(|s| s.title).unwrap_or_default();
        // Kept on its own but inside a part that was left out.
        let (kept, why, note) = if kept && !built.sections.contains(&title) {
            (false, "inside a part that is left out", "inside")
        } else {
            (kept, why, note)
        };
        parts_said[i] = Some(Said { p, note });
        part_log.push(Decision {
            name: title,
            kept,
            p,
            why,
            note,
        });
    }
    (
        Composed {
            built,
            dropped,
            kept: part_decisions
                .iter()
                .map(|d| d.is_some_and(|(kept, _, _, _)| kept))
                .collect(),
            tools_said: tool_log
                .iter()
                .map(|d| {
                    (
                        d.name.clone(),
                        Said {
                            p: d.p,
                            note: d.note,
                        },
                    )
                })
                .collect(),
            parts_said,
            decisions: Value::Null,
        },
        part_log,
        tool_log,
    )
}

/// The prompt `c` composed from `parts`, with OpenUI's guide (the parts about
/// `render_openui`) following `shown`, the tool that shows the app once the
/// person has reviewed the tools (`/model-tools`): it may be the other one.
#[cfg(any(feature = "llm", test))]
pub fn reshown(parts: &[&str], c: &Composed, shown: &str) -> Built {
    guide::pick_each(parts, |i, s| {
        if s.marker.as_ref().is_some_and(|m| m.covers(OPENUI)) {
            shown == OPENUI
        } else {
            c.kept.get(i).copied().unwrap_or(false)
        }
    })
}

/// A part of the prompt with a heading, for the review of the parts
/// (`/prompt-select-system`): its index in the parts, its heading and level,
/// whether the prompt as composed sends it, and what the prompt clarifier
/// said of it (`said`, from `Composed::parts_said`).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PartChoice {
    pub index: usize,
    pub title: String,
    pub level: usize,
    pub selected: bool,
    pub said: Option<Said>,
}

/// Every part of `parts` with a heading, whether `built` (composed from them)
/// sends it, and what the prompt clarifier `said` of it (by index). The text
/// before the first heading is always sent and is not listed.
pub fn part_choices(parts: &[&str], built: &Built, said: &[Option<Said>]) -> Vec<PartChoice> {
    parts
        .iter()
        .enumerate()
        .filter_map(|(index, p)| {
            let s = guide::head(p)?;
            let selected = built.sections.contains(&s.title);
            Some(PartChoice {
                index,
                title: s.title,
                level: s.level,
                selected,
                said: said.get(index).cloned().flatten(),
            })
        })
        .collect()
}

/// The prompt from `parts` with the parts with a heading in `on` (their
/// indexes) after the person reviewed them: a part inside one that is left
/// out goes with it, and text without a heading follows the part before it.
#[cfg(any(feature = "llm", test))]
pub fn with_parts(parts: &[&str], on: &[usize]) -> Built {
    guide::pick_each(parts, |i, _| on.contains(&i))
}

/// `base` with the parts only `others` have, each after the part it follows
/// there. A part is told apart by its heading, and the first with that heading
/// is the one kept. Text without a heading is not added (it could not be asked
/// about, so it would always be sent), nor are the headings in `left_out`.
pub fn pool(base: Vec<Part>, others: &[Vec<Part>], left_out: &[String]) -> Vec<Part> {
    let key = |p: &Part| guide::head(p.text()).map(|s| s.title);
    let level = |p: &Part| blocks::first_heading(p.text()).1;
    let mut out = base;
    // The text before the first heading stays first.
    let start = out.iter().take_while(|p| key(p).is_none()).count();
    for other in others {
        let mut at = start;
        for p in other {
            let Some(k) = key(p) else { continue };
            if let Some(i) = out.iter().position(|q| key(q).as_ref() == Some(&k)) {
                at = i + 1;
            } else if !left_out.contains(&k) {
                // Past what is inside the part before, which must not end up inside this one.
                while out
                    .get(at)
                    .is_some_and(|q| level(q) == 0 || level(q) > level(p))
                {
                    at += 1;
                }
                out.insert(at, p.clone());
                at += 1;
            }
        }
    }
    out
}

/// What the automatic prompt is composed from.
pub struct Pool {
    /// The prompt it starts from, for the turn's record.
    pub id: String,
    pub parts: Vec<Part>,
    /// For each part, whether it is in the usual prompt, the one sent without
    /// an answer from the prompt clarifier.
    pub manual: Vec<bool>,
}

/// The pool from the library, the same whichever prompt is the default: the
/// usual prompt for the screen (Compact, or Multiple windows with more than one
/// window) with what the others have that it does not. Chat is not among them:
/// it is another assistant, which builds nothing. The usual prompt's sections
/// for the other screen stay out, as they say the same for a different one.
pub fn pool_of(lib: &Library, windows: bool) -> Pool {
    let id = for_screen(DEFAULT_ID.to_string(), windows);
    let parts = |id: &str| lib.parts(id).filter(|p| !p.is_empty());
    let built_in = |id: &str| blocks::parts_of(blocks::recipe(id).expect("a built-in prompt"));
    let heads = |id: &str| -> Vec<String> {
        built_in(id)
            .iter()
            .filter_map(|p| guide::head(p.text()).map(|s| s.title))
            .collect()
    };
    let base = parts(&id).unwrap_or_else(|| built_in(&id));
    let here = heads(&id);
    let other_screen = if windows {
        DEFAULT_ID
    } else {
        MULTIPLE_WINDOWS_ID
    };
    let left_out: Vec<String> = heads(other_screen)
        .into_iter()
        .filter(|h| !here.contains(h))
        .collect();
    let others: Vec<Vec<Part>> = lib
        .list()
        .iter()
        .filter(|e| e.id != id && e.id != CHAT_ID)
        .filter_map(|e| parts(&e.id))
        .collect();
    let all = pool(base.clone(), &others, &left_out);
    let manual = all.iter().map(|p| base.contains(p)).collect();
    Pool {
        id,
        parts: all,
        manual,
    }
}

/// The conversation's earlier messages from the person (text only), oldest
/// first, for `Request::earlier`.
#[cfg(feature = "llm")]
pub fn earlier(history: &[crate::llm::Message]) -> Vec<String> {
    use crate::llm::{Block, Role};
    history
        .iter()
        .filter(|m| m.role == Role::User)
        .filter_map(|m| {
            let text: Vec<&str> = m
                .content
                .iter()
                .filter_map(|b| match b {
                    Block::Text { text } => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            (!text.is_empty()).then(|| text.join("\n"))
        })
        .collect()
}

/// Compose a request's system prompt from `parts` (the pool's) and the
/// `tools` it could be offered: ask the prompt clarifier, within `wait`,
/// which it needs. The decisions and why go to the trace (`compose`).
#[cfg(feature = "llm")]
pub async fn compose(
    clarifier: Option<&crate::clarify::Clarifier>,
    http: &reqwest::Client,
    parts: &[&str],
    tools: &[Tool<'_>],
    r: &Request<'_>,
    wait: std::time::Duration,
) -> Composed {
    let (answer, why) = match clarifier {
        None => (None, "no prompt clarifier: the usual prompt and every tool"),
        Some(c) => {
            let sent = body(c.model(), parts, tools, r);
            let a = c
                .answer(http, r.text, r.lang, "prompt", sent, wait, |a, _| a.clone())
                .await;
            let why = if a.is_some() {
                "the prompt clarifier composed the prompt"
            } else {
                "the prompt clarifier gave no answer (see its clarifier event): the usual prompt and every tool"
            };
            (a, why)
        }
    };
    let (mut composed, part_log, tool_log) = decide(answer.as_ref(), parts, tools, r);
    let whole: usize = parts
        .iter()
        .map(|p| guide::without_comments(p).chars().count())
        .sum();
    composed.decisions = json!({
        "request": r.text,
        "asked": answer.is_some(),
        "why": why,
        "needed": NEEDED,
        "parts": part_log.iter().map(Decision::json).collect::<Vec<_>>(),
        "tools": tool_log.iter().map(Decision::json).collect::<Vec<_>>(),
        "chars": whole,
        "sent_chars": composed.built.text.chars().count(),
        "offered": tools.len() - composed.dropped.len(),
        "dropped": composed.dropped,
    });
    crate::trace::log("compose", composed.decisions.clone());
    composed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clarify::Answer;

    const PARTS: [&str; 7] = [
        "You build apps.\n",
        "# How to respond\nAlways render.\n",
        "# Games\n<!-- mode: auto -->\nGame loops.\n",
        "## Scores\nHigh scores.\n",
        "# Email\n<!-- tools: email_* -->\nEmail rules.\n",
        "# Windows\n<!-- screen: windows -->\nSeveral.\n",
        "# Themes\n<!-- tools: create_theme -->\nColours.\n",
    ];
    const TOOLS: [Tool; 4] = [
        ("render_ui", "Show an app."),
        ("email_send", "Send an email."),
        ("email_list", "List emails."),
        ("create_theme", "Make a theme."),
    ];

    fn request<'a>(called: &'a [String]) -> Request<'a> {
        Request {
            text: "a snake game",
            lang: "en",
            earlier: &[],
            called,
            keep: &[],
            extra: &[],
            windows: false,
            manual: &[],
        }
    }

    fn answer(p: &[(&str, f64)]) -> Answer {
        let answers: serde_json::Map<String, Value> = p
            .iter()
            .map(|(k, v)| (k.to_string(), json!({ "type": "noul", "noul": v })))
            .collect();
        serde_json::from_value(json!({ "model": "jev", "answers": answers })).unwrap()
    }

    #[test]
    fn the_reviewed_parts_make_the_prompt_and_a_part_goes_with_the_one_around_it() {
        // How to respond, Scores (inside Games, left out) and Themes.
        let built = with_parts(&PARTS, &[1, 3, 6]);
        assert!(built.text.starts_with("You build apps."));
        assert!(built.text.contains("Always render.") && built.text.contains("Colours."));
        assert!(!built.text.contains("High scores.") && !built.text.contains("Email rules."));
        let choices = part_choices(&PARTS, &built, &[]);
        let seen: Vec<(&str, usize, bool)> = choices
            .iter()
            .map(|c| (c.title.as_str(), c.level, c.selected))
            .collect();
        assert_eq!(
            seen,
            [
                ("How to respond", 1, true),
                ("Games", 1, false),
                ("Scores", 2, false),
                ("Email", 1, false),
                ("Windows", 1, false),
                ("Themes", 1, true),
            ]
        );
        assert_eq!(choices[0].index, 1);
    }

    #[test]
    fn jev_is_asked_about_every_part_and_tool_it_can_decide() {
        let b = body("jev-latest", &PARTS, &TOOLS, &request(&[]));
        let q = b["questions"].as_object().unwrap();
        let mut keys: Vec<&str> = q.keys().map(String::as_str).collect();
        keys.sort();
        // No intro (no heading), no How to respond (always sent), no Windows
        // (one window), no render_ui (always offered).
        assert_eq!(
            keys,
            ["part_2", "part_3", "part_4", "part_6", "tool_1", "tool_2", "tool_3"]
        );
        assert!(q["part_2"]["instructions"]
            .as_str()
            .unwrap()
            .contains("Games: Game loops."));
        assert!(q["tool_1"]["instructions"]
            .as_str()
            .unwrap()
            .contains("email_send"));
        assert!(q["tool_1"]["instructions"]
            .as_str()
            .unwrap()
            .contains("with render_ui or render_openui, never as a file"));
        assert_eq!(b["state"]["request"], "a snake game");
        assert!(b["state"].get("earlier_requests").is_none());

        // Called already: neither the tool nor its part is asked about.
        let called = ["email_list".to_string()];
        let earlier = ["make it red".to_string()];
        let r = Request {
            earlier: &earlier,
            ..request(&called)
        };
        let b = body("jev", &PARTS, &TOOLS, &r);
        let q = b["questions"].as_object().unwrap();
        assert!(!q.contains_key("part_4") && !q.contains_key("tool_2"));
        assert_eq!(b["state"]["earlier_requests"], "make it red");
        assert_eq!(b["state"]["tools_already_used"], "email_list");
    }

    #[test]
    fn only_what_jev_says_is_needed_is_sent() {
        let a = answer(&[
            ("part_1", 0.95),
            ("part_2", 0.9),
            ("part_3", 0.1),
            ("part_4", 0.8),
            ("part_6", 0.9),
            ("tool_0", 0.9),
            ("tool_1", 0.05),
            ("tool_2", 0.05),
            ("tool_3", 0.1),
        ]);
        let (c, parts, tools) = decide(Some(&a), &PARTS, &TOOLS, &request(&[]));
        assert_eq!(
            c.built.text,
            "You build apps.\n# How to respond\nAlways render.\n# Games\nGame loops.\n"
        );
        assert_eq!(c.built.sections, ["How to respond", "Games"]);
        assert_eq!(c.dropped, ["email_send", "email_list", "create_theme"]);
        let why = |log: &[Decision], name: &str| log.iter().find(|d| d.name == name).unwrap().why;
        assert_eq!(why(&parts, "Email"), "none of its tools is offered");
        assert_eq!(why(&parts, "Themes"), "none of its tools is offered");
        assert_eq!(why(&parts, "Scores"), "prompt clarifier: not needed");
        assert_eq!(
            why(&parts, "Windows"),
            "only with more than one window on screen"
        );
        assert_eq!(
            why(&tools, "render_ui"),
            "always offered: nothing can be shown without it"
        );
        // What the reviews show of each tool and part.
        let tool = |name: &str| {
            c.tools_said
                .iter()
                .find(|(n, _)| n == name)
                .unwrap()
                .1
                .clone()
        };
        assert_eq!(
            tool("email_send"),
            Said {
                p: Some(0.05),
                note: "not_needed"
            }
        );
        assert_eq!(tool("render_ui").note, "shows");
        let choices = part_choices(&PARTS, &c.built, &c.parts_said);
        let part = |title: &str| {
            choices
                .iter()
                .find(|p| p.title == title)
                .unwrap()
                .said
                .clone()
        };
        assert_eq!(
            part("Games"),
            Some(Said {
                p: Some(0.9),
                note: "needed"
            })
        );
        assert_eq!(
            part("Scores"),
            Some(Said {
                p: Some(0.1),
                note: "not_needed"
            })
        );
        assert_eq!(part("How to respond").unwrap().note, "always");
        assert_eq!(part("Windows").unwrap().note, "windows");
        assert_eq!(part("Email").unwrap().note, "no_tools");
    }

    /// A request Jev takes for an answer in words (an email, a story) still
    /// gets the tool that shows an app and the part saying when to use it:
    /// without them the model wrote the page's source as its answer.
    #[test]
    fn showing_an_app_is_never_left_out() {
        let none: Vec<(String, f64)> = (0..PARTS.len())
            .map(|i| (part_key(i), 0.0))
            .chain((0..TOOLS.len()).map(|i| (tool_key(i), 0.0)))
            .collect();
        let none: Vec<(&str, f64)> = none.iter().map(|(k, p)| (k.as_str(), *p)).collect();
        let (c, parts, _) = decide(Some(&answer(&none)), &PARTS, &TOOLS, &request(&[]));
        assert_eq!(c.dropped, ["email_send", "email_list", "create_theme"]);
        assert_eq!(
            c.built.text,
            "You build apps.\n# How to respond\nAlways render.\n"
        );
        let respond = parts.iter().find(|d| d.name == "How to respond").unwrap();
        assert!(respond.kept && respond.p.is_none());
    }

    #[test]
    fn a_part_inside_one_left_out_goes_with_it() {
        let a = answer(&[("part_1", 0.9), ("part_2", 0.1), ("part_3", 0.9)]);
        let (c, parts, _) = decide(Some(&a), &PARTS, &TOOLS, &request(&[]));
        assert!(!c.built.text.contains("High scores."));
        let scores = parts.iter().find(|d| d.name == "Scores").unwrap();
        assert!(!scores.kept && scores.why == "inside a part that is left out");
    }

    #[test]
    fn what_was_used_stays() {
        let called = ["email_list".to_string()];
        let a = answer(&[("part_1", 0.9), ("tool_1", 0.0), ("tool_3", 0.0)]);
        let (c, _, _) = decide(Some(&a), &PARTS, &TOOLS, &request(&called));
        assert!(c.built.text.contains("Email rules."));
        assert_eq!(c.dropped, ["email_send", "create_theme"]);
    }

    #[test]
    fn without_an_answer_the_manual_prompt_and_every_tool() {
        let (c, _, _) = decide(None, &PARTS, &TOOLS, &request(&[]));
        assert!(c.dropped.is_empty());
        assert_eq!(c.built.text, guide::whole_parts(&PARTS, false).text);
        // Jev silent about one part: it is sent.
        let a = answer(&[("part_1", 0.9)]);
        let (c, _, _) = decide(Some(&a), &PARTS, &TOOLS, &request(&[]));
        assert!(c.built.text.contains("Game loops.") && c.dropped.is_empty());
    }

    #[test]
    fn a_kept_tool_stays_and_an_extra_one_needs_jev() {
        let keep = ["email_send"];
        let extra = ["create_theme"];
        let r = Request {
            keep: &keep,
            extra: &extra,
            ..request(&[])
        };
        let b = body("jev", &PARTS, &TOOLS, &r);
        let q = b["questions"].as_object().unwrap();
        // Kept: neither it nor its part is asked about.
        assert!(!q.contains_key("tool_1") && !q.contains_key("part_4"));
        let a = answer(&[("part_1", 0.9), ("tool_3", 0.8)]);
        let (c, _, _) = decide(Some(&a), &PARTS, &TOOLS, &r);
        assert!(c.built.text.contains("Email rules.") && c.built.text.contains("Colours."));
        // No answer: every tool but the extra one, and not its part.
        let (c, _, _) = decide(None, &PARTS, &TOOLS, &r);
        assert_eq!(c.dropped, ["create_theme"]);
        assert!(!c.built.text.contains("Colours."));
    }

    const SHOW_PARTS: [&str; 3] = [
        "You build apps.
",
        "# OpenUI apps
<!-- tools: render_openui -->
Components.
",
        "# Games
Game loops.
",
    ];
    const SHOW_TOOLS: [Tool; 3] = [
        ("render_ui", "Show an app."),
        ("render_openui", "Show an OpenUI app."),
        ("create_theme", "Make a theme."),
    ];

    fn shown_with_answer(choice: &str) -> Answer {
        serde_json::from_value(json!({ "model": "jev", "answers": {
            "shown_with": { "type": "choice", "choice": choice, "confidence": 0.8,
                "probabilities": { "render_ui": 0.2, "render_openui": 0.8 } },
            "part_2": { "type": "noul", "noul": 0.9 },
            "tool_2": { "type": "noul", "noul": 0.9 },
        } }))
        .unwrap()
    }

    /// Exactly one tool shows the app, never both and never neither.
    fn one_shown(c: &Composed) -> &'static str {
        let shown: Vec<&str> = ["render_ui", "render_openui"]
            .into_iter()
            .filter(|t| !c.dropped.iter().any(|d| d == t))
            .collect();
        assert_eq!(shown.len(), 1, "{:?}", c.dropped);
        shown[0]
    }

    #[test]
    fn jev_picks_one_tool_to_show_the_app() {
        let b = body("jev", &SHOW_PARTS, &SHOW_TOOLS, &request(&[]));
        let q = b["questions"].as_object().unwrap();
        assert_eq!(q["shown_with"]["type"], "choice");
        // Neither tool nor OpenUI's guide is asked about on its own.
        assert!(
            !q.contains_key("tool_0") && !q.contains_key("tool_1") && !q.contains_key("part_1")
        );

        let (c, parts, tools) = decide(
            Some(&shown_with_answer("render_openui")),
            &SHOW_PARTS,
            &SHOW_TOOLS,
            &request(&[]),
        );
        assert_eq!(one_shown(&c), "render_openui");
        assert!(c.built.text.contains("Components."));
        assert!(parts.iter().any(|d| d.name == "OpenUI apps" && d.kept));
        assert_eq!(tools[1].p, Some(0.8));

        let (c, _, _) = decide(
            Some(&shown_with_answer("render_ui")),
            &SHOW_PARTS,
            &SHOW_TOOLS,
            &request(&[]),
        );
        assert_eq!(one_shown(&c), "render_ui");
        assert!(!c.built.text.contains("Components."));

        // No answer, or no word on it: render_ui, without OpenUI's guide.
        let (c, _, _) = decide(None, &SHOW_PARTS, &SHOW_TOOLS, &request(&[]));
        assert_eq!(one_shown(&c), "render_ui");
        assert!(!c.built.text.contains("Components."));
        let (c, _, _) = decide(
            Some(&answer(&[("part_2", 0.9)])),
            &SHOW_PARTS,
            &SHOW_TOOLS,
            &request(&[]),
        );
        assert_eq!(one_shown(&c), "render_ui");
    }

    #[test]
    fn which_tool_shows_the_app_can_be_settled_without_jev() {
        // OpenUI asked for, or on screen.
        let keep = ["render_openui"];
        let r = Request {
            keep: &keep,
            ..request(&[])
        };
        assert!(body("jev", &SHOW_PARTS, &SHOW_TOOLS, &r)["questions"]
            .get("shown_with")
            .is_none());
        let (c, _, _) = decide(
            Some(&shown_with_answer("render_ui")),
            &SHOW_PARTS,
            &SHOW_TOOLS,
            &r,
        );
        assert_eq!(one_shown(&c), "render_openui");
        assert!(c.built.text.contains("Components."));
        let (c, _, _) = decide(None, &SHOW_PARTS, &SHOW_TOOLS, &r);
        assert_eq!(one_shown(&c), "render_openui");

        // An HTML app made earlier: its follow-ups keep render_ui.
        let called = ["render_ui".to_string()];
        let (c, _, _) = decide(
            Some(&shown_with_answer("render_openui")),
            &SHOW_PARTS,
            &SHOW_TOOLS,
            &request(&called),
        );
        assert_eq!(one_shown(&c), "render_ui");

        // render_openui turned off: render_ui, and no question.
        let tools = [SHOW_TOOLS[0], SHOW_TOOLS[2]];
        assert!(body("jev", &SHOW_PARTS, &tools, &request(&[]))["questions"]
            .get("shown_with")
            .is_none());
        let (c, _, _) = decide(
            Some(&shown_with_answer("render_openui")),
            &SHOW_PARTS,
            &tools,
            &request(&[]),
        );
        assert!(c.dropped.is_empty() && !c.built.text.contains("Components."));
    }

    #[test]
    fn openuis_guide_follows_the_tool_the_review_leaves_on() {
        let (c, _, _) = decide(
            Some(&shown_with_answer("render_ui")),
            &SHOW_PARTS,
            &SHOW_TOOLS,
            &request(&[]),
        );
        let built = reshown(&SHOW_PARTS, &c, "render_openui");
        assert!(built.text.contains("Components.") && built.text.contains("Game loops."));
        let (c, _, _) = decide(
            Some(&shown_with_answer("render_openui")),
            &SHOW_PARTS,
            &SHOW_TOOLS,
            &request(&[]),
        );
        let built = reshown(&SHOW_PARTS, &c, "render_ui");
        assert!(!built.text.contains("Components.") && built.text.contains("Game loops."));
    }

    #[test]
    fn the_pool_adds_what_only_scholar_and_openui_have_after_what_it_follows() {
        let ids = |r: &str| blocks::parts_of(blocks::recipe(r).unwrap());
        let block = |p: &Part| p.block.clone().unwrap();
        let pool = pool(ids("compact"), &[ids("scholar"), ids("openui")], &[]);
        let got: Vec<String> = pool.iter().map(block).collect();
        let mut want: Vec<String> = ids("compact").iter().map(block).collect();
        let at = want.iter().position(|b| b == "asking-questions").unwrap() + 1;
        want.insert(at, "citations".into());
        want.insert(at, "openui".into());
        assert_eq!(got, want);
    }

    /// A library in a folder of the test's own, removed when the folder is dropped.
    fn library(name: &str) -> (tempfile::TempDir, Library) {
        let dir = tempfile::Builder::new()
            .prefix(&format!("tinker-compose-{name}-"))
            .tempdir()
            .unwrap();
        let lib = Library::at(dir.path().to_path_buf());
        (dir, lib)
    }

    fn blocks_of(pool: &Pool) -> Vec<String> {
        pool.parts.iter().filter_map(|p| p.block.clone()).collect()
    }

    #[test]
    fn the_pool_does_not_depend_on_the_default_prompt() {
        let (_dir, lib) = library("default");
        let own = lib.create_new("Mine").unwrap();
        lib.save_parts(&own, vec![Part::of("intro"), Part::of("games")])
            .unwrap();
        let before = pool_of(&lib, false);
        assert_eq!(before.id, DEFAULT_ID);
        for id in ["scholar", "openui", "original", own.as_str()] {
            lib.set_default(id).unwrap();
            let after = pool_of(&lib, false);
            assert_eq!(after.id, before.id, "{id}");
            assert_eq!(after.parts, before.parts, "{id}");
            assert_eq!(after.manual, before.manual, "{id}");
        }
    }

    #[test]
    fn the_pool_has_every_prompts_parts_once_but_chat() {
        let (_dir, lib) = library("every");
        let own = lib.create_new("Mine").unwrap();
        let tide = Part::own("## Tide tables\nHigh and low water.\n");
        lib.save_parts(
            &own,
            vec![
                Part::own("You only talk about the sea.\n"),
                tide.clone(),
                Part::own("# Games\nMy own games.\n"),
            ],
        )
        .unwrap();
        let p = pool_of(&lib, false);
        let got = blocks_of(&p);
        assert!(got.contains(&"citations".to_string()) && got.contains(&"openui".to_string()));
        assert!(p.parts.contains(&tide));
        // Not Chat; no second intro (it would always be sent); the first Games
        // is the one kept, and no Original variant of what Compact has.
        assert!(!got.contains(&"chat".to_string()));
        assert_eq!(p.parts[0], Part::of("intro"));
        let text = blocks::join(&p.parts);
        assert!(!text.contains("You only talk") && !text.contains("My own games"));
        assert!(!got.iter().any(|b| b.ends_with("-original")));
        // Without an answer, only the usual prompt.
        let compact = blocks::parts_of(blocks::recipe("compact").unwrap());
        let usual: Vec<Part> = p
            .parts
            .iter()
            .zip(&p.manual)
            .filter(|(_, m)| **m)
            .map(|(p, _)| p.clone())
            .collect();
        assert_eq!(usual, compact);
        let texts: Vec<&str> = p.parts.iter().map(Part::text).collect();
        let r = Request {
            manual: &p.manual,
            ..request(&[])
        };
        let (c, parts_log, _) = decide(None, &texts, &TOOLS, &r);
        assert!(c.built.text.contains("# How to respond"));
        assert!(!c.built.text.contains("High and low water."));
        let tide = parts_log.iter().find(|d| d.name == "Tide tables").unwrap();
        assert!(!tide.kept);
    }

    #[test]
    fn the_pool_is_for_the_screen() {
        let (_dir, lib) = library("screen");
        let one = blocks_of(&pool_of(&lib, false));
        assert!(one.contains(&"windows".to_string()));
        assert!(!one.contains(&"multiple-windows".to_string()));
        let many = pool_of(&lib, true);
        assert_eq!(many.id, MULTIPLE_WINDOWS_ID);
        let many = blocks_of(&many);
        assert!(many.contains(&"multiple-windows".to_string()));
        assert!(
            !many.contains(&"windows".to_string())
                && !many.contains(&"more-than-one-window".to_string())
        );
        assert!(many.contains(&"citations".to_string()) && many.contains(&"openui".to_string()));
    }

    #[test]
    fn an_added_part_does_not_take_in_what_is_inside_the_part_before() {
        let p = |t: &str| Part::own(t);
        let got = pool(
            vec![p("Intro\n"), p("# A\na\n"), p("## B\nb\n"), p("# C\nc\n")],
            &[
                vec![p("# A\na\n"), p("# New\nn\n")],
                vec![p("# First\nf\n")],
            ],
            &[],
        );
        let heads: Vec<String> = got
            .iter()
            .map(|q| guide::head(q.text()).map_or("intro".into(), |s| s.title))
            .collect();
        assert_eq!(heads, ["intro", "First", "A", "B", "New", "C"]);
    }

    #[cfg(feature = "llm")]
    #[test]
    fn the_built_in_prompts_ask_one_question_per_part_and_tool() {
        let specs = crate::tools::specs();
        let tools: Vec<Tool> = specs.iter().map(|s| (s.name, s.description)).collect();
        for r in crate::blocks::recipes() {
            let parts: Vec<&str> = r
                .blocks
                .iter()
                .filter_map(|b| crate::blocks::block(b))
                .collect();
            let b = body("jev", &parts, &tools, &request(&[]));
            let q = b["questions"].as_object().unwrap();
            assert!(q.len() <= tools.len() + parts.len(), "{}", r.id);
            for (k, v) in q {
                let text = v["instructions"].as_str().unwrap();
                assert!(
                    !text.contains("<!--") && text.chars().count() < 600,
                    "{k}: {text}"
                );
            }
        }
    }
}
