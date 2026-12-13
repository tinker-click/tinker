//! Settings: preferences from /settings and the slash commands, and the system prompt.

use super::{save, status, CmdResult, Status};
use crate::state::AppState;
use serde::Serialize;
use tauri::State;

/// `/mode`: one task at a time, or several (see `Config::multitask`).
#[tauri::command]
pub fn set_multitask(
    state: State<'_, AppState>,
    token: String,
    enabled: bool,
) -> CmdResult<Status> {
    state.check(&token)?;
    {
        let mut cfg = state.config.lock().unwrap();
        cfg.multitask = enabled;
        save(&cfg)?;
    }
    Ok(status(&state))
}

/// `/auto-fix`: let the model repair an app that reports errors.
#[tauri::command]
pub fn set_auto_fix(state: State<'_, AppState>, token: String, enabled: bool) -> CmdResult<Status> {
    state.check(&token)?;
    {
        let mut cfg = state.config.lock().unwrap();
        cfg.auto_fix = enabled;
        save(&cfg)?;
    }
    Ok(status(&state))
}

/// `/coach`: offer questions that improve a short first request.
#[tauri::command]
pub fn set_coach(state: State<'_, AppState>, token: String, enabled: bool) -> CmdResult<Status> {
    state.check(&token)?;
    {
        let mut cfg = state.config.lock().unwrap();
        cfg.coach = enabled;
        save(&cfg)?;
    }
    Ok(status(&state))
}

/// `/settings`: the coach asks its questions as buttons before a short first
/// request is sent, instead of offering them as a suggestion while typing.
#[tauri::command]
pub fn set_coach_ask(
    state: State<'_, AppState>,
    token: String,
    enabled: bool,
) -> CmdResult<Status> {
    state.check(&token)?;
    {
        let mut cfg = state.config.lock().unwrap();
        cfg.coach_ask = enabled;
        save(&cfg)?;
    }
    Ok(status(&state))
}

/// `/settings`: the coach asks the prompt clarifier which of its questions fit
/// a request, instead of only its own rules.
#[tauri::command]
pub fn set_coach_clarifier(
    state: State<'_, AppState>,
    token: String,
    enabled: bool,
) -> CmdResult<Status> {
    state.check(&token)?;
    {
        let mut cfg = state.config.lock().unwrap();
        cfg.coach_clarifier = enabled;
        save(&cfg)?;
    }
    Ok(status(&state))
}

/// `/settings`: long pictures in an app's code go to the model as short
/// placeholders, and come back in what it writes.
#[tauri::command]
pub fn set_stub_app_images(
    state: State<'_, AppState>,
    token: String,
    enabled: bool,
) -> CmdResult<Status> {
    state.check(&token)?;
    {
        let mut cfg = state.config.lock().unwrap();
        cfg.stub_app_images = enabled;
        save(&cfg)?;
    }
    Ok(status(&state))
}

/// `/settings`: how many minutes between checks of the inbox (never fewer than
/// `INBOX_CHECK_MIN`).
#[tauri::command]
pub fn set_inbox_check_minutes(
    state: State<'_, AppState>,
    token: String,
    minutes: u32,
) -> CmdResult<Status> {
    state.check(&token)?;
    {
        let mut cfg = state.config.lock().unwrap();
        cfg.inbox_check_minutes = crate::config::clamp_inbox_check(minutes);
        save(&cfg)?;
    }
    Ok(status(&state))
}

/// `/settings`: the largest a web picture may be in the model's context, in KB
/// (held between `image_fit::WEB_IMAGE_KB_MIN` and `_MAX`).
#[tauri::command]
pub fn set_web_image_kb(state: State<'_, AppState>, token: String, kb: u32) -> CmdResult<Status> {
    state.check(&token)?;
    {
        let mut cfg = state.config.lock().unwrap();
        cfg.web_image_kb = crate::config::clamp_web_image_kb(kb);
        save(&cfg)?;
    }
    Ok(status(&state))
}

/// `/settings` and the sign-up dialog: send errors to the library's server, or not.
/// Token only, since the sign-up dialog sets it before anyone is signed in.
#[tauri::command]
pub fn set_error_reports(
    state: State<'_, AppState>,
    token: String,
    enabled: bool,
) -> CmdResult<Status> {
    state.check_token(&token)?;
    {
        let mut cfg = state.config.lock().unwrap();
        cfg.error_reports = enabled;
        save(&cfg)?;
    }
    crate::report::set_enabled(enabled);
    Ok(status(&state))
}

/// The interface language (`en`, `de`), or `None` to follow the operating system.
#[tauri::command]
pub fn set_language(
    state: State<'_, AppState>,
    token: String,
    language: Option<String>,
) -> CmdResult<Status> {
    state.check(&token)?;
    let language = language.filter(|l| !l.is_empty());
    if let Some(l) = &language {
        if !crate::config::LANGUAGES.iter().any(|(code, _)| code == l) {
            return Err(format!("Unsupported language: {l}"));
        }
    }
    {
        let mut cfg = state.config.lock().unwrap();
        cfg.language = language;
        save(&cfg)?;
    }
    Ok(status(&state))
}

#[derive(Serialize)]
pub struct Settings {
    window_columns: usize,
    saved_apps: i64,
    library_path: String,
    storage: &'static str,
    allowed_hosts: Vec<String>,
    /// Largest file, in megabytes, the person may add to their files themselves
    /// (the server's limit; a local library has only the 25 MB every file has).
    max_upload_mb: f64,
}

fn settings(state: &AppState) -> Settings {
    let window_columns = state.config.lock().unwrap().window_columns;
    Settings {
        allowed_hosts: state.cache.allowed_hosts(),
        window_columns,
        saved_apps: state.cache.count_apps().unwrap_or(0),
        max_upload_mb: state.upload_limit() as f64 / 1048576.0,
        library_path: state.cache.location(),
        storage: state.cache.kind(),
    }
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>, token: String) -> CmdResult<Settings> {
    state.check(&token)?;
    Ok(settings(&state))
}

/// How many windows fill a row of the screen; applies to screens that open
/// their first extra window from now on.
#[tauri::command]
pub fn set_window_columns(
    state: State<'_, AppState>,
    token: String,
    columns: usize,
) -> CmdResult<Settings> {
    state.check(&token)?;
    {
        let mut cfg = state.config.lock().unwrap();
        cfg.window_columns = crate::screen::clamp_columns(columns);
        save(&cfg)?;
    }
    Ok(settings(&state))
}

#[tauri::command]
pub fn clear_library(state: State<'_, AppState>, token: String) -> CmdResult<Settings> {
    state.check(&token)?;
    state.cache.clear_apps().map_err(|e| e.to_string())?;
    Ok(settings(&state))
}

/// How many files and folders the person has stored (Settings > Library > Files).
#[derive(Serialize)]
pub struct FileCount {
    files: usize,
    folders: usize,
}

/// Every stored file's id, and every folder.
fn all_files(
    cache: &dyn tenkts_store::Store,
) -> anyhow::Result<(Vec<i64>, Vec<tenkts_store::files::VFolder>)> {
    let folders = cache.vfolders()?;
    let mut ids: Vec<i64> = cache
        .vfile_folder(None)?
        .into_iter()
        .map(|f| f.id)
        .collect();
    for f in &folders {
        ids.extend(cache.vfile_folder(Some(f.id))?.into_iter().map(|v| v.id));
    }
    Ok((ids, folders))
}

/// Off the main thread, as the library may be a server.
#[tauri::command]
pub async fn count_files(state: State<'_, AppState>, token: String) -> CmdResult<FileCount> {
    state.check(&token)?;
    let cache = state.cache.clone();
    let (ids, folders) = tauri::async_runtime::spawn_blocking(move || all_files(&*cache))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    Ok(FileCount {
        files: ids.len(),
        folders: folders.len(),
    })
}

/// Delete every stored file and folder, for good. Says what is left (nothing,
/// unless a deletion failed part way).
#[tauri::command]
pub async fn clear_files(state: State<'_, AppState>, token: String) -> CmdResult<FileCount> {
    state.check(&token)?;
    let cache = state.cache.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (ids, folders) = all_files(&*cache)?;
        // A top folder takes its subfolders and their files with it.
        for f in folders.iter().filter(|f| f.parent_id.is_none()) {
            cache.vfolder_delete(f.id)?;
        }
        for f in cache.vfile_folder(None)? {
            cache.vfile_delete(f.id)?;
        }
        for id in ids {
            crate::files::forget_copy(id);
        }
        let (ids, folders) = all_files(&*cache)?;
        Ok::<_, anyhow::Error>(FileCount {
            files: ids.len(),
            folders: folders.len(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn revoke_host(state: State<'_, AppState>, token: String, host: String) -> CmdResult<Settings> {
    state.check(&token)?;
    state.approvals.revoke_host(&state.cache, &host);
    Ok(settings(&state))
}

#[derive(Serialize)]
pub struct SystemPrompts {
    prompts: Vec<crate::prompt::PromptEntry>,
    /// The prompt just added, for `copy_system_prompt`.
    created: Option<String>,
    /// Automatic: the prompt clarifier composes each request's prompt from the
    /// parts and tools it needs. Manual: the whole prompt. Kept in the
    /// library, so it follows the user.
    auto: bool,
    /// In the automatic mode, show the parts picked for each request, to change them first.
    review_parts: bool,
}

fn system_prompts(state: &AppState, created: Option<String>) -> SystemPrompts {
    SystemPrompts {
        prompts: crate::prompt::library().list(),
        created,
        auto: crate::prompt::auto_prompt(&*state.cache),
        review_parts: crate::prompt::review_parts(&*state.cache),
    }
}

#[tauri::command]
pub fn list_system_prompts(state: State<'_, AppState>, token: String) -> CmdResult<SystemPrompts> {
    state.check(&token)?;
    Ok(system_prompts(&state, None))
}

/// Make this prompt the one sent with every request.
#[tauri::command]
pub fn set_default_system_prompt(
    state: State<'_, AppState>,
    token: String,
    id: String,
) -> CmdResult<SystemPrompts> {
    state.check(&token)?;
    crate::prompt::library().set_default(&id)?;
    Ok(system_prompts(&state, None))
}

/// A new prompt of the user's, to put together from parts.
#[tauri::command]
pub fn create_system_prompt(
    state: State<'_, AppState>,
    token: String,
    name: String,
) -> CmdResult<SystemPrompts> {
    state.check(&token)?;
    let created = crate::prompt::library().create_new(&name)?;
    Ok(system_prompts(&state, Some(created)))
}

/// A new prompt of the user's, starting from a copy of `id`.
#[tauri::command]
pub fn copy_system_prompt(
    state: State<'_, AppState>,
    token: String,
    id: String,
    name: String,
) -> CmdResult<SystemPrompts> {
    state.check(&token)?;
    let created = crate::prompt::library().copy(&id, &name)?;
    Ok(system_prompts(&state, Some(created)))
}

#[tauri::command]
pub fn rename_system_prompt(
    state: State<'_, AppState>,
    token: String,
    id: String,
    name: String,
) -> CmdResult<SystemPrompts> {
    state.check(&token)?;
    crate::prompt::library().rename(&id, &name)?;
    Ok(system_prompts(&state, None))
}

#[tauri::command]
pub fn delete_system_prompt(
    state: State<'_, AppState>,
    token: String,
    id: String,
) -> CmdResult<SystemPrompts> {
    state.check(&token)?;
    crate::prompt::library().delete(&id)?;
    Ok(system_prompts(&state, None))
}

/// Have the prompt clarifier compose each request's prompt, or send it whole.
#[tauri::command]
pub fn set_prompt_mode(
    state: State<'_, AppState>,
    token: String,
    auto: bool,
) -> CmdResult<SystemPrompts> {
    state.check(&token)?;
    crate::prompt::set_auto_prompt(&*state.cache, auto);
    // Read back, so the card shows what was actually saved.
    Ok(system_prompts(&state, None))
}

#[derive(Serialize)]
pub struct ModelTools {
    /// The tools turned off: not offered, and their prompt sections left out.
    off: Vec<String>,
    /// The tool that cannot be turned off.
    always_on: &'static str,
    /// The tools this build cannot run, not listed (`prompt::UNAVAILABLE_TOOLS`).
    unavailable: &'static [&'static str],
    /// Show the tools picked for each request, to change them first.
    review: bool,
}

/// Kept in the library, so a library on a server brings them to every device.
fn model_tools(state: &AppState) -> ModelTools {
    ModelTools {
        off: crate::prompt::tools_off(&*state.cache),
        always_on: tinker_core::prompts::switches::ALWAYS_ON,
        unavailable: crate::prompt::UNAVAILABLE_TOOLS,
        review: crate::prompt::review_tools(&*state.cache),
    }
}

/// The `/model-tools` switches.
#[tauri::command]
pub fn get_model_tools(state: State<'_, AppState>, token: String) -> CmdResult<ModelTools> {
    state.check(&token)?;
    Ok(model_tools(&state))
}

/// Turn off exactly these tools (all the others on). Takes effect on the next request.
#[tauri::command]
pub fn set_model_tools(
    state: State<'_, AppState>,
    token: String,
    off: Vec<String>,
) -> CmdResult<ModelTools> {
    state.check(&token)?;
    crate::prompt::set_tools_off(&*state.cache, &off);
    // Read back, so the screen shows what was actually saved.
    Ok(model_tools(&state))
}

/// The `/prompt-select-system` toggle (automatic mode only): after each
/// request, show the parts of the prompt the prompt clarifier picked and the
/// others, to turn some on or off before the model is asked.
#[tauri::command]
pub fn set_prompt_parts_review(
    state: State<'_, AppState>,
    token: String,
    review: bool,
) -> CmdResult<SystemPrompts> {
    state.check(&token)?;
    crate::prompt::set_review_parts(&*state.cache, review);
    Ok(system_prompts(&state, None))
}

/// The `/model-tools` toggle: after each request, show the tools the prompt
/// clarifier picked and the others, to turn some on or off before the model is asked.
#[tauri::command]
pub fn set_model_tools_review(
    state: State<'_, AppState>,
    token: String,
    review: bool,
) -> CmdResult<ModelTools> {
    state.check(&token)?;
    crate::prompt::set_review_tools(&*state.cache, review);
    Ok(model_tools(&state))
}

/// One part of a prompt, as the parts editor lists it.
#[derive(Serialize)]
pub struct PromptPart {
    /// The block it is, or none for text of the user's own.
    block: Option<String>,
    /// Its text: the user's, or the block's.
    text: String,
    /// The user's text in place of the block's.
    edited: bool,
}

#[derive(Serialize)]
pub struct PromptParts {
    id: String,
    name: String,
    builtin: bool,
    default: bool,
    parts: Vec<PromptPart>,
    /// Every block there is, to add (with its text, for "Use built-in").
    blocks: Vec<tinker_core::blocks::BlockInfo>,
    /// The generated section every request gets after the parts (read-only).
    environment: String,
    /// The markers a part may hold (`<now/>`…), each with its value now when
    /// it does not depend on the request (`window_count`, `tools`…).
    markers: Vec<MarkerInfo>,
}

#[derive(Serialize)]
pub struct MarkerInfo {
    name: &'static str,
    value: Option<String>,
}

fn prompt_parts(state: &AppState, id: Option<&str>) -> CmdResult<PromptParts> {
    let lib = crate::prompt::library();
    let default = lib.default_id();
    let id = id.unwrap_or(&default).to_string();
    let parts = lib
        .parts(&id)
        .ok_or_else(|| format!("There is no system prompt \"{id}\"."))?;
    Ok(PromptParts {
        name: lib.name(&id).unwrap_or_default(),
        builtin: lib.builtin_text(&id).is_some(),
        default: id == default,
        parts: parts
            .iter()
            .map(|p| PromptPart {
                block: p.block.clone(),
                text: p.text().to_string(),
                edited: p.edited(),
            })
            .collect(),
        blocks: tinker_core::blocks::catalog(),
        environment: crate::prompt::environment(
            &state.cache.folders(),
            &crate::connectors::prompt_section(state),
        ),
        markers: markers(state),
        id,
    })
}

fn markers(state: &AppState) -> Vec<MarkerInfo> {
    let folders = state.cache.folders();
    let model = state
        .client(false, None)
        .map(|c| c.model)
        .unwrap_or_default();
    let values = crate::prompt::marker_values(&crate::prompt::Now {
        folders: &folders,
        theme: "",
        language: "",
        model: &model,
        windows: 0,
        tools: &[],
    });
    tinker_core::markers::MARKERS
        .iter()
        .map(|&name| MarkerInfo {
            name,
            value: (!tinker_core::markers::PER_REQUEST.contains(&name))
                .then(|| {
                    values
                        .iter()
                        .find(|(n, _)| *n == name)
                        .map(|(_, v)| v.clone())
                })
                .flatten()
                .filter(|v| !v.is_empty()),
        })
        .collect()
}

/// The parts a prompt is put together from (the default one when `id` is
/// none), and the blocks there are.
#[tauri::command]
pub fn get_prompt_parts(
    state: State<'_, AppState>,
    token: String,
    id: Option<String>,
) -> CmdResult<PromptParts> {
    state.check(&token)?;
    prompt_parts(&state, id.as_deref())
}

/// Put a prompt together from these parts, in this order: a block as it is
/// (`block`), a block with the user's text (`block` and `text`) or text of
/// the user's own (`text`). The prompt itself is never edited as a whole.
/// Takes effect on the next request.
#[tauri::command]
pub fn set_prompt_parts(
    state: State<'_, AppState>,
    token: String,
    id: String,
    parts: Vec<tinker_core::blocks::Part>,
) -> CmdResult<PromptParts> {
    state.check(&token)?;
    if let Some(b) = parts
        .iter()
        .filter_map(|p| p.block.as_deref())
        .find(|b| tinker_core::blocks::block(b).is_none())
    {
        return Err(format!("There is no block \"{b}\"."));
    }
    crate::prompt::library()
        .save_parts(&id, parts)
        .map_err(|e| format!("Could not save the system prompt: {e}"))?;
    prompt_parts(&state, Some(&id))
}
