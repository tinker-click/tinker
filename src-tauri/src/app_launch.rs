//! Library apps started like programs of their own: a shortcut made by App >
//! Export as app runs `Tinker --app <id>` (see `app_shortcut.rs`).
//!
//! When Tinker is already running, the new process hands the app over to it and
//! exits: the running Tinker listens on a local port and writes the port, with a
//! key of its own, next to `config.toml` (`instance.json`). A plain start is not
//! affected, so several Tinkers can still run side by side (another
//! `TENKTS_HOME`, a debug build): an app goes to the one that wrote the file last.
//! When nobody answers, Tinker starts as usual, without its main window, and
//! opens the app (`desktop_widgets::open_app`).

use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;
use tauri::AppHandle;

pub const APP_ARG: &str = "--app";

/// This Tinker's key in `instance.json`, once it listens.
static KEY: std::sync::OnceLock<String> = std::sync::OnceLock::new();

#[derive(Serialize, Deserialize)]
struct Instance {
    port: u16,
    key: String,
}

fn path() -> std::path::PathBuf {
    crate::config::Config::path().with_file_name("instance.json")
}

/// The app this process was started to show (`--app <id>` or `--app=<id>`).
pub fn requested() -> Option<i64> {
    parse(std::env::args().skip(1))
}

fn parse(mut args: impl Iterator<Item = String>) -> Option<i64> {
    while let Some(a) = args.next() {
        if a == APP_ARG {
            return args.next()?.parse().ok();
        }
        if let Some(v) = a.strip_prefix("--app=") {
            return v.parse().ok();
        }
    }
    None
}

/// Give `app_id` to the Tinker already running. True when it took it.
pub fn hand_off(app_id: i64) -> bool {
    let Some(inst) = std::fs::read_to_string(path())
        .ok()
        .and_then(|s| serde_json::from_str::<Instance>(&s).ok())
    else {
        return false;
    };
    let addr = SocketAddr::from(([127, 0, 0, 1], inst.port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    if writeln!(stream, "{} app {app_id}", inst.key).is_err() {
        return false;
    }
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).is_ok() && reply.trim() == "ok"
}

/// Take the apps later starts hand over (see `hand_off`).
pub fn listen(app: &AppHandle) {
    let Ok(listener) = TcpListener::bind(("127.0.0.1", 0)) else {
        return;
    };
    let Ok(port) = listener.local_addr().map(|a| a.port()) else {
        return;
    };
    let key = KEY.get_or_init(|| uuid::Uuid::new_v4().simple().to_string()).clone();
    let inst = Instance {
        port,
        key: key.clone(),
    };
    let file = path();
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::write(&file, serde_json::to_string(&inst).unwrap_or_default()).is_err() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut line = String::new();
            let mut reader = BufReader::new(&stream);
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let Some(app_id) = request(&line, &key) else {
                continue;
            };
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                if let Err(e) = crate::desktop_widgets::open_app(&handle, app_id) {
                    crate::debug::log("app_launch", serde_json::json!({ "app": app_id, "error": e }));
                }
            });
            let _ = (&stream).write_all(b"ok\n");
        }
    });
}

/// The app id in a handed-over line, when it carries `key`.
fn request(line: &str, key: &str) -> Option<i64> {
    let mut parts = line.split_whitespace();
    if parts.next()? != key || key.is_empty() || parts.next()? != "app" {
        return None;
    }
    parts.next()?.parse().ok()
}

/// Exiting: remove `instance.json` unless a later Tinker wrote its own.
pub fn forget() {
    let Some(key) = KEY.get() else {
        return;
    };
    let ours = std::fs::read_to_string(path())
        .ok()
        .and_then(|s| serde_json::from_str::<Instance>(&s).ok())
        .is_some_and(|i| &i.key == key);
    if ours {
        let _ = std::fs::remove_file(path());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> impl Iterator<Item = String> {
        list.iter().map(|s| s.to_string()).collect::<Vec<_>>().into_iter()
    }

    #[test]
    fn the_app_comes_from_either_form_of_the_argument() {
        assert_eq!(parse(args(&["--app", "42"])), Some(42));
        assert_eq!(parse(args(&["--autostart", "--app=7"])), Some(7));
        assert_eq!(parse(args(&["--app"])), None);
        assert_eq!(parse(args(&["--app", "x"])), None);
        assert_eq!(parse(args(&["--host-local"])), None);
    }

    #[test]
    fn a_request_needs_the_key() {
        assert_eq!(request("k app 9\n", "k"), Some(9));
        assert_eq!(request("x app 9\n", "k"), None);
        assert_eq!(request("k open 9\n", "k"), None);
        assert_eq!(request(" app 9\n", ""), None);
    }
}
