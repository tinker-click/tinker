//! Sending apps to other people on the server (Share > Send to…) and the inbox of the
//! apps they sent you (Share > View Inbox). A sent app reaches your library only
//! when you accept it. Also email about an app, sent by the server (Share > Send by email…).

use super::{current_app_id, CmdResult};
use crate::state::{AppState, TaskId};
use serde::Serialize;
use std::sync::Arc;
use tauri::{AppHandle, State, WebviewWindow};
use tenkts_store::{ApiStore, InboxItem};

/// The library's server, while someone is signed in to it. Only a server has other people.
fn server(state: &AppState) -> CmdResult<Arc<ApiStore>> {
    state
        .api
        .clone()
        .filter(|a| a.is_signed_in())
        .ok_or_else(|| {
            "Sending apps needs a Tinker server: this library is only on this computer.".into()
        })
}

async fn off_thread<T: Send + 'static>(
    f: impl FnOnce() -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

/// Send a copy of the app on screen to the person with address `to`, with an optional note.
#[tauri::command]
pub async fn send_current_app(
    state: State<'_, AppState>,
    token: String,
    task: TaskId,
    to: String,
    note: String,
    gun: Option<String>,
) -> CmdResult<()> {
    state.check(&token)?;
    let api = server(&state)?;
    let id = current_app_id(&state, task)?;
    // `gun`: the app's data is shared with them (Share data with…), as `<owner>/<uid>`.
    let link = gun.clone();
    off_thread(move || {
        api.inbox_send_with_data(&to, id, &note, gun.as_deref())
            .map_err(|e| e.to_string())
    })
    .await?;
    // The sender's own app uses that space from now on too, published or not, so the owner
    // sees what the people it was shared with write (not a draft on this computer).
    if let Some(link) = link.filter(|l| l.contains('/')) {
        state
            .cache
            .meta_set(&super::publish::gun_app_key(id), &link);
    }
    Ok(())
}

/// Email `to` through the library's server, from its address in your name (answers come to you).
#[tauri::command]
pub async fn send_email(
    state: State<'_, AppState>,
    token: String,
    to: Vec<String>,
    subject: String,
    body: String,
) -> CmdResult<()> {
    state.check(&token)?;
    let api = server(&state)?;
    off_thread(move || {
        api.mail_send(&to, &subject, &body)
            .map_err(|e| e.to_string())
    })
    .await
}

/// The apps waiting in your inbox, newest first.
#[tauri::command]
pub async fn inbox_list(
    state: State<'_, AppState>,
    token: String,
    pictures: Option<bool>,
) -> CmdResult<Vec<InboxItem>> {
    state.check(&token)?;
    let api = server(&state)?;
    let pictures = pictures.unwrap_or(true);
    off_thread(move || api.inbox(pictures).map_err(|e| e.to_string())).await
}

/// The picture of an app in your inbox, for the row that comes into view.
#[tauri::command]
pub async fn inbox_thumb(
    state: State<'_, AppState>,
    token: String,
    id: i64,
) -> CmdResult<Option<String>> {
    state.check(&token)?;
    let api = server(&state)?;
    off_thread(move || api.inbox_thumb(id).map_err(|e| e.to_string())).await
}

#[derive(Serialize)]
pub struct Accepted {
    /// The app in your library now.
    app_id: i64,
    title: String,
}

/// Accept an app from your inbox: copy it into your library (it starts out private)
/// and take it out of the inbox. Accepting an app you already have keeps the one you have.
#[tauri::command]
pub async fn inbox_accept(
    state: State<'_, AppState>,
    token: String,
    id: i64,
) -> CmdResult<Accepted> {
    state.check(&token)?;
    let api = server(&state)?;
    let library = state.cache.clone();
    off_thread(move || {
        let sent = api
            .inbox_app(id)
            .map_err(|e| e.to_string())?
            .ok_or("That app is no longer in your inbox.")?;
        let title = sent.item.title.clone();
        let app_id = match library
            .find_by_html(&sent.html)
            .map_err(|e| e.to_string())?
        {
            Some(mine) => mine,
            None => {
                let prompt = if sent.item.prompt.trim().is_empty() {
                    &title
                } else {
                    &sent.item.prompt
                };
                let mine = library
                    .insert_app(prompt, &title, &sent.html, "shared", "", "")
                    .map_err(|e| e.to_string())?;
                library
                    .set_windows(mine, &sent.windows)
                    .map_err(|e| e.to_string())?;
                if let Some(t) = sent
                    .item
                    .thumb
                    .as_deref()
                    .filter(|t| t.starts_with("data:image/"))
                {
                    let _ = library.set_app_thumb(mine, Some(t));
                }
                mine
            }
        };
        // Its data was shared with you: your copy reads and writes the sender's space.
        if let Some(link) = sent.item.gun.as_deref().filter(|l| l.contains('/')) {
            library.meta_set(&super::publish::gun_app_key(app_id), link);
        }
        // The copy is made: a failure to tidy the inbox only leaves the item to decline later.
        let _ = api.inbox_remove(id);
        Ok(Accepted { app_id, title })
    })
    .await
}

/// Decline an app from your inbox: it is thrown away and never reaches your library.
#[tauri::command]
pub async fn inbox_decline(state: State<'_, AppState>, token: String, id: i64) -> CmdResult<()> {
    state.check(&token)?;
    let api = server(&state)?;
    off_thread(move || api.inbox_remove(id).map_err(|e| e.to_string())).await
}

/// New apps reached your inbox (`ui/js/inbox-watch.js`): a system notification when you
/// are in another app. False while the window has the focus, for the app to say so itself.
#[tauri::command]
pub fn notify_inbox(
    app: AppHandle,
    window: WebviewWindow,
    title: String,
    body: String,
) -> CmdResult<bool> {
    if window.is_focused().unwrap_or(true) {
        return Ok(false);
    }
    use tauri_plugin_notification::NotificationExt;
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|e| e.to_string())?;
    Ok(true)
}
