//! Publishing the app on screen as a web page at `tinker.click/<handle>/<name>`.
//!
//! Pages live on the library's own server, which serves them on its site (the one
//! `TENKTS_SERVER_SITE_URL` names, e.g. tinker.click for app.tinker.click, stage-site.example.com
//! for stage), with the library's session. A library on this computer publishes on the
//! gallery server (`GALLERY_URL`) with the web account (see `web_auth_password`). A
//! published page is a snapshot: editing the app changes nothing online until it is
//! published again.

use super::public::gallery_api;
use super::publish_pictures as pictures;
use super::{current_app_id, current_app_id_after_turn, CmdResult};
use crate::state::{AppState, TaskId};
use base64::Engine;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use tauri::State;
use tenkts_store::{ApiStore, SiteInfo, SitePage, SitePublishShared};
use tinker_core::publish::{self as publish_files, page_key, page_title, slugify};
use tinker_core::shown;

/// The server pages are published on, with a session; `Err` says what to do.
fn publish_api(state: &AppState) -> Result<Arc<ApiStore>, String> {
    let api = gallery_api(state.api.clone())?;
    if !api.is_signed_in() {
        return Err("Sign in to your Tinker account to publish an app.".into());
    }
    Ok(api)
}

#[derive(Serialize)]
pub struct PublishStatus {
    /// Your handle, `None` until you choose one.
    handle: Option<String>,
    /// The page name the dialog starts with: the title of the app.
    suggested: String,
    /// The handle the first-time step starts with: the person's name or email, lower case.
    handle_suggestion: Option<String>,
    title: String,
    /// What you have published (this app's earlier page is among them).
    pages: Vec<SitePage>,
    site: String,
    /// The pictures the page may carry: the ones the app names in its code or has shown
    /// while it ran here (`tinker_core::shown`), stored ones and, when the server keeps
    /// pictures (`kept`), ones from shared folders and the web, ticked; or, when it reads
    /// stored files without either, all of them, unticked (`choose`).
    pictures: Vec<PictureChoice>,
    choose: bool,
    /// Pictures this version of the app showed from shared folders or the web that the
    /// server cannot keep (an older one): the dialog says they will be missing.
    left_out: usize,
    /// The server keeps pictures apart from the pages (it has `site_files`).
    kept: bool,
    /// The most the page's pictures may add up to, in bytes.
    limit: usize,
    /// What the app lets visitors send back (its `tinker-shared` block): `{collections}`,
    /// `{error}` when the block is wrong, `None` when it has none.
    shared: Option<Value>,
    /// The server keeps shared data on GUN: the dialog sends the owner's key and, once
    /// published, writes the page's rules into the space (`ui/js/data/desktop.js`).
    gun: bool,
}

/// An app's lasting id: answers from visitors belong to the app they were sent to, and
/// the library's own ids are reused across libraries. Kept in the library's meta, made
/// the first time it is needed when `make` is set.
fn app_tag(state: &AppState, id: i64, make: bool) -> Option<String> {
    let key = format!("app-uid:{id}");
    if let Some(tag) = state.cache.meta_get(&key) {
        return Some(tag);
    }
    if !make {
        return None;
    }
    let tag = uuid::Uuid::new_v4().simple().to_string();
    state.cache.meta_set(&key, &tag);
    Some(tag)
}

/// The app's lasting id, made if it has none yet (see `app_tag`).
pub(super) fn app_uid(state: &AppState, id: i64) -> Option<String> {
    app_tag(state, id, true)
}

pub(super) fn shared_of_html(html: &str) -> Option<Value> {
    shared_of(html)
}

/// Where the library remembers that a page's shared data is on GUN: `<owner>/<uid>`.
pub(super) fn gun_page_key(slug: &str) -> String {
    format!("published-gun:{}", slug.trim().to_lowercase())
}

/// Where the library remembers that an app uses someone else's data on GUN (shared with
/// this account as a member): `<owner>/<uid>`.
pub(super) fn gun_app_key(id: i64) -> String {
    format!("gun-space:{id}")
}

/// What the app's `tinker-shared` block declares, for the Publish dialog and the draft.
fn shared_of(html: &str) -> Option<Value> {
    let (_, html) = crate::appfile::decode(html);
    tinker_core::shared::find(&html).map(|m| match m {
        Ok(m) => json!({ "collections": m }),
        Err(e) => json!({ "error": e }),
    })
}

/// Where the library remembers which page an app was last published as.
fn app_page_key(id: i64) -> String {
    format!("published-app:{id}")
}

/// The page app `id` was last published as, while it is still published from it. Kept
/// in memory too: an app that watches its shared data asks every few seconds.
fn page_of(state: &AppState, id: i64) -> Option<String> {
    static KNOWN: OnceLock<Mutex<HashMap<i64, String>>> = OnceLock::new();
    let known = KNOWN.get_or_init(Default::default);
    if let Some(slug) = known.lock().unwrap().get(&id) {
        if state.cache.meta_get(&page_key(slug)).as_deref() == Some(&id.to_string()) {
            return Some(slug.clone());
        }
    }
    let slug = state.cache.meta_get(&app_page_key(id))?;
    let ok = state.cache.meta_get(&page_key(&slug)).as_deref() == Some(&id.to_string());
    let mut known = known.lock().unwrap();
    if ok {
        known.insert(id, slug.clone());
        Some(slug)
    } else {
        known.remove(&id);
        None
    }
}

/// One picture the page may carry, for the Publish dialog.
#[derive(Serialize)]
pub struct PictureChoice {
    /// Where it comes from (`publish_pictures::Source::key`): what the dialog sends back.
    key: String,
    /// `file`, `folder` or `web`.
    kind: &'static str,
    name: String,
    /// Bytes; `None` for a picture from the web until it is fetched (its thumbnail).
    size: Option<i64>,
    checked: bool,
}

fn choice(state: &AppState, source: &pictures::Source, checked: bool) -> PictureChoice {
    PictureChoice {
        key: source.key(),
        kind: source.kind(),
        name: source.label(),
        size: source.known_size(state),
        checked,
    }
}

/// What the Publish dialog needs: who you are on the web, what is published, and the
/// app on screen.
#[tauri::command]
pub async fn publish_status(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<PublishStatus> {
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    let app = state
        .cache
        .get(id)
        .map_err(|e| e.to_string())?
        .ok_or("That app is no longer in the library.")?;
    let api = publish_api(&state)?;
    let gun = api.gun().is_some();
    // Whether the server keeps pictures apart from the pages: an older one answers 404.
    let (info, kept) = tauri::async_runtime::spawn_blocking(move || {
        let info = api.site_me().map_err(|e| e.to_string())?;
        let kept = matches!(api.site_files_missing(&[]), Ok(Some(_)));
        Ok::<_, String>((info, kept))
    })
    .await
    .map_err(|e| e.to_string())??;
    let SiteInfo {
        handle,
        site,
        pages,
        handle_suggestion,
    } = info;
    // The pictures the code names, and the ones this version of the app showed while it
    // ran here, are the ones the page needs, so they start ticked. A server that keeps
    // pictures takes the ones from shared folders and the web too; an older one cannot,
    // and the dialog says they will be missing. A HEIC photo is made a JPEG now, so the
    // dialog shows the size it will have.
    let version = shown::version_of(&app.html);
    let record = shown::Record::parse(state.cache.meta_get(&shown::record_key(id)).as_deref());
    let mut sources: Vec<pictures::Source> = publish_files::referenced_ids(&app.html)
        .into_iter()
        .filter_map(|id| state.cache.vfile_get(id))
        .filter(pictures::publishable)
        .map(|f| pictures::Source::File(Box::new(f)))
        .collect();
    // An app that finds its picture by name (`files.list`, then the one called
    // `logo.jpg`) names no id; its stored pictures whose names the code holds count too.
    if publish_files::reads_files(&app.html) {
        for f in state
            .cache
            .vfile_list("", "image/", "", 500)
            .map_err(|e| e.to_string())?
        {
            if pictures::publishable(&f)
                && publish_files::names_file(&app.html, &f.name)
                && !sources
                    .iter()
                    .any(|s| matches!(s, pictures::Source::File(x) if x.id == f.id))
            {
                sources.push(pictures::Source::File(Box::new(f)));
            }
        }
    }
    let mut left_out = 0;
    for s in record.of(&version) {
        if !kept && !matches!(s, shown::Shown::File { .. }) {
            left_out += 1;
            continue;
        }
        if let Some(source) = pictures::Source::of_shown(&state, s) {
            if !sources.iter().any(|x| x.key() == source.key()) {
                sources.push(source);
            }
        }
    }
    let mut choices: Vec<PictureChoice> = Vec::new();
    for source in &sources {
        let mut c = choice(&state, source, true);
        if matches!(source, pictures::Source::File(f) if pictures::is_heic_file(f)) {
            if let Ok(r) = pictures::ready(&state, source).await {
                c.size = Some(r.bytes.len() as i64);
            }
        }
        choices.push(c);
    }
    // An app that reads stored files without naming one (it picks at run time) would show
    // nothing online, so the person chooses; nothing is ticked, as these may be private.
    let choose = choices.is_empty() && publish_files::reads_files(&app.html);
    if choose {
        choices = state
            .cache
            .vfile_list("", "image/", "", 500)
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(pictures::publishable)
            .map(|f| choice(&state, &pictures::Source::File(Box::new(f)), false))
            .collect();
    }
    Ok(PublishStatus {
        shared: shared_of(&app.html),
        gun,
        handle_suggestion,
        pictures: choices,
        choose,
        left_out,
        kept,
        limit: if kept {
            publish_files::KEPT_MAX_TOTAL
        } else {
            publish_files::MAX_TOTAL
        },
        handle,
        suggested: slugify(&app.title),
        title: app.title,
        pages,
        site,
    })
}

/// Choose (or change, while nothing is published) your handle.
#[tauri::command]
pub async fn publish_set_handle(
    state: State<'_, AppState>,
    token: String,
    handle: String,
) -> CmdResult<String> {
    state.check(&token)?;
    let api = publish_api(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        api.site_set_handle(&handle).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// A picture as a data URL, for the thumbnails in the Publish dialog: the one `key` names
/// (`PictureChoice::key`), made ready as the page would carry it.
#[tauri::command]
pub async fn publish_picture_preview(
    state: State<'_, AppState>,
    token: String,
    key: String,
) -> CmdResult<String> {
    state.check(&token)?;
    let source = pictures::Source::parse(&state, &key)?;
    let ready = pictures::ready(&state, &source).await?;
    publish_files::preview(&ready.bytes)
}

/// The chosen pictures, made ready, in the order chosen.
async fn chosen(state: &AppState, keys: &[String]) -> Result<Vec<pictures::Ready>, String> {
    let mut ready = Vec::new();
    for key in keys {
        let source = pictures::Source::parse(state, key)?;
        ready.push(pictures::ready(state, &source).await?);
    }
    Ok(ready)
}

/// The keys the dialog sent: `pictures`, or, from an older dialog, stored files by id.
fn chosen_keys(pictures: Option<Vec<String>>, files: Option<Vec<i64>>) -> Vec<String> {
    pictures.unwrap_or_else(|| {
        files
            .unwrap_or_default()
            .into_iter()
            .map(|id| format!("file:{id}"))
            .collect()
    })
}

/// Publish the app on screen as `slug`, replacing the page already there. `title` is
/// what the page is called in the browser tab; without one the app's title is used.
/// `pictures` are the pictures to carry (`PictureChoice::key`): they are checked, cleaned
/// of metadata and become visible to anyone who opens the page. A server that keeps
/// pictures is sent the ones it does not have yet and the page lists them by SHA-256; an
/// older one gets the stored pictures inside the page (`publish_files`).
/// `gun_owner` is the owner's GUN pub, when the page shares data; the answer then carries
/// `app` (the space's uid) for the dialog to write the rules, the access code and whether it
/// takes answers there.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn publish_current_app(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    slug: String,
    title: Option<String>,
    pictures: Option<Vec<String>>,
    files: Option<Vec<i64>>,
    gun_owner: Option<String>,
) -> CmdResult<PublishedNow> {
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    let app = state
        .cache
        .get(id)
        .map_err(|e| e.to_string())?
        .ok_or("That app is no longer in the library.")?;
    let api = publish_api(&state)?;
    let ready = chosen(&state, &chosen_keys(pictures, files)).await?;
    let key = page_key(&slug);
    let tag = app_tag(&state, id, true);
    let shares = shared_of(&app.html).is_some_and(|v| v.get("collections").is_some());
    let gun_owner = gun_owner.filter(|_| shares && api.gun().is_some());
    let gun_space = gun_owner.clone().zip(tag.clone());
    let uid = tag.clone();
    let page = tauri::async_runtime::spawn_blocking(move || {
        let (_, html) = crate::appfile::decode(&app.html);
        let title = page_title(title.as_deref(), &app.title);
        let (kept, list) = pictures::kept_list(&ready)?;
        let shas: Vec<String> = list.pictures().into_iter().map(|(sha, _)| sha).collect();
        let (html, files) = match api.site_files_missing(&shas).map_err(|e| e.to_string())? {
            Some(missing) => {
                let html = publish_files::list(&html, &list)?;
                for k in kept.iter().filter(|k| missing.contains(&k.sha256)) {
                    api.site_file_put(&k.sha256, &k.bytes)
                        .map_err(|e| e.to_string())?;
                }
                (html, shas)
            }
            None => {
                let inline = pictures::inline_pictures(&ready)?;
                (publish_files::embed(&html, &inline)?, Vec::new())
            }
        };
        let shared = SitePublishShared {
            app: tag.as_deref(),
            gun_owner: gun_owner.as_deref(),
            files: &files,
        };
        api.site_publish(slug.trim(), &title, &html, &shared)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    state.cache.meta_set(&key, &id.to_string());
    state.cache.meta_set(&app_page_key(id), &page.slug);
    match &gun_space {
        Some((owner, uid)) => state
            .cache
            .meta_set(&gun_page_key(&page.slug), &format!("{owner}/{uid}")),
        None => state.cache.meta_delete(&gun_page_key(&page.slug)),
    }
    Ok(PublishedNow {
        page,
        app: uid,
        gun: gun_space.is_some(),
    })
}

/// A picture of the page as a visitor's browser would get it, with its bytes (base64),
/// for the preview to answer the app's calls as the site does.
#[derive(Serialize)]
pub struct VisitorPicture {
    #[serde(flatten)]
    listed: Value,
    data: String,
}

/// The page as a visitor would get it, to try before publishing: `id` is the app (as the
/// site serves it, without the pictures' block) in the preview frame, and `files`,
/// `folders` and `fetched` are the pictures the page would carry, as the site lists them,
/// with their bytes (`public/_tinker/host.js` there).
#[derive(Serialize)]
pub struct VisitorPreview {
    id: String,
    files: Vec<VisitorPicture>,
    folders: Vec<VisitorPicture>,
    fetched: Vec<VisitorPicture>,
}

/// Build the page Publish would send, with the pictures chosen (`pictures`), and serve it
/// in the preview frame. `kept` is the dialog's word that the server keeps pictures
/// (`PublishStatus::kept`). Refused for what publishing would refuse (a picture too large,
/// a page over the limit), with the same reason.
#[tauri::command]
pub async fn publish_preview(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    pictures: Option<Vec<String>>,
    files: Option<Vec<i64>>,
    kept: Option<bool>,
) -> CmdResult<VisitorPreview> {
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    let app = state
        .cache
        .get(id)
        .map_err(|e| e.to_string())?
        .ok_or("That app is no longer in the library.")?;
    let ready = chosen(&state, &chosen_keys(pictures, files)).await?;
    let (_, html) = crate::appfile::decode(&app.html);
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let with_data = |listed: Value, bytes: &[u8]| VisitorPicture {
        listed,
        data: b64(bytes),
    };
    let mut preview = VisitorPreview {
        id: String::new(),
        files: Vec::new(),
        folders: Vec::new(),
        fetched: Vec::new(),
    };
    if kept.unwrap_or(false) {
        let (kept, list) = pictures::kept_list(&ready)?;
        publish_files::list(&html, &list)?;
        let bytes_of = |sha: &str| {
            kept.iter()
                .find(|k| k.sha256 == sha)
                .map(|k| k.bytes.as_slice())
                .unwrap_or_default()
        };
        for f in &list.files {
            preview
                .files
                .push(with_data(json_of(f), bytes_of(&f.sha256)));
        }
        for f in &list.folders {
            preview
                .folders
                .push(with_data(json_of(f), bytes_of(&f.sha256)));
        }
        for f in &list.fetched {
            preview
                .fetched
                .push(with_data(json_of(f), bytes_of(&f.sha256)));
        }
    } else {
        let inline = pictures::inline_pictures(&ready)?;
        publish_files::embed(&html, &inline)?;
        for p in inline {
            let mut v = serde_json::to_value(&p).map_err(|e| e.to_string())?;
            let data = v["data"].as_str().unwrap_or_default().to_string();
            v.as_object_mut().map(|o| o.remove("data"));
            preview.files.push(VisitorPicture { listed: v, data });
        }
    }
    preview.id = state.widgets.insert_preview(html);
    Ok(preview)
}

/// A list entry of the page as JSON.
fn json_of<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or_default()
}

/// A page just published, with what the dialog needs for its shared data on GUN.
#[derive(Serialize)]
pub struct PublishedNow {
    #[serde(flatten)]
    page: SitePage,
    /// The app's lasting id: the uid of its space.
    app: Option<String>,
    /// Its shared data is on GUN: the dialog writes the rules into the space now.
    gun: bool,
}

#[derive(Serialize)]
pub struct PublishedPages {
    pages: Vec<PublishedPage>,
}

#[derive(Serialize)]
pub struct PublishedPage {
    #[serde(flatten)]
    page: SitePage,
    /// The library app the page was published from, while it is still there.
    app_id: Option<i64>,
}

/// What you have published, each page with its address and the library app it came from.
async fn load_pages(state: &AppState) -> CmdResult<Vec<PublishedPage>> {
    let api = publish_api(state)?;
    let info =
        tauri::async_runtime::spawn_blocking(move || api.site_me().map_err(|e| e.to_string()))
            .await
            .map_err(|e| e.to_string())??;
    let SiteInfo {
        handle,
        site,
        mut pages,
        ..
    } = info;
    for p in &mut pages {
        if p.url.is_none() {
            p.url = handle
                .as_ref()
                .map(|h| format!("{}/{}/{}", site.trim_end_matches('/'), h, p.slug));
        }
    }
    let cache = state.cache.clone();
    let keys: Vec<String> = pages.iter().map(|p| page_key(&p.slug)).collect();
    let app_ids = tauri::async_runtime::spawn_blocking(move || page_apps(cache.as_ref(), &keys))
        .await
        .map_err(|e| e.to_string())?;
    Ok(pages
        .into_iter()
        .zip(app_ids)
        .map(|(page, app_id)| PublishedPage { page, app_id })
        .collect())
}

/// The library app behind each page key, while it is still there. With a library on a
/// server every lookup is a request, so they go a few at a time, and whether the apps
/// are still there is one `apps_by_ids` call rather than loading each app.
fn page_apps(cache: &dyn tenkts_store::Store, keys: &[String]) -> Vec<Option<i64>> {
    const AT_ONCE: usize = 8;
    let mut ids: Vec<Option<i64>> = vec![None; keys.len()];
    let per = keys.len().div_ceil(AT_ONCE).max(1);
    std::thread::scope(|s| {
        for (keys, ids) in keys.chunks(per).zip(ids.chunks_mut(per)) {
            s.spawn(move || {
                for (key, id) in keys.iter().zip(ids) {
                    *id = cache.meta_get(key).and_then(|v| v.parse::<i64>().ok());
                }
            });
        }
    });
    let mut wanted: Vec<i64> = ids.iter().flatten().copied().collect();
    wanted.sort_unstable();
    wanted.dedup();
    let live: std::collections::HashSet<i64> = if wanted.is_empty() {
        Default::default()
    } else {
        match cache.apps_by_ids(&wanted) {
            Ok(apps) => apps.into_iter().map(|a| a.id).collect(),
            // Can't tell: rather offer "Open in app" than hide it (opening says what's wrong).
            Err(_) => wanted.into_iter().collect(),
        }
    };
    ids.into_iter()
        .map(|id| id.filter(|id| live.contains(id)))
        .collect()
}

/// Everything you have published, for the View > My published apps card.
#[tauri::command]
pub async fn published_pages(
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<PublishedPages> {
    state.check(&token)?;
    Ok(PublishedPages {
        pages: load_pages(&state).await?,
    })
}

/// The pages published from the app on screen (for the share menu).
#[tauri::command]
pub async fn current_app_pages(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<Vec<PublishedPage>> {
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    Ok(load_pages(&state)
        .await?
        .into_iter()
        .filter(|p| p.app_id == Some(id))
        .collect())
}

/// Open a web address in the system's default browser.
#[tauri::command]
pub async fn open_in_system_browser(
    state: State<'_, AppState>,
    token: String,
    url: String,
) -> CmdResult<()> {
    state.check(&token)?;
    let parsed = tauri::Url::parse(url.trim()).map_err(|_| "That is not a web address.")?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Only web addresses can be opened in the browser.".into());
    }
    crate::files::open_url(parsed.as_str())
}

/// Open a new email (a `mailto:` address) in the system's email app.
#[tauri::command]
pub async fn open_email(state: State<'_, AppState>, token: String, url: String) -> CmdResult<()> {
    state.check(&token)?;
    let parsed = tauri::Url::parse(url.trim()).map_err(|_| "That is not an email address.")?;
    if parsed.scheme() != "mailto" {
        return Err("Only email addresses can be opened in the email app.".into());
    }
    crate::files::open_url(parsed.as_str())
}

/// Take a published page down. `delete_data` also deletes what its visitors sent; without
/// it the server keeps that for 30 days, for the original app to read.
#[tauri::command]
pub async fn unpublish_page(
    state: State<'_, AppState>,
    token: String,
    slug: String,
    delete_data: Option<bool>,
) -> CmdResult<()> {
    state.check(&token)?;
    let api = publish_api(&state)?;
    let key = page_key(&slug);
    let from = state.cache.meta_get(&key);
    let name = slug.trim().to_string();
    tauri::async_runtime::spawn_blocking(move || {
        api.site_unpublish(&name, delete_data.unwrap_or(false))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    state.cache.meta_delete(&key);
    state.cache.meta_delete(&gun_page_key(&slug));
    if let Some(app) = from {
        let back = format!("published-app:{app}");
        if state
            .cache
            .meta_get(&back)
            .is_some_and(|s| s.eq_ignore_ascii_case(slug.trim()))
        {
            state.cache.meta_delete(&back);
        }
    }
    Ok(())
}

/// `tinker.shared` from the app on screen: where its shared data is, `{gun: {owner, uid}}`,
/// for the host page to answer from its copy (`ui/js/data/desktop.js`); `method` and `args`
/// are what the runtime sent. An app with none (not published, published before it shared
/// anything, or on a server that keeps no shared data) gets `{unpublished: true, app,
/// collections}` instead, and the bridge keeps a draft for it under `app`, the app's lasting
/// id (library ids repeat across libraries and accounts).
#[tauri::command]
pub async fn shared_call(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    method: String,
    args: Value,
) -> CmdResult<Value> {
    state.check(&token)?;
    let id = current_app_id_after_turn(&state, task).await?;
    shared_space(&state, id, method, args).await
}

/// `shared_call` for library app `app_id` in a desktop widget, which the host page
/// answers for it (`deskwidget://shared`): the widget's page runs no data host of its own.
#[tauri::command]
pub async fn shared_call_app(
    state: State<'_, AppState>,
    token: String,
    app_id: i64,
    method: String,
    args: Value,
) -> CmdResult<Value> {
    state.check(&token)?;
    shared_space(&state, app_id, method, args).await
}

async fn shared_space(state: &AppState, id: i64, method: String, args: Value) -> CmdResult<Value> {
    let draft = |state: &AppState| -> CmdResult<Value> {
        let app = state
            .cache
            .get(id)
            .map_err(|e| e.to_string())?
            .ok_or("That app is no longer in the library.")?;
        let tag = app_tag(state, id, true).ok_or("The app has no id.")?;
        let mut out = json!({ "unpublished": true, "app": tag, "collections": {} });
        match shared_of(&app.html) {
            Some(v) if v.get("error").is_some() => out["error"] = v["error"].clone(),
            Some(v) => out["collections"] = v["collections"].clone(),
            None => {}
        }
        Ok(out)
    };
    // Data on GUN: the host page answers from its own copy (`ui/js/data/desktop.js`).
    let gun_space = page_of(state, id)
        .and_then(|slug| state.cache.meta_get(&gun_page_key(&slug)))
        .or_else(|| state.cache.meta_get(&gun_app_key(id)));
    if let Some((owner, uid)) = gun_space.as_deref().and_then(|s| s.split_once('/')) {
        return Ok(json!({ "gun": { "owner": owner, "uid": uid } }));
    }
    let Some(slug) = page_of(state, id) else {
        return draft(state);
    };
    // Published, but this library does not know its space yet (a page the server moved
    // there from the old engine, or published from another device): the server says.
    let Ok(api) = publish_api(state) else {
        return draft(state);
    };
    if api.gun().is_none() {
        return draft(state);
    }
    let info =
        tauri::async_runtime::spawn_blocking(move || api.site_me().map_err(|e| e.to_string()))
            .await
            .map_err(|e| e.to_string())??;
    let space = info
        .pages
        .into_iter()
        .find(|p| p.slug.eq_ignore_ascii_case(&slug))
        .and_then(|p| p.gun);
    match space {
        Some(space) => {
            state.cache.meta_set(
                &gun_page_key(&slug),
                &format!("{}/{}", space.owner, space.uid),
            );
            let _ = (method, args);
            Ok(json!({ "gun": { "owner": space.owner, "uid": space.uid } }))
        }
        None => draft(state),
    }
}

#[cfg(test)]
mod tests {
    use super::pictures::{is_heic_file, page_name, publishable};
    use super::*;

    fn file(name: &str, mime: &str) -> tenkts_store::files::VFile {
        tenkts_store::files::VFile {
            id: 150,
            name: name.into(),
            folder_id: None,
            mime: mime.into(),
            kind: "image".into(),
            size: 1,
            sha256: String::new(),
            description: String::new(),
            tags: Vec::new(),
            source: String::new(),
            source_path: None,
            original_modified_at: None,
            created_at: 0,
            updated_at: 0,
            last_opened_at: None,
            open_count: 0,
        }
    }

    #[test]
    fn a_heic_photo_is_published_as_a_jpg() {
        for (name, mime) in [
            ("IMG_1234.HEIC", "application/octet-stream"),
            ("faial.heif", "image/heif"),
            ("photo", "image/heic"),
        ] {
            let f = file(name, mime);
            assert!(is_heic_file(&f) && publishable(&f), "{name}");
        }
        assert_eq!(
            page_name(&file("IMG_1234.HEIC", "image/heic")),
            "IMG_1234.jpg"
        );
        let png = file("cat.png", "image/png");
        assert!(!is_heic_file(&png) && publishable(&png));
        assert_eq!(page_name(&png), "cat.png");
        assert!(!publishable(&file("notes.txt", "text/plain")));
    }

    #[test]
    fn heic_is_told_by_its_bytes() {
        let heic = b"\0\0\0\x18ftypheic\0\0\0\0mif1heic";
        assert!(crate::commands::vfiles::is_heic(heic));
        assert!(!crate::commands::vfiles::is_heic(
            b"\0\0\0\x1cftypavif\0\0\0\0"
        ));
        assert!(!crate::commands::vfiles::is_heic(&[0xFF, 0xD8, 0xFF, 0xE0]));
        assert!(!crate::commands::vfiles::is_heic(b"ftyp"));
    }

    #[test]
    fn pages_find_their_apps_while_they_are_there() {
        use tenkts_store::SqliteStore;
        let db = SqliteStore::in_memory();
        let kept = db
            .insert_app("p", "Kept", "<p>a</p>", "x", "m", "en")
            .unwrap();
        let gone = db
            .insert_app("q", "Gone", "<p>b</p>", "x", "m", "en")
            .unwrap();
        db.delete_app(gone).unwrap();
        db.meta_set(&page_key("kept"), &kept.to_string());
        db.meta_set(&page_key("gone"), &gone.to_string());
        db.meta_set(&page_key("junk"), "not a number");
        let mut keys: Vec<String> = ["kept", "gone", "junk", "none"].map(page_key).to_vec();
        for i in 0..30 {
            keys.push(page_key(&format!("more{i}")));
        }
        keys.push(page_key("kept"));
        let ids = page_apps(&db, &keys);
        assert_eq!(ids.len(), keys.len());
        assert_eq!(&ids[..4], &[Some(kept), None, None, None]);
        assert_eq!(ids.last(), Some(&Some(kept)));
        assert_eq!(page_apps(&db, &[]), Vec::<Option<i64>>::new());
    }
}
