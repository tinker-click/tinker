//! Saved-app files: a plain HTML document whose first line is a comment with
//! metadata, so the file also opens in any browser:
//!
//! `<!-- tenkts-app {"title":"Tic Tac Toe","prompt":"I want to play tic tac toe"} -->`

use serde::{Deserialize, Serialize};

const MARKER: &str = "<!-- tenkts-app ";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    pub title: String,
    #[serde(default)]
    pub prompt: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub saved: String,
}

/// Prepend the metadata comment to the app's HTML.
pub fn encode(meta: &Meta, html: &str) -> String {
    // "--" may not appear inside an HTML comment; escape it in the JSON strings.
    let json = serde_json::to_string(meta)
        .unwrap_or_default()
        .replace("--", "-\\u002d");
    format!("{MARKER}{json} -->\n{}", strip_header(html))
}

/// Split a file into its metadata (if it has our header) and the HTML.
pub fn decode(file: &str) -> (Option<Meta>, String) {
    let body = file.trim_start_matches('\u{feff}').trim_start();
    if let Some(rest) = body.strip_prefix(MARKER) {
        if let Some(end) = rest.find(" -->") {
            let meta = serde_json::from_str::<Meta>(&rest[..end]).ok();
            let html = rest[end + 4..].trim_start_matches(['\r', '\n']).to_string();
            return (meta, html);
        }
    }
    (None, body.to_string())
}

fn strip_header(html: &str) -> &str {
    let t = html.trim_start();
    match t
        .strip_prefix(MARKER)
        .and_then(|r| r.find(" -->").map(|e| &r[e + 4..]))
    {
        Some(rest) => rest.trim_start_matches(['\r', '\n']),
        None => html,
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// A text answer as a small, readable page.
pub fn text_page(title: &str, text: &str) -> String {
    format!(
        "<!doctype html>\n<html><head><title>{t}</title><style>\
         body{{display:block;max-width:720px;margin:0 auto;padding:48px 24px;font-size:18px;line-height:1.65}}\
         h1{{font-size:22px;font-weight:600}}\
         .text{{white-space:pre-wrap;font:inherit;margin:0}}\
         </style></head><body><h1>{t}</h1><pre class=\"text\">{body}</pre></body></html>\n",
        t = escape(title),
        body = escape(text),
    )
}

/// A plain page that links to a web page (for exports that open outside TenKts).
pub fn link_page(title: &str, url: &str) -> String {
    format!(
        "<!doctype html>\n<html><head><title>{t}</title></head><body>\
         <div style=\"text-align:center;display:flex;flex-direction:column;gap:12px;align-items:center\">\
         <div style=\"font-size:24px;font-weight:600\">{t}</div>\
         <a href=\"{u}\" style=\"color:var(--tk-accent);word-break:break-all\">{u}</a></div></body></html>\n",
        t = escape(title),
        u = escape(url),
    )
}

/// A launcher for a web page: opens it in the browser view, with a button as fallback.
pub fn url_page(title: &str, url: &str) -> String {
    // `</` must not appear inside <script>, or it could close the tag.
    let url_json = serde_json::to_string(url)
        .unwrap_or_else(|_| "\"\"".into())
        .replace("</", "<\\/");
    format!(
        "<!doctype html>\n<html><head><title>{t}</title><style>\
         .card{{text-align:center;display:flex;flex-direction:column;gap:12px;align-items:center}}\
         .host{{font-size:24px;font-weight:600}} .url{{color:var(--tk-muted);font-size:14px;word-break:break-all}}\
         button{{padding:10px 20px;border:0;border-radius:var(--tk-radius);background:var(--tk-accent);color:var(--tk-accent-fg);cursor:pointer}}\
         </style></head><body><div class=\"card\"><div class=\"host\">{t}</div><div class=\"url\">{u}</div>\
         <button id=\"open\">Open page</button></div><script>\
         const url = {url_json};\
         const go = () => tinker.browse(url).catch(() => {{}});\
         document.getElementById(\"open\").onclick = go; go();\
         </script></body></html>\n",
        t = escape(title),
        u = escape(url),
    )
}

/// The small app that stands for an open web page (the desktop's `/save-app` on the
/// browser view, the iOS browser's "Save as app"): its title is the page's host, and
/// its HTML the launcher from `url_page`. Returns `(title, html)`.
#[cfg(feature = "llm")]
pub fn web_page_app(url: &str) -> Result<(String, String), String> {
    let url = crate::web::normalize(url)?;
    let title = url
        .host_str()
        .unwrap_or("Web page")
        .trim_start_matches("www.")
        .to_string();
    let html = url_page(&title, url.as_str());
    Ok((title, html))
}

/// A safe default file name for a title.
pub fn file_name(title: &str) -> String {
    format!("{}.html", file_stem(title, "Tinker app"))
}

/// `title` made safe as a file name (letters, digits, spaces, - and _; at
/// most 60 characters), or `fallback` when nothing is left.
pub fn file_stem(title: &str, fallback: &str) -> String {
    let base: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let base: String = base.chars().take(60).collect();
    if base.is_empty() {
        fallback.to_string()
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_metadata_and_html() {
        let meta = Meta {
            title: "Tic Tac Toe".into(),
            prompt: "a -- tricky --> prompt".into(),
            saved: "2026-10-07".into(),
        };
        let html = "<!doctype html><html><body>x</body></html>";
        let file = encode(&meta, html);
        assert!(file.starts_with("<!-- tenkts-app {"));
        assert_eq!(
            file.matches("-->").count(),
            1,
            "metadata must not close the comment early"
        );
        let (m, h) = decode(&file);
        assert_eq!(m.unwrap(), meta);
        assert_eq!(h, html);
        // Re-saving doesn't stack headers.
        assert_eq!(encode(&meta, &file).matches(MARKER).count(), 1);
    }

    #[test]
    fn plain_html_has_no_metadata() {
        let (m, h) = decode("\u{feff}  <html><title>X</title></html>");
        assert!(m.is_none());
        assert_eq!(h, "<html><title>X</title></html>");
    }

    #[test]
    fn builds_pages_and_names() {
        assert!(text_page("Answer", "a < b").contains("a &lt; b"));
        let launcher = url_page("example.com", "https://example.com/?q=\"x\"</script>");
        assert!(launcher.contains("tinker.browse(url)"));
        assert_eq!(
            launcher.matches("</script>").count(),
            1,
            "URL must not close the script tag"
        );
        #[cfg(feature = "llm")]
        {
            let (title, html) = web_page_app("https://www.example.com/a?b=1").unwrap();
            assert_eq!(title, "example.com");
            assert!(html.contains("https://www.example.com/a?b=1"));
            assert!(web_page_app("file:///etc/passwd").is_err());
        }
        assert_eq!(file_name("Tic/Tac: Toe?"), "Tic Tac Toe.html");
        assert_eq!(file_name("***"), "Tinker app.html");
    }
}
