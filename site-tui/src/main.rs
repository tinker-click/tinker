//! `tinker-site-tui`: look after the tinker.click landing page from a terminal
//! (or a stage copy of it: the hostname comes from the site's nginx config).
//! It shows the state of nginx, the two Python services and the pull timer, the
//! errors, a bit of the visitors' log, and can pull from GitHub.
//!
//!   ./run-site-tui.sh        (runs as yourself; root-only steps use sudo)

mod app;
mod logs;
mod sys;
mod ui;

use app::App;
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
use std::{io::stdout, process::ExitCode, time::Duration};

const HELP: &str =
    "tinker-site-tui: look after https://tinker.click (or a stage copy) from a terminal

USAGE
  tinker-site-tui          run as an administrator with sudo rights
                           (run-site-tui.sh asks for the sudo password once)

The hostname is $TINKER_SITE_DOMAIN, else the first server_name in
/etc/nginx/sites-available/tinker-site, else tinker.click.

Tabs: Status, Errors, Visitors. p pulls from GitHub; ? inside for the keys.
";

fn main() -> ExitCode {
    if let Some(a) = std::env::args().nth(1) {
        match a.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return ExitCode::SUCCESS;
            }
            "-V" | "--version" => {
                println!("tinker-site-tui {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("unknown option {other}; see --help");
                return ExitCode::from(2);
            }
        }
    }
    keep_sudo_fresh();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tinker-site-tui: {e}");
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

fn run() -> std::io::Result<()> {
    // Give the terminal back on a panic.
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = leave();
        before(info);
    }));
    let mut app = App::new();
    enter()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout()))?;
    let done = (|| -> std::io::Result<()> {
        while !app.quit {
            terminal.draw(|f| ui::draw(f, &app))?;
            // A slow action is announced on screen before it runs.
            if let Some(action) = app.pending.take() {
                app.status = Some((App::busy(&action).into(), false));
                terminal.draw(|f| ui::draw(f, &app))?;
                app.status = None;
                app.perform(action);
                continue;
            }
            if event::poll(Duration::from_millis(500))? {
                if let Event::Key(k) = event::read()? {
                    if k.kind == KeyEventKind::Press {
                        app.status = None;
                        app.key(k);
                    }
                }
            }
            app.tick();
        }
        Ok(())
    })();
    leave()?;
    done
}

/// Keep sudo's timestamp fresh while the screen is open, so a pull does not find
/// it expired: a command run with `sudo -n`, never `sudo -v`.
fn keep_sudo_fresh() {
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_secs(240));
        let _ = sys::sudo(&["true"]);
    });
}
