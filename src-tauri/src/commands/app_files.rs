//! App files: saving, exporting and importing apps, answers and whole libraries, and opening them.

use super::CmdResult;
use crate::state::{AppState, TaskId};
use serde::Serialize;
use tauri::{AppHandle, State};

/// What is on screen, as reported by the host page.
#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Screen {
    Widget { id: String, title: String },
    Text { text: String },
    Url { url: String },
}

const MAX_APP_FILE: u64 = 20 * 1024 * 1024;

/// Debug builds only: `TENKTS_TEST_DIALOG=<path>` answers file dialogs
/// without showing them, so the save/open flow can be tested automatically.
fn test_dialog_path() -> Option<std::path::PathBuf> {
    if cfg!(debug_assertions) {
        std::env::var_os("TENKTS_TEST_DIALOG").map(Into::into)
    } else {
        None
    }
}

/// Ask where to save a file, starting in Documents with `file_name`
/// suggested. `None` when the user cancels.
pub(super) async fn pick_save_path(
    app: &AppHandle,
    title: &'static str,
    filter: &'static str,
    exts: &'static [&'static str],
    file_name: String,
) -> CmdResult<Option<std::path::PathBuf>> {
    use tauri_plugin_dialog::DialogExt;
    if let Some(p) = test_dialog_path() {
        return Ok(Some(p));
    }
    let dir = dirs::document_dir().unwrap_or_else(crate::tools::home);
    let handle = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        handle
            .dialog()
            .file()
            .set_title(title)
            .add_filter(filter, exts)
            .set_directory(dir)
            .set_file_name(file_name)
            .blocking_save_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(picked.and_then(|p| p.into_path().ok()))
}

/// Ask for a file to open, starting in Documents. `None` when the user cancels.
pub(super) async fn pick_open_path(
    app: &AppHandle,
    title: &'static str,
    filter: &'static str,
    exts: &'static [&'static str],
) -> CmdResult<Option<std::path::PathBuf>> {
    use tauri_plugin_dialog::DialogExt;
    if let Some(p) = test_dialog_path() {
        return Ok(Some(p));
    }
    let dir = dirs::document_dir().unwrap_or_else(crate::tools::home);
    let handle = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        handle
            .dialog()
            .file()
            .set_title(title)
            .add_filter(filter, exts)
            .set_directory(dir)
            .blocking_pick_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(picked.and_then(|p| p.into_path().ok()))
}

/// Add an app to the library unless identical HTML is already there.
/// Returns its id and whether it was newly added.
pub(super) fn save_to_library(
    state: &AppState,
    prompt: &str,
    title: &str,
    html: &str,
) -> CmdResult<(i64, bool)> {
    if let Some(id) = state.cache.find_by_html(html).map_err(|e| e.to_string())? {
        return Ok((id, false));
    }
    Ok((insert_app(state, prompt, title, html)?, true))
}

/// Add an app to the library, even when identical HTML is already there; returns its id.
pub(super) fn insert_app(
    state: &AppState,
    prompt: &str,
    title: &str,
    html: &str,
) -> CmdResult<i64> {
    state.may_create_apps()?;
    let (provider, model) = {
        let cfg = state.config.lock().unwrap();
        let p = cfg.provider();
        (
            p.map(|p| p.key()).unwrap_or(""),
            p.and_then(|p| cfg.model(p)).unwrap_or_default(),
        )
    };
    let prompt = if prompt.trim().is_empty() {
        title
    } else {
        prompt
    };
    state
        .cache
        .insert_app(prompt, title, html, provider, &model, "")
        .map_err(|e| e.to_string())
}

/// Turn what is on screen into (title, prompt, html).
pub(super) fn capture_screen(
    state: &AppState,
    task: TaskId,
    screen: Screen,
) -> CmdResult<(String, String, String)> {
    // The current app's library entry, unless a turn is busy with the conversation.
    let task = state.task(task);
    let (library, first_prompt) = match task.conversation.try_lock() {
        Ok(c) => (
            c.app
                .as_ref()
                .and_then(|(id, _)| state.cache.meta(*id).ok().flatten()),
            c.prompts.first().cloned().unwrap_or_default(),
        ),
        Err(_) => (None, String::new()),
    };
    let prompt = library
        .as_ref()
        .map(|(_, p)| p.clone())
        .unwrap_or(first_prompt);

    let (title, html) = match screen {
        Screen::Widget { id, title } => {
            let html = state
                .widgets
                .get(&id)
                .ok_or("That app is no longer available. Ask for it again.")?;
            let title = match title.trim() {
                "" => library.map(|(t, _)| t).unwrap_or_default(),
                t => t.to_string(),
            };
            (crate::cache::clean_title(&title, &html, &prompt), html)
        }
        Screen::Text { text } => {
            let title = crate::cache::clean_title(
                "",
                "",
                if prompt.is_empty() { "Answer" } else { &prompt },
            );
            let html = crate::appfile::text_page(&title, &text);
            (title, html)
        }
        Screen::Url { url } => crate::appfile::web_page_app(&url)?,
    };
    Ok((title, prompt, html))
}

/// Export what is on screen as a self-contained HTML page (asks where).
/// Unlike `save_app` it adds nothing to the library and embeds no metadata.
/// Returns the path, or `None` if the user cancelled.
#[tauri::command]
pub async fn export_answer(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    screen: Screen,
) -> CmdResult<Option<String>> {
    state.check(&token)?;

    let (title, html) = match &screen {
        Screen::Url { url } => {
            let url = crate::browser::normalize(url)?;
            let title = url
                .host_str()
                .unwrap_or("Web page")
                .trim_start_matches("www.")
                .to_string();
            let page = crate::appfile::link_page(&title, url.as_str());
            (title, page)
        }
        _ => {
            let (title, _prompt, html) = capture_screen(&state, task, screen)?;
            (title, html)
        }
    };
    let html = crate::widgets::standalone(&html);

    let name = crate::appfile::file_name(&title);
    let Some(path) = pick_save_path(&app, "Export app", "HTML page", &["html"], name).await? else {
        return Ok(None);
    };
    std::fs::write(&path, html).map_err(|e| format!("Could not export: {e}"))?;
    Ok(Some(path.display().to_string()))
}

/// Print what is on screen to a PDF file (asks where). `html` is the app as it
/// looks now, as the page took it (`snapshot` in widget_runtime.js); without it
/// the app is printed as it was first shown. Returns the path, or `None` if the
/// user cancelled or (not on Windows) the system print dialog opened instead.
#[tauri::command]
pub async fn export_pdf(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    screen: Screen,
    html: Option<String>,
) -> CmdResult<Option<String>> {
    state.check(&token)?;

    let (title, source) = match screen {
        Screen::Url { url } => {
            let url = crate::browser::normalize(&url)?;
            let title = url
                .host_str()
                .unwrap_or("Web page")
                .trim_start_matches("www.")
                .to_string();
            (title, crate::pdf::Source::Url(url))
        }
        screen => {
            let (title, _prompt, captured) = capture_screen(&state, task, screen)?;
            let page = html.unwrap_or_else(|| crate::widgets::standalone(&captured));
            (
                title,
                crate::pdf::Source::Html(crate::widgets::printable(&page)),
            )
        }
    };

    let path = if cfg!(windows) {
        let name = format!("{}.pdf", crate::appfile::file_stem(&title, "Tinker app"));
        match pick_save_path(&app, "Export to PDF", "PDF document", &["pdf"], name).await? {
            Some(p) => p,
            None => return Ok(None),
        }
    } else {
        std::path::PathBuf::new()
    };
    // Apps are made for a wide screen.
    let written = crate::pdf::print(&app, source, &title, &path, true).await?;
    Ok(written.then(|| path.display().to_string()))
}

/// The host page's answer to `agent://snapshot` (the model's `export_pdf` and
/// `export_png`): the app on screen as it looks now, its title, and the size of
/// its window in CSS pixels.
#[tauri::command]
pub fn snapshot_taken(
    state: State<'_, AppState>,
    token: String,
    id: u64,
    html: Option<String>,
    title: Option<String>,
    width: Option<f64>,
    height: Option<f64>,
) -> CmdResult<()> {
    state.check(&token)?;
    let snapshot = html.map(|html| crate::pdf::Snapshot {
        html,
        title: title.unwrap_or_default(),
        width: width.unwrap_or(0.0),
        height: height.unwrap_or(0.0),
    });
    crate::pdf::snapshot_taken(id, snapshot);
    Ok(())
}

/// Save what is on screen to an HTML file (asks where), and to the library.
/// Returns the path, or `None` if the user cancelled.
#[tauri::command]
pub async fn save_app(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    screen: Screen,
) -> CmdResult<Option<String>> {
    state.check(&token)?;

    let (title, prompt, html) = capture_screen(&state, task, screen)?;
    save_to_library(&state, &prompt, &title, &html)?;

    let name = crate::appfile::file_name(&title);
    let Some(path) = pick_save_path(&app, "Save app", "Tinker app", &["html"], name).await? else {
        return Ok(None);
    };
    let meta = crate::appfile::Meta {
        title,
        prompt,
        saved: crate::prompt::today_utc(),
    };
    std::fs::write(&path, crate::appfile::encode(&meta, &html))
        .map_err(|e| format!("Could not save: {e}"))?;
    Ok(Some(path.display().to_string()))
}

/// Save a copy of the complete database (asks where).
/// Returns the path, or `None` if the user cancelled.
#[tauri::command]
pub async fn export_all(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Option<String>> {
    state.check(&token)?;

    let Some(path) = pick_save_path(
        &app,
        "Export database",
        "SQLite database",
        &["sqlite"],
        "tenkts-export.sqlite".into(),
    )
    .await?
    else {
        return Ok(None);
    };
    state
        .cache
        .export_to(&path)
        .map_err(|e| format!("Could not export: {e}"))?;
    Ok(Some(path.display().to_string()))
}

/// Replace the complete database with one chosen from a file (asks which).
/// Returns the path, or `None` if the user cancelled.
#[tauri::command]
pub async fn import_all(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Option<String>> {
    state.check(&token)?;
    state.may_create_apps()?;

    let Some(path) = pick_open_path(
        &app,
        "Import database",
        "SQLite database",
        &["sqlite", "db"],
    )
    .await?
    else {
        return Ok(None);
    };
    state
        .cache
        .import_from(&path)
        .map_err(|e| format!("Could not import: {e}"))?;
    state.approvals.reload_hosts();
    state.connector_settings.forget();
    // The imported database brings its own vault settings; the page asks for
    // the password again if it needs one.
    state.vault.init(&state.cache);
    Ok(Some(path.display().to_string()))
}

/// `/import-local-db`: add everything from another TenKts SQLite file to the
/// library (asks which file): a local library moves to an API server this way.
/// Nothing is replaced. Returns what was added, or `None` if cancelled.
#[tauri::command]
pub async fn import_local_db(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Option<serde_json::Value>> {
    use tauri_plugin_dialog::DialogExt;
    state.check(&token)?;
    state.may_create_apps()?;

    let dir = crate::state::local_library_path()
        .parent()
        .map(std::path::Path::to_path_buf)
        .filter(|d| d.exists())
        .or_else(dirs::document_dir)
        .unwrap_or_else(crate::tools::home);
    let handle = app.clone();
    let picked = if let Some(p) = test_dialog_path() {
        Some(tauri_plugin_dialog::FilePath::Path(p))
    } else {
        tauri::async_runtime::spawn_blocking(move || {
            handle
                .dialog()
                .file()
                .set_title("Add another Tinker database to the library")
                .add_filter("SQLite database", &["sqlite", "db"])
                .set_directory(dir)
                .blocking_pick_file()
        })
        .await
        .map_err(|e| e.to_string())?
    };
    let Some(path) = picked.and_then(|p| p.into_path().ok()) else {
        return Ok(None);
    };
    let cache = state.cache.clone();
    let summary = tauri::async_runtime::spawn_blocking(move || cache.merge_from_file(&path))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Could not import: {e}"))?;
    state.approvals.reload_hosts();
    state.connector_settings.forget();
    state.vault.init(&state.cache);
    Ok(Some(summary))
}

/// Save a library app to an HTML file (asks where), with its title and
/// request embedded so `/import-app` can restore the keyword.
/// Returns the path, or `None` if the user cancelled.
#[tauri::command]
pub async fn export_app(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    id: i64,
) -> CmdResult<Option<String>> {
    state.check(&token)?;

    let hit = state
        .cache
        .get(id)
        .map_err(|e| e.to_string())?
        .ok_or("That app is no longer in the library.")?;
    let prompt = state
        .cache
        .meta(id)
        .map_err(|e| e.to_string())?
        .map(|(_, p)| p)
        .unwrap_or_default();

    let name = crate::appfile::file_name(&hit.title);
    let Some(path) = pick_save_path(&app, "Export app", "Tinker app", &["html"], name).await?
    else {
        return Ok(None);
    };
    let meta = crate::appfile::Meta {
        title: hit.title,
        prompt,
        saved: crate::prompt::today_utc(),
    };
    std::fs::write(&path, crate::appfile::encode(&meta, &hit.html))
        .map_err(|e| format!("Could not export: {e}"))?;
    Ok(Some(path.display().to_string()))
}

/// Save several library apps to one zip file (asks where): inside, one app
/// file per app, as `export_app` writes them, so each also opens on its own.
/// Returns the path, or `None` if the user cancelled.
#[tauri::command]
pub async fn export_apps_zip(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    ids: Vec<i64>,
) -> CmdResult<Option<String>> {
    state.check(&token)?;
    if ids.is_empty() {
        return Err("Pick at least one app.".into());
    }

    let saved = crate::prompt::today_utc();
    let mut files = Vec::with_capacity(ids.len());
    let mut taken = std::collections::HashSet::new();
    for id in ids {
        let Some(hit) = state.cache.get(id).map_err(|e| e.to_string())? else {
            continue; // deleted since the list was shown
        };
        let prompt = state
            .cache
            .meta(id)
            .map_err(|e| e.to_string())?
            .map(|(_, p)| p)
            .unwrap_or_default();
        let name = zip_entry_name(&mut taken, &hit.title);
        let meta = crate::appfile::Meta {
            title: hit.title,
            prompt,
            saved: saved.clone(),
        };
        files.push((name, crate::appfile::encode(&meta, &hit.html)));
    }
    if files.is_empty() {
        return Err("Those apps are no longer in the library.".into());
    }

    let Some(path) =
        pick_save_path(&app, "Export apps", "Zip file", &["zip"], "Tinker apps.zip".into())
            .await?
    else {
        return Ok(None);
    };
    write_apps_zip(&path, &files)?;
    Ok(Some(path.display().to_string()))
}

/// A name for an app's file in a zip, `title.html`, numbered when `taken` already has it.
pub(super) fn zip_entry_name(taken: &mut std::collections::HashSet<String>, title: &str) -> String {
    let stem = crate::appfile::file_stem(title, "Tinker app");
    let mut name = format!("{stem}.html");
    let mut n = 2;
    while !taken.insert(name.to_lowercase()) {
        name = format!("{stem} ({n}).html");
        n += 1;
    }
    name
}

/// Write `(name, app file)` pairs to a zip at `path`, as `/import-apps` reads them back.
pub(super) fn write_apps_zip(path: &std::path::Path, files: &[(String, String)]) -> CmdResult<()> {
    use std::io::Write;
    let write = || -> std::io::Result<()> {
        let mut z = zip::ZipWriter::new(std::fs::File::create(path)?);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, body) in files {
            z.start_file(name.as_str(), opts)?;
            z.write_all(body.as_bytes())?;
        }
        z.finish()?;
        Ok(())
    };
    write().map_err(|e| format!("Could not export: {e}"))
}

/// Largest zip `/import-apps` reads.
const MAX_APPS_ZIP: u64 = 500 * 1024 * 1024;

/// What `/import-apps` did with a zip's app files.
#[derive(Serialize)]
pub struct ZipImport {
    added: usize,
    present: usize,
    skipped: usize,
}

/// `/import-apps`: pick a zip of app files (as `export_apps_zip` writes) and
/// add every app in it to the library, each under the request it carries (or
/// its title). Returns `None` if the user cancelled.
#[tauri::command]
pub async fn import_apps_zip(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Option<ZipImport>> {
    use std::io::Read;
    state.check(&token)?;
    state.may_create_apps()?;

    let Some(path) = pick_open_path(&app, "Import apps", "Zip file", &["zip"]).await? else {
        return Ok(None);
    };
    let size = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
    if size > MAX_APPS_ZIP {
        return Err(format!("That file is too large ({size} bytes)."));
    }
    let file = std::fs::File::open(&path).map_err(|e| format!("Could not open the file: {e}"))?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|_| "This is not a zip file, or it is damaged.".to_string())?;

    let mut r = ZipImport {
        added: 0,
        present: 0,
        skipped: 0,
    };
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let Some(name) = entry.enclosed_name() else {
            r.skipped += 1;
            continue;
        };
        let hidden = name.components().any(|c| {
            let c = c.as_os_str().to_string_lossy();
            c.starts_with('.') || c == "__MACOSX"
        });
        let is_html = name
            .extension()
            .map(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
            .unwrap_or(false);
        if hidden || !is_html {
            continue;
        }
        let mut bytes = Vec::new();
        let read = (&mut entry)
            .take(MAX_APP_FILE + 1)
            .read_to_end(&mut bytes);
        if read.is_err() || bytes.len() as u64 > MAX_APP_FILE {
            r.skipped += 1;
            continue;
        }
        let (meta, html) = crate::appfile::decode(&String::from_utf8_lossy(&bytes));
        if html.trim().is_empty() {
            r.skipped += 1;
            continue;
        }
        let meta = meta.unwrap_or_default();
        let stem = name
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let title = crate::cache::clean_title(&meta.title, &html, &stem);
        let keyword = match meta.prompt.trim() {
            "" => title.clone(),
            p => p.to_string(),
        };
        let (id, added) = save_to_library(&state, &keyword, &title, &html)?;
        if !added {
            r.present += 1;
            continue;
        }
        let pid = state.cache.log_prompt(&keyword).map_err(|e| e.to_string())?;
        state
            .cache
            .link_prompt(pid, id, false)
            .map_err(|e| e.to_string())?;
        r.added += 1;
    }
    if r.added + r.present + r.skipped == 0 {
        return Err("That zip file has no apps in it.".into());
    }
    Ok(Some(r))
}

#[derive(Serialize)]
pub struct PickedApp {
    path: String,
    title: String,
    prompt: String,
}

fn read_app_file(path: &std::path::Path) -> CmdResult<(crate::appfile::Meta, String, String)> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_APP_FILE {
        return Err(format!("That file is too large ({size} bytes)."));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Could not read the file: {e}"))?;
    let (meta, html) = crate::appfile::decode(&String::from_utf8_lossy(&bytes));
    if html.trim().is_empty() {
        return Err("That file is empty.".into());
    }
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok((meta.unwrap_or_default(), html, stem))
}

/// Step 1 of `/import-app`: ask for an HTML file. Returns what the file
/// suggests as title and keyword, or `None` if the user cancelled.
#[tauri::command]
pub async fn import_app_pick(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Option<PickedApp>> {
    state.check(&token)?;

    let Some(path) = pick_open_path(&app, "Import app", "HTML file", &["html", "htm"]).await?
    else {
        return Ok(None);
    };
    let (meta, html, stem) = read_app_file(&path)?;
    Ok(Some(PickedApp {
        title: crate::cache::clean_title(&meta.title, &html, &stem),
        prompt: meta.prompt,
        path: path.display().to_string(),
    }))
}

/// Step 2 of `/import-app`: save the picked file to the library under the
/// given keyword, as if the app had been generated here.
#[tauri::command]
pub fn import_app_save(
    state: State<'_, AppState>,
    token: String,
    path: String,
    keyword: String,
) -> CmdResult<String> {
    state.check(&token)?;
    let keyword = keyword.trim();
    if keyword.is_empty() {
        return Err("Enter a keyword.".into());
    }
    let path = std::path::PathBuf::from(path);
    let is_html = path
        .extension()
        .map(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
        .unwrap_or(false);
    if !is_html {
        return Err("Pick an HTML file.".into());
    }
    let (meta, html, stem) = read_app_file(&path)?;
    let title = crate::cache::clean_title(&meta.title, &html, &stem);
    let (id, added) = save_to_library(&state, keyword, &title, &html)?;
    if !added {
        state
            .cache
            .set_prompt(id, keyword, &title)
            .map_err(|e| e.to_string())?;
    }
    let pid = state.cache.log_prompt(keyword).map_err(|e| e.to_string())?;
    state
        .cache
        .link_prompt(pid, id, false)
        .map_err(|e| e.to_string())?;
    Ok(title)
}

#[derive(Serialize)]
pub struct Opened {
    pub(super) title: String,
    pub(super) prompt: String,
    pub(super) path: String,
}

/// Pick an HTML app file, add it to the library and show it as a fresh conversation.
#[tauri::command]
pub async fn open_app(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<Option<Opened>> {
    state.check(&token)?;
    if state.task(task).is_busy() {
        return Err("Still working on the previous request. Press Esc to stop it.".into());
    }
    let Some(path) = pick_open_path(&app, "Open app", "Tinker app", &["html", "htm"]).await? else {
        return Ok(None);
    };
    open_app_file(&app, &state, task, &path).await.map(Some)
}

/// Load an app file into the library and onto the screen.
pub(crate) async fn open_app_file(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    path: &std::path::Path,
) -> CmdResult<Opened> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_APP_FILE {
        return Err(format!("That file is too large ({size} bytes)."));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Could not read the file: {e}"))?;
    let (meta, html) = crate::appfile::decode(&String::from_utf8_lossy(&bytes));
    if html.trim().is_empty() {
        return Err("That file is empty.".into());
    }
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let meta = meta.unwrap_or_default();
    let prompt = if meta.prompt.trim().is_empty() {
        stem.clone()
    } else {
        meta.prompt
    };
    let title = crate::cache::clean_title(&meta.title, &html, &stem);
    let id = match state.cache.find_by_html(&html).map_err(|e| e.to_string())? {
        Some(id) => id,
        None => {
            state.may_create_apps()?;
            state
                .cache
                .insert_app(&prompt, &title, &html, "file", "", "")
                .map_err(|e| e.to_string())?
        }
    };

    let file = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    show_fresh(
        app,
        state,
        task,
        crate::cache::CachedApp {
            id,
            title: title.clone(),
            html,
            windows: Default::default(),
        },
        &prompt,
        &format!("Opened `{file}`. It is in your library now."),
    )
    .await;
    Ok(Opened {
        title,
        prompt,
        path: path.display().to_string(),
    })
}

/// Show a library app as a fresh conversation, so follow-ups refine it.
pub(super) async fn show_fresh(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    hit: crate::cache::CachedApp,
    prompt: &str,
    note: &str,
) {
    fresh(state, task, prompt, |convo| {
        crate::agent::open_from_library(app, state, task, convo, hit, prompt, note)
    })
    .await;
}

/// Show a library app picked from the menu, My apps or the gallery in window
/// `window` (the selected one) of a screen with several windows, which stay
/// as they are: in an extra window beside the conversation, or in window 0 as
/// a fresh conversation. Without other windows (or `window`), `show_fresh`.
pub(super) async fn show_in_window(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    hit: crate::cache::CachedApp,
    prompt: &str,
    note: &str,
    window: Option<usize>,
) -> Result<(), String> {
    let task_state = state.task(task);
    let kept = {
        let mut convo = task_state.conversation.lock().await;
        let count = convo.windows.count();
        match window.filter(|&k| count > 1 && k < count) {
            Some(0) => Some(crate::agent::screen_only(std::mem::take(
                &mut convo.windows,
            ))),
            Some(k) => {
                return crate::agent::open_in_window(
                    app, state, task, &mut convo, hit, k, prompt, false,
                );
            }
            None => None,
        }
    };
    fresh(state, task, prompt, |convo| {
        // open_from_library keeps windows already there and only sends window 0.
        if let Some(windows) = kept {
            convo.windows = windows;
        }
        crate::agent::open_from_library(app, state, task, convo, hit, prompt, note)
    })
    .await;
    Ok(())
}

/// Start a fresh conversation on `task` (as if `prompt` had been typed) and
/// let `show` put something on screen.
pub(super) async fn fresh(
    state: &AppState,
    task: TaskId,
    prompt: &str,
    show: impl FnOnce(&mut crate::agent::Conversation),
) {
    let t = state.task(task);
    *t.session.lock().unwrap() = crate::state::new_session_id();
    let mut convo = t.conversation.lock().await;
    *convo = Default::default();
    convo.prompts.push(prompt.to_string());
    show(&mut convo);
}
