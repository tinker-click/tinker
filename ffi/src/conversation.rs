//! A conversation with the model, run through the shared agent loop.
//!
//! The app shows interfaces itself and decides what the other tools do, so
//! only `render_ui` is handled here; every other tool call goes to the listener.

use crate::{failed, model::new_session_id, model::ready_client, CoreError, ModelSettings};
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};
use tinker_core::{
    agent::{self, Host, StreamSink},
    blocks::{self, Part},
    clarify::{self, Decided, Route, Routing},
    compose,
    grants::Grants,
    guide, library_tools, like_app,
    llm::{Message, StreamEvent, ToolSpec, Usage, INVALID_JSON_KEY},
    markers, openui, prompt,
    prompts::{Library, DEFAULT_ID, OPENUI_ID, SCHOLAR_ID},
    tools::{self, RENDER_OPENUI, RENDER_UI},
};
use tokio::sync::Notify;

/// One message from the user.
#[derive(uniffi::Record)]
pub struct TurnRequest {
    /// What the model gets: the request and any context (`errorContext`).
    pub text: String,
    /// The look of the app (colours, fonts, corners), described for the model; may be empty.
    pub theme: String,
    /// The interface language code (`en`, `de`, ...).
    pub language: String,
    /// What the device is, for the model (`iPhone`, `iPad`).
    pub device: String,
    /// How many windows are on screen (0 when nothing is), for the
    /// `<window_count/>` marker.
    pub windows: u32,
    /// Tools besides `render_ui` that the app can run (see `tinker_core::tools::specs`).
    pub tools: Vec<String>,
    /// The folder of the system prompt library (`PromptLibrary`): the prompt in
    /// use is built from its parts for every request, as on the desktop.
    pub prompts_folder: String,
    /// Have the prompt clarifier compose the prompt from only the parts and
    /// tools a request needs (the desktop's automatic prompt mode,
    /// experimental) rather than send all of them.
    pub auto_prompt: bool,
    /// The shared folders the person chose (their names), for the folder tools.
    pub folders: Vec<String>,
    /// Answer with the Scholar guide, which cites its sources, and offer
    /// `set_citations` (the desktop's `/scholar`). It stays on for the
    /// conversation, as does Scholar being the prompt in use.
    pub scholar: bool,
    /// The design system new apps use, as a section of the system prompt
    /// (`designPromptSection`); empty when none is selected.
    pub design: String,
    /// Answer with the OpenUI guide and offer `render_openui` (the desktop's
    /// `/open-ui`); it stays on for the conversation.
    pub office: bool,
    /// A statistics report: no Scholar or OpenUI, whatever the prompt in use.
    pub stats: bool,
    /// Tools of the connectors the person set up (MCP servers), besides the ones named in `tools`.
    pub connector_tools: Vec<ConnectorTool>,
    /// What the system prompt says about those connectors, one line each.
    pub connector_notes: String,
    /// The prompt clarifier the server gives (TypeSafe's Jev), if any: it picks
    /// the conversation's system prompt (Chat, Scholar, OpenUI or the prompt in
    /// use) for its first request, and again while it says Chat.
    pub clarifier: Option<Arc<crate::coach::Clarifier>>,
    /// Saved apps this request names with `/like-app`: their pages go to the
    /// model with it (`tinker_core::like_app::context`).
    pub references: Vec<ReferenceApp>,
    /// Offer `read_reference_app`: apps were named with `/like-app` earlier in
    /// the conversation (or in this request).
    pub reference_tool: bool,
    /// Send long pictures written into an app's code to the model as short
    /// placeholders, put back in what it writes (`tinker_core::llm::stubs`; the
    /// desktop's "Leave app pictures out of the context").
    #[uniffi(default = false)]
    pub stub_images: bool,
    /// Pictures attached to the request (chips in the message box), sent to the
    /// model ahead of its text, each after a line naming it (the desktop's
    /// `send_message` `images`). At most `tinker_core::agent::MAX_IMAGES`.
    #[uniffi(default = [])]
    pub images: Vec<TurnImage>,
    /// The `/model-tools` review (`tools_review_key`): once the prompt
    /// clarifier has picked the tools, ask the listener which to offer
    /// (`TurnListener::review_tools`) before the model is asked.
    #[uniffi(default = false)]
    pub review_tools: bool,
    /// The `/prompt-select-system` review (`parts_review_key`), in the
    /// automatic mode: once the prompt clarifier has composed the prompt (and
    /// the tools were reviewed), ask the listener which parts to send
    /// (`TurnListener::review_parts`) before the model is asked.
    #[uniffi(default = false)]
    pub review_parts: bool,
}

/// A part of the prompt with a heading, for `TurnListener::review_parts`: its
/// index among the prompt's parts, its heading and level (1 for `#`), whether
/// the prompt clarifier picked it, and what it said of it.
#[derive(Debug, Clone, uniffi::Record)]
pub struct PromptPartChoice {
    pub index: u32,
    pub title: String,
    pub level: u32,
    pub selected: bool,
    pub said: Option<ClarifierSaid>,
}

/// What the prompt clarifier said of a tool or a part of the prompt, for the
/// reviews: its chance that the request needs it, when it was asked, and what
/// was decided (`note`, as `clarify::Said`: `needed`, `not_needed`, `silent`,
/// `unanswered`, `used`, `kept`, `always`, `shows`, `other_shows`, `inside`,
/// `windows`, `no_tools`, `guide`).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ClarifierSaid {
    pub p: Option<f64>,
    pub note: String,
}

impl From<&clarify::Said> for ClarifierSaid {
    fn from(s: &clarify::Said) -> Self {
        Self {
            p: s.p,
            note: s.note.into(),
        }
    }
}

/// A picture attached to a request: JPEG, PNG, GIF or WebP, base64.
#[derive(Clone, uniffi::Record)]
pub struct TurnImage {
    pub media_type: String,
    pub data: String,
    /// The name its chip shows (what the user calls it).
    pub name: Option<String>,
    /// The name of the stored file it came from, when it is one.
    pub stored: Option<String>,
}

impl From<TurnImage> for agent::Image {
    fn from(i: TurnImage) -> Self {
        agent::Image {
            media_type: i.media_type,
            data: i.data,
            name: i.name,
            stored: i.stored,
        }
    }
}

/// A saved app named with `/like-app`.
#[derive(Clone, uniffi::Record)]
pub struct ReferenceApp {
    pub id: i64,
    pub title: String,
    pub prompt: String,
    pub html: String,
}

/// A saved app a `/like-app` name may refer to.
#[derive(uniffi::Record)]
pub struct NamedApp {
    pub id: i64,
    pub title: String,
    pub prompt: String,
}

/// What a `/like-app` name refers to.
#[derive(uniffi::Enum)]
pub enum LikeMatch {
    One {
        id: i64,
    },
    /// Several fit as well as each other: the person picks one.
    Several {
        ids: Vec<i64>,
    },
    None,
}

/// The saved app a `/like-app` name refers to (`apps`: most recently used first).
#[uniffi::export]
pub fn like_resolve(name: String, apps: Vec<NamedApp>) -> LikeMatch {
    let named: Vec<like_app::Named> = apps
        .iter()
        .map(|a| like_app::Named {
            id: a.id,
            title: &a.title,
            prompt: &a.prompt,
        })
        .collect();
    match like_app::resolve(&name, &named) {
        like_app::Match::One(id) => LikeMatch::One { id },
        like_app::Match::Several(ids) => LikeMatch::Several { ids },
        like_app::Match::None => LikeMatch::None,
    }
}

/// What `read_reference_app` answers: the page from `offset` on.
#[uniffi::export]
pub fn read_reference_part(id: i64, html: String, offset: u64) -> String {
    like_app::read_part(id, &html, offset as usize)
}

/// A tool of a connector (an MCP server): the model gets its name, what it does and its arguments.
#[derive(Clone, uniffi::Record)]
pub struct ConnectorTool {
    pub name: String,
    pub description: String,
    /// A JSON schema.
    pub schema: String,
}

#[derive(uniffi::Record)]
pub struct ToolOutcome {
    pub content: String,
    pub is_error: bool,
}

/// What a request cost and how it ended, for the library's statistics.
#[derive(Debug, Default, uniffi::Record)]
pub struct TurnStats {
    /// `ok`, `refused`, `error` or `cancelled`.
    pub outcome: String,
    /// The error, in words for the user (`error` and `refused`).
    pub error: Option<String>,
    pub provider: String,
    pub model: String,
    pub effort: String,
    pub steps: i64,
    pub tool_calls: i64,
    pub renders: i64,
    /// From the start of the request to the first streamed event.
    pub first_token_ms: Option<i64>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    /// The system prompt the request got: its id in the library, the marked
    /// sections it kept and a hash of its whole text (for the turn record).
    pub system_prompt: String,
    pub prompt_sections: Vec<String>,
    pub prompt_hash: String,
    /// The tools added during the request because the model asked for them
    /// (`request_tools`, `find_tools`), in order.
    pub tools_granted: Vec<String>,
    /// Every call of the request asking for tools, in order, as a JSON array
    /// (`tinker_core::grants::Grants::requests`): what the turn record keeps in
    /// `tool_requests`. Empty when the model called neither tool.
    pub tool_requests: String,
}

/// How a request reaches the app while it runs. Calls come from a background thread.
#[uniffi::export(callback_interface)]
pub trait TurnListener: Send + Sync {
    /// What the screen says it is doing ("Thinking…", "Building the interface…").
    fn on_activity(&self, label: String);
    /// More of the model's text answer.
    fn on_delta(&self, text: String);
    /// Show this interface (a complete HTML document).
    fn on_render(&self, title: String, html: String);
    /// Run a tool other than `render_ui`. `input` is JSON.
    fn execute_tool(&self, name: String, input: String) -> ToolOutcome;
    /// The request is done; `text` is the final answer (may be empty).
    fn on_done(&self, text: String, rendered: bool);
    /// With `TurnRequest::review_tools`: the tools the prompt clarifier picked
    /// (`selected`) and those it left out (`unselected`), with what it said of
    /// each (`said`, by name; a tool may have none). The engine waits here
    /// (on its own thread) for the tools to offer (`render_ui` too may be
    /// left out: the model then answers in words), or none to stop the request. The app says what is happening (no `on_activity`).
    fn review_tools(
        &self,
        selected: Vec<String>,
        unselected: Vec<String>,
        said: std::collections::HashMap<String, ClarifierSaid>,
    ) -> Option<Vec<String>>;
    /// With `TurnRequest::review_parts`: every part of the prompt with a
    /// heading, in order, whether the prompt clarifier picked it and what it
    /// said of it. The
    /// engine waits here for the indexes of the parts to send (a part inside
    /// one left out goes with it), or none to stop the request. The app says
    /// what is happening (no `on_activity`).
    fn review_parts(&self, parts: Vec<PromptPartChoice>) -> Option<Vec<u32>>;
}

/// Names and descriptions of a connector's tools live for the rest of the process (`ToolSpec`
/// holds `&'static str`); the same text is kept once, however often it is asked for.
fn intern(s: &str) -> &'static str {
    use std::{collections::HashMap, sync::OnceLock};
    static KEPT: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let mut kept = KEPT.get_or_init(Default::default).lock().unwrap();
    kept.entry(s.to_string())
        .or_insert_with(|| Box::leak(s.to_string().into_boxed_str()))
}

/// The built-in guide the model gets (shown in Settings, to edit or go back to).
#[uniffi::export]
pub fn default_system_prompt() -> String {
    prompt::default_base().to_string()
}

/// The section the app adds after the guide, about the device (shown in Settings).
#[uniffi::export]
pub fn environment_section(device: String) -> String {
    environment(&device, &[])
}

/// The sources of a `set_citations` call, checked, as the JSON array saved with
/// the app (`set_app_citations`).
#[uniffi::export]
pub fn check_citations(input: String) -> Result<String, CoreError> {
    let input: serde_json::Value = serde_json::from_str(&input).map_err(failed)?;
    tools::citations(&input)
        .map(|list| list.to_string())
        .map_err(failed)
}

/// Whether this app is an OpenUI app (an interface in openui-lang, which the
/// page runtime draws with the renderer; see `tinker_core::openui`).
#[uniffi::export]
pub fn is_openui(html: String) -> bool {
    openui::is_openui(&html)
}

/// A tool the model can be offered, for `/model-tools`.
#[derive(uniffi::Record)]
pub struct ModelToolInfo {
    pub name: String,
    /// What it does, the description the model gets.
    pub description: String,
}

/// These tools (the ones the app offers), as `/model-tools` lists them, in this order.
#[uniffi::export]
pub fn model_tool_infos(names: Vec<String>) -> Vec<ModelToolInfo> {
    let mut all: Vec<(String, String)> = tools::specs()
        .into_iter()
        .map(|s| (s.name.to_string(), s.description.to_string()))
        .collect();
    all.extend(
        tools::invites_specs()
            .into_iter()
            .map(|s| (s.name.to_string(), s.description.to_string())),
    );
    all.push((
        tools::SET_CITATIONS.into(),
        tools::citations_spec().description.into(),
    ));
    all.push((RENDER_OPENUI.into(), tools::openui_spec().description.into()));
    all.extend(
        library_tools::tools()
            .into_iter()
            .map(|t| (t.name.to_string(), t.description.to_string())),
    );
    names
        .into_iter()
        .filter_map(|n| {
            let (name, d) = all.iter().find(|(a, _)| *a == n)?;
            // One line: the description up to its first full stop.
            let d = d.split_whitespace().collect::<Vec<_>>().join(" ");
            let first = d
                .split_inclusive(". ")
                .next()
                .unwrap_or(&d)
                .trim()
                .to_string();
            Some(ModelToolInfo {
                name: name.clone(),
                description: first,
            })
        })
        .collect()
}

/// The `meta` key of the tools turned off in `/model-tools` (shared with the desktop).
#[uniffi::export]
pub fn tools_off_key() -> String {
    tinker_core::prompts::switches::KEY.to_string()
}

/// The `meta` key of the `/model-tools` review toggle (shared with the desktop):
/// `1` when on (`TurnRequest::review_tools`).
#[uniffi::export]
pub fn tools_review_key() -> String {
    tinker_core::prompts::switches::REVIEW_KEY.to_string()
}

/// What the model gets with the usage statistics report, before the statistics JSON.
#[uniffi::export]
pub fn stats_brief() -> String {
    prompt::STATS_BRIEF.to_string()
}

/// The facts the model gets about where it runs.
/// A marker a prompt's text may hold (`<now/>`…), with its value now, or none
/// when each request sets it (`<window_count/>`…).
#[derive(uniffi::Record)]
pub struct PromptMarker {
    pub name: String,
    pub value: Option<String>,
}

/// The markers there are, for the prompt editor: `device` as in `TurnRequest`,
/// `model` the one in use, `folders` the shared folders' names.
#[uniffi::export]
pub fn prompt_markers(device: String, model: String, folders: Vec<String>) -> Vec<PromptMarker> {
    marker_values(&device, &model, &folders)
        .into_iter()
        .map(|(name, value)| PromptMarker {
            name: name.to_string(),
            value: (!markers::PER_REQUEST.contains(&name) && !value.is_empty()).then_some(value),
        })
        .collect()
}

/// The value of every marker on this device; the ones a request sets
/// (`markers::PER_REQUEST`) are left empty, for the request to fill.
pub(crate) fn marker_values(
    device: &str,
    model: &str,
    folders: &[String],
) -> Vec<(&'static str, String)> {
    let folders: Vec<&str> = folders.iter().map(String::as_str).collect();
    markers::values(&markers::Facts {
        windows: 0,
        language: "",
        theme: "",
        model,
        os: if device.contains("Android") {
            "Android"
        } else {
            "iOS"
        },
        shell: "",
        home: "",
        folders: &folders,
        tools: &[],
    })
}

fn environment(device: &str, folders: &[String]) -> String {
    let device = match device.trim() {
        "" => "iPhone or iPad",
        d => d,
    };
    // The app this is: the device names the platform (`Android tablet`, `iPad`, …).
    let app = if device.contains("Android") {
        "the Tinker Android app"
    } else {
        "the Tinker iOS app"
    };
    let mut out = format!(
        "# Environment\n- Device: {device} ({app}). The interface fills a touch screen, so make controls comfortable to tap, let the layout adapt to the width, and let content that does not fit scroll rather than cutting it off.\n- There is no shell and no file system on the device beyond the shared folders below, so `readFile`, `writeFile`, `listDir`, `run` and connectors (other than the app library) are not available; use only the tools you are given. Apps can use `tinker.folder` (the shared folders), `tinker.storage`, `tinker.ask`, `tinker.fetch` (after the user allows the host), `tinker.browse`, `tinker.files` (stored files: save, list, read, open, export to the share sheet, delete), the camera and microphone, MIDI devices through the standard Web MIDI API, and speech (`tk.speech`: the system voices, and dictation once the user has downloaded a speech model in /speech), after the user allows them.\n- Today's date (UTC): {date}\n",
        date = prompt::today_utc(),
    );
    if folders.is_empty() {
        out.push_str("- Shared folders: none chosen (the folder tools are unavailable; the person adds folders in Settings)\n");
    } else {
        out.push_str("- Shared folders (use these names with the folder tools):\n");
        for f in folders {
            out.push_str(&format!("  - {f}\n"));
        }
    }
    out
}

/// What the permission prompt says an app-library tool call will do.
#[uniffi::export]
pub fn library_tool_describe(tool: String, args: String) -> String {
    let args: Value = serde_json::from_str(&args).unwrap_or(Value::Null);
    library_tools::describe(&tool, &args)
}

/// An app-library tool's name and whether it saves something, for every tool.
#[derive(Debug, uniffi::Record)]
pub struct LibraryToolInfo {
    pub name: String,
    pub title: String,
    pub writes: bool,
}

#[uniffi::export]
pub fn library_tool_infos() -> Vec<LibraryToolInfo> {
    library_tools::tools()
        .into_iter()
        .map(|t| LibraryToolInfo {
            name: t.name.into(),
            title: t.title.into(),
            writes: t.writes,
        })
        .collect()
}

/// What `tinker.connectors()` gives apps: the app library, ready to use.
#[uniffi::export]
pub fn connectors_summary() -> String {
    serde_json::json!({
        "connectors": [{
            "id": library_tools::ID,
            "name": library_tools::NAME,
            "ready": true,
            "tools": library_tools::tools().iter().map(|t| serde_json::json!({
                "name": t.name, "description": t.description, "schema": t.schema,
            })).collect::<Vec<_>>(),
        }]
    })
    .to_string()
}

/// A conversation with the model: its history and OpenCode session id.
#[derive(uniffi::Object)]
pub struct Conversation {
    messages: tokio::sync::Mutex<Vec<Message>>,
    session: Mutex<String>,
    /// Stops the request in progress (see `cancel`).
    stop: Mutex<Arc<Notify>>,
    /// A `/scholar` or `/open-ui` request started or refined the app on
    /// screen: its refinements keep that prompt.
    scholar: Mutex<bool>,
    office: Mutex<bool>,
    /// Whether the prompt clarifier still picks the system prompt (`route`).
    routing: Mutex<Routing>,
    /// The extra window the next request is for (`set_render_window`): what
    /// `render_ui` shows goes there, and the model is told so.
    render_window: Mutex<Option<u32>>,
    /// At most this many model calls per request (`set_max_steps`).
    max_steps: Mutex<usize>,
    /// As the desktop: the tools offered in this conversation so far, which
    /// stay offered (`clarify::remember_offered`).
    offered: Mutex<Vec<String>>,
}

impl Default for Conversation {
    fn default() -> Self {
        Self {
            messages: Default::default(),
            session: Mutex::new(new_session_id()),
            stop: Mutex::new(Arc::new(Notify::new())),
            scholar: Mutex::new(false),
            office: Mutex::new(false),
            routing: Mutex::new(Routing::default()),
            render_window: Mutex::new(None),
            max_steps: Mutex::new(agent::MAX_STEPS),
            offered: Mutex::new(Vec::new()),
        }
    }
}

/// The first 16 hex digits of the SHA-256 of a prompt's whole text.
fn short_hash(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes())[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// How long the prompt clarifier may take to pick a request's system prompt
/// before the usual choice stands.
const ROUTE_WAIT: std::time::Duration = std::time::Duration::from_millis(1200);

impl Conversation {
    /// As the desktop (`src-tauri/src/agent/turn.rs`): let the prompt clarifier
    /// pick the conversation's system prompt (`tinker_core::clarify::Routing`)
    /// for its first request. Scholar and OpenUI stay for the conversation, as
    /// when asked for with `/scholar` and `/open-ui`, which (like an OpenUI app
    /// on screen and a statistics report) decide it instead. There is no Chat
    /// route: requests are answered with an app.
    async fn route(&self, request: &TurnRequest, messages: &[Message]) {
        let decided = Decided {
            stats: request.stats,
            scholar: *self.scholar.lock().unwrap(),
            openui: *self.office.lock().unwrap(),
            openui_on_screen: agent::openui_on_screen(messages).is_some(),
        };
        let routing = *self.routing.lock().unwrap();
        let (routing, used) = clarify::pick(
            request.clarifier.as_deref().map(|c| c.inner()),
            &crate::model::http(),
            routing,
            messages.is_empty(),
            decided,
            request.text.trim(),
            &request.language,
            ROUTE_WAIT,
        )
        .await;
        *self.routing.lock().unwrap() = routing;
        match used {
            Some(Route::Scholar) => *self.scholar.lock().unwrap() = true,
            Some(Route::Form) => *self.office.lock().unwrap() = true,
            Some(Route::App) | None => {}
        }
    }
}

/// The tools a request is offered and the environment section of its prompt
/// (the device, the shared folders, the connectors): the built-in tools the app
/// asks for (`render_ui` always), Scholar's and OpenUI's when they apply, the
/// app library's and the connectors'. `Conversation::send` and the prompt test
/// both build a request's prompt from it.
pub(crate) fn offered(
    request: &TurnRequest,
    scholar: bool,
    openui: bool,
    references: bool,
) -> (Vec<ToolSpec>, String) {
    let wanted = |name: &str| name == RENDER_UI || request.tools.iter().any(|t| t == name);
    let mut specs: Vec<_> = tools::specs()
        .into_iter()
        .filter(|s| wanted(s.name))
        .collect();
    // No shared folder: the folder tools have nothing to work on.
    tools::without_folder_tools(&mut specs, request.folders.len());
    // The app library, as the desktop's "App library" connector.
    let library: Vec<_> = library_tools::tools()
        .into_iter()
        .filter(|t| wanted(t.name))
        .collect();
    // Invite codes: the app asks for them only for an administrator on a server (the
    // server refuses anyone else).
    specs.extend(tools::invites_specs().into_iter().filter(|s| wanted(s.name)));
    if scholar {
        specs.push(tools::citations_spec());
    }
    if references {
        specs.push(tools::read_reference_app_spec());
    }
    // OpenUI's tool, when the app lists it (it is not turned off in `/model-tools`).
    if openui && wanted(RENDER_OPENUI) {
        specs.push(tools::openui_spec());
    }
    let mut environment = environment(&request.device, &request.folders);
    if !library.is_empty() || !request.connector_tools.is_empty() {
        environment.push_str("\n# Connectors\n");
    }
    if !library.is_empty() {
        environment.push_str(&library_tools::prompt_line());
    }
    if !request.connector_tools.is_empty() {
        environment.push_str(&request.connector_notes);
        // The tools' names and arguments are the server's own: held to what the model APIs accept.
        specs.extend(request.connector_tools.iter().map(|t| {
            ToolSpec {
                name: intern(&t.name),
                description: intern(&t.description),
                schema: serde_json::from_str(&t.schema)
                    .unwrap_or_else(|_| serde_json::json!({"type": "object"})),
                eager: false,
            }
        }));
    }
    specs.extend(library.into_iter().map(|t| ToolSpec {
        name: t.name,
        description: t.description,
        schema: t.schema,
        eager: false,
    }));
    (specs, environment)
}

/// The prompt's parts: the saved ones, else (for a built-in prompt) its blocks.
pub(crate) fn prompt_parts(lib: &Library, id: &str) -> Vec<Part> {
    lib.parts(id).filter(|p| !p.is_empty()).unwrap_or_else(|| {
        blocks::parts_of(blocks::recipe(DEFAULT_ID).expect("the default prompt"))
    })
}

#[uniffi::export(async_runtime = "tokio")]
impl Conversation {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self::default()
    }

    /// Forget the history and start a new conversation.
    pub async fn reset(&self) {
        self.messages.lock().await.clear();
        *self.session.lock().unwrap() = new_session_id();
        *self.scholar.lock().unwrap() = false;
        *self.office.lock().unwrap() = false;
        *self.routing.lock().unwrap() = Routing::default();
        self.offered.lock().unwrap().clear();
    }

    /// Whether nothing has been said yet.
    pub async fn is_empty(&self) -> bool {
        self.messages.lock().await.is_empty()
    }

    /// Put a saved app on screen as if it had just been rendered, so the next
    /// messages refine it. `prompt` is the request that opened it; `extra` are
    /// the windows saved with it (1, 2, …).
    pub async fn seed_saved_app(
        &self,
        app_id: i64,
        title: String,
        html: String,
        prompt: String,
        extra: Vec<crate::ExtraWindow>,
    ) {
        let mut messages = self.messages.lock().await;
        agent::repair(&mut messages);
        let extra: Vec<(&str, &str)> = extra
            .iter()
            .map(|w| (w.title.as_str(), w.html.as_str()))
            .collect();
        agent::seed_screen(
            &mut messages,
            &prompt,
            &format!("library_{app_id}"),
            "reopened from the user's library of saved apps",
            "Reopened a saved version.",
            (&title, &html),
            &extra,
        );
    }

    /// Put a saved layout on screen as if it had just been rendered (window 0
    /// and the windows beside it), so the next messages can refine it.
    pub async fn seed_layout(
        &self,
        title: String,
        html: String,
        prompt: String,
        extra: Vec<crate::ExtraWindow>,
    ) {
        let mut messages = self.messages.lock().await;
        agent::repair(&mut messages);
        let extra: Vec<(&str, &str)> = extra
            .iter()
            .map(|w| (w.title.as_str(), w.html.as_str()))
            .collect();
        agent::seed_screen(
            &mut messages,
            &prompt,
            &format!("layout_{}", new_session_id()),
            "opened from one of the user's saved layouts",
            "Opened a saved layout.",
            (&title, &html),
            &extra,
        );
    }

    /// The person opened saved app `app_id` in window `index` beside the app
    /// (Open Beside): the history gets it as if the model had, so follow-ups
    /// know it is there. `note` describes the screen (`Screen::note`).
    pub async fn record_opened_window(
        &self,
        app_id: i64,
        prompt: String,
        index: u32,
        title: String,
        html: String,
        note: String,
    ) {
        let mut messages = self.messages.lock().await;
        agent::repair(&mut messages);
        agent::record_opened_window(
            &mut messages,
            &prompt,
            &format!("library_window_{app_id}"),
            index as usize,
            &title,
            &html,
            &note,
        );
    }

    /// The extra window (1, 2, …) the next requests are for, or none for the
    /// app itself: an interface `render_ui` shows then goes there, in place of
    /// what it showed, and the model hears that window 0 stays as it is. The
    /// app puts it there when `on_render` arrives.
    pub fn set_render_window(&self, window: Option<u32>) {
        *self.render_window.lock().unwrap() = window.filter(|&w| w > 0);
    }

    /// The limit on model calls per request, from the provider's login (at
    /// least 1, at most 1000, as on the desktop). `agent::MAX_STEPS` until set.
    pub fn set_max_steps(&self, steps: u32) {
        *self.max_steps.lock().unwrap() = (steps as usize).clamp(1, 1000);
    }

    /// The person changed the screen outside a request (closed the app in a
    /// window, added an empty window): the model hears of it with the next
    /// request. Nothing is said before the conversation has started.
    pub async fn note_screen_change(&self, text: String) {
        let mut messages = self.messages.lock().await;
        if messages.is_empty() {
            return;
        }
        agent::repair(&mut messages);
        agent::push_user_text(&mut messages, text);
    }

    /// Stop the request in progress, if any. `send` then returns with the
    /// outcome `cancelled`.
    pub fn cancel(&self) {
        self.stop.lock().unwrap().notify_one();
    }

    /// Process one message. Returns once the model ends its turn (or it fails,
    /// or `cancel` stops it); the answer and any interface arrive through
    /// `listener` meanwhile. Throws only when the request cannot start (no
    /// model, no key), which is not worth recording.
    pub async fn send(
        &self,
        settings: ModelSettings,
        request: TurnRequest,
        listener: Box<dyn TurnListener>,
    ) -> Result<TurnStats, CoreError> {
        // Refused before anything starts, as the desktop's `send_message` does.
        let images: Vec<agent::Image> = request.images.iter().cloned().map(Into::into).collect();
        agent::check_images(&images).map_err(|reason| CoreError::Failed { reason })?;
        let session = self.session.lock().unwrap().clone();
        let client = ready_client(&settings, Some(&session))?;
        let stop = Arc::new(Notify::new());
        *self.stop.lock().unwrap() = stop.clone();
        let lib = Library::at(PathBuf::from(&request.prompts_folder));
        let mut messages = tokio::select! {
            m = self.messages.lock() => m,
            _ = stop.notified() => return Err(failed("Cancelled.")),
        };
        // As the desktop: Scholar or OpenUI asked for with `/scholar` or
        // `/open-ui` (kept for the refinements of what they built), or picked by
        // the prompt clarifier (`route`), or the prompt in use; an explicit
        // `/open-ui` wins over Scholar in use. The clarifier may also pick Chat.
        {
            let mut s = self.scholar.lock().unwrap();
            let mut o = self.office.lock().unwrap();
            *s |= request.scholar;
            *o |= request.office;
        }
        // The automatic mode: no prompt is picked; the prompt clarifier
        // composes the whole prompt from every prompt's parts and every tool
        // (below). `/stats` is sent whole.
        let composed = request.auto_prompt && !request.stats;
        if !composed {
            self.route(&request, &messages).await;
        }
        let (asked_scholar, office) = (*self.scholar.lock().unwrap(), *self.office.lock().unwrap());
        let default_id = lib.default_id();
        let openui_on_screen = agent::openui_on_screen(&messages).is_some();
        let scholar = composed
            || (!request.stats && (asked_scholar || (default_id == SCHOLAR_ID && !office)));
        let references = !request.references.is_empty() || request.reference_tool;
        // OpenUI: asked for with `/open-ui`, the prompt in use, or an OpenUI app
        // on screen (its refinements keep the prompt that knows the language).
        let openui =
            composed || (!request.stats && (office || openui_on_screen || default_id == OPENUI_ID));
        let (mut specs, environment) = offered(&request, scholar, openui, references);
        // No shared folder: `offered` left out the folder tools, and the
        // prompt's section about them goes too.
        let no_folders = request.folders.is_empty();
        // One tool shows the app, never both: in the automatic mode the prompt
        // clarifier picks it (below), otherwise it is OpenUI's with the OpenUI prompt.
        if !composed {
            tools::one_to_show(&mut specs, openui);
        }
        // As the desktop: in the manual mode the prompt clarifier may rule out
        // tool sections this request does not need; the automatic mode has it
        // pick each part and tool below.
        let called = clarify::called_tools(&messages);
        // As the desktop: the tools earlier requests were offered stay, so the
        // cached prefix stays the same.
        let earlier_offered = clarify::stays_offered(&self.offered.lock().unwrap());
        let stays = |name: &str| earlier_offered.iter().any(|t| t == name);
        let clarifier = request.clarifier.as_deref().map(|c| c.inner());
        // With the `/model-tools` review on, every tool that could be offered, to
        // show the ones the prompt clarifier leaves out below and turn them back on.
        let review = request.review_tools && !request.stats;
        // Also the tools the model can ask for during the request (`grants`).
        let available = specs.clone();
        // What the prompt clarifier said of each tool, for the review.
        let mut said = Vec::new();
        let trimmed = if request.stats || composed {
            false
        } else {
            let names: Vec<&str> = specs.iter().map(|s| s.name).collect();
            let (dropped, of_each) = clarify::pick_tools_said(
                clarifier,
                &crate::model::http(),
                &names,
                &called,
                request.text.trim(),
                &request.language,
                ROUTE_WAIT,
            )
            .await;
            said = of_each;
            // The reference app's tool, and those offered earlier in the
            // conversation, stay whatever it says.
            let kept = |name: &str| name == tools::READ_REFERENCE_APP || stays(name);
            for (name, s) in &mut said {
                if kept(name) && dropped.contains(name) {
                    s.note = "kept";
                }
            }
            let dropped: Vec<String> = dropped.into_iter().filter(|d| !kept(d)).collect();
            specs.retain(|s| !dropped.iter().any(|d| d == s.name));
            no_folders || !dropped.is_empty()
        };
        // The prompt's parts, built for this request as the desktop does: all
        // of them in the manual prompt mode (its default), or those the prompt
        // clarifier composes it from (the automatic mode, experimental).
        let (id, parts, manual) = if composed {
            let pool = compose::pool_of(&lib, false);
            (pool.id, pool.parts, pool.manual)
        } else {
            let id = if scholar {
                SCHOLAR_ID.to_string()
            } else if openui {
                OPENUI_ID.to_string()
            } else {
                default_id.clone()
            };
            let parts = prompt_parts(&lib, &id);
            (id, parts, Vec::new())
        };
        let texts: Vec<&str> = parts.iter().map(Part::text).collect();
        let mut composition = None;
        // The request is not told how many windows are on screen (only the
        // `<window_count/>` marker is), so the sections for several windows are left out.
        let mut built = if composed {
            let tools: Vec<(&str, &str)> = specs.iter().map(|s| (s.name, s.description)).collect();
            let earlier = compose::earlier(&messages);
            // As the desktop: Scholar's and OpenUI's tools stay when asked for
            // (or an OpenUI app is on screen); without Jev's answer they are
            // not offered.
            let mut keep = Vec::new();
            let mut extra = Vec::new();
            if references {
                keep.push(tools::READ_REFERENCE_APP);
            }
            for (name, asked) in [
                (tools::SET_CITATIONS, asked_scholar),
                (openui::RENDER_OPENUI, office || openui_on_screen),
            ] {
                if asked || stays(name) {
                    keep.push(name);
                } else {
                    extra.push(name);
                }
            }
            for t in &earlier_offered {
                if !keep.contains(&t.as_str()) {
                    keep.push(t);
                }
            }
            let c = compose::compose(
                clarifier,
                &crate::model::http(),
                &texts,
                &tools,
                &compose::Request {
                    text: request.text.trim(),
                    lang: &request.language,
                    earlier: &earlier,
                    called: &called,
                    keep: &keep,
                    extra: &extra,
                    windows: false,
                    manual: &manual,
                },
                ROUTE_WAIT,
            )
            .await;
            specs.retain(|s| {
                s.name == tools::READ_REFERENCE_APP || !c.dropped.iter().any(|d| d == s.name)
            });
            let built = c.built.clone();
            said = c.tools_said.clone();
            composition = Some(c);
            built
        } else if trimmed {
            let offered: Vec<&str> = specs.iter().map(|s| s.name).collect();
            guide::whole_parts_offered(&texts, &offered, false)
        } else {
            guide::whole_parts(&texts, false)
        };
        // As the desktop: the person sees the tools picked for this request and
        // the others, and says which to offer. In the manual mode the tool
        // sections follow; in the automatic mode the parts stay those the
        // prompt clarifier picked.
        if review {
            let selected: Vec<String> = specs.iter().map(|s| s.name.to_string()).collect();
            let unselected: Vec<String> = available
                .iter()
                .map(|s| s.name.to_string())
                .filter(|n| !selected.contains(n))
                .collect();
            let total = selected.len() + unselected.len();
            let shown = tools::SHOW_APP
                .into_iter()
                .find(|t| selected.iter().any(|s| s == t))
                .unwrap_or(RENDER_UI);
            let said = said
                .iter()
                .map(|(name, s)| (name.clone(), ClarifierSaid::from(s)))
                .collect();
            let Some(mut on) = listener.review_tools(selected, unselected, said) else {
                return Ok(TurnStats {
                    provider: client.provider.key().into(),
                    model: client.model.clone(),
                    effort: client.effort.clone(),
                    outcome: "cancelled".into(),
                    ..Default::default()
                });
            };
            // Never both tools that show an app, and never neither.
            tools::one_to_show_reviewed(&mut on, shown);
            specs = available
                .iter()
                .filter(|s| on.iter().any(|t| t == s.name))
                .cloned()
                .collect();
            if !composed {
                let offered: Vec<&str> = specs.iter().map(|s| s.name).collect();
                built = if !no_folders && offered.len() == total {
                    guide::whole_parts(&texts, false)
                } else {
                    guide::whole_parts_offered(&texts, &offered, false)
                };
            } else if let Some(c) = composition.as_ref().filter(|_| on[0] != shown) {
                // The other tool shows the app: OpenUI's guide comes or goes with it.
                built = compose::reshown(&texts, c, &on[0]);
            }
        }
        // As the desktop: in the automatic mode the person sees the parts of
        // the prompt picked for this request (after the tools, which some
        // parts follow) and the others, and says which to send.
        if composed && request.review_parts {
            let said = composition
                .as_ref()
                .map(|c| c.parts_said.as_slice())
                .unwrap_or_default();
            let choices = compose::part_choices(&texts, &built, said)
                .into_iter()
                .map(|c| PromptPartChoice {
                    index: c.index as u32,
                    title: c.title,
                    level: c.level as u32,
                    selected: c.selected,
                    said: c.said.as_ref().map(ClarifierSaid::from),
                })
                .collect();
            let Some(on) = listener.review_parts(choices) else {
                return Ok(TurnStats {
                    provider: client.provider.key().into(),
                    model: client.model.clone(),
                    effort: client.effort.clone(),
                    outcome: "cancelled".into(),
                    ..Default::default()
                });
            };
            let on: Vec<usize> = on.into_iter().map(|i| i as usize).collect();
            built = compose::with_parts(&texts, &on);
        }
        // As the desktop: the tools left out of this request that the model can
        // still ask for, with `request_tools` and `find_tools`, offered only then.
        // The app leaves the tools turned off out of `request.tools`, so none of
        // them can be added.
        let grants = if request.stats {
            Grants::default()
        } else {
            Grants::new(&available, &specs, &[], &texts, &built)
        };
        if grants.any() {
            specs.extend(tinker_core::grants::specs());
        }
        let offered: Vec<&str> = specs.iter().map(|s| s.name).collect();
        if !request.stats {
            clarify::remember_offered(&mut self.offered.lock().unwrap(), &offered);
        }
        let values = marker_values(&request.device, &client.model, &request.folders)
            .into_iter()
            .map(|(name, value)| match name {
                "window_count" => (name, request.windows.to_string()),
                "language" => (name, markers::language_name(&request.language)),
                "theme" if !request.theme.trim().is_empty() => (name, request.theme.clone()),
                "tools" if !offered.is_empty() => (name, offered.join(", ")),
                _ => (name, value),
            })
            .collect::<Vec<_>>();
        let mut system = prompt::compose(
            &markers::fill(&built.text, &values),
            &environment,
            &request.theme,
            &request.language,
        );
        system.push_str(&request.design);
        agent::repair(&mut messages);
        let refs: Vec<like_app::RefApp> = request
            .references
            .iter()
            .map(|r| like_app::RefApp {
                id: r.id,
                title: r.title.clone(),
                prompt: r.prompt.clone(),
                html: r.html.clone(),
            })
            .collect();
        let text = format!("{}{}", request.text, like_app::context(&refs));
        let mut host = MobileHost {
            messages: &mut messages,
            sink: Sink {
                listener: listener.as_ref(),
                thinking_shown: false,
                started: Instant::now(),
                first_token_ms: None,
            },
            rendered: false,
            step_openui: None,
            window: *self.render_window.lock().unwrap(),
            stub_images: request.stub_images,
            grants,
            clarifier,
            request: request.text.trim().to_string(),
            language: request.language.clone(),
            stats: TurnStats {
                provider: client.provider.key().into(),
                model: client.model.clone(),
                effort: client.effort.clone(),
                system_prompt: id,
                prompt_sections: built.sections,
                prompt_hash: short_hash(&blocks::join(&parts)),
                ..Default::default()
            },
        };
        let max_steps = *self.max_steps.lock().unwrap();
        let result = tokio::select! {
            r = agent::run_with_images(&mut host, &client, &system, &specs, text, images, max_steps) => Some(r),
            _ = stop.notified() => None,
        };
        clarify::remember_offered(&mut self.offered.lock().unwrap(), host.grants.granted());
        let mut stats = std::mem::take(&mut host.stats);
        stats.first_token_ms = host.sink.first_token_ms;
        match result {
            Some(Ok(())) => stats.outcome = "ok".into(),
            Some(Err(e)) => {
                stats.outcome = if e.starts_with("The model declined") {
                    "refused"
                } else {
                    "error"
                }
                .into();
                stats.error = Some(e);
            }
            None => stats.outcome = "cancelled".into(),
        }
        Ok(stats)
    }
}

struct Sink<'a> {
    listener: &'a dyn TurnListener,
    thinking_shown: bool,
    started: Instant,
    first_token_ms: Option<i64>,
}

impl StreamSink for Sink<'_> {
    fn event(&mut self, ev: StreamEvent<'_>) {
        if self.first_token_ms.is_none() {
            self.first_token_ms = Some(self.started.elapsed().as_millis() as i64);
        }
        match ev {
            StreamEvent::Text(t) => {
                self.thinking_shown = false;
                self.listener.on_delta(t.to_string());
            }
            StreamEvent::Thinking if !self.thinking_shown => {
                self.thinking_shown = true;
                self.listener.on_activity("Thinking…".into());
            }
            StreamEvent::Thinking => {}
            StreamEvent::ToolStart(name) => {
                self.listener.on_activity(tools::tool_label(name).into())
            }
            // The mobile apps show an interface once its call is complete.
            StreamEvent::ToolInput { .. } => {}
        }
    }
}

struct MobileHost<'a> {
    messages: &'a mut Vec<Message>,
    sink: Sink<'a>,
    /// `render_ui` showed something during this step.
    rendered: bool,
    /// The program of the OpenUI app shown during this step (`Some(None)`:
    /// an HTML interface replaced it), so a patch in the same step merges
    /// into it; none before anything was shown.
    step_openui: Option<Option<String>>,
    /// The extra window this request is for (`set_render_window`).
    window: Option<u32>,
    /// `TurnRequest::stub_images`.
    stub_images: bool,
    /// The tools the model can still ask for, and those it was given.
    grants: Grants,
    /// What `find_tools` asks: the prompt clarifier, the request and its language.
    clarifier: Option<&'a clarify::Clarifier>,
    request: String,
    language: String,
    stats: TurnStats,
}

impl MobileHost<'_> {
    /// Keep the calls asking for tools so far for the turn's record.
    fn note_requests(&mut self) {
        self.stats.tool_requests =
            serde_json::to_string(self.grants.requests()).unwrap_or_else(|_| "[]".into());
    }

    /// What the model hears once an interface is shown.
    fn shown_note(&self) -> String {
        match self.window {
            Some(k) => format!(
                "The interface is now in window {k}, in place of what it showed; window 0 and the other windows stay as they are."
            ),
            None => "The interface is now on screen.".into(),
        }
    }
}

impl Host for MobileHost<'_> {
    fn parts(&mut self) -> (&mut Vec<Message>, &mut dyn StreamSink) {
        (self.messages, &mut self.sink)
    }

    fn stub_images(&self) -> bool {
        self.stub_images
    }

    fn step_started(&mut self) {
        self.stats.steps += 1;
        self.sink.thinking_shown = true;
        self.sink.listener.on_activity("Thinking…".into());
    }

    fn usage(&mut self, u: Usage) {
        self.stats.input_tokens += u.input;
        self.stats.output_tokens += u.output;
        self.stats.cache_read_tokens += u.cache_read;
        self.stats.cache_write_tokens += u.cache_write;
    }

    fn tools_started(&mut self, count: usize) {
        self.stats.tool_calls += count as i64;
        self.step_openui = None;
    }

    async fn execute_tool(&mut self, name: &str, input: &Value) -> (String, bool) {
        if input.get(INVALID_JSON_KEY).is_some() {
            return (
                "INVALID_JSON: the tool input was not valid JSON (it may have been cut off). Call the tool again with the complete input.".into(),
                true,
            );
        }
        let listener = self.sink.listener;
        // `run_command` (`grants::PERSON_ONLY`) is never added here: the apps cannot run it.
        if name == tinker_core::grants::REQUEST_TOOLS {
            let out = self.grants.by_name(input, false);
            self.note_requests();
            return out;
        }
        if name == tinker_core::grants::FIND_TOOLS {
            listener.on_activity(tools::tool_label(name).into());
            let found = self
                .grants
                .by_purpose(
                    self.clarifier,
                    &crate::model::http(),
                    &*self.messages,
                    &self.request,
                    &self.language,
                    input,
                    ROUTE_WAIT,
                )
                .await;
            self.note_requests();
            return (found.content, found.is_error);
        }
        if name == RENDER_UI {
            let Some(html) = input["html"].as_str().filter(|h| !h.trim().is_empty()) else {
                return ("Missing `html`.".into(), true);
            };
            let title = input["title"].as_str().unwrap_or_default().trim();
            listener.on_render(title.to_string(), html.to_string());
            self.rendered = true;
            self.stats.renders += 1;
            self.step_openui = Some(None);
            return (self.shown_note(), false);
        }
        if name == RENDER_OPENUI {
            // An OpenUI app is shown as the HTML page that carries its program
            // (`tinker_core::openui`), so for the app it is an ordinary render.
            let on_screen = match &self.step_openui {
                Some(p) => p.clone(),
                None => agent::openui_on_screen(&*self.messages),
            };
            let code = input["code"].as_str().unwrap_or_default();
            let patch = input["patch"].as_bool().unwrap_or(false);
            let program = match openui::program(code, patch, on_screen.as_deref()) {
                Ok(p) => p,
                Err(e) => return (e, true),
            };
            let title = input["title"].as_str().unwrap_or_default().trim();
            listener.on_render(title.to_string(), openui::wrap(title, &program));
            self.rendered = true;
            self.stats.renders += 1;
            self.step_openui = Some(Some(program));
            return (self.shown_note(), false);
        }
        listener.on_activity(tools::tool_label(name).into());
        let out = listener.execute_tool(name.to_string(), input.to_string());
        (out.content, out.is_error)
    }

    fn tools_finished(&mut self) -> bool {
        std::mem::take(&mut self.rendered)
    }

    fn granted_tools(&mut self) -> Vec<ToolSpec> {
        let added = self.grants.take_added();
        if !added.is_empty() {
            self.stats.tools_granted = self.grants.granted().to_vec();
        }
        added
    }

    fn render_html(&mut self, html: String) -> bool {
        self.sink.listener.on_render(String::new(), html);
        self.stats.renders += 1;
        true
    }

    fn done(&mut self, text: &str, rendered: bool) {
        self.sink.listener.on_done(text.to_string(), rendered);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_names_the_device() {
        assert!(environment("iPad", &[]).contains("Device: iPad (the Tinker iOS app)"));
        assert!(environment("Android tablet", &[]).contains("(the Tinker Android app)"));
        assert!(environment("", &["photos".into()]).contains("  - photos"));
    }

    #[test]
    fn invite_tools_are_offered_only_when_the_app_asks_for_them() {
        let request = |tools: &[&str]| TurnRequest {
            text: "hi".into(),
            theme: String::new(),
            language: "en".into(),
            device: "iPad".into(),
            windows: 0,
            tools: tools.iter().map(|t| t.to_string()).collect(),
            prompts_folder: String::new(),
            auto_prompt: false,
            folders: vec![],
            scholar: false,
            design: String::new(),
            office: false,
            stats: false,
            connector_tools: vec![],
            connector_notes: String::new(),
            clarifier: None,
            references: vec![],
            reference_tool: false,
            stub_images: false,
            images: vec![],
            review_tools: false,
            review_parts: false,
        };
        let names = |r: &TurnRequest| -> Vec<&str> {
            offered(r, false, false, false).0.iter().map(|s| s.name).collect()
        };
        assert!(!names(&request(&["vfile_list"])).contains(&"invites_create"));
        let admin = request(&["invites_list", "invites_create"]);
        let offered = names(&admin);
        assert!(offered.contains(&"invites_list") && offered.contains(&"invites_create"));
        assert!(!offered.contains(&"invites_revoke"));
        assert_eq!(model_tool_infos(vec!["invites_show".into()]).len(), 1);
    }

    #[tokio::test]
    async fn seeding_makes_a_refinable_history() {
        let c = Conversation::new();
        assert!(c.is_empty().await);
        let extra = vec![crate::ExtraWindow {
            title: "Alarm".into(),
            html: "<p>a</p>".into(),
            shell: false,
        }];
        c.seed_saved_app(7, "Clock".into(), "<p>c</p>".into(), "clock".into(), extra)
            .await;
        {
            let m = c.messages.lock().await;
            assert_eq!(m.len(), 4);
            assert_eq!(m[1].content.len(), 2, "render_ui and split_ui");
        }
        c.record_opened_window(
            8,
            "w timer".into(),
            2,
            "Timer".into(),
            "<p>t</p>".into(),
            "3 windows".into(),
        )
        .await;
        assert_eq!(c.messages.lock().await.len(), 8);
        c.reset().await;
        assert!(c.is_empty().await);
    }
}
