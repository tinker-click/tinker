//! Drawing the screen.

use crate::app::{App, Mode, TABS};
use crate::sys::Level;
use ratatui::{
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph, Tabs, Wrap},
    Frame,
};

fn color(l: Level) -> Color {
    match l {
        Level::Heading => Color::Cyan,
        Level::Ok => Color::Green,
        Level::Warn => Color::Yellow,
        Level::Bad => Color::Red,
        Level::Info => Color::Reset,
    }
}

pub fn draw(f: &mut Frame, app: &App) {
    let [head, body, foot] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(2),
    ])
    .areas(f.area());

    f.render_widget(
        Tabs::new(TABS.iter().map(|t| format!(" {t} ")))
            .select(app.tab)
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
            .divider(" "),
        head,
    );

    let lines = match app.tab {
        0 => status(app),
        1 => errors(app),
        _ => visitors(app, body.width as usize),
    };
    let skip = app.scroll[app.tab];
    let inner = Block::bordered().title(format!(" {} ", crate::sys::domain()));
    let area = inner.inner(body);
    f.render_widget(inner, body);
    let shown: Vec<Line> = lines.into_iter().skip(skip).collect();
    f.render_widget(Paragraph::new(shown).wrap(Wrap { trim: false }), area);

    footer(f, app, foot);
    match &app.mode {
        Mode::Browse => {}
        Mode::Text { title, body } => {
            let c = if title.contains("FAILED") || title.contains("could not") {
                Color::Red
            } else {
                Color::Cyan
            };
            popup(
                f,
                &format!(" {title} (Esc closes) "),
                body,
                app.text_scroll,
                c,
            );
        }
    }
}

fn status(app: &App) -> Vec<Line<'static>> {
    app.snap
        .status
        .iter()
        .map(|r| {
            if r.level == Level::Heading {
                return Line::from(Span::styled(
                    r.label.clone(),
                    Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
                ));
            }
            let mark = match r.level {
                Level::Ok => "ok  ",
                Level::Warn => "!!  ",
                Level::Bad => "BAD ",
                _ => "    ",
            };
            Line::from(vec![
                Span::styled(format!("  {mark}"), Style::new().fg(color(r.level))),
                Span::raw(format!("{:<26}", r.label)),
                Span::styled(r.value.clone(), Style::new().fg(color(r.level))),
            ])
        })
        .collect()
}

fn errors(app: &App) -> Vec<Line<'static>> {
    if app.snap.errors.is_empty() {
        return vec![Line::from(Span::styled(
            "No errors in the logs.",
            Style::new().fg(Color::Green),
        ))];
    }
    app.snap
        .errors
        .iter()
        .map(|e| {
            let level = if e.text.contains("[warn]") || e.text.contains("WARNING") {
                Level::Warn
            } else {
                Level::Bad
            };
            Line::from(vec![
                Span::styled(
                    format!("{} ", e.when),
                    Style::new().add_modifier(Modifier::DIM),
                ),
                Span::styled(format!("{:<5} ", e.source), Style::new().fg(color(level))),
                Span::raw(e.text.clone()),
            ])
        })
        .collect()
}

fn visitors(app: &App, width: usize) -> Vec<Line<'static>> {
    let s = &app.snap.summary;
    let mut lines = vec![
        Line::from(Span::styled(
            format!(
                "Today   requests {}  ·  visitors {}  ·  page loads {}  ·  signup posts {}  ·  4xx {}  ·  5xx {}",
                s.requests, s.visitors, s.page_loads, s.signups, s.client_errors, s.server_errors
            ),
            Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        )),
        Line::raw(""),
    ];
    if app.snap.visits.is_empty() {
        lines.push(Line::raw("No requests logged yet."));
    }
    for v in &app.snap.visits {
        let level = match v.status {
            500..=599 => Level::Bad,
            400..=499 => Level::Warn,
            _ => Level::Info,
        };
        let from = if v.referrer == "-" {
            String::new()
        } else {
            format!("  from {}", v.referrer)
        };
        let mut text = format!(
            "{:<16} {:<24} {}{from}  {}",
            v.ip, v.request, v.status, v.agent
        );
        // One screen line per request; the end (the browser name) is what gives way.
        let room = width.saturating_sub(20);
        if text.chars().count() > room {
            text = text
                .chars()
                .take(room.saturating_sub(1))
                .collect::<String>()
                + "…";
        }
        lines.push(Line::from(vec![
            Span::styled(
                format!("{:<16}", v.short_time()),
                Style::new().add_modifier(Modifier::DIM),
            ),
            Span::styled(text, Style::new().fg(color(level))),
        ]));
    }
    lines
}

fn footer(f: &mut Frame, app: &App, area: Rect) {
    let keys = "1-3 tabs   ↑↓ scroll   p pull now   r refresh   ? help   q quit";
    let (msg, bad) = match (&app.pending, &app.status) {
        (Some(a), _) => (App::busy(a).to_string(), false),
        (None, Some((m, bad))) => (m.clone(), *bad),
        _ => (String::new(), false),
    };
    let style = Style::new().fg(if bad { Color::Red } else { Color::Yellow });
    f.render_widget(
        Paragraph::new(vec![
            Line::from(Span::styled(msg, style)),
            Line::from(Span::styled(keys, Style::new().add_modifier(Modifier::DIM))),
        ]),
        area,
    );
}

fn popup(f: &mut Frame, title: &str, text: &str, scroll: u16, c: Color) {
    let a = f.area();
    let wanted = text.lines().count() as u16 + 2;
    let (w, h) = (
        a.width.saturating_sub(6).min(100),
        wanted.max(8).min(a.height.saturating_sub(4)),
    );
    let area = Rect::new(a.x + (a.width - w) / 2, a.y + (a.height - h) / 2, w, h);
    f.render_widget(Clear, area);
    f.render_widget(
        Paragraph::new(text.to_string())
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0))
            .block(
                Block::bordered()
                    .title(title.to_string())
                    .border_style(Style::new().fg(c)),
            ),
        area,
    );
}
