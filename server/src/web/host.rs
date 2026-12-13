//! The agent loop's host for the web demo: the third one, beside the desktop's
//! (`src-tauri/src/agent/turn.rs`) and the mobile engine's (`ffi/src/conversation.rs`),
//! and much the smallest, because the demo has one window, no approvals and no tools
//! but `render_ui`.
//!
//! A turn runs in a task of its own and talks to the page only through `super::emit`, so
//! the page sees exactly the events it sees on the desktop.

use super::{emit, widgets, Browser, Web};
use serde_json::{json, Value};
use std::sync::Arc;
use tenkts_store::api::ModelLogin;
use tenkts_store::Store;
use tinker_core::{
    agent::{self, Host, StreamSink},
    library as lib,
    llm::{self, Message, StreamEvent, ToolSpec},
    prompt,
    provider::ProviderId,
    tools,
};
use tokio::task::AbortHandle;

/// The node Tinker for the web takes its model from, unless `TENKTS_WEB_NODE` names another.
const OFFICIAL_NODE: &str = "https://app.tinker.click";
/// How long the node has to answer when the server asks it for the model login.
const NODE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// What the demo tells the model about where its apps run. The desktop and the mobile
/// apps each have their own; this one is honest about having nothing but the sandbox.
const ENVIRONMENT: &str = "# Environment
- Host: Tinker in a web browser. The interface fills a window on a computer screen.
- There is no shell, no file system and no connectors here, and apps cannot reach the
  network: use only the tools you are given. Apps can use `tinker.storage` (persistent
  storage) and `tinker.ask` (a question to you), and any web API that needs nothing of the
  host.
- Today's date (UTC): {date}
";

/// One conversation, kept between turns.
#[derive(Default)]
pub(crate) struct Task {
    messages: Vec<Message>,
    /// The app on screen in this conversation: its library id and title.
    app: Option<(i64, String)>,
    /// The request that started the conversation, and the latest one.
    first: String,
    latest: String,
    /// The running turn, so Esc can stop it.
    abort: Option<AbortHandle>,
    /// This conversation's id for the provider (`x-opencode-session`, which OpenCode Go
    /// needs to route the request and to cache its prompt), made on its first turn.
    session: String,
}

/// A conversation id for the provider, as the desktop's `state::new_session_id` makes them.
fn new_session_id() -> String {
    format!("tenkts-{}", uuid::Uuid::new_v4().simple())
}

/// The Tinker node the model comes from, and what it gave us. Tinker for the web has no
/// provider of its own and no key: the model is the node's, as it is for anyone whose
/// account uses the server's model login, and nothing here can change it.
pub(crate) struct Node {
    /// `https://app.tinker.click`, or `TENKTS_WEB_NODE`.
    pub url: String,
    /// The login the node gave for our account; none when it gave none (no model login
    /// set there, an address it still wants confirmed, or a guest account).
    pub login: Option<ModelLogin>,
    /// Why there is no login, for the message the page shows.
    pub refused: Option<String>,
    /// With accounts on the node: whether it mails password resets (its `/v1/health`).
    pub mail: bool,
}

/// The node the model comes from. The official one unless `TENKTS_WEB_NODE` says otherwise.
fn node_url() -> String {
    std::env::var("TENKTS_WEB_NODE")
        .ok()
        .map(|v| v.trim().trim_end_matches('/').to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| OFFICIAL_NODE.to_string())
}

/// Ask the node for the model login, once, while the server starts. Blocking on purpose:
/// the page should know at its first `get_status` whether there is a model, rather than
/// find out when someone types.
pub(super) fn connect(accounts_on_node: bool) -> Node {
    let url = node_url();
    if accounts_on_node {
        // Nothing to ask for yet: each person's model login comes with their own sign-in.
        // Only check the node is there and speaks our protocol, and whether it mails.
        let (mail, refused) = match tenkts_store::ApiStore::open(&url, None) {
            Ok(node) => {
                eprintln!("web demo: people sign in with their accounts on {url}");
                (node.mail_enabled(), None)
            }
            Err(e) => {
                eprintln!("web demo: {url} cannot be reached now ({e}); signing in will retry");
                (false, None)
            }
        };
        return Node {
            url,
            login: None,
            refused,
            mail,
        };
    }
    let Some(token) = std::env::var("TENKTS_WEB_NODE_TOKEN")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
    else {
        return Node {
            url,
            login: None,
            refused: Some(
                "TENKTS_WEB_NODE_TOKEN is not set: Tinker for the web has no model until it                  holds a session on the node."
                    .into(),
            ),
            mail: false,
        };
    };
    let agent = ureq::AgentBuilder::new()
        .timeout(NODE_TIMEOUT)
        .user_agent(concat!("tinker-web/", env!("CARGO_PKG_VERSION")))
        .build();
    // The same call the desktop app makes: the login comes back with the node's own
    // `/v1/llm` address as its base url and the session token as its key, so every model
    // call is the node's to meter and charge.
    let call = agent
        .get(&format!("{url}/v1/model-login"))
        .set("Authorization", &format!("Bearer {token}"))
        .call();
    let (login, refused) = match call {
        // 204: the node has no model for this account.
        Ok(r) if r.status() == 204 => (
            None,
            Some(format!("{url} gave this account no model login.")),
        ),
        Ok(r) => match r.into_json::<ModelLogin>() {
            Ok(login) => (Some(login), None),
            Err(e) => (
                None,
                Some(format!("{url} answered with no model login: {e}")),
            ),
        },
        Err(ureq::Error::Status(401, _)) => (
            None,
            Some(format!("{url} refused the token in TENKTS_WEB_NODE_TOKEN.")),
        ),
        Err(e) => (
            None,
            Some(format!("{url} could not be asked for a model: {e}")),
        ),
    };
    match (&login, &refused) {
        (Some(l), _) => eprintln!(
            "web demo: the model comes from {url} ({}, {})",
            l.provider,
            if l.model.is_empty() {
                "no model named"
            } else {
                &l.model
            }
        ),
        (_, Some(why)) => eprintln!("web demo: no model. {why}"),
        _ => {}
    }
    Node {
        url,
        login,
        refused,
        mail: false,
    }
}

/// The model login this browser builds with: with accounts on the node, the one the node
/// gave whoever is signed in here; otherwise the one for `TENKTS_WEB_NODE_TOKEN`.
pub(super) fn login(web: &Web, browser: &Browser) -> Option<ModelLogin> {
    if web.accounts_on_node {
        browser
            .signed
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|s| s.login.clone())
    } else {
        web.node.login.clone()
    }
}

/// The model client: the node's login, as it is. Whoever may not change the model uses the
/// server's login unchanged, and on the web nobody may. `session` is the conversation's id,
/// sent to OpenCode Go, the one provider that wants it.
fn client(web: &Web, browser: &Browser, session: String) -> Result<llm::Client, String> {
    let Some(login) = login(web, browser) else {
        if web.accounts_on_node {
            return Err(if browser.node().is_some_and(|n| n.awaits_confirmation()) {
                format!(
                    "Confirm your email address with {} first, then try again.",
                    web.node.url
                )
            } else {
                format!("{} gives your account no model.", web.node.url)
            });
        }
        return Err(web
            .node
            .refused
            .clone()
            .unwrap_or_else(|| format!("{} gave this account no model.", web.node.url)));
    };
    let login = &login;
    let provider = ProviderId::from_key(&login.provider)
        .ok_or_else(|| format!("The model login {} names an unknown provider.", login.name))?;
    let api_key = Some(login.api_key.clone()).filter(|k| !k.is_empty());
    if provider.needs_key() && api_key.is_none() {
        return Err(format!("The model login {} has no API key.", login.name));
    }
    if login.model.is_empty() {
        return Err(format!("{} names no model to use.", web.node.url));
    }
    Ok(llm::Client {
        http: web.http.clone(),
        provider,
        base_url: Some(login.base_url.clone())
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| provider.default_base_url().to_string()),
        api_key,
        model: login.model.clone(),
        effort: "high".into(),
        session: (provider == ProviderId::OpenCodeGo).then_some(session),
        context_window: login.context_window as usize,
    })
}

/// `render_ui` alone: the demo offers no other tool, and the model is told so in the
/// environment section above.
fn specs() -> Vec<ToolSpec> {
    let mut specs = tools::specs();
    specs.retain(|s| s.name == tools::RENDER_UI);
    specs
}

// ------------------------------------------------------------ a turn

/// `send_message`: start a turn and answer at once. Everything the page shows afterwards
/// arrives as events.
pub(super) async fn send_message(
    web: &Arc<Web>,
    browser: &Arc<Browser>,
    args: &Value,
) -> Result<Value, String> {
    // Nothing is built for a browser that has not signed in.
    let store = browser.store()?;
    let task = args["task"].as_i64().unwrap_or_default();
    let text = args["text"].as_str().unwrap_or_default().trim().to_string();
    if text.is_empty() {
        return Err("say what you would like".into());
    }
    let language = args["language"].as_str().unwrap_or("en").to_string();
    let theme = args["theme"].as_str().unwrap_or_default().to_string();
    let skip_cache = args["skipCache"].as_bool().unwrap_or(false);

    // A saved app that answers this request opens instead of a new one being built. Only
    // for the first request of a conversation; a follow-up always refines what is on screen.
    let fresh = match browser.tasks.lock().unwrap().get(&task) {
        Some(t) => t.messages.is_empty(),
        None => true,
    };
    if fresh && !skip_cache {
        if let Some(id) = saved_for(&store, &text).await {
            emit(
                browser,
                task,
                "agent://activity",
                json!({ "label": "Checking your saved apps…" }),
            );
            return open_saved(web, browser, task, id, OPENED_SAVED).await;
        }
    }

    // The conversation's id for the provider: the same on every turn of it.
    let session = {
        let mut tasks = browser.tasks.lock().unwrap();
        let state = tasks.entry(task).or_default();
        if state.session.is_empty() {
            state.session = new_session_id();
        }
        state.session.clone()
    };
    let client = client(web, browser, session)?;
    let running = web.clone();
    let here = browser.clone();
    let handle = tokio::spawn(async move {
        let (web, browser) = (running, here);
        let mut state = browser
            .tasks
            .lock()
            .unwrap()
            .remove(&task)
            .unwrap_or_default();
        if state.first.is_empty() {
            state.first = text.clone();
        }
        state.latest = text.clone();
        let system = prompt::compose(
            prompt::compact_base(),
            &ENVIRONMENT.replace("{date}", &prompt::today_utc()),
            &theme,
            &language,
        );
        let specs = specs();
        let mut host = WebHost {
            web: &web,
            store: store.as_ref(),
            task,
            client: &client,
            language: &language,
            state: &mut state,
            sink: Sink {
                browser: &browser,
                task,
                thinking: false,
            },
            shown: None,
        };
        let outcome = agent::run_with_images(
            &mut host,
            &client,
            &system,
            &specs,
            text,
            Vec::new(),
            agent::MAX_STEPS,
        )
        .await;
        if let Err(e) = outcome {
            emit(&browser, task, "agent://error", json!({ "message": e }));
        }
        browser.tasks.lock().unwrap().insert(task, state);
    });
    browser.tasks.lock().unwrap().entry(task).or_default().abort = Some(handle.abort_handle());
    Ok(Value::Null)
}

/// Esc: stop the running turn. The page clears its busy state on `agent://cancelled`.
pub(super) fn cancel(browser: &Arc<Browser>, task: i64) -> Result<Value, String> {
    if let Some(t) = browser.tasks.lock().unwrap().get_mut(&task) {
        if let Some(abort) = t.abort.take() {
            abort.abort();
        }
    }
    emit(browser, task, "agent://cancelled", json!({}));
    Ok(Value::Null)
}

/// `tinker.ask` from an app on screen: one question, answered in words.
pub(super) async fn widget_ask(
    web: &Arc<Web>,
    browser: &Arc<Browser>,
    args: &Value,
) -> Result<Value, String> {
    browser.store()?;
    let prompt_text = args["prompt"].as_str().unwrap_or_default();
    if prompt_text.trim().is_empty() {
        return Err("nothing to ask".into());
    }
    let system = prompt::ask_system(
        args["system"].as_str(),
        args["language"].as_str().unwrap_or("en"),
    );
    // An app's question stands alone, as on the desktop: an id of its own.
    client(web, browser, new_session_id())?
        .complete(&system, prompt_text)
        .await
        .map(Value::String)
        .map_err(|e| e.to_string())
}

/// The picture of the app the page took for My apps.
pub(super) async fn snapshot(browser: &Arc<Browser>, args: &Value) -> Result<Value, String> {
    let data = args["html"].as_str().unwrap_or_default().to_string();
    let id = {
        let tasks = browser.tasks.lock().unwrap();
        tasks
            .values()
            .find_map(|t| t.app.as_ref().map(|(id, _)| *id))
    };
    let (Some(id), false) = (id, data.is_empty()) else {
        return Ok(Value::Null);
    };
    let store = browser.store()?;
    tokio::task::spawn_blocking(move || store.set_app_thumb(id, Some(&data)))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    Ok(Value::Null)
}

// ------------------------------------------------------------ the library

/// A saved app that answers this request on its own, if the match is strong enough to open
/// without asking. The demo has no prompt clarifier, so an uncertain match counts as none
/// and the app is built fresh.
async fn saved_for(store: &Arc<dyn Store>, request: &str) -> Option<i64> {
    let (min, limit) = lib::rank_query(false);
    let store = store.clone();
    let text = request.to_string();
    let ranked = tokio::task::spawn_blocking(move || store.rank(&text, min, limit))
        .await
        .ok()?
        .ok()?;
    // One clearly best match, with nothing else close to it.
    let best = ranked.first()?;
    let runner_up = ranked.get(1).map(|next| next.score).unwrap_or(0.0);
    (best.score >= lib::STRONG_MATCH && runner_up < lib::LIKELY_MATCH).then_some(best.app.id)
}

/// The note under an app reopened from the library.
pub(super) const OPENED_SAVED: &str =
    "Opened from your library. Type /rebuild to generate a fresh one.";

/// Put a saved app on screen, as the desktop's `open_from_library` does: the page gets the
/// render marked `cached`, so it knows no model was called. `note` is shown under it.
pub(super) async fn open_saved(
    web: &Arc<Web>,
    browser: &Arc<Browser>,
    task: i64,
    id: i64,
    note: &str,
) -> Result<Value, String> {
    let store = browser.store()?;
    let app = tokio::task::spawn_blocking(move || {
        let app = store.get(id)?;
        let _ = store.touch(id);
        Ok::<_, tenkts_store::db::Error>(app)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?
    .ok_or("that app is no longer in your library")?;

    let widget = widgets::insert(web, app.html.clone());
    {
        let mut tasks = browser.tasks.lock().unwrap();
        let state = tasks.entry(task).or_default();
        state.app = Some((app.id, app.title.clone()));
        // The model is told what is on screen, so a follow-up refines it.
        state.messages = Vec::new();
        agent::seed_screen(
            &mut state.messages,
            &app.title,
            &format!("library_{}", app.id),
            "reopened from the user's library of saved apps",
            "Reopened a saved version.",
            (&app.title, &app.html),
            &[],
        );
    }
    emit(
        browser,
        task,
        "agent://render",
        json!({ "id": widget, "title": app.title, "cached": true, "keep": false }),
    );
    emit(
        browser,
        task,
        "agent://done",
        json!({
            "text": note,
            "rendered": true,
            "cached": true,
        }),
    );
    Ok(Value::Null)
}

/// Save what the model just put on screen, as `src-tauri/src/agent/library.rs` does: with
/// an app on screen it is a new version of that app, which keeps its name; otherwise a new app.
fn remember(
    store: &dyn Store,
    state: &mut Task,
    client: &llm::Client,
    language: &str,
    title: &str,
    html: &str,
) {
    let title = lib::clean_title(title, html, &state.latest);
    let current = state.app.clone();
    let saved = match lib::save_action(current.as_ref().map(|(id, _)| *id), true) {
        None => return,
        Some(lib::Save::Update(id)) => store
            .update_app(
                id,
                &state.latest,
                html,
                client.provider.key(),
                &client.model,
            )
            // The app keeps the name it has, whatever title the model gave this render.
            .map(|_| (id, current.map(|(_, t)| t).unwrap_or_else(|| title.clone())))
            // Deleted from the library meanwhile: save it as a new app.
            .or_else(|_| insert(store, state, client, language, &title, html).map(|id| (id, title.clone()))),
        Some(lib::Save::Insert) => {
            insert(store, state, client, language, &title, html).map(|id| (id, title.clone()))
        }
    };
    match saved {
        Ok(app) => state.app = Some(app),
        Err(e) => eprintln!("Tinker for the web: could not save the app: {e}"),
    }
}

fn insert(
    store: &dyn Store,
    state: &Task,
    client: &llm::Client,
    language: &str,
    title: &str,
    html: &str,
) -> Result<i64, tenkts_store::db::Error> {
    // A new app made while another is on screen carries on that app's request chain, so it
    // too is described by the request that started it.
    let chain = match &state.app {
        Some((id, _)) => store
            .meta(*id)
            .ok()
            .flatten()
            .map(|(_, p)| lib::follow_on(&p, &state.latest))
            .unwrap_or_else(|| state.latest.clone()),
        None => state.first.clone(),
    };
    store.insert_app(
        &chain,
        title,
        html,
        client.provider.key(),
        &client.model,
        language,
    )
}

// ------------------------------------------------------------ the host

/// The model's reply as it streams. The page needs two of these: the text, and one
/// "Thinking…" per step.
struct Sink<'a> {
    browser: &'a Browser,
    task: i64,
    thinking: bool,
}

impl StreamSink for Sink<'_> {
    fn event(&mut self, ev: StreamEvent<'_>) {
        match ev {
            StreamEvent::Text(text) => emit(
                self.browser,
                self.task,
                "agent://delta",
                json!({ "text": text }),
            ),
            StreamEvent::Thinking if !self.thinking => {
                self.thinking = true;
                emit(
                    self.browser,
                    self.task,
                    "agent://activity",
                    json!({ "label": "Thinking…" }),
                );
            }
            StreamEvent::ToolStart(name) => emit(
                self.browser,
                self.task,
                "agent://activity",
                json!({ "label": tools::tool_label(name) }),
            ),
            _ => {}
        }
    }
}

struct WebHost<'a> {
    web: &'a Web,
    store: &'a dyn Store,
    task: i64,
    client: &'a llm::Client,
    language: &'a str,
    state: &'a mut Task,
    sink: Sink<'a>,
    /// What this step put on screen, saved to the library when the step ends.
    shown: Option<(String, String)>,
}

impl WebHost<'_> {
    /// Put a page on screen and tell the page to load it.
    fn render(&mut self, title: &str, html: &str) {
        // A new version of the app on screen keeps that app's name.
        let title = match &self.state.app {
            Some((_, name)) => name.clone(),
            None => title.to_string(),
        };
        let title = title.as_str();
        let id = widgets::insert(self.web, html.to_string());
        emit(
            self.sink.browser,
            self.task,
            "agent://render",
            json!({ "id": id, "title": title }),
        );
        self.shown = Some((title.to_string(), html.to_string()));
    }
}

impl Host for WebHost<'_> {
    fn parts(&mut self) -> (&mut Vec<Message>, &mut dyn StreamSink) {
        (&mut self.state.messages, &mut self.sink)
    }

    fn step_started(&mut self) {
        self.sink.thinking = false;
    }

    async fn execute_tool(&mut self, name: &str, input: &Value) -> (String, bool) {
        if name != tools::RENDER_UI {
            // The loop feeds this back to the model, which then uses what it has.
            return (
                format!("There is no {name} tool in Tinker for the web. Use render_ui."),
                true,
            );
        }
        let Some(html) = input["html"].as_str().filter(|h| !h.trim().is_empty()) else {
            return ("render_ui needs the app's html.".into(), true);
        };
        let title = input["title"].as_str().unwrap_or_default();
        self.render(title, html);
        ("The interface is now on screen.".into(), false)
    }

    fn tools_finished(&mut self) -> bool {
        match self.shown.take() {
            Some((title, html)) => {
                remember(
                    self.store,
                    self.state,
                    self.client,
                    self.language,
                    &title,
                    &html,
                );
                true
            }
            None => false,
        }
    }

    fn render_html(&mut self, html: String) -> bool {
        // A model that wrote the page in its prose instead of calling the tool.
        self.render("", &html);
        true
    }

    fn done(&mut self, text: &str, rendered: bool) {
        emit(
            self.sink.browser,
            self.task,
            "agent://done",
            json!({ "text": text, "rendered": rendered }),
        );
    }
}
