//! `tenkts-server`: keeps the TenKts library (apps, versions, files, settings)
//! for the desktop app, one library per person who signs in with Google,
//! GitHub, Apple or a password. Plain HTTP on a local address: put a reverse proxy (Caddy, nginx) in
//! front of it for HTTPS. See `docs/SERVER.md`.
//!
//! ```text
//! tenkts-server                 run the server
//! tenkts-server users           list the accounts
//! tenkts-server disable <email> lock an account out
//! tenkts-server enable <email>  let it back in
//! tenkts-server role <email> <role>  administrator, power-user, verified-user, user or guest
//! ```
//!
//! Settings come from the environment (each secret may instead come from a
//! file named by the same variable plus `_FILE`):
//!
//! | variable | meaning | default |
//! |---|---|---|
//! | `TENKTS_SERVER_BIND` | address to listen on | `127.0.0.1:8787` |
//! | `TENKTS_SERVER_DATA` | folder for the database (`tinker.sqlite`) | `./data` |
//! | `TENKTS_SERVER_PUBLIC_URL` | the address people reach the server at, e.g. `https://tenkts.example.com`; needed only for Google / GitHub / Apple | |
//! | `TENKTS_SERVER_ALLOW` | who may sign in: emails, `@domain`, `github:name`, or `*` | |
//! | `TENKTS_SERVER_GOOGLE_CLIENT_ID`, `..._SECRET` | the Google OAuth client. `tinker-cli signin` (the Settings tab of `tinker-tui`) sets Google, GitHub and Apple in the database instead, and wins | |
//! | `TENKTS_SERVER_GITHUB_CLIENT_ID`, `..._SECRET` | the GitHub OAuth app | |
//! | `TENKTS_SERVER_APPLE_CLIENT_ID` | Sign in with Apple: the Services ID, e.g. `com.example.tinker.signin` | |
//! | `TENKTS_SERVER_APPLE_TEAM_ID`, `..._KEY_ID`, `..._PRIVATE_KEY` | the Apple team, and the Sign in with Apple key (the `.p8` file's contents; best as `_PRIVATE_KEY_FILE`) | |
//! | `TENKTS_SERVER_PASSWORDS` | `off` turns registering with an email and password off | on |
//! | `TENKTS_GUN_RELAY` | the super node's relay as clients reach it, e.g. `wss://tinker.click/gun`; with the two below, shared page data lives on GUN (`gun-node/`, docs/GUN-SHARED-DATA-DESIGN.md) | |
//! | `TENKTS_GUN_CONTROL` | the super node's control API, e.g. `http://127.0.0.1:8766` | |
//! | `TENKTS_GUN_CONTROL_TOKEN` | the token the control API wants (`TINKER_GUN_CONTROL_TOKEN` there) | |
//! | `TENKTS_SERVER_SITE_URL` | where published apps are served on the web (the tinker.click site), used to build their links | `https://tinker.click` |
//! | `TENKTS_SERVER_RATINGS` | `off` turns ratings and comments on public apps off for everyone, once: from then on `tinker-cli capabilities` (the Settings tab of `tinker-tui`) decides | on |
//! | `TENKTS_SERVER_MAX_LIBRARY_MB` | the most one account's library may hold, in MB: its files and every version of its apps | `2048` |
//! | `TENKTS_SERVER_MAX_UPLOAD_MB` | the largest file, in MB, a person may add to their files themselves (picked or dropped on the app) | `3` |
//! | `TENKTS_SERVER_DEFAULT_ROLE` | the role of a new account: `administrator`, `power-user`, `verified-user`, `user` or `guest` (the first account is always an administrator) | `user` |
//! | `TENKTS_SERVER_LATEST_VERSION` | the desktop app's newest version, e.g. `0.3.0`: older copies are asked to update (`tinker-cli release set` does the same without a restart, and wins) | |
//! | `TENKTS_SERVER_MIN_VERSION` | copies older than this are told on every start that they must update | |
//! | `TENKTS_SERVER_DOWNLOAD_URL` | the https page to get the newest version from | |
//! | `TENKTS_SERVER_RELEASE_NOTES` | a line on what is new, shown with the nudge | |
//! | `TENKTS_SERVER_SMTP_HOST` | the SMTP server that sends email for people (Share > Send by email…) and the links that confirm addresses; unset, the app opens their own email app instead. `tinker-cli mail` (the Settings tab of `tinker-tui`) sets all of these in the database instead, and wins | |
//! | `TENKTS_SERVER_SMTP_SECURITY` | `starttls`, `ssl`, or `none` (only for a relay on localhost) | `starttls` |
//! | `TENKTS_SERVER_SMTP_PORT` | the SMTP port | 587 (`starttls`), 465 (`ssl`), 25 (`none`) |
//! | `TENKTS_SERVER_SMTP_USER`, `..._PASSWORD` | the SMTP sign-in; leave both out for a relay that needs none | |
//! | `TENKTS_SERVER_MAIL_FROM` | the address the email comes from, e.g. `Tinker <no-reply@example.com>`; needed with the SMTP host | |
//! | `TENKTS_SERVER_MAIL_DAILY_LIMIT` | the most emails one account may send in 24 hours | `50` |
//! | `TENKTS_SERVER_ERRORS_KEY` | a secret of at least 32 characters that reads the error reports at `GET /v1/admin/errors` (`Authorization: Bearer <key>`); unset, that endpoint is off | |

use std::{future::IntoFuture, net::SocketAddr, path::PathBuf, sync::Arc};
use tenkts_server::{Allow, AppleKey, Auth, Libraries, Provider};
use tenkts_store::api::Role;

/// A role named on the command line or in the environment.
fn role(name: &str) -> anyhow::Result<Role> {
    Role::from_key(name).ok_or_else(|| {
        anyhow::anyhow!(
            "unknown role {name}; the roles are: {}",
            Role::ALL.map(Role::key).join(", ")
        )
    })
}

/// `NAME`, or the contents of the file named by `NAME_FILE`.
fn setting(name: &str) -> anyhow::Result<Option<String>> {
    if let Ok(v) = std::env::var(name) {
        if !v.trim().is_empty() {
            return Ok(Some(v.trim().to_string()));
        }
    }
    match std::env::var_os(format!("{name}_FILE")) {
        Some(path) => {
            let text = std::fs::read_to_string(&path).map_err(|e| {
                anyhow::anyhow!("cannot read {}: {e}", PathBuf::from(&path).display())
            })?;
            Ok(Some(text.trim().to_string()).filter(|t| !t.is_empty()))
        }
        None => Ok(None),
    }
}

fn providers() -> anyhow::Result<Vec<Provider>> {
    let mut list = Vec::new();
    for (name, make) in [
        ("GOOGLE", Provider::google as fn(String, String) -> Provider),
        ("GITHUB", Provider::github),
    ] {
        let id = setting(&format!("TENKTS_SERVER_{name}_CLIENT_ID"))?;
        let secret = setting(&format!("TENKTS_SERVER_{name}_CLIENT_SECRET"))?;
        match (id, secret) {
            (Some(id), Some(secret)) => list.push(make(id, secret)),
            (None, None) => {}
            _ => anyhow::bail!(
                "set both TENKTS_SERVER_{name}_CLIENT_ID and TENKTS_SERVER_{name}_CLIENT_SECRET, or neither"
            ),
        }
    }
    let apple = [
        "TENKTS_SERVER_APPLE_CLIENT_ID",
        "TENKTS_SERVER_APPLE_TEAM_ID",
        "TENKTS_SERVER_APPLE_KEY_ID",
        "TENKTS_SERVER_APPLE_PRIVATE_KEY",
    ];
    let values = apple
        .iter()
        .map(|name| setting(name))
        .collect::<anyhow::Result<Vec<_>>>()?;
    match values.as_slice() {
        [Some(id), Some(team), Some(key_id), Some(pem)] => {
            let key = AppleKey::new(team.clone(), key_id.clone(), pem)
                .map_err(|e| anyhow::anyhow!("TENKTS_SERVER_APPLE_PRIVATE_KEY: {e}"))?;
            list.push(Provider::apple(id.clone(), key));
        }
        v if v.iter().all(Option::is_none) => {}
        _ => anyhow::bail!("set all of {}, or none", apple.join(", ")),
    }
    Ok(list)
}

/// The SMTP server for sending email for people (`TENKTS_SERVER_SMTP_*`), if set.
fn mail() -> anyhow::Result<Option<tenkts_server::mail::Mailer>> {
    use tenkts_server::mail::{MailSettings, Mailer, Security};
    let Some(host) = setting("TENKTS_SERVER_SMTP_HOST")? else {
        for name in [
            "TENKTS_SERVER_SMTP_USER",
            "TENKTS_SERVER_SMTP_PASSWORD",
            "TENKTS_SERVER_MAIL_FROM",
        ] {
            if setting(name)?.is_some() {
                anyhow::bail!("{name} needs TENKTS_SERVER_SMTP_HOST too");
            }
        }
        return Ok(None);
    };
    let security = match setting("TENKTS_SERVER_SMTP_SECURITY")? {
        Some(s) => Security::parse(&s).ok_or_else(|| {
            anyhow::anyhow!("TENKTS_SERVER_SMTP_SECURITY must be starttls, ssl or none")
        })?,
        None => Security::StartTls,
    };
    let port = match setting("TENKTS_SERVER_SMTP_PORT")? {
        Some(p) => p.parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(|| {
            anyhow::anyhow!("TENKTS_SERVER_SMTP_PORT must be a port number like 587")
        })?,
        None => security.default_port(),
    };
    let user = setting("TENKTS_SERVER_SMTP_USER")?.unwrap_or_default();
    let password = setting("TENKTS_SERVER_SMTP_PASSWORD")?.unwrap_or_default();
    if user.is_empty() != password.is_empty() {
        anyhow::bail!(
            "set both TENKTS_SERVER_SMTP_USER and TENKTS_SERVER_SMTP_PASSWORD, or neither"
        );
    }
    let from = setting("TENKTS_SERVER_MAIL_FROM")?.ok_or_else(|| {
        anyhow::anyhow!("set TENKTS_SERVER_MAIL_FROM to the address the email comes from, e.g. Tinker <no-reply@example.com>")
    })?;
    let daily_limit = match setting("TENKTS_SERVER_MAIL_DAILY_LIMIT")? {
        Some(n) => n.parse::<i64>().ok().filter(|n| *n > 0).ok_or_else(|| {
            anyhow::anyhow!("TENKTS_SERVER_MAIL_DAILY_LIMIT must be a number above 0")
        })?,
        None => 50,
    };
    Ok(Some(Mailer::new(MailSettings {
        host,
        port,
        security,
        user,
        password,
        from,
        daily_limit,
    })?))
}

/// The desktop app's newest release (`TENKTS_SERVER_LATEST_VERSION` and the rest), if set.
fn release() -> anyhow::Result<Option<tenkts_store::api::Release>> {
    let Some(latest) = setting("TENKTS_SERVER_LATEST_VERSION")? else {
        if setting("TENKTS_SERVER_MIN_VERSION")?.is_some() {
            anyhow::bail!("TENKTS_SERVER_MIN_VERSION needs TENKTS_SERVER_LATEST_VERSION too");
        }
        return Ok(None);
    };
    let release = tenkts_store::api::Release {
        minimum: setting("TENKTS_SERVER_MIN_VERSION")?.unwrap_or_default(),
        url: setting("TENKTS_SERVER_DOWNLOAD_URL")?.unwrap_or_default(),
        notes: setting("TENKTS_SERVER_RELEASE_NOTES")?.unwrap_or_default(),
        latest,
    };
    use tenkts_store::api::is_version;
    if !is_version(&release.latest) {
        anyhow::bail!("TENKTS_SERVER_LATEST_VERSION must be a version like 0.3.0");
    }
    if !release.minimum.is_empty() && !is_version(&release.minimum) {
        anyhow::bail!("TENKTS_SERVER_MIN_VERSION must be a version like 0.2.0");
    }
    if !release.url.starts_with("https://") {
        anyhow::bail!("set TENKTS_SERVER_DOWNLOAD_URL to the https page to download the app from");
    }
    Ok(Some(release))
}

fn data_dir() -> anyhow::Result<PathBuf> {
    let data =
        PathBuf::from(std::env::var_os("TENKTS_SERVER_DATA").unwrap_or_else(|| "data".into()));
    std::fs::create_dir_all(&data)?;
    Ok(data)
}

/// The accounts, for the command line (no sign-in providers needed).
fn accounts_only() -> anyhow::Result<Auth> {
    Auth::open(
        &tenkts_server::database_file(&data_dir()?)?,
        vec![],
        "",
        Allow::default(),
    )
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("-h" | "--help" | "help") => {
            println!(
                "tenkts-server {}\n\nUsage: tenkts-server [users | disable <email> | enable <email> | role <email> <role>]\n\n\
Environment: TENKTS_SERVER_BIND (127.0.0.1:8787), TENKTS_SERVER_DATA (./data),\n\
TENKTS_SERVER_PUBLIC_URL, TENKTS_SERVER_ALLOW, TENKTS_SERVER_GOOGLE_CLIENT_ID / _SECRET,\n\
TENKTS_SERVER_GITHUB_CLIENT_ID / _SECRET, TENKTS_SERVER_APPLE_CLIENT_ID / _TEAM_ID /\n\
_KEY_ID / _PRIVATE_KEY (each also as NAME_FILE),\n\
TENKTS_SERVER_PASSWORDS=off, TENKTS_SERVER_RATINGS=off, TENKTS_SERVER_MAX_UPLOAD_MB (3), TENKTS_SERVER_MAX_LIBRARY_MB (2048),\n\
TENKTS_SERVER_DEFAULT_ROLE (user; or administrator, power-user, verified-user, guest),
TENKTS_SERVER_LATEST_VERSION, TENKTS_SERVER_MIN_VERSION, TENKTS_SERVER_DOWNLOAD_URL,
TENKTS_SERVER_RELEASE_NOTES (asking older desktop apps to update),
TENKTS_SERVER_SMTP_HOST, _SECURITY (starttls; ssl, none), _PORT, _USER, _PASSWORD,
TENKTS_SERVER_MAIL_FROM, TENKTS_SERVER_MAIL_DAILY_LIMIT (50) (sending email for people),
TENKTS_SERVER_ERRORS_KEY (reads the error reports at GET /v1/admin/errors).",
                env!("CARGO_PKG_VERSION")
            );
            return Ok(());
        }
        Some("-V" | "--version") => {
            println!("tenkts-server {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("users") => {
            for (email, name, role, disabled, last) in accounts_only()?.users() {
                println!(
                    "{email}\t{name}\t{}\t{}\tlast sign-in {last}",
                    role.key(),
                    if disabled { "disabled" } else { "active" }
                );
            }
            return Ok(());
        }
        Some("role") => {
            let (Some(email), Some(name)) = (args.next(), args.next()) else {
                anyhow::bail!(
                    "usage: tenkts-server role <email> <role>; the roles are: {}",
                    Role::ALL.map(Role::key).join(", ")
                );
            };
            let role = role(&name)?;
            accounts_only()?
                .set_role(&email, role)
                .map_err(anyhow::Error::msg)?;
            println!("{email}: {}", role.key());
            return Ok(());
        }
        Some(cmd @ ("disable" | "enable")) => {
            let email = args
                .next()
                .ok_or_else(|| anyhow::anyhow!("usage: tenkts-server {cmd} <email>"))?;
            accounts_only()?
                .set_disabled(&email, cmd == "disable")
                .map_err(anyhow::Error::msg)?;
            println!("{email}: {cmd}d");
            return Ok(());
        }
        Some(other) if other != "serve" => anyhow::bail!("unknown argument {other}; try --help"),
        _ => {}
    }

    let providers = providers()?;
    let passwords = !matches!(
        setting("TENKTS_SERVER_PASSWORDS")?
            .as_deref()
            .map(str::to_lowercase)
            .as_deref(),
        Some("off" | "no" | "false" | "0")
    );
    let ratings = !matches!(
        setting("TENKTS_SERVER_RATINGS")?
            .as_deref()
            .map(str::to_lowercase)
            .as_deref(),
        Some("off" | "no" | "false" | "0")
    );
    let max_library = match setting("TENKTS_SERVER_MAX_LIBRARY_MB")? {
        Some(v) => match v.parse::<u64>() {
            Ok(mb) if mb > 0 => mb.saturating_mul(1024 * 1024),
            _ => anyhow::bail!(
                "TENKTS_SERVER_MAX_LIBRARY_MB must be a whole number of megabytes above 0"
            ),
        },
        None => tenkts_server::DEFAULT_MAX_LIBRARY,
    };
    let max_upload = match setting("TENKTS_SERVER_MAX_UPLOAD_MB")? {
        Some(v) => match v.parse::<f64>() {
            Ok(mb) if mb > 0.0 && mb * 1048576.0 <= tenkts_store::files::MAX_BYTES as f64 => {
                (mb * 1048576.0) as u64
            }
            _ => anyhow::bail!(
                "TENKTS_SERVER_MAX_UPLOAD_MB must be a number of megabytes above 0 and at most {}",
                tenkts_store::files::MAX_BYTES / 1048576
            ),
        },
        None => tenkts_store::files::DEFAULT_UPLOAD_LIMIT,
    };
    // Only Google, GitHub and Apple send the browser back here; passwords do not need an address.
    let public_url = setting("TENKTS_SERVER_PUBLIC_URL")?.unwrap_or_default();
    if !providers.is_empty() {
        if public_url.is_empty() {
            anyhow::bail!("set TENKTS_SERVER_PUBLIC_URL to the address people reach the server at, e.g. https://tenkts.example.com (Google, GitHub and Apple send the browser back to it)");
        }
        if !(public_url.starts_with("https://")
            || public_url.starts_with("http://localhost")
            || public_url.starts_with("http://127.0.0.1"))
        {
            anyhow::bail!(
                "TENKTS_SERVER_PUBLIC_URL must start with https:// (http:// only for localhost)"
            );
        }
    }
    let default_role = match setting("TENKTS_SERVER_DEFAULT_ROLE")? {
        Some(name) => {
            role(&name).map_err(|e| anyhow::anyhow!("TENKTS_SERVER_DEFAULT_ROLE: {e}"))?
        }
        None => Role::User,
    };
    let release = release()?;
    let mailer = mail()?;
    let errors_key = setting("TENKTS_SERVER_ERRORS_KEY")?;
    if errors_key.as_ref().is_some_and(|k| k.chars().count() < 32) {
        anyhow::bail!(
            "TENKTS_SERVER_ERRORS_KEY must be at least 32 characters, e.g. from `openssl rand -hex 32`"
        );
    }
    let allow = Allow::parse(&setting("TENKTS_SERVER_ALLOW")?.unwrap_or_default());
    if allow.is_empty() {
        anyhow::bail!(
            "TENKTS_SERVER_ALLOW is empty: list who may sign in (emails, @domain, github:name), or * to let anyone with a Google/GitHub/Apple account in"
        );
    }
    if allow.is_open() {
        if passwords {
            eprintln!("warning: TENKTS_SERVER_ALLOW=* lets anyone create an account here, with any address and a password (TENKTS_SERVER_PASSWORDS=off leaves Google, GitHub and Apple accounts only)");
        } else {
            eprintln!("warning: TENKTS_SERVER_ALLOW=* lets anyone with a Google, GitHub or Apple account create an account here");
        }
        if default_role.uses_tools() {
            eprintln!(
                "warning: TENKTS_SERVER_ALLOW=* with TENKTS_SERVER_DEFAULT_ROLE={} gives anyone who signs up the Tools menu{}; `user` is the safe choice for open sign-up",
                default_role.key(),
                if default_role.changes_model() { ", the Model menu and the system prompts" } else { "" }
            );
        }
    }
    let bind: SocketAddr = std::env::var("TENKTS_SERVER_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8787".into())
        .parse()
        .map_err(|e| {
            anyhow::anyhow!("TENKTS_SERVER_BIND is not an address like 127.0.0.1:8787: {e}")
        })?;
    let data = data_dir()?;
    let database = tenkts_server::database_file(&data)?;
    let gun = match (
        setting("TENKTS_GUN_RELAY")?,
        setting("TENKTS_GUN_CONTROL")?,
        setting("TENKTS_GUN_CONTROL_TOKEN")?,
    ) {
        (Some(relay), Some(control), Some(token)) => Some(tenkts_server::auth::gun::GunConfig {
            relay,
            control,
            token,
        }),
        (None, None, None) => None,
        _ => anyhow::bail!(
            "set all of TENKTS_GUN_RELAY, TENKTS_GUN_CONTROL and TENKTS_GUN_CONTROL_TOKEN, or none"
        ),
    };
    let site_url =
        setting("TENKTS_SERVER_SITE_URL")?.unwrap_or_else(|| "https://tinker.click".into());
    let auth = Arc::new(
        Auth::open(&database, providers, &public_url, allow)
            .map_err(|e| anyhow::anyhow!("cannot open the accounts: {e}"))?
            .with_passwords(passwords)
            .with_invites_required(true)
            .with_ratings(ratings)
            .with_site_url(&site_url)
            .with_max_upload(max_upload)
            .with_max_library(max_library)
            .with_default_role(default_role)
            .with_release(release.clone())
            .with_errors_key(errors_key)
            .with_mailer(mailer)
            .with_gun(gun),
    );
    // Shared data a server kept before GUN moves onto it, in the background: every page at
    // once, then whatever failed (the super node down, an owner's key not handed over yet)
    // again every ten minutes until none is left and the old tables are gone.
    //
    // Several server processes may share the database: each job runs in the one process
    // that holds its lease (`Auth::take_lease`), renewed every round. Its lease outlasts
    // the longest wait between rounds, so when that process stops, another takes the job
    // over within `JOB_LEASE_SECS`.
    if auth.gun_config().is_some() {
        const JOB_LEASE_SECS: i64 = 15 * 60;
        let me = uuid::Uuid::new_v4().simple().to_string();
        let mover = auth.clone();
        let holder = me.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(5)); // the super node may be starting too
            loop {
                let mine = mover
                    .take_lease("move-old-pages", &holder, JOB_LEASE_SECS)
                    .unwrap_or(false);
                if mine && mover.move_old_pages() == 0 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_secs(600));
            }
        });
        // Group chats the super node has not been told of a change yet (it was down or still
        // starting, an owner's key was on their devices only): every ten minutes, and after a
        // failure again soon, then less and less often (30 s, 1 min, 2 min… up to ten).
        let chats = auth.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(10));
            let mut retry = 30;
            loop {
                if !chats
                    .take_lease("sync-group-chats", &me, JOB_LEASE_SECS)
                    .unwrap_or(false)
                {
                    std::thread::sleep(std::time::Duration::from_secs(600));
                    continue;
                }
                let wait = if chats.sync_group_chats() > 0 {
                    let w = retry;
                    retry = (retry * 2).min(600);
                    w
                } else {
                    retry = 30;
                    600
                };
                std::thread::sleep(std::time::Duration::from_secs(wait));
            }
        });
    }
    // Providers set with tinker-cli signin (the Settings tab of tinker-tui) count too.
    let names = auth.provider_names();
    if names.is_empty() {
        anyhow::bail!(
            "no way to sign in: set TENKTS_SERVER_GOOGLE_CLIENT_ID/_SECRET, TENKTS_SERVER_GITHUB_CLIENT_ID/_SECRET or TENKTS_SERVER_APPLE_* (or tinker-cli signin set), or leave TENKTS_SERVER_PASSWORDS on (see docs/SERVER.md)"
        );
    }
    // Wrong SMTP settings should not keep everything else down: say so and carry on.
    // Set with tinker-cli mail (the Settings tab of tinker-tui), else TENKTS_SERVER_SMTP_*.
    if let Some(m) = auth.mailer() {
        let s = m.settings();
        match m.check().await {
            Ok(()) => eprintln!(
                "email: through {}:{} ({}), from {}, at most {} a day each",
                s.host,
                s.port,
                s.security.key(),
                s.from,
                s.daily_limit
            ),
            Err(e) => {
                let message = format!("cannot reach the SMTP server {}:{}: {e}", s.host, s.port);
                eprintln!("warning: {message}; sending email will fail until it is fixed");
            }
        }
    }
    if passwords && (auth.mailer().is_none() || public_url.is_empty()) {
        eprintln!(
            "note: this server cannot mail the link that confirms an address (it needs the mail settings of the Settings tab of tinker-tui, or TENKTS_SERVER_SMTP_*, and TENKTS_SERVER_PUBLIC_URL), so people who register with a password get no model login until you run: tinker-cli users verify <email>"
        );
    }
    if !ratings && auth.ratings_enabled() {
        eprintln!(
            "warning: TENKTS_SERVER_RATINGS=off is ignored: ratings were turned on with tinker-cli capabilities (the Settings tab of tinker-tui)"
        );
    }
    let libraries = Arc::new(Libraries::in_folder(database)?);
    // From here on, panics and failed requests are kept in the database.
    tenkts_server::install_error_reporting(auth.clone());
    // Google Play's refunds, swept hourly while it is set up (`store_routes`).
    tenkts_server::start_store_sweeps(auth.clone());

    if !bind.ip().is_loopback() {
        eprintln!(
            "warning: listening on {bind} without HTTPS; anyone on the network can read the sessions. \
             Bind to 127.0.0.1 and put a reverse proxy with HTTPS in front."
        );
    }
    let listener = tokio::net::TcpListener::bind(bind).await.map_err(|e| {
        let message = format!("cannot listen on {bind}: {e}");
        tenkts_server::report_server_error("startup", &message, "");
        anyhow::anyhow!(message)
    })?;
    eprintln!(
        "tenkts-server {} on http://{bind} ({public_url}), sign-in with {}, ratings {}, chat {}, new accounts are {}, data in {}",
        env!("CARGO_PKG_VERSION"),
        names.join(", "),
        if auth.ratings_enabled() { "on" } else { "off" },
        if auth.chat_enabled() { "on" } else { "off" },
        default_role.key(),
        data.display()
    );
    if let Some(r) = &release {
        eprintln!(
            "desktop app: latest {}{}, download {}",
            r.latest,
            if r.minimum.is_empty() {
                String::new()
            } else {
                format!(", at least {}", r.minimum)
            },
            r.url
        );
    }
    let service =
        tenkts_server::router(auth, libraries).into_make_service_with_connect_info::<SocketAddr>();
    // On the signal, requests in flight get `GRACE` to finish. Some never do on their own,
    // such as the web version's event stream, which stays open for as long as the page
    // does; without the limit a restart would wait for systemd to kill the server.
    let (stopping, mut stopped) = tokio::sync::watch::channel(false);
    let server = axum::serve(listener, service).with_graceful_shutdown(async move {
        shutdown().await;
        let _ = stopping.send(true);
    });
    tokio::select! {
        served = server.into_future() => {
            served.map_err(|e| {
                tenkts_server::report_server_error("server", &format!("the server stopped: {e}"), "");
                e
            })?;
            eprintln!("stopped");
        }
        _ = async {
            let _ = stopped.wait_for(|s| *s).await;
            tokio::time::sleep(GRACE).await;
        } => eprintln!("stopped, closing the connections still open after {}s", GRACE.as_secs()),
    }
    Ok(())
}

/// How long requests in flight may run on after the server is asked to stop.
const GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// Ctrl-C, or SIGTERM from systemd.
async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
