//! One model turn: look for a saved app first, then run the shared agent loop
//! (`tinker_core::agent`) with this app as its host: tool calls go through
//! approval, interfaces are shown and saved, and the cost is recorded.

use super::library::{open_from_library, remember, search_library, Lookup};
use super::windows::{open_app, open_in_window, put_window, save_windows, split_ui};
use super::{activity, emit, Conversation, Turn};
use crate::screen::{room_note, screen_note};
use crate::{
    cache::{clean_title, TokenUsage, TurnRecord},
    llm::{Client, Message, StreamEvent, Usage, INVALID_JSON_KEY},
    prompt,
    screen::Windows,
    state::{AppState, Task, TaskId},
    tools::{
        self, SysOp, CREATE_DESIGN_SYSTEM, CREATE_THEME, EXPORT_PDF, EXPORT_PNG, GET_DESIGN_SYSTEM,
        READ_REFERENCE_APP, READ_WINDOW, RENDER_OPENUI, RENDER_UI, SET_CITATIONS, SPLIT_UI,
    },
};
use serde_json::{json, Value};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};
use tinker_core::{
    agent::{self, Host, StreamSink},
    grants::{self, Grants},
    guide,
    llm::ToolSpec,
    prompts::switches,
    tools::tool_label,
};

const MAX_TOOL_RESULT_BYTES: usize = 100_000;

/// Collects what a turn cost and writes it to the library when dropped, so a
/// turn the user stops (the task is aborted mid-await) is still recorded.
/// It also shows the reply as it streams, and times the first token.
struct TurnLog {
    app: AppHandle,
    task: TaskId,
    started: Instant,
    record: bool,
    rec: TurnRecord,
    /// "Thinking…" is on screen (and need not be shown again).
    thinking_shown: bool,
    /// The tools the model called against what it was given, until the turn ends.
    tool_use: Option<ToolUse>,
    /// An OpenUI app shown while its `render_openui` call streams in.
    preview: Preview,
    /// Turns privacy placeholders in the reply back into real values on
    /// screen; set while privacy guards what is sent to the model.
    display: Option<crate::privacy::Display>,
}

/// The preview of an OpenUI app while the model writes it: a page that waits
/// for the program (`openui::stream_page`), opened on the first piece, then
/// sent the program so far (`agent://openui`). The finished call's render
/// replaces it.
#[derive(Default)]
struct Preview {
    /// The program on screen when the model call started, which a patch adds to.
    base: Option<String>,
    /// The preview page of the call streaming now.
    open: bool,
    sent: Option<Instant>,
    sent_len: usize,
    /// No preview: the app is for an extra window, and the preview would
    /// cover window 0.
    off: bool,
}

/// How often the preview is sent the program while it streams.
const PREVIEW_EVERY: Duration = Duration::from_millis(120);

impl TurnLog {
    /// A piece of a `render_openui` call arrived: open the preview, or send it
    /// the program so far (at most every `PREVIEW_EVERY`).
    fn preview(&mut self, json: &str) {
        if self.preview.off {
            return;
        }
        let args = tinker_core::openui::partial(json);
        if args.code.trim().is_empty() {
            return;
        }
        let p = &mut self.preview;
        if p.sent.is_some_and(|at| at.elapsed() < PREVIEW_EVERY) || args.code.len() == p.sent_len {
            return;
        }
        p.sent = Some(Instant::now());
        p.sent_len = args.code.len();
        let code = match (&p.base, args.patch) {
            (Some(base), true) => format!("{base}\n{}", args.code),
            _ => args.code,
        };
        let mut payload = json!({ "code": code, "title": args.title });
        if !p.open {
            p.open = true;
            let page = tinker_core::openui::stream_page(&args.title);
            payload["id"] = json!(self.app.state::<AppState>().widgets.insert(self.task, page));
        }
        emit(&self.app, self.task, "agent://openui", payload);
    }
}

/// What a model turn was given and which tools it called, to see where the
/// prompt left out a section the request needed and which tools a request
/// never needed.
struct ToolUse {
    offered: Vec<String>,
    left_out: Vec<guide::Section>,
    /// The first turn of a conversation: its unused tools are recorded.
    first: bool,
    called: Vec<String>,
}

impl TurnLog {
    /// Record the misses (and a first turn's unused tools) once the turn ends.
    fn finish_tool_use(&mut self) {
        let Some(u) = self.tool_use.take() else {
            return;
        };
        self.rec.prompt_misses = guide::misses(&u.left_out, &u.called);
        let unused: Option<Vec<String>> = u.first.then(|| {
            u.offered
                .iter()
                .filter(|t| !u.called.contains(t))
                .cloned()
                .collect()
        });
        crate::debug::log(
            "tool_use",
            json!({
                "task": self.task,
                "called": u.called,
                "misses": self.rec.prompt_misses,
                "first": u.first,
                "unused": unused,
            }),
        );
        self.rec.tools_unused = unused;
        self.rec.tools_offered = Some(u.offered);
        self.rec.tools_called = Some(u.called);
    }
}

impl TurnLog {
    /// Show what the privacy display still holds back.
    fn flush_display(&mut self) {
        if let Some(d) = &mut self.display {
            let rest = d.flush(&self.app.state::<AppState>());
            if !rest.is_empty() {
                emit(
                    &self.app,
                    self.task,
                    "agent://delta",
                    json!({ "text": rest }),
                );
            }
        }
    }

    fn new(app: &AppHandle, task: TaskId, record: bool) -> Self {
        Self {
            app: app.clone(),
            task,
            started: Instant::now(),
            record,
            thinking_shown: false,
            tool_use: None,
            preview: Preview::default(),
            display: None,
            rec: TurnRecord {
                outcome: "cancelled".into(),
                started_at: crate::cache::now(),
                ..Default::default()
            },
        }
    }
}

impl Drop for TurnLog {
    fn drop(&mut self) {
        // No model means the turn never started (not logged in, no model chosen).
        if !self.record || self.rec.model.is_empty() {
            return;
        }
        // A turn the user stopped ends here.
        self.finish_tool_use();
        self.rec.duration_ms = self.started.elapsed().as_millis() as i64;
        if let Err(e) = self.app.state::<AppState>().cache.insert_turn(&self.rec) {
            eprintln!("TenKts: could not record turn statistics: {e}");
        }
    }
}

impl StreamSink for TurnLog {
    fn event(&mut self, ev: StreamEvent<'_>) {
        if self.rec.first_token_ms.is_none() {
            self.rec.first_token_ms =
                Some((ms(self.started.elapsed()) - self.rec.lookup_ms - self.rec.wait_ms).max(0));
        }
        match ev {
            StreamEvent::Text(t) => {
                self.thinking_shown = false;
                let shown = match &mut self.display {
                    Some(d) => d.feed(&self.app.state::<AppState>(), t),
                    None => t.to_string(),
                };
                if !shown.is_empty() {
                    emit(
                        &self.app,
                        self.task,
                        "agent://delta",
                        json!({ "text": shown }),
                    );
                }
            }
            StreamEvent::Thinking if !self.thinking_shown => {
                self.thinking_shown = true;
                activity(&self.app, self.task, "Thinking…");
            }
            StreamEvent::Thinking => {}
            StreamEvent::ToolStart(name) => {
                self.flush_display();
                self.preview.open = false;
                self.preview.sent = None;
                self.preview.sent_len = 0;
                activity(&self.app, self.task, &label_of(name))
            }
            StreamEvent::ToolInput { name, json } if name == RENDER_OPENUI => self.preview(json),
            StreamEvent::ToolInput { .. } => {}
        }
    }
}

fn ms(d: Duration) -> i64 {
    d.as_millis() as i64
}

/// What the screen says while a tool runs. A tool of an MCP server names the
/// server, so that it is plain when one was used.
fn label_of(name: &str) -> String {
    match crate::connectors::find_tool(name) {
        Some((c, t)) if c.plugin().is_some_and(|p| !p.command.is_empty()) => {
            format!("{}: {}…", c.name(), t.title)
        }
        _ => tool_label(name).to_string(),
    }
}

pub async fn run_turn(app: AppHandle, task: Arc<Task>, turn: Turn) {
    let mut log = TurnLog::new(&app, task.id, !turn.stats);
    let result = run_turn_inner(&app, &task, turn, &mut log).await;
    log.rec.outcome = match &result {
        Ok(()) => "ok",
        Err(m) if m.starts_with("The model declined") => "refused",
        Err(_) => "error",
    }
    .to_string();
    log.finish_tool_use();
    crate::debug::log("turn_end", json!({ "task": task.id, "ok": result.is_ok() }));
    if let Err(message) = result {
        emit(
            &app,
            task.id,
            "agent://error",
            json!({ "message": message }),
        );
    }
}

/// Where an app opened or created goes, of `count` windows (the app's
/// included): the `selected` one, or with `/w` (`in_window`) the one after it,
/// a new window when that is past the last or when `/w below 1` and the like
/// `placed` it. `None` is window 0: the app itself.
fn target_window(selected: usize, count: usize, in_window: bool, placed: bool) -> Option<usize> {
    let selected = if selected < count { selected } else { 0 };
    if in_window {
        Some(if placed {
            count
        } else {
            (selected + 1).min(count)
        })
    } else {
        (selected > 0).then_some(selected)
    }
}

/// For the model: the window the user's request is meant for, when it is not
/// the app itself (`count` windows are on screen, the app's included).
fn target_note(window: usize, count: usize, in_window: bool) -> String {
    let what = if window < count {
        format!("replacing what window {window} shows")
    } else {
        format!("as a new window {window}")
    };
    let about = if in_window {
        String::new()
    } else {
        format!(" Changes the user asks for are about window {window}, unless they say otherwise.")
    };
    format!(
        " The user means window {window} for this: an app you make with `render_ui` goes there, {what}; window 0 and the other windows stay as they are.{about}"
    )
}

async fn run_turn_inner(
    app: &AppHandle,
    task: &Task,
    mut turn: Turn,
    log: &mut TurnLog,
) -> Result<(), String> {
    let state = app.state::<AppState>();
    let tid = task.id;
    let mut client = state.client(true, Some(task))?;
    // With privacy on for a database and a model elsewhere, the request is
    // scrubbed before anything (the prompt clarifier included) sees it, and
    // so is every tool result; the reply is shown with the real values. The
    // request as typed stays for this computer (`typed`): the prompt history
    // and the search of saved apps.
    let guard = crate::privacy::guards(&state, &client);
    let clarifier_guard = state
        .clarifier_in_use()
        .is_some_and(|c| crate::privacy::guards_endpoint(&state, c.endpoint()));
    turn.typed = turn.prompt.clone();
    if guard || clarifier_guard {
        turn.prompt = crate::privacy::scrub(&state, &turn.prompt)?;
        turn.context = crate::privacy::scrub(&state, &turn.context)?;
    }
    if guard {
        log.display = Some(crate::privacy::Display::default());
        crate::privacy::record(
            &state,
            tid,
            "request",
            "",
            &client,
            &format!("{}{}", turn.prompt, turn.context),
        );
    }
    log.rec.provider = client.provider.key().to_string();
    log.rec.model = client.model.clone();
    log.rec.effort = client.effort.clone();
    let mut convo = task.conversation.lock().await;
    convo.language = turn.language.clone();
    convo.repair();
    let fresh = convo.messages.is_empty();
    log.rec.fresh = fresh;
    // `/w` and `/ws` only mean something while something is on screen to
    // open beside. A `/ws` request is the shell opening a window: until it
    // turns out to be an ordinary request (nothing matched), its prompt is
    // not recorded anywhere.
    let in_window = turn.in_window && !fresh && (convo.app.is_some() || !convo.windows.is_empty());
    let shell = in_window && turn.shell;
    if let Some(p) = turn.place.filter(|_| !fresh) {
        let _ = convo.windows.make_room(p); // the page checked the window number already
    }
    let count = convo.windows.count();
    let selected = if fresh { 0 } else { turn.window };
    let target = target_window(selected, count, in_window, turn.place.is_some());
    log.preview.off = target.is_some();
    // `/like-app <name>`: find the apps first, so a name that matches nothing
    // stops the request before anything is recorded.
    let references = super::like::resolve(app, &state, tid, &turn.like_apps).await?;
    if !references.is_empty() {
        crate::debug::log(
            "like_apps",
            json!({
                "task": tid,
                "names": turn.like_apps,
                "apps": references.iter().map(|r| json!({ "id": r.id, "title": r.title, "chars": r.html.len() })).collect::<Vec<_>>(),
            }),
        );
    }
    for r in &references {
        if !convo.references.contains(&r.id) {
            convo.references.push(r.id);
        }
    }
    if !shell {
        record_prompt(&state, &mut convo, &mut log.rec, &turn);
    }

    // A new request: try to reopen a saved app first. Only a conversation's
    // first request, or `/w` (a saved app for the window beside) looks: a
    // message while an app is on screen improves that app, however much it
    // sounds like another saved one. It never opens another app, never puts up
    // "Pick a saved app", and the prompt clarifier is not asked which fits.
    if !turn.skip_cache && (fresh || in_window) {
        let looked = Instant::now();
        let lookup =
            search_library(app, tid, &state, &turn.typed, &turn.prompt, &turn.language).await;
        log.rec.lookup_ms = ms(looked.elapsed());
        let new_request = !matches!(lookup, Lookup::Nothing);
        let hit = match lookup {
            Lookup::Open(hit) => Some(hit),
            Lookup::Choose(options) => {
                activity(app, tid, "Pick a saved app, or create a new one");
                let asked = Instant::now();
                let picked = state.choices.ask(app, tid, &options).await;
                log.rec.wait_ms += ms(asked.elapsed());
                picked.and_then(|id| state.cache.get(id).ok().flatten())
            }
            Lookup::Nothing => None,
        };
        if new_request && !fresh && target.is_none() {
            // Leave the app that was on screen behind: start a new conversation.
            // The other windows stay: only window 0 (the selected one) changes.
            // They are not the new app's, so they are never saved with it.
            let prompt_id = convo.last_prompt_id;
            let windows = super::windows::screen_only(std::mem::take(&mut convo.windows));
            *convo = Conversation::default();
            convo.windows = windows;
            convo.prompts.push(turn.typed.clone());
            convo.last_prompt_id = prompt_id;
            // It starts the new conversation: no longer a follow-up of the old one.
            convo.root_prompt_id = prompt_id;
            if let Some(p) = prompt_id {
                let _ = state.cache.set_prompt_root(p, None);
            }
            *task.session.lock().unwrap() = crate::state::new_session_id();
            client = state.client(true, Some(task))?;
            let keep = !convo.windows.is_empty();
            emit(
                app,
                tid,
                "agent://fresh",
                json!({ "prompt": turn.typed, "keep": keep }),
            );
        }
        if let Some(hit) = hit {
            log.rec.from_library = true;
            log.rec.html_bytes = hit.html.len() as i64;
            if let Some(index) = target {
                if shell {
                    log.rec.app_id = Some(hit.id);
                }
                open_in_window(
                    app,
                    &state,
                    tid,
                    &mut convo,
                    hit,
                    index,
                    &turn.prompt,
                    shell,
                )?;
                if shell {
                    return Ok(());
                }
            } else {
                open_from_library(
                    app,
                    &state,
                    tid,
                    &mut convo,
                    hit,
                    &turn.prompt,
                    "Opened from your library. Type `/rebuild` to generate a fresh one.",
                );
            }
            log.rec.app_id = convo.app.as_ref().map(|a| a.0);
            return Ok(());
        }
    }

    if shell {
        // Nothing matched: an ordinary request after all.
        record_prompt(&state, &mut convo, &mut log.rec, &turn);
    }
    // A completed app stays as it is (App > Lock): a request that would
    // change it, auto-fix included, stops here, before the model is asked.
    // Opening another saved app (above) or making one in another window still works.
    if target.is_none() {
        if let Some((id, _)) = convo.app {
            if state.cache.app_completed(id).unwrap_or(false) {
                return Err(crate::cache::APP_COMPLETED.to_string());
            }
        }
    }
    // Scholar: asked for with `/scholar` (and kept for the refinements of what
    // it built), or the prompt chosen in `/prompt-select-system` unless
    // `/open-ui` asked for OpenUI.
    convo.scholar |= turn.scholar;
    convo.office |= turn.office;
    // The automatic mode: no prompt is picked; the prompt clarifier composes the
    // whole prompt from every prompt's parts and every tool (below). `/stats` is
    // sent whole.
    let auto = prompt::auto_prompt(&*state.cache);
    let composed = auto && !turn.stats;
    // Otherwise the prompt clarifier may pick the prompt: Scholar, OpenUI (which
    // then stay for the conversation) or the usual prompt. The message box is
    // always answered with an app: only File > Ask a question gets Chat.
    if !composed {
        route(&state, &mut convo, &turn).await;
    }
    let openui_on_screen = agent::openui_on_screen(&convo.messages).is_some();
    let scholar = composed
        || (!turn.stats && (convo.scholar || (prompt::scholar_is_default() && !convo.office)));
    let mut specs = tools::specs();
    // Printing to PDF and taking pictures need WebView2 (pdf.rs).
    if !cfg!(windows) {
        specs.retain(|s| s.name != EXPORT_PDF && s.name != EXPORT_PNG);
    }
    if scholar {
        specs.push(tools::citations_spec());
    }
    // OpenUI: asked for with `/open-ui` (and kept for the refinements of what
    // it built), the prompt chosen in `/prompt-select-system`, or an OpenUI
    // app on screen (its refinements keep the prompt that knows the language).
    let openui = composed
        || (!turn.stats && (convo.office || openui_on_screen || prompt::openui_is_default()));
    if openui {
        specs.push(tools::openui_spec());
    }
    if !convo.references.is_empty() {
        specs.push(tools::read_reference_app_spec());
    }
    // Invite codes: only for an administrator on a server (the server checks too).
    if crate::tools::invites_available(&state) {
        specs.extend(tools::invites_specs());
    }
    crate::connectors::warm(&state).await;
    specs.extend(crate::connectors::specs(&state));
    // The connectors the apps named with `/like-app` call: their tools stay
    // whatever the prompt clarifier says, as the new app is likely to need them.
    let mut like_keep: Vec<&'static str> = Vec::new();
    for r in &references {
        let used = tinker_core::like_app::connectors_used(&r.html);
        like_keep.extend(crate::connectors::tool_names(&state, &used));
    }
    if !references.is_empty() {
        like_keep.push(READ_REFERENCE_APP);
    }
    // The tools turned off in `/model-tools`.
    let off = prompt::tools_off(&*state.cache);
    specs.retain(|s| switches::on(&off, s.name));
    // No shared folder: no folder tools (nor the prompt's section about them).
    let folders = state.cache.folders();
    let no_folders = tinker_core::tools::without_folder_tools(&mut specs, folders.len());
    // One tool shows the app, never both: in the automatic mode the prompt
    // clarifier picks it (below), otherwise it is OpenUI's with the OpenUI prompt.
    if !composed {
        tinker_core::tools::one_to_show(&mut specs, openui);
    }
    let room = room_note(&convo.windows)
        + &target.map_or(String::new(), |k| target_note(k, count, in_window));
    let room = if room.is_empty() {
        room
    } else {
        format!("\n\n({})", room.trim())
    };
    // The design system the account's new apps use (/design-systems) goes in the
    // system prompt whole, so the model need not call get_design_system for it.
    let design = specs
        .iter()
        .any(|s| s.name == GET_DESIGN_SYSTEM)
        .then(|| crate::commands::design_systems::selected(&state))
        .and_then(Result::ok)
        .flatten()
        .map(|ds| tinker_core::design::design_system_text(&ds))
        .unwrap_or_default();
    let called = tinker_core::clarify::called_tools(&convo.messages);
    // The tools earlier requests of this conversation were offered stay
    // (`Conversation::offered`), so the cached prefix stays the same. The tool
    // that shows the app is left to its own rules (`one_to_show`, `compose`).
    let earlier_offered = tinker_core::clarify::stays_offered(&convo.offered);
    let stays = |name: &str| earlier_offered.iter().any(|t| t == name);
    let clarifier = state.clarifier_in_use();
    // With the `/model-tools` review on, every tool that could be offered, to
    // show the ones the prompt clarifier leaves out below and turn them back on;
    // also the ones the model can ask for during the request (`grants`).
    let review = !turn.stats && prompt::review_tools(&*state.cache);
    let available = specs.clone();
    // In the manual mode the prompt clarifier may rule out tool sections this
    // request does not need (after the design system is read: its text stays
    // either way); the automatic mode has it pick each part and tool below.
    // What the prompt clarifier said of each tool, for the review.
    let mut said = Vec::new();
    let trimmed = if turn.stats || composed {
        false
    } else {
        let names: Vec<&str> = specs.iter().map(|s| s.name).collect();
        let (dropped, of_each) = tinker_core::clarify::pick_tools_said(
            clarifier.as_deref(),
            &state.http,
            &names,
            &called,
            turn.prompt.trim(),
            &turn.language,
            ROUTE_WAIT,
        )
        .await;
        said = of_each;
        // The tools of the app this request is like, and those offered
        // earlier in the conversation, stay whatever it says.
        let kept = |name: &str| like_keep.contains(&name) || stays(name);
        for (name, s) in &mut said {
            if kept(name) && dropped.contains(name) {
                s.note = "kept";
            }
        }
        let dropped: Vec<String> = dropped.into_iter().filter(|d| !kept(d)).collect();
        specs.retain(|s| !dropped.iter().any(|d| d == s.name));
        no_folders || !dropped.is_empty()
    };
    let like = tinker_core::like_app::context(&references);
    let text = format!("{}{}{like}{room}", turn.prompt, turn.context);
    // More than one window on screen, or this request opens window 1 or later.
    let windows = count > 1 || target.is_some_and(|k| k > 0);
    let pick = prompt::Pick { scholar, openui };
    let (id, parts, manual) = if composed {
        let pool = prompt::pool(windows);
        (pool.id, pool.parts, pool.manual)
    } else {
        let (id, parts) = prompt::chosen(&pick, windows);
        (id, parts, Vec::new())
    };
    let texts: Vec<&str> = parts.iter().map(tinker_core::blocks::Part::text).collect();
    let mut composition = None;
    let mut built = if composed {
        let tools: Vec<(&str, &str)> = specs.iter().map(|s| (s.name, s.description)).collect();
        let earlier = tinker_core::compose::earlier(&convo.messages);
        // Scholar's and OpenUI's tools stay when asked for with `/scholar` or
        // `/open-ui` (or an OpenUI app is on screen); without Jev's answer they
        // are not offered.
        let mut keep = Vec::new();
        let mut extra = Vec::new();
        for (name, asked) in [
            (SET_CITATIONS, convo.scholar),
            (RENDER_OPENUI, convo.office || openui_on_screen),
        ] {
            if asked || stays(name) {
                keep.push(name);
            } else {
                extra.push(name);
            }
        }
        keep.extend(like_keep.iter().copied());
        for t in &earlier_offered {
            if !keep.contains(&t.as_str()) {
                keep.push(t);
            }
        }
        let c = tinker_core::compose::compose(
            clarifier.as_deref(),
            &state.http,
            &texts,
            &tools,
            &tinker_core::compose::Request {
                text: turn.prompt.trim(),
                lang: &turn.language,
                earlier: &earlier,
                called: &called,
                keep: &keep,
                extra: &extra,
                windows,
                manual: &manual,
            },
            ROUTE_WAIT,
        )
        .await;
        specs.retain(|s| !c.dropped.iter().any(|d| d == s.name));
        let built = c.built.clone();
        said = c.tools_said.clone();
        composition = Some(c);
        built
    } else if trimmed {
        let offered: Vec<&str> = specs.iter().map(|s| s.name).collect();
        guide::whole_parts_offered(&texts, &offered, windows)
    } else {
        guide::whole_parts(&texts, windows)
    };
    // The `/model-tools` review: the user sees the tools picked for this
    // request and the others, and says which to offer. In the manual mode the
    // tool sections follow; in the automatic mode the parts stay those the
    // prompt clarifier picked.
    if review {
        let selected: Vec<&str> = specs.iter().map(|s| s.name).collect();
        let unselected: Vec<&str> = available
            .iter()
            .map(|s| s.name)
            .filter(|n| !selected.contains(n))
            .collect();
        activity(app, tid, "Choose the tools for this request");
        let asked = Instant::now();
        let picked = state
            .tool_reviews
            .ask(app, tid, &selected, &unselected, &said)
            .await;
        log.rec.wait_ms += ms(asked.elapsed());
        // No answer: the turn was stopped.
        let Some(mut on) = picked else { return Ok(()) };
        // Never both tools that show an app, and never neither.
        let shown = tinker_core::tools::SHOW_APP
            .into_iter()
            .find(|t| selected.contains(t))
            .unwrap_or(RENDER_UI);
        tinker_core::tools::one_to_show_reviewed(&mut on, shown);
        crate::debug::log(
            "tools_review",
            json!({ "task": tid, "selected": selected, "on": on }),
        );
        specs = available
            .iter()
            .filter(|s| on.iter().any(|t| t == s.name))
            .cloned()
            .collect();
        if !composed {
            let offered: Vec<&str> = specs.iter().map(|s| s.name).collect();
            built = if !no_folders && offered.len() == selected.len() + unselected.len() {
                guide::whole_parts(&texts, windows)
            } else {
                guide::whole_parts_offered(&texts, &offered, windows)
            };
        } else if let Some(c) = composition.as_ref().filter(|_| on[0] != shown) {
            // The other tool shows the app: OpenUI's guide comes or goes with it.
            built = tinker_core::compose::reshown(&texts, c, &on[0]);
        }
    }
    // The `/prompt-select-system` review, in the automatic mode: the user sees
    // the parts of the prompt picked for this request (after the tools, which
    // some parts follow) and the others, and says which to send.
    if composed && prompt::review_parts(&*state.cache) {
        let said = composition
            .as_ref()
            .map(|c| c.parts_said.as_slice())
            .unwrap_or_default();
        let choices = tinker_core::compose::part_choices(&texts, &built, said);
        activity(app, tid, "Choose the parts of the prompt for this request");
        let asked = Instant::now();
        let picked = state.part_reviews.ask(app, tid, &choices).await;
        log.rec.wait_ms += ms(asked.elapsed());
        // No answer: the turn was stopped.
        let Some(on) = picked else { return Ok(()) };
        crate::debug::log(
            "parts_review",
            json!({
                "task": tid,
                "selected": choices.iter().filter(|c| c.selected).map(|c| &c.title).collect::<Vec<_>>(),
                "on": on,
            }),
        );
        built = tinker_core::compose::with_parts(&texts, &on);
    }
    // The tools left out of this request (but on in `/model-tools`) the model
    // can still ask for, with `request_tools` and `find_tools`: offered only
    // then, each as its own switch allows.
    let mut grants = if turn.stats {
        Grants::default()
    } else {
        Grants::new(&available, &specs, &off, &texts, &built)
    };
    if grants.any() {
        let asking: Vec<ToolSpec> = grants::specs()
            .into_iter()
            .filter(|s| switches::on(&off, s.name))
            .collect();
        if asking.is_empty() {
            grants = Grants::default();
        }
        specs.extend(asking);
    }
    let offered: Vec<&str> = specs.iter().map(|s| s.name).collect();
    if !turn.stats {
        tinker_core::clarify::remember_offered(&mut convo.offered, &offered);
    }
    let markers = prompt::marker_values(&prompt::Now {
        folders: &folders,
        theme: &turn.theme,
        language: &turn.language,
        model: &client.model,
        // Nothing on screen yet is no window, not window 0 alone.
        windows: if convo.app.is_none() && convo.windows.is_empty() {
            0
        } else {
            count
        },
        tools: &offered,
    });
    let (system, used) = prompt::system(
        &folders,
        &crate::connectors::prompt_section(&state),
        &design,
        &turn.theme,
        &turn.language,
        id,
        &parts,
        built,
        composed,
        &markers,
    );
    crate::debug::log(
        "user",
        json!({ "task": tid, "prompt": turn.prompt, "context": turn.context }),
    );
    crate::debug::log(
        "system_prompt",
        json!({
            "task": tid,
            "id": used.id,
            "name": prompt::library().name(&used.id),
            "hash": used.hash,
            "auto": used.auto,
            "sections": used.sections,
            "left_out": used.left_out.iter().map(|s| &s.title).collect::<Vec<_>>(),
            "chars": used.chars,
            "sent_chars": used.sent_chars,
            "tools": offered,
            "tools_off": off,
        }),
    );
    log.rec.system_prompt = Some(used.id);
    log.rec.prompt_sections = used.sections;
    log.rec.prompt_hash = Some(used.hash);
    log.rec.tools_granted = Some(Vec::new());
    log.rec.tool_requests = Some(Vec::new());
    log.tool_use = Some(ToolUse {
        offered: offered.iter().map(|t| t.to_string()).collect(),
        left_out: used.left_out,
        first: convo.messages.is_empty(),
        called: Vec::new(),
    });
    let mut host = DesktopHost {
        app,
        state: state.inner(),
        tid,
        client: &client,
        stats: turn.stats,
        convo: &mut convo,
        log,
        shown: None,
        windows_before: Windows::default(),
        app_before: None,
        citations: None,
        step_openui: None,
        target,
        guard,
        grants,
        request: turn.prompt.trim().to_string(),
        language: turn.language.clone(),
    };
    // The limit set in `/model-login`; a model login from the server has no form to set it in.
    let max_steps = {
        let cfg = state.config.lock().unwrap();
        if state.server_login(&cfg).is_some() {
            agent::MAX_STEPS
        } else {
            cfg.max_steps(client.provider)
        }
    };
    agent::run_with_images(
        &mut host,
        &client,
        &system,
        &specs,
        text,
        turn.images,
        max_steps,
    )
    .await
}

/// How long the prompt clarifier may take to pick a request's system prompt
/// before the usual choice stands.
const ROUTE_WAIT: Duration = Duration::from_millis(1200);

/// Let the prompt clarifier (TypeSafe's Jev) pick the conversation's system
/// prompt (`tinker_core::clarify::Routing`): for its first request. Scholar and
/// OpenUI stay for the conversation, as when asked for with `/scholar` and
/// `/open-ui`, which (like an OpenUI app on screen and `/stats`) decide it
/// instead. There is no Chat route: the message box is answered with an app.
async fn route(state: &AppState, convo: &mut Conversation, turn: &Turn) {
    use tinker_core::clarify::{self, Decided, Route};
    let decided = Decided {
        stats: turn.stats,
        scholar: convo.scholar,
        openui: convo.office,
        openui_on_screen: agent::openui_on_screen(&convo.messages).is_some(),
    };
    let clarifier = state.clarifier_in_use();
    let (routing, used) = clarify::pick(
        clarifier.as_deref(),
        &state.http,
        convo.routing,
        convo.messages.is_empty(),
        decided,
        turn.prompt.trim(),
        &turn.language,
        ROUTE_WAIT,
    )
    .await;
    convo.routing = routing;
    match used {
        Some(Route::Scholar) => convo.scholar = true,
        Some(Route::Form) => convo.office = true,
        Some(Route::App) | None => {}
    }
}

/// The desktop app as the agent loop's host.
struct DesktopHost<'a> {
    app: &'a AppHandle,
    state: &'a AppState,
    tid: TaskId,
    client: &'a Client,
    /// The `/stats` report: nothing is saved to the library.
    stats: bool,
    convo: &'a mut Conversation,
    log: &'a mut TurnLog,
    /// The interface `render_ui` showed during this step (title, html).
    shown: Option<(String, String)>,
    /// What was on screen before this step's tool calls.
    windows_before: Windows,
    app_before: Option<(i64, String)>,
    /// Sources from `set_citations` (a JSON array) not saved yet: they wait
    /// for the app they belong to to be in the library.
    citations: Option<String>,
    /// What window 0 shows after a render earlier in this step (the history
    /// has those calls' results only once the step ends): the OpenUI program,
    /// or `Some(None)` for HTML.
    step_openui: Option<Option<String>>,
    /// The extra window this request is for (the selected one, or with `/w`
    /// the one after it): an interface rendered goes there, in place of what
    /// it showed. `None` is window 0.
    target: Option<usize>,
    /// Privacy guards what is sent: tool results are scrubbed.
    guard: bool,
    /// The tools the model can still ask for, and those it was given.
    grants: Grants,
    /// The request as typed, and its language: what `find_tools` asks the
    /// prompt clarifier about.
    request: String,
    language: String,
}

impl DesktopHost<'_> {
    /// Save the sources from `set_citations` with the app on screen, once
    /// there is one. Nothing is saved for `/stats`.
    fn save_citations(&mut self) {
        if self.stats {
            return;
        }
        let (Some(list), Some((id, _))) = (&self.citations, &self.convo.app) else {
            return;
        };
        match self.state.cache.set_app_citations(*id, list) {
            Ok(_) => self.citations = None,
            Err(e) => eprintln!("TenKts: could not save the citations: {e}"),
        }
    }
}

impl Host for DesktopHost<'_> {
    fn parts(&mut self) -> (&mut Vec<Message>, &mut dyn StreamSink) {
        (&mut self.convo.messages, &mut *self.log)
    }

    fn stub_images(&self) -> bool {
        self.state.config.lock().unwrap().stub_app_images
    }

    fn step_started(&mut self) {
        // What a streamed patch is drawn on top of.
        self.log.preview.base = agent::openui_on_screen(&self.convo.messages);
        activity(self.app, self.tid, "Thinking…");
        self.log.thinking_shown = true;
        self.log.rec.steps += 1;
    }

    fn usage(&mut self, u: Usage) {
        self.log.rec.usage.add(TokenUsage {
            input: u.input,
            output: u.output,
            cache_read: u.cache_read,
            cache_write: u.cache_write,
        });
    }

    fn tools_started(&mut self, count: usize) {
        self.shown = None;
        self.step_openui = None;
        self.windows_before = self.convo.windows.clone();
        self.app_before = self.convo.app.clone();
        self.log.rec.tool_calls += count as i64;
    }

    async fn execute_tool(&mut self, name: &str, input: &Value) -> (String, bool) {
        if let Some(u) = &mut self.log.tool_use {
            if !u.called.iter().any(|t| t == name) {
                u.called.push(name.to_string());
            }
        }
        if name == grants::REQUEST_TOOLS {
            // `run_command` only with the person's yes, on the approval card.
            let mut allowed = false;
            if let Some(tool) = self.grants.person_needed(input) {
                let op = SysOp::GrantTool {
                    name: tool.to_string(),
                    reason: input["reason"].as_str().unwrap_or_default().to_string(),
                };
                allowed = self
                    .state
                    .approvals
                    .ask(self.app, self.state, self.tid, "agent", &op)
                    .await;
            }
            let out = self.grants.by_name(input, allowed);
            self.log.rec.tool_requests = Some(self.grants.requests().to_vec());
            return out;
        }
        if name == grants::FIND_TOOLS {
            let clarifier = self.state.clarifier_in_use();
            let found = self
                .grants
                .by_purpose(
                    clarifier.as_deref(),
                    &self.state.http,
                    &self.convo.messages,
                    &self.request,
                    &self.language,
                    input,
                    ROUTE_WAIT,
                )
                .await;
            self.log.rec.tool_requests = Some(self.grants.requests().to_vec());
            return (found.content, found.is_error);
        }
        if name == READ_REFERENCE_APP {
            let id = input["id"].as_i64().unwrap_or(-1);
            if !self.convo.references.contains(&id) {
                return (
                    format!("App {id} was not named with /like-app in this conversation."),
                    true,
                );
            }
            let offset = input["offset"].as_u64().unwrap_or(0) as usize;
            return match self.state.cache.get(id) {
                Ok(Some(hit)) => (
                    tinker_core::like_app::read_part(id, &hit.html, offset),
                    false,
                ),
                Ok(None) => (format!("App {id} is no longer in the library."), true),
                Err(e) => (e.to_string(), true),
            };
        }
        if name == SET_CITATIONS {
            return match tools::citations(input) {
                Ok(list) => {
                    let n = list.as_array().map_or(0, Vec::len);
                    self.citations = Some(list.to_string());
                    // An interface shown in this same step is saved once the step ends.
                    if self.shown.is_none() {
                        self.save_citations();
                    }
                    (format!("{n} citations recorded with the app."), false)
                }
                Err(e) => (e, true),
            };
        }
        // An OpenUI app is shown as the HTML page that carries its program
        // (`tinker_core::openui`), so from here on it is an ordinary render.
        let mut program = None;
        let wrapped;
        let (name, input) = if name == RENDER_OPENUI {
            let on_screen = match &self.step_openui {
                Some(p) => p.clone(),
                None => agent::openui_on_screen(&self.convo.messages),
            };
            let code = input["code"].as_str().unwrap_or_default();
            let patch = input["patch"].as_bool().unwrap_or(false);
            let full = match tinker_core::openui::program(code, patch, on_screen.as_deref()) {
                Ok(full) => full,
                Err(e) => return (e, true),
            };
            let title = input["title"].as_str().unwrap_or_default();
            wrapped = json!({ "title": title, "html": tinker_core::openui::wrap(title, &full) });
            program = Some(full);
            (RENDER_UI, &wrapped)
        } else {
            (name, input)
        };
        let c = &mut *self.convo;
        let (content, is_error) = execute_tool(
            self.app,
            self.state,
            self.tid,
            name,
            input,
            &mut self.shown,
            &mut c.windows,
            &mut c.app,
            &mut self.log.rec,
            self.target,
        )
        .await;
        let content = if self.guard {
            match crate::privacy::scrub(self.state, &content) {
                Ok(c) => {
                    crate::privacy::record(self.state, self.tid, "tool", name, self.client, &c);
                    c
                }
                Err(e) => return (e, true),
            }
        } else {
            content
        };
        // Window 0 shows it only when it was not put in the target window.
        if name == RENDER_UI && !is_error && self.target.is_none() {
            self.step_openui = Some(program);
        }
        crate::debug::log(
            "tool",
            json!({ "task": self.tid, "name": name, "input": input, "result": content, "is_error": is_error }),
        );
        (content, is_error)
    }

    fn tools_finished(&mut self) -> bool {
        let Some((title, html)) = self.shown.take() else {
            if self.convo.windows != self.windows_before && !self.stats {
                save_windows(self.state, self.convo);
            }
            // apps_open put a saved app in the left window.
            return self.convo.app != self.app_before;
        };
        self.log.rec.renders += 1;
        self.log.rec.html_bytes = html.len() as i64;
        if !self.stats {
            remember(self.state, self.client, self.convo, &title, &html);
            self.log.rec.app_id = self.convo.app.as_ref().map(|a| a.0);
            save_windows(self.state, self.convo);
            self.save_citations();
        }
        true
    }

    fn granted_tools(&mut self) -> Vec<ToolSpec> {
        let added = self.grants.take_added();
        if !added.is_empty() {
            let names: Vec<&str> = added.iter().map(|s| s.name).collect();
            tinker_core::clarify::remember_offered(&mut self.convo.offered, &names);
            if let Some(u) = &mut self.log.tool_use {
                u.offered.extend(added.iter().map(|s| s.name.to_string()));
            }
            self.log.rec.tools_granted = Some(self.grants.granted().to_vec());
        }
        added
    }

    fn render_html(&mut self, html: String) -> bool {
        if self.convo.app.is_none() && self.state.may_create_apps().is_err() {
            return false;
        }
        // A request for an extra window: the page goes there, as with render_ui.
        if let Some(k) = self.target {
            let title = clean_title("", &html, "");
            let windows = &mut self.convo.windows;
            if put_window(
                self.app, self.state, self.tid, windows, k, title, html, None, false,
            )
            .is_err()
            {
                return false;
            }
            self.log.rec.renders += 1;
            if !self.stats {
                save_windows(self.state, self.convo);
            }
            return true;
        }
        let id = self.state.widgets.insert(self.tid, html.clone());
        emit(
            self.app,
            self.tid,
            "agent://render",
            json!({ "id": id, "title": "" }),
        );
        self.log.rec.renders += 1;
        self.log.rec.html_bytes = html.len() as i64;
        if !self.stats {
            remember(self.state, self.client, self.convo, "", &html);
            self.log.rec.app_id = self.convo.app.as_ref().map(|a| a.0);
            self.save_citations();
        }
        true
    }

    fn done(&mut self, text: &str, rendered: bool) {
        let text = if self.log.display.is_some() {
            self.log.flush_display();
            crate::privacy::reverse(self.state, text)
        } else {
            text.to_string()
        };
        emit(
            self.app,
            self.tid,
            "agent://done",
            json!({ "text": text, "rendered": rendered }),
        );
    }
}

/// Log the prompt and keep it with the conversation's requests.
fn record_prompt(state: &AppState, convo: &mut Conversation, rec: &mut TurnRecord, turn: &Turn) {
    convo.prompts.push(turn.typed.clone());
    // A slash command ("/" or "\") is never a request worth recalling.
    let command = turn.typed.trim_start().starts_with(['/', '\\']);
    convo.last_prompt_id = if turn.stats || command {
        None
    } else {
        state.cache.log_prompt(&turn.typed).ok()
    };
    rec.prompt_id = convo.last_prompt_id;
    // The conversation's first logged prompt is the root its follow-ups hang from (`/prompts-show`).
    if let Some(id) = convo.last_prompt_id {
        match convo.root_prompt_id {
            Some(root) => {
                let _ = state.cache.set_prompt_root(id, Some(root));
            }
            None => convo.root_prompt_id = Some(id),
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_tool(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    name: &str,
    input: &Value,
    shown: &mut Option<(String, String)>,
    windows: &mut Windows,
    current_app: &mut Option<(i64, String)>,
    rec: &mut TurnRecord,
    target: Option<usize>,
) -> (String, bool) {
    if input.get(INVALID_JSON_KEY).is_some() {
        return (
            "INVALID_JSON: the tool input was not valid JSON (it may have been cut off). Call the tool again with the complete input.".into(),
            true,
        );
    }
    if name == RENDER_UI {
        let Some(html) = input["html"].as_str().filter(|h| !h.trim().is_empty()) else {
            return ("Missing `html`.".into(), true);
        };
        // Someone who may not add apps can change the one on screen, never start another.
        if current_app.is_none() {
            if let Err(e) = state.may_create_apps() {
                return (format!("{e} Tell the user so in one sentence."), true);
            }
        }
        let title = clean_title(input["title"].as_str().unwrap_or_default(), html, "");
        // Window 0 is a new version of the library app it shows, which keeps its name.
        let title = match (target, current_app.as_ref()) {
            (None, Some((_, name))) => name.clone(),
            _ => title,
        };
        // A request for an extra window: the interface replaces what that
        // window showed (or opens it, when it is the next one); window 0 and
        // the library app the conversation is about stay as they are.
        if let Some(k) = target {
            return match put_window(
                app,
                state,
                task,
                windows,
                k,
                title.to_string(),
                html.to_string(),
                None,
                false,
            ) {
                Ok(()) => (
                    format!(
                        "The interface is now in window {k}, the window the user chose, in place of what it showed; window 0 is unchanged. {}",
                        screen_note(windows)
                    ),
                    false,
                ),
                Err(e) => (e, true),
            };
        }
        let id = state.widgets.insert(task, html.to_string());
        emit(
            app,
            task,
            "agent://render",
            json!({ "id": id, "title": title }),
        );
        *shown = Some((title.to_string(), html.to_string()));
        return ("The interface is now on screen.".into(), false);
    }
    if name == SPLIT_UI {
        return match split_ui(app, state, task, input, windows) {
            Ok(text) => (text, false),
            Err(e) => (e, true),
        };
    }
    if name == READ_WINDOW {
        // Window 0 shows what render_ui showed in this turn, or else the library app.
        let saved = current_app
            .as_ref()
            .filter(|_| shown.is_none())
            .and_then(|(id, _)| state.cache.get(*id).ok().flatten());
        let app = shown
            .as_ref()
            .map(|(t, h)| (t.as_str(), h.as_str()))
            .or(saved.as_ref().map(|a| (a.title.as_str(), a.html.as_str())));
        return match crate::screen::read_window(windows, input, app) {
            Ok(text) => (text, false),
            Err(e) => (e, true),
        };
    }
    if name == CREATE_THEME {
        let mut theme = match tools::theme_spec(input) {
            Ok(theme) => theme,
            Err(e) => return (e, true),
        };
        // A logo by address is downloaded here (after the usual approval for
        // the host), so the model never has to carry image bytes.
        if let Some(url) = input["logo_url"]
            .as_str()
            .map(str::trim)
            .filter(|u| !u.is_empty())
        {
            match fetch_logo(app, state, task, url, rec).await {
                Ok(uri) => theme["logo"] = json!(uri),
                Err(e) => return (e, true),
            }
        }
        let label = theme["name"].as_str().unwrap_or_default().to_string();
        let kept = crate::commands::themes::keep(state, &theme);
        emit(app, task, "agent://theme", theme);
        if let Err(e) = kept {
            return (format!("The theme \"{label}\" is applied, but it could not be saved to the user's account ({e}), so it may not appear on their other devices."), false);
        }
        return (format!("The theme \"{label}\" is saved and now applied. The user can switch back with /theme."), false);
    }
    if name == CREATE_DESIGN_SYSTEM {
        let ds = match tinker_core::design::design_system_spec(input) {
            Ok(ds) => ds,
            Err(e) => return (e, true),
        };
        let label = ds["name"].as_str().unwrap_or_default().to_string();
        if tinker_core::design::is_builtin_design_system(ds["id"].as_str().unwrap_or_default()) {
            return (
                format!("The name \"{label}\" is reserved. Choose another name."),
                true,
            );
        }
        if let Err(e) = crate::commands::design_systems::keep(state, &ds) {
            return (format!("The design system could not be saved ({e})."), true);
        }
        emit(app, task, "agent://design-system", json!({ "name": label }));
        return (format!("The design system \"{label}\" is saved in the user's library. They can review, edit or delete it in Tools > Design systems."), false);
    }
    if name == GET_DESIGN_SYSTEM {
        let wanted = input["name"].as_str().map(str::trim).unwrap_or_default();
        if !wanted.is_empty() {
            return match crate::commands::design_systems::find(state, wanted) {
                Ok(Some(ds)) => (tinker_core::design::design_system_text(&ds), false),
                Ok(None) => (format!("There is no design system called \"{wanted}\". Call get_design_system without a name to list them."), true),
                Err(e) => (e, true),
            };
        }
        return match crate::commands::design_systems::all(state) {
            Ok(list) if list.is_empty() => ("The user has no design systems yet.".into(), false),
            Ok(list) => (
                list.iter()
                    .map(|d| {
                        let s = |k: &str| d[k].as_str().unwrap_or_default().to_string();
                        format!("- {}: {}\n", s("name"), s("about"))
                    })
                    .collect(),
                false,
            ),
            Err(e) => (e, true),
        };
    }
    if name == EXPORT_PDF || name == EXPORT_PNG {
        activity(app, task, tool_label(name));
        let made = if name == EXPORT_PDF {
            crate::pdf::export_app(app, state, task, input).await
        } else {
            crate::pdf::export_png(app, state, task, input).await
        };
        return match made {
            Ok(v) => (v.to_string(), false),
            Err(e) => (e, true),
        };
    }
    // The assistant's `apps_open` (a widget's goes through `widget_op` instead).
    if name == "apps_open" {
        return match open_app(app, state, task, input, windows, current_app) {
            Ok(text) => (text, false),
            Err(e) => (e, true),
        };
    }
    let shared = state.cache.folders();
    let mut op = match SysOp::parse(name, input, &shared) {
        Ok(op) => op,
        Err(e) => return (e, true),
    };
    // A web answer comes back in base64 whatever was asked, so a picture can be
    // shrunk for the model's context (`image_fit::for_model` turns text back).
    let web_asked_base64 = match &mut op {
        SysOp::Http { base64, .. } => Some(std::mem::replace(base64, true)),
        _ => None,
    };
    if let Some(refused) = crate::privacy::blocks_raw_read(state, &op) {
        return (refused, true);
    }
    let asked = Instant::now();
    let allowed = state.approvals.ask(app, state, task, "agent", &op).await;
    rec.wait_ms += ms(asked.elapsed());
    if !allowed {
        return ("The user denied this action.".into(), true);
    }
    activity(app, task, &label_of(name));
    match op.execute(state).await {
        Ok(v) if matches!(op, SysOp::Browse { .. }) => {
            emit(app, task, "browser://open", json!({ "url": v["url"] }));
            (
                format!(
                    "Opened {} in the browser view. The user can browse from there; keep any reply to one short sentence.",
                    v["url"]
                ),
                false,
            )
        }
        Ok(v) => {
            // What a database gives the model, as its privacy setting says.
            let v = match &op {
                SysOp::Connector {
                    connector,
                    tool,
                    args,
                    ..
                } => match crate::privacy::model_result(state, connector, tool, args, v).await {
                    Ok(v) => v,
                    Err(e) => return (e, true),
                },
                SysOp::Http { .. } => {
                    let max = crate::config::clamp_web_image_kb(
                        state.config.lock().unwrap().web_image_kb,
                    ) as usize
                        * 1024;
                    let asked = web_asked_base64.unwrap_or(false);
                    let v = match tokio::task::spawn_blocking(move || {
                        tools::image_fit::for_model(v, max, asked)
                    })
                    .await
                    {
                        Ok(v) => v,
                        Err(e) => return (format!("Could not read the answer: {e}"), true),
                    };
                    // A picture was fitted to its own limit: cutting it short would break it.
                    if v.get("encoding").is_some() {
                        let s = v.to_string();
                        let room = MAX_TOOL_RESULT_BYTES + v["body"].as_str().map_or(0, str::len);
                        return (tools::truncate(&s, room), false);
                    }
                    v
                }
                _ => v,
            };
            (
                tools::truncate(&v.to_string(), MAX_TOOL_RESULT_BYTES),
                false,
            )
        }
        Err(e) => (e, true),
    }
}

/// Download a logo image for `create_theme` and return it as a `data:` URI.
async fn fetch_logo(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    url: &str,
    rec: &mut TurnRecord,
) -> Result<String, String> {
    let op = SysOp::parse(
        "http_request",
        &json!({ "url": url, "encoding": "base64" }),
        &[],
    )?;
    let asked = Instant::now();
    let allowed = state.approvals.ask(app, state, task, "agent", &op).await;
    rec.wait_ms += ms(asked.elapsed());
    if !allowed {
        return Err("The user denied downloading the logo. Apply the theme without `logo_url` or with `logo_svg`.".into());
    }
    let v = op.execute(state).await?;
    if v["status"].as_u64() != Some(200) {
        return Err(format!(
            "The logo URL answered with status {}.",
            v["status"]
        ));
    }
    let bytes = base64::Engine::decode(
        &base64::engine::general_purpose::STANDARD,
        v["body"].as_str().unwrap_or_default(),
    )
    .map_err(|e| e.to_string())?;
    tools::image_data_uri(&bytes)
}

#[cfg(test)]
mod target_tests {
    use super::target_window;

    #[test]
    fn apps_go_to_the_selected_window_or_with_w_the_next() {
        // The app itself selected: window 0, or with /w window 1 (replaced when it is there).
        assert_eq!(target_window(0, 1, false, false), None);
        assert_eq!(target_window(0, 1, true, false), Some(1));
        assert_eq!(target_window(0, 3, true, false), Some(1));
        // Window 1 selected: window 1, or with /w window 2.
        assert_eq!(target_window(1, 3, false, false), Some(1));
        assert_eq!(target_window(1, 3, true, false), Some(2));
        // The last window selected: /w opens a new one after it.
        assert_eq!(target_window(2, 3, true, false), Some(3));
        // "/w below 1" places a new window wherever the selection is.
        assert_eq!(target_window(1, 3, true, true), Some(3));
        // A selection the screen no longer has counts as the app.
        assert_eq!(target_window(5, 2, false, false), None);
        assert_eq!(target_window(5, 2, true, false), Some(1));
    }
}
