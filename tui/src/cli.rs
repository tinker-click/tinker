//! Runs `tinker-cli` and other programs on the server. Every change goes through
//! `tinker-cli`, so it is backed up and noted in the audit log exactly as on the
//! command line.

use serde_json::Value;
use std::{
    cell::Cell,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

pub struct Cli {
    pub bin: PathBuf,
    /// The folder holding `tinker.sqlite`; `None` leaves it to tinker-cli (./data).
    pub data: Option<PathBuf>,
    /// Run tinker-cli as this account through `sudo -n -u` (`--as`): the TUI
    /// runs as the administrator, only the database work as the account that
    /// owns it. `None`: run it as this program runs.
    pub run_as: Option<String>,
    /// sudo wanted a password (it went stale): the main loop asks for it.
    pub sudo_expired: Cell<bool>,
}

impl Cli {
    /// `tinker-cli` from (in order) `--cli`, `$TINKER_CLI`, beside this program,
    /// `/usr/local/bin`, else the PATH. The data folder from `--data`,
    /// `$TENKTS_SERVER_DATA`, else `/var/lib/tenkts` when it exists.
    pub fn locate(bin: Option<PathBuf>, data: Option<PathBuf>) -> Cli {
        let name = if cfg!(windows) {
            "tinker-cli.exe"
        } else {
            "tinker-cli"
        };
        let bin = bin
            .or_else(|| std::env::var_os("TINKER_CLI").map(PathBuf::from))
            .or_else(|| {
                let beside = std::env::current_exe().ok()?.with_file_name(name);
                beside.is_file().then_some(beside)
            })
            .or_else(|| {
                let installed = PathBuf::from("/usr/local/bin/tinker-cli");
                installed.is_file().then_some(installed)
            })
            .unwrap_or_else(|| PathBuf::from(name));
        let data = data
            .or_else(|| std::env::var_os("TENKTS_SERVER_DATA").map(PathBuf::from))
            .or_else(|| {
                let service = PathBuf::from("/var/lib/tenkts");
                service.is_dir().then_some(service)
            });
        Cli {
            bin,
            data,
            run_as: None,
            sudo_expired: Cell::new(false),
        }
    }

    /// The command that runs tinker-cli with `args`.
    pub fn command(&self, args: &[String]) -> Command {
        let mut c = match &self.run_as {
            Some(user) => {
                // -n: never ask (that would hang the screen); a stale sudo is
                // asked for again by the main loop.
                let mut c = Command::new("sudo");
                c.args(["-n", "-u", user, "--", "env"]);
                // sudo starts from a clean environment; this one may matter.
                if let Some(f) = std::env::var_os("TENKTS_SERVER_SECRET_FILE") {
                    let mut kv = std::ffi::OsString::from("TENKTS_SERVER_SECRET_FILE=");
                    kv.push(f);
                    c.arg(kv);
                }
                c.arg(&self.bin);
                c
            }
            None => Command::new(&self.bin),
        };
        c.args(args).arg("--json");
        if let Some(d) = &self.data {
            c.arg("--data").arg(d);
        }
        c
    }

    /// The data folder as shown to people.
    pub fn data_shown(&self) -> String {
        self.data
            .as_ref()
            .map(|d| d.display().to_string())
            .unwrap_or_else(|| "./data".into())
    }

    /// Run `tinker-cli <args> --json`, with `stdin` (a password or key, never on
    /// the command line) when given. Returns its json, or the error it gave.
    pub fn run(&self, args: &[String], stdin: Option<&str>) -> Result<Value, String> {
        let mut c = self.command(args);
        c.stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| {
            format!(
                "cannot run {}: {e} (use --cli <path> or set TINKER_CLI)",
                self.bin.display()
            )
        })?;
        if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
            pipe.write_all(text.as_bytes())
                .and_then(|_| pipe.write_all(b"\n"))
                .map_err(|e| format!("cannot talk to tinker-cli: {e}"))?;
        }
        let out = child
            .wait_with_output()
            .map_err(|e| format!("tinker-cli failed: {e}"))?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        if !out.status.success() {
            if self.run_as.is_some() && stderr.contains("password is required") {
                self.sudo_expired.set(true);
                return Err(
                    "sudo wants your password again; do that once more after giving it".into(),
                );
            }
            // `{"error": "..."}` on stderr; anything else as it came.
            let error = stderr
                .lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .find_map(|v| v["error"].as_str().map(String::from));
            return Err(error.unwrap_or_else(|| {
                let text = stderr.trim();
                if text.is_empty() {
                    format!("tinker-cli stopped with {}", out.status)
                } else {
                    text.to_string()
                }
            }));
        }
        if stdout.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&stdout)
            .map_err(|e| format!("tinker-cli gave something that is not json: {e}"))
    }
}

impl Cli {
    /// `backups export --to -` into a new file at `dest`, made by this program,
    /// so it is the account's running the TUI (not tinker-cli's, which may
    /// run as another through sudo); readable by its owner only. Its size.
    pub fn export_to(&self, dest: &std::path::Path) -> Result<u64, String> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options
            .open(dest)
            .map_err(|e| format!("cannot make {}: {e}", dest.display()))?;
        let args: Vec<String> = ["backups", "export", "--to", "-"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let out = self
            .command(&args)
            .stdin(Stdio::null())
            .stdout(file)
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("cannot run {}: {e}", self.bin.display()));
        let failed = |e: String| {
            let _ = std::fs::remove_file(dest);
            Err(e)
        };
        let out = match out {
            Ok(out) => out,
            Err(e) => return failed(e),
        };
        let stderr = String::from_utf8_lossy(&out.stderr);
        if !out.status.success() {
            if self.run_as.is_some() && stderr.contains("password is required") {
                self.sudo_expired.set(true);
            }
            let error = stderr
                .lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .find_map(|v| v["error"].as_str().map(String::from))
                .unwrap_or_else(|| stderr.trim().to_string());
            return failed(error);
        }
        Ok(std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0))
    }
}

/// `program`, and when that fails for want of rights, the same through
/// `sudo -n` (when `sudo` is on: the TUI runs as an administrator).
pub fn program_or_sudo(sudo: bool, name: &str, args: &[&str]) -> Result<String, String> {
    match program(name, args) {
        Err(e) if sudo => {
            let mut with: Vec<&str> = vec!["-n", name];
            with.extend(args);
            program("sudo", &with).map_err(|again| format!("{e}; with sudo: {again}"))
        }
        done => done,
    }
}

/// Run a program and return what it printed (stdout, else stderr on failure).
pub fn program(name: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(name)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run {name}: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim_end().to_string();
    if out.status.success() {
        Ok(stdout)
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if stderr.is_empty() { stdout } else { stderr })
    }
}
