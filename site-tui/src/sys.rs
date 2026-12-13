//! Everything that touches the server: reading its state and the one action
//! (pull). Commands run as the person at the keyboard; the few that need root
//! go through `sudo -n` (never asking, which would hang the screen).

use crate::logs::{self, Entry, Summary, Visit};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

pub const SITE_DIR: &str = "/srv/tinker/site";
/// The site's nginx config, written by server-install.sh; its first server_name
/// is the site's hostname (tinker.click on production, another on a stage server).
const NGINX_SITE: &str = "/etc/nginx/sites-available/tinker-site";
const DEFAULT_DOMAIN: &str = "tinker.click";
const DEPLOY: &str = "tinker-deploy.service";
const TIMER: &str = "tinker-deploy.timer";
/// The site's Python services, with the name each has in the error list.
const SERVICES: [(&str, &str); 2] = [
    ("tinker-subscribe.service", "subs"),
    ("tinker-pages.service", "pages"),
];
const ERROR_LOG: &str = "/var/log/nginx/error.log";
/// The user agent of this program's own checks, left out of the visitors.
const AGENT: &str = "tinker-site-tui";
/// How much of the end of a log file is read.
const TAIL_BYTES: u64 = 512 * 1024;
const SHOWN: usize = 300;

/// The site's hostname: $TINKER_SITE_DOMAIN, else the first server_name of the
/// site's nginx config, else tinker.click. The certificate and the access log
/// are named after it.
pub fn domain() -> &'static str {
    static D: OnceLock<String> = OnceLock::new();
    D.get_or_init(|| {
        let from_env = std::env::var("TINKER_SITE_DOMAIN").ok();
        let from_nginx = || {
            std::fs::read_to_string(NGINX_SITE)
                .ok()
                .and_then(|c| server_name(&c))
        };
        from_env
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty())
            .or_else(from_nginx)
            .unwrap_or_else(|| DEFAULT_DOMAIN.to_string())
    })
}

/// The first name of the first `server_name` line of an nginx config.
fn server_name(conf: &str) -> Option<String> {
    conf.lines()
        .map(|l| l.trim())
        .filter(|l| !l.starts_with('#'))
        .find_map(|l| l.strip_prefix("server_name"))
        .and_then(|rest| {
            rest.split(|c: char| c.is_whitespace() || c == ';')
                .find(|w| !w.is_empty())
        })
        .map(str::to_string)
}

pub fn site_url() -> String {
    format!("https://{}/", domain())
}

fn cert() -> String {
    format!("/etc/letsencrypt/live/{}/cert.pem", domain())
}

pub fn access_log() -> String {
    format!("/var/log/nginx/{}.access.log", domain())
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Level {
    Heading,
    Ok,
    Warn,
    Bad,
    Info,
}

pub struct Row {
    pub level: Level,
    pub label: String,
    pub value: String,
}

fn row(level: Level, label: &str, value: impl Into<String>) -> Row {
    Row {
        level,
        label: label.into(),
        value: value.into(),
    }
}

/// Everything the three tabs show.
#[derive(Default)]
pub struct Snapshot {
    pub status: Vec<Row>,
    pub errors: Vec<Entry>,
    pub visits: Vec<Visit>,
    pub summary: Summary,
}

/// Run a program; whether it succeeded, and what it printed (both streams).
pub fn run_all(prog: &str, args: &[&str]) -> (bool, String) {
    match Command::new(prog).args(args).stdin(Stdio::null()).output() {
        Ok(o) => {
            let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&o.stderr));
            (o.status.success(), text.trim().to_string())
        }
        Err(e) => (false, format!("{prog}: {e}")),
    }
}

fn run(prog: &str, args: &[&str]) -> Option<String> {
    let (ok, text) = run_all(prog, args);
    ok.then_some(text)
}

pub fn sudo(args: &[&str]) -> (bool, String) {
    let mut with = vec!["-n"];
    with.extend_from_slice(args);
    let (ok, text) = run_all("sudo", &with);
    if !ok && text.contains("password is required") {
        return (
            false,
            "sudo wants a password: quit and start again with run-site-tui.sh (it asks for it once)".into(),
        );
    }
    (ok, text)
}

pub fn collect() -> Snapshot {
    let visits = read_visits();
    let today = run("date", &["+%d/%b/%Y"]).unwrap_or_default();
    Snapshot {
        status: status_rows(),
        errors: read_errors(),
        summary: logs::summarise(&visits, &today),
        visits,
    }
}

fn state(unit: &str) -> Row {
    let (_, text) = run_all("systemctl", &["is-active", unit]);
    let level = if text == "active" {
        Level::Ok
    } else {
        Level::Bad
    };
    row(level, unit, text)
}

fn status_rows() -> Vec<Row> {
    let mut rows = vec![row(Level::Heading, "Services", "")];
    rows.push(state("nginx.service"));
    rows.extend(SERVICES.iter().map(|(unit, _)| state(unit)));
    rows.push(state(TIMER));

    rows.push(row(Level::Heading, "Site", ""));
    rows.push(site_check());
    rows.push(certificate());

    rows.push(row(Level::Heading, "Content (from GitHub)", ""));
    rows.push(commit());
    rows.push(last_pull());
    rows
}

fn site_check() -> Row {
    let url = site_url();
    let out = run(
        "curl",
        &[
            "-s",
            "-o",
            "/dev/null",
            "-m",
            "5",
            "-A",
            AGENT,
            "-w",
            "%{http_code} in %{time_total}s",
            &url,
        ],
    )
    .unwrap_or_default();
    match out.split_whitespace().next() {
        Some("200") => row(Level::Ok, &url, out),
        Some(code) if code != "000" => row(Level::Bad, &url, out),
        _ => row(Level::Bad, &url, "no answer"),
    }
}

fn certificate() -> Row {
    let cert = cert();
    let (ok, end) = sudo(&["openssl", "x509", "-enddate", "-noout", "-in", &cert]);
    if !ok {
        return row(Level::Info, "certificate", format!("unknown ({end})"));
    }
    let end = end.trim_start_matches("notAfter=").to_string();
    // Certbot renews at 30 days; two weeks left means renewal is failing.
    let (fine, _) = sudo(&[
        "openssl",
        "x509",
        "-checkend",
        "1209600",
        "-noout",
        "-in",
        &cert,
    ]);
    if fine {
        row(Level::Ok, "certificate", format!("valid until {end}"))
    } else {
        row(
            Level::Bad,
            "certificate",
            format!("expires {end}: renewal is not working"),
        )
    }
}

fn git(args: &[&str]) -> Option<String> {
    let safe = format!("safe.directory={SITE_DIR}");
    let mut a = vec!["-c", safe.as_str(), "-C", SITE_DIR];
    a.extend_from_slice(args);
    run("git", &a)
}

fn commit() -> Row {
    match git(&["log", "-1", "--format=%h  %cs  %s"]) {
        Some(c) => row(Level::Info, "live commit", c),
        None => row(Level::Bad, "live commit", format!("cannot read {SITE_DIR}")),
    }
}

fn last_pull() -> Row {
    let props = run(
        "systemctl",
        &[
            "show",
            DEPLOY,
            "-p",
            "Result",
            "-p",
            "ExecMainExitTimestamp",
        ],
    )
    .unwrap_or_default();
    let get = |k: &str| {
        props
            .lines()
            .find_map(|l| l.strip_prefix(k).and_then(|v| v.strip_prefix('=')))
            .unwrap_or("")
            .to_string()
    };
    let (result, when) = (get("Result"), get("ExecMainExitTimestamp"));
    let level = if result == "success" {
        Level::Ok
    } else {
        Level::Bad
    };
    row(level, "last pull", format!("{result}, {when}"))
}

/// The last lines of a file (reading only its end).
fn tail(path: &str) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else {
        return String::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = f.seek(SeekFrom::Start(len.saturating_sub(TAIL_BYTES)));
    let mut bytes = Vec::new();
    let _ = f.read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

fn read_visits() -> Vec<Visit> {
    let mut v: Vec<Visit> = tail(&access_log())
        .lines()
        .filter_map(logs::parse_access)
        .filter(|v| v.agent != AGENT)
        .collect();
    v.reverse();
    v
}

fn read_errors() -> Vec<Entry> {
    let mut all: Vec<Entry> = tail(ERROR_LOG)
        .lines()
        .filter_map(|l| logs::parse_nginx_error(l, domain()))
        .collect();
    for (unit, source) in SERVICES {
        // Every request is logged too, so this goes further back than for a pull.
        let j = run(
            "journalctl",
            &["-u", unit, "-n", "1000", "--no-pager", "-o", "short-iso"],
        )
        .unwrap_or_default();
        all.extend(
            j.lines()
                .filter_map(|l| logs::parse_journal(l, source))
                .filter(|e| logs::is_service_problem(&e.text)),
        );
    }
    let j = run(
        "journalctl",
        &["-u", DEPLOY, "-n", "200", "--no-pager", "-o", "short-iso"],
    )
    .unwrap_or_default();
    all.extend(
        j.lines()
            .filter_map(|l| logs::parse_journal(l, "pull"))
            .filter(|e| logs::looks_like_failure(&e.text)),
    );
    all.sort_by(|a, b| b.when.cmp(&a.when));
    all.truncate(SHOWN);
    all
}

/// Pull now: the same service the timer starts. It is a oneshot, so starting
/// it returns when the pull is done.
pub fn pull() -> (bool, String) {
    let (ok, text) = sudo(&["systemctl", "start", DEPLOY]);
    // The journal of this run only, not the ones before it.
    let id = run(
        "systemctl",
        &["show", DEPLOY, "-p", "InvocationID", "--value"],
    )
    .unwrap_or_default();
    let log = if id.is_empty() {
        String::new()
    } else {
        let filter = format!("_SYSTEMD_INVOCATION_ID={id}");
        run("journalctl", &[&filter, "--no-pager", "-o", "cat"]).unwrap_or_default()
    };
    (ok, format!("{text}\n{log}").trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::server_name;

    #[test]
    fn first_server_name() {
        let conf = "server {\n    listen 80;\n    # server_name old.example;\n    server_name stage.example.com www.stage.example.com;\n}\n";
        assert_eq!(server_name(conf).as_deref(), Some("stage.example.com"));
        assert_eq!(
            server_name("server_name tinker.click;").as_deref(),
            Some("tinker.click")
        );
        assert_eq!(server_name("listen 80;"), None);
    }
}
