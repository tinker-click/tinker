//! View > My account (`ui/js/commands/my-account.js`): what the person used of the
//! model, a copy of all their data, and deleting their account on the server. Credit
//! and the billing page are `billing.rs`; deleting apps and files are Settings'
//! `clear_library` and `clear_files`.

use super::{app_files::pick_save_path, auth::forget_session, status, CmdResult, Status};
use crate::state::AppState;
use serde_json::{json, Value};
use std::io::Write;
use tauri::{AppHandle, State};

/// This month's use of the model through the server (`GET /v1/account/usage`), or
/// `null` when nothing is counted: the library on this computer, signed out, or a
/// server too old to say. Providers set up on this computer never reach the server.
#[tauri::command]
pub async fn account_usage(state: State<'_, AppState>, token: String) -> CmdResult<Value> {
    state.check_token(&token)?;
    let Some(api) = state.api.clone().filter(|a| a.is_signed_in()) else {
        return Ok(Value::Null);
    };
    tauri::async_runtime::spawn_blocking(move || api.account_usage())
        .await
        .map_err(|e| e.to_string())?
        .map(|v| v.unwrap_or(Value::Null))
        .map_err(|e| e.to_string())
}

/// A ZIP with all of the person's data (asks where): `library.sqlite`, the whole
/// library, and, with the library on a server, `account.json`, all the server keeps
/// about them besides. The path, or `None` if they cancelled.
#[tauri::command]
pub async fn export_my_data(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<Option<String>> {
    state.check(&token)?;
    let day = crate::prompt::today_utc();
    let Some(path) = pick_save_path(
        &app,
        "Download my data",
        "ZIP archive",
        &["zip"],
        format!("tinker-my-data-{day}.zip"),
    )
    .await?
    else {
        return Ok(None);
    };
    let api = state.api.clone().filter(|a| a.is_signed_in());
    let cache = state.cache.clone();
    let location = cache.location();
    let out = path.clone();
    tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<()> {
        let library = std::env::temp_dir().join(format!("tinker-my-data-{}.sqlite", std::process::id()));
        let account = match &api {
            Some(api) => {
                api.account_library_to(&library)?;
                api.account_data()?
            }
            None => {
                cache.export_to(&library)?;
                json!({ "library": location, "note": "The library is on this computer; nothing about you is kept on a server." })
            }
        };
        let mut z = zip::ZipWriter::new(std::fs::File::create(&out)?);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        z.start_file("account.json", opts)?;
        z.write_all(serde_json::to_string_pretty(&account)?.as_bytes())?;
        z.start_file("library.sqlite", opts)?;
        std::io::copy(&mut std::fs::File::open(&library)?, &mut z)?;
        z.finish()?;
        let _ = std::fs::remove_file(&library);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("Could not save your data: {e}"))?;
    Ok(Some(path.display().to_string()))
}

/// Delete the person's account on the server, with everything that is theirs there, and
/// forget it here. `email` is their address, typed again.
#[tauri::command]
pub async fn delete_account(
    state: State<'_, AppState>,
    token: String,
    email: String,
) -> CmdResult<Status> {
    state.check(&token)?;
    let api = state
        .api
        .clone()
        .filter(|a| a.is_signed_in())
        .ok_or("Sign in to your Tinker server first.")?;
    tauri::async_runtime::spawn_blocking(move || api.delete_account(&email))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    forget_session(&state);
    Ok(status(&state))
}

/// Largest picture the page may hand over, as a data URL (the server keeps 256 KB).
const MAX_AVATAR_URL: usize = 400 * 1024;

/// The person's picture as a `data:` URL for the corner, or `None` when they have none
/// (the page draws the letters of their name) or no account.
#[tauri::command]
pub async fn get_avatar(state: State<'_, AppState>, token: String) -> CmdResult<Option<String>> {
    state.check_token(&token)?;
    // The gallery server is reached the first time on its own thread: it blocks.
    let own = state.api.clone();
    let web = own.is_none() && crate::secrets::web_token().is_some();
    if own.as_ref().is_some_and(|a| !a.is_signed_in()) || (own.is_none() && !web) {
        return Ok(None);
    }
    tauri::async_runtime::spawn_blocking(move || {
        let api = match own {
            Some(api) => api,
            None => super::public::gallery_api(None)?,
        };
        let picture = api.avatar().map_err(|e| e.to_string())?;
        Ok(picture
            .filter(|(mime, _)| matches!(mime.as_str(), "image/png" | "image/jpeg" | "image/webp"))
            .map(|(mime, bytes)| {
                use base64::Engine;
                format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
            }))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Set the person's picture from a `data:` URL (PNG, JPEG or WebP, made small by the page),
/// or remove it with `None`. An `Err` carries the server's reason.
#[tauri::command]
pub async fn set_avatar(
    state: State<'_, AppState>,
    token: String,
    picture: Option<String>,
) -> CmdResult<()> {
    state.check_token(&token)?;
    let decoded = match picture.as_deref() {
        None => None,
        Some(url) => Some(decode_picture(url)?),
    };
    let own = state.api.clone();
    let web = own.is_none() && crate::secrets::web_token().is_some();
    if own.as_ref().is_some_and(|a| !a.is_signed_in()) || (own.is_none() && !web) {
        return Err("Sign in to an account to give it a picture.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let api = match own {
            Some(api) => api,
            None => super::public::gallery_api(None)?,
        };
        match decoded {
            Some((mime, bytes)) => api.set_avatar(&mime, &bytes),
            None => api.remove_avatar(),
        }
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The kind and bytes of a picture in a `data:` URL.
fn decode_picture(url: &str) -> CmdResult<(String, Vec<u8>)> {
    use base64::Engine;
    if url.len() > MAX_AVATAR_URL {
        return Err("The picture is too large.".into());
    }
    let (head, data) = url
        .strip_prefix("data:")
        .and_then(|r| r.split_once(','))
        .ok_or("The picture could not be read.")?;
    let mime = head.strip_suffix(";base64").ok_or("The picture could not be read.")?;
    if !matches!(mime, "image/png" | "image/jpeg" | "image/webp") {
        return Err("The picture must be a PNG, JPEG or WebP image.".into());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|_| "The picture could not be read.")?;
    Ok((mime.to_string(), bytes))
}

#[cfg(test)]
mod avatar_tests {
    use super::decode_picture;

    #[test]
    fn reads_a_data_url() {
        let (mime, bytes) = decode_picture("data:image/png;base64,iVBORw0KGgo=").unwrap();
        assert_eq!(mime, "image/png");
        assert!(bytes.starts_with(b"\x89PNG"));
        assert!(decode_picture("data:image/svg+xml;base64,PHN2Zz4=").is_err());
        assert!(decode_picture("https://example.com/a.png").is_err());
    }
}
