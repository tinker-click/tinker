//! Drawing: the tabs on top, the rows of the tab, the keys and the last message
//! at the bottom, and a modal over it all.

use crate::app::*;
use ratatui::{
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span, Text},
    widgets::{Block, Cell, Clear, Paragraph, Row, Table, Tabs, Wrap},
    Frame,
};
use serde_json::Value;

const ACCENT: Color = Color::Cyan;

pub fn draw(f: &mut Frame, app: &mut App) {
    let [top, body, bottom] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(3),
        Constraint::Length(2),
    ])
    .areas(f.area());

    let tabs = Tabs::new(TABS.iter().enumerate().map(|(i, t)| {
        if i == BILLING {
            format!("B {t}")
        } else if i == PROMPTS {
            format!("P {t}")
        } else if i == INVITES {
            format!("I {t}")
        } else {
            format!("{} {t}", (i + 1) % 10)
        }
    }))
    .padding("", "")
    .select(app.tab)
    .highlight_style(Style::new().fg(ACCENT).bold().underlined())
    .block(
        Block::new().title(" tinker-tui ".bold()).title(
            Line::from(format!(
                "as {}{} · data {} ",
                App::actor(),
                app.cli
                    .run_as
                    .as_ref()
                    .map(|u| format!(" (database as {u})"))
                    .unwrap_or_default(),
                app.cli.data_shown()
            ))
            .dark_gray()
            .right_aligned(),
        ),
    );
    f.render_widget(tabs, top);

    match app.tab {
        OVERVIEW => overview(f, app, body),
        USERS => users(f, app, body),
        HANDLES => handles(f, app, body),
        ERRORS => errors(f, app, body),
        MODELS => models(f, app, body),
        JEV => jev(f, app, body),
        FEEDBACK => feedback(f, app, body),
        AUDIT => audit(f, app, body),
        SETTINGS => settings(f, app, body),
        BILLING => billing(f, app, body),
        PROMPTS => prompts(f, app, body),
        INVITES => invites(f, app, body),
        _ => backups(f, app, body),
    }

    let keys = match app.tab {
        OVERVIEW => "v announce a release  u largest file  l server log  s error summary  d default model login",
        USERS => "a add  p password  v verify  b block/unblock  o role  m model login  J class. model  s sign out  D delete  f blocked only  / search  c copy",
        HANDLES if app.themes_focus => "on themes: Enter view  u unpublish  c copy  t back to handles  / search",
        HANDLES => "Enter view  u unpublish a page  D delete the handle and its pages  c copy  t public themes  / search",
        ERRORS => "Enter view  c copy for Claude  v plain text  w save  f kind  t time  s summary  x clear filters  / search",
        MODELS => "a add  Enter/e change  m choose model  p price  d/space make default  k API key  x remove",
        JEV => "a add  Enter/e change  m choose model  d/space make default  k API key  o on/off  t test  x remove",
        FEEDBACK => "Enter view  c copy  f stars  / search",
        AUDIT => "Enter details  / search",
        SETTINGS => "Enter/space/o turn on or off for everyone  on New accounts' role: e choose  x clear  on Email: e change  t test  x clear  on Sign in: e change  x clear  on Class. calls: e change  x usual",
        BILLING => match app.billing_view {
            USAGE_VIEW => "v next view  t period  p exact dates  x clear filters  Enter a line  s statement  / search  S Paddle setup",
            PRICES_VIEW => "v next view  a add a price  Enter/e change  x forget  / search  S Paddle setup",
            _ => "v next view  a/Enter add or take credit  A add to everyone  u their usage  / search  S Paddle setup",
        },
        PROMPTS => "Enter the whole call (b there blocks the person)  / search",
        INVITES => "a new batch  Enter show codes  x withdraw  / search",
        _ => "n back up now  e copy to /tmp  p prune  Enter how to restore",
    };
    let status = match &app.status {
        Some((text, true)) => Line::from(text.as_str()).fg(Color::Red),
        Some((text, false)) => Line::from(text.as_str()).fg(Color::Green),
        None => Line::from(""),
    };
    f.render_widget(
        Paragraph::new(vec![
            Line::from(vec![
                Span::from(keys).fg(ACCENT),
                Span::from("   r refresh  ? help  q quit").dark_gray(),
            ]),
            status,
        ]),
        bottom,
    );

    let area = f.area();
    if let Some(m) = &mut app.modal {
        modal(f, m, area);
    }
}

fn header(cells: &[&str]) -> Row<'static> {
    Row::new(cells.iter().map(|c| Cell::from(c.to_string()))).style(Style::new().bold().fg(ACCENT))
}

fn table<'a>(rows: Vec<Row<'a>>, widths: &[Constraint], head: &[&str], title: String) -> Table<'a> {
    Table::new(rows, widths.to_vec())
        .header(header(head))
        .row_highlight_style(
            Style::new()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▶ ")
        .block(Block::bordered().title(title))
}

fn filter_text(app: &App, extra: &[String]) -> String {
    let mut parts: Vec<String> = extra.to_vec();
    let search = &app.searches[app.tab];
    if !search.is_empty() {
        parts.push(format!("search \"{search}\""));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" · {}", parts.join(" · "))
    }
}

fn overview(f: &mut Frame, app: &App, area: Rect) {
    let o = &app.overview;
    let mut lines: Vec<Line> = o
        .lines
        .iter()
        .map(|(k, v)| {
            Line::from(vec![
                Span::from(format!("{k:>13}  ")).fg(ACCENT).bold(),
                Span::from(v.clone()),
            ])
        })
        .collect();
    for p in &o.problems {
        lines.push(Line::from(format!("  ! {p}")).fg(Color::Red));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(format!("Using the system now ({})", o.active.len())).bold());
    if o.active.is_empty() {
        lines.push(Line::from("  nobody in the last 15 minutes").dark_gray());
    }
    for (who, role, idle) in &o.active {
        let ago = if *idle < 60 {
            "just now".to_string()
        } else {
            format!("{} min ago", idle / 60)
        };
        lines.push(Line::from(vec![
            Span::from(format!("  {ago:>9}  ")).fg(Color::Green),
            Span::from(who.clone()),
            Span::from(format!("  ({role})")).dark_gray(),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from("Newest accounts").bold());
    if o.newest.is_empty() {
        lines.push(Line::from("  none").dark_gray());
    }
    for (who, role, created) in &o.newest {
        lines.push(Line::from(vec![
            Span::from(format!("  {}  ", short_at(created))).fg(ACCENT),
            Span::from(who.clone()),
            Span::from(format!("  ({role})")).dark_gray(),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from("Most frequent errors, last 7 days").bold());
    if o.top.is_empty() {
        lines.push(Line::from("  none").dark_gray());
    }
    for t in &o.top {
        lines.push(Line::from(vec![
            Span::from(format!("{:>6}x ", t["count"])).fg(Color::Yellow),
            Span::from(format!("{:<8} ", s(t, "kind"))).fg(ACCENT),
            Span::from(s(t, "message").replace('\n', " ")),
            Span::from(format!(
                "  (#{}..#{}, last {})",
                t["first_id"],
                t["last_id"],
                short_at(&s(t, "last"))
            ))
            .dark_gray(),
        ]));
    }
    f.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(Block::bordered().title(" Server ")),
        area,
    );
}

fn users(f: &mut Frame, app: &mut App, area: Rect) {
    let extra = if app.blocked_only {
        vec!["blocked only".to_string()]
    } else {
        vec![]
    };
    let filters = filter_text(app, &extra);
    let rows = app.lists[USERS]
        .rows
        .iter()
        .map(|u| {
            let ways: Vec<String> = u["sign_in"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|w| s(w, ""))
                .collect();
            let blocked = u["blocked"] == true;
            Row::new(vec![
                Cell::from(s(u, "email")),
                Cell::from(s(u, "name")),
                Cell::from(s(u, "role")),
                if blocked {
                    Cell::from("blocked").red()
                } else if u["email_verified"] == false {
                    Cell::from("unverified").yellow()
                } else {
                    Cell::from("active").green()
                },
                Cell::from(ways.join(",")),
                Cell::from(s(u, "sessions")),
                Cell::from(s(u, "apps")),
                Cell::from(s(u, "turns")),
                Cell::from(client_summary(u)),
                Cell::from(u["model_login"].as_str().unwrap_or("(default)").to_string()),
                Cell::from(
                    u["clarifier_login"]
                        .as_str()
                        .unwrap_or("(default)")
                        .to_string(),
                ),
                Cell::from(
                    u["last_sign_in"]
                        .as_str()
                        .map(short_at)
                        .unwrap_or("never".into()),
                ),
            ])
        })
        .collect();
    let list = &mut app.lists[USERS];
    let title = format!(" {} of {} accounts{filters} ", list.rows.len(), list.total);
    let t = table(
        rows,
        &[
            Constraint::Fill(3),
            Constraint::Fill(2),
            Constraint::Length(13),
            Constraint::Length(10),
            Constraint::Length(15),
            Constraint::Length(8),
            Constraint::Length(6),
            Constraint::Length(7),
            Constraint::Fill(2),
            Constraint::Fill(1),
            Constraint::Fill(1),
            Constraint::Length(16),
        ],
        &[
            "email",
            "name",
            "role",
            "status",
            "signs in with",
            "sessions",
            "apps",
            "turns",
            "version · os",
            "model login",
            "class. model",
            "last sign-in",
        ],
        title,
    );
    f.render_stateful_widget(t, area, &mut list.state);
}

fn handles(f: &mut Frame, app: &mut App, area: Rect) {
    let filters = filter_text(app, &[]);
    let rows = app.lists[HANDLES]
        .rows
        .iter()
        .map(|h| {
            let newest = h["pages"][0]["published"].as_str().map(short_at);
            Row::new(vec![
                Cell::from(s(h, "handle")),
                Cell::from(s(h, "owner")),
                if h["blocked"] == true {
                    Cell::from("blocked").red()
                } else {
                    Cell::from("active").green()
                },
                Cell::from(s(h, "page_count")),
                Cell::from(newest.unwrap_or_else(|| "-".into())),
            ])
        })
        .collect();
    // The public themes below, as tall as they need up to a third of the tab.
    let themes_height = (app.themes.rows.len().max(1) as u16 + 3).min((area.height / 3).max(5));
    let [handles_area, themes_area] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(themes_height)]).areas(area);
    let t = table(
        rows,
        &[
            Constraint::Fill(2),
            Constraint::Fill(3),
            Constraint::Length(7),
            Constraint::Length(6),
            Constraint::Length(16),
        ],
        &["handle", "owner", "status", "pages", "newest page"],
        String::new(),
    )
    .block(focus_block(
        title_of(&app.lists[HANDLES], "handles", &filters),
        !app.themes_focus,
    ));
    f.render_stateful_widget(t, handles_area, &mut app.lists[HANDLES].state);

    let rows = app
        .themes
        .rows
        .iter()
        .map(|t| {
            Row::new(vec![
                Cell::from(s(t, "name")),
                Cell::from(s(t, "id")),
                Cell::from(s(t, "owner")),
                if t["blocked"] == true {
                    Cell::from("blocked").red()
                } else {
                    Cell::from("active").green()
                },
            ])
        })
        .collect();
    let mut title = title_of(&app.themes, "public themes", &filters);
    if !app.themes_focus {
        title.push_str("· t to choose one ");
    }
    let t = table(
        rows,
        &[
            Constraint::Fill(2),
            Constraint::Fill(2),
            Constraint::Fill(3),
            Constraint::Length(7),
        ],
        &["theme", "id", "owner", "status"],
        String::new(),
    )
    .block(focus_block(title, app.themes_focus));
    let t = if app.themes_focus {
        t
    } else {
        t.row_highlight_style(Style::new()).highlight_symbol("  ")
    };
    f.render_stateful_widget(t, themes_area, &mut app.themes.state);
}

fn title_of(list: &crate::app::List, what: &str, filters: &str) -> String {
    format!(" {} of {} {what}{filters} ", list.rows.len(), list.total)
}

/// The border of one of two tables on a tab, bright on the one the keys act on.
fn focus_block(title: String, focused: bool) -> Block<'static> {
    let b = Block::bordered().title(title);
    if focused {
        b.border_style(Style::new().fg(ACCENT))
    } else {
        b.border_style(Style::new().dark_gray())
    }
}

fn kind_color(kind: &str) -> Color {
    match kind {
        "panic" => Color::Red,
        "server" => Color::Magenta,
        "llm" => Color::Yellow,
        "startup" => Color::LightRed,
        _ => Color::Gray,
    }
}

fn errors(f: &mut Frame, app: &mut App, area: Rect) {
    let mut extra = Vec::new();
    if app.kind > 0 {
        extra.push(format!("kind {}", KINDS[app.kind]));
    }
    if app.since > 0 {
        extra.push(format!("last {}", SINCE[app.since]));
    }
    let filters = filter_text(app, &extra);
    let rows = app.lists[ERRORS]
        .rows
        .iter()
        .map(|e| {
            let kind = s(e, "kind");
            Row::new(vec![
                Cell::from(format!("#{}", e["id"])),
                Cell::from(short_at(&s(e, "at"))),
                Cell::from(kind.clone()).fg(kind_color(&kind)),
                Cell::from(s(e, "app_version")),
                Cell::from(e["user"].as_str().unwrap_or("-").to_string()),
                Cell::from(s(e, "message").replace('\n', " ")),
            ])
        })
        .collect();
    let list = &mut app.lists[ERRORS];
    let title = format!(" {} of {} reports{filters} ", list.rows.len(), list.total);
    let t = table(
        rows,
        &[
            Constraint::Length(7),
            Constraint::Length(16),
            Constraint::Length(8),
            Constraint::Length(8),
            Constraint::Length(24),
            Constraint::Fill(1),
        ],
        &["id", "received", "kind", "version", "user", "message"],
        title,
    );
    f.render_stateful_widget(t, area, &mut list.state);
}

fn models(f: &mut Frame, app: &mut App, area: Rect) {
    // The list beside the details of the selected login; one above the other
    // on a narrow terminal.
    let [list_area, detail_area] = if area.width >= 110 {
        Layout::horizontal([Constraint::Fill(3), Constraint::Fill(2)]).areas(area)
    } else {
        Layout::vertical([Constraint::Fill(1), Constraint::Length(12)]).areas(area)
    };
    let rows = app.lists[MODELS]
        .rows
        .iter()
        .map(|l| {
            let name = s(l, "name");
            let people = app.people.get(&name).map_or(0, Vec::len);
            let default = l["default"] == true;
            Row::new(vec![
                if default {
                    Cell::from("★").yellow().bold()
                } else {
                    Cell::from("")
                },
                if default {
                    Cell::from(name).bold()
                } else {
                    Cell::from(name)
                },
                Cell::from(s(l, "provider")),
                Cell::from(or_dash(&s(l, "model"))),
                if l["has_api_key"] == true {
                    Cell::from("set").green()
                } else {
                    Cell::from("none").dark_gray()
                },
                Cell::from(people.to_string()),
            ])
        })
        .collect();
    let default = app.lists[MODELS]
        .rows
        .iter()
        .find(|l| l["default"] == true)
        .map(|l| s(l, "name"))
        .unwrap_or_else(|| "none".into());
    let detail = model_detail(app);
    let list = &mut app.lists[MODELS];
    let title = format!(" {} model logins · default: {default} ", list.rows.len());
    let t = table(
        rows,
        &[
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(12),
            Constraint::Fill(1),
            Constraint::Length(7),
            Constraint::Length(6),
        ],
        &["", "name", "provider", "model", "API key", "people"],
        title,
    );
    f.render_stateful_widget(t, list_area, &mut list.state);
    f.render_widget(detail, detail_area);
}

fn jev(f: &mut Frame, app: &mut App, area: Rect) {
    // The list beside the details of the selected login; one above the other
    // on a narrow terminal.
    let [list_area, detail_area] = if area.width >= 110 {
        Layout::horizontal([Constraint::Fill(3), Constraint::Fill(2)]).areas(area)
    } else {
        Layout::vertical([Constraint::Fill(1), Constraint::Length(12)]).areas(area)
    };
    let rows = app.lists[JEV]
        .rows
        .iter()
        .map(|l| {
            let name = s(l, "name");
            let people = app.jev_people.get(&name).map_or(0, Vec::len);
            let default = l["default"] == true;
            let model = s(l, "model");
            Row::new(vec![
                if default {
                    Cell::from("★").yellow().bold()
                } else {
                    Cell::from("")
                },
                if default {
                    Cell::from(name).bold()
                } else {
                    Cell::from(name)
                },
                if l["enabled"] == true {
                    Cell::from("on").green()
                } else {
                    Cell::from("off").red()
                },
                if model.is_empty() {
                    Cell::from("jev-latest").dark_gray()
                } else {
                    Cell::from(model)
                },
                if l["has_api_key"] == true {
                    Cell::from("set").green()
                } else {
                    Cell::from("none").dark_gray()
                },
                Cell::from(people.to_string()),
            ])
        })
        .collect();
    let default = app.lists[JEV]
        .rows
        .iter()
        .find(|l| l["default"] == true)
        .map(|l| s(l, "name"))
        .unwrap_or_else(|| "none".into());
    let detail = jev_detail(app);
    let list = &mut app.lists[JEV];
    let title = format!(" {} class. models · default: {default} ", list.rows.len());
    let t = table(
        rows,
        &[
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(3),
            Constraint::Fill(1),
            Constraint::Length(7),
            Constraint::Length(6),
        ],
        &["", "name", "", "model", "API key", "people"],
        title,
    );
    f.render_stateful_widget(t, list_area, &mut list.state);
    f.render_widget(detail, detail_area);
}

/// The selected Jev login, in full, and who is on it.
fn jev_detail(app: &App) -> Paragraph<'static> {
    let block = Block::bordered().title(" details ");
    let Some(l) = app.lists[JEV].selected() else {
        return Paragraph::new(vec![
            Line::from("No class. models yet: people use the coach's own rules."),
            Line::from(""),
            Line::from("Press a to add one: a TypeSafe API key and its model.").fg(ACCENT),
            Line::from("The first one becomes the default: new accounts get it.").dark_gray(),
        ])
        .wrap(Wrap { trim: false })
        .block(block);
    };
    let name = s(l, "name");
    let model = s(l, "model");
    let url = s(l, "base_url");
    let row = |k: &str, v: Span<'static>| {
        Line::from(vec![Span::from(format!("{k:>9}  ")).fg(ACCENT).bold(), v])
    };
    let mut lines = vec![
        row("name", Span::from(name.clone()).bold()),
        row(
            "state",
            if l["enabled"] == true {
                Span::from("on (o switches it off and keeps the key)").green()
            } else {
                Span::from("off: its people use the coach's rules (o)").red()
            },
        ),
        row(
            "default",
            if l["default"] == true {
                Span::from("★ yes: new accounts get it").yellow()
            } else {
                Span::from("no (d or space makes it the default)").dark_gray()
            },
        ),
        row(
            "model",
            if model.is_empty() {
                Span::from("jev-latest (m to pin a version)").dark_gray()
            } else {
                Span::from(model)
            },
        ),
        row(
            "address",
            if url.is_empty() {
                Span::from(format!("{} (the usual)", app.provider_url(JEV_PROVIDER))).dark_gray()
            } else {
                Span::from(url)
            },
        ),
        row(
            "API key",
            if l["has_api_key"] == true {
                Span::from("set, sealed (k to replace)").green()
            } else {
                Span::from("none (k to add one)").dark_gray()
            },
        ),
    ];
    let people = app.jev_people.get(&name).cloned().unwrap_or_default();
    lines.push(Line::from(""));
    lines.push(Line::from(format!("{} people on it", people.len())).bold());
    for email in people.iter().take(50) {
        lines.push(Line::from(format!("  {email}")));
    }
    if people.len() > 50 {
        lines.push(Line::from(format!("  and {} more", people.len() - 50)).dark_gray());
    }
    lines.push(Line::from("Move someone: Users tab, J.").dark_gray());
    Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .block(block)
}

/// What users of `login` pay for `model`, per million tokens: the login's own
/// price or the model's, or that it has none yet.
fn price_text(app: &App, model: &str, login: &str) -> Span<'static> {
    if model.is_empty() {
        return Span::from("each model its own (p to set one)").dark_gray();
    }
    match app.price_of(model, login) {
        Some((p, own)) => Span::from(format!(
            "{} in · {} out · {} cache read · {} cache write, per million tokens, {} (p to change)",
            s(p, "input"),
            s(p, "output"),
            s(p, "cache_read"),
            s(p, "cache_write"),
            if own { "its own" } else { "the model's" }
        )),
        None => Span::from("none: free for everyone (p to set one)").yellow(),
    }
}

/// The selected model login, in full, and who is on it.
fn model_detail(app: &App) -> Paragraph<'static> {
    let block = Block::bordered().title(" details ");
    let Some(l) = app.lists[MODELS].selected() else {
        return Paragraph::new(vec![
            Line::from("No model logins yet."),
            Line::from(""),
            Line::from("Press a to add one: the provider, its model and an API key.").fg(ACCENT),
            Line::from("The first one becomes the default: new accounts get it.").dark_gray(),
        ])
        .wrap(Wrap { trim: false })
        .block(block);
    };
    let name = s(l, "name");
    let provider = s(l, "provider");
    let model = s(l, "model");
    let url = s(l, "base_url");
    let row = |k: &str, v: Span<'static>| {
        Line::from(vec![Span::from(format!("{k:>9}  ")).fg(ACCENT).bold(), v])
    };
    let mut lines = vec![
        row("name", Span::from(name.clone()).bold()),
        row(
            "default",
            if l["default"] == true {
                Span::from("★ yes: new accounts get it").yellow()
            } else {
                Span::from("no (d or space makes it the default)").dark_gray()
            },
        ),
        row("provider", Span::from(app.provider_name(&provider))),
        row(
            "model",
            if model.is_empty() {
                Span::from("people pick (m to set one)").dark_gray()
            } else {
                Span::from(model.clone())
            },
        ),
        row(
            "context",
            match l["context_window"].as_u64().unwrap_or(0) {
                0 => Span::from("the app's usual figure for the model (m to set it)").dark_gray(),
                n => Span::from(crate::app::window_label(n)),
            },
        ),
        row(
            "address",
            if url.is_empty() {
                Span::from(format!(
                    "{} (the usual)",
                    or_dash(&app.provider_url(&provider))
                ))
                .dark_gray()
            } else {
                Span::from(url)
            },
        ),
        row(
            "API key",
            if l["has_api_key"] == true {
                Span::from("set, sealed (k to replace)").green()
            } else {
                Span::from("none (k to add one)").dark_gray()
            },
        ),
        row("price", price_text(app, &model, &name)),
        row(
            "charged",
            Span::from("users: through the server; others get the key (Billing, B)").dark_gray(),
        ),
    ];
    let people = app.people.get(&name).cloned().unwrap_or_default();
    lines.push(Line::from(""));
    lines.push(Line::from(format!("{} people on it", people.len())).bold());
    for email in people.iter().take(50) {
        lines.push(Line::from(format!("  {email}")));
    }
    if people.len() > 50 {
        lines.push(Line::from(format!("  and {} more", people.len() - 50)).dark_gray());
    }
    lines.push(Line::from("Move someone: Users tab, m.").dark_gray());
    Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .block(block)
}

fn stars(v: &Value) -> String {
    let n = v["stars"].as_i64().unwrap_or(0).clamp(0, 5) as usize;
    if n == 0 {
        "-----".into()
    } else {
        "★".repeat(n) + &"☆".repeat(5 - n)
    }
}

fn feedback(f: &mut Frame, app: &mut App, area: Rect) {
    let extra = if app.stars > 0 {
        vec![format!("stars {}", STARS[app.stars])]
    } else {
        vec![]
    };
    let filters = filter_text(app, &extra);
    let rows = app.lists[FEEDBACK]
        .rows
        .iter()
        .map(|v| {
            Row::new(vec![
                Cell::from(format!("#{}", v["id"])),
                Cell::from(short_at(&s(v, "at"))),
                Cell::from(stars(v)).yellow(),
                Cell::from(v["user"].as_str().unwrap_or("(signed out)").to_string()),
                Cell::from(s(v, "app_version")),
                Cell::from(s(v, "message").replace('\n', " ")),
            ])
        })
        .collect();
    let list = &mut app.lists[FEEDBACK];
    let title = format!(" {} of {} feedback{filters} ", list.rows.len(), list.total);
    let t = table(
        rows,
        &[
            Constraint::Length(7),
            Constraint::Length(16),
            Constraint::Length(5),
            Constraint::Length(24),
            Constraint::Length(8),
            Constraint::Fill(1),
        ],
        &["id", "received", "stars", "user", "version", "message"],
        title,
    );
    f.render_stateful_widget(t, area, &mut list.state);
}

fn audit(f: &mut Frame, app: &mut App, area: Rect) {
    let filters = filter_text(app, &[]);
    let rows = app.lists[AUDIT]
        .rows
        .iter()
        .map(|e| {
            Row::new(vec![
                Cell::from(format!("#{}", e["id"])),
                Cell::from(short_at(&s(e, "at"))),
                Cell::from(s(e, "actor")),
                Cell::from(s(e, "action")).fg(ACCENT),
                Cell::from(s(e, "target")),
                Cell::from(e["detail"].to_string()).dark_gray(),
            ])
        })
        .collect();
    let list = &mut app.lists[AUDIT];
    let title = format!(" {} of {} changes{filters} ", list.rows.len(), list.total);
    let t = table(
        rows,
        &[
            Constraint::Length(7),
            Constraint::Length(16),
            Constraint::Length(12),
            Constraint::Length(26),
            Constraint::Fill(1),
            Constraint::Fill(2),
        ],
        &["id", "at", "who", "action", "target", "outcome"],
        title,
    );
    f.render_stateful_widget(t, area, &mut list.state);
}

/// How long a call streamed: `12.4s`, or `3m 05s` past a minute.
fn streamed(ms: i64) -> String {
    if ms < 60_000 {
        format!("{:.1}s", ms as f64 / 1000.0)
    } else {
        format!("{}m {:02}s", ms / 60_000, ms % 60_000 / 1000)
    }
}

/// The latest model calls through the server, newest first.
fn prompts(f: &mut Frame, app: &mut App, area: Rect) {
    let filters = filter_text(app, &[]);
    let rows = app.lists[PROMPTS]
        .rows
        .iter()
        .map(|r| {
            let time = streamed(r["streamed_ms"].as_i64().unwrap_or(0));
            Row::new(vec![
                Cell::from(short_at(&s(r, "at"))),
                Cell::from(s(r, "email")),
                Cell::from(s(r, "model")),
                if r["complete"] == true {
                    Cell::from(time)
                } else {
                    Cell::from(format!("{time} cut")).yellow()
                },
                Cell::from(s(r, "prompt")),
            ])
        })
        .collect();
    let list = &mut app.lists[PROMPTS];
    let title = if list.rows.is_empty() && filters.is_empty() {
        " none yet: every model call through the server shows here ".to_string()
    } else {
        format!(
            " the last {} model calls through the server{filters} ",
            list.rows.len()
        )
    };
    let t = table(
        rows,
        &[
            Constraint::Length(16),
            Constraint::Length(24),
            Constraint::Length(22),
            Constraint::Length(11),
            Constraint::Fill(1),
        ],
        &["at", "who", "model", "streamed", "prompt"],
        title,
    );
    f.render_stateful_widget(t, area, &mut list.state);
}

/// Batches of invite codes, newest first.
fn invites(f: &mut Frame, app: &mut App, area: Rect) {
    let filters = filter_text(app, &[]);
    let rows = app.lists[INVITES]
        .rows
        .iter()
        .map(|b| {
            let state = invite_state(b);
            let state = if b["revoked"].is_string() {
                Cell::from(state).red()
            } else if b["expired"] == true {
                Cell::from(state).dark_gray()
            } else {
                Cell::from(state).green()
            };
            Row::new(vec![
                Cell::from(format!("#{}", s(b, "id"))),
                Cell::from(s(b, "name")),
                Cell::from(s(b, "owner")),
                Cell::from(format!("{}/{}", s(b, "used"), s(b, "codes"))),
                Cell::from(format!("${}", s(b, "credit"))),
                state,
                Cell::from(s(b, "created_by")),
                Cell::from(short_at(&s(b, "created"))),
            ])
        })
        .collect();
    let list = &mut app.lists[INVITES];
    let title = if list.rows.is_empty() && filters.is_empty() {
        " no invite codes yet: a makes a batch (each code: a power user with model credit) "
            .to_string()
    } else {
        format!(
            " {} batches of invite codes, newest first{filters} ",
            list.rows.len()
        )
    };
    let t = table(
        rows,
        &[
            Constraint::Length(6),
            Constraint::Fill(1),
            Constraint::Fill(1),
            Constraint::Length(9),
            Constraint::Length(10),
            Constraint::Length(19),
            Constraint::Length(16),
            Constraint::Length(16),
        ],
        &[
            "id", "name", "for", "used", "credit", "works", "made by", "made",
        ],
        title,
    );
    f.render_stateful_widget(t, area, &mut list.state);
}

fn backups(f: &mut Frame, app: &mut App, area: Rect) {
    let rows = app.lists[BACKUPS]
        .rows
        .iter()
        .map(|b| {
            Row::new(vec![
                Cell::from(short_at(&s(b, "at"))),
                Cell::from(bytes(b["bytes"].as_u64().unwrap_or(0))),
                Cell::from(s(b, "name")),
            ])
        })
        .collect();
    let list = &mut app.lists[BACKUPS];
    let title = format!(" {} backups, newest first ", list.rows.len());
    let t = table(
        rows,
        &[
            Constraint::Length(16),
            Constraint::Length(10),
            Constraint::Fill(1),
        ],
        &["made", "size", "file"],
        title,
    );
    f.render_stateful_widget(t, area, &mut list.state);
}

fn settings(f: &mut Frame, app: &mut App, area: Rect) {
    let rows = app.lists[SETTINGS]
        .rows
        .iter()
        .map(|c| {
            let setting = c["key"] == MAIL_KEY
                || c["key"] == DEFAULT_ROLE_KEY
                || is_signin_row(c)
                || is_clarifier_limit_row(c);
            Row::new(vec![
                Cell::from(s(c, "label")),
                Cell::from(match (setting, c["on"] == true) {
                    (true, true) => "set".green(),
                    (true, false) => "unset".dark_gray(),
                    (false, true) => "on".green(),
                    (false, false) => "off".red(),
                }),
                Cell::from(short_at(&or_dash(&s(c, "set")))),
                Cell::from(s(c, "about")),
            ])
        })
        .collect();
    let list = &mut app.lists[SETTINGS];
    let t = table(
        rows,
        &[
            Constraint::Length(22),
            Constraint::Length(5),
            Constraint::Length(16),
            Constraint::Fill(1),
        ],
        &["capability", "state", "last changed", "what it does"],
        " what is on and off for everyone on this server ".to_string(),
    );
    f.render_stateful_widget(t, area, &mut list.state);
}

fn billing(f: &mut Frame, app: &mut App, area: Rect) {
    let view = app.billing_view;
    let views = BILLING_VIEWS
        .iter()
        .enumerate()
        .map(|(i, v)| {
            if i == view {
                format!("[{v}]")
            } else {
                v.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let search = filter_text(app, &[]);
    let (rows, widths, head, title): (Vec<Row>, Vec<Constraint>, &[&str], String) = match view {
        USAGE_VIEW => {
            let rows = app.lists[BILLING]
                .rows
                .iter()
                .map(|r| {
                    Row::new(vec![
                        Cell::from(s(r, "email")),
                        Cell::from(s(r, "model")),
                        Cell::from(s(r, "calls")),
                        Cell::from(s(r, "estimated_calls")),
                        Cell::from(s(r, "input")),
                        Cell::from(s(r, "output")),
                        Cell::from(s(r, "cache_read")),
                        Cell::from(s(r, "cache_write")),
                        Cell::from(s(r, "cost")).bold(),
                    ])
                })
                .collect();
            let who = match app.billing_user.as_str() {
                "" => "everyone".to_string(),
                email => email.to_string(),
            };
            // The total is tinker-cli's: not of a list `/` narrowed.
            let total = if app.searches[BILLING].is_empty() {
                format!(" · total {}", app.billing_total)
            } else {
                String::new()
            };
            (
                rows,
                vec![
                    Constraint::Fill(2),
                    Constraint::Fill(2),
                    Constraint::Length(6),
                    Constraint::Length(9),
                    Constraint::Length(10),
                    Constraint::Length(10),
                    Constraint::Length(10),
                    Constraint::Length(11),
                    Constraint::Length(12),
                ],
                &[
                    "person",
                    "model",
                    "calls",
                    "estimated",
                    "input",
                    "output",
                    "cache read",
                    "cache write",
                    "cost",
                ],
                format!(
                    " {views} · {who} · {}{total}{search} ",
                    app.billing_period()
                ),
            )
        }
        PRICES_VIEW => {
            let rows = app.lists[BILLING]
                .rows
                .iter()
                .map(|r| {
                    Row::new(vec![
                        Cell::from(s(r, "model")),
                        match s(r, "login").as_str() {
                            "" => Cell::from("every login").dark_gray(),
                            l => Cell::from(l.to_string()),
                        },
                        Cell::from(s(r, "input")),
                        Cell::from(s(r, "output")),
                        Cell::from(s(r, "cache_read")),
                        Cell::from(s(r, "cache_write")),
                    ])
                })
                .collect();
            let hint = if app.lists[BILLING].rows.is_empty() && search.is_empty() {
                " · none yet: a model without a price is free"
            } else {
                " · dollars per million tokens"
            };
            (
                rows,
                vec![
                    Constraint::Fill(1),
                    Constraint::Fill(1),
                    Constraint::Length(12),
                    Constraint::Length(12),
                    Constraint::Length(12),
                    Constraint::Length(12),
                ],
                &[
                    "model",
                    "login",
                    "input",
                    "output",
                    "cache read",
                    "cache write",
                ],
                format!(" {views}{hint}{search} "),
            )
        }
        _ => {
            let rows = app.lists[BILLING]
                .rows
                .iter()
                .map(|r| {
                    let balance = s(r, "balance");
                    Row::new(vec![
                        Cell::from(s(r, "email")),
                        if balance.starts_with('-') {
                            Cell::from(balance).red()
                        } else {
                            Cell::from(balance)
                        },
                    ])
                })
                .collect();
            (
                rows,
                vec![Constraint::Fill(1), Constraint::Length(16)],
                &["person", "credit"],
                format!(" {views}{search} "),
            )
        }
    };
    let list = &mut app.lists[BILLING];
    let t = table(rows, &widths, head, title);
    f.render_stateful_widget(t, area, &mut list.state);
}

// ------------------------------------------------------------ modals

/// A box of `w` by `h` in the middle of `area`, no larger than it.
fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

fn boxed(f: &mut Frame, area: Rect, title: &str, text: Text, color: Color) {
    f.render_widget(Clear, area);
    f.render_widget(
        Paragraph::new(text).wrap(Wrap { trim: false }).block(
            Block::bordered()
                .title(format!(" {title} "))
                .border_style(Style::new().fg(color)),
        ),
        area,
    );
}

/// Rows a text takes at `width`, roughly (for the box height).
fn height(text: &str, width: u16) -> u16 {
    let w = width.max(1) as usize;
    text.lines()
        .map(|l| (l.chars().count().max(1) - 1) / w + 1)
        .sum::<usize>() as u16
}

fn modal(f: &mut Frame, m: &mut Modal, area: Rect) {
    match m {
        Modal::Help => {
            let text = HELP;
            let r = centered(area, 84, height(text, 80) + 2);
            boxed(f, r, "keys", Text::from(text), ACCENT);
        }
        Modal::Message { title, text } => {
            let r = centered(area, 70, height(text, 66) + 4);
            boxed(
                f,
                r,
                title,
                Text::from(format!("{text}\n\nEnter to close")),
                ACCENT,
            );
        }
        Modal::Confirm { text, .. } => {
            let r = centered(area, 70, height(text, 66) + 4);
            let mut t = Text::from(text.as_str());
            t.push_line("");
            t.push_line(Line::from("y / Enter: do it    n / Esc: cancel").fg(Color::Yellow));
            boxed(f, r, "confirm", t, Color::Yellow);
        }
        Modal::TypeToConfirm {
            text,
            input,
            expect,
            ..
        } => {
            let r = centered(area, 76, height(text, 72) + 5);
            let mut t = Text::from(text.as_str());
            t.push_line("");
            let ok = input.trim().eq_ignore_ascii_case(expect);
            t.push_line(Line::from(vec![
                Span::from("> "),
                Span::from(format!("{input}▏")).fg(if ok { Color::Red } else { Color::White }),
            ]));
            t.push_line(Line::from("Enter deletes once it matches; Esc cancels").dark_gray());
            boxed(f, r, "delete", t, Color::Red);
        }
        Modal::Search { input } => {
            let r = centered(area, 60, 4);
            let t = Text::from(vec![
                Line::from(format!("{input}▏")),
                Line::from("Enter to search (empty: everything), Esc to cancel").dark_gray(),
            ]);
            boxed(f, r, "search", t, ACCENT);
        }
        Modal::Pick {
            title, options, at, ..
        } => {
            let widest = options.iter().map(|o| o.chars().count()).max().unwrap_or(0);
            let w = (widest.max(title.chars().count()) + 6) as u16;
            let r = centered(area, w, options.len() as u16 + 4);
            let mut t = Text::default();
            for (i, o) in options.iter().enumerate() {
                if i == *at {
                    t.push_line(Line::from(format!("▶ {o}")).fg(ACCENT).bold());
                } else {
                    t.push_line(Line::from(format!("  {o}")));
                }
            }
            t.push_line(Line::from("Enter to choose, Esc to cancel").dark_gray());
            boxed(f, r, title, t, ACCENT);
        }
        Modal::Form {
            title,
            fields,
            focus,
            error,
            ..
        } => {
            let r = centered(area, 80, fields.len() as u16 * 2 + 6);
            let mut t = Text::default();
            for (i, fl) in fields.iter().enumerate() {
                let value = if fl.secret && !fl.shown {
                    "•".repeat(fl.value.chars().count())
                } else if !fl.choices.is_empty() {
                    format!("◀ {} ▶", fl.value)
                } else {
                    fl.value.clone()
                };
                let here = i == *focus;
                let cursor = if here && fl.choices.is_empty() {
                    "▏"
                } else {
                    ""
                };
                t.push_line(Line::from(vec![
                    Span::from(format!("{:>10}: ", fl.label))
                        .fg(if here { ACCENT } else { Color::Gray })
                        .bold(),
                    Span::from(format!("{value}{cursor}")),
                ]));
                t.push_line(Line::from(format!("            {}", fl.hint)).dark_gray());
            }
            if let Some(e) = error {
                t.push_line(Line::from(e.as_str()).fg(Color::Yellow));
            } else {
                t.push_line("");
            }
            t.push_line(
                Line::from("Tab/↑↓ move  Enter ok  Esc cancel  Ctrl-R show secrets  Ctrl-U clear")
                    .dark_gray(),
            );
            boxed(f, r, title, t, ACCENT);
        }
        Modal::Models {
            title,
            note,
            models,
            filter,
            at,
            ..
        } => {
            let r = centered(area, 90, area.height.saturating_sub(2));
            f.render_widget(Clear, r);
            let shown = shown_models(models, filter);
            let mut lines: Vec<Line> = Vec::new();
            if let Some(n) = note {
                lines.push(Line::from(n.as_str()).fg(Color::Red));
                lines.push(Line::from("Choose one below or type its id.").dark_gray());
            } else {
                lines.push(
                    Line::from(format!(
                        "{} models listed by the provider",
                        models.len() - 1
                    ))
                    .dark_gray(),
                );
            }
            lines.push(Line::from(vec![
                Span::from("filter: ").fg(ACCENT).bold(),
                Span::from(format!("{filter}▏")),
            ]));
            lines.push(Line::from(""));
            // What is left of the box below the lines above and the keys line.
            let room = r.height.saturating_sub(lines.len() as u16 + 4).max(1) as usize;
            let first = (*at + 1).saturating_sub(room);
            if shown.is_empty() {
                lines.push(
                    Line::from(format!(
                        "no listed model matches; Enter uses \"{}\" as the model id",
                        filter.trim()
                    ))
                    .fg(Color::Yellow),
                );
            }
            for (i, (id, name)) in shown.iter().enumerate().skip(first).take(room) {
                let mut spans = vec![Span::from(if i == *at { "▶ " } else { "  " })];
                let label = if id.is_empty() {
                    name.clone()
                } else {
                    id.clone()
                };
                spans.push(if i == *at {
                    Span::from(label).fg(ACCENT).bold()
                } else {
                    Span::from(label)
                });
                if !id.is_empty() && name != id {
                    spans.push(Span::from(format!("  {name}")).dark_gray());
                }
                lines.push(Line::from(spans));
            }
            f.render_widget(
                Paragraph::new(lines).block(
                    Block::bordered()
                        .title(format!(" {title} "))
                        .title_bottom(
                            Line::from(" type to filter · ↑↓ choose · Enter use it · Tab use what you typed · Esc back ")
                                .fg(ACCENT),
                        )
                        .border_style(Style::new().fg(ACCENT)),
                ),
                r,
            );
        }
        Modal::Detail {
            title,
            text,
            scroll,
            ..
        } => {
            let r = centered(
                area,
                area.width.saturating_sub(4),
                area.height.saturating_sub(2),
            );
            f.render_widget(Clear, r);
            let inner_w = r.width.saturating_sub(2);
            let total = height(text, inner_w);
            let visible = r.height.saturating_sub(2);
            // Kept within the text, so scrolling back up answers at once.
            *scroll = (*scroll).min(total.saturating_sub(visible));
            let scroll = *scroll;
            f.render_widget(
                Paragraph::new(text.as_str())
                    .wrap(Wrap { trim: false })
                    .scroll((scroll, 0))
                    .block(
                        Block::bordered()
                            .title(format!(" {title} "))
                            .title_bottom(
                                Line::from(" ↑↓/PgUp/PgDn scroll · c copy to clipboard · v plain text to select · w save to file · Esc close ")
                                    .fg(ACCENT),
                            )
                            .border_style(Style::new().fg(ACCENT)),
                    ),
                r,
            );
        }
    }
}

const HELP: &str = "\
Everywhere
  0-9, B, P, I, Tab, ←/→  switch tabs          r, F5   reload
  ↑/↓, j/k, PgUp/PgDn, g/G   move             /       search (Users, Handles, Errors, Feedback, Audit, Billing, Prompts, Invites)
  q, Esc            quit (or close a box)       ?       this help

Users          a add  p new password  v verify  b block/unblock  o role  m model login
               J class. model  s sign out everywhere  D delete (type the email)  f blocked only
Handles        Enter view  u unpublish one page (pick it)  D delete the handle and
               all its pages (type the handle)  c copy
               t switch to the public themes below: Enter view  u unpublish (make it
               private again; it stays the owner's)  c copy  t back to the handles
Errors         Enter view  c copy for Claude  v print as plain text  w save to a file
               f kind  t time  s summary  x clear the filters
Model logins   a add: pick the provider, connect with its key, choose from its models
               Enter/e change (connects again)  m choose another model
               p what users pay for its model  d/space make the default
               k API key  x remove
Class. Models  the prompt clarifier (TypeSafe's Jev), each with its own account
               a add: its API key, then choose from its models  Enter/e change
               m choose another model  d/space make the default  k API key
               o switch on/off (off keeps the key)  t test the key  x remove
Feedback       Enter view  c copy  f stars
Backups        n back up now  e copy the database to /tmp  p prune  Enter how to restore one
Settings       Enter/space/o turn ratings, Ask a question or email confirmation on or off
               New accounts' role: Enter/e choose it (the first account administers)  x clear
               Email (SMTP): Enter/e change  t send a test message  x clear
               Sign in with Google, GitHub, Apple: Enter/e set it up  x clear
               Class. calls a minute, a day: Enter/e change (0: no limit)  x the usual
Prompts (P)    the last 30 model calls through the server, newest first: who, the
               model, how long it streamed (cut: stopped before the end) and the
               start of the prompt  Enter the whole call, where b blocks
               the person who made it (after asking)  / search
Invites (I)    batches of invite codes: each code, used once to create an account,
               makes a power user with model credit
               a new batch: its codes go to a file in /tmp, shown only this once
               Enter its codes (last four characters) and who used each
               x withdraw: its unused codes stop working  / search
Billing        v next view: credit, usage, prices
               credit  a/Enter add or take credit  A add to everyone's credit
                       u that person's usage
               usage   t period  p exact dates  x clear filters  Enter a line  s statement
               prices  a add a price  Enter/e change  x forget
               S (any view) set up Paddle: its settings, the credit packs
                       and the plans on sale, in one form, saved together
Overview       v announce a new release of the desktop, iOS or Android app (V stops)
               l service log (journalctl)
               u the largest file people may add (U: the default)
               s error summary  d default model login

Copying: \"c\" sends the text to your computer's clipboard over ssh with OSC 52
(iTerm2, WezTerm, kitty, Windows Terminal, Alacritty, tmux with set-clipboard on).
If your terminal ignores it, \"v\" prints the text without the boxes so you can
select it with the mouse, and \"w\" saves it to /tmp for scp.

Every change goes through tinker-cli: the database is backed up first and the
change is noted in the audit log under your name ($SUDO_USER).";
