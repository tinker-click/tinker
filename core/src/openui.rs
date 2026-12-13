//! OpenUI apps: interfaces written in openui-lang (`render_openui`) instead of
//! HTML. An OpenUI app is kept as an ordinary HTML document that carries the
//! program in `<script type="text/openui" id="openui-src">`, so the library,
//! versions, export and publishing handle it like any other app; the widget
//! runtime adds the renderer (`src-tauri/src/openui_renderer.js`, built by
//! `tools/openui`) to such pages.

/// The tool that shows an OpenUI app (`tools::openui_spec`).
pub const RENDER_OPENUI: &str = "render_openui";

const OPEN: &str = "<script type=\"text/openui\" id=\"openui-src\">";
const CLOSE: &str = "</script>";

/// The HTML document that carries `code`. `</script` in the program is
/// escaped so it cannot end the block; the renderer undoes it.
pub fn wrap(title: &str, code: &str) -> String {
    let title = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let code = escape_close(code.trim());
    format!(
        "<!doctype html>\n<html><head><title>{title}</title></head>\n<body>\n{OPEN}\n{code}\n{CLOSE}\n</body></html>\n"
    )
}

/// The page that shows an OpenUI app while its program streams in: empty,
/// marked so the renderer waits for the program (`openui-stream` messages
/// from the host page) and runs nothing until the finished app replaces it.
pub fn stream_page(title: &str) -> String {
    wrap(title, "").replacen("<head>", "<head><meta name=\"openui-stream\">", 1)
}

/// Whether this HTML document is an OpenUI app.
pub fn is_openui(html: &str) -> bool {
    html.contains(OPEN)
}

/// The openui-lang program of an OpenUI app, or `None` for an HTML app.
pub fn extract(html: &str) -> Option<String> {
    let start = html.find(OPEN)? + OPEN.len();
    let end = start + html[start..].find(CLOSE)?;
    Some(unescape_close(html[start..end].trim()))
}

/// The whole program for a `render_openui` call: `code` itself, or with
/// `patch` appended to the program on screen. Statements are merged by name
/// and a later one replaces an earlier one, so appending is merging.
pub fn program(code: &str, patch: bool, current: Option<&str>) -> Result<String, String> {
    let code = code.trim();
    if code.is_empty() {
        return Err("Missing `code`.".into());
    }
    if !patch {
        return Ok(code.to_string());
    }
    match current {
        Some(base) => Ok(format!("{}\n{code}", base.trim_end())),
        None => Err(
            "There is no OpenUI app on screen to patch. Send the whole program with `patch: false`."
                .into(),
        ),
    }
}

/// The arguments of a `render_openui` call while it streams in.
#[derive(Debug, Default, PartialEq)]
pub struct Partial {
    pub title: String,
    pub code: String,
    pub patch: bool,
}

/// Read the arguments of a `render_openui` call from the JSON received so far,
/// which usually stops inside the `code` string: what has arrived of each
/// value is kept.
pub fn partial(json: &str) -> Partial {
    let mut out = Partial::default();
    for (key, value) in partial_fields(json) {
        match (key.as_str(), value) {
            ("title", Field::Str(s)) => out.title = s,
            ("code", Field::Str(s)) => out.code = s,
            ("patch", Field::Raw(r)) => out.patch = r == "true",
            _ => {}
        }
    }
    out
}

enum Field {
    Str(String),
    Raw(String),
}

/// The top-level fields of a JSON object that may be cut off anywhere.
fn partial_fields(json: &str) -> Vec<(String, Field)> {
    let mut out = Vec::new();
    let mut it = json.chars().peekable();
    let skip_ws = |it: &mut std::iter::Peekable<std::str::Chars>| {
        while it.peek().is_some_and(|c| c.is_whitespace() || *c == ',') {
            it.next();
        }
    };
    if it.find(|c| *c == '{').is_none() {
        return out;
    }
    loop {
        skip_ws(&mut it);
        if it.next() != Some('"') {
            return out;
        }
        let Some(key) = read_string(&mut it).filter(|(_, closed)| *closed) else {
            return out;
        };
        skip_ws(&mut it);
        if it.next() != Some(':') {
            return out;
        }
        skip_ws(&mut it);
        match it.peek() {
            Some('"') => {
                it.next();
                let Some((value, closed)) = read_string(&mut it) else {
                    return out;
                };
                out.push((key.0, Field::Str(value)));
                if !closed {
                    return out;
                }
            }
            Some(_) => {
                // A number, boolean or null (nested values are not needed here).
                let mut raw = String::new();
                while let Some(c) = it.peek().copied().filter(|c| !matches!(c, ',' | '}')) {
                    raw.push(c);
                    it.next();
                }
                out.push((key.0, Field::Raw(raw.trim().to_string())));
            }
            None => return out,
        }
    }
}

/// A JSON string after its opening quote: (text so far, whether it closed).
/// An escape cut off at the end is left out.
fn read_string(it: &mut std::iter::Peekable<std::str::Chars>) -> Option<(String, bool)> {
    let mut s = String::new();
    while let Some(c) = it.next() {
        match c {
            '"' => return Some((s, true)),
            '\\' => match it.next() {
                Some('n') => s.push('\n'),
                Some('t') => s.push('\t'),
                Some('r') => s.push('\r'),
                Some('b') => s.push('\u{8}'),
                Some('f') => s.push('\u{c}'),
                Some('u') => {
                    let hex: String = it.by_ref().take(4).collect();
                    if hex.len() < 4 {
                        return Some((s, false));
                    }
                    let Ok(code) = u32::from_str_radix(&hex, 16) else {
                        return None;
                    };
                    // A surrogate pair is two escapes.
                    if (0xD800..0xDC00).contains(&code) {
                        let rest: String = it.by_ref().take(6).collect();
                        let low = rest
                            .strip_prefix("\\u")
                            .and_then(|h| u32::from_str_radix(h, 16).ok());
                        match low {
                            Some(low) if rest.len() == 6 => s.extend(char::from_u32(
                                0x10000 + ((code - 0xD800) << 10) + (low.wrapping_sub(0xDC00)),
                            )),
                            _ => return Some((s, false)),
                        }
                    } else {
                        s.extend(char::from_u32(code));
                    }
                }
                Some(other) => s.push(other),
                None => return Some((s, false)),
            },
            c => s.push(c),
        }
    }
    Some((s, false))
}

fn escape_close(code: &str) -> String {
    replace_ci(code, "</script", "<\\/script")
}

fn unescape_close(code: &str) -> String {
    replace_ci(code, "<\\/script", "</script")
}

/// Replace `from` (ASCII, matched without regard to case) with `to`.
fn replace_ci(text: &str, from: &str, to: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (at, _) in lower.match_indices(from) {
        out.push_str(&text[last..at]);
        out.push_str(to);
        last = at + from.len();
    }
    out.push_str(&text[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: &str = "root = Stack([t])\nt = TextContent(\"a </script> b\")";

    #[test]
    fn wraps_and_extracts_a_program() {
        let html = wrap("Notes & <todo>", APP);
        assert!(is_openui(&html));
        assert!(html.contains("<title>Notes &amp; &lt;todo&gt;</title>"));
        // The block is closed only by its own </script>.
        assert_eq!(html.matches("</script>").count(), 1);
        assert_eq!(extract(&html).as_deref(), Some(APP));
    }

    #[test]
    fn html_apps_are_not_openui() {
        assert!(!is_openui("<html><body><script>1</script></body></html>"));
        assert_eq!(extract("<div>hi</div>"), None);
    }

    #[test]
    fn reads_arguments_that_are_still_arriving() {
        let full = r#"{"title": "Todo \"list\"", "patch": true, "code": "root = Stack([a])\na = TextContent(\"é ✓\")"}"#;
        let p = partial(full);
        assert_eq!(p.title, "Todo \"list\"");
        assert!(p.patch);
        assert_eq!(p.code, "root = Stack([a])\na = TextContent(\"é ✓\")");
        // Cut off anywhere, the arguments read as far as they arrived.
        for end in 0..full.len() {
            if full.is_char_boundary(end) {
                let p = partial(&full[..end]);
                assert!(full.contains(&p.code.replace('\n', "\\n").replace('"', "\\\"")));
            }
        }
        let cut = partial(r#"{"title":"T","code":"root = Stack([a])\na = Text"#);
        assert_eq!(cut.code, "root = Stack([a])\na = Text");
        assert_eq!(partial(r#"{"code":"x\"#).code, "x");
        assert_eq!(partial(r#"{"code":"😀é"}"#).code, "😀é");
        assert_eq!(partial(""), Partial::default());
    }

    #[test]
    fn patches_append_to_the_program_on_screen() {
        assert_eq!(program(" x = 1 ", false, Some("y = 2")).unwrap(), "x = 1");
        assert_eq!(
            program("b = 2", true, Some("root = Stack([b])\n")).unwrap(),
            "root = Stack([b])\nb = 2"
        );
        assert!(program("b = 2", true, None).is_err());
        assert!(program("  ", false, None).is_err());
    }
}
