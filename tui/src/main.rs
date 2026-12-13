//! `tinker-tui`: a terminal UI to run a tenkts-server over ssh. It reads and
//! changes the server's database through `tinker-cli` (so every change is backed
//! up and audited the same way) and is meant to run as the service's account:
//!
//!   sudo -u tenkts tinker-tui        (or ./run-tui.sh, which does that)
//!
//! Tabs: an overview, the accounts, the handles people publish web pages under
//! (unpublish a page, or delete a handle with all its pages), the error reports (to read and copy for
//! Claude), the model logins, feedback, the audit log and the backups.

mod app;
mod cli;
mod ui;

use app::App;
use base64::Engine as _;
use ratatui::{
    crossterm::{
        cursor,
        event::{self, Event, KeyEventKind},
        execute,
        terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
    },
    prelude::CrosstermBackend,
    Terminal,
};
use std::{
    io::{stdout, Write},
    path::PathBuf,
    process::ExitCode,
};

const HELP: &str = "tinker-tui: manage a tenkts-server from a terminal (over ssh)

USAGE
  sudo -u tenkts tinker-tui [--data <dir>] [--cli <path>]
  tinker-tui --as tenkts [--data <dir>] [--cli <path>]

  --data <dir>   folder holding tinker.sqlite (default: $TENKTS_SERVER_DATA,
                 else /var/lib/tenkts when it exists, else ./data)
  --cli <path>   the tinker-cli to use (default: $TINKER_CLI, beside this
                 program, /usr/local/bin/tinker-cli, else the PATH)
  --as <user>    run tinker-cli as <user> through \"sudo -n -u <user>\", the rest
                 as yourself (run-tui-admin.sh): for an administrator, whose
                 systemctl and journalctl then work. With NOPASSWD sudo rules
                 nothing is asked; else sudo must have your password already
                 (\"sudo -u <user> true\" first): it is kept fresh while this
                 runs, and asked for again if it goes stale. tinker-cli must be
                 where <user> can run it (/usr/local/bin).

Either way the database is read and changed by tinker-cli as the account that
owns it (tenkts), which backs the database up first and notes each change in
the audit log with your name ($SUDO_USER). Press ? inside for keys.
";

fn main() -> ExitCode {
    let mut data = None;
    let mut bin = None;
    let mut run_as = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return ExitCode::SUCCESS;
            }
            "-V" | "--version" => {
                println!("tinker-tui {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "--data" => data = args.next().map(PathBuf::from),
            "--cli" => bin = args.next().map(PathBuf::from),
            "--as" => run_as = args.next().filter(|u| !u.is_empty()),
            other => {
                eprintln!("unknown option {other}; see --help");
                return ExitCode::from(2);
            }
        }
    }
    let mut cli = cli::Cli::locate(bin, data);
    cli.run_as = run_as;
    if let Some(user) = &cli.run_as {
        keep_sudo_fresh(user.clone());
    }
    let mut app = App::new(cli);
    match run(&mut app) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tinker-tui: {e}");
            ExitCode::FAILURE
        }
    }
}

fn enter() -> std::io::Result<()> {
    enable_raw_mode()?;
    execute!(stdout(), EnterAlternateScreen, cursor::Hide)
}

fn leave() -> std::io::Result<()> {
    disable_raw_mode()?;
    execute!(stdout(), LeaveAlternateScreen, cursor::Show)
}

fn run(app: &mut App) -> std::io::Result<()> {
    // Give the terminal back on a panic (the release build aborts right after).
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = leave();
        before(info);
    }));
    enter()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout()))?;
    app.show(app::OVERVIEW);
    let done = (|| -> std::io::Result<()> {
        while !app.quit {
            terminal.draw(|f| ui::draw(f, app))?;
            if let Event::Key(k) = event::read()? {
                // Windows reports releases too.
                if k.kind != KeyEventKind::Press {
                    continue;
                }
                app.key(k);
            }
            if let Some(text) = app.copy.take() {
                copy(&text)?;
            }
            if let Some(text) = app.plain.take() {
                plain(&text)?;
                terminal.clear()?;
            }
            if app.cli.sudo_expired.replace(false) {
                let user = app.cli.run_as.clone().unwrap_or_default();
                let renewed = sudo_again(&user)?;
                terminal.clear()?;
                app.status = Some(if renewed {
                    (
                        "sudo has your password again: do that once more".into(),
                        false,
                    )
                } else {
                    (
                        "sudo did not take the password; changes will fail until it does".into(),
                        true,
                    )
                });
                if renewed {
                    app.reload();
                }
            }
        }
        Ok(())
    })();
    leave()?;
    done
}

/// While the TUI runs, renew sudo's timestamp now and then, so it does not go
/// stale between keys: a command as `user` (`sudo -n -u user true`), never
/// `sudo -v`, which wants a password unless every sudo rule is NOPASSWD.
fn keep_sudo_fresh(user: String) {
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(240));
        let _ = std::process::Command::new("sudo")
            .args(["-n", "-u", &user, "true"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    });
}

/// Leave the TUI and let sudo ask for the password (running a command as
/// `user`, as tinker-cli is run); whether it took it.
fn sudo_again(user: &str) -> std::io::Result<bool> {
    leave()?;
    println!("\nsudo needs your password again (for the database, as {user}).");
    let ok = std::process::Command::new("sudo")
        .args(["-u", user, "true"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    enter()?;
    Ok(ok)
}

/// Send `text` to the clipboard of the terminal the person sits at (OSC 52);
/// it works over ssh where the terminal supports it.
fn copy(text: &str) -> std::io::Result<()> {
    let b64 = base64::engine::general_purpose::STANDARD.encode(text);
    let mut out = stdout();
    write!(out, "\x1b]52;c;{b64}\x07")?;
    out.flush()
}

/// Leave the TUI and print `text` as it is, so the terminal can select and copy
/// it without boxes in the way; Enter goes back.
fn plain(text: &str) -> std::io::Result<()> {
    leave()?;
    let mut out = stdout();
    writeln!(out, "\n{text}")?;
    writeln!(
        out,
        "\n----- select and copy the text above; press Enter to go back to tinker-tui -----"
    )?;
    out.flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    enter()
}
