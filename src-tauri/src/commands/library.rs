//! The library of saved apps: listing, the library cache, prompt suggestions, and deleting apps
//! (with undo, the deleted list, restore and purge).

use super::app_files::{
    capture_screen, insert_app, save_to_library, show_fresh, show_in_window, Opened, Screen,
};
use super::{current_app_id, CmdResult};
use crate::state::{AppState, TaskId};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

#[tauri::command]
pub fn list_apps(
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Vec<crate::cache::AppSummary>> {
    state.check(&token)?;
    state.cache.list_apps().map_err(|e| e.to_string())
}

/// The most recently used apps, with only the first request of each. A server from
/// before these has only the whole list.
fn briefs(
    cache: &impl tenkts_store::Store,
    limit: usize,
) -> Result<Vec<crate::cache::AppSummary>, tenkts_store::db::Error> {
    cache.app_briefs(limit).or_else(|_| {
        let mut all = cache.list_apps()?;
        all.truncate(limit);
        Ok(all)
    })
}

/// `briefs`, for what shows a list of apps. Off the main thread: on a server library
/// this is a request. Without `limit`, all of them.
#[tauri::command]
pub async fn list_app_briefs(
    state: State<'_, AppState>,
    token: String,
    limit: Option<usize>,
) -> CmdResult<Vec<crate::cache::AppSummary>> {
    state.check(&token)?;
    let cache = state.cache.clone();
    tauri::async_runtime::spawn_blocking(move || briefs(&cache, limit.unwrap_or(1_000_000)))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// One page of My Apps. A server from before pages has only the whole list.
#[tauri::command]
pub async fn list_apps_page(
    state: State<'_, AppState>,
    token: String,
    query: tenkts_store::AppsQuery,
) -> CmdResult<tenkts_store::AppsPage> {
    state.check(&token)?;
    let cache = state.cache.clone();
    tauri::async_runtime::spawn_blocking(move || {
        cache.apps_page(&query).or_else(|_| {
            let known = cache.categories().unwrap_or_default();
            Ok(query.page_of(cache.list_apps()?, &known))
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e: tenkts_store::db::Error| e.to_string())
}

/// The fingerprint of each picture, by app id, to fetch only the ones not kept here.
/// A server from before these answers an error: `app_thumbs` without ids then.
#[tauri::command]
pub async fn app_thumb_revs(
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<std::collections::HashMap<i64, String>> {
    state.check(&token)?;
    let cache = state.cache.clone();
    tauri::async_runtime::spawn_blocking(move || cache.app_thumb_revs())
        .await
        .map_err(|e| e.to_string())?
        .map(|t| t.into_iter().collect())
        .map_err(|e| e.to_string())
}

/// The pictures of the apps that have one, by app id: only those of `ids` when
/// given (the menu shows a few), otherwise all. Off the main thread, as the
/// library may be a server.
#[tauri::command]
pub async fn app_thumbs(
    state: State<'_, AppState>,
    token: String,
    ids: Option<Vec<i64>>,
) -> CmdResult<std::collections::HashMap<i64, String>> {
    state.check(&token)?;
    let cache = state.cache.clone();
    tauri::async_runtime::spawn_blocking(move || match ids {
        Some(ids) => ids
            .into_iter()
            .filter_map(|id| cache.app_thumb(id).transpose().map(|t| t.map(|t| (id, t))))
            .collect::<Result<_, _>>(),
        None => cache.app_thumbs().map(|t| t.into_iter().collect()),
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_app(state: State<'_, AppState>, token: String, id: i64) -> CmdResult<bool> {
    state.check(&token)?;
    state.cache.delete_app(id).map_err(|e| e.to_string())
}

/// The ids of the categories an app can be in, in display order.
#[tauri::command]
pub fn list_categories(state: State<'_, AppState>, token: String) -> CmdResult<Vec<String>> {
    state.check_anyone(&token)?;
    state.cache.categories().map_err(|e| e.to_string())
}

/// `/citations`: the title of the app on screen and the sources it cites (the
/// array saved by `set_citations`; empty when it cites none).
#[tauri::command]
pub fn app_citations(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<serde_json::Value> {
    state.check_anyone(&token)?;
    let id = current_app_id(&state, task)?;
    let title = state
        .cache
        .meta(id)
        .map_err(|e| e.to_string())?
        .map(|(title, _)| title)
        .unwrap_or_default();
    let citations = state
        .cache
        .app_citations(id)
        .map_err(|e| e.to_string())?
        .and_then(|c| serde_json::from_str::<serde_json::Value>(&c).ok())
        .filter(serde_json::Value::is_array)
        .unwrap_or_else(|| serde_json::json!([]));
    Ok(serde_json::json!({ "title": title, "citations": citations }))
}

/// Put an app in one of the categories in the `categories` table.
#[tauri::command]
pub fn set_app_category(
    state: State<'_, AppState>,
    token: String,
    id: i64,
    category: String,
) -> CmdResult<bool> {
    state.check(&token)?;
    state
        .cache
        .set_app_category(id, &category)
        .map_err(|e| e.to_string())
}

/// Put the app on screen in a category (picked as it is made public).
#[tauri::command]
pub fn set_current_app_category(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    category: String,
) -> CmdResult<bool> {
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    state
        .cache
        .set_app_category(id, &category)
        .map_err(|e| e.to_string())
}

#[derive(Serialize)]
pub struct Cached {
    title: String,
    added: bool,
}

/// Put what is on screen into the library (no file).
#[tauri::command]
pub fn save_to_cache(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    screen: Screen,
) -> CmdResult<Cached> {
    state.check(&token)?;
    let (title, prompt, html) = capture_screen(&state, task, screen)?;
    let (_, added) = save_to_library(&state, &prompt, &title, &html)?;
    Ok(Cached { title, added })
}

/// Show a saved app as a fresh conversation; on a screen with several
/// windows, in `window` (the selected one), and the others stay.
#[tauri::command]
pub async fn open_from_cache(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    id: i64,
    window: Option<usize>,
) -> CmdResult<Opened> {
    state.check(&token)?;
    if state.task(task).is_busy() {
        return Err("Still working on the previous request. Press Esc to stop it.".into());
    }
    let hit = state
        .cache
        .get(id)
        .map_err(|e| e.to_string())?
        .ok_or("That app is no longer in the library.")?;
    let prompt = state
        .cache
        .meta(id)
        .ok()
        .flatten()
        .map(|(_, p)| p.split(" → ").next().unwrap_or_default().to_string())
        .unwrap_or_default();
    let title = hit.title.clone();
    show_in_window(
        &app,
        &state,
        task,
        hit,
        &prompt,
        "Opened from your library.",
        window,
    )
    .await?;
    Ok(Opened {
        title,
        prompt,
        path: String::new(),
    })
}

/// The library id of the app a task shows, if any (so set-aside tasks can come
/// back after a restart). Errs while the task is working.
#[tauri::command]
pub fn task_app(state: State<'_, AppState>, token: String, task: TaskId) -> CmdResult<Option<i64>> {
    state.check(&token)?;
    let t = state.task(task);
    let convo = t.conversation.try_lock().map_err(|_| "busy".to_string())?;
    Ok(convo.app.as_ref().map(|(id, _)| *id))
}

#[derive(Serialize)]
pub struct SuggestData {
    /// Distinct earlier prompts, newest first (also used for ↑/↓ history).
    prompts: Vec<String>,
    apps: Vec<crate::cache::AppSummary>,
}

/// Everything the composer needs to suggest completions locally. Off the main
/// thread: on a server library these are requests.
#[tauri::command]
pub async fn get_suggest_data(state: State<'_, AppState>, token: String) -> CmdResult<SuggestData> {
    state.check(&token)?;
    let cache = state.cache.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Ok(SuggestData {
            prompts: cache.recent_prompts(500).map_err(|e| e.to_string())?,
            apps: briefs(&cache, 1_000_000).map_err(|e| e.to_string())?,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// `/prompts-show`: earlier requests with their follow-ups, the latest conversation first.
#[tauri::command]
pub fn get_prompt_threads(
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Vec<crate::cache::PromptThread>> {
    state.check(&token)?;
    state.cache.prompt_threads(500).map_err(|e| e.to_string())
}

/// `/prompts-show`: forget an earlier prompt (all the times it was asked), and
/// with `thread` the follow-ups asked after it too.
#[tauri::command]
pub fn delete_prompt(
    state: State<'_, AppState>,
    token: String,
    text: String,
    thread: bool,
) -> CmdResult<usize> {
    state.check(&token)?;
    state
        .cache
        .delete_prompt(&text, thread)
        .map_err(|e| e.to_string())
}

/// `/app-delete`: delete the app on screen (it can be restored). If an older
/// version is left, it becomes the app on screen.
#[tauri::command]
pub async fn delete_current_app(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<crate::cache::DeleteOutcome> {
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    let out = state
        .cache
        .delete_current(id)
        .map_err(|e| e.to_string())?
        .ok_or("That app is no longer in the library.")?;
    if let Some(number) = out.promoted {
        show_saved_again(
            &app,
            &state,
            task,
            id,
            &format!("Deleted. Version {number} is now the current app."),
        )
        .await;
    }
    Ok(out)
}

/// Rename the app on screen; returns the title kept (tidied: one line, at most 80 characters).
#[tauri::command]
pub fn rename_current_app(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    title: String,
) -> CmdResult<String> {
    state.check(&token)?;
    let title = crate::cache::clean_title(&title, "", "");
    if title.is_empty() {
        return Err("The name cannot be empty.".into());
    }
    let id = current_app_id(&state, task)?;
    if !state
        .cache
        .set_app_title(id, &title)
        .map_err(|e| e.to_string())?
    {
        return Err("That app is no longer in the library.".into());
    }
    Ok(title)
}

/// App > Lock and Edit (`/app-lock`, `/app-edit`):
/// a locked (completed) app stays as it is, errors and all, until App > Edit unlocks it.
/// Returns whether it is completed now.
#[tauri::command]
pub fn set_current_app_completed(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    completed: bool,
) -> CmdResult<bool> {
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    if !state
        .cache
        .set_app_completed(id, completed)
        .map_err(|e| e.to_string())?
    {
        return Err("That app is no longer in the library.".into());
    }
    Ok(completed)
}

/// Whether the app on screen is marked completed (`false` with none). Waits for a
/// turn that is still saving it, as the page asks the moment an app is shown.
#[tauri::command]
pub async fn current_app_completed(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<bool> {
    state.check(&token)?;
    let Ok(id) = super::current_app_id_after_turn(&state, task).await else {
        return Ok(false);
    };
    state.cache.app_completed(id).map_err(|e| e.to_string())
}

/// `/app-duplicate`: copy the app on screen into the library under a new name
/// (its layout, citations and picture come along, its versions do not).
#[tauri::command]
pub fn duplicate_current_app(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    title: String,
) -> CmdResult<Duplicated> {
    state.check(&token)?;
    let title = crate::cache::clean_title(&title, "", "");
    if title.is_empty() {
        return Err("The name cannot be empty.".into());
    }
    let id = current_app_id(&state, task)?;
    let gone = || "That app is no longer in the library.".to_string();
    let hit = state
        .cache
        .get(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(gone)?;
    let (old_title, prompt) = state
        .cache
        .meta(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(gone)?;
    if title.to_lowercase() == old_title.trim().to_lowercase() {
        return Err("Give the copy a different name.".into());
    }
    let copy = insert_app(&state, &prompt, &title, &hit.html)?;
    let cache = &state.cache;
    let copied = (|| -> Result<(), String> {
        cache
            .set_windows(copy, &hit.windows)
            .map_err(|e| e.to_string())?;
        if let Some(c) = cache.app_citations(id).map_err(|e| e.to_string())? {
            cache
                .set_app_citations(copy, &c)
                .map_err(|e| e.to_string())?;
        }
        if let Some(t) = cache.app_thumb(id).map_err(|e| e.to_string())? {
            cache
                .set_app_thumb(copy, Some(&t))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    })();
    if let Err(e) = copied {
        eprintln!("TenKts: copied app {id} as {copy} without all its extras: {e}");
    }
    Ok(Duplicated { id: copy, title })
}

#[derive(Serialize)]
pub struct Duplicated {
    id: i64,
    title: String,
}

/// The App menu's View source...: the HTML of the app on screen, laid out to read
/// (`tinker_core::pretty`). Explain numbers this same text, so its lines match.
#[tauri::command]
pub fn current_app_source(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<String> {
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    let (_, _, html, _) = state
        .cache
        .app_source(id, None)
        .map_err(|e| e.to_string())?
        .ok_or("That app is no longer in the library.")?;
    Ok(tinker_core::pretty::html(&html))
}

/// View source's Save: the code as edited there becomes a new version of the app on screen, and
/// the current one, shown as a fresh conversation. `None` when it is the same as the app now.
#[tauri::command]
pub async fn save_current_app_source(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    html: String,
) -> CmdResult<Option<Opened>> {
    state.check(&token)?;
    if html.trim().is_empty() {
        return Err("The code cannot be empty.".into());
    }
    let id = current_app_id(&state, task)?;
    let gone = || "That app is no longer in the library.".to_string();
    let changed = state
        .cache
        .edit_app(id, "Edited the code", &html, None)
        .map_err(|e| e.to_string())?
        .ok_or_else(gone)?;
    if !changed {
        return Ok(None);
    }
    let (_, _, _, number) = state
        .cache
        .app_source(id, None)
        .map_err(|e| e.to_string())?
        .ok_or_else(gone)?;
    let hit = state
        .cache
        .get(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(gone)?;
    let prompt = state
        .cache
        .meta(id)
        .ok()
        .flatten()
        .map(|(_, p)| p.split(" → ").next().unwrap_or_default().to_string())
        .unwrap_or_default();
    let title = hit.title.clone();
    show_fresh(
        &app,
        &state,
        task,
        hit,
        &prompt,
        &format!("Your changes to the code are saved as version {number}, now the current app."),
    )
    .await;
    Ok(Some(Opened {
        title,
        prompt,
        path: String::new(),
    }))
}

/// View source's Explain: the model's walk through the code of the app on screen, in `language`.
/// The code goes numbered, so the explanation can point at lines the viewer shows. While it is
/// written, `explain://text` carries `{ id: stream, text }` with all of it so far.
#[tauri::command]
pub async fn explain_current_app(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    language: Option<String>,
    stream: String,
) -> CmdResult<String> {
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    let (title, prompt, html, _) = state
        .cache
        .app_source(id, None)
        .map_err(|e| e.to_string())?
        .ok_or("That app is no longer in the library.")?;
    let client = state.client(true, Some(&state.task(task)))?;
    // Laid out as View source shows it, so the explanation's line numbers point at its lines.
    let html = tinker_core::pretty::html(&html);
    let question = tinker_core::prompt::explain_question(&title, &prompt, &html);
    // The app's request and code may hold personal data: scrubbed and logged
    // when privacy is on and the model is elsewhere.
    let guard = crate::privacy::guards(&state, &client);
    let question = if guard {
        let q = crate::privacy::scrub(&state, &question)?;
        crate::privacy::record(&state, task, "explain", "", &client, &q);
        q
    } else {
        question
    };
    let system = tinker_core::prompt::explain_system(language.as_deref().unwrap_or(""));
    // The whole text so far goes each time: with privacy on, a scrubbed value can be split
    // across pieces, and only the text as a whole reverses cleanly.
    let mut so_far = String::new();
    let mut on_text = |piece: &str| {
        so_far.push_str(piece);
        let text = if guard {
            crate::privacy::reverse(&state, &so_far)
        } else {
            so_far.clone()
        };
        let _ = app.emit(
            "explain://text",
            serde_json::json!({ "id": stream, "text": text }),
        );
    };
    let reply = client
        .complete_streaming(&system, &question, &mut on_text)
        .await
        .map_err(|e| e.to_string())?;
    Ok(crate::privacy::reverse(&state, &reply).trim().to_string())
}

/// Ask the model for a short name for the app on screen.
#[tauri::command]
pub async fn suggest_app_name(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
) -> CmdResult<String> {
    state.check(&token)?;
    let id = current_app_id(&state, task)?;
    let (title, prompt, html, _) = state
        .cache
        .app_source(id, None)
        .map_err(|e| e.to_string())?
        .ok_or("That app is no longer in the library.")?;
    let client = state.client(true, Some(&state.task(task)))?;
    let html: String = html.chars().take(6_000).collect();
    let question = format!(
        "Current name: {title}
What it was built for: {prompt}

Start of its code:
{html}"
    );
    // The app's request and code may hold personal data: scrubbed and logged
    // when privacy is on and the model is elsewhere.
    let guard = crate::privacy::guards(&state, &client);
    let question = if guard {
        let q = crate::privacy::scrub(&state, &question)?;
        crate::privacy::record(&state, task, "name", "", &client, &q);
        q
    } else {
        question
    };
    let reply = client
        .quick(
            "You name small apps. Reply with one short, descriptive name of two to four words, in the language of the request the app was built for. No quotes, no punctuation at the end, nothing else.",
            &question,
        )
        .await
        .map_err(|e| e.to_string())?;
    let reply = crate::privacy::reverse(&state, &reply);
    let name = crate::cache::clean_title(&reply, "", "");
    if name.is_empty() {
        return Err("The model did not suggest a name.".into());
    }
    Ok(name)
}

/// Save a screenshot of the app on screen as its picture (shown in /discover once it is public).
#[tauri::command]
pub fn set_current_app_thumb(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    thumb: String,
) -> CmdResult<()> {
    state.check(&token)?;
    if !thumb.starts_with("data:image/") || thumb.len() > 300_000 {
        return Err("That screenshot cannot be saved.".into());
    }
    let id = current_app_id(&state, task)?;
    if !state
        .cache
        .set_app_thumb(id, Some(&thumb))
        .map_err(|e| e.to_string())?
    {
        return Err("That app is no longer in the library.".into());
    }
    Ok(())
}

/// Undo `/app-delete` and show the restored app.
#[tauri::command]
pub async fn undo_delete_app(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    app_id: i64,
    version_id: Option<i64>,
) -> CmdResult<Opened> {
    state.check(&token)?;
    let title = state
        .cache
        .restore_deleted(app_id, version_id)
        .map_err(|e| e.to_string())?
        .ok_or("There is nothing left to restore.")?;
    let prompt = show_saved_again(&app, &state, task, app_id, "Restored.").await;
    Ok(Opened {
        title,
        prompt,
        path: String::new(),
    })
}

/// Show an app from the library as a fresh conversation; returns its first request.
async fn show_saved_again(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    id: i64,
    note: &str,
) -> String {
    let Ok(Some(hit)) = state.cache.get(id) else {
        return String::new();
    };
    let prompt = state
        .cache
        .meta(id)
        .ok()
        .flatten()
        .map(|(_, p)| p.split(" → ").next().unwrap_or_default().to_string())
        .unwrap_or_default();
    show_fresh(app, state, task, hit, &prompt, note).await;
    prompt
}

/// `/purge-deleted-apps`: what was deleted and can still be restored.
#[tauri::command]
pub fn deleted_apps(
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Vec<crate::cache::DeletedItem>> {
    state.check(&token)?;
    state.cache.deleted_items().map_err(|e| e.to_string())
}

/// Bring a deleted app (or version) back without opening it.
#[tauri::command]
pub fn restore_deleted_app(
    state: State<'_, AppState>,
    token: String,
    app_id: i64,
    version_id: Option<i64>,
) -> CmdResult<String> {
    state.check(&token)?;
    state
        .cache
        .restore_deleted(app_id, version_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "There is nothing left to restore.".into())
}

/// Delete one deleted app (or version) for good.
#[tauri::command]
pub fn purge_deleted_app(
    state: State<'_, AppState>,
    token: String,
    app_id: i64,
    version_id: Option<i64>,
) -> CmdResult<bool> {
    state.check(&token)?;
    state
        .cache
        .purge(app_id, version_id)
        .map_err(|e| e.to_string())
}

/// Delete everything that is marked deleted for good.
#[tauri::command]
pub fn purge_all_deleted_apps(state: State<'_, AppState>, token: String) -> CmdResult<usize> {
    state.check(&token)?;
    state.cache.purge_all().map_err(|e| e.to_string())
}
