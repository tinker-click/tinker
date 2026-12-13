//! Public apps on a TenKts server: making an app public, /discover, ratings.

use super::app_files::{fresh, show_in_window, Opened};
use super::{current_app_id, CmdResult};
use crate::state::{AppState, TaskId};
use serde::Serialize;
use std::sync::{atomic::Ordering, Arc, Mutex};
use tauri::{AppHandle, State};
use tenkts_store::ApiStore;

/// The server /discover uses when this library is not on one.
pub const GALLERY_URL: &str = "https://app.tinker.click";

static ANON: Mutex<Option<Arc<ApiStore>>> = Mutex::new(None);

/// The library's own server, or else the public gallery (read only, not signed in).
/// Blocking: the first call reaches the gallery server.
pub(super) fn gallery_api(own: Option<Arc<ApiStore>>) -> Result<Arc<ApiStore>, String> {
    if let Some(api) = own {
        return Ok(api);
    }
    let mut kept = ANON.lock().unwrap();
    if let Some(api) = kept.as_ref() {
        return Ok(api.clone());
    }
    // Anonymous, unless someone signed in to a web account earlier.
    let token = crate::secrets::web_token();
    let api = Arc::new(ApiStore::open(GALLERY_URL, token.as_deref()).map_err(|e| e.to_string())?);
    *kept = Some(api.clone());
    Ok(api)
}

/// The library's server while someone is signed in to it. Signed out (the first-run tour),
/// the gallery is browsed anonymously instead of asking for a password.
fn signed_in_api(state: &AppState) -> Option<Arc<ApiStore>> {
    state.api.clone().filter(|a| a.is_signed_in())
}

/// Create an account on the public gallery server (`register`) or sign in to one with an
/// email and password. The library stays on this computer; the account is for the gallery.
/// Returns the signed-in person's email. An `Err` carries the server's reason.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn web_auth_password(
    state: State<'_, AppState>,
    token: String,
    email: String,
    password: String,
    name: String,
    register: bool,
    language: Option<String>,
    invite: Option<String>,
) -> CmdResult<String> {
    // Signing up is how someone gets signed in, so only the token is checked here.
    state.check_token(&token)?;
    let own = state.api.clone();
    let (user, session, login, clarifier, unconfirmed) =
        tauri::async_runtime::spawn_blocking(move || {
            let api = gallery_api(own)?;
            // The email that confirms the address is written in it.
            api.set_language(language.as_deref().unwrap_or_default());
            let user = if register {
                api.register_with_invite(
                    &email,
                    &password,
                    &name,
                    invite.as_deref().unwrap_or_default(),
                )
            } else {
                api.sign_in_with_password(&email, &password)
            }
            .map_err(|e| e.to_string())?;
            // The public server's model login for this person: in memory only.
            let (login, clarifier, unconfirmed) = web_extras(&api);
            Ok::<_, String>((user, api.token(), login, clarifier, unconfirmed))
        })
        .await
        .map_err(|e| e.to_string())??;
    let email = user.email.clone();
    if state.api.is_some() {
        // The library is on this server: this is a full sign-in (account, role, session).
        super::auth::signed_in(&state, &session, user);
    } else {
        *state.web_account.lock().unwrap() = Some(user);
        keep_web_session(&state, &session, login, clarifier, unconfirmed);
    }
    Ok(email)
}

/// What a web account brings along (the server's model login, its clarifier, whether the
/// address awaits confirmation), fetched with the new session in use. Blocking.
pub(super) fn web_extras(
    api: &ApiStore,
) -> (
    Option<tenkts_store::api::ModelLogin>,
    Option<Arc<tinker_core::clarify::Clarifier>>,
    bool,
) {
    (
        crate::state::fetch_model_login(api),
        crate::clarifier::fetch(api),
        api.awaits_confirmation(),
    )
}

/// Signed in to the public server while the library stays here: keep the session and
/// what came with it.
pub(super) fn keep_web_session(
    state: &AppState,
    session: &str,
    login: Option<tenkts_store::api::ModelLogin>,
    clarifier: Option<Arc<tinker_core::clarify::Clarifier>>,
    unconfirmed: bool,
) {
    if let Err(e) = crate::secrets::set_web_token(session) {
        eprintln!("tenkts: could not keep the web session in the OS keychain: {e}");
    }
    *state.model_login.lock().unwrap() = login;
    *state.clarifier.lock().unwrap() = clarifier;
    state.unconfirmed.store(unconfirmed, Ordering::SeqCst);
}

/// Whether the app on screen is shared with the other people on the server.
/// `None` when nothing saved is on screen.
#[tauri::command]
pub async fn current_app_public(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<Option<bool>> {
    // Signed out, an app from the gallery is not in the library: nothing to share (None).
    state.check_anyone(&token)?;
    // Wait for the lock: the UI asks as a turn ends, while the turn still holds it.
    let id = state
        .task(task)
        .conversation
        .lock()
        .await
        .app
        .as_ref()
        .map(|(id, _)| *id);
    let Some(id) = id else {
        return Ok(None);
    };
    state
        .cache
        .app_public(id)
        .map(Some)
        .map_err(|e| e.to_string())
}

/// What the Make public card offers as the gallery's description of the app on
/// screen: the one it was given before, else its first request.
#[tauri::command]
pub fn current_app_description(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<String> {
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    if let Some(d) = state.cache.app_description(id).map_err(|e| e.to_string())? {
        return Ok(d);
    }
    let prompt = state
        .cache
        .meta(id)
        .map_err(|e| e.to_string())?
        .map(|(_, p)| p)
        .unwrap_or_default();
    Ok(prompt
        .split(" → ")
        .next()
        .unwrap_or_default()
        .trim()
        .to_string())
}

/// Share the app on screen with the other people on the server, or keep it
/// private. Only a TenKts server has other people. Making it public also says
/// whether they see the requests that made it (`prompts`, off when left out)
/// and what the gallery says about it (`description`, kept as it was when left out).
#[tauri::command]
pub fn set_current_app_public(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    public: bool,
    thumb: Option<String>,
    prompts: Option<bool>,
    description: Option<String>,
) -> CmdResult<bool> {
    state.check(&token)?;
    if state.api.is_none() {
        return Err("Sharing needs a Tinker server: this library is only on this computer.".into());
    }
    if public && !state.role().creates_apps() {
        return Err("Your account cannot share apps.".into());
    }
    let id = current_app_id(&state, task)?;
    if !state
        .cache
        .set_app_public(id, public)
        .map_err(|e| e.to_string())?
    {
        return Err("That app is no longer in the library.".into());
    }
    if public {
        state
            .cache
            .set_app_prompts_public(id, prompts.unwrap_or(false))
            .map_err(|e| e.to_string())?;
        if let Some(d) = description {
            state
                .cache
                .set_app_description(id, &d)
                .map_err(|e| e.to_string())?;
        }
    }
    // The picture is a nicety: a bad or missing one never blocks sharing.
    let thumb = thumb.filter(|t| t.starts_with("data:image/") && t.len() <= 300_000);
    if public {
        if let Some(t) = thumb {
            let _ = state.cache.set_app_thumb(id, Some(&t));
        }
    }
    Ok(public)
}

/// What `/discover` shows.
#[derive(Serialize)]
pub struct PublicList {
    #[serde(flatten)]
    page: tenkts_store::PublicPage,
    /// The server has ratings on; otherwise no stars are shown.
    ratings: bool,
}

/// `/discover`: one page of the apps people on the server have made public.
#[tauri::command]
pub async fn list_public_apps(
    state: State<'_, AppState>,
    token: String,
    query: tenkts_store::PublicQuery,
) -> CmdResult<PublicList> {
    state.check_anyone(&token)?;
    let own = signed_in_api(&state);
    tauri::async_runtime::spawn_blocking(move || {
        let api = gallery_api(own)?;
        let page = api.public_page(&query).map_err(|e| e.to_string())?;
        Ok(PublicList {
            page,
            ratings: api.ratings_enabled(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// App > Export gallery… (administrators): every public app in the gallery, saved
/// to one zip of app files as Export apps writes them, so Import apps reads it back.
/// Asks where first, then fetches the apps. Returns the path and how many, or
/// `None` if the user cancelled.
#[tauri::command]
pub async fn export_gallery_zip(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Option<GalleryExport>> {
    state.check(&token)?;
    let Some(path) = super::app_files::pick_save_path(
        &app,
        "Export gallery",
        "Zip file",
        &["zip"],
        "Tinker gallery.zip".into(),
    )
    .await?
    else {
        return Ok(None);
    };
    let own = signed_in_api(&state);
    let files = tauri::async_runtime::spawn_blocking(move || {
        let api = gallery_api(own)?;
        let mut listed = Vec::new();
        let mut query = tenkts_store::PublicQuery {
            limit: Some(tenkts_store::PUBLIC_PAGE_MAX),
            ..Default::default()
        };
        loop {
            let page = api.public_page(&query).map_err(|e| e.to_string())?;
            listed.extend(page.apps);
            match page.next {
                Some(next) if query.cursor.as_ref() != Some(&next) => query.cursor = Some(next),
                _ => break,
            }
        }
        let saved = crate::prompt::today_utc();
        let mut taken = std::collections::HashSet::new();
        let mut files = Vec::with_capacity(listed.len());
        for p in listed {
            // Made private or deleted since the list was read.
            let Some(found) = api.public_app(&p.owner, p.id).map_err(|e| e.to_string())? else {
                continue;
            };
            let name = super::app_files::zip_entry_name(&mut taken, &found.title);
            // The first request names it in the library (the gallery chains them with →).
            let prompt = p.prompt.split(" → ").next().unwrap_or_default().trim();
            let meta = crate::appfile::Meta {
                title: found.title,
                prompt: prompt.to_string(),
                saved: saved.clone(),
            };
            files.push((name, crate::appfile::encode(&meta, &found.html)));
        }
        Ok::<_, String>(files)
    })
    .await
    .map_err(|e| e.to_string())??;
    if files.is_empty() {
        return Err("The gallery has no public apps.".into());
    }
    super::app_files::write_apps_zip(&path, &files)?;
    Ok(Some(GalleryExport {
        path: path.display().to_string(),
        n: files.len(),
    }))
}

/// Where `export_gallery_zip` saved the gallery, and how many apps.
#[derive(Serialize)]
pub struct GalleryExport {
    path: String,
    n: usize,
}

/// The picture of a public app, fetched only when the copy kept on this computer is out of date.
#[tauri::command]
pub async fn public_app_thumb(
    state: State<'_, AppState>,
    token: String,
    owner: String,
    id: i64,
) -> CmdResult<Option<String>> {
    state.check_anyone(&token)?;
    let own = signed_in_api(&state);
    tauri::async_runtime::spawn_blocking(move || {
        gallery_api(own)?
            .public_thumb(&owner, id)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The stars and comments people left on a public app.
#[tauri::command]
pub async fn list_app_ratings(
    state: State<'_, AppState>,
    token: String,
    owner: String,
    id: i64,
) -> CmdResult<Vec<tenkts_store::AppRating>> {
    state.check_anyone(&token)?;
    // Not signed in to a server (the public gallery), or the server has ratings
    // off: nobody's ratings are shown.
    let Some(api) = signed_in_api(&state).filter(|a| a.ratings_enabled()) else {
        return Ok(Vec::new());
    };
    tauri::async_runtime::spawn_blocking(move || {
        api.app_ratings(&owner, id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// What the main screen shows under the message box for the app on screen:
/// the public app it was copied from, its average, and your own rating.
#[derive(Serialize)]
pub struct CurrentRating {
    owner: String,
    id: i64,
    rating: f64,
    ratings: i64,
    mine: Option<tenkts_store::AppRating>,
    /// Your own public app: its stars are shown, but you cannot rate it.
    own: bool,
    /// Who made the original, shown as a link to their apps in the gallery.
    /// `None` for your own app, or when the gallery cannot be reached.
    owner_name: Option<String>,
}

/// `None` when the app on screen did not come from someone else's public app
/// (or that app is private again).
#[tauri::command]
pub async fn current_app_rating(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<Option<CurrentRating>> {
    state.check_anyone(&token)?;
    let (local, shared_from) = {
        let t = state.task(task);
        let convo = t.conversation.lock().await;
        (
            convo.app.as_ref().map(|(id, _)| *id),
            convo.shared_from.clone(),
        )
    };
    let Some(api) = signed_in_api(&state) else {
        // Signed out, with a gallery app on screen: its stars from the gallery's list.
        // Rating it asks to sign in (see `rate_public_app`).
        let (Some((owner, id)), Some(_)) = (shared_from, state.api.as_ref()) else {
            return Ok(None);
        };
        return tauri::async_runtime::spawn_blocking(move || {
            let api = gallery_api(None)?;
            if !api.ratings_enabled() {
                return Ok(None);
            }
            let found = api.public_app_info(&owner, id).map_err(|e| e.to_string())?;
            Ok(found.map(|a| CurrentRating {
                owner,
                id,
                rating: a.rating,
                ratings: a.ratings,
                mine: None,
                own: false,
                owner_name: Some(a.owner_name),
            }))
        })
        .await
        .map_err(|e| e.to_string())?;
    };
    if !api.ratings_enabled() {
        return Ok(None);
    }
    let cache = state.cache.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let origin = match local {
            Some(local) => cache.meta_get(&format!("origin.{local}")),
            // Opened signed out, then signed in to rate it: still not in the library.
            None => match shared_from {
                Some((owner, id)) => Some(format!("{owner}/{id}")),
                None => return Ok(None),
            },
        };
        let (owner, id, own) = match origin {
            Some(origin) => {
                let Some((o, i)) = origin
                    .split_once('/')
                    .and_then(|(o, i)| Some((o.to_string(), i.parse::<i64>().ok()?)))
                else {
                    return Ok(None);
                };
                (o, i, false)
            }
            // No origin: it is your own app, which has ratings once it is public.
            None => {
                let Some(local) = local else {
                    return Ok(None);
                };
                if !cache.app_public(local).unwrap_or(false) {
                    return Ok(None);
                }
                let Ok(Some(me)) = api.me() else {
                    return Ok(None);
                };
                (me.id, local, true)
            }
        };
        // A private (or deleted) original answers 404: there is nothing to rate any more.
        let Ok(items) = api.app_ratings(&owner, id) else {
            return Ok(None);
        };
        let n = items.len() as i64;
        let rating = if n == 0 {
            0.0
        } else {
            items.iter().map(|r| r.stars as f64).sum::<f64>() / n as f64
        };
        let owner_name = if own {
            None
        } else {
            api.public_app_info(&owner, id)
                .ok()
                .flatten()
                .map(|a| a.owner_name)
        };
        Ok(Some(CurrentRating {
            owner,
            id,
            rating,
            ratings: n,
            mine: items.into_iter().find(|r| r.mine),
            own,
            owner_name,
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Rate a public app (1 to 5 stars and an optional comment). `stars` 0 withdraws your rating.
#[tauri::command]
pub async fn rate_public_app(
    state: State<'_, AppState>,
    token: String,
    owner: String,
    id: i64,
    stars: i64,
    comment: String,
) -> CmdResult<()> {
    state.check(&token)?;
    let api = state.api.clone().ok_or("Ratings need a Tinker server.")?;
    if !api.ratings_enabled() {
        return Err("Ratings are turned off on this server.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        if stars == 0 {
            api.unrate_app(&owner, id)
        } else {
            api.rate_app(&owner, id, stars, &comment)
        }
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Copy another person's public app into your own library and show it as a
/// fresh conversation. The copy is yours: editing it never changes the original,
/// and it starts out private.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn open_public_app(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    owner: String,
    id: i64,
    prompt: String,
    by: Option<String>,
    thumb: Option<String>,
    window: Option<usize>,
) -> CmdResult<Opened> {
    state.check_anyone(&token)?;
    if state.task(task).is_busy() {
        return Err("Still working on the previous request. Press Esc to stop it.".into());
    }
    let own = signed_in_api(&state);
    let owner_id = owner.clone();
    let found = tauri::async_runtime::spawn_blocking(move || {
        gallery_api(own)?
            .public_app(&owner, id)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??
    .ok_or("That app is no longer public.")?;
    // The gallery lists an app's prompts only when its owner made them public.
    let shared: Vec<String> = prompt
        .split(" → ")
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    let prompt = prompt
        .split(" → ")
        .next()
        .unwrap_or_default()
        .trim()
        .to_string();
    let prompt = if prompt.is_empty() {
        found.title.clone()
    } else {
        prompt
    };
    if !state.is_signed_in() {
        // Signed out (the first-run tour): the library is on the server and cannot take a
        // copy, so the app is only shown. Nothing asks for a password until it is rated.
        let title = found.title.clone();
        fresh(&state, task, &prompt, |convo| {
            let origin = crate::agent::Origin {
                stem: format!("public_{}", crate::state::new_session_id()),
                source: "opened from the public gallery",
                summary: "Opened a shared app.",
                note: "Opened from the gallery of shared apps.",
            };
            crate::agent::show_screen(
                &app,
                &state,
                task,
                convo,
                &found.title,
                &found.html,
                found.windows,
                false,
                &prompt,
                &origin,
            );
            convo.shared_from = Some((owner_id, id));
        })
        .await;
        return Ok(Opened {
            title,
            prompt,
            path: String::new(),
        });
    }
    let mine = match state
        .cache
        .find_by_html(&found.html)
        .map_err(|e| e.to_string())?
    {
        Some(mine) => mine,
        None => {
            let mine = state
                .cache
                .insert_app(&prompt, &found.title, &found.html, "shared", "", "")
                .map_err(|e| e.to_string())?;
            state
                .cache
                .set_windows(mine, &found.windows)
                .map_err(|e| e.to_string())?;
            mine
        }
    };
    let title = found.title.clone();
    // Keep the owner's picture so the copy has a thumbnail in My apps.
    if let Some(t) = thumb.filter(|t| t.starts_with("data:image/") && t.len() <= 300_000) {
        let _ = state.cache.set_app_thumb(mine, Some(&t));
    }
    // Remember whose app this copy is, so it can be rated from the main screen.
    state
        .cache
        .meta_set(&format!("origin.{mine}"), &format!("{owner_id}/{id}"));
    // The owner's public prompts go with the copy, credited to them in its prompts card.
    if !shared.is_empty() {
        let credit = serde_json::json!({ "by": by.unwrap_or_default(), "prompts": shared });
        state
            .cache
            .meta_set(&format!("shared_prompts.{mine}"), &credit.to_string());
    }
    show_in_window(
        &app,
        &state,
        task,
        crate::cache::CachedApp {
            id: mine,
            title: found.title,
            html: found.html,
            windows: found.windows,
        },
        &prompt,
        "Copied from a shared app. It is in your library now.",
        window,
    )
    .await?;
    Ok(Opened {
        title,
        prompt,
        path: String::new(),
    })
}
