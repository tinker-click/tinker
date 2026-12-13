//! tinker.eval: times the models Tinker talks to on a set of prompts, logs
//! latency and token counts per call, and writes the results side by side as
//! one HTML page.
//!
//!   tinker-eval                       (the terminal UI: logins, models, prompts,
//!                                      system prompts, options, the run, past runs)
//!   tinker-eval run -m anthropic:claude-opus-5-5 -m anthropic:claude-sonnet-5-5
//!   tinker-eval report eval-out/20261021-101500/results.json
//!   tinker-eval models --provider anthropic

mod bench;
mod openui_check;
mod prompts;
mod report;
mod store;
mod tui;

use anyhow::{anyhow, bail, Context, Result};
use bench::{ModelSpec, Progress, Results};
use ratatui::crossterm::{
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    terminal::{disable_raw_mode, enable_raw_mode},
};
use std::{
    collections::HashMap,
    fs,
    io::{IsTerminal, Write},
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};
use tinker_core::{llm::Client, provider::ProviderId};

const HELP: &str = "\
tinker.eval: time the models Tinker uses, then compare them side by side.

USAGE
  tinker-eval                      terminal UI: add model logins (keys kept in the
                                   OS keychain) and models, pick or write prompts,
                                   tick system prompts to compare, set the options,
                                   watch the run, merge past runs into one report
  tinker-eval run -m <model> [-m <model> ...] [options]
  tinker-eval report <results.json>... [-o report.html]
  tinker-eval check <results.json>...   check the openui-lang apps of past runs
                                   (needs Node) and rewrite their reports
  tinker-eval models [--provider <id>] [--api-key <key>] [--base-url <url>]

A <model> is `provider:model` (anthropic:claude-opus-5-5) or just `model` with
--provider. Providers: anthropic, openai, opencode-go, mistral, openrouter, local.
API keys are asked for when needed (typed hidden, kept in memory only), or
given with --api-key. They are never read from the environment or saved.
Several models can be listed with commas.

RUN OPTIONS
  -m, --model <spec>      model to test (repeatable)
  -p, --provider <id>     provider for models given without one [anthropic]
      --login <name>      use a login saved in the terminal UI: its provider,
                          endpoint and key (from the OS keychain); -m then
                          names just the model ids
      --prompts <file>    prompts: a .json file ([{id,title,prompt}] or
                          [\"text\", ...]) or a text file split by lines of ---
                          [built-in set of 6]
  -n, --runs <n>          runs per prompt and model [1]
      --system <name|file> compact | original | scholar | openui | none, the id
                          of one of your own in the desktop's library, or a
                          path [compact]; repeat it (or use commas) to run
                          every prompt under each, side by side
      --coach             after each prompt the prompt coach has questions for,
                          also run it as the coach would leave it (<id>+coach;
                          eval/short-prompts.txt and eval/vague-prompts.txt
                          hold short first requests)
      --coach-lang <code> the interface language the coach answers in [en]
      --render-tools      offer render_ui, so apps arrive as tool calls (always
                          on with openui, which also gets render_openui)
      --effort <level>    low | medium | high | xhigh | max [high]
      --max-tokens <n>    output limit per call [16000]
      --timeout <secs>    per call [360]
      --base-url <url>    override the provider's endpoint (all models)
      --api-key <key>     the key for every provider (else asked)
  -o, --out <dir>         output directory [eval-out/<timestamp>]
      --no-text           leave the responses out of the results
";

fn main() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = if args.is_empty() || args[0] == "tui" {
        // The terminal UI drives the runtime through a handle, from this thread.
        tui::run(rt.handle().clone())
    } else {
        rt.block_on(real_main(args))
    };
    if let Err(e) = result {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

async fn real_main(mut args: Vec<String>) -> Result<()> {
    if matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print!("{HELP}");
        return Ok(());
    }
    let cmd = args.remove(0);
    match cmd.as_str() {
        "run" => run(Opts::parse(args)?).await,
        "report" => report_cmd(args),
        "check" => check_cmd(args),
        "models" => models(Opts::parse(args)?).await,
        _ => bail!("unknown command `{cmd}` (try --help)"),
    }
}

#[derive(Default)]
struct Opts {
    models: Vec<String>,
    provider: Option<String>,
    login: Option<String>,
    prompts: Option<PathBuf>,
    runs: Option<usize>,
    systems: Vec<String>,
    effort: Option<String>,
    max_tokens: Option<u32>,
    timeout: Option<u64>,
    base_url: Option<String>,
    api_key: Option<String>,
    out: Option<PathBuf>,
    no_text: bool,
    render_tools: bool,
    coach: bool,
    coach_lang: Option<String>,
    rest: Vec<String>,
}

impl Opts {
    fn parse(args: Vec<String>) -> Result<Opts> {
        let mut o = Opts::default();
        let mut it = args.into_iter();
        while let Some(a) = it.next() {
            let mut val = |name: &str| -> Result<String> {
                it.next().ok_or_else(|| anyhow!("{name} needs a value"))
            };
            match a.as_str() {
                "-m" | "--model" => {
                    let v = val("--model")?;
                    o.models
                        .extend(v.split(',').filter(|s| !s.is_empty()).map(str::to_string));
                }
                "-p" | "--provider" => o.provider = Some(val("--provider")?),
                "--login" => o.login = Some(val("--login")?),
                "--prompts" => o.prompts = Some(val("--prompts")?.into()),
                "-n" | "--runs" => o.runs = Some(val("--runs")?.parse().context("--runs")?),
                "--system" => {
                    let v = val("--system")?;
                    o.systems
                        .extend(v.split(',').filter(|s| !s.is_empty()).map(str::to_string));
                }
                "--effort" => o.effort = Some(val("--effort")?),
                "--max-tokens" => {
                    o.max_tokens = Some(val("--max-tokens")?.parse().context("--max-tokens")?)
                }
                "--timeout" => o.timeout = Some(val("--timeout")?.parse().context("--timeout")?),
                "--base-url" => o.base_url = Some(val("--base-url")?),
                "--api-key" => o.api_key = Some(val("--api-key")?),
                "-o" | "--out" => o.out = Some(val("--out")?.into()),
                "--no-text" => o.no_text = true,
                "--render-tools" => o.render_tools = true,
                "--coach" => o.coach = true,
                "--coach-lang" => o.coach_lang = Some(val("--coach-lang")?),
                s if s.starts_with('-') && s.len() > 1 => bail!("unknown option `{s}`"),
                _ => o.rest.push(a),
            }
        }
        Ok(o)
    }
}

fn provider_of(key: &str) -> Result<ProviderId> {
    ProviderId::from_key(key).ok_or_else(|| anyhow!("unknown provider `{key}`"))
}

/// `provider:model`, or `model` under the default provider. Only the built-in
/// provider keys count as a prefix, so model ids that contain a colon
/// (`qwen3:8b` on Ollama) stay whole.
fn parse_spec(spec: &str, default: &str) -> Result<ModelSpec> {
    let (provider, model) = match spec.split_once(':') {
        Some((p, m)) if ProviderId::BUILTIN.iter().any(|b| b.key() == p) => (p, m),
        _ => (default, spec),
    };
    provider_of(provider)?;
    Ok(ModelSpec {
        provider: provider.to_string(),
        model: model.to_string(),
        login: String::new(),
    })
}

/// A client for one model. `base_url` empty means the provider's default.
pub(crate) fn make_client(
    spec: &ModelSpec,
    base_url: &str,
    key: Option<&str>,
    effort: &str,
) -> Result<Client> {
    let p = provider_of(&spec.provider)?;
    let base = if base_url.trim().is_empty() {
        p.default_base_url()
    } else {
        base_url.trim()
    };
    if p.needs_key() && key.map_or(true, str::is_empty) {
        bail!("no API key for {}", p.key());
    }
    Ok(Client {
        http: reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .build()?,
        provider: p,
        base_url: base.trim_end_matches('/').to_string(),
        api_key: key.filter(|k| !k.is_empty()).map(str::to_string),
        model: spec.model.clone(),
        effort: effort.to_string(),
        session: Some(format!("tinker-eval-{}", std::process::id())),
        context_window: 0,
    })
}

/// Read a secret from the terminal without echoing it.
fn read_secret(label: &str) -> Result<String> {
    if !std::io::stdin().is_terminal() {
        bail!("{label} is needed but there is no terminal to ask on; pass --api-key");
    }
    eprint!("{label}: ");
    std::io::stderr().flush().ok();
    enable_raw_mode()?;
    let mut secret = String::new();
    let outcome = loop {
        match event::read() {
            Ok(Event::Key(k)) if k.kind == KeyEventKind::Press => match k.code {
                KeyCode::Enter => break Ok(()),
                KeyCode::Esc => break Err(anyhow!("cancelled")),
                KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                    break Err(anyhow!("cancelled"))
                }
                KeyCode::Backspace => {
                    secret.pop();
                }
                KeyCode::Char(c) => secret.push(c),
                _ => {}
            },
            Ok(Event::Paste(s)) => secret.push_str(s.trim()),
            Ok(_) => {}
            Err(e) => break Err(e.into()),
        }
    };
    disable_raw_mode().ok();
    eprintln!();
    outcome?;
    Ok(secret.trim().to_string())
}

/// `<root>/<timestamp>`, the folder a run's results go to.
pub(crate) fn run_dir(root: &std::path::Path, created: &str) -> PathBuf {
    let stamp: String = created.chars().filter(char::is_ascii_digit).collect();
    root.join(format!("{}-{}", &stamp[..8], &stamp[8..]))
}

/// Write `results.json` and `report.html` into `out` (default `eval-out/<timestamp>`).
pub(crate) fn save(results: &Results, out: Option<PathBuf>) -> Result<(PathBuf, PathBuf)> {
    let dir = out.unwrap_or_else(|| run_dir("eval-out".as_ref(), &results.created));
    fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let json_path = dir.join("results.json");
    let html_path = dir.join("report.html");
    fs::write(&json_path, serde_json::to_string_pretty(results)?)?;
    fs::write(&html_path, report::html(std::slice::from_ref(results))?)?;
    Ok((json_path, html_path))
}

async fn run(mut o: Opts) -> Result<()> {
    if o.models.is_empty() {
        bail!("name at least one model with -m (e.g. -m anthropic:claude-opus-5-5), or run tinker-eval with no arguments for the terminal UI");
    }
    // A saved login stands for the provider, its endpoint and its key.
    let login = match &o.login {
        Some(name) => Some(
            store::Store::open()
                .load()
                .logins
                .into_iter()
                .find(|l| &l.name == name)
                .ok_or_else(|| {
                    anyhow!("no saved login named `{name}` (add it in the terminal UI)")
                })?,
        ),
        None => None,
    };
    if let Some(l) = &login {
        if l.needs_key() && l.key.is_empty() {
            bail!(
                "the login `{}` has no key; set one in the terminal UI",
                l.name
            );
        }
        o.provider = Some(l.provider.clone());
        if o.base_url.is_none() && !l.base_url.is_empty() {
            o.base_url = Some(l.base_url.clone());
        }
    }
    let default = o.provider.clone().unwrap_or_else(|| "anthropic".into());
    let specs: Vec<ModelSpec> = o
        .models
        .iter()
        .map(|m| match &login {
            // Model ids may hold a colon of their own: take them whole.
            Some(l) => Ok(ModelSpec {
                provider: l.provider.clone(),
                model: m.clone(),
                login: l.name.clone(),
            }),
            None => parse_spec(m, &default),
        })
        .collect::<Result<_>>()?;
    let effort = o.effort.clone().unwrap_or_else(|| "high".into());

    // One key per provider, asked for the first time it is needed.
    let mut keys: HashMap<String, String> = HashMap::new();
    if let Some(l) = &login {
        keys.insert(l.provider.clone(), l.key.clone());
    }
    let mut clients = Vec::new();
    for spec in &specs {
        let p = provider_of(&spec.provider)?;
        if p.needs_key() && !keys.contains_key(&spec.provider) {
            let key = match &o.api_key {
                Some(k) => k.clone(),
                None => read_secret(&format!("{} API key", p.label()))?,
            };
            keys.insert(spec.provider.clone(), key);
        }
        clients.push(make_client(
            spec,
            o.base_url.as_deref().unwrap_or(""),
            keys.get(&spec.provider).map(String::as_str),
            &effort,
        )?);
    }

    let mut prompts = prompts::load(o.prompts.as_deref())?;
    if o.coach {
        prompts = prompts::with_coached(prompts, o.coach_lang.as_deref().unwrap_or("en"));
    }
    let names = if o.systems.is_empty() {
        vec!["compact".to_string()]
    } else {
        o.systems.clone()
    };
    let systems = names
        .iter()
        .map(|n| prompts::system(n))
        .collect::<Result<Vec<_>>>()?;
    let cfg = bench::Config {
        systems,
        effort,
        max_tokens: o.max_tokens.unwrap_or(16_000),
        runs: o.runs.unwrap_or(1).max(1),
        timeout: Duration::from_secs(o.timeout.unwrap_or(360)),
        keep_text: !o.no_text,
        render_tools: o.render_tools,
        cancel: Arc::new(AtomicBool::new(false)),
    };

    let results = bench::run(
        &specs,
        &clients,
        &prompts,
        &cfg,
        &mut |p: Progress| match p.sample {
            None if cfg.systems.len() > 1 => eprint!(
                "[{}/{}] {:<16} {:<10} {} ... ",
                p.n, p.total, p.prompt, p.system, p.model
            ),
            None => eprint!("[{}/{}] {:<16} {} ... ", p.n, p.total, p.prompt, p.model),
            Some(s) => match &s.error {
                None => eprintln!(
                    "ttft {} total {:.2}s {} out tok{}",
                    s.first_text_ms
                        .map(|v| format!("{v:.0}ms"))
                        .unwrap_or_else(|| "-".into()),
                    s.total_ms / 1000.0,
                    s.output_tokens,
                    s.tokens_per_sec
                        .map(|v| format!(" ({v:.0} tok/s)"))
                        .unwrap_or_default()
                ),
                Some(e) => eprintln!("FAILED: {}", e.lines().next().unwrap_or("")),
            },
        },
    )
    .await;

    let mut results = results;
    match openui_check::check(&mut results.samples) {
        Ok(_) => {
            if let Some(line) = openui_check::summary(&results.samples) {
                eprintln!("\n{line}");
                print_problems(&results);
            }
        }
        Err(e) => eprintln!("\nopenui-lang apps not checked: {e:#}"),
    }
    let (json_path, html_path) = save(&results, o.out)?;
    eprintln!(
        "\nresults: {}\nreport:  {}",
        json_path.display(),
        html_path.display()
    );
    Ok(())
}

/// The openui-lang apps with problems, one block each.
fn print_problems(r: &Results) {
    for s in &r.samples {
        let Some(problems) = s.openui_errors.as_ref().filter(|p| !p.is_empty()) else {
            continue;
        };
        eprintln!(
            "  {} · {} · {} · run {}:",
            r.prompts[s.prompt].id,
            r.systems.get(s.system).unwrap_or(&r.system),
            r.models[s.model].model,
            s.run + 1
        );
        for p in problems {
            eprintln!("    - {}", p.lines().next().unwrap_or(""));
        }
    }
}

fn check_cmd(args: Vec<String>) -> Result<()> {
    let o = Opts::parse(args)?;
    if o.rest.is_empty() {
        bail!("give at least one results.json");
    }
    for p in &o.rest {
        let path = PathBuf::from(p);
        let raw = fs::read_to_string(&path).with_context(|| format!("reading {p}"))?;
        let mut r: Results = serde_json::from_str(&raw).with_context(|| format!("parsing {p}"))?;
        openui_check::check(&mut r.samples)?;
        let dir = path.parent().map(PathBuf::from).unwrap_or_default();
        save(&r, Some(dir))?;
        eprintln!(
            "{p}: {}",
            openui_check::summary(&r.samples).unwrap_or_else(|| "no openui-lang apps".into())
        );
        print_problems(&r);
    }
    Ok(())
}

fn report_cmd(args: Vec<String>) -> Result<()> {
    let o = Opts::parse(args)?;
    if o.rest.is_empty() {
        bail!("give at least one results.json");
    }
    let all: Vec<Results> = o
        .rest
        .iter()
        .map(|p| {
            let raw = fs::read_to_string(p).with_context(|| format!("reading {p}"))?;
            serde_json::from_str(&raw).with_context(|| format!("parsing {p}"))
        })
        .collect::<Result<_>>()?;
    let out = o.out.unwrap_or_else(|| "report.html".into());
    fs::write(&out, report::html(&all)?)?;
    eprintln!("report: {}", out.display());
    Ok(())
}

async fn models(o: Opts) -> Result<()> {
    let spec = ModelSpec {
        provider: o.provider.clone().unwrap_or_else(|| "anthropic".into()),
        model: String::new(),
        login: String::new(),
    };
    let p = provider_of(&spec.provider)?;
    let key = match (&o.api_key, p.needs_key()) {
        (Some(k), _) => Some(k.clone()),
        (None, true) => Some(read_secret(&format!("{} API key", p.label()))?),
        (None, false) => None,
    };
    let client = make_client(
        &spec,
        o.base_url.as_deref().unwrap_or(""),
        key.as_deref(),
        "high",
    )?;
    for m in client.list_models().await? {
        println!("{}:{}", spec.provider, m.id);
    }
    Ok(())
}
