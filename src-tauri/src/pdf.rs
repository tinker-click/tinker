//! Printing a page to a PDF file (/export-to-pdf, the model's `export_pdf`) and
//! taking a picture of it as a PNG (the model's `export_png`). The page loads
//! in a hidden window, which prints or photographs itself and closes. On
//! Windows WebView2 writes the PDF directly; elsewhere the window shows and
//! opens the system print dialog, where "Save as PDF" is one of the choices,
//! and there are no PNGs.

use crate::state::{AppState, TaskId};
use serde_json::{json, Value};
#[cfg(windows)]
use std::sync::Arc;
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex,
    },
    time::Duration,
};
use tauri::{
    webview::{NewWindowResponse, PageLoadEvent},
    AppHandle, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};
use tokio::sync::oneshot;

const LABEL: &str = "pdf-export";
/// After the page has loaded, time for web fonts and images to settle.
const SETTLE: Duration = Duration::from_millis(600);
#[cfg(windows)]
const TIMEOUT: Duration = Duration::from_secs(60);
/// The window's size: wide enough that apps lay out as on a desktop screen.
const WIDTH: f64 = 1280.0;
const HEIGHT: f64 = 900.0;

/// What to print.
pub enum Source {
    /// A whole page (see `widgets::printable`).
    Html(String),
    /// A web page, printed as the site serves it.
    Url(Url),
}

#[cfg(windows)]
type Done<T = ()> = Arc<Mutex<Option<oneshot::Sender<Result<T, String>>>>>;

#[cfg(windows)]
fn finish<T>(done: &Done<T>, result: Result<T, String>) {
    if let Some(tx) = done.lock().unwrap().take() {
        let _ = tx.send(result);
    }
}

/// The page written to a temporary file, so a big one (pictures of charts)
/// need not fit in a data: URL.
fn temp_page(html: &str) -> Result<(Url, PathBuf), String> {
    let file =
        std::env::temp_dir().join(format!("tinker-pdf-{}.html", uuid::Uuid::new_v4().simple()));
    std::fs::write(&file, html).map_err(|e| format!("Could not prepare the PDF: {e}"))?;
    let url = Url::from_file_path(&file).map_err(|_| "Could not prepare the PDF.".to_string())?;
    Ok((url, file))
}

fn window(
    app: &AppHandle,
    url: Url,
    title: &str,
    (width, height): (f64, f64),
    on_loaded: impl Fn(WebviewWindow) + Send + Sync + 'static,
) -> Result<WebviewWindow, String> {
    if let Some(old) = app.get_webview_window(LABEL) {
        let _ = old.destroy();
    }
    let loaded = AtomicBool::new(false);
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External(url))
        .title(title)
        .inner_size(width, height)
        .visible(false)
        // The page and the files it loads; never another kind of address.
        .on_navigation(|url| matches!(url.scheme(), "file" | "http" | "https" | "about" | "data"))
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_page_load(move |w, payload| {
            if matches!(payload.event(), PageLoadEvent::Finished)
                && !loaded.swap(true, Ordering::SeqCst)
            {
                on_loaded(w);
            }
        })
        .build()
        .map_err(|e| format!("Could not prepare the PDF: {e}"))
}

/// Print `source` to the PDF file `out`, on landscape or portrait pages.
/// Returns false when no file was written here and the system print dialog
/// was opened instead (not on Windows).
pub async fn print(
    app: &AppHandle,
    source: Source,
    title: &str,
    out: &Path,
    landscape: bool,
) -> Result<bool, String> {
    let (url, temp) = match source {
        Source::Html(html) => {
            let (url, file) = temp_page(&html)?;
            (url, Some(file))
        }
        Source::Url(url) => (url, None),
    };
    let result = run(app, url, title, out, landscape, temp.clone()).await;
    if cfg!(windows) {
        if let Some(file) = temp {
            let _ = std::fs::remove_file(file);
        }
    }
    result
}

#[cfg(windows)]
async fn run(
    app: &AppHandle,
    url: Url,
    title: &str,
    out: &Path,
    landscape: bool,
    _temp: Option<PathBuf>,
) -> Result<bool, String> {
    let (tx, rx) = oneshot::channel();
    let done: Done = Arc::new(Mutex::new(Some(tx)));
    let out = out.to_owned();
    let on_loaded = {
        let done = done.clone();
        move |w: WebviewWindow| {
            let done = done.clone();
            let out = out.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(SETTLE).await;
                print_to_pdf(&w, out, landscape, done);
            });
        }
    };
    let w = window(app, url, title, (WIDTH, HEIGHT), on_loaded)?;
    let result = tokio::time::timeout(TIMEOUT, rx).await;
    let _ = w.destroy();
    match result {
        Ok(Ok(r)) => r.map(|()| true),
        Ok(Err(_)) => Err("The PDF could not be made.".into()),
        Err(_) => Err("Making the PDF took too long.".into()),
    }
}

#[cfg(windows)]
fn print_to_pdf(w: &WebviewWindow, out: PathBuf, landscape: bool, done: Done) {
    let inner = done.clone();
    let asked = w.with_webview(move |pw| {
        // SAFETY: WebView2 calls, made on the main thread where wry runs the webview.
        if let Err(e) = unsafe { start_print(&pw, &out, landscape, inner.clone()) } {
            finish(
                &inner,
                Err(format!("The PDF could not be made: {}", e.message())),
            );
        }
    });
    if let Err(e) = asked {
        finish(&done, Err(format!("The PDF could not be made: {e}")));
    }
}

#[cfg(windows)]
unsafe fn start_print(
    pw: &tauri::webview::PlatformWebview,
    out: &Path,
    landscape: bool,
    done: Done,
) -> windows_core::Result<()> {
    use webview2_com::{Microsoft::Web::WebView2::Win32::*, PrintToPdfCompletedHandler};
    use windows_core::{Interface, HSTRING};

    let core: ICoreWebView2_7 = pw.controller().CoreWebView2()?.cast()?;
    let env: ICoreWebView2Environment6 = pw.environment().cast()?;
    let settings = env.CreatePrintSettings()?;
    settings.SetOrientation(if landscape {
        COREWEBVIEW2_PRINT_ORIENTATION_LANDSCAPE
    } else {
        COREWEBVIEW2_PRINT_ORIENTATION_PORTRAIT
    })?;
    settings.SetShouldPrintBackgrounds(true)?;
    settings.SetShouldPrintHeaderAndFooter(false)?;
    let handler = PrintToPdfCompletedHandler::create(Box::new(move |hr, written| {
        finish(
            &done,
            match hr {
                Err(e) => Err(format!("The PDF could not be made: {}", e.message())),
                Ok(()) if !written => Err("The PDF could not be written there.".into()),
                Ok(()) => Ok(()),
            },
        );
        Ok(())
    }));
    core.PrintToPdf(&HSTRING::from(out.as_os_str()), &settings, &handler)
}

/// Not on Windows: the window shows the page and opens the print dialog. It
/// stays open until the user closes it; the temporary page goes with it.
#[cfg(not(windows))]
async fn run(
    app: &AppHandle,
    url: Url,
    title: &str,
    _out: &Path,
    _landscape: bool,
    temp: Option<PathBuf>,
) -> Result<bool, String> {
    let on_loaded = |w: WebviewWindow| {
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(SETTLE).await;
            let _ = w.show();
            let _ = w.set_focus();
            let _ = w.print();
        });
    };
    let w = window(app, url, title, (WIDTH, HEIGHT), on_loaded)?;
    w.on_window_event(move |event| {
        if let (tauri::WindowEvent::Destroyed, Some(file)) = (event, &temp) {
            let _ = std::fs::remove_file(file);
        }
    });
    Ok(false)
}

/// The app on screen as the host page took it (`snapshot` in widget_runtime.js):
/// a page without scripts, its title, and the size of its window in CSS pixels.
pub struct Snapshot {
    pub html: String,
    pub title: String,
    pub width: f64,
    pub height: f64,
}

/// Snapshots asked of the host page (`agent://snapshot`), by request id.
type Waiter = oneshot::Sender<Option<Snapshot>>;
static SNAPSHOTS: Mutex<Vec<(u64, Waiter)>> = Mutex::new(Vec::new());

/// The host page's answer to `agent://snapshot`.
pub fn snapshot_taken(id: u64, snapshot: Option<Snapshot>) {
    let mut pending = SNAPSHOTS.lock().unwrap();
    if let Some(i) = pending.iter().position(|(i, _)| *i == id) {
        let _ = pending.swap_remove(i).1.send(snapshot);
    }
}

/// Ask the host page for the app on `task`'s screen as it looks now. `None`
/// when there is no app or it cannot be taken.
async fn snapshot(app: &AppHandle, task: TaskId) -> Option<Snapshot> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    let (tx, rx) = oneshot::channel();
    SNAPSHOTS.lock().unwrap().push((id, tx));
    crate::agent::emit(app, task, "agent://snapshot", json!({ "id": id }));
    let got = tokio::time::timeout(Duration::from_secs(15), rx).await;
    SNAPSHOTS.lock().unwrap().retain(|(i, _)| *i != id);
    got.ok().and_then(Result::ok).flatten()
}

/// The app on screen, for the model's `export_pdf` / `export_png` (`tool` names it in errors).
async fn snapshot_for(app: &AppHandle, task: TaskId, tool: &str) -> Result<Snapshot, String> {
    if !cfg!(windows) {
        return Err(format!("`{tool}` is not available on this computer."));
    }
    snapshot(app, task).await.ok_or_else(|| format!(
        "There is no app on screen, or it could not be taken. Show it with render_ui first, then call {tool} in a later step."
    ))
}

/// The stored file's name: `name` from the model, or the app's title, ending in `.{ext}`.
fn file_name(input: &Value, title: &str, ext: &str) -> Result<String, String> {
    let mut name = match input["name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(n) => n.replace('\\', "/").trim_matches('/').to_string(),
        None => crate::appfile::file_stem(title, "Tinker app"),
    };
    if name.is_empty() || name.split('/').any(|p| p == ".." || p.is_empty()) {
        return Err("`name` must be a file name, optionally with folders, without `..`.".into());
    }
    if !name.to_lowercase().ends_with(&format!(".{ext}")) {
        name.push('.');
        name.push_str(ext);
    }
    Ok(name)
}

/// Keep what the model made as a stored file, with its `description` and `tags`.
fn store(state: &AppState, input: &Value, name: &str, bytes: &[u8]) -> Result<Value, String> {
    let tags: Vec<&str> = match &input["tags"] {
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        Value::String(s) => vec![s.as_str()],
        _ => vec![],
    };
    let description = input["description"].as_str().unwrap_or_default().trim();
    let mut saved = crate::tools::store_generated(
        state,
        name,
        bytes,
        description,
        &crate::files::clean_tags(tags),
    )?;
    saved["note"] = json!("Open it with vfile_open or copy it out with vfile_export.");
    Ok(saved)
}

/// The model's `export_pdf`: print the app on screen to a PDF and keep it as a stored file.
pub async fn export_app(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    input: &Value,
) -> Result<Value, String> {
    let shot = snapshot_for(app, task, "export_pdf").await?;
    let name = file_name(input, &shot.title, "pdf")?;
    let landscape = input["orientation"].as_str() != Some("portrait");
    let out =
        std::env::temp_dir().join(format!("tinker-pdf-{}.pdf", uuid::Uuid::new_v4().simple()));
    let source = Source::Html(crate::widgets::printable(&shot.html));
    print(app, source, &shot.title, &out, landscape).await?;
    let bytes = std::fs::read(&out).map_err(|e| format!("The PDF could not be read back: {e}"));
    let _ = std::fs::remove_file(&out);
    store(state, input, &name, &bytes?)
}

/// The largest picture side, in pixels.
const MAX_SIDE: f64 = 8000.0;

/// The model's `export_png`: a picture of the app on screen, at the size of its
/// window and `scale` pixels per CSS pixel (default 2), kept as a stored file.
pub async fn export_png(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    input: &Value,
) -> Result<Value, String> {
    let shot = snapshot_for(app, task, "export_png").await?;
    let name = file_name(input, &shot.title, "png")?;
    // A window that is not laid out (another conversation is in front) has no size.
    let (width, height) = if shot.width >= 50.0 && shot.height >= 50.0 {
        (shot.width.round(), shot.height.round())
    } else {
        (WIDTH, HEIGHT)
    };
    let scale = input["scale"]
        .as_f64()
        .unwrap_or(2.0)
        .clamp(1.0, 3.0)
        .min(MAX_SIDE / width.max(height));
    let bytes = picture(app, &shot, (width, height), scale).await?;
    let mut saved = store(state, input, &name, &bytes)?;
    saved["width"] = json!((width * scale).round());
    saved["height"] = json!((height * scale).round());
    Ok(saved)
}

#[cfg(not(windows))]
async fn picture(
    _app: &AppHandle,
    _shot: &Snapshot,
    _size: (f64, f64),
    _scale: f64,
) -> Result<Vec<u8>, String> {
    Err("`export_png` is not available on this computer.".into())
}

/// Load the snapshot in the hidden window at `size` and photograph it there:
/// the app on screen sits under a veil while the model works.
#[cfg(windows)]
async fn picture(
    app: &AppHandle,
    shot: &Snapshot,
    size: (f64, f64),
    scale: f64,
) -> Result<Vec<u8>, String> {
    let (url, file) = temp_page(&crate::widgets::printable(&shot.html))?;
    let (tx, rx) = oneshot::channel();
    let done: Done<Vec<u8>> = Arc::new(Mutex::new(Some(tx)));
    let on_loaded = {
        let done = done.clone();
        move |w: WebviewWindow| {
            let done = done.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(SETTLE).await;
                let inner = done.clone();
                let asked = w.with_webview(move |pw| {
                    // SAFETY: WebView2 calls, made on the main thread where wry runs the webview.
                    if let Err(e) = unsafe { start_capture(&pw, size, scale, inner.clone()) } {
                        finish(
                            &inner,
                            Err(format!("The picture could not be taken: {}", e.message())),
                        );
                    }
                });
                if let Err(e) = asked {
                    finish(&done, Err(format!("The picture could not be taken: {e}")));
                }
            });
        }
    };
    let result = match window(app, url, &shot.title, size, on_loaded) {
        Ok(w) => {
            let result = tokio::time::timeout(TIMEOUT, rx).await;
            let _ = w.destroy();
            match result {
                Ok(Ok(r)) => r,
                Ok(Err(_)) => Err("The picture could not be taken.".into()),
                Err(_) => Err("Taking the picture took too long.".into()),
            }
        }
        Err(e) => Err(e),
    };
    let _ = std::fs::remove_file(file);
    result
}

/// Through the DevTools protocol: set the page's size and pixel density, then
/// take a screenshot of it (a PNG, base64 in the reply).
#[cfg(windows)]
unsafe fn start_capture(
    pw: &tauri::webview::PlatformWebview,
    (width, height): (f64, f64),
    scale: f64,
    done: Done<Vec<u8>>,
) -> windows_core::Result<()> {
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler as Handler;
    use windows_core::HSTRING;

    let controller = pw.controller();
    // The window is hidden, and a hidden webview paints nothing.
    controller.SetIsVisible(true)?;
    let core = controller.CoreWebView2()?;
    let metrics = json!({
        "width": width as i64,
        "height": height as i64,
        "deviceScaleFactor": scale,
        "mobile": false,
    })
    .to_string();
    let shot = json!({ "format": "png", "fromSurface": true }).to_string();
    let next = core.clone();
    let sized = Handler::create(Box::new(move |hr, _| {
        if let Err(e) = hr {
            finish(
                &done,
                Err(format!("The picture could not be taken: {}", e.message())),
            );
            return Ok(());
        }
        let taken = done.clone();
        let handler = Handler::create(Box::new(move |hr, reply| {
            finish(
                &taken,
                hr.map_err(|e| format!("The picture could not be taken: {}", e.message()))
                    .and_then(|()| screenshot_bytes(&reply)),
            );
            Ok(())
        }));
        // SAFETY: still on the main thread, in WebView2's callback.
        let asked = unsafe {
            next.CallDevToolsProtocolMethod(
                &HSTRING::from("Page.captureScreenshot"),
                &HSTRING::from(shot.as_str()),
                &handler,
            )
        };
        if let Err(e) = asked {
            finish(
                &done,
                Err(format!("The picture could not be taken: {}", e.message())),
            );
        }
        Ok(())
    }));
    core.CallDevToolsProtocolMethod(
        &HSTRING::from("Emulation.setDeviceMetricsOverride"),
        &HSTRING::from(metrics.as_str()),
        &sized,
    )
}

/// The PNG in a `Page.captureScreenshot` reply (`{"data": base64}`).
#[cfg(windows)]
fn screenshot_bytes(reply: &str) -> Result<Vec<u8>, String> {
    use base64::Engine;
    let v: Value = serde_json::from_str(reply).map_err(|e| e.to_string())?;
    let data = v["data"].as_str().ok_or("The picture came back empty.")?;
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|e| e.to_string())
}
