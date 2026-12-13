//! Generated UIs are served from the `widget://` scheme with a strict CSP and
//! rendered in a sandboxed iframe (no network, no IPC), each page on a host of
//! its own (`widget://<id>.localhost/<id>`), so each app is its own origin.

use crate::state::{AppState, TaskId};
use std::{collections::VecDeque, sync::Mutex};
use tauri::{
    http::{header, Request, Response, StatusCode},
    Manager, Runtime, UriSchemeContext, UriSchemeResponder,
};

const RUNTIME_JS: &str = include_str!("widget_runtime.js");
const RUNTIME_CSS: &str = include_str!("widget_runtime.css");
/// Ready-made classes (`tk-*`) and helpers (`window.tk`) that generated apps
/// can use instead of rewriting the same boilerplate every time.
const KIT_JS: &str = include_str!("widget_kit.js");
const KIT_CSS: &str = include_str!("widget_kit.css");
/// Draws OpenUI apps (`tinker_core::openui`); built by `tools/openui`. Only
/// pages that carry an openui-lang program get it.
const OPENUI_JS: &str = include_str!("openui_renderer.js");
/// Renders kept per task (older ones can no longer be saved or reloaded).
const KEEP: usize = 16;

/// Where widget pages load the OpenUI renderer from: one script the webview
/// caches, not a copy in every page. The query names the build, so a new one
/// is never taken from the cache.
const OPENUI_PATH: &str = "_openui.js";

/// The SoundFont synthesizer behind `tk.synth` (`vendor/spessasynth`): the
/// page's half and the audio worklet's. A page loads them, and the current
/// font, only when it first makes a sound.
const SYNTH_JS: &str = include_str!("../vendor/spessasynth/synth.js");
const SYNTH_WORKLET_JS: &str = include_str!("../vendor/spessasynth/synth_worklet.js");
const SYNTH_PATH: &str = "_synth.js";
const SYNTH_WORKLET_PATH: &str = "_synth_worklet.js";
/// Fonts are served at `/_soundfont/<id>?v=<version>` (`soundfonts.rs`), the
/// one path widgets may fetch from.
pub const SOUNDFONT_PATH: &str = "_soundfont/";

/// Scripts and styles may come inline or from a few well-known CDNs (and the
/// widget scheme itself, for the OpenUI renderer). All other network access is
/// blocked; widgets use `tinker.fetch` (approved by the user). The one thing a
/// widget may fetch itself is the SoundFont, from its own origin (`{HOST}` is
/// the page's host, see `csp`).
const CSP: &str = "default-src 'none'; \
    script-src 'unsafe-inline' 'unsafe-eval' blob: 'self' widget: https://cdn.jsdelivr.net https://cdnjs.cloudflare.com https://unpkg.com https://esm.sh; \
    style-src 'unsafe-inline' https://cdn.jsdelivr.net https://cdnjs.cloudflare.com https://unpkg.com https://fonts.googleapis.com; \
    font-src data: https://fonts.gstatic.com https://cdn.jsdelivr.net https://cdnjs.cloudflare.com; \
    img-src data: blob:; media-src data: blob:; worker-src blob:; \
    connect-src widget://{HOST}/_soundfont/ http://widget.{HOST}/_soundfont/ https://widget.{HOST}/_soundfont/; \
    form-action 'none'; base-uri 'none'";

/// The policy for a page served on `host` (`<id>.localhost`).
fn csp(host: &str) -> String {
    CSP.replace("{HOST}", host)
}

/// The host a page is served on: its own (`<id>.localhost`), so that every app
/// is an origin of its own and cannot reach into another app's frame or storage
/// (`ui/js/core/widget-src.js` builds the address).
fn page_host(id: &str) -> String {
    format!("{id}.localhost")
}

/// For a page printed to PDF (see `pdf.rs`): the same sources, but no scripts at
/// all, since the page is a snapshot of the app as it looked.
pub const PRINT_CSP: &str = "default-src 'none'; script-src 'none'; \
    style-src 'unsafe-inline' https://cdn.jsdelivr.net https://cdnjs.cloudflare.com https://unpkg.com https://fonts.googleapis.com; \
    font-src data: https://fonts.gstatic.com https://cdn.jsdelivr.net https://cdnjs.cloudflare.com; \
    img-src data:; media-src data:; connect-src 'none'; form-action 'none'; base-uri 'none'";

#[derive(Default)]
pub struct Widgets {
    items: Mutex<VecDeque<(String, TaskId, String)>>,
    /// The one page the history's Try shows: kept apart, so trying versions
    /// never pushes a task's own renders out of `items`.
    preview: Mutex<Option<(String, String)>>,
}

impl Widgets {
    pub fn insert(&self, task: TaskId, html: String) -> String {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let mut items = self.items.lock().unwrap();
        items.push_back((id.clone(), task, html));
        if items.iter().filter(|(_, t, _)| *t == task).count() > KEEP {
            if let Some(i) = items.iter().position(|(_, t, _)| *t == task) {
                items.remove(i);
            }
        }
        id
    }

    /// Serve `html` as the preview page, in place of the one before it.
    pub fn insert_preview(&self, html: String) -> String {
        let id = uuid::Uuid::new_v4().simple().to_string();
        *self.preview.lock().unwrap() = Some((id.clone(), html));
        id
    }

    pub fn get(&self, id: &str) -> Option<String> {
        if let Some((_, h)) = self
            .preview
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(i, _)| i == id)
        {
            return Some(h.clone());
        }
        self.items
            .lock()
            .unwrap()
            .iter()
            .find(|(i, _, _)| i == id)
            .map(|(_, _, h)| h.clone())
    }

    pub fn clear_task(&self, task: TaskId) {
        self.items.lock().unwrap().retain(|(_, t, _)| *t != task);
    }
}

/// The widget scheme. A SoundFont is read off the disk on a thread of its own
/// (it can be hundreds of megabytes); everything else answers at once.
pub fn protocol<R: Runtime>(
    ctx: UriSchemeContext<'_, R>,
    req: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let path = req.uri().path().trim_start_matches('/');
    if let Some(id) = path.strip_prefix(SOUNDFONT_PATH) {
        let id = id.to_string();
        std::thread::spawn(move || responder.respond(soundfont(&id)));
        return;
    }
    responder.respond(page(ctx, req));
}

fn script(js: &str) -> Response<Vec<u8>> {
    Response::builder()
        .header(header::CONTENT_TYPE, "text/javascript; charset=utf-8")
        .header(header::CACHE_CONTROL, "public, max-age=31536000, immutable")
        .header("X-Content-Type-Options", "nosniff")
        .body(js.as_bytes().to_vec())
        .unwrap()
}

/// A font by id. The URL carries the file's version, so it may be cached for good.
fn soundfont(id: &str) -> Response<Vec<u8>> {
    match crate::soundfonts::bytes(id) {
        Some(bytes) => Response::builder()
            .header(header::CONTENT_TYPE, "application/octet-stream")
            .header(header::CACHE_CONTROL, "public, max-age=31536000, immutable")
            .header("X-Content-Type-Options", "nosniff")
            .body(bytes)
            .unwrap(),
        None => not_found(),
    }
}

fn not_found() -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header(header::CONTENT_TYPE, "text/plain")
        .body(b"not found".to_vec())
        .unwrap()
}

/// Where `tk.synth` loads the synthesizer from: the page script and the audio worklet.
pub fn synth_urls() -> (String, String) {
    static URLS: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();
    URLS.get_or_init(|| {
        (
            format!("/{SYNTH_PATH}?v={}", build_of(SYNTH_JS)),
            format!("/{SYNTH_WORKLET_PATH}?v={}", build_of(SYNTH_WORKLET_JS)),
        )
    })
    .clone()
}

fn page<R: Runtime>(ctx: UriSchemeContext<'_, R>, req: Request<Vec<u8>>) -> Response<Vec<u8>> {
    let id = req.uri().path().trim_start_matches('/');
    let id = percent_encoding::percent_decode_str(id).decode_utf8_lossy();
    match &*id {
        OPENUI_PATH => return script(OPENUI_JS),
        SYNTH_PATH => return script(SYNTH_JS),
        SYNTH_WORKLET_PATH => return script(SYNTH_WORKLET_JS),
        _ => {}
    }
    // A page only on its own host: never on the shared `localhost`, nor on another app's.
    let host = page_host(&id);
    if req.uri().host() != Some(host.as_str()) {
        return not_found();
    }
    let state = ctx.app_handle().try_state::<AppState>();
    let Some(state) = state else {
        return not_found();
    };
    match state.widgets.get(&id) {
        Some(html) => {
            // Placeholders the model wrote into the app show their real values on screen.
            let body = match crate::privacy::reveal_script(&state, &html) {
                Some(reveal) => inject_with(&html, &reveal),
                None => inject(&html),
            };
            Response::builder()
                .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
                .header(header::CONTENT_SECURITY_POLICY, csp(&host))
                .header(header::CACHE_CONTROL, "no-store")
                .header("X-Content-Type-Options", "nosniff")
                .body(body.into_bytes())
                .unwrap()
        }
        None => not_found(),
    }
}

/// Insert the runtime (theme tokens + `window.tinker` bridge) at the top of
/// `<head>` so the document's own styles and scripts can build on it.
pub fn inject(html: &str) -> String {
    inject_with(html, "")
}

/// `inject`, with `extra` (inline scripts) after the runtime.
fn inject_with(html: &str, extra: &str) -> String {
    let prelude = format!(
        "<meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <style>{RUNTIME_CSS}{KIT_CSS}</style><script>{RUNTIME_JS}</script><script>{KIT_JS}</script>{extra}{}",
        if tinker_core::openui::is_openui(html) {
            format!("<script src=\"/{OPENUI_PATH}?v={}\"></script>", openui_build())
        } else {
            String::new()
        }
    );
    inject_prelude(html, &prelude)
}

/// A short name for this build of the renderer (a hash of its text).
fn openui_build() -> &'static str {
    static BUILD: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    BUILD.get_or_init(|| build_of(OPENUI_JS))
}

/// A short name for a build of a script (a hash of its text).
fn build_of(js: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    js.hash(&mut h);
    format!("{:016x}", h.finish())
}

/// A page that stands on its own in any browser: the theme tokens and a
/// background, but no `window.tinker` bridge. An OpenUI app carries its
/// renderer inline.
pub fn standalone(html: &str) -> String {
    let prelude = format!(
        "<meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <style>{RUNTIME_CSS}{KIT_CSS}\nhtml{{background:var(--tk-bg)}}</style>{}<script>{KIT_JS}</script>{}",
        standalone_soundfont(html),
        openui(html)
    );
    inject_prelude(html, &prelude)
}

/// For a saved page that plays instruments: the built-in SoundFont inline, so
/// `tk.synth` works without TenKts (the synthesizer comes from a CDN).
fn standalone_soundfont(html: &str) -> String {
    use base64::Engine;
    if !html.contains("tk.synth") {
        return String::new();
    }
    let font = crate::soundfonts::builtin();
    let info = serde_json::json!({
        "url": format!(
            "data:application/octet-stream;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(crate::soundfonts::BUILTIN)
        ),
        "name": font.name,
        "author": font.author,
        "license": font.license,
        "license_url": font.license_url,
        "homepage": font.homepage,
    });
    format!("<script>window.__tkSoundfont={info}</script>")
}

/// The OpenUI renderer, for a page that is an OpenUI app.
fn openui(html: &str) -> String {
    if tinker_core::openui::is_openui(html) {
        format!("<script>{OPENUI_JS}</script>")
    } else {
        String::new()
    }
}

/// A page ready to print to PDF: no scripts, backgrounds kept, and a page that
/// only scrolls inside a full-height box grows so every part of it is printed.
pub fn printable(html: &str) -> String {
    let prelude = format!(
        "<meta http-equiv=\"Content-Security-Policy\" content=\"{PRINT_CSP}\">\
         <style>@page{{margin:10mm}}html{{-webkit-print-color-adjust:exact;print-color-adjust:exact}}\
         @media print{{html,body{{height:auto!important;min-height:0!important;overflow:visible!important}}}}</style>"
    );
    inject_prelude(html, &prelude)
}

fn inject_prelude(html: &str, prelude: &str) -> String {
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
    use super::*;

    #[test]
    fn injects_into_head() {
        let out =
            inject("<!DOCTYPE html><html><HEAD><title>x</title></HEAD><body>hi</body></html>");
        let head = out.find("<HEAD>").unwrap();
        assert!(out.find("__tenkts").unwrap() > head);
        assert!(out.find("<title>").unwrap() > out.find("__tenkts").unwrap());
        assert!(!out.starts_with("<!doctype html><!DOCTYPE"));
    }

    #[test]
    fn includes_the_kit_after_the_runtime() {
        for out in [inject("<div>hi</div>"), standalone("<div>hi</div>")] {
            assert!(out.contains(".tk-btn"));
            assert!(out.contains("window, \"tk\"") || out.contains("window,\"tk\""));
        }
        let out = inject("<div>hi</div>");
        assert!(out.find("__tenkts").unwrap() < out.find("\"tk\"").unwrap());
    }

    #[test]
    fn adds_the_openui_renderer_to_openui_apps_only() {
        let app = tinker_core::openui::wrap("Notes", "root = Stack([])");
        // In the app the renderer is one cached script; a saved page carries it.
        let served = inject(&app);
        let tag = format!("<script src=\"/{OPENUI_PATH}?v=");
        let renderer = served.find(&tag).unwrap();
        assert!(!served.contains(OPENUI_JS));
        let saved = standalone(&app);
        // The renderer comes before the program it reads at load.
        assert!(renderer < served.find("text/openui").unwrap());
        assert!(saved.find(OPENUI_JS).unwrap() < saved.find("text/openui").unwrap());
        assert!(!inject("<div>hi</div>").contains(OPENUI_PATH));
        assert!(!standalone("<div>hi</div>").contains(OPENUI_JS));
    }

    #[test]
    fn wraps_fragments() {
        let out = inject("<div>hi</div>");
        assert!(out.starts_with("<!doctype html><html><head>"));
        assert!(out.ends_with("<body><div>hi</div></body></html>"));
    }

    #[test]
    fn keeps_a_bounded_history() {
        let w = Widgets::default();
        let first = w.insert(1, "a".into());
        let other = w.insert(2, "c".into());
        for _ in 0..KEEP {
            w.insert(1, "b".into());
        }
        assert!(w.get(&first).is_none());
        assert!(w.get(&other).is_some());
        w.clear_task(2);
        assert!(w.get(&other).is_none());
    }

    #[test]
    fn previews_replace_each_other_and_leave_renders_alone() {
        let w = Widgets::default();
        let kept = w.insert(1, "app".into());
        let first = w.insert_preview("v1".into());
        for _ in 0..KEEP {
            w.insert_preview("v2".into());
        }
        let last = w.insert_preview("v3".into());
        assert!(w.get(&first).is_none());
        assert_eq!(w.get(&last).as_deref(), Some("v3"));
        assert_eq!(w.get(&kept).as_deref(), Some("app"));
    }

    #[test]
    fn serves_soundfonts_and_nothing_beside_them() {
        let ok = soundfont(crate::soundfonts::BUILTIN_ID);
        assert_eq!(ok.status(), StatusCode::OK);
        assert_eq!(ok.body(), crate::soundfonts::BUILTIN);
        assert!(ok.headers()[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("immutable"));
        for bad in ["../library.sqlite", "added-nothere", ""] {
            assert_eq!(soundfont(bad).status(), StatusCode::NOT_FOUND, "{bad}");
        }
        // Widgets may fetch the fonts, from their own origin, and nothing else.
        let policy = csp(&page_host("abc"));
        let connect = policy
            .split(';')
            .find(|d| d.trim().starts_with("connect-src"))
            .unwrap();
        assert!(connect
            .split_whitespace()
            .skip(1)
            .all(|s| s.ends_with(SOUNDFONT_PATH) && s.contains("abc.localhost/")));
        let (synth, worklet) = synth_urls();
        assert!(synth.starts_with("/_synth.js?v=") && worklet.starts_with("/_synth_worklet.js?v="));
    }

    #[test]
    fn a_saved_page_that_plays_carries_the_builtin_font() {
        let app = "<button onclick=\"tk.synth.play(0, 'C4')\">C</button>";
        let saved = standalone(app);
        let at = saved.find("window.__tkSoundfont=").unwrap();
        assert!(
            at < saved
                .find("window, \"tk\"")
                .or(saved.find("window,\"tk\""))
                .unwrap()
        );
        assert!(saved.contains("data:application/octet-stream;base64,"));
        assert!(!standalone("<div>hi</div>").contains("__tkSoundfont="));
        // In the app the font comes from the widget scheme instead.
        assert!(!inject(app).contains("__tkSoundfont="));
    }
}
