//! A Model Context Protocol client over stdio: one child process, JSON-RPC 2.0
//! messages one per line. Only what connectors need: `initialize`,
//! `tools/list` and `tools/call`.

use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::PathBuf,
    process::Stdio,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, Command},
    sync::{oneshot, Mutex as AsyncMutex},
};

/// Newest protocol version this client knows. A server answers with the one it
/// speaks; any version that uses `tools/list` and `tools/call` works.
const PROTOCOL: &str = "2025-03-26";
/// The first start may download the server (`npx -y …`).
pub const START_TIMEOUT: Duration = Duration::from_secs(120);
pub const CALL_TIMEOUT: Duration = Duration::from_secs(120);
const STDERR_KEPT: usize = 4096;

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

/// What to run.
pub struct Spawn {
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
}

pub struct Client {
    stdin: Arc<AsyncMutex<ChildStdin>>,
    pending: Pending,
    next: AtomicU64,
    alive: Arc<AtomicBool>,
    stderr: Arc<Mutex<String>>,
    /// Killed when the client is dropped.
    _child: Child,
}

/// `npx` is `npx.cmd` on Windows, which `CreateProcess` does not find by itself.
fn resolve(command: &str) -> String {
    #[cfg(windows)]
    {
        if !command.contains(['\\', '/']) {
            let exts = std::env::var("PATHEXT").unwrap_or(".COM;.EXE;.BAT;.CMD".into());
            let has_ext = std::path::Path::new(command).extension().is_some();
            for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
                let plain = dir.join(command);
                if has_ext && plain.is_file() {
                    return plain.display().to_string();
                }
                for ext in exts.split(';').filter(|e| !e.is_empty()) {
                    let p = dir.join(format!("{command}{ext}"));
                    if p.is_file() {
                        return p.display().to_string();
                    }
                }
            }
        }
    }
    command.to_string()
}

impl Client {
    /// Start the process and complete the handshake.
    pub async fn start(spawn: &Spawn) -> Result<Client, String> {
        // Programs started from the sandbox inherit it, so servers run with npx,
        // uvx and the like cannot work there.
        if cfg!(feature = "appstore") {
            return Err(
                "Local MCP servers are not available in the Mac App Store version of Tinker."
                    .into(),
            );
        }
        let mut cmd = Command::new(resolve(&spawn.command));
        cmd.args(&spawn.args)
            .envs(spawn.env.iter().map(|(k, v)| (k, v)))
            .current_dir(&spawn.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Could not start `{}`: {e}", spawn.command))?;
        let stdin = Arc::new(AsyncMutex::new(child.stdin.take().ok_or("no stdin")?));
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let mut err = child.stderr.take().ok_or("no stderr")?;

        let pending: Pending = Default::default();
        let alive = Arc::new(AtomicBool::new(true));
        let stderr: Arc<Mutex<String>> = Default::default();

        // Keep the end of what the server writes to stderr, to explain a failure.
        let tail = stderr.clone();
        tokio::spawn(async move {
            let mut buf = [0u8; 1024];
            while let Ok(n) = err.read(&mut buf).await {
                if n == 0 {
                    break;
                }
                let mut t = tail.lock().unwrap();
                t.push_str(&String::from_utf8_lossy(&buf[..n]));
                if t.len() > STDERR_KEPT {
                    let mut cut = t.len() - STDERR_KEPT;
                    while !t.is_char_boundary(cut) {
                        cut += 1;
                    }
                    t.drain(..cut);
                }
            }
        });

        // Route answers to whoever waits for them; refuse what the server asks.
        let (p, a, w, tail) = (
            pending.clone(),
            alive.clone(),
            stdin.clone(),
            stderr.clone(),
        );
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                    continue; // servers may print other things on stdout
                };
                let id = msg.get("id").cloned();
                if let Some(method) = msg.get("method").and_then(Value::as_str) {
                    if let Some(id) = id {
                        let reply = if method == "ping" {
                            json!({"jsonrpc": "2.0", "id": id, "result": {}})
                        } else {
                            json!({"jsonrpc": "2.0", "id": id,
                                "error": {"code": -32601, "message": "Method not supported."}})
                        };
                        let _ = write_line(&w, &reply).await;
                    }
                    continue;
                }
                let Some(id) = id.and_then(|i| i.as_u64()) else {
                    continue;
                };
                let outcome = match msg.get("error") {
                    Some(e) => Err(e
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("The server returned an error.")
                        .to_string()),
                    None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
                };
                if let Some(tx) = p.lock().unwrap().remove(&id) {
                    let _ = tx.send(outcome);
                }
            }
            a.store(false, Ordering::SeqCst);
            let why = exit_message(&tail);
            for (_, tx) in p.lock().unwrap().drain() {
                let _ = tx.send(Err(why.clone()));
            }
        });

        let client = Client {
            stdin,
            pending,
            next: AtomicU64::new(1),
            alive,
            stderr,
            _child: child,
        };
        client
            .request(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL,
                    "capabilities": {},
                    "clientInfo": {"name": "tinker", "version": env!("CARGO_PKG_VERSION")},
                }),
                START_TIMEOUT,
            )
            .await?;
        client
            .send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await?;
        Ok(client)
    }

    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    async fn send(&self, msg: &Value) -> Result<(), String> {
        write_line(&self.stdin, msg)
            .await
            .map_err(|_| exit_message(&self.stderr))
    }

    pub async fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        if !self.alive() {
            return Err(exit_message(&self.stderr));
        }
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let sent = self
            .send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        if let Err(e) = sent {
            self.pending.lock().unwrap().remove(&id);
            return Err(e);
        }
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err(exit_message(&self.stderr)),
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                Err(format!(
                    "The server did not answer `{method}` within {}s.{}",
                    timeout.as_secs(),
                    stderr_note(&self.stderr)
                ))
            }
        }
    }

    /// Every tool the server offers (`tools/list` is paged).
    pub async fn list_tools(&self) -> Result<Vec<Value>, String> {
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..20 {
            let params = cursor.as_ref().map_or(json!({}), |c| json!({"cursor": c}));
            let r = self.request("tools/list", params, START_TIMEOUT).await?;
            if let Some(list) = r.get("tools").and_then(Value::as_array) {
                tools.extend(list.iter().cloned());
            }
            cursor = r
                .get("nextCursor")
                .and_then(Value::as_str)
                .map(str::to_string);
            if cursor.is_none() {
                break;
            }
        }
        Ok(tools)
    }
}

async fn write_line(stdin: &AsyncMutex<ChildStdin>, msg: &Value) -> std::io::Result<()> {
    let mut line = msg.to_string();
    line.push('\n');
    let mut w = stdin.lock().await;
    w.write_all(line.as_bytes()).await?;
    w.flush().await
}

fn stderr_note(stderr: &Mutex<String>) -> String {
    let t = stderr.lock().unwrap();
    let t = t.trim();
    if t.is_empty() {
        String::new()
    } else {
        format!("\nThe server said: {t}")
    }
}

fn exit_message(stderr: &Mutex<String>) -> String {
    format!("The MCP server stopped.{}", stderr_note(stderr))
}
