//! MCP connectors: Model Context Protocol servers run as local programs and
//! offered to the assistant like any other connector.
//!
//! A server is a folder holding one `mcp.toml`, in the same plugin folders as
//! `connector.toml` (see `plugin.rs`). The file says which program to run and
//! which settings it needs; the tools come from the server itself
//! (`tools/list`) once it has started. Like a plugin, it is off until the user
//! approves the exact command on a card, and a changed file has to be approved
//! again, so nothing is started before that. Tools the server marks read-only
//! follow the rules for reads; every other tool counts as a change and is asked
//! about once per session.
//!
//! The server starts the first time it is needed, stays running, and starts
//! again if it stops. Settings may be used in `args` and `env` as `{{key}}`.
//!
//! Here: `client` (the protocol over stdio), `manifest` (the file, checked)
//! and this file (the `Connector` and finding the folders).

mod client;
mod manifest;

use super::plugin::{PluginMeta, Problem, Source};
use super::{Access, Connector, Field, Tool, Values};
use client::{Client, Spawn, CALL_TIMEOUT};
use futures_util::future::BoxFuture;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, RwLock},
    time::{Duration, Instant},
};
use tinker_core::mcp::call_result;

pub(super) const MANIFEST: &str = "mcp.toml";
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
/// After a failed start, how long before the next turn tries again.
const RETRY_AFTER: Duration = Duration::from_secs(60);

/// A tool of the running server, as the assistant sees it.
struct McpTool {
    name: &'static str,
    /// The server's own name for it.
    remote: String,
    title: &'static str,
    description: &'static str,
    schema: Value,
    access: Access,
}

struct Running {
    client: Arc<Client>,
    /// The command line it was started with; a change in settings restarts it.
    key: String,
}

pub struct McpServer {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    guide: &'static str,
    fields: Vec<Field>,
    command: String,
    args: Vec<String>,
    env: Vec<(String, String)>,
    meta: PluginMeta,
    running: tokio::sync::Mutex<Option<Running>>,
    tools: RwLock<Vec<McpTool>>,
    listed: Mutex<bool>,
    failed: Mutex<Option<(Instant, String)>>,
}

fn leak(s: impl Into<String>) -> &'static str {
    Box::leak(s.into().into_boxed_str())
}

/// Names live for the rest of the process; a server that restarts gets the
/// same ones again.
fn intern(s: &str) -> &'static str {
    static NAMES: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let mut m = NAMES.get_or_init(Default::default).lock().unwrap();
    m.entry(s.to_string()).or_insert_with(|| leak(s))
}

fn fill(template: &str, values: &Values) -> String {
    let mut out = template.to_string();
    for (k, v) in values {
        out = out.replace(&format!("{{{{{k}}}}}"), v);
    }
    out
}

/// A tool of the server as the engine reads it (`tinker_core::mcp`, which the mobile apps share).
fn parse_tool(id: &str, t: &Value, taken: &mut Vec<String>) -> Option<McpTool> {
    let d = tinker_core::mcp::parse_tool(id, t, taken)?;
    Some(McpTool {
        name: intern(&d.name),
        remote: d.remote,
        title: intern(&d.title),
        description: intern(&d.description),
        schema: d.schema,
        access: if d.read_only {
            Access::Read
        } else {
            Access::Change
        },
    })
}

impl McpServer {
    fn spawn_spec(&self, values: &Values) -> Spawn {
        let mut env: Vec<(String, String)> = self
            .env
            .iter()
            .map(|(k, v)| (k.clone(), fill(v, values)))
            .collect();
        env.sort();
        Spawn {
            command: self.command.clone(),
            args: self.args.iter().map(|a| fill(a, values)).collect(),
            env,
            cwd: crate::tools::home(),
        }
    }

    /// The running client, starting (or restarting) the server when needed.
    async fn ensure(&self, values: &Values) -> Result<(), String> {
        let spec = self.spawn_spec(values);
        let key = format!("{:?}{:?}{:?}", spec.command, spec.args, spec.env);
        let mut running = self.running.lock().await;
        if running
            .as_ref()
            .is_some_and(|r| r.client.alive() && r.key == key)
        {
            return Ok(());
        }
        *running = None; // drops the old process
        let started = async {
            let client = Client::start(&spec).await?;
            let listed = client.list_tools().await?;
            Ok::<_, String>((client, listed))
        }
        .await;
        match started {
            Ok((client, listed)) => {
                let mut taken = Vec::new();
                let tools: Vec<McpTool> = listed
                    .iter()
                    .filter_map(|t| parse_tool(self.id, t, &mut taken))
                    .collect();
                *self.tools.write().unwrap() = tools;
                *self.listed.lock().unwrap() = true;
                *self.failed.lock().unwrap() = None;
                *running = Some(Running {
                    client: Arc::new(client),
                    key,
                });
                Ok(())
            }
            Err(e) => {
                *self.failed.lock().unwrap() = Some((Instant::now(), e.clone()));
                Err(e)
            }
        }
    }

    /// Stop the server (it starts again when next needed).
    fn stop(&self) {
        if let Ok(mut r) = self.running.try_lock() {
            *r = None;
        }
    }
}

impl Connector for McpServer {
    fn id(&self) -> &'static str {
        self.id
    }
    fn name(&self) -> &'static str {
        self.name
    }
    fn description(&self) -> &'static str {
        self.description
    }
    fn guide(&self) -> &'static str {
        self.guide
    }
    fn fields(&self) -> Vec<Field> {
        self.fields.clone()
    }
    fn tools(&self) -> Vec<Tool> {
        self.tools
            .read()
            .unwrap()
            .iter()
            .map(|t| Tool {
                name: t.name,
                title: t.title,
                description: t.description,
                schema: t.schema.clone(),
                access: t.access,
            })
            .collect()
    }
    fn plugin(&self) -> Option<&PluginMeta> {
        Some(&self.meta)
    }

    fn is_warm(&self) -> bool {
        *self.listed.lock().unwrap()
            || self
                .failed
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|(at, _)| at.elapsed() < RETRY_AFTER)
    }
    fn warm<'a>(&'a self, values: &'a Values) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(self.ensure(values))
    }
    fn note(&self) -> Option<String> {
        self.failed.lock().unwrap().as_ref().map(|(_, e)| {
            format!(
                "it could not be started ({}). Tell the user to check it with /connectors.",
                e.lines().next().unwrap_or("")
            )
        })
    }

    fn test<'a>(&'a self, values: &'a Values) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            self.ensure(values).await?;
            let n = self.tools.read().unwrap().len();
            Ok(format!("{} started and offers {n} tools.", self.name))
        })
    }

    fn call<'a>(
        &'a self,
        tool: &'a str,
        values: &'a Values,
        args: &'a Value,
    ) -> BoxFuture<'a, Result<Value, String>> {
        Box::pin(async move {
            self.ensure(values).await?;
            let remote = self
                .tools
                .read()
                .unwrap()
                .iter()
                .find(|t| t.name == tool)
                .map(|t| t.remote.clone())
                .ok_or_else(|| format!("Unknown tool `{tool}`."))?;
            let args = if args.is_object() {
                args.clone()
            } else {
                json!({})
            };
            let client = match self.running.lock().await.as_ref() {
                Some(r) => r.client.clone(),
                None => return Err("The MCP server is not running.".into()),
            };
            let answer = client
                .request(
                    "tools/call",
                    json!({"name": remote, "arguments": args}),
                    CALL_TIMEOUT,
                )
                .await?;
            call_result(&answer)
        })
    }

    fn describe(&self, tool: &str, args: &Value) -> String {
        let title = self
            .tools
            .read()
            .unwrap()
            .iter()
            .find(|t| t.name == tool)
            .map_or(tool, |t| t.title);
        let args = match args {
            Value::Object(m) if !m.is_empty() => {
                serde_json::to_string_pretty(args).unwrap_or_default()
            }
            _ => String::new(),
        };
        format!(
            "{title}\nvia the {} program: {}\n\n{args}",
            self.name, self.meta.command
        )
    }
}

/// Servers compiled already, by manifest hash and source, and every server
/// ever started, so that a scan can stop the ones that are gone.
fn loaded() -> &'static Mutex<HashMap<(String, Source), &'static McpServer>> {
    static LOADED: OnceLock<Mutex<HashMap<(String, Source), &'static McpServer>>> = OnceLock::new();
    LOADED.get_or_init(Default::default)
}

fn read_manifest(file: &Path) -> Result<(String, String), String> {
    let meta = std::fs::metadata(file).map_err(|e| e.to_string())?;
    if meta.len() > MAX_MANIFEST_BYTES {
        return Err(format!(
            "{MANIFEST} is larger than {} KB.",
            MAX_MANIFEST_BYTES / 1024
        ));
    }
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
    let hash = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let text = String::from_utf8(bytes).map_err(|_| format!("{MANIFEST} is not UTF-8 text."))?;
    Ok((text, hash))
}

/// Read every `mcp.toml` under the plugin folders. `reserved` says which ids
/// are taken by other connectors.
pub fn discover(
    dirs: &[(PathBuf, Source)],
    reserved: &dyn Fn(&str) -> bool,
) -> (Vec<&'static dyn Connector>, Vec<Problem>) {
    let mut found: Vec<&'static McpServer> = Vec::new();
    let mut problems = Vec::new();
    for (dir, source) in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut folders: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        folders.sort();
        for folder in folders {
            let file = folder.join(MANIFEST);
            if !file.is_file() {
                continue;
            }
            let problem = |error: String| Problem {
                path: file.display().to_string(),
                error,
            };
            let (text, hash) = match read_manifest(&file) {
                Ok(x) => x,
                Err(e) => {
                    problems.push(problem(e));
                    continue;
                }
            };
            let cached = loaded()
                .lock()
                .unwrap()
                .get(&(hash.clone(), *source))
                .copied();
            let server = match cached {
                Some(s) => s,
                None => match manifest::compile(&text, hash.clone(), *source, &file) {
                    Ok(s) => {
                        let s: &'static McpServer = Box::leak(Box::new(s));
                        loaded().lock().unwrap().insert((hash, *source), s);
                        s
                    }
                    Err(e) => {
                        problems.push(problem(e));
                        continue;
                    }
                },
            };
            if reserved(server.id) {
                problems.push(problem(format!(
                    "`{}` is the id of another connector.",
                    server.id
                )));
            } else if let Some(other) = found.iter().find(|s| s.id == server.id) {
                problems.push(problem(format!(
                    "`{}` is already provided by {}.",
                    server.id, other.meta.path
                )));
            } else {
                found.push(server);
            }
        }
    }
    // Servers whose file is gone or changed stop running.
    for s in loaded().lock().unwrap().values() {
        if !found.iter().any(|f| std::ptr::eq(*f, *s)) {
            s.stop();
        }
    }
    (
        found
            .into_iter()
            .map(|s| s as &'static dyn Connector)
            .collect(),
        problems,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny MCP server in Python, run by the test below.
    const FAKE: &str = r#"
import sys, json
for line in sys.stdin:
    m = json.loads(line)
    if "id" not in m:
        continue
    method = m["method"]
    if method == "initialize":
        r = {"protocolVersion": "2025-03-26", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake", "version": "1"}}
    elif method == "tools/list":
        r = {"tools": [
            {"name": "echo", "description": "Echo.", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}, "annotations": {"readOnlyHint": True}},
            {"name": "do.thing", "inputSchema": {"type": "object"}}]}
    elif method == "tools/call":
        p = m["params"]
        if p["name"] == "echo":
            r = {"content": [{"type": "text", "text": "echo: " + p["arguments"].get("text", "") + " " + sys.argv[1]}]}
        else:
            r = {"isError": True, "content": [{"type": "text", "text": "nope"}]}
    else:
        r = {}
    print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}), flush=True)
"#;

    #[tokio::test]
    #[cfg_attr(
        feature = "appstore",
        ignore = "the App Store build starts no MCP servers"
    )]
    async fn talks_to_a_server() {
        let _dir_tmp = tempfile::tempdir().unwrap();
        let dir = _dir_tmp.path().to_path_buf();
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("fake.py");
        std::fs::write(&script, FAKE).unwrap();
        let python = if cfg!(windows) { "python" } else { "python3" };
        if std::process::Command::new(python)
            .arg("--version")
            .output()
            .is_err()
        {
            return; // nothing to run the fake server with
        }
        let text = format!(
            "id = \"fake\"\nname = \"Fake\"\ndescription = \"Test.\"\ncommand = \"{python}\"\nargs = [{:?}, \"{{{{who}}}}\"]\n[[fields]]\nkey = \"who\"\nlabel = \"Who\"\ndefault = \"me\"\n",
            script.display().to_string()
        );
        let s = manifest::compile(&text, "h".into(), Source::User, &dir).unwrap();
        let values: Values = [("who".to_string(), "me".to_string())].into();
        s.warm(&values).await.unwrap();
        assert!(s.is_warm());

        let tools = s.tools();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0].name, "fake_echo");
        assert_eq!(tools[0].access, Access::Read);
        assert_eq!(tools[1].name, "fake_do_thing");
        assert_eq!(tools[1].access, Access::Change);

        let out = s
            .call("fake_echo", &values, &json!({"text": "hi"}))
            .await
            .unwrap();
        assert_eq!(out, json!("echo: hi me"));
        let err = s
            .call("fake_do_thing", &values, &json!({}))
            .await
            .unwrap_err();
        assert_eq!(err, "nope");

        // A changed setting restarts the server with the new command line.
        let other: Values = [("who".to_string(), "you".to_string())].into();
        let out = s
            .call("fake_echo", &other, &json!({"text": "x"}))
            .await
            .unwrap();
        assert_eq!(out, json!("echo: x you"));
        s.stop();
    }

    #[tokio::test]
    #[cfg_attr(
        feature = "appstore",
        ignore = "the App Store build starts no MCP servers"
    )]
    async fn a_missing_program_is_reported() {
        let text = "id = \"nope\"\nname = \"Nope\"\ndescription = \"x\"\ncommand = \"tenkts-no-such-program\"\n";
        let s = manifest::compile(text, "h".into(), Source::User, Path::new("mcp.toml")).unwrap();
        let err = s.warm(&Values::new()).await.unwrap_err();
        assert!(err.contains("Could not start"), "{err}");
        assert!(s.is_warm(), "a failed start is not retried at once");
        assert!(s.note().is_some());
    }
}
