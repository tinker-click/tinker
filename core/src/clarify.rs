//! The prompt clarifier: before the prompt coach offers its questions for a
//! first request, TypeSafe's Jev (https://docs.typesafe.ai) is asked two typed
//! questions about it. Is it too vague to build well (a Noul: the chance of
//! yes)? Which of the coach's rules is it (a Choice: the probability of each,
//! and a confidence)? Jev picks ids; the questions people see are the coach's
//! own, translated (`coach::suggest_rule`, `coach::combine`), so a request that
//! could be several kinds of app ("a tracker") gets "What do you mean?" first.
//!
//! The clarifier is optional. The server hands out its login (`GET
//! /v1/clarifier-login`); without one, or whenever Jev fails, is slow or the
//! `Breaker` is open, `Clarifier::suggest` answers with `coach::suggest` as
//! before. The desktop and the mobile apps (through `tinker-ffi`) share it.

use crate::coach::{self, Suggestion};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Told of each question about to be sent to a prompt clarifier: its address,
/// its model, what it is asked for (`coach`, `route`, `tools`, `library`,
/// `prompt`) and the body as sent. The desktop keeps it in the privacy log.
type OnSent = Box<dyn Fn(&str, &str, &str, &Value) + Send + Sync>;
static ON_SENT: OnceLock<OnSent> = OnceLock::new();

/// Set what is told of each question sent (once; later calls are ignored).
pub fn on_sent(f: impl Fn(&str, &str, &str, &Value) + Send + Sync + 'static) {
    let _ = ON_SENT.set(Box::new(f));
}

/// Where to ask and with what: from the server, kept in memory only, or (on the
/// desktop) set up on the computer. Any provider that answers as Jev does.
#[derive(Clone, Serialize, Deserialize)]
pub struct Login {
    pub endpoint: String,
    pub api_key: String,
    pub model: String,
}

impl std::fmt::Debug for Login {
    // Never print the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Login({} / {})", self.endpoint, self.model)
    }
}

/// Below this chance that the request is too vague, it gets no questions.
const GENERIC: f64 = 0.6;
/// A kind of app with less probability than this is not offered.
const LIKELY: f64 = 0.15;
/// At most this many kinds are offered in "What do you mean?".
const MOST: usize = 4;
/// From this confidence on, Jev's kind is taken without asking which.
const SURE: f64 = 0.7;

/// The `kind` choice for a request that is not for an app at all.
const NOT_AN_APP: &str = "none";

/// Below this confidence, Jev's route is not taken: the request gets the
/// usual system prompt (`Route::App`).
const ROUTE_SURE: f64 = 0.5;

/// Which system prompt a request is answered with, as Jev sees it (the
/// `route` question). Every request from the message box is answered with an
/// app: there is no route to the Chat prompt, which only File > Ask a
/// question uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Route {
    /// An answer or app that must cite its sources: the Scholar prompt.
    Scholar,
    /// An app built from ready-made parts (a form, a list): the OpenUI prompt.
    Form,
    /// Any other app: the prompt in use.
    App,
}

impl Route {
    const ALL: [Route; 3] = [Route::Scholar, Route::Form, Route::App];

    fn id(self) -> &'static str {
        match self {
            Route::Scholar => "scholar",
            Route::Form => "form",
            Route::App => "app",
        }
    }

    /// What the route is, as Jev is told.
    fn about(self) -> &'static str {
        match self {
            Route::Scholar => "Something whose answer must cite its sources: research on a topic, a report or summary of facts found elsewhere, news and current events, history, science, health, law or statistics, or an app built on such facts. Not a document written from what the person tells, such as meeting minutes",
            Route::Form => "An app that is mostly a simple form or list: fields to fill in, a tracker, a checklist, a table of entries, a survey, a settings page or a plain dashboard of numbers",
            Route::App => "Any other app: one with its own drawing, animation or behaviour, such as a game, a timer, a drawing tool, a simulation or a tool with custom logic, or a document to write from what the person gives, such as meeting minutes, a letter or a report",
        }
    }
}

/// A conversation's routing. Jev picks the system prompt for its first
/// request; from then on (or when it could not be asked) the choice stays for
/// the conversation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Routing {
    #[default]
    Unasked,
    Settled,
}

/// What decides a request's system prompt before Jev is asked.
#[derive(Clone, Copy, Debug, Default)]
pub struct Decided {
    /// A statistics report.
    pub stats: bool,
    /// Scholar asked for with `/scholar`, or kept from earlier in the conversation.
    pub scholar: bool,
    /// OpenUI asked for with `/open-ui`, or kept from earlier in the conversation.
    pub openui: bool,
    /// An OpenUI app is on screen: its refinements keep the OpenUI prompt.
    pub openui_on_screen: bool,
}

#[cfg(feature = "llm")]
impl Decided {
    /// Why Jev is not asked, if something else decides.
    fn why(self) -> Option<&'static str> {
        if self.stats {
            Some("a /stats report")
        } else if self.scholar {
            Some("Scholar, asked for with /scholar or kept for the conversation")
        } else if self.openui {
            Some("OpenUI, asked for with /open-ui or kept for the conversation")
        } else if self.openui_on_screen {
            Some("an OpenUI app is on screen")
        } else {
            None
        }
    }
}

impl Routing {
    /// Whether to ask Jev which prompt this request gets: the conversation's
    /// first request.
    pub fn asks(self, first: bool) -> bool {
        first && self == Routing::Unasked
    }

    /// After asking (`route`: Jev's pick, `None` when it could not say): the
    /// conversation's routing from now on (settled either way), and this
    /// request's route.
    pub fn after(route: Option<Route>) -> (Routing, Option<Route>) {
        (Routing::Settled, route)
    }
}

/// Pick a request's system prompt: ask the prompt clarifier when the
/// conversation's `routing` calls for it (`Routing::asks`) and nothing else
/// `decided`. Returns the conversation's routing from now on and this
/// request's route (`None`: the usual choice). The decision and why goes to
/// the trace (the debug feed's `routing` event); the desktop and the mobile
/// apps share it.
#[cfg(feature = "llm")]
#[allow(clippy::too_many_arguments)]
pub async fn pick(
    clarifier: Option<&Clarifier>,
    http: &reqwest::Client,
    routing: Routing,
    first: bool,
    decided: Decided,
    request: &str,
    lang: &str,
    wait: Duration,
) -> (Routing, Option<Route>) {
    let skip = decided
        .why()
        .or(match routing {
            Routing::Settled => Some("settled earlier in the conversation"),
            Routing::Unasked if !first => Some("not the conversation's first request"),
            _ => None,
        })
        .or_else(|| clarifier.is_none().then_some("no prompt clarifier"));
    let (now, used, jev, why) = match (skip, clarifier) {
        (None, Some(c)) => {
            let jev = c.route(http, request, lang, wait).await;
            let (now, used) = Routing::after(jev);
            let why = match jev {
                None => "the prompt clarifier gave no route (see its clarifier event): the usual prompt from now on",
                Some(_) => "the prompt clarifier picked it; it stays for the conversation",
            };
            (now, used, jev, why)
        }
        (why, _) => (
            Routing::Settled,
            None,
            None,
            why.unwrap_or("no prompt clarifier"),
        ),
    };
    crate::trace::log(
        "routing",
        json!({ "request": request, "asked": skip.is_none(), "why": why, "jev": jev,
            "route": used, "was": routing, "now": now }),
    );
    (now, used)
}

/// The tools a conversation already called: they stay offered (`pick_tools`).
#[cfg(feature = "llm")]
pub fn called_tools(history: &[crate::llm::Message]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for m in history {
        for b in &m.content {
            if let crate::llm::Block::ToolUse { name, .. } = b {
                if !out.contains(name) {
                    out.push(name.clone());
                }
            }
        }
    }
    out
}

/// Add the tools a request was offered to those its conversation was offered
/// so far (`all`), each once, in the order first offered. They stay offered
/// for the rest of the conversation (`stays_offered`): the tools come first in
/// what a provider caches, so a set that changed from one request to the next
/// sent the tools, the system prompt and the whole history again uncached.
pub fn remember_offered<S: AsRef<str>>(all: &mut Vec<String>, offered: &[S]) {
    for t in offered {
        let t = t.as_ref();
        if !all.iter().any(|a| a == t) {
            all.push(t.to_string());
        }
    }
}

/// The tools a conversation was offered so far (`remember_offered`) that a
/// new request keeps whatever the prompt clarifier says: all but the tools
/// that show the app, which follow their own rules (`tools::one_to_show`,
/// `compose`).
#[cfg(feature = "llm")]
pub fn stays_offered(all: &[String]) -> Vec<String> {
    all.iter()
        .filter(|t| !crate::tools::SHOW_APP.contains(&t.as_str()))
        .cloned()
        .collect()
}

/// Which of the `offered` tools a request should not get: ask the prompt
/// clarifier which tool sections it needs (every request, but a `/stats`
/// report, which gets no tools anyway). Tools the
/// conversation already `called` stay. The decision and why goes to the trace
/// (the debug feed's `tools` event); the desktop and the mobile apps share it.
#[cfg(feature = "llm")]
#[allow(clippy::too_many_arguments)]
pub async fn pick_tools(
    clarifier: Option<&Clarifier>,
    http: &reqwest::Client,
    offered: &[&str],
    called: &[String],
    request: &str,
    lang: &str,
    wait: Duration,
) -> Vec<String> {
    pick_tools_said(clarifier, http, offered, called, request, lang, wait)
        .await
        .0
}

/// `pick_tools`, with what the prompt clarifier said of each offered tool
/// (`tools_said`), for the `/model-tools` review.
#[cfg(feature = "llm")]
#[allow(clippy::too_many_arguments)]
pub async fn pick_tools_said(
    clarifier: Option<&Clarifier>,
    http: &reqwest::Client,
    offered: &[&str],
    called: &[String],
    request: &str,
    lang: &str,
    wait: Duration,
) -> (Vec<String>, Vec<(String, Said)>) {
    let (needs, why) = match clarifier {
        None => (None, "no prompt clarifier: every tool is offered"),
        Some(c) => match c.needs(http, request, lang, wait).await {
            None => (
                None,
                "the prompt clarifier gave no answer about the tools (see its clarifier event): every tool is offered",
            ),
            Some(n) => (Some(n), "the prompt clarifier's view: the tools of the sections it rules out are not offered"),
        },
    };
    let unneeded = needs.as_ref().map(unneeded_of);
    let dropped = unneeded
        .as_deref()
        .map(|u| tools_to_drop(u, offered, called))
        .unwrap_or_default();
    let said = tools_said(needs.as_ref(), offered, called, &dropped);
    // The sections the offered tools belong to, and what Jev said of each.
    let sections: Vec<Value> = tool_sections()
        .iter()
        .filter(|s| offered.iter().any(|t| s.covers(t)))
        .map(|s| {
            let needed = unneeded.as_ref().map(|u| !u.contains(&s.id));
            json!({ "id": s.id, "title": s.title, "needed": needed })
        })
        .collect();
    crate::trace::log(
        "tools",
        json!({ "request": request, "asked": clarifier.is_some(), "why": why,
            "sections": sections, "dropped": dropped, "kept_called": called,
            "offered": offered.len() - dropped.len() }),
    );
    (dropped, said)
}

/// Note in the trace (the debug feed's `coach` event) where a first request's
/// coach questions came from: Jev's view (`jev`), the coach's own rules, and
/// why (`why`), and what they are.
pub fn trace_coach(request: &str, from: &str, why: &str, s: &Option<Suggestion>) {
    crate::trace::log(
        "coach",
        json!({ "request": request, "from": from, "why": why,
            "rule": s.as_ref().map(|s| s.rule.clone()),
            "questions": s.as_ref().map_or(0, |s| s.questions.len()) }),
    );
}

/// Jev's route for the request, from its answer.
pub fn route(answer: &Answer) -> Option<Route> {
    let Some(Typed::Choice {
        choice, confidence, ..
    }) = answer.answers.get("route")
    else {
        return None;
    };
    let r = Route::ALL.into_iter().find(|r| r.id() == choice)?;
    Some(if *confidence >= ROUTE_SURE {
        r
    } else {
        Route::App
    })
}

/// The body of the request to `POST /v1/systemone`: the request as typed (in
/// any language) and the questions: how vague it is, which coach rule it is
/// (listing them all), and which system prompt answers it.
pub fn body(model: &str, request: &str, lang: &str) -> Value {
    let mut kinds: serde_json::Map<String, Value> = coach::rules()
        .into_iter()
        .map(|(id, about)| (id.to_string(), Value::String(about)))
        .collect();
    kinds.insert(
        NOT_AN_APP.into(),
        "Not a request for an app: a question, a chat, a web page to open".into(),
    );
    let routes: serde_json::Map<String, Value> = Route::ALL
        .into_iter()
        .map(|r| (r.id().to_string(), Value::String(r.about().into())))
        .collect();
    let mut out = json!({
        "model": model,
        "state": {
            "request": request.trim(),
            "language": lang,
            "situation": "A request a person types to an assistant that builds small apps on screen, or answers in words.",
        },
        "questions": {
            "generic": {
                "type": "noul",
                "instructions": "Does the request leave out what the app should do, so that whoever builds it would have to guess?",
                "criteria": {
                    "true": "It only names a kind of app, or is vague about what it is for",
                    "false": "It says what the app does and the details that matter, or it is not a request for an app",
                },
            },
            "kind": {
                "type": "choice",
                "instructions": "Which kind of app is the person asking for?",
                "criteria": kinds,
            },
            "route": {
                "type": "choice",
                "instructions": "How should the assistant answer this request?",
                "criteria": routes,
            },
        },
    });
    let questions = out["questions"].as_object_mut().expect("questions");
    for s in tool_sections() {
        questions.insert(
            s.question(),
            json!({
                "type": "noul",
                "instructions": format!(
                    "Would answering this request, or the app it asks for, need to use these tools of the assistant? {} ({}): {} A request that only talks about the assistant, its instructions or its system prompt does not need them.",
                    s.title,
                    s.tools.join(", "),
                    s.about
                ),
            }),
        );
    }
    out
}

/// From this chance that a saved app does what a request asks, it fits.
const FITS: f64 = 0.5;

/// The body of the request that asks Jev which saved apps already do what
/// `request` asks. `apps`: each one's title and the requests it was built from.
pub fn fits_body(model: &str, request: &str, lang: &str, apps: &[(&str, &str)]) -> Value {
    let questions: serde_json::Map<String, Value> = apps
        .iter()
        .enumerate()
        .map(|(i, (title, built_for))| {
            (
                format!("fits_{i}"),
                json!({
                    "type": "noul",
                    "instructions": format!(
                        "Does this saved app already do what the request asks? Different wording is fine; a different purpose or a missing feature the request requires is not. \"{title}\", built for: {}",
                        clip(built_for, 400)
                    ),
                }),
            )
        })
        .collect();
    json!({
        "model": model,
        "state": {
            "request": request.trim(),
            "language": lang,
            "situation": "A request a person types to an assistant that builds small apps on screen, and apps that person saved earlier.",
        },
        "questions": questions,
    })
}

/// Which of `count` saved apps Jev says fit, by position; `None` when its
/// answer says nothing about any of them.
pub fn fitting(answer: &Answer, count: usize) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    let mut said = false;
    for i in 0..count {
        if let Some(Typed::Noul { noul }) = answer.answers.get(&format!("fits_{i}")) {
            said = true;
            if *noul >= FITS {
                out.push(i);
            }
        }
    }
    said.then_some(out)
}

fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

/// Below this chance that a request needs a tool section, its tools are not
/// offered: only what Jev clearly rules out is left out.
const UNNEEDED: f64 = 0.2;

/// A section of the built-in prompts about some tools (its comment names
/// them, `guide::Marker::tools`): Jev is asked whether a request needs it,
/// and the tools of the sections it does not need are not offered.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSection {
    /// The block it comes from (`core/prompts/blocks/<id>.md`).
    pub id: String,
    pub title: String,
    /// What it is about, for Jev: the start of its text.
    pub about: String,
    /// Its tools, as the comment names them (`email_*`).
    pub tools: Vec<String>,
}

impl ToolSection {
    /// Its question's name in the Jev request.
    fn question(&self) -> String {
        format!("needs_{}", self.id.replace('-', "_"))
    }

    pub fn covers(&self, tool: &str) -> bool {
        self.tools.iter().any(|p| match p.strip_suffix('*') {
            Some(prefix) => tool.starts_with(prefix),
            None => tool == p,
        })
    }
}

/// The tool sections of the built-in prompts, one per set of tools (the
/// first block in the default prompt's order), but Scholar's citations and
/// the OpenUI guide: when Scholar or OpenUI is the prompt, its tool is needed.
pub fn tool_sections() -> &'static [ToolSection] {
    static SECTIONS: std::sync::OnceLock<Vec<ToolSection>> = std::sync::OnceLock::new();
    SECTIONS.get_or_init(|| {
        let mut out: Vec<ToolSection> = Vec::new();
        for b in crate::blocks::catalog() {
            if b.id.ends_with("-original") || b.id == "citations" || b.id == "openui" {
                continue;
            }
            let Some(section) = crate::guide::sections(b.text).into_iter().next() else {
                continue;
            };
            let Some(marker) = section.marker.filter(|m| !m.tools.is_empty()) else {
                continue;
            };
            if out.iter().any(|s| s.tools == marker.tools) {
                continue;
            }
            out.push(ToolSection {
                id: b.id.clone(),
                title: section.title.replace('`', ""),
                about: opening(b.text),
                tools: marker.tools,
            });
        }
        out
    })
}

/// The first paragraph of a block after its heading and comment, in at most
/// 300 characters.
pub(crate) fn opening(text: &str) -> String {
    let mut para = String::new();
    for line in text.lines().skip(1) {
        let line = line.trim();
        if line.starts_with("<!--") || (line.is_empty() && para.is_empty()) {
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            break;
        }
        if !para.is_empty() {
            para.push(' ');
        }
        para.push_str(line);
    }
    let para = para.replace('`', "");
    match para.char_indices().nth(300) {
        Some((at, _)) => format!("{}…", &para[..at]),
        None => para,
    }
}

/// The tool sections Jev says a request does not need (their ids); `None`
/// when its answer does not say.
pub fn unneeded(answer: &Answer) -> Option<Vec<String>> {
    needs(answer).as_ref().map(unneeded_of)
}

/// Jev's chance that a request needs each tool section it answered about (by
/// id); `None` when its answer says nothing of them.
pub fn needs(answer: &Answer) -> Option<HashMap<String, f64>> {
    let out: HashMap<String, f64> = tool_sections()
        .iter()
        .filter_map(|s| match answer.answers.get(&s.question()) {
            Some(Typed::Noul { noul }) => Some((s.id.clone(), *noul)),
            _ => None,
        })
        .collect();
    (!out.is_empty()).then_some(out)
}

/// The sections of `needs` a request does not need, in the sections' order.
fn unneeded_of(needs: &HashMap<String, f64>) -> Vec<String> {
    tool_sections()
        .iter()
        .filter(|s| needs.get(&s.id).is_some_and(|p| *p < UNNEEDED))
        .map(|s| s.id.clone())
        .collect()
}

/// What the prompt clarifier said of one tool or part, for the reviews
/// (`/model-tools`, `/prompt-select-system`): its chance that the request
/// needs it, when it was asked, and what was decided (`note`): `needed`,
/// `not_needed`, `silent` (asked, but it did not say), `unanswered` (no
/// answer, or no prompt clarifier), `used` (already used in the
/// conversation), `kept` (asked for, or needed by the app on screen),
/// `always`, `shows` (the tool that shows the app), `other_shows` (the other
/// tool shows it), `inside` (inside a part left out), `windows` (only with
/// more than one window), `no_tools` (none of its tools is offered), `guide`
/// (the guide to the tool that shows the app).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Said {
    pub p: Option<f64>,
    pub note: &'static str,
}

/// What Jev said of each `offered` tool in the manual mode, from its chance
/// for each tool section (`needs`): a tool's chance is its likeliest
/// section's, and a tool no section is about is always offered.
pub fn tools_said(
    needs: Option<&HashMap<String, f64>>,
    offered: &[&str],
    called: &[String],
    dropped: &[String],
) -> Vec<(String, Said)> {
    offered
        .iter()
        .map(|t| {
            let about: Vec<&ToolSection> = tool_sections().iter().filter(|s| s.covers(t)).collect();
            let p = needs.and_then(|n| {
                about
                    .iter()
                    .filter_map(|s| n.get(&s.id).copied())
                    .reduce(f64::max)
            });
            let note = if called.iter().any(|c| c == t) {
                "used"
            } else if about.is_empty() {
                "always"
            } else if needs.is_none() {
                "unanswered"
            } else if p.is_none() {
                "silent"
            } else if dropped.iter().any(|d| d == t) {
                "not_needed"
            } else {
                "needed"
            };
            (t.to_string(), Said { p, note })
        })
        .collect()
}

/// The offered tools not to offer, given the tool sections a request does
/// not need: those every section about them rules out, unless the
/// conversation already `called` them.
pub fn tools_to_drop(unneeded: &[String], offered: &[&str], called: &[String]) -> Vec<String> {
    offered
        .iter()
        .filter(|t| !called.iter().any(|c| c == *t))
        .filter(|t| {
            let about: Vec<&ToolSection> = tool_sections().iter().filter(|s| s.covers(t)).collect();
            !about.is_empty() && about.iter().all(|s| unneeded.contains(&s.id))
        })
        .map(|t| t.to_string())
        .collect()
}

/// Jev's answer (`answers` of the response), and the model that gave it.
#[derive(Debug, Clone, Deserialize)]
pub struct Answer {
    #[serde(default)]
    pub model: String,
    pub answers: HashMap<String, Typed>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Typed {
    Noul {
        noul: f64,
    },
    Choice {
        choice: String,
        #[serde(default)]
        confidence: f64,
        #[serde(default)]
        probabilities: HashMap<String, f64>,
    },
    /// A kind of answer this app does not ask for.
    #[serde(other)]
    Other,
}

/// What Jev's answer means for `request`: `Some(None)` when the request needs
/// no questions (it is detailed enough, or not for an app); `Some(Some(_))`
/// with its questions; `None` when the answer is unusable and the caller
/// should fall back to the coach.
pub fn suggestion(answer: &Answer, request: &str, lang: &str) -> Option<Option<Suggestion>> {
    let Some(Typed::Noul { noul: generic }) = answer.answers.get("generic") else {
        return None;
    };
    let Some(Typed::Choice {
        choice,
        confidence,
        probabilities,
    }) = answer.answers.get("kind")
    else {
        return None;
    };
    if choice == NOT_AN_APP || *generic < GENERIC {
        return Some(None);
    }
    if *confidence >= SURE {
        return coach::suggest_rule(choice, request, lang).map(Some);
    }
    let mut likely: Vec<(&str, f64)> = probabilities
        .iter()
        .filter(|(id, p)| **p >= LIKELY && *id != NOT_AN_APP && *id != coach::GENERAL)
        .map(|(id, p)| (id.as_str(), *p))
        .collect();
    likely.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
    likely.truncate(MOST);
    let ids: Vec<&str> = likely.iter().map(|(id, _)| *id).collect();
    if let Some(s) = coach::combine(&ids, request, lang) {
        return Some(Some(s));
    }
    // One kind is likely (or none is): its questions, else the general ones.
    let one = ids
        .iter()
        .copied()
        .find(|id| coach::suggest_rule(id, request, lang).is_some())
        .unwrap_or(coach::GENERAL);
    coach::suggest_rule(one, request, lang).map(Some)
}

/// Why asking Jev did not work, as far as the caller needs to know.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// The deadline passed.
    Slow,
    /// No connection, a server error, or an answer that cannot be read.
    Failed(String),
    /// Too many requests (429) or TypeSafe is overloaded (529).
    Busy,
    /// The key is refused, or the account cannot pay (401, 402, 403): no use
    /// asking again with this login.
    Account(String),
    /// TypeSafe refused the request itself (400, 413, 422): a bug here.
    Rejected(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Slow => write!(f, "no answer in time"),
            Failure::Failed(e) => write!(f, "failed: {e}"),
            Failure::Busy => write!(f, "busy (rate limited or overloaded)"),
            Failure::Account(e) => write!(f, "the account is refused: {e}"),
            Failure::Rejected(e) => write!(f, "the request was rejected: {e}"),
        }
    }
}

/// The failure an HTTP status means; `body` is what came with it.
pub fn failure(status: u16, body: &str) -> Failure {
    let said = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v["detail"]["message"]
                .as_str()
                .or_else(|| v["detail"].as_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| body.chars().take(300).collect());
    let said = format!("{status}: {}", said.trim());
    match status {
        401..=403 => Failure::Account(said),
        429 | 529 => Failure::Busy,
        400 | 413 | 415 | 422 => Failure::Rejected(said),
        _ => Failure::Failed(said),
    }
}

/// Where Jev's questions go.
pub fn url(login: &Login) -> String {
    format!("{}/v1/systemone", login.endpoint.trim_end_matches('/'))
}

/// Send Jev `body` (from `body`), giving up after `wait`: its answer as sent
/// (JSON), to read as an `Answer`.
#[cfg(feature = "llm")]
pub async fn ask(
    http: &reqwest::Client,
    login: &Login,
    body: &Value,
    wait: Duration,
) -> Result<Value, Failure> {
    let sent = http
        .post(url(login))
        .bearer_auth(&login.api_key)
        .json(body)
        .timeout(wait)
        .send()
        .await;
    let response = match sent {
        Ok(r) => r,
        Err(e) if e.is_timeout() => return Err(Failure::Slow),
        Err(e) => return Err(Failure::Failed(e.to_string())),
    };
    let status = response.status().as_u16();
    let text = match response.text().await {
        Ok(t) => t,
        Err(e) if e.is_timeout() => return Err(Failure::Slow),
        Err(e) => return Err(Failure::Failed(e.to_string())),
    };
    if status != 200 {
        return Err(failure(status, &text));
    }
    serde_json::from_str::<Value>(&text)
        .map_err(|e| Failure::Failed(format!("unreadable answer: {e}")))
}

/// One question for a login being set up: enough to tell a wrong address, key or
/// model from a working one.
pub fn check_body(model: &str) -> Value {
    json!({
        "model": model,
        "state": { "request": "a timer", "language": "en" },
        "questions": {
            "check": {
                "type": "noul",
                "instructions": "Is this a request for an app?",
            },
        },
    })
}

/// Whether what came back answers `check_body`: a page from something that is
/// not this API may be JSON with a 200 too.
pub fn check_answered(answer: &Value) -> bool {
    answer["answers"]["check"]["noul"].is_number()
}

/// Ask a login being set up `check_body`.
#[cfg(feature = "llm")]
pub async fn check(http: &reqwest::Client, login: &Login, wait: Duration) -> Result<(), Failure> {
    let answer = ask(http, login, &check_body(&login.model), wait).await?;
    if check_answered(&answer) {
        Ok(())
    } else {
        Err(Failure::Failed(format!(
            "{} did not answer as the API expects",
            url(login)
        )))
    }
}

/// A login with its breaker and the last answer: what the apps keep while it
/// is in use.
#[cfg(feature = "llm")]
pub struct Clarifier {
    login: Login,
    breaker: Breaker,
    /// The last request Jev answered and what came of it, so asking again
    /// about the same text (the send gate after the ✎ row, the route of a
    /// request the coach just asked about) costs nothing.
    last: Mutex<Option<Known>>,
}

/// What Jev said about one request.
#[cfg(feature = "llm")]
#[derive(Clone)]
struct Known {
    request: String,
    lang: String,
    /// The coach's questions as Jev sees them: `None` when its answer did not
    /// say (the coach's own rules then), `Some(None)` for no questions.
    suggestion: Option<Option<Suggestion>>,
    route: Option<Route>,
    /// Its chance that the request needs each tool section (`needs`).
    needs: Option<HashMap<String, f64>>,
}

#[cfg(feature = "llm")]
impl Clarifier {
    pub fn new(login: Login) -> Self {
        Self {
            login,
            breaker: Breaker::default(),
            last: Mutex::new(None),
        }
    }

    /// The model Jev requests name.
    pub fn model(&self) -> &str {
        &self.login.model
    }

    /// Where it is asked (its base URL).
    pub fn endpoint(&self) -> &str {
        &self.login.endpoint
    }

    fn remembered(&self, request: &str, lang: &str) -> Option<Known> {
        let last = self.last.lock().unwrap();
        last.as_ref()
            .filter(|k| k.request == request && k.lang == lang)
            .cloned()
    }

    /// What Jev said about `request` the last time it was asked, if it was the
    /// last request asked about: `Some(None)` for no questions.
    pub fn known(&self, request: &str, lang: &str) -> Option<Option<Suggestion>> {
        self.remembered(request, lang)?.suggestion
    }

    /// The coach's questions for a first request: Jev's view when it answers
    /// within `wait`, else the coach's own rules.
    pub async fn suggest(
        &self,
        http: &reqwest::Client,
        request: &str,
        lang: &str,
        wait: Duration,
    ) -> Option<Suggestion> {
        let (from, why, s) = match self.consult(http, request, lang, wait, "coach").await {
            Some(Known {
                suggestion: Some(s),
                ..
            }) => ("jev", "the prompt clarifier's view", s),
            Some(_) => (
                "coach",
                "the prompt clarifier's answer did not say which kind of app",
                coach::suggest(request, lang),
            ),
            None => (
                "coach",
                "the prompt clarifier did not answer (see its clarifier event)",
                coach::suggest(request, lang),
            ),
        };
        trace_coach(request, from, why, &s);
        s
    }

    /// Which system prompt `request` gets, as Jev sees it within `wait`;
    /// `None` when it could not say (the usual prompt then).
    pub async fn route(
        &self,
        http: &reqwest::Client,
        request: &str,
        lang: &str,
        wait: Duration,
    ) -> Option<Route> {
        self.consult(http, request, lang, wait, "route")
            .await?
            .route
    }

    /// The tool sections `request` does not need, as Jev sees it within
    /// `wait`; `None` when it could not say (every tool is offered then).
    pub async fn unneeded(
        &self,
        http: &reqwest::Client,
        request: &str,
        lang: &str,
        wait: Duration,
    ) -> Option<Vec<String>> {
        self.needs(http, request, lang, wait)
            .await
            .as_ref()
            .map(unneeded_of)
    }

    /// Its chance that `request` needs each tool section, as Jev sees it
    /// within `wait`; `None` when it could not say.
    pub async fn needs(
        &self,
        http: &reqwest::Client,
        request: &str,
        lang: &str,
        wait: Duration,
    ) -> Option<HashMap<String, f64>> {
        self.consult(http, request, lang, wait, "tools")
            .await?
            .needs
    }

    /// Which of the saved `apps` (title, the requests it was built from) already
    /// do what `request` asks, by position, as Jev sees it within `wait`; `None`
    /// when it could not say.
    pub async fn fitting(
        &self,
        http: &reqwest::Client,
        request: &str,
        lang: &str,
        apps: &[(&str, &str)],
        wait: Duration,
    ) -> Option<Vec<usize>> {
        let sent = fits_body(&self.login.model, request, lang, apps);
        self.answer(http, request, lang, "library", sent, wait, |a, traced| {
            let fit = fitting(a, apps.len());
            traced["fits"] = json!(fit);
            fit
        })
        .await?
    }

    /// Ask Jev about `request`, or remember what it said. What happened goes
    /// to the trace (the debug feed: the request, what was sent and what came
    /// back, never the key; `asking` says what for), and failures worth
    /// knowing about are reported.
    async fn consult(
        &self,
        http: &reqwest::Client,
        request: &str,
        lang: &str,
        wait: Duration,
        asking: &str,
    ) -> Option<Known> {
        if let Some(k) = self.remembered(request, lang) {
            crate::trace::log(
                "clarifier",
                json!({ "request": request, "lang": lang, "for": asking, "path": "remembered",
                    "model": self.login.model, "route": k.route,
                    "rule": k.suggestion.as_ref().map(|s| s.as_ref().map(|s| s.rule.clone())) }),
            );
            return Some(k);
        }
        let sent = body(&self.login.model, request, lang);
        let known = self
            .answer(http, request, lang, asking, sent, wait, |a, traced| {
                let known = Known {
                    request: request.into(),
                    lang: lang.into(),
                    suggestion: suggestion(a, request, lang),
                    route: route(a),
                    needs: needs(a),
                };
                traced["rule"] = known
                    .suggestion
                    .as_ref()
                    .map(|s| s.as_ref().map(|s| s.rule.clone()))
                    .into();
                traced["route"] = json!(known.route);
                traced["unneeded"] = json!(known.needs.as_ref().map(unneeded_of));
                known
            })
            .await?;
        *self.last.lock().unwrap() = Some(known.clone());
        Some(known)
    }

    /// Send Jev `sent`, a request about `request` (`asking` says what for),
    /// unless the breaker is open, giving up after `wait`. What happened goes
    /// to the trace (the debug feed's `clarifier` event: what was sent and
    /// what came back, never the key), with what `read` makes of the answer
    /// (it adds its own fields to the event); failures worth knowing about
    /// are reported. `None` when there is no answer to read.
    #[allow(clippy::too_many_arguments)]
    pub async fn answer<T>(
        &self,
        http: &reqwest::Client,
        request: &str,
        lang: &str,
        asking: &str,
        sent: Value,
        wait: Duration,
        read: impl FnOnce(&Answer, &mut Value) -> T,
    ) -> Option<T> {
        let mut traced = json!({ "request": request, "lang": lang, "for": asking,
            "url": url(&self.login), "model": self.login.model });
        if self.breaker.open() {
            traced["path"] = "fallback".into();
            traced["why"] = "not asked: the breaker is open after failures".into();
            crate::trace::log("clarifier", traced);
            return None;
        }
        if let Some(f) = ON_SENT.get() {
            f(&self.login.endpoint, &self.login.model, asking, &sent);
        }
        let started = Instant::now();
        let asked = ask(http, &self.login, &sent, wait).await;
        traced["sent"] = sent;
        traced["ms"] = (started.elapsed().as_millis() as u64).into();
        let failure = match asked {
            Ok(raw) => {
                let answer = serde_json::from_value::<Answer>(raw.clone());
                traced["answer"] = raw;
                match answer {
                    Ok(a) => {
                        self.breaker.note(Ok(()));
                        traced["path"] = "jev".into();
                        traced["model"] = a.model.clone().into();
                        let out = read(&a, &mut traced);
                        crate::trace::log("clarifier", traced);
                        return Some(out);
                    }
                    Err(e) => Failure::Failed(format!("unreadable answer: {e}")),
                }
            }
            Err(f) => f,
        };
        traced["path"] = "fallback".into();
        traced["why"] = failure.to_string().into();
        crate::trace::log("clarifier", traced);
        if self.breaker.note(Err(&failure)) {
            crate::trace::report(
                "clarifier",
                &format!("The prompt clarifier ({}) {failure}", self.login.model),
                "",
            );
        }
        None
    }
}

/// When not to ask Jev for a while, after failures; one per login (a new
/// login starts a new one). It never blocks: `open` only says whether to skip.
#[derive(Default)]
pub struct Breaker(Mutex<BreakerState>);

#[derive(Default)]
struct BreakerState {
    /// Closed until then.
    until: Option<Instant>,
    /// For good: the account was refused.
    dead: bool,
    /// Failures in a row (not counting `Busy`).
    failures: u32,
    /// `Busy` in a row: each waits longer.
    busy: u32,
}

/// After this many failures in a row, wait `PAUSE`.
const FAILURES: u32 = 3;
const PAUSE: Duration = Duration::from_secs(5 * 60);
/// After a rejected request: our request is wrong, so wait long.
const REJECTED_PAUSE: Duration = Duration::from_secs(15 * 60);
/// After `Busy`: one, then five, then fifteen minutes.
const BUSY_PAUSES: [Duration; 3] = [
    Duration::from_secs(60),
    Duration::from_secs(5 * 60),
    Duration::from_secs(15 * 60),
];

impl Breaker {
    /// Jev is not to be asked now.
    pub fn open(&self) -> bool {
        let s = self.0.lock().unwrap();
        s.dead || s.until.is_some_and(|t| Instant::now() < t)
    }

    /// Note how asking went. True when this failure is worth an error report:
    /// the first time the account is refused or a request is rejected, and
    /// when Jev has been busy for so long that the account may be out of quota.
    pub fn note(&self, outcome: Result<(), &Failure>) -> bool {
        let mut s = self.0.lock().unwrap();
        let now = Instant::now();
        match outcome {
            Ok(()) => {
                *s = BreakerState::default();
                false
            }
            Err(Failure::Account(_)) => {
                let first = !s.dead;
                s.dead = true;
                first
            }
            Err(Failure::Rejected(_)) => {
                s.until = Some(now + REJECTED_PAUSE);
                true
            }
            Err(Failure::Busy) => {
                let pause = BUSY_PAUSES[(s.busy as usize).min(BUSY_PAUSES.len() - 1)];
                s.busy += 1;
                s.until = Some(now + pause);
                s.busy == BUSY_PAUSES.len() as u32 + 1
            }
            Err(Failure::Slow | Failure::Failed(_)) => {
                s.failures += 1;
                if s.failures >= FAILURES {
                    s.failures = 0;
                    s.until = Some(now + PAUSE);
                }
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "llm")]
    #[test]
    fn the_offered_tools_only_grow_and_the_shown_one_follows_its_rules() {
        let mut all = Vec::new();
        super::remember_offered(&mut all, &["render_ui", "email_list"]);
        super::remember_offered(&mut all, &["email_list", "sqlite_query"]);
        assert_eq!(all, ["render_ui", "email_list", "sqlite_query"]);
        assert_eq!(super::stays_offered(&all), ["email_list", "sqlite_query"]);
    }

    use super::*;

    fn answer(generic: f64, choice: &str, confidence: f64, p: &[(&str, f64)]) -> Answer {
        serde_json::from_value(json!({
            "model": "jev-1.13.0",
            "answers": {
                "generic": { "type": "noul", "noul": generic },
                "kind": { "type": "choice", "choice": choice, "confidence": confidence,
                          "probabilities": p.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<serde_json::Map<_, _>>() },
            },
            "usage": { "input_tokens": 900, "output_tokens": 2 },
        }))
        .unwrap()
    }

    #[test]
    fn the_body_lists_every_rule_and_a_way_out() {
        let b = body("jev-latest", "  a tracker ", "en");
        assert_eq!(b["model"], "jev-latest");
        assert_eq!(b["state"]["request"], "a tracker");
        assert_eq!(b["questions"]["generic"]["type"], "noul");
        let kinds = b["questions"]["kind"]["criteria"].as_object().unwrap();
        assert_eq!(kinds.len(), coach::rules().len() + 1);
        assert!(kinds.contains_key("habit") && kinds.contains_key(NOT_AN_APP));
        assert!(kinds.len() <= 255, "a Choice takes at most 255 options");
        assert!(kinds.values().all(|v| !v.as_str().unwrap().is_empty()));
    }

    #[test]
    fn the_tool_sections_come_from_the_built_in_prompts() {
        let ids: Vec<&str> = tool_sections().iter().map(|s| s.id.as_str()).collect();
        for id in [
            "email",
            "databases",
            "your-tools",
            "stored-files",
            "themes",
            "windows",
        ] {
            assert!(ids.contains(&id), "{id} in {ids:?}");
        }
        assert!(!ids.contains(&"citations"), "Scholar needs its tool");
        assert!(!ids.contains(&"openui"), "OpenUI needs its tool");
        assert!(!ids.iter().any(|i| i.ends_with("-original")));
        assert!(
            !ids.contains(&"multiple-windows"),
            "one question per set of tools: windows asks for split_ui"
        );
        for s in tool_sections() {
            assert!(
                !s.about.is_empty() && !s.about.contains("<!--"),
                "{}: {}",
                s.id,
                s.about
            );
            assert!(s.about.chars().count() <= 301);
        }
        let b = body("jev-latest", "a timer", "en");
        let email = &b["questions"]["needs_email"];
        assert_eq!(email["type"], "noul");
        let asked = email["instructions"].as_str().unwrap();
        assert!(asked.contains("Email") && asked.contains("email_*"), "{asked}");
        assert!(asked.contains("system prompt"), "talk about the prompt is no need: {asked}");
        assert!(b["questions"]["needs_your_tools"].is_object());
    }

    #[test]
    fn only_tools_whose_sections_jev_rules_out_are_dropped() {
        let a: Answer = serde_json::from_value(json!({ "answers": {
            "needs_email": { "type": "noul", "noul": 0.05 },
            "needs_your_tools": { "type": "noul", "noul": 0.9 },
            "needs_themes": { "type": "noul", "noul": 0.1 },
        } }))
        .unwrap();
        let u = unneeded(&a).unwrap();
        assert!(u.contains(&"email".to_string()) && u.contains(&"themes".to_string()));
        assert!(!u.contains(&"your-tools".to_string()));
        let offered = [
            "render_ui",
            "email_send",
            "email_search",
            "open_url",
            "create_theme",
        ];
        let dropped = tools_to_drop(&u, &offered, &["email_search".to_string()]);
        assert_eq!(
            dropped,
            ["email_send", "create_theme"],
            "render_ui is in no section; a tool already called stays"
        );
        let silent: Answer = serde_json::from_value(json!({ "answers": {} })).unwrap();
        assert_eq!(unneeded(&silent), None);
    }

    #[test]
    fn the_review_shows_what_jev_said_of_each_tool() {
        let a: Answer = serde_json::from_value(json!({ "answers": {
            "needs_email": { "type": "noul", "noul": 0.05 },
            "needs_themes": { "type": "noul", "noul": 0.9 },
        } }))
        .unwrap();
        let n = needs(&a).unwrap();
        let offered = [
            "render_ui",
            "email_send",
            "email_search",
            "create_theme",
            "open_url",
        ];
        let called = ["email_search".to_string()];
        let dropped = tools_to_drop(&unneeded_of(&n), &offered, &called);
        let said = tools_said(Some(&n), &offered, &called, &dropped);
        let of = |t: &str| said.iter().find(|(n, _)| n == t).unwrap().1.clone();
        assert_eq!(
            of("render_ui"),
            Said {
                p: None,
                note: "always"
            }
        );
        assert_eq!(
            of("email_send"),
            Said {
                p: Some(0.05),
                note: "not_needed"
            }
        );
        assert_eq!(
            of("email_search"),
            Said {
                p: Some(0.05),
                note: "used"
            }
        );
        assert_eq!(
            of("create_theme"),
            Said {
                p: Some(0.9),
                note: "needed"
            }
        );
        let unasked = tools_said(None, &offered, &[], &[]);
        assert_eq!(
            unasked[1].1,
            Said {
                p: None,
                note: "unanswered"
            }
        );
    }

    #[test]
    fn the_body_asks_how_to_answer() {
        let b = body("jev-latest", "what is the capital of France", "en");
        assert_eq!(b["questions"]["route"]["type"], "choice");
        let routes = b["questions"]["route"]["criteria"].as_object().unwrap();
        let ids: Vec<&str> = routes.keys().map(String::as_str).collect();
        assert_eq!(ids.len(), 3);
        assert!(!routes.contains_key("chat"), "no route to the Chat prompt");
        for r in Route::ALL {
            assert!(routes.contains_key(r.id()));
        }
    }

    fn routed(choice: &str, confidence: f64) -> Answer {
        serde_json::from_value(json!({ "answers": {
            "route": { "type": "choice", "choice": choice, "confidence": confidence,
                       "probabilities": { choice: confidence } } } }))
        .unwrap()
    }

    #[test]
    fn a_sure_route_is_taken_and_an_unsure_one_is_the_usual_prompt() {
        assert_eq!(route(&routed("scholar", 0.8)), Some(Route::Scholar));
        assert_eq!(route(&routed("form", 0.6)), Some(Route::Form));
        assert_eq!(route(&routed("app", 0.3)), Some(Route::App));
        assert_eq!(route(&routed("scholar", 0.3)), Some(Route::App));
        assert_eq!(
            route(&routed("chat", 0.9)),
            None,
            "no Chat route: the usual prompt"
        );
        assert_eq!(route(&routed("nonsense", 0.9)), None);
        assert_eq!(
            route(&answer(0.9, "timer", 0.9, &[])),
            None,
            "no route asked"
        );
    }

    #[test]
    fn jev_is_asked_for_the_first_request_only() {
        let first = Routing::default();
        assert!(first.asks(true));
        assert!(
            !first.asks(false),
            "a conversation that started elsewhere is not asked"
        );
        let (r, used) = Routing::after(Some(Route::Form));
        assert_eq!((r, used), (Routing::Settled, Some(Route::Form)));
        assert!(!r.asks(false) && !r.asks(true));
        assert_eq!(
            Routing::after(None),
            (Routing::Settled, None),
            "no answer: the usual prompt"
        );
    }

    #[cfg(feature = "llm")]
    #[tokio::test]
    async fn without_jev_or_when_something_else_decides_the_routing_settles() {
        let http = reqwest::Client::new();
        let pick_with = |routing, first, decided| {
            pick(
                None,
                &http,
                routing,
                first,
                decided,
                "x",
                "en",
                Duration::from_millis(10),
            )
        };
        assert_eq!(
            pick_with(Routing::Unasked, true, Decided::default()).await,
            (Routing::Settled, None),
            "no clarifier"
        );
        let scholar = Decided {
            scholar: true,
            ..Default::default()
        };
        assert_eq!(
            pick_with(Routing::Unasked, true, scholar).await,
            (Routing::Settled, None)
        );
        // A clarifier that cannot be reached: the usual prompt, settled.
        let c = Clarifier::new(Login {
            endpoint: "http://127.0.0.1:9".into(),
            api_key: "k".into(),
            model: "jev".into(),
        });
        let got = pick(
            Some(&c),
            &http,
            Routing::Unasked,
            true,
            Decided::default(),
            "x",
            "en",
            Duration::from_millis(500),
        )
        .await;
        assert_eq!(got, (Routing::Settled, None));
    }

    #[test]
    fn only_an_answer_to_the_question_passes_the_check() {
        assert_eq!(check_body("m")["model"], "m");
        assert_eq!(check_body("m")["questions"]["check"]["type"], "noul");
        assert!(check_answered(
            &json!({ "answers": { "check": { "type": "noul", "noul": 0.9 } } })
        ));
        assert!(!check_answered(&json!({ "status": "ok" })));
        assert!(!check_answered(&json!({ "answers": {} })));
    }

    /// A server that answers one request with `status` and `body`, and hands
    /// back the request it got.
    async fn answer_once(
        status: &'static str,
        body: &'static str,
    ) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut got = vec![0; 8192];
            let n = s.read(&mut got).await.unwrap();
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            s.write_all(reply.as_bytes()).await.unwrap();
            String::from_utf8_lossy(&got[..n]).to_lowercase()
        });
        (endpoint, server)
    }

    async fn check_at(endpoint: String) -> Result<(), Failure> {
        let login = Login {
            endpoint,
            api_key: "the-key".into(),
            model: "other-1".into(),
        };
        check(&reqwest::Client::new(), &login, Duration::from_secs(5)).await
    }

    #[tokio::test]
    async fn the_check_passes_at_any_address_that_answers_as_jev_does() {
        let (endpoint, server) = answer_once(
            "200 OK",
            r#"{"answers":{"check":{"type":"noul","noul":0.9}}}"#,
        )
        .await;
        assert!(check_at(endpoint).await.is_ok());
        let got = server.await.unwrap();
        assert!(got.starts_with("post /v1/systemone "), "{got}");
        assert!(got.contains("authorization: bearer the-key"), "{got}");
    }

    #[tokio::test]
    async fn the_check_fails_on_a_refused_key_or_something_else_answering() {
        let (endpoint, _) = answer_once("401 Unauthorized", r#"{"detail":"bad key"}"#).await;
        assert!(matches!(check_at(endpoint).await, Err(Failure::Account(_))));
        let (endpoint, _) = answer_once("200 OK", r#"{"status":"ok"}"#).await;
        assert!(matches!(check_at(endpoint).await, Err(Failure::Failed(_))));
    }

    #[tokio::test]
    async fn each_question_sent_is_told_to_the_hook() {
        static SEEN: Mutex<Vec<(String, String, String)>> = Mutex::new(Vec::new());
        // Other tests ask clarifiers too: only this address counts.
        const AT: &str = "http://127.0.0.1:9/hook-test";
        on_sent(|endpoint, model, asking, body| {
            if endpoint == AT {
                let request = body["state"]["request"].as_str().unwrap_or("").to_string();
                SEEN.lock()
                    .unwrap()
                    .push((model.into(), asking.into(), request));
            }
        });
        let c = Clarifier::new(Login {
            endpoint: AT.into(),
            api_key: "k".into(),
            model: "jev".into(),
        });
        let http = reqwest::Client::new();
        let got = c
            .route(
                &http,
                "a [name-1a2b3c4d] tracker",
                "en",
                Duration::from_millis(500),
            )
            .await;
        assert!(got.is_none());
        assert_eq!(
            *SEEN.lock().unwrap(),
            vec![(
                "jev".into(),
                "route".into(),
                "a [name-1a2b3c4d] tracker".into()
            )]
        );
    }

    #[tokio::test]
    async fn a_login_that_cannot_be_reached_fails_the_check() {
        let login = Login {
            endpoint: "http://127.0.0.1:9".into(),
            api_key: "k".into(),
            model: "jev".into(),
        };
        let got = check(&reqwest::Client::new(), &login, Duration::from_millis(500)).await;
        assert!(got.is_err());
    }

    #[test]
    fn jev_is_asked_about_each_saved_app() {
        let long = "x".repeat(500);
        let b = fits_body(
            "jev-latest",
            " a lap counter ",
            "en",
            &[("Counter", "a counter"), ("Timer", &long)],
        );
        assert_eq!(b["state"]["request"], "a lap counter");
        assert_eq!(b["questions"].as_object().unwrap().len(), 2);
        assert_eq!(b["questions"]["fits_0"]["type"], "noul");
        let first = b["questions"]["fits_0"]["instructions"].as_str().unwrap();
        assert!(first.contains("\"Counter\", built for: a counter"));
        let second = b["questions"]["fits_1"]["instructions"].as_str().unwrap();
        assert!(second.contains(&format!("{}…", "x".repeat(400))) && !second.contains(&long));
    }

    #[test]
    fn the_saved_apps_jev_says_fit_are_kept() {
        let a: Answer = serde_json::from_value(json!({ "answers": {
            "fits_0": { "type": "noul", "noul": 0.2 },
            "fits_1": { "type": "noul", "noul": 0.5 },
            "fits_2": { "type": "noul", "noul": 0.9 },
        } }))
        .unwrap();
        assert_eq!(fitting(&a, 3), Some(vec![1, 2]));
        assert_eq!(fitting(&a, 1), Some(vec![]), "said, and none fits");
        let silent: Answer = serde_json::from_value(json!({ "answers": {} })).unwrap();
        assert_eq!(fitting(&silent, 3), None);
    }

    #[test]
    fn the_documented_answer_reads() {
        let a: Answer = serde_json::from_str(
            r#"{"model":"jev-1.13.0","answers":{
                "department":{"type":"choice","choice":"technical","confidence":1.0,
                    "probabilities":{"billing":0.0,"technical":1.0,"sales":0.0}},
                "frustration":{"type":"score","score":0.67,"confidence":0.5,
                    "legend":{"0":"calm"},"probabilities":{"0":0.33}},
                "is_urgent":{"type":"noul","noul":0.99}},
                "usage":{"input_tokens":428,"output_tokens":73}}"#,
        )
        .unwrap();
        assert!(matches!(a.answers["is_urgent"], Typed::Noul { noul } if noul == 0.99));
        assert!(
            matches!(&a.answers["department"], Typed::Choice { choice, .. } if choice == "technical")
        );
        assert!(matches!(a.answers["frustration"], Typed::Other));
    }

    #[test]
    fn a_detailed_request_or_none_for_an_app_gets_no_questions() {
        let a = answer(0.2, "timer", 0.95, &[("timer", 0.95)]);
        assert_eq!(suggestion(&a, "a countdown that rings", "en"), Some(None));
        let a = answer(0.9, NOT_AN_APP, 0.9, &[(NOT_AN_APP, 0.9)]);
        assert_eq!(
            suggestion(&a, "what is the capital of France", "en"),
            Some(None)
        );
    }

    #[test]
    fn a_sure_kind_gets_its_rules_questions() {
        let a = answer(0.9, "budget", 0.85, &[("budget", 0.9), ("habit", 0.1)]);
        let s = suggestion(&a, "something for my money", "en")
            .unwrap()
            .unwrap();
        assert_eq!(s.rule, "budget");
    }

    #[test]
    fn an_unsure_split_asks_what_it_means() {
        let a = answer(
            0.95,
            "habit",
            0.4,
            &[
                ("habit", 0.41),
                ("budget", 0.3),
                ("workout", 0.18),
                ("app", 0.06),
                ("timer", 0.05),
            ],
        );
        let s = suggestion(&a, "a tracker", "en").unwrap().unwrap();
        let ids: Vec<&str> = s.questions[0]
            .options
            .iter()
            .map(|o| o.id.as_str())
            .collect();
        assert_eq!(
            ids,
            ["habit", "budget", "workout"],
            "most likely first, unlikely left out"
        );
    }

    #[test]
    fn one_likely_kind_or_none_gets_its_or_the_general_questions() {
        let a = answer(0.9, "habit", 0.5, &[("habit", 0.5), ("app", 0.4)]);
        assert_eq!(suggestion(&a, "x", "en").unwrap().unwrap().rule, "habit");
        let a = answer(0.9, "app", 0.3, &[("app", 0.3), ("timer", 0.1)]);
        assert_eq!(
            suggestion(&a, "make something", "en")
                .unwrap()
                .unwrap()
                .rule,
            coach::GENERAL
        );
    }

    #[test]
    fn an_answer_without_the_questions_is_unusable() {
        let a: Answer = serde_json::from_value(json!({ "answers": {} })).unwrap();
        assert_eq!(suggestion(&a, "x", "en"), None);
        let a = answer(0.9, "no-such-rule", 0.99, &[("no-such-rule", 0.99)]);
        assert_eq!(suggestion(&a, "x", "en"), None);
    }

    #[test]
    fn statuses_mean_what_typesafe_says() {
        let body =
            r#"{"detail":{"error_type":"authentication_error","message":"Cannot authenticate"}}"#;
        assert_eq!(
            failure(401, body),
            Failure::Account("401: Cannot authenticate".into())
        );
        assert!(matches!(failure(402, ""), Failure::Account(_)));
        assert_eq!(failure(429, ""), Failure::Busy);
        assert_eq!(failure(529, ""), Failure::Busy);
        assert!(matches!(
            failure(422, r#"{"detail":[{"msg":"x"}]}"#),
            Failure::Rejected(_)
        ));
        assert!(matches!(failure(500, "oops"), Failure::Failed(s) if s == "500: oops"));
    }

    #[test]
    fn the_breaker_waits_after_failures_and_stops_for_a_refused_account() {
        let b = Breaker::default();
        let failed = Failure::Failed("x".into());
        assert!(!b.note(Err(&failed)) && !b.note(Err(&failed)) && !b.open());
        b.note(Err(&failed));
        assert!(b.open(), "three in a row");
        let b = Breaker::default();
        b.note(Err(&Failure::Slow));
        b.note(Ok(()));
        b.note(Err(&Failure::Slow));
        b.note(Err(&Failure::Slow));
        assert!(!b.open(), "a success starts the count again");

        let b = Breaker::default();
        assert!(
            b.note(Err(&Failure::Account("401".into()))),
            "reported once"
        );
        assert!(!b.note(Err(&Failure::Account("401".into()))));
        assert!(b.open());
        b.note(Ok(()));
        assert!(!b.open());

        let b = Breaker::default();
        assert!(!b.note(Err(&Failure::Busy)));
        assert!(b.open());
        let reported: Vec<bool> = (0..4).map(|_| b.note(Err(&Failure::Busy))).collect();
        assert_eq!(
            reported,
            [false, false, true, false],
            "busy for long: maybe out of quota"
        );
    }
}
