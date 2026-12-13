//! Whether a newer version of the app is out: the server announces the desktop
//! app's newest release in `GET /v1/health` (`releases.desktop`, set with
//! `tinker-cli release set` or `TENKTS_SERVER_LATEST_VERSION`), and an older
//! copy is nudged to update. Set `TENKTS_NO_UPDATE_CHECK=1` to never ask.
//!
//! Installing it is separate: the server only says that a version exists. What to
//! install comes from `plugins.updater` in `tauri.conf.json` and must be signed with
//! the updater key (`scripts/sign-update.py`), whichever server made the announcement.

use super::CmdResult;
use crate::state::AppState;
use serde_json::json;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_updater::{Error, Updater, UpdaterExt};
use tenkts_store::api::{Health, Nudge};

/// What installs this copy in place, if anything does. Only a release build the
/// bundler made: not `cargo run` (which on macOS also reads as a bundle), nor the Arch
/// package or the Flatpak (their package manager updates them), nor the Microsoft
/// Store's, which lists no endpoints, nor the Mac App Store's.
fn updater(app: &AppHandle) -> Option<Updater> {
    // The App Store installs updates itself.
    if cfg!(debug_assertions) || cfg!(feature = "appstore") {
        return None;
    }
    tauri::utils::platform::bundle_type()?;
    let handle = app.clone();
    app.updater_builder()
        // On Windows the installer takes over from here, with no clean exit.
        .on_before_exit(move || {
            if let Some(w) = handle.get_webview_window("main") {
                crate::winstate::save(&w.as_ref().window());
            }
        })
        .build()
        .ok()
}

/// Can this copy install an update itself, or only send people to the download page?
#[tauri::command]
pub async fn can_install_update(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<bool> {
    state.check_token(&token)?;
    Ok(updater(&app).is_some())
}

/// Download the newest version, check its signature, install it and restart, so
/// on success this does not return. `false`: nothing to install for this copy
/// (the download page is the way). Progress goes out as `update://progress`.
#[tauri::command]
pub async fn install_update(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<bool> {
    state.check_token(&token)?;
    let Some(updater) = updater(&app) else {
        return Ok(false);
    };
    let update = match updater.check().await {
        Ok(Some(update)) => update,
        // Not published yet (no `latest.json`, or not newer than this copy), or not for
        // this platform: the download page is the way.
        Ok(None)
        | Err(Error::ReleaseNotFound | Error::TargetNotFound(_) | Error::TargetsNotFound(_)) => {
            return Ok(false)
        }
        Err(e) => return Err(e.to_string()),
    };
    let mut done = 0u64;
    update
        .download_and_install(
            |chunk, total| {
                done += chunk as u64;
                let _ = app.emit("update://progress", json!({ "done": done, "total": total }));
            },
            || {},
        )
        .await
        .map_err(|e| e.to_string())?;
    app.restart()
}

/// The nudge for this copy, or `None` when it is up to date, the server
/// announces nothing, or it cannot be reached (an update check never gets in
/// the way). Token only: it is asked before signing in too.
#[tauri::command]
pub async fn check_update(state: State<'_, AppState>, token: String) -> CmdResult<Option<Nudge>> {
    state.check_token(&token)?;
    // The App Store tells people about updates; sending them to a download page
    // from an App Store app is against its rules.
    if cfg!(feature = "appstore") || std::env::var_os("TENKTS_NO_UPDATE_CHECK").is_some() {
        return Ok(None);
    }
    let url = format!(
        "{}/v1/health",
        crate::state::report_url().trim_end_matches('/')
    );
    let health = async {
        state
            .http
            .get(&url)
            .timeout(Duration::from_secs(10))
            .send()
            .await?
            .error_for_status()?
            .json::<Health>()
            .await
    };
    Ok(nudge(health.await.ok(), env!("CARGO_PKG_VERSION")))
}

fn nudge(health: Option<Health>, current: &str) -> Option<Nudge> {
    // `releases.desktop`; an older server only has `release`, which is the desktop's too.
    let health = health?;
    let n = health.releases.desktop.or(health.release)?.nudge(current)?;
    // Only an https page is opened (`open_link`); without one there is nowhere to send people.
    n.url.starts_with("https://").then_some(n)
}

#[cfg(test)]
mod tests {
    use super::nudge;
    use tenkts_store::api::{Health, Release, Releases};

    fn health(url: &str) -> Health {
        Health {
            name: "tenkts-server".into(),
            version: "1".into(),
            protocol: tenkts_store::api::PROTOCOL,
            auth: vec![],
            ratings: true,
            chat: true,
            mail: false,
            max_upload: 1,
            public_pages: true,
            gun_relay: None,
            gun_arbiter: None,
            release: Some(Release {
                latest: "0.9.0".into(),
                minimum: String::new(),
                url: url.into(),
                notes: String::new(),
            }),
            releases: Releases::default(),
        }
    }

    #[test]
    fn nudges_only_with_somewhere_to_go() {
        assert!(nudge(Some(health("https://x.example/get")), "0.2.0").is_some());
        assert!(nudge(Some(health("http://x.example/get")), "0.2.0").is_none());
        assert!(nudge(Some(health("https://x.example/get")), "0.9.0").is_none());
        assert!(nudge(None, "0.2.0").is_none(), "no server, no nudge");
    }

    #[test]
    fn only_the_desktops_release_nudges() {
        let mut h = health("https://x.example/get");
        h.release = None;
        h.releases.ios = Some(Release {
            latest: "5.0.0".into(),
            url: "https://apps.apple.com/app/id1".into(),
            ..Default::default()
        });
        assert!(
            nudge(Some(h.clone()), "0.2.0").is_none(),
            "the iOS app's is not ours"
        );
        h.releases.desktop = Some(Release {
            latest: "1.0.0".into(),
            url: "https://x.example/get".into(),
            ..Default::default()
        });
        assert_eq!(nudge(Some(h), "0.2.0").unwrap().latest, "1.0.0");
    }
}
