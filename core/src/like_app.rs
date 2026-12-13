//! `/like-app <name>`: a request that builds a new app with something of a
//! saved one ("a countdown for my workouts /like-app pomodoro"). The page takes
//! the names out of the request; here they are matched against the library,
//! and the apps they name are given to the model with the request, trimmed to
//! what it can use.

/// Most characters of one referenced app the model gets with the request.
pub const MAX_APP_CHARS: usize = 60_000;
/// Most characters of all the referenced apps together.
pub const MAX_TOTAL_CHARS: usize = 120_000;
/// Most characters `read_reference_app` answers with at a time.
pub const PART_CHARS: usize = 60_000;
/// A run of base64 this long (a picture, a font, a sound) is left out.
const MIN_BLOB: usize = 1000;

/// A saved app a name may refer to, as the library lists it.
#[derive(Clone, Copy, Debug)]
pub struct Named<'a> {
    pub id: i64,
    pub title: &'a str,
    /// The requests it was built from, joined by ` → `.
    pub prompt: &'a str,
}

/// What a `/like-app` name refers to.
#[derive(Debug, PartialEq, Eq)]
pub enum Match {
    One(i64),
    /// Several apps fit as well as each other: the person picks one.
    Several(Vec<i64>),
    None,
}

/// Most apps offered to pick from.
const MAX_CHOICES: usize = 5;

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Every word of the name starts a word of the text.
fn prefixes(name: &[String], text: &str) -> bool {
    let t = words(text);
    !name.is_empty()
        && name
            .iter()
            .all(|w| t.iter().any(|x| x.starts_with(w.as_str())))
}

/// 4: the title itself; 3: the title starts with it; 2: each word starts a
/// word of the title ("pomodo" for "Pomodoro Timer"); 1: the same against the
/// app's first request; 0: no match.
fn score(name: &str, app: &Named) -> u8 {
    let n = name.trim().to_lowercase();
    let title = app.title.trim().to_lowercase();
    let w = words(&n);
    if n.is_empty() {
        0
    } else if title == n {
        4
    } else if title.starts_with(&n) {
        3
    } else if prefixes(&w, app.title) {
        2
    } else if prefixes(&w, app.prompt.split(" → ").next().unwrap_or_default()) {
        1
    } else {
        0
    }
}

/// The saved app a name refers to, of `apps` (most recently used first, which
/// is the order the choices keep).
pub fn resolve(name: &str, apps: &[Named]) -> Match {
    let scores: Vec<u8> = apps.iter().map(|a| score(name, a)).collect();
    let best = scores.iter().copied().max().unwrap_or(0);
    if best == 0 {
        return Match::None;
    }
    let ids: Vec<i64> = apps
        .iter()
        .zip(&scores)
        .filter(|(_, s)| **s == best)
        .map(|(a, _)| a.id)
        .take(MAX_CHOICES)
        .collect();
    match ids.as_slice() {
        [id] => Match::One(*id),
        _ => Match::Several(ids),
    }
}

/// The page without what the model cannot read: every long run of base64 (the
/// pictures, fonts and sounds an app carries inline) becomes a short note.
pub fn trim_html(html: &str) -> String {
    let blob = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=');
    let mut out = String::with_capacity(html.len().min(4 * MAX_APP_CHARS));
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        if run.len() >= MIN_BLOB {
            out.push_str(&format!("[base64, {} characters left out]", run.len()));
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for c in html.chars() {
        if blob(c) {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}

/// `chars` characters of `text` from character `offset`, and whether more follow.
fn slice(text: &str, offset: usize, chars: usize) -> (String, bool) {
    let mut it = text.chars().skip(offset);
    let part: String = it.by_ref().take(chars).collect();
    (part, it.next().is_some())
}

fn more_note(id: i64, next: usize) -> String {
    format!("\n[… the rest of the page was left out: call read_reference_app with id {id} and offset {next} for more]")
}

/// A saved app named with `/like-app`, read from the library.
#[derive(Clone, Debug)]
pub struct RefApp {
    pub id: i64,
    pub title: String,
    pub prompt: String,
    pub html: String,
}

/// What the model gets after the user's text when the request names saved apps
/// with `/like-app` (empty without any).
pub fn context(apps: &[RefApp]) -> String {
    if apps.is_empty() {
        return String::new();
    }
    let budget = MAX_APP_CHARS.min(MAX_TOTAL_CHARS / apps.len());
    let attr = |s: &str| s.replace('"', "'").replace('<', "‹");
    let mut out = String::from(
        "\n\n(The user names these saved apps with /like-app. Do what they ask (usually a new app; a change to the app on screen when that is what they ask for), taking from these the functionality or look they mention, or what makes them what they are when they say nothing more. Never change these apps or open them.)",
    );
    for app in apps {
        let html = trim_html(&app.html);
        let (mut body, more) = slice(&html, 0, budget);
        if more {
            body.push_str(&more_note(app.id, budget));
        }
        let body = body.replace("</reference_app", "<\\/reference_app");
        out.push_str(&format!(
            "\n\n<reference_app id=\"{}\" title=\"{}\" request=\"{}\">\n{}\n</reference_app>",
            app.id,
            attr(&app.title),
            attr(&app.prompt),
            body.trim()
        ));
    }
    out
}

/// What `read_reference_app` answers: the page from `offset` on, trimmed like
/// the context.
pub fn read_part(id: i64, html: &str, offset: usize) -> String {
    let html = trim_html(html);
    let (mut part, more) = slice(&html, offset, PART_CHARS);
    if part.is_empty() {
        return format!(
            "The page has no more than {} characters.",
            html.chars().count()
        );
    }
    if more {
        part.push_str(&more_note(id, offset + PART_CHARS));
    }
    part
}

/// The connectors a page calls through `tinker.connector("id", …)`, so the
/// tools they bring are offered when a new app is built like it.
pub fn connectors_used(html: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (at, _) in html.match_indices("tinker.connector(") {
        let rest = html[at + "tinker.connector(".len()..].trim_start();
        let Some(q) = rest
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\'' | '`'))
        else {
            continue;
        };
        let id: String = rest[1..].chars().take_while(|c| *c != q).take(64).collect();
        if !id.is_empty() && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apps() -> Vec<Named<'static>> {
        vec![
            Named {
                id: 1,
                title: "Pomodoro Timer",
                prompt: "a pomodoro timer → add sounds",
            },
            Named {
                id: 2,
                title: "Recipe Box",
                prompt: "my recipes",
            },
            Named {
                id: 3,
                title: "Recipe Box",
                prompt: "recipes with photos",
            },
            Named {
                id: 4,
                title: "Budget",
                prompt: "a monthly budget with charts",
            },
        ]
    }

    #[test]
    fn a_name_finds_its_app() {
        let a = apps();
        assert_eq!(resolve("pomodo", &a), Match::One(1));
        assert_eq!(resolve("Pomodoro Timer", &a), Match::One(1));
        assert_eq!(resolve("timer", &a), Match::One(1));
        assert_eq!(
            resolve("monthly", &a),
            Match::One(4),
            "the first request counts too"
        );
        assert_eq!(resolve("recipe box", &a), Match::Several(vec![2, 3]));
        assert_eq!(resolve("chess", &a), Match::None);
        assert_eq!(resolve("  ", &a), Match::None);
    }

    #[test]
    fn the_title_wins_over_the_request() {
        let a = vec![
            Named {
                id: 1,
                title: "Notes",
                prompt: "a budget scratchpad",
            },
            Named {
                id: 2,
                title: "Budget",
                prompt: "money",
            },
        ];
        assert_eq!(resolve("budget", &a), Match::One(2));
    }

    #[test]
    fn pictures_and_fonts_are_left_out() {
        let blob = "QUJD".repeat(500);
        let html = format!("<img src=\"data:image/png;base64,{blob}\"><p>short words stay</p>");
        let t = trim_html(&html);
        assert!(t.contains("data:image/png;base64,[base64, 2000 characters left out]\">"));
        assert!(t.contains("<p>short words stay</p>"));
        assert_eq!(trim_html("<b>x</b>"), "<b>x</b>");
    }

    #[test]
    fn the_context_carries_the_apps_and_is_capped() {
        let small = RefApp {
            id: 7,
            title: "Pomodoro \"Timer\"".into(),
            prompt: "a timer".into(),
            html: "<p>hi</p></reference_app>".into(),
        };
        let c = context(std::slice::from_ref(&small));
        assert!(
            c.contains("<reference_app id=\"7\" title=\"Pomodoro 'Timer'\" request=\"a timer\">")
        );
        assert!(c.contains("<p>hi</p><\\/reference_app>\n</reference_app>"));
        assert!(context(&[]).is_empty());
        let big = RefApp {
            html: "a b ".repeat(40_000),
            ..small
        };
        let c = context(&[big.clone(), big.clone(), big.clone()]);
        assert!(
            c.contains("offset 40000 for more"),
            "three apps share the budget"
        );
        assert!(c.chars().count() < MAX_TOTAL_CHARS + 2000);
    }

    #[test]
    fn the_rest_of_a_page_can_be_read() {
        let html = "x ".repeat(PART_CHARS);
        assert!(read_part(3, &html, 0).ends_with(&format!("offset {PART_CHARS} for more]")));
        assert_eq!(read_part(3, &html, PART_CHARS).chars().count(), PART_CHARS);
        assert!(read_part(3, &html, 10 * PART_CHARS).starts_with("The page has no more"));
    }

    #[test]
    fn connectors_called_by_the_page_are_found() {
        let html = r#"tinker.connector("email", "list"); tinker.connector( 'sqlite', 'q'); tinker.connector("email","send"); tinker.connector(x)"#;
        assert_eq!(connectors_used(html), vec!["email", "sqlite"]);
    }
}
