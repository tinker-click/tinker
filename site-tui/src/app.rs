//! The state of the screen and what each key does.

use crate::sys::{self, Snapshot};
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use std::time::{Duration, Instant};

pub const TABS: [&str; 3] = ["Status", "Errors", "Visitors"];
const REFRESH_EVERY: Duration = Duration::from_secs(30);

pub enum Mode {
    Browse,
    /// Output of an action, or the help.
    Text {
        title: String,
        body: String,
    },
}

/// Work that takes a moment: the screen says so first, then it runs.
pub enum Action {
    Refresh,
    Pull,
}

pub struct App {
    pub snap: Snapshot,
    pub tab: usize,
    pub scroll: [usize; 3],
    pub text_scroll: u16,
    pub mode: Mode,
    /// A line for the bottom of the screen; true when it is bad news.
    pub status: Option<(String, bool)>,
    pub pending: Option<Action>,
    pub quit: bool,
    refreshed: Instant,
}

impl App {
    pub fn new() -> App {
        App {
            snap: sys::collect(),
            tab: 0,
            scroll: [0; 3],
            text_scroll: 0,
            mode: Mode::Browse,
            status: None,
            pending: None,
            quit: false,
            refreshed: Instant::now(),
        }
    }

    pub fn key(&mut self, k: KeyEvent) {
        match &self.mode {
            Mode::Browse => self.browse(k.code),
            Mode::Text { .. } => match k.code {
                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Enter => self.mode = Mode::Browse,
                KeyCode::Up | KeyCode::Char('k') => {
                    self.text_scroll = self.text_scroll.saturating_sub(1)
                }
                KeyCode::Down | KeyCode::Char('j') => self.text_scroll += 1,
                KeyCode::PageUp => self.text_scroll = self.text_scroll.saturating_sub(10),
                KeyCode::PageDown => self.text_scroll += 10,
                _ => {}
            },
        }
    }

    fn browse(&mut self, code: KeyCode) {
        let len = self.len();
        let s = &mut self.scroll[self.tab];
        match code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            KeyCode::Tab | KeyCode::Right | KeyCode::Char('l') => {
                self.tab = (self.tab + 1) % TABS.len()
            }
            KeyCode::BackTab | KeyCode::Left | KeyCode::Char('h') => {
                self.tab = (self.tab + TABS.len() - 1) % TABS.len()
            }
            KeyCode::Char('1') => self.tab = 0,
            KeyCode::Char('2') => self.tab = 1,
            KeyCode::Char('3') => self.tab = 2,
            KeyCode::Up | KeyCode::Char('k') => *s = s.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => *s = (*s + 1).min(len.saturating_sub(1)),
            KeyCode::PageUp => *s = s.saturating_sub(10),
            KeyCode::PageDown => *s = (*s + 10).min(len.saturating_sub(1)),
            KeyCode::Home => *s = 0,
            KeyCode::Char('r') => self.pending = Some(Action::Refresh),
            KeyCode::Char('p') => self.pending = Some(Action::Pull),
            KeyCode::Char('?') => self.show("Help", help()),
            _ => {}
        }
    }

    /// How many lines the open tab has.
    fn len(&self) -> usize {
        match self.tab {
            0 => self.snap.status.len(),
            1 => self.snap.errors.len(),
            _ => self.snap.visits.len(),
        }
    }

    fn show(&mut self, title: &str, body: String) {
        self.text_scroll = 0;
        self.mode = Mode::Text {
            title: title.into(),
            body,
        };
    }

    /// The line to show while `a` runs.
    pub fn busy(a: &Action) -> &'static str {
        match a {
            Action::Refresh => "refreshing...",
            Action::Pull => "pulling from GitHub...",
        }
    }

    pub fn perform(&mut self, a: Action) {
        match a {
            Action::Refresh => {
                self.reload();
                self.status = Some(("refreshed".into(), false));
            }
            Action::Pull => {
                let (ok, text) = sys::pull();
                self.reload();
                self.show(if ok { "Pull: done" } else { "Pull: FAILED" }, text);
            }
        }
    }

    fn reload(&mut self) {
        self.snap = sys::collect();
        self.refreshed = Instant::now();
        for (i, s) in self.scroll.iter_mut().enumerate() {
            let len = [
                self.snap.status.len(),
                self.snap.errors.len(),
                self.snap.visits.len(),
            ][i];
            *s = (*s).min(len.saturating_sub(1));
        }
    }

    /// Refresh by itself now and then, but never under an output.
    pub fn tick(&mut self) {
        if matches!(self.mode, Mode::Browse)
            && self.pending.is_none()
            && self.refreshed.elapsed() > REFRESH_EVERY
        {
            self.reload();
        }
    }
}

fn help() -> String {
    HELP.replace("@ACCESS_LOG@", &sys::access_log())
}

const HELP: &str = "KEYS
  1 2 3 / Tab     Status, Errors, Visitors
  Up Down PgUp    scroll (j k work too)
  r               refresh now (it also refreshes every 30 s)
  p               pull the site from GitHub now (the timer does it every 2 min)
  q               quit

PULLS
  The site is /srv/tinker/site, a checkout of tinker-click/tinker-click-site (main).
  tinker-deploy.timer starts tinker-deploy.service every 2 minutes; p starts the
  same service. It also copies changed Python services and restarts them.

SERVICES
  tinker-subscribe answers the signup form; tinker-pages serves published apps.

LOGS
  Errors: nginx's error log (this site only), warnings and errors of the two
  services (subs and pages), and pulls that failed.
  Visitors: @ACCESS_LOG@.
";
