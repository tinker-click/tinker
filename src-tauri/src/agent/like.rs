//! `/like-app <name>`: the saved apps a request names, found in the library and
//! given to the model with it (see `tinker_core::like_app`).

use super::activity;
use crate::state::{AppState, TaskId};
use tauri::AppHandle;
use tinker_core::like_app::{self, Match, Named, RefApp};

/// The apps `names` refer to, asking which one was meant when several fit as
/// well. An error stops the request: a name that matches nothing, or a choice
/// left unmade.
pub(super) async fn resolve(
    app: &AppHandle,
    state: &AppState,
    task: TaskId,
    names: &[String],
) -> Result<Vec<RefApp>, String> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let list = state.cache.list_apps().map_err(|e| e.to_string())?;
    let named: Vec<Named> = list
        .iter()
        .map(|a| Named {
            id: a.id,
            title: &a.title,
            prompt: &a.prompt,
        })
        .collect();
    let mut out: Vec<RefApp> = Vec::new();
    for name in names {
        let id = match like_app::resolve(name, &named) {
            Match::One(id) => id,
            Match::Several(ids) => {
                activity(app, task, "Pick the app you meant");
                let options: Vec<_> = ids
                    .iter()
                    .filter_map(|id| list.iter().find(|a| a.id == *id))
                    .collect();
                state
                    .choices
                    .ask_like(app, task, &options, Some(name))
                    .await
                    .ok_or_else(|| format!("Stopped: no app picked for /like-app {name}."))?
            }
            Match::None => {
                return Err(format!(
                    "No saved app matches \"{name}\". Type /like-app and a space to see your apps."
                ))
            }
        };
        if out.iter().any(|r| r.id == id) {
            continue;
        }
        let Some(hit) = state.cache.get(id).map_err(|e| e.to_string())? else {
            return Err(format!("The app \"{name}\" is no longer in the library."));
        };
        let prompt = list
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.prompt.clone())
            .unwrap_or_default();
        out.push(RefApp {
            id,
            title: hit.title,
            prompt,
            html: hit.html,
        });
    }
    Ok(out)
}
