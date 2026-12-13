//! Serving a generated app to the browser. The desktop does this with the `widget://`
//! scheme (`src-tauri/src/widgets.rs`); here it is plain HTTP, one app per host
//! (`<id>.widget.<host>`), which `*.localhost` gives us with no DNS and no certificate.
//! So every app is its own origin, as on the desktop.
//!
//! The runtime is the desktop's, read straight out of `src-tauri/src/` at build time
//! rather than moved into a crate both can share: the demo should not reshape the desktop
//! app. If these files move, this breaks loudly at compile time.

use super::Web;
use axum::{
    http::{header, StatusCode},
    response::{IntoResponse, Response},
};

const RUNTIME_JS: &str = include_str!("../../../src-tauri/src/widget_runtime.js");
const RUNTIME_CSS: &str = include_str!("../../../src-tauri/src/widget_runtime.css");
const KIT_JS: &str = include_str!("../../../src-tauri/src/widget_kit.js");
const KIT_CSS: &str = include_str!("../../../src-tauri/src/widget_kit.css");

/// The desktop's policy for a generated page, without the SoundFont (the demo has none, so
/// `connect-src` is closed altogether). Scripts may come inline or from the same few CDNs,
/// and nothing else reaches the network: an app that wants to fetch calls `tinker.fetch`,
/// which the demo does not answer.
const CSP: &str = "default-src 'none'; \
    script-src 'unsafe-inline' 'unsafe-eval' blob: 'self' https://cdn.jsdelivr.net https://cdnjs.cloudflare.com https://unpkg.com https://esm.sh; \
    style-src 'unsafe-inline' https://cdn.jsdelivr.net https://cdnjs.cloudflare.com https://unpkg.com https://fonts.googleapis.com; \
    font-src data: https://fonts.gstatic.com https://cdn.jsdelivr.net https://cdnjs.cloudflare.com; \
    img-src data: blob:; media-src data: blob:; worker-src blob:; \
    connect-src 'none'; form-action 'none'; base-uri 'none'";

/// The part of a host that names an app: `<id>.<app_host>` where `TENKTS_WEB_APP_HOST`
/// names one, else `<id>.widget.<anything>`. Port and all. None for the host page's own
/// address, which is how a request for the page itself is told from a request for an app.
pub(super) fn id_of_host<'a>(host: &'a str, app_host: Option<&str>) -> Option<&'a str> {
    let host = host.split(':').next().unwrap_or_default();
    let id = match app_host {
        Some(under) => host.strip_suffix(&format!(".{under}"))?,
        None => &host[..host.find(".widget.")?],
    };
    // Ids are made by `uuid::Uuid::simple`, as on the desktop.
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric())).then_some(id)
}

/// One generated app's page, with the runtime put in front of it.
pub(super) fn page(web: &Web, id: &str) -> Response {
    let html = web
        .widgets
        .lock()
        .unwrap()
        .iter()
        .find(|(kept, _)| kept == id)
        .map(|(_, html)| html.clone());
    match html {
        Some(html) => Response::builder()
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .header(header::CONTENT_SECURITY_POLICY, CSP)
            .header(header::CACHE_CONTROL, "no-store")
            .header("X-Content-Type-Options", "nosniff")
            .body(axum::body::Body::from(inject(&html)))
            .unwrap(),
        None => (StatusCode::NOT_FOUND, "no such app").into_response(),
    }
}

/// Keep a page under a fresh id and answer with it, as `Widgets::insert` does. The oldest
/// goes when there are too many: a page that has left the screen is only reachable by an id
/// nobody has any more.
pub(super) fn insert(web: &Web, html: String) -> String {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let mut kept = web.widgets.lock().unwrap();
    kept.push_back((id.clone(), html));
    while kept.len() > super::KEEP_PAGES {
        kept.pop_front();
    }
    id
}

/// The runtime (theme tokens and the `window.tinker` bridge) at the top of `<head>`, so the
/// app's own styles and scripts can build on it. The desktop's `inject`, without the
/// OpenUI renderer and the synthesizer, which the demo leaves out.
fn inject(html: &str) -> String {
    let prelude = format!(
        "<meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <style>{RUNTIME_CSS}{KIT_CSS}</style><script>{RUNTIME_JS}</script><script>{KIT_JS}</script>"
    );
    // ASCII lowercasing keeps byte offsets identical.
    let lower = html.to_ascii_lowercase();
    let doctype = if lower.trim_start().starts_with("<!doctype") {
        ""
    } else {
        "<!doctype html>"
    };
    for tag in ["<head", "<html"] {
        if let Some(start) = lower.find(tag) {
            if let Some(rel) = lower[start..].find('>') {
                let at = start + rel + 1;
                let (before, after) = html.split_at(at);
                return if tag == "<head" {
                    format!("{doctype}{before}{prelude}{after}")
                } else {
                    format!("{doctype}{before}<head>{prelude}</head>{after}")
                };
            }
        }
    }
    format!("<!doctype html><html><head>{prelude}</head><body>{html}</body></html>")
}

#[cfg(test)]
mod tests {
    use super::id_of_host;

    #[test]
    fn an_app_is_told_from_the_page_by_its_host() {
        // Without TENKTS_WEB_APP_HOST: `<id>.widget.<anything>`.
        assert_eq!(
            id_of_host("abc123.widget.localhost:8799", None),
            Some("abc123")
        );
        assert_eq!(
            id_of_host("abc123.widget.demo.tinker.click", None),
            Some("abc123")
        );
        assert_eq!(id_of_host("demo.tinker.click", None), None);
        assert_eq!(id_of_host("widget.localhost", None), None);

        // With one: `<id>.<that host>`, and nothing else.
        let under = Some("apps.example.com");
        assert_eq!(
            id_of_host("abc123.apps.example.com:8799", under),
            Some("abc123")
        );
        assert_eq!(id_of_host("apps.example.com", under), None);
        assert_eq!(id_of_host("abc123.widget.apps.example.com", under), None);
        assert_eq!(id_of_host("abc123.elsewhere.example.com", under), None);
        // An id is the hex uuid the pages are kept under, nothing else.
        assert_eq!(id_of_host("not-an-id.apps.example.com", under), None);
    }
}
