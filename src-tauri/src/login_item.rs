//! Settings > Run at startup: whether the system starts Tinker at login.
//!
//! Everywhere but the Mac App Store build this is `tauri-plugin-autostart` (a
//! Launch Agent on macOS). The App Sandbox does not allow Launch Agents, so the
//! App Store build registers the app itself as a login item with SMAppService
//! (macOS 13+). That way starts it with no arguments, so it cannot tell it was
//! started at login (`desktop_widgets::started_at_login`) and shows its window.

use tauri::AppHandle;

#[cfg(not(feature = "appstore"))]
mod imp {
    use tauri::AppHandle;
    use tauri_plugin_autostart::ManagerExt;

    pub fn set(app: &AppHandle, enabled: bool) -> Result<(), String> {
        let launch = app.autolaunch();
        let done = if enabled {
            launch.enable()
        } else {
            launch.disable()
        };
        done.map_err(|e| e.to_string())
    }

    pub fn is_enabled(app: &AppHandle) -> Result<bool, String> {
        app.autolaunch().is_enabled().map_err(|e| e.to_string())
    }
}

#[cfg(all(feature = "appstore", target_os = "macos"))]
mod imp {
    use objc2_service_management::{SMAppService, SMAppServiceStatus};
    use tauri::AppHandle;

    pub fn set(_app: &AppHandle, enabled: bool) -> Result<(), String> {
        // SAFETY: plain calls on the app's own service object.
        let done = unsafe {
            let service = SMAppService::mainAppService();
            if enabled {
                service.registerAndReturnError()
            } else {
                service.unregisterAndReturnError()
            }
        };
        done.map_err(|e| e.localizedDescription().to_string())
    }

    pub fn is_enabled(_app: &AppHandle) -> Result<bool, String> {
        // SAFETY: as above.
        let status = unsafe { SMAppService::mainAppService().status() };
        Ok(status == SMAppServiceStatus::Enabled)
    }
}

#[cfg(all(feature = "appstore", not(target_os = "macos")))]
mod imp {
    use tauri::AppHandle;

    pub fn set(_app: &AppHandle, _enabled: bool) -> Result<(), String> {
        Err("The App Store build only runs on macOS.".into())
    }

    pub fn is_enabled(_app: &AppHandle) -> Result<bool, String> {
        Ok(false)
    }
}

/// Turn starting at login on or off.
pub fn set(app: &AppHandle, enabled: bool) -> Result<(), String> {
    imp::set(app, enabled)
}

/// Whether the system starts Tinker at login.
pub fn is_enabled(app: &AppHandle) -> Result<bool, String> {
    imp::is_enabled(app)
}
