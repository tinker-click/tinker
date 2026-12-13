//! The terminal UI: add model logins (their keys go to the OS keychain) and
//! the models to try on each, tick prompts or write new ones from them, tick
//! the system prompts to compare, set the options, watch the run, and merge
//! past runs into one report. What is set up here is remembered (see `store`).

use crate::bench::{self, Config, ModelSpec, Progress, Results, Sample, System};
use crate::prompts::{self, Prompt, SystemChoice};
use crate::store::{KeyFrom, Login, Saved, Store};
use crate::{make_client, report, run_dir, save};
use anyhow::{bail, Result};
use ratatui::{
    crossterm::{
        event::{
            self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent,
            KeyEventKind, KeyModifiers,
        },
        execute,
    },
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Clear, Gauge, List, ListItem, ListState, Paragraph, Row, Table, Wrap},
    DefaultTerminal, Frame,
};
use std::{
    io::stdout,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, Receiver, Sender},
        Arc,
    },
    time::Duration,
};
use tinker_core::provider::{ProviderId, EFFORTS};
use tokio::runtime::Handle;

const ACCENT: Color = Color::Cyan;
/// What a new login can talk to: the built-in providers, then any
/// OpenAI-compatible endpoint.
const CUSTOM: &str = "Custom OpenAI-compatible endpoint";

pub fn run(handle: Handle) -> Result<()> {
    let mut term = ratatui::init();
    let _ = execute!(stdout(), EnableBracketedPaste);
    let mut app = App::new(handle, Store::open());
    let result = app.main_loop(&mut term);
    let _ = execute!(stdout(), DisableBracketedPaste);
    ratatui::restore();
    result
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Logins,
    Models,
    Prompts,
    Systems,
    Options,
    Running,
    Done,
    Past,
}

impl Screen {
    const STEPS: [(Screen, &'static str); 7] = [
        (Screen::Logins, "Logins"),
        (Screen::Models, "Models"),
        (Screen::Prompts, "Prompts"),
        (Screen::Systems, "System prompts"),
        (Screen::Options, "Options"),
        (Screen::Running, "Run"),
        (Screen::Done, "Results"),
    ];
}

struct ModelRow {
    login: usize,
    id: String,
    selected: bool,
}

enum Fetch {
    Idle,
    Loading,
    Done,
    Failed(String),
}

#[derive(Clone, PartialEq, Eq)]
enum Group {
    /// One of `prompts::sets()`.
    Set(&'static str),
    /// Written or put together here.
    Mine,
    /// A prompts file added to the list.
    File(String),
}

impl Group {
    fn title(&self) -> String {
        match self {
            Group::Set(name) => name.to_string(),
            Group::Mine => "My prompts".into(),
            Group::File(path) => format!("From {path}"),
        }
    }

    /// How a ticked prompt of this group is remembered: `<group>/<id>`.
    fn key(&self, id: &str) -> String {
        match self {
            Group::Set(name) => format!("{name}/{id}"),
            Group::Mine => format!("mine/{id}"),
            Group::File(path) => format!("{path}/{id}"),
        }
    }
}

struct PromptRow {
    group: Group,
    prompt: Prompt,
    ticked: bool,
}

enum Target {
    NewName,
    NewBaseUrl,
    NewKey,
    Key(usize),
    BaseUrl(usize),
    Rename(usize),
    AddModel(usize),
    Filter,
    PromptsFile,
    SystemFile,
    Runs,
    MaxTokens,
    Timeout,
    CoachLang,
    OutDir,
}

struct Input {
    title: String,
    hint: String,
    value: String,
    secret: bool,
    target: Target,
}

/// A prompt being written: `mine` is the index in `prompts` of the one of
/// my prompts it changes, or `None` for a new one.
struct Editor {
    title: String,
    text: Vec<char>,
    at: usize,
    mine: Option<usize>,
}

enum Msg {
    Models(usize, Result<Vec<String>, String>),
    Progress(Box<Progress>),
    Finished(Box<Results>),
}

struct Options {
    runs: usize,
    effort: usize,
    max_tokens: u32,
    timeout: u64,
    render_tools: bool,
    coach: bool,
    coach_lang: String,
    keep_text: bool,
    out: String,
}

const OPTION_ROWS: usize = 10;

struct PastRun {
    dir: PathBuf,
    created: String,
    systems: String,
    models: Vec<String>,
    prompts: usize,
    calls: usize,
    ticked: bool,
}

struct App {
    handle: Handle,
    store: Store,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    screen: Screen,
    quit: bool,
    status: String,
    input: Option<Input>,
    editor: Option<Editor>,
    /// The provider list a new login picks from, and the row under the cursor.
    picker: Option<usize>,
    /// A login being added, between its name and its key.
    adding: Option<Login>,
    /// A delete waiting for the same key again.
    pending_delete: Option<usize>,

    logins: Vec<Login>,
    cur_login: usize,

    models: Vec<ModelRow>,
    fetch: Vec<Fetch>,
    cur_model: usize,
    filter: String,

    prompts: Vec<PromptRow>,
    prompt_files: Vec<String>,
    cur_prompt: usize,

    systems: Vec<SystemChoice>,
    sys_ticked: Vec<bool>,
    system_files: Vec<String>,
    cur_sys: usize,

    opts: Options,
    cur_opt: usize,

    cancel: Arc<AtomicBool>,
    finished: Vec<(Progress, Sample)>,
    running: Option<Progress>,
    total: usize,

    results: Option<Results>,
    paths: Option<(PathBuf, PathBuf)>,

    past: Vec<PastRun>,
    cur_past: usize,
    /// Where `Past` goes back to.
    back: Screen,
}

/// The provider a picker row stands for (`None`: a custom endpoint).
fn picked(row: usize) -> Option<ProviderId> {
    ProviderId::BUILTIN.get(row).copied()
}

fn provider_label(l: &Login) -> &'static str {
    l.provider_id()
        .map_or("unknown provider", ProviderId::label)
}

impl App {
    fn new(handle: Handle, store: Store) -> App {
        let (tx, rx) = channel();
        let saved = store.load();
        let mut logins = saved.logins;
        if logins.is_empty() {
            // A first start: Claude, with the desktop's key if it has one.
            let mut l = Login {
                name: "Anthropic".into(),
                provider: ProviderId::Anthropic.key().into(),
                ..Default::default()
            };
            store.find_key(&mut l);
            logins.push(l);
        }
        // Models added by hand show before the provider's list arrives.
        let mut models = Vec::new();
        for (i, l) in logins.iter().enumerate() {
            for id in l.models.iter().chain(&l.ticked) {
                if !models
                    .iter()
                    .any(|m: &ModelRow| m.login == i && &m.id == id)
                {
                    models.push(ModelRow {
                        login: i,
                        id: id.clone(),
                        selected: l.ticked.contains(id),
                    });
                }
            }
        }
        let fetch = logins.iter().map(|_| Fetch::Idle).collect();

        let mut app = App {
            handle,
            store,
            tx,
            rx,
            screen: Screen::Logins,
            quit: false,
            status: String::new(),
            input: None,
            editor: None,
            picker: None,
            adding: None,
            pending_delete: None,
            logins,
            cur_login: 0,
            models,
            fetch,
            cur_model: 0,
            filter: String::new(),
            prompts: Vec::new(),
            prompt_files: saved.prompt_files,
            cur_prompt: 0,
            systems: Vec::new(),
            sys_ticked: Vec::new(),
            system_files: saved.system_files,
            cur_sys: 0,
            opts: Options {
                runs: 1,
                effort: EFFORTS.iter().position(|e| *e == "high").unwrap_or(2),
                max_tokens: 16_000,
                timeout: 360,
                render_tools: false,
                coach: false,
                coach_lang: "en".into(),
                keep_text: true,
                out: "eval-out".into(),
            },
            cur_opt: OPTION_ROWS - 1,
            cancel: Arc::new(AtomicBool::new(false)),
            finished: Vec::new(),
            running: None,
            total: 0,
            results: None,
            paths: None,
            past: Vec::new(),
            cur_past: 0,
            back: Screen::Logins,
        };
        app.load_prompts(saved.prompts, &saved.ticked_prompts);
        app.load_systems(&saved.ticked_systems);
        app
    }

    /// The prompt list: the sets, my prompts, then each prompts file.
    fn load_prompts(&mut self, mine: Vec<Prompt>, ticked: &[String]) {
        let mut rows = Vec::new();
        for (name, list) in prompts::sets() {
            rows.extend(list.into_iter().map(|p| (Group::Set(name), p)));
        }
        rows.extend(mine.into_iter().map(|p| (Group::Mine, p)));
        for f in &self.prompt_files {
            match prompts::load(Some(Path::new(f))) {
                Ok(list) => rows.extend(list.into_iter().map(|p| (Group::File(f.clone()), p))),
                Err(e) => self.status = format!("{e:#}"),
            }
        }
        let first_start = ticked.is_empty();
        self.prompts = rows
            .into_iter()
            .map(|(group, prompt)| PromptRow {
                ticked: if first_start {
                    group == Group::Set("Built-in")
                } else {
                    ticked.contains(&group.key(&prompt.id))
                },
                group,
                prompt,
            })
            .collect();
    }

    fn load_systems(&mut self, ticked: &[String]) {
        self.systems = prompts::system_choices(&self.system_files);
        self.sys_ticked = self
            .systems
            .iter()
            .map(|s| {
                if ticked.is_empty() {
                    s.id == tinker_core::prompts::DEFAULT_ID
                } else {
                    ticked.contains(&s.id)
                }
            })
            .collect();
        self.cur_sys = self.cur_sys.min(self.systems.len().saturating_sub(1));
    }

    /// Remember the logins, my prompts and what is ticked.
    fn persist(&mut self) {
        for (i, l) in self.logins.iter_mut().enumerate() {
            l.ticked = self
                .models
                .iter()
                .filter(|m| m.login == i && m.selected)
                .map(|m| m.id.clone())
                .collect();
        }
        let saved = Saved {
            logins: self.logins.clone(),
            prompts: self
                .prompts
                .iter()
                .filter(|r| r.group == Group::Mine)
                .map(|r| r.prompt.clone())
                .collect(),
            prompt_files: self.prompt_files.clone(),
            ticked_prompts: self
                .prompts
                .iter()
                .filter(|r| r.ticked)
                .map(|r| r.group.key(&r.prompt.id))
                .collect(),
            system_files: self.system_files.clone(),
            ticked_systems: self
                .systems
                .iter()
                .zip(&self.sys_ticked)
                .filter(|(_, t)| **t)
                .map(|(s, _)| s.id.clone())
                .collect(),
        };
        if let Err(e) = self.store.save(&saved) {
            self.status = format!("{e:#}");
        }
    }

    fn main_loop(&mut self, term: &mut DefaultTerminal) -> Result<()> {
        while !self.quit {
            while let Ok(m) = self.rx.try_recv() {
                self.on_msg(m);
            }
            term.draw(|f| self.draw(f))?;
            if event::poll(Duration::from_millis(100))? {
                match event::read()? {
                    Event::Key(k) if k.kind == KeyEventKind::Press => self.on_key(k),
                    Event::Paste(s) => self.on_paste(&s),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn on_paste(&mut self, s: &str) {
        if let Some(e) = &mut self.editor {
            for c in s.replace("\r\n", "\n").chars() {
                e.text.insert(e.at, c);
                e.at += 1;
            }
        } else if let Some(i) = &mut self.input {
            i.value.push_str(s.trim_matches(|c| c == '\r' || c == '\n'));
        }
    }

    // ---- messages from background tasks ----

    fn on_msg(&mut self, m: Msg) {
        match m {
            Msg::Models(i, Ok(ids)) if i < self.logins.len() => {
                let l = &self.logins[i];
                let default = l.provider_id().and_then(ProviderId::default_model);
                // The ones added by hand stay, ticked or not.
                let had: Vec<(String, bool)> = self
                    .models
                    .iter()
                    .filter(|m| m.login == i)
                    .map(|m| (m.id.clone(), m.selected))
                    .collect();
                let fresh = had.is_empty() && l.ticked.is_empty();
                self.models.retain(|m| m.login != i);
                for id in ids {
                    let selected = match had.iter().find(|(h, _)| *h == id) {
                        Some((_, s)) => *s,
                        None => fresh && Some(id.as_str()) == default,
                    };
                    self.models.push(ModelRow {
                        login: i,
                        id,
                        selected,
                    });
                }
                for (id, selected) in had {
                    if !self.models.iter().any(|m| m.login == i && m.id == id) {
                        self.models.push(ModelRow {
                            login: i,
                            id,
                            selected,
                        });
                    }
                }
                self.fetch[i] = Fetch::Done;
            }
            Msg::Models(i, Err(e)) if i < self.fetch.len() => self.fetch[i] = Fetch::Failed(e),
            Msg::Models(..) => {}
            Msg::Progress(p) => match p.sample.clone() {
                None => self.running = Some(*p),
                Some(s) => {
                    self.running = None;
                    self.finished.push((*p, s));
                }
            },
            Msg::Finished(mut results) => {
                self.running = None;
                match crate::openui_check::check(&mut results.samples) {
                    Ok(_) => {
                        if let Some(line) = crate::openui_check::summary(&results.samples) {
                            self.status = line;
                        }
                    }
                    Err(e) => self.status = format!("openui-lang apps not checked: {e:#}"),
                }
                let dir = run_dir(Path::new(&self.opts.out), &results.created);
                match save(&results, Some(dir)) {
                    Ok(paths) => self.paths = Some(paths),
                    Err(e) => self.status = format!("could not save results: {e:#}"),
                }
                self.results = Some(*results);
                self.screen = Screen::Done;
            }
        }
    }

    // ---- keys ----

    fn on_key(&mut self, k: KeyEvent) {
        if k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('c') {
            self.cancel.store(true, Ordering::Relaxed);
            self.quit = true;
            return;
        }
        if self.editor.is_some() {
            return self.editor_key(k);
        }
        if self.input.is_some() {
            return self.on_input_key(k);
        }
        if self.picker.is_some() {
            return self.picker_key(k);
        }
        self.status.clear();
        let deleting = self.pending_delete.take();
        match self.screen {
            Screen::Logins => self.logins_key(k, deleting),
            Screen::Models => self.models_key(k),
            Screen::Prompts => self.prompts_key(k, deleting),
            Screen::Systems => self.systems_key(k),
            Screen::Options => self.options_key(k),
            Screen::Running => {
                if matches!(k.code, KeyCode::Esc | KeyCode::Char('q')) {
                    self.cancel.store(true, Ordering::Relaxed);
                    self.status = "stopping after the call in progress…".into();
                }
            }
            Screen::Done => match k.code {
                KeyCode::Char('o') | KeyCode::Enter => {
                    if let Some((_, html)) = self.paths.clone() {
                        self.open(&html)
                    }
                }
                KeyCode::Char('r') | KeyCode::Char('b') => self.screen = Screen::Options,
                KeyCode::Char('p') => self.show_past(),
                KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
                _ => {}
            },
            Screen::Past => self.past_key(k),
        }
    }

    fn on_input_key(&mut self, k: KeyEvent) {
        let Some(input) = &mut self.input else { return };
        match k.code {
            KeyCode::Esc => {
                self.input = None;
                self.adding = None;
            }
            KeyCode::Backspace => {
                input.value.pop();
            }
            KeyCode::Char(c) => input.value.push(c),
            KeyCode::Enter => {
                let input = self.input.take().unwrap();
                self.apply_input(input);
            }
            _ => {}
        }
    }

    fn apply_input(&mut self, input: Input) {
        let v = input.value.trim().to_string();
        match input.target {
            Target::NewName => {
                if v.is_empty() {
                    return;
                }
                if self.logins.iter().any(|l| l.name == v) {
                    self.status = format!("there is a login named {v} already");
                    return;
                }
                self.adding = Some(Login {
                    name: v,
                    ..Default::default()
                });
                self.picker = Some(0);
            }
            Target::NewBaseUrl => {
                let Some(mut l) = self.adding.take() else {
                    return;
                };
                if v.is_empty()
                    && l.provider_id()
                        .is_some_and(|p| p.default_base_url().is_empty())
                {
                    self.status = "a custom endpoint needs its URL".into();
                    return;
                }
                l.base_url = v;
                self.adding = Some(l);
                self.ask(
                    "API key (optional)",
                    "blank = none · kept in the OS keychain, never in a file",
                    "",
                    true,
                    Target::NewKey,
                );
            }
            Target::NewKey => {
                let Some(mut l) = self.adding.take() else {
                    return;
                };
                if !v.is_empty() {
                    if let Err(e) = self.store.set_key(&mut l, &v) {
                        self.status = format!("could not keep the key: {e:#}");
                    }
                }
                self.logins.push(l);
                self.fetch.push(Fetch::Idle);
                self.cur_login = self.logins.len() - 1;
                self.persist();
            }
            Target::Key(i) => {
                let l = &mut self.logins[i];
                if let Err(e) = self.store.set_key(l, &v) {
                    self.status = format!("could not keep the key: {e:#}");
                }
                // A new key may list different models.
                self.fetch[i] = Fetch::Idle;
            }
            Target::BaseUrl(i) => {
                self.logins[i].base_url = v;
                self.fetch[i] = Fetch::Idle;
                self.persist();
            }
            Target::Rename(i) => {
                if v.is_empty() || v == self.logins[i].name {
                    return;
                }
                if self.logins.iter().any(|l| l.name == v) {
                    self.status = format!("there is a login named {v} already");
                    return;
                }
                if let Err(e) = self.store.rename(&mut self.logins[i], &v) {
                    self.status = format!("could not move the key: {e:#}");
                }
                self.persist();
            }
            Target::AddModel(i) => {
                if v.is_empty() {
                    return;
                }
                match self.models.iter_mut().find(|m| m.login == i && m.id == v) {
                    Some(m) => m.selected = true,
                    None => self.models.push(ModelRow {
                        login: i,
                        id: v.clone(),
                        selected: true,
                    }),
                }
                if !self.logins[i].models.contains(&v) {
                    self.logins[i].models.push(v);
                }
                self.persist();
            }
            Target::Filter => {
                self.filter = v;
                self.cur_model = 0;
            }
            Target::PromptsFile => {
                if v.is_empty() || self.prompt_files.contains(&v) {
                    return;
                }
                match prompts::load(Some(Path::new(&v))) {
                    Ok(list) => {
                        let group = Group::File(v.clone());
                        self.cur_prompt = self.prompts.len();
                        self.prompts.extend(list.into_iter().map(|p| PromptRow {
                            group: group.clone(),
                            prompt: p,
                            ticked: true,
                        }));
                        self.prompt_files.push(v);
                        self.persist();
                    }
                    Err(e) => self.status = format!("{e:#}"),
                }
            }
            Target::SystemFile => {
                if v.is_empty() || self.system_files.contains(&v) {
                    return;
                }
                if let Err(e) = std::fs::read_to_string(&v) {
                    self.status = format!("cannot read {v}: {e}");
                    return;
                }
                let ticked = self.ticked_system_ids();
                self.system_files.push(v.clone());
                self.load_systems(&ticked);
                if let Some(i) = self.systems.iter().position(|s| s.id == v) {
                    self.sys_ticked[i] = true;
                    self.cur_sys = i;
                }
                self.persist();
            }
            Target::Runs => match v.parse::<usize>() {
                Ok(n) if n >= 1 => self.opts.runs = n,
                _ => self.status = "runs must be a number of 1 or more".into(),
            },
            Target::MaxTokens => match v.parse::<u32>() {
                Ok(n) if n >= 1 => self.opts.max_tokens = n,
                _ => self.status = "max tokens must be a positive number".into(),
            },
            Target::Timeout => match v.parse::<u64>() {
                Ok(n) if n >= 1 => self.opts.timeout = n,
                _ => self.status = "timeout must be a positive number of seconds".into(),
            },
            Target::CoachLang => {
                if !v.is_empty() {
                    self.opts.coach_lang = v
                }
            }
            Target::OutDir => self.opts.out = if v.is_empty() { "eval-out".into() } else { v },
        }
    }

    fn ask(&mut self, title: &str, hint: &str, value: &str, secret: bool, target: Target) {
        self.input = Some(Input {
            title: title.into(),
            hint: hint.into(),
            value: value.into(),
            secret,
            target,
        });
    }

    fn picker_key(&mut self, k: KeyEvent) {
        let Some(i) = self.picker else { return };
        let n = ProviderId::BUILTIN.len() + 1;
        match k.code {
            KeyCode::Esc => {
                self.picker = None;
                self.adding = None;
            }
            KeyCode::Up => self.picker = Some((i + n - 1) % n),
            KeyCode::Down => self.picker = Some((i + 1) % n),
            KeyCode::Enter | KeyCode::Char(' ') => {
                self.picker = None;
                let Some(l) = &mut self.adding else { return };
                let provider = match picked(i) {
                    Some(p) => p.key().to_string(),
                    None => format!("custom:{}", slug(&l.name)),
                };
                l.provider = provider;
                let p = l.provider_id();
                let url_hint = match p.map(ProviderId::default_base_url) {
                    Some("") | None => {
                        "the endpoint's URL, e.g. http://localhost:8080/v1".to_string()
                    }
                    Some(d) => format!("blank = {d}"),
                };
                if p.is_some_and(ProviderId::needs_key) {
                    // Built-in providers with keys: their default endpoint, then the key.
                    let label = format!("{} API key", p.unwrap().label());
                    let hint = if self.store.keychain() {
                        "kept in the OS keychain, never in a file · blank = the desktop app's key"
                    } else {
                        "no keychain (TENKTS_NO_KEYCHAIN): kept until you quit"
                    };
                    self.ask(&label, hint, "", true, Target::NewKey);
                } else {
                    let base = p.map_or("", ProviderId::default_base_url);
                    self.ask("Base URL", &url_hint, base, false, Target::NewBaseUrl);
                }
            }
            _ => {}
        }
    }

    fn logins_key(&mut self, k: KeyEvent, deleting: Option<usize>) {
        let n = self.logins.len();
        let i = self.cur_login.min(n.saturating_sub(1));
        match k.code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            KeyCode::Up if n > 0 => self.cur_login = (i + n - 1) % n,
            KeyCode::Down if n > 0 => self.cur_login = (i + 1) % n,
            KeyCode::Char('a') => self.ask(
                "New login: a name for it",
                "e.g. Anthropic work, Ollama at home",
                "",
                false,
                Target::NewName,
            ),
            KeyCode::Char('p') => self.show_past(),
            _ if n == 0 => {}
            KeyCode::Char(' ') | KeyCode::Char('x') => {
                self.logins[i].off = !self.logins[i].off;
                self.persist();
            }
            KeyCode::Enter | KeyCode::Char('k') => {
                let l = &self.logins[i];
                let hint = if !self.store.keychain() {
                    "no keychain (TENKTS_NO_KEYCHAIN): kept until you quit"
                } else if l.needs_key() {
                    "kept in the OS keychain · blank = forget it (the desktop app's key is used if it has one)"
                } else {
                    "kept in the OS keychain · blank = none"
                };
                let title = format!("API key for {}", l.name);
                self.ask(&title, hint, "", true, Target::Key(i));
            }
            KeyCode::Char('u') => {
                let l = &self.logins[i];
                let default = l.provider_id().map_or("", ProviderId::default_base_url);
                let hint = if default.is_empty() {
                    "the endpoint's URL".to_string()
                } else {
                    format!("blank = {default}")
                };
                let cur = l.base_url.clone();
                self.ask("Base URL", &hint, &cur, false, Target::BaseUrl(i));
            }
            KeyCode::Char('r') => {
                let cur = self.logins[i].name.clone();
                self.ask(
                    "Rename login",
                    "a name not used by another login",
                    &cur,
                    false,
                    Target::Rename(i),
                );
            }
            KeyCode::Char('d') if deleting == Some(i) => {
                let mut l = self.logins.remove(i);
                if let Err(e) = self.store.forget(&mut l) {
                    self.status = format!("could not remove its key: {e:#}");
                }
                self.fetch.remove(i);
                self.models.retain(|m| m.login != i);
                for m in &mut self.models {
                    if m.login > i {
                        m.login -= 1;
                    }
                }
                self.cur_login = i.min(self.logins.len().saturating_sub(1));
                self.persist();
            }
            KeyCode::Char('d') => {
                self.pending_delete = Some(i);
                self.status = format!(
                    "press d again to delete {} and its key",
                    self.logins[i].name
                );
            }
            KeyCode::Char('n') | KeyCode::Tab | KeyCode::Right => {
                let on: Vec<&Login> = self.logins.iter().filter(|l| !l.off).collect();
                if on.is_empty() {
                    self.status = "add a login (a), or turn one on (space)".into();
                } else if let Some(l) = on.iter().find(|l| l.needs_key() && l.key.is_empty()) {
                    self.status = format!("{} needs an API key (enter)", l.name);
                } else {
                    self.screen = Screen::Models;
                    self.cur_model = 0;
                    self.fetch_models();
                }
            }
            _ => {}
        }
    }

    fn fetch_models(&mut self) {
        for i in 0..self.logins.len() {
            if self.logins[i].off || matches!(self.fetch[i], Fetch::Loading | Fetch::Done) {
                continue;
            }
            let l = &self.logins[i];
            let spec = ModelSpec {
                provider: l.provider.clone(),
                model: String::new(),
                login: l.name.clone(),
            };
            match make_client(&spec, &l.base_url, Some(&l.key), "high") {
                Err(e) => self.fetch[i] = Fetch::Failed(e.to_string()),
                Ok(client) => {
                    self.fetch[i] = Fetch::Loading;
                    let tx = self.tx.clone();
                    self.handle.spawn(async move {
                        let r = client
                            .list_models()
                            .await
                            .map(|v| v.into_iter().map(|m| m.id).collect())
                            .map_err(|e| format!("{e:#}"));
                        let _ = tx.send(Msg::Models(i, r));
                    });
                }
            }
        }
    }

    /// Indices into `models` of the rows on screen: logins that are on,
    /// matching the filter, in login order.
    fn visible(&self) -> Vec<usize> {
        let f = self.filter.to_lowercase();
        let mut v: Vec<usize> = (0..self.models.len())
            .filter(|&i| {
                let m = &self.models[i];
                !self.logins[m.login].off && m.id.to_lowercase().contains(&f)
            })
            .collect();
        v.sort_by_key(|&i| self.models[i].login);
        v
    }

    fn models_key(&mut self, k: KeyEvent) {
        let vis = self.visible();
        let n = vis.len();
        match k.code {
            KeyCode::Esc | KeyCode::Char('b') | KeyCode::Left => self.screen = Screen::Logins,
            KeyCode::Up if n > 0 => self.cur_model = (self.cur_model + n - 1) % n,
            KeyCode::Down if n > 0 => self.cur_model = (self.cur_model + 1) % n,
            KeyCode::PageUp => self.cur_model = self.cur_model.saturating_sub(10),
            KeyCode::PageDown => self.cur_model = (self.cur_model + 10).min(n.saturating_sub(1)),
            KeyCode::Home => self.cur_model = 0,
            KeyCode::End => self.cur_model = n.saturating_sub(1),
            KeyCode::Char(' ') | KeyCode::Char('x') if n > 0 => {
                let m = &mut self.models[vis[self.cur_model.min(n - 1)]];
                m.selected = !m.selected;
                self.persist();
            }
            KeyCode::Char('a') => {
                let l = vis
                    .get(self.cur_model)
                    .map(|&i| self.models[i].login)
                    .or_else(|| self.logins.iter().position(|l| !l.off))
                    .unwrap_or(0);
                if l < self.logins.len() {
                    let title = format!("Add a model id to {}", self.logins[l].name);
                    self.ask(&title, "the exact model id", "", false, Target::AddModel(l));
                }
            }
            KeyCode::Char('/') => {
                let cur = self.filter.clone();
                self.ask(
                    "Filter models",
                    "blank = show all",
                    &cur,
                    false,
                    Target::Filter,
                );
            }
            KeyCode::Char('r') => {
                for f in &mut self.fetch {
                    if matches!(f, Fetch::Failed(_)) {
                        *f = Fetch::Idle;
                    }
                }
                self.fetch_models();
            }
            KeyCode::Char('n') | KeyCode::Tab | KeyCode::Right | KeyCode::Enter => {
                if self.chosen().is_empty() {
                    self.status = "tick at least one model (space), or add one (a)".into();
                } else {
                    self.screen = Screen::Prompts;
                }
            }
            _ => {}
        }
    }

    /// Ticked models of the logins that are on, in the order they will run.
    fn chosen(&self) -> Vec<&ModelRow> {
        let mut v: Vec<&ModelRow> = self
            .models
            .iter()
            .filter(|m| m.selected && !self.logins[m.login].off)
            .collect();
        v.sort_by_key(|m| m.login);
        v
    }

    fn prompts_key(&mut self, k: KeyEvent, deleting: Option<usize>) {
        let n = self.prompts.len();
        let i = self.cur_prompt.min(n.saturating_sub(1));
        match k.code {
            KeyCode::Esc | KeyCode::Char('b') | KeyCode::Left => self.screen = Screen::Models,
            KeyCode::Up if n > 0 => self.cur_prompt = (i + n - 1) % n,
            KeyCode::Down if n > 0 => self.cur_prompt = (i + 1) % n,
            KeyCode::PageUp => self.cur_prompt = i.saturating_sub(10),
            KeyCode::PageDown => self.cur_prompt = (i + 10).min(n.saturating_sub(1)),
            KeyCode::Home => self.cur_prompt = 0,
            KeyCode::End => self.cur_prompt = n.saturating_sub(1),
            // To the next group's first prompt.
            KeyCode::Char(']') if n > 0 => {
                let g = &self.prompts[i].group;
                self.cur_prompt = (i..n).find(|&j| &self.prompts[j].group != g).unwrap_or(0);
            }
            KeyCode::Char(' ') | KeyCode::Char('x') if n > 0 => {
                self.prompts[i].ticked = !self.prompts[i].ticked;
                self.persist();
            }
            KeyCode::Char('c') => {
                self.prompts.iter_mut().for_each(|r| r.ticked = false);
                self.persist();
            }
            KeyCode::Char('w') => self.edit("New prompt", String::new(), None),
            KeyCode::Char('e') if n > 0 => {
                let r = &self.prompts[i];
                let text = r.prompt.prompt.clone();
                if r.group == Group::Mine {
                    self.edit("Edit prompt", text, Some(i));
                } else {
                    self.edit("New prompt from this one", text, None);
                }
            }
            KeyCode::Char('m') => {
                let parts: Vec<String> = self
                    .prompts
                    .iter()
                    .filter(|r| r.ticked)
                    .map(|r| r.prompt.prompt.clone())
                    .collect();
                if parts.is_empty() {
                    self.status = "tick the prompts to make one from (space)".into();
                } else {
                    self.edit("New prompt from the ticked ones", parts.join("\n\n"), None);
                }
            }
            KeyCode::Char('f') => self.ask(
                "Add a prompts file",
                ".json ([{id,title,prompt}] or [\"text\", ...]) or text split by --- lines",
                "",
                false,
                Target::PromptsFile,
            ),
            KeyCode::Char('d') if n > 0 => match &self.prompts[i].group {
                Group::Mine if deleting == Some(i) => {
                    self.prompts.remove(i);
                    self.cur_prompt = i.min(self.prompts.len().saturating_sub(1));
                    self.persist();
                }
                Group::Mine => {
                    self.pending_delete = Some(i);
                    self.status = "press d again to delete this prompt".into();
                }
                Group::File(f) => {
                    let f = f.clone();
                    self.prompts.retain(|r| r.group != Group::File(f.clone()));
                    self.prompt_files.retain(|p| *p != f);
                    self.cur_prompt = i.min(self.prompts.len().saturating_sub(1));
                    self.status = format!("{f} is off the list");
                    self.persist();
                }
                Group::Set(_) => {
                    self.status = "only your own prompts and added files can be removed".into()
                }
            },
            KeyCode::Char('n') | KeyCode::Tab | KeyCode::Right | KeyCode::Enter => {
                if self.prompts.iter().any(|r| r.ticked) {
                    self.screen = Screen::Systems;
                } else {
                    self.status = "tick at least one prompt (space), or write one (w)".into();
                }
            }
            _ => {}
        }
    }

    fn edit(&mut self, title: &str, text: String, mine: Option<usize>) {
        let text: Vec<char> = text.chars().collect();
        self.editor = Some(Editor {
            title: title.into(),
            at: text.len(),
            text,
            mine,
        });
    }

    fn editor_key(&mut self, k: KeyEvent) {
        let Some(e) = &mut self.editor else { return };
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            KeyCode::Esc => self.editor = None,
            KeyCode::Char('s') if ctrl => {
                let e = self.editor.take().unwrap();
                self.save_edit(e);
            }
            KeyCode::Enter => {
                e.text.insert(e.at, '\n');
                e.at += 1;
            }
            KeyCode::Backspace if e.at > 0 => {
                e.at -= 1;
                e.text.remove(e.at);
            }
            KeyCode::Delete if e.at < e.text.len() => {
                e.text.remove(e.at);
            }
            KeyCode::Left => e.at = e.at.saturating_sub(1),
            KeyCode::Right => e.at = (e.at + 1).min(e.text.len()),
            KeyCode::Home => e.at = line_start(&e.text, e.at),
            KeyCode::End => e.at = line_end(&e.text, e.at),
            KeyCode::Up => {
                let start = line_start(&e.text, e.at);
                if start > 0 {
                    let col = e.at - start;
                    let prev = line_start(&e.text, start - 1);
                    e.at = (prev + col).min(start - 1);
                }
            }
            KeyCode::Down => {
                let end = line_end(&e.text, e.at);
                if end < e.text.len() {
                    let col = e.at - line_start(&e.text, e.at);
                    let next = end + 1;
                    e.at = (next + col).min(line_end(&e.text, next));
                }
            }
            KeyCode::Char(c) if !ctrl => {
                e.text.insert(e.at, c);
                e.at += 1;
            }
            _ => {}
        }
    }

    fn save_edit(&mut self, e: Editor) {
        let text: String = e.text.iter().collect::<String>().trim().to_string();
        if text.is_empty() {
            self.status = "an empty prompt was not kept".into();
            return;
        }
        match e.mine {
            Some(i) => {
                let p = &mut self.prompts[i].prompt;
                p.title = prompts::title_of(&text);
                p.prompt = text;
                self.cur_prompt = i;
            }
            None => {
                let ids: Vec<&str> = self
                    .prompts
                    .iter()
                    .filter(|r| r.group == Group::Mine)
                    .map(|r| r.prompt.id.as_str())
                    .collect();
                let id = (1..)
                    .map(|n| format!("mine{n}"))
                    .find(|id| !ids.contains(&id.as_str()))
                    .unwrap();
                // After my other prompts, before any file.
                let at = self
                    .prompts
                    .iter()
                    .position(|r| matches!(r.group, Group::File(_)))
                    .unwrap_or(self.prompts.len());
                self.prompts.insert(
                    at,
                    PromptRow {
                        group: Group::Mine,
                        prompt: Prompt {
                            id,
                            title: prompts::title_of(&text),
                            prompt: text,
                        },
                        ticked: true,
                    },
                );
                self.cur_prompt = at;
            }
        }
        self.persist();
    }

    fn ticked_system_ids(&self) -> Vec<String> {
        self.systems
            .iter()
            .zip(&self.sys_ticked)
            .filter(|(_, t)| **t)
            .map(|(s, _)| s.id.clone())
            .collect()
    }

    fn systems_key(&mut self, k: KeyEvent) {
        let n = self.systems.len();
        let i = self.cur_sys.min(n.saturating_sub(1));
        match k.code {
            KeyCode::Esc | KeyCode::Char('b') | KeyCode::Left => self.screen = Screen::Prompts,
            KeyCode::Up if n > 0 => self.cur_sys = (i + n - 1) % n,
            KeyCode::Down if n > 0 => self.cur_sys = (i + 1) % n,
            KeyCode::Char(' ') | KeyCode::Char('x') if n > 0 => {
                self.sys_ticked[i] = !self.sys_ticked[i];
                self.persist();
            }
            KeyCode::Char('f') => self.ask(
                "Add a system prompt file",
                "a text or Markdown file",
                "",
                false,
                Target::SystemFile,
            ),
            KeyCode::Char('d') if n > 0 => {
                let id = self.systems[i].id.clone();
                if self.system_files.contains(&id) {
                    let ticked = self.ticked_system_ids();
                    self.system_files.retain(|f| *f != id);
                    self.load_systems(&ticked);
                    self.persist();
                } else {
                    self.status =
                        "only added files can be removed; the library is the desktop's".into();
                }
            }
            KeyCode::Char('l') => {
                // The desktop may have changed the library meanwhile.
                let ticked = self.ticked_system_ids();
                self.load_systems(&ticked);
                self.status = "the library was read again".into();
            }
            KeyCode::Char('n') | KeyCode::Tab | KeyCode::Right | KeyCode::Enter => {
                if self.sys_ticked.iter().any(|t| *t) {
                    self.screen = Screen::Options;
                } else {
                    self.status = "tick at least one system prompt (space)".into();
                }
            }
            _ => {}
        }
    }

    fn options_key(&mut self, k: KeyEvent) {
        let i = self.cur_opt;
        match k.code {
            KeyCode::Esc | KeyCode::Char('b') => self.screen = Screen::Systems,
            KeyCode::Up => self.cur_opt = (i + OPTION_ROWS - 1) % OPTION_ROWS,
            KeyCode::Down | KeyCode::Tab => self.cur_opt = (i + 1) % OPTION_ROWS,
            KeyCode::Left | KeyCode::Right => {
                let step: isize = if k.code == KeyCode::Right { 1 } else { -1 };
                match i {
                    0 => self.opts.runs = (self.opts.runs as isize + step).max(1) as usize,
                    1 => self.opts.effort = cycle(self.opts.effort, EFFORTS.len(), step),
                    4 => self.opts.render_tools = !self.opts.render_tools,
                    5 => self.opts.coach = !self.opts.coach,
                    7 => self.opts.keep_text = !self.opts.keep_text,
                    _ => {}
                }
            }
            KeyCode::Char('s') => self.start(),
            KeyCode::Char('p') => self.show_past(),
            KeyCode::Enter | KeyCode::Char(' ') => match i {
                0 => {
                    let v = self.opts.runs.to_string();
                    self.ask(
                        "Runs per prompt, system prompt and model",
                        "a number",
                        &v,
                        false,
                        Target::Runs,
                    )
                }
                1 => self.opts.effort = cycle(self.opts.effort, EFFORTS.len(), 1),
                2 => {
                    let v = self.opts.max_tokens.to_string();
                    self.ask(
                        "Max output tokens",
                        "per call",
                        &v,
                        false,
                        Target::MaxTokens,
                    )
                }
                3 => {
                    let v = self.opts.timeout.to_string();
                    self.ask("Timeout", "seconds per call", &v, false, Target::Timeout)
                }
                4 => self.opts.render_tools = !self.opts.render_tools,
                5 => self.opts.coach = !self.opts.coach,
                6 => {
                    let v = self.opts.coach_lang.clone();
                    self.ask(
                        "Coach language",
                        "the interface language the coach answers in, e.g. en, pt",
                        &v,
                        false,
                        Target::CoachLang,
                    )
                }
                7 => self.opts.keep_text = !self.opts.keep_text,
                8 => {
                    let v = self.opts.out.clone();
                    self.ask(
                        "Results folder",
                        "each run gets a folder in it named by its time",
                        &v,
                        false,
                        Target::OutDir,
                    )
                }
                _ => self.start(),
            },
            _ => {}
        }
    }

    fn start(&mut self) {
        let (specs, clients, prompt_list, cfg) = match self.prepare() {
            Ok(x) => x,
            Err(e) => {
                self.status = format!("{e:#}");
                return;
            }
        };
        self.persist();
        self.total = prompt_list.len() * cfg.systems.len() * specs.len() * cfg.runs;
        self.finished.clear();
        self.running = None;
        self.results = None;
        self.paths = None;
        self.cancel = cfg.cancel.clone();
        self.screen = Screen::Running;
        let tx = self.tx.clone();
        self.handle.spawn(async move {
            let tx2 = tx.clone();
            let results = bench::run(&specs, &clients, &prompt_list, &cfg, &mut move |p| {
                let _ = tx2.send(Msg::Progress(Box::new(p)));
            })
            .await;
            let _ = tx.send(Msg::Finished(Box::new(results)));
        });
    }

    #[allow(clippy::type_complexity)]
    fn prepare(
        &self,
    ) -> Result<(
        Vec<ModelSpec>,
        Vec<tinker_core::llm::Client>,
        Vec<Prompt>,
        Config,
    )> {
        let effort = EFFORTS[self.opts.effort];
        let mut specs = Vec::new();
        let mut clients = Vec::new();
        for m in self.chosen() {
            let l = &self.logins[m.login];
            let spec = ModelSpec {
                provider: l.provider.clone(),
                model: m.id.clone(),
                login: l.name.clone(),
            };
            clients.push(make_client(&spec, &l.base_url, Some(&l.key), effort)?);
            specs.push(spec);
        }
        if specs.is_empty() {
            bail!("no models ticked");
        }
        // Several prompts of different groups may share an id: keep them apart.
        let mut prompt_list: Vec<Prompt> = Vec::new();
        for r in self.prompts.iter().filter(|r| r.ticked) {
            let mut p = r.prompt.clone();
            if prompt_list.iter().any(|q| q.id == p.id) {
                p.id = r.group.key(&p.id);
            }
            prompt_list.push(p);
        }
        if prompt_list.is_empty() {
            bail!("no prompts ticked");
        }
        if self.opts.coach {
            prompt_list = prompts::with_coached(prompt_list, &self.opts.coach_lang);
        }
        let systems: Vec<System> = self
            .systems
            .iter()
            .zip(&self.sys_ticked)
            .filter(|(_, t)| **t)
            .map(|(s, _)| System {
                name: s.id.clone(),
                text: s.text.clone(),
            })
            .collect();
        if systems.is_empty() {
            bail!("no system prompts ticked");
        }
        let cfg = Config {
            systems,
            effort: effort.to_string(),
            max_tokens: self.opts.max_tokens,
            runs: self.opts.runs,
            timeout: Duration::from_secs(self.opts.timeout),
            keep_text: self.opts.keep_text,
            render_tools: self.opts.render_tools,
            cancel: Arc::new(AtomicBool::new(false)),
        };
        Ok((specs, clients, prompt_list, cfg))
    }

    // ---- past runs ----

    fn show_past(&mut self) {
        if self.screen != Screen::Past {
            self.back = self.screen;
        }
        self.screen = Screen::Past;
        let root = PathBuf::from(&self.opts.out);
        let mut runs = Vec::new();
        if let Ok(dirs) = std::fs::read_dir(&root) {
            for d in dirs.flatten() {
                let json = d.path().join("results.json");
                let Ok(raw) = std::fs::read_to_string(&json) else {
                    continue;
                };
                let Ok(r) = serde_json::from_str::<Results>(&raw) else {
                    continue;
                };
                runs.push(PastRun {
                    dir: d.path(),
                    created: r.created,
                    systems: r.system,
                    models: r.models.iter().map(|m| m.model.clone()).collect(),
                    prompts: r.prompts.len(),
                    calls: r.samples.len(),
                    ticked: false,
                });
            }
        }
        runs.sort_by(|a, b| b.created.cmp(&a.created));
        self.past = runs;
        self.cur_past = 0;
        if self.past.is_empty() {
            self.status = format!("no runs in {} yet", root.display());
        }
    }

    fn past_key(&mut self, k: KeyEvent) {
        let n = self.past.len();
        let i = self.cur_past.min(n.saturating_sub(1));
        match k.code {
            KeyCode::Esc | KeyCode::Char('b') | KeyCode::Left => self.screen = self.back,
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Up if n > 0 => self.cur_past = (i + n - 1) % n,
            KeyCode::Down if n > 0 => self.cur_past = (i + 1) % n,
            KeyCode::Char(' ') | KeyCode::Char('x') if n > 0 => {
                self.past[i].ticked = !self.past[i].ticked
            }
            KeyCode::Char('o') if n > 0 => {
                let html = self.past[i].dir.join("report.html");
                self.open(&html);
            }
            KeyCode::Enter | KeyCode::Char('m') if n > 0 => {
                let ticked: Vec<&PastRun> = self.past.iter().filter(|r| r.ticked).collect();
                let runs = if ticked.is_empty() {
                    vec![&self.past[i]]
                } else {
                    ticked
                };
                match self.merge(&runs) {
                    Ok(path) => {
                        self.open(&path);
                        self.status = format!("{} · {}", self.status, path.display());
                    }
                    Err(e) => self.status = format!("{e:#}"),
                }
            }
            _ => {}
        }
    }

    /// One report from several runs, in the results folder.
    fn merge(&self, runs: &[&PastRun]) -> Result<PathBuf> {
        let all: Vec<Results> = runs
            .iter()
            .map(|r| {
                let raw = std::fs::read_to_string(r.dir.join("results.json"))?;
                Ok(serde_json::from_str(&raw)?)
            })
            .collect::<Result<_>>()?;
        let stamp: String = bench::now_utc()
            .chars()
            .filter(char::is_ascii_digit)
            .collect();
        let path =
            Path::new(&self.opts.out).join(format!("merged-{}-{}.html", &stamp[..8], &stamp[8..]));
        std::fs::write(&path, report::html(&all)?)?;
        Ok(path)
    }

    fn open(&mut self, html: &Path) {
        let abs = std::fs::canonicalize(html).unwrap_or_else(|_| html.to_path_buf());
        let abs = abs
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_string();
        let started = if cfg!(windows) {
            Command::new("cmd").args(["/C", "start", "", &abs]).spawn()
        } else if cfg!(target_os = "macos") {
            Command::new("open").arg(&abs).spawn()
        } else {
            Command::new("xdg-open").arg(&abs).spawn()
        };
        self.status = match started {
            Ok(_) => "opened in your browser".into(),
            Err(e) => format!("could not open it: {e}"),
        };
    }

    // ---- drawing ----

    fn draw(&mut self, f: &mut Frame) {
        let [top, body, help, status] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(f.area());

        let mut steps = vec![Span::styled(
            " tinker.eval ",
            Style::new()
                .bg(ACCENT)
                .fg(Color::Black)
                .add_modifier(Modifier::BOLD),
        )];
        for (i, (s, name)) in Screen::STEPS.iter().enumerate() {
            let style = if *s == self.screen {
                Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)
            } else {
                Style::new().fg(Color::DarkGray)
            };
            steps.push(Span::raw("  "));
            steps.push(Span::styled(format!("{} {name}", i + 1), style));
        }
        if self.screen == Screen::Past {
            steps.push(Span::raw("  "));
            steps.push(Span::styled(
                "Past runs",
                Style::new().fg(ACCENT).add_modifier(Modifier::BOLD),
            ));
        }
        f.render_widget(Paragraph::new(Line::from(steps)), top);

        match self.screen {
            Screen::Logins => self.draw_logins(f, body),
            Screen::Models => self.draw_models(f, body),
            Screen::Prompts => self.draw_prompts(f, body),
            Screen::Systems => self.draw_systems(f, body),
            Screen::Options => self.draw_options(f, body),
            Screen::Running => self.draw_running(f, body),
            Screen::Done => self.draw_done(f, body),
            Screen::Past => self.draw_past(f, body),
        }

        let keys = match self.screen {
            Screen::Logins => "↑↓ move · a add · enter key · u base URL · r rename · d delete · space on/off · n next · p past runs · q quit",
            Screen::Models => "↑↓ move · space tick · / filter · a add id · r retry · n next · b back",
            Screen::Prompts => "↑↓ move · ] next group · space tick · c clear · w write · e edit/copy · m make from ticked · f add file · d delete · n next · b back",
            Screen::Systems => "↑↓ move · space tick · f add file · d remove file · l reread library · n next · b back",
            Screen::Options => "↑↓ move · ←→ change · enter edit · s start · p past runs · b back",
            Screen::Running => "esc stop after the current call · ctrl-c quit",
            Screen::Done => "o open report · r run again · p past runs · q quit",
            Screen::Past => "↑↓ move · space tick · enter merge ticked (or this) into one report · o open its report · b back",
        };
        f.render_widget(
            Paragraph::new(keys).style(Style::new().fg(Color::DarkGray)),
            help,
        );
        f.render_widget(
            Paragraph::new(self.status.as_str()).style(Style::new().fg(Color::Yellow)),
            status,
        );

        if let Some(row) = self.picker {
            self.draw_picker(f, row);
        }
        if let Some(e) = &self.editor {
            draw_editor(f, e);
        }
        if let Some(input) = &self.input {
            let area = centered(f.area(), 80, 6);
            f.render_widget(Clear, area);
            let block = Block::bordered()
                .title(format!(" {} ", input.title))
                .border_style(Style::new().fg(ACCENT));
            let inner = block.inner(area);
            f.render_widget(block, area);
            let shown: String = if input.secret {
                "•".repeat(input.value.chars().count())
            } else {
                input.value.clone()
            };
            let width = inner.width.saturating_sub(2) as usize;
            let skip = shown.chars().count().saturating_sub(width);
            let tail: String = shown.chars().skip(skip).collect();
            let lines = vec![
                Line::from(format!("> {tail}")),
                Line::from(""),
                Line::styled(
                    format!("{} · enter ok · esc cancel", input.hint),
                    Style::new().fg(Color::DarkGray),
                ),
            ];
            f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
            f.set_cursor_position((inner.x + 2 + tail.chars().count() as u16, inner.y));
        }
    }

    fn draw_picker(&self, f: &mut Frame, row: usize) {
        let mut items: Vec<ListItem> = ProviderId::BUILTIN
            .iter()
            .map(|p| ListItem::new(p.label()))
            .collect();
        items.push(ListItem::new(CUSTOM));
        let area = centered(f.area(), 60, items.len() as u16 + 2);
        f.render_widget(Clear, area);
        let name = self.adding.as_ref().map_or("", |l| l.name.as_str());
        let list = List::new(items)
            .block(
                Block::bordered()
                    .title(format!(" What does {name} log in to? "))
                    .border_style(Style::new().fg(ACCENT)),
            )
            .highlight_style(Style::new().bg(Color::DarkGray))
            .highlight_symbol("▶ ");
        let mut state = ListState::default().with_selected(Some(row));
        f.render_stateful_widget(list, area, &mut state);
    }

    fn draw_logins(&self, f: &mut Frame, area: Rect) {
        let items: Vec<ListItem> = self
            .logins
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let key = match (l.key_from, l.needs_key()) {
                    (KeyFrom::Keychain, _) => {
                        Span::styled("key in keychain", Style::new().fg(Color::Green))
                    }
                    (KeyFrom::Desktop, _) => {
                        Span::styled("desktop app's key", Style::new().fg(Color::Green))
                    }
                    (KeyFrom::Memory, _) => {
                        Span::styled("key until you quit", Style::new().fg(Color::Green))
                    }
                    (KeyFrom::None, true) => {
                        Span::styled("no key yet", Style::new().fg(Color::Yellow))
                    }
                    (KeyFrom::None, false) => {
                        Span::styled("no key needed", Style::new().fg(Color::DarkGray))
                    }
                };
                let url = if l.base_url.is_empty() {
                    l.provider_id()
                        .map_or("", ProviderId::default_base_url)
                        .to_string()
                } else {
                    l.base_url.clone()
                };
                let ticked = self
                    .models
                    .iter()
                    .filter(|m| m.login == i && m.selected)
                    .count();
                ListItem::new(Line::from(vec![
                    Span::raw(if l.off { "[ ] " } else { "[x] " }),
                    Span::styled(
                        format!("{:<22}", l.name),
                        Style::new().add_modifier(Modifier::BOLD),
                    ),
                    Span::raw(format!("{:<38}", provider_label(l))),
                    Span::raw(format!("{:<20}", key.content)).style(key.style),
                    Span::styled(
                        format!("{ticked} model{} ", if ticked == 1 { "" } else { "s" }),
                        Style::new().fg(ACCENT),
                    ),
                    Span::styled(format!("  {url}"), Style::new().fg(Color::DarkGray)),
                ]))
            })
            .collect();
        let saved = match self.store.path() {
            Some(p) => format!(" kept in {} · keys in the OS keychain ", p.display()),
            None => " not saved ".into(),
        };
        let list = List::new(items)
            .block(
                Block::bordered()
                    .title(" Model logins: the ones ticked take part in the run ")
                    .title_bottom(saved),
            )
            .highlight_style(Style::new().bg(Color::DarkGray))
            .highlight_symbol("▶ ");
        let mut state =
            ListState::default().with_selected((!self.logins.is_empty()).then_some(self.cur_login));
        f.render_stateful_widget(list, area, &mut state);
    }

    fn draw_models(&self, f: &mut Frame, area: Rect) {
        let vis = self.visible();
        let mut items: Vec<ListItem> = Vec::new();
        let mut sel_row = None;
        let mut last = usize::MAX;
        for (pos, &mi) in vis.iter().enumerate() {
            let m = &self.models[mi];
            if m.login != last {
                last = m.login;
                let l = &self.logins[m.login];
                items.push(ListItem::new(Line::styled(
                    format!("── {} · {} ──", l.name, provider_label(l)),
                    Style::new().fg(ACCENT),
                )));
            }
            if pos == self.cur_model.min(vis.len().saturating_sub(1)) {
                sel_row = Some(items.len());
            }
            items.push(ListItem::new(format!(
                "{} {}",
                if m.selected { "[x]" } else { "[ ]" },
                m.id
            )));
        }
        // Logins with nothing to list yet: say why.
        let mut notes = Vec::new();
        for (i, l) in self.logins.iter().enumerate().filter(|(_, l)| !l.off) {
            let note = match &self.fetch[i] {
                Fetch::Loading => Some(("loading the model list…".to_string(), Color::Yellow)),
                Fetch::Failed(e) => Some((
                    format!(
                        "could not list models: {} (a adds an id by hand, r retries)",
                        e.lines().next().unwrap_or("")
                    ),
                    Color::Red,
                )),
                _ => None,
            };
            if let Some((t, c)) = note {
                notes.push(Line::styled(format!("{}: {t}", l.name), Style::new().fg(c)));
            }
        }
        let ticked = self.chosen().len();
        let filter = if self.filter.is_empty() {
            String::new()
        } else {
            format!(" · filter “{}”", self.filter)
        };
        let [list_area, note_area] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(notes.len() as u16)])
                .areas(area);
        let list = List::new(items)
            .block(Block::bordered().title(format!(" Models to test ({ticked} ticked){filter} ")))
            .highlight_style(Style::new().bg(Color::DarkGray))
            .highlight_symbol("▶ ");
        let mut state = ListState::default().with_selected(sel_row);
        f.render_stateful_widget(list, list_area, &mut state);
        f.render_widget(Paragraph::new(notes), note_area);
    }

    fn draw_prompts(&self, f: &mut Frame, area: Rect) {
        let [list_area, preview] =
            Layout::horizontal([Constraint::Percentage(55), Constraint::Fill(1)]).areas(area);
        let mut items: Vec<ListItem> = Vec::new();
        let mut sel_row = None;
        let mut last: Option<&Group> = None;
        let cur = self.cur_prompt.min(self.prompts.len().saturating_sub(1));
        for (i, r) in self.prompts.iter().enumerate() {
            if last != Some(&r.group) {
                last = Some(&r.group);
                let n = self.prompts.iter().filter(|x| x.group == r.group).count();
                let t = self
                    .prompts
                    .iter()
                    .filter(|x| x.group == r.group && x.ticked)
                    .count();
                items.push(ListItem::new(Line::styled(
                    format!("── {} ({t}/{n}) ──", r.group.title()),
                    Style::new().fg(ACCENT),
                )));
            }
            if i == cur {
                sel_row = Some(items.len());
            }
            items.push(ListItem::new(format!(
                "{} {}",
                if r.ticked { "[x]" } else { "[ ]" },
                r.prompt.title
            )));
        }
        if !self.prompts.iter().any(|r| r.group == Group::Mine) {
            items.push(ListItem::new(Line::styled(
                "── My prompts: none yet (w writes one, m makes one from the ticked ones) ──",
                Style::new().fg(Color::DarkGray),
            )));
        }
        let ticked = self.prompts.iter().filter(|r| r.ticked).count();
        let list = List::new(items)
            .block(Block::bordered().title(format!(" Prompts to send ({ticked} ticked) ")))
            .highlight_style(Style::new().bg(Color::DarkGray))
            .highlight_symbol("▶ ");
        let mut state = ListState::default().with_selected(sel_row);
        f.render_stateful_widget(list, list_area, &mut state);
        let text = self
            .prompts
            .get(cur)
            .map_or("", |r| r.prompt.prompt.as_str());
        f.render_widget(
            Paragraph::new(text)
                .wrap(Wrap { trim: false })
                .block(Block::bordered().title(" Prompt ")),
            preview,
        );
    }

    fn draw_systems(&self, f: &mut Frame, area: Rect) {
        let [list_area, preview] =
            Layout::horizontal([Constraint::Percentage(45), Constraint::Fill(1)]).areas(area);
        let items: Vec<ListItem> = self
            .systems
            .iter()
            .zip(&self.sys_ticked)
            .map(|(s, t)| {
                ListItem::new(Line::from(vec![
                    Span::raw(if *t { "[x] " } else { "[ ] " }),
                    Span::raw(format!("{:<26}", s.name)),
                    Span::styled(
                        format!("{:>7}  {}", kchars(s.text.chars().count()), s.note),
                        Style::new().fg(Color::DarkGray),
                    ),
                ]))
            })
            .collect();
        let ticked = self.sys_ticked.iter().filter(|t| **t).count();
        let list = List::new(items)
            .block(
                Block::bordered()
                    .title(format!(" System prompts to compare ({ticked} ticked) "))
                    .title_bottom(" every prompt runs under each, on every model "),
            )
            .highlight_style(Style::new().bg(Color::DarkGray))
            .highlight_symbol("▶ ");
        let cur = self.cur_sys.min(self.systems.len().saturating_sub(1));
        let mut state =
            ListState::default().with_selected((!self.systems.is_empty()).then_some(cur));
        f.render_stateful_widget(list, list_area, &mut state);
        let text = self.systems.get(cur).map_or("", |s| s.text.as_str());
        let text = if text.is_empty() {
            "(empty: the model gets no system prompt)"
        } else {
            text
        };
        f.render_widget(
            Paragraph::new(text)
                .wrap(Wrap { trim: false })
                .block(Block::bordered().title(" System prompt ")),
            preview,
        );
    }

    fn draw_options(&self, f: &mut Frame, area: Rect) {
        let o = &self.opts;
        let on = |b: bool| if b { "on" } else { "off" }.to_string();
        let models = self.chosen().len();
        let prompts = self.prompts.iter().filter(|r| r.ticked).count();
        let systems = self.sys_ticked.iter().filter(|t| **t).count();
        let calls = models * prompts * systems * o.runs;
        let rows: Vec<(String, String)> = vec![
            ("Runs per prompt, system and model".into(), o.runs.to_string()),
            ("Effort".into(), EFFORTS[o.effort].into()),
            ("Max output tokens".into(), o.max_tokens.to_string()),
            ("Timeout per call".into(), format!("{} s", o.timeout)),
            ("Render tools".into(), format!("{} (always on with openui)", on(o.render_tools))),
            ("Prompt coach".into(), format!("{} (also run each prompt as the coach would leave it)", on(o.coach))),
            ("Coach language".into(), o.coach_lang.clone()),
            ("Keep the responses".into(), on(o.keep_text)),
            ("Results folder".into(), o.out.clone()),
            (
                "▶ Start".into(),
                format!(
                    "{prompts} prompt{} × {systems} system prompt{} × {models} model{} × {} run{} = {calls} call{}{}",
                    plural(prompts),
                    plural(systems),
                    plural(models),
                    o.runs,
                    plural(o.runs),
                    plural(calls),
                    if o.coach { " (more with the coach)" } else { "" },
                ),
            ),
        ];
        let items: Vec<ListItem> = rows
            .into_iter()
            .map(|(k, v)| {
                ListItem::new(Line::from(vec![
                    Span::raw(format!("{k:<36}")),
                    Span::styled(v, Style::new().fg(ACCENT)),
                ]))
            })
            .collect();
        let list = List::new(items)
            .block(Block::bordered().title(" Options "))
            .highlight_style(Style::new().bg(Color::DarkGray))
            .highlight_symbol("▶ ");
        let mut state = ListState::default().with_selected(Some(self.cur_opt));
        f.render_stateful_widget(list, area, &mut state);
    }

    fn draw_running(&self, f: &mut Frame, area: Rect) {
        let [gauge, table, now] = Layout::vertical([
            Constraint::Length(3),
            Constraint::Fill(1),
            Constraint::Length(1),
        ])
        .areas(area);
        let done = self.finished.len();
        f.render_widget(
            Gauge::default()
                .block(Block::bordered().title(" Progress "))
                .gauge_style(Style::new().fg(ACCENT))
                .ratio(if self.total == 0 {
                    0.0
                } else {
                    (done as f64 / self.total as f64).min(1.0)
                })
                .label(format!("{done} / {}", self.total)),
            gauge,
        );
        let fit = table.height.saturating_sub(3) as usize;
        let start = self.finished.len().saturating_sub(fit);
        let rows: Vec<Row> = self.finished[start..]
            .iter()
            .map(|(p, s)| {
                let status = match &s.error {
                    None => Span::styled("ok", Style::new().fg(Color::Green)),
                    Some(e) => Span::styled(
                        e.lines()
                            .next()
                            .unwrap_or("")
                            .chars()
                            .take(40)
                            .collect::<String>(),
                        Style::new().fg(Color::Red),
                    ),
                };
                Row::new(vec![
                    Line::from(p.n.to_string()),
                    Line::from(p.prompt.clone()),
                    Line::from(p.system.clone()),
                    Line::from(p.model.clone()),
                    Line::from(fmt_ms(s.first_text_ms)),
                    Line::from(fmt_ms(Some(s.total_ms))),
                    Line::from(s.tokens_per_sec.map_or("–".into(), |v| format!("{v:.0}"))),
                    Line::from(s.output_tokens.to_string()),
                    Line::from(status),
                ])
            })
            .collect();
        let widths = [
            Constraint::Length(4),
            Constraint::Length(16),
            Constraint::Length(14),
            Constraint::Fill(1),
            Constraint::Length(10),
            Constraint::Length(10),
            Constraint::Length(8),
            Constraint::Length(8),
            Constraint::Length(30),
        ];
        f.render_widget(
            Table::new(rows, widths)
                .header(
                    Row::new([
                        "#", "prompt", "system", "model", "1st text", "total", "tok/s", "out tok",
                        "status",
                    ])
                    .style(Style::new().add_modifier(Modifier::BOLD)),
                )
                .block(Block::bordered().title(" Calls ")),
            table,
        );
        let line = match &self.running {
            Some(p) => format!(
                "waiting on {} for {} under {} …",
                p.model, p.prompt, p.system
            ),
            None => String::new(),
        };
        f.render_widget(
            Paragraph::new(line).style(Style::new().fg(Color::Yellow)),
            now,
        );
    }

    fn draw_done(&self, f: &mut Frame, area: Rect) {
        let [summary, paths] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(4)]).areas(area);
        let mut rows = Vec::new();
        if let Some(r) = &self.results {
            // Each system prompt's rows together, so their models line up.
            for (si, system) in r.systems.iter().enumerate() {
                for (mi, m) in r.models.iter().enumerate() {
                    let all: Vec<&Sample> = r
                        .samples
                        .iter()
                        .filter(|s| s.model == mi && s.system == si)
                        .collect();
                    if all.is_empty() {
                        continue;
                    }
                    let ok: Vec<&&Sample> = all.iter().filter(|s| s.ok).collect();
                    let med = |f: &dyn Fn(&Sample) -> Option<f64>| {
                        median(ok.iter().filter_map(|s| f(s)).collect())
                    };
                    rows.push(Row::new(vec![
                        system.clone(),
                        format!("{} · {}", m.login, m.model),
                        fmt_ms(med(&|s| s.first_text_ms)),
                        fmt_ms(med(&|s| Some(s.total_ms))),
                        med(&|s| s.tokens_per_sec).map_or("–".into(), |v| format!("{v:.1}")),
                        med(&|s| Some(s.input_tokens as f64))
                            .map_or("–".into(), |v| format!("{v:.0}")),
                        med(&|s| Some(s.output_tokens as f64))
                            .map_or("–".into(), |v| format!("{v:.0}")),
                        format!("{} / {}", all.len() - ok.len(), all.len()),
                        broken(&all),
                    ]));
                }
            }
        }
        let widths = [
            Constraint::Length(16),
            Constraint::Fill(1),
            Constraint::Length(10),
            Constraint::Length(10),
            Constraint::Length(8),
            Constraint::Length(8),
            Constraint::Length(8),
            Constraint::Length(8),
            Constraint::Length(12),
        ];
        f.render_widget(
            Table::new(rows, widths)
                .header(
                    Row::new([
                        "system",
                        "login · model (medians)",
                        "1st text",
                        "total",
                        "tok/s",
                        "in tok",
                        "out tok",
                        "failed",
                        "openui broken",
                    ])
                    .style(Style::new().add_modifier(Modifier::BOLD)),
                )
                .block(Block::bordered().title(" Results ")),
            summary,
        );
        let lines = match &self.paths {
            Some((j, h)) => vec![
                Line::from(format!("results: {}", j.display())),
                Line::from(format!("report:  {}", h.display())),
            ],
            None => vec![Line::from("results were not saved")],
        };
        f.render_widget(
            Paragraph::new(lines).block(Block::bordered().title(" Saved ")),
            paths,
        );
    }

    fn draw_past(&self, f: &mut Frame, area: Rect) {
        let rows: Vec<Row> = self
            .past
            .iter()
            .map(|r| {
                Row::new(vec![
                    if r.ticked { "[x]" } else { "[ ]" }.to_string(),
                    r.created
                        .replace('T', " ")
                        .trim_end_matches('Z')
                        .to_string(),
                    r.systems.clone(),
                    r.models.join(", "),
                    r.prompts.to_string(),
                    r.calls.to_string(),
                ])
            })
            .collect();
        let widths = [
            Constraint::Length(3),
            Constraint::Length(19),
            Constraint::Length(24),
            Constraint::Fill(1),
            Constraint::Length(8),
            Constraint::Length(6),
        ];
        let mut state = ratatui::widgets::TableState::default()
            .with_selected((!self.past.is_empty()).then_some(self.cur_past));
        f.render_stateful_widget(
            Table::new(rows, widths)
                .header(
                    Row::new([
                        "",
                        "when (UTC)",
                        "system prompts",
                        "models",
                        "prompts",
                        "calls",
                    ])
                    .style(Style::new().add_modifier(Modifier::BOLD)),
                )
                .row_highlight_style(Style::new().bg(Color::DarkGray))
                .block(
                    Block::bordered()
                        .title(format!(" Past runs in {} ", self.opts.out))
                        .title_bottom(
                            " merged reports line up the same models, prompts and system prompts ",
                        ),
                ),
            area,
            &mut state,
        );
    }
}

/// "1 / 2": of the openui-lang apps checked, how many have problems.
fn broken(samples: &[&Sample]) -> String {
    let checked: Vec<&Vec<String>> = samples
        .iter()
        .filter_map(|s| s.openui_errors.as_ref())
        .collect();
    if checked.is_empty() {
        return "–".into();
    }
    format!(
        "{} / {}",
        checked.iter().filter(|e| !e.is_empty()).count(),
        checked.len()
    )
}

fn draw_editor(f: &mut Frame, e: &Editor) {
    let area = centered(
        f.area(),
        f.area().width.saturating_sub(8).max(40),
        f.area().height.saturating_sub(4).max(8),
    );
    f.render_widget(Clear, area);
    let block = Block::bordered()
        .title(format!(" {} ", e.title))
        .title_bottom(" ctrl-s keep · esc cancel · enter new line ")
        .border_style(Style::new().fg(ACCENT));
    let inner = block.inner(area);
    f.render_widget(block, area);
    // Where the cursor is, in lines and columns, to scroll it into view.
    let row = e.text[..e.at].iter().filter(|c| **c == '\n').count() as u16;
    let col = (e.at - line_start(&e.text, e.at)) as u16;
    let v = row.saturating_sub(inner.height.saturating_sub(1));
    let h = col.saturating_sub(inner.width.saturating_sub(1));
    let text: String = e.text.iter().collect();
    f.render_widget(Paragraph::new(text).scroll((v, h)), inner);
    f.set_cursor_position((inner.x + col - h, inner.y + row - v));
}

fn line_start(text: &[char], at: usize) -> usize {
    text[..at]
        .iter()
        .rposition(|c| *c == '\n')
        .map_or(0, |i| i + 1)
}

fn line_end(text: &[char], at: usize) -> usize {
    text[at..]
        .iter()
        .position(|c| *c == '\n')
        .map_or(text.len(), |i| at + i)
}

/// A login's name as the tail of a custom provider key.
fn slug(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() {
        "endpoint".into()
    } else {
        s
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

fn kchars(n: usize) -> String {
    if n >= 1000 {
        format!("{:.1}k ch", n as f64 / 1000.0)
    } else {
        format!("{n} ch")
    }
}

fn cycle(i: usize, len: usize, step: isize) -> usize {
    (i as isize + step).rem_euclid(len as isize) as usize
}

fn fmt_ms(v: Option<f64>) -> String {
    match v {
        None => "–".into(),
        Some(v) if v >= 1000.0 => format!("{:.2} s", v / 1000.0),
        Some(v) => format!("{v:.0} ms"),
    }
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let h = v.len() / 2;
    Some(if v.len() % 2 == 1 {
        v[h]
    } else {
        (v[h - 1] + v[h]) / 2.0
    })
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let (w, h) = (w.min(area.width), h.min(area.height));
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_and_cycle() {
        assert_eq!(median(vec![3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(vec![1.0, 3.0]), Some(2.0));
        assert_eq!(median(vec![]), None);
        assert_eq!(cycle(0, 5, -1), 4);
        assert_eq!(cycle(4, 5, 1), 0);
        assert_eq!(slug("Ollama at home!"), "ollama-at-home");
    }

    fn text_of(term: &ratatui::Terminal<ratatui::backend::TestBackend>) -> String {
        term.backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect()
    }

    fn press(app: &mut App, c: KeyCode) {
        app.on_key(KeyEvent::new(c, KeyModifiers::NONE));
    }

    fn typed(app: &mut App, s: &str) {
        for c in s.chars() {
            press(app, KeyCode::Char(c));
        }
    }

    #[test]
    fn a_login_a_prompt_and_two_system_prompts_reach_the_run() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut app = App::new(rt.handle().clone(), Store::memory());
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 24)).unwrap();
        app.logins.clear();
        app.fetch.clear();
        app.models.clear();

        // A login to Anthropic: its key shows as dots, never as typed.
        press(&mut app, KeyCode::Char('a'));
        typed(&mut app, "Work");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.picker, Some(0));
        press(&mut app, KeyCode::Enter);
        typed(&mut app, "sk-secret-123");
        term.draw(|f| app.draw(f)).unwrap();
        let shown = text_of(&term);
        assert!(!shown.contains("sk-secret-123") && shown.contains("•••"));
        press(&mut app, KeyCode::Enter);
        term.draw(|f| app.draw(f)).unwrap();
        let shown = text_of(&term);
        assert!(
            !shown.contains("sk-secret-123")
                && shown.contains("Work")
                && shown.contains("key until you quit")
        );

        // A custom endpoint needs its URL; its key is optional.
        press(&mut app, KeyCode::Char('a'));
        typed(&mut app, "Box");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Up);
        press(&mut app, KeyCode::Enter);
        typed(&mut app, "http://box:8080/v1");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.logins[1].provider, "custom:box");
        app.logins[1].off = true;

        // A model added by hand.
        app.cur_login = 0;
        app.screen = Screen::Models;
        press(&mut app, KeyCode::Char('a'));
        typed(&mut app, "claude-test");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.chosen().len(), 1);
        press(&mut app, KeyCode::Char('n'));
        assert!(app.screen == Screen::Prompts);

        // A prompt made from two ticked ones, then edited.
        app.prompts.iter_mut().for_each(|r| r.ticked = false);
        app.prompts[0].ticked = true;
        app.prompts[1].ticked = true;
        press(&mut app, KeyCode::Char('m'));
        let made = app.editor.as_ref().unwrap().text.iter().collect::<String>();
        assert!(
            made.contains(&app.prompts[0].prompt.prompt)
                && made.contains(&app.prompts[1].prompt.prompt)
        );
        typed(&mut app, " Dark mode.");
        app.on_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        assert!(app.editor.is_none());
        let mine: Vec<&PromptRow> = app
            .prompts
            .iter()
            .filter(|r| r.group == Group::Mine)
            .collect();
        assert_eq!(mine.len(), 1);
        assert!(mine[0].prompt.prompt.ends_with("Dark mode.") && mine[0].ticked);
        app.prompts
            .iter_mut()
            .filter(|r| r.group != Group::Mine)
            .for_each(|r| r.ticked = false);
        press(&mut app, KeyCode::Char('n'));
        assert!(app.screen == Screen::Systems);

        // Two system prompts, side by side.
        app.sys_ticked.iter_mut().for_each(|t| *t = false);
        let tick = |app: &mut App, id: &str| {
            let i = app.systems.iter().position(|s| s.id == id).unwrap();
            app.sys_ticked[i] = true;
        };
        tick(&mut app, "compact");
        tick(&mut app, "none");
        press(&mut app, KeyCode::Char('n'));
        assert!(app.screen == Screen::Options);
        term.draw(|f| app.draw(f)).unwrap();
        assert!(text_of(&term).contains("1 prompt × 2 system prompts × 1 model × 1 run = 2 calls"));

        let (specs, clients, prompts, cfg) = app.prepare().unwrap();
        assert_eq!(
            (specs.len(), clients.len(), prompts.len(), cfg.runs),
            (1, 1, 1, 1)
        );
        assert_eq!(specs[0].login, "Work");
        let names: Vec<&str> = cfg.systems.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["compact", "none"]);
        assert!(!cfg.systems[0].text.is_empty() && cfg.systems[1].text.is_empty());
    }

    #[test]
    fn the_editor_moves_by_lines() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut app = App::new(rt.handle().clone(), Store::memory());
        app.edit("t", "abc\nde".into(), None);
        press(&mut app, KeyCode::Up);
        assert_eq!(app.editor.as_ref().unwrap().at, 2);
        press(&mut app, KeyCode::Home);
        press(&mut app, KeyCode::Char('>'));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::End);
        press(&mut app, KeyCode::Char('!'));
        let e = app.editor.as_ref().unwrap();
        assert_eq!(e.text.iter().collect::<String>(), ">abc\nde!");
    }
}
