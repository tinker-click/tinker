//! App > Export as app: a Start-menu (and desktop) shortcut that starts a
//! library app like a program of its own (`Tinker --app <id>`, see
//! `app_launch.rs`).
//!
//! The shortcut and the app's window carry the same AppUserModelID, so Windows
//! shows the app on the taskbar as a program apart from Tinker, with its own
//! icon, and a pinned app lights up when it runs. The icon is drawn by the page
//! (the app's initial on the theme colour) and kept next to `config.toml`.
//!
//! Windows only for now: elsewhere the command says so.

use std::path::PathBuf;

/// The AppUserModelID of library app `app_id`: Tinker's identifier and the app.
pub fn aumid(app_id: i64) -> String {
    format!("com.gepsoft.tinker.app.{app_id}")
}

fn icon_path(app_id: i64) -> PathBuf {
    crate::config::Config::path()
        .with_file_name("apps")
        .join(format!("{app_id}.ico"))
}

/// Save the app's icon (a square PNG) as an `.ico` with the sizes Windows uses.
pub fn write_icon(app_id: i64, png: &[u8]) -> Result<PathBuf, String> {
    let ico = encode_ico(png)?;
    let path = icon_path(app_id);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, ico).map_err(|e| format!("Could not save the icon: {e}"))?;
    Ok(path)
}

fn encode_ico(png: &[u8]) -> Result<Vec<u8>, String> {
    use image::codecs::ico::{IcoEncoder, IcoFrame};
    use image::{imageops::FilterType, ExtendedColorType};
    let img = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .map_err(|e| format!("The icon is not a picture: {e}"))?
        .to_rgba8();
    let mut frames = Vec::new();
    for size in [16u32, 24, 32, 48, 64, 256] {
        let scaled = image::imageops::resize(&img, size, size, FilterType::Lanczos3);
        frames.push(
            IcoFrame::as_png(scaled.as_raw(), size, size, ExtendedColorType::Rgba8)
                .map_err(|e| e.to_string())?,
        );
    }
    let mut out = Vec::new();
    IcoEncoder::new(&mut out)
        .encode_images(&frames)
        .map_err(|e| format!("Could not save the icon: {e}"))?;
    Ok(out)
}

fn decode_ico(bytes: &[u8]) -> Option<tauri::image::Image<'static>> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Ico)
        .ok()?
        .to_rgba8();
    let (w, h) = img.dimensions();
    Some(tauri::image::Image::new_owned(img.into_raw(), w, h))
}

/// The app's icon for its window, when it was exported as an app.
pub fn window_icon(app_id: i64) -> Option<tauri::image::Image<'static>> {
    decode_ico(&std::fs::read(icon_path(app_id)).ok()?)
}

/// A shortcut's file name: the app's name without the characters Windows refuses.
fn link_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { ' ' } else { c })
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = clean.trim_end_matches('.').trim();
    let clean: String = clean.chars().take(80).collect();
    if clean.is_empty() {
        "Tinker app".into()
    } else {
        clean
    }
}

/// Where the shortcuts go: the Start menu's Programs folder, the desktop.
fn link_paths(name: &str, start_menu: bool, desktop: bool) -> Result<Vec<PathBuf>, String> {
    let file = format!("{}.lnk", link_name(name));
    let mut out = Vec::new();
    if start_menu {
        let dir = dirs::data_dir()
            .ok_or("No Start menu folder.")?
            .join(r"Microsoft\Windows\Start Menu\Programs");
        out.push(dir.join(&file));
    }
    if desktop {
        out.push(dirs::desktop_dir().ok_or("No desktop folder.")?.join(&file));
    }
    Ok(out)
}

/// Make the shortcuts to library app `app_id`; returns where they are.
pub fn create(
    app_id: i64,
    name: &str,
    start_menu: bool,
    desktop: bool,
) -> Result<Vec<PathBuf>, String> {
    let paths = link_paths(name, start_menu, desktop)?;
    if paths.is_empty() {
        return Err("Choose where to put the app.".into());
    }
    #[cfg(windows)]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let icon = icon_path(app_id);
        for p in &paths {
            if let Some(dir) = p.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            win::shortcut(p, &exe, app_id, name, &icon)
                .map_err(|e| format!("Could not make the shortcut: {e}"))?;
        }
        Ok(paths)
    }
    #[cfg(not(windows))]
    {
        let _ = app_id;
        Err("Exporting as an app works on Windows for now.".into())
    }
}

/// Give the window of library app `app_id` the app's own taskbar identity.
#[cfg(windows)]
pub fn set_window_identity(window: &tauri::WebviewWindow, app_id: i64) {
    if let Ok(hwnd) = window.hwnd() {
        let _ = win::window_aumid(hwnd.0 as isize, &aumid(app_id));
    }
}

#[cfg(not(windows))]
pub fn set_window_identity(_window: &tauri::WebviewWindow, _app_id: i64) {}

#[cfg(windows)]
mod win {
    use std::path::Path;
    use windows::core::{Interface, HSTRING};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PROPVARIANT};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::System::Variant::VT_LPWSTR;
    use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
    use windows::Win32::UI::Shell::{IShellLinkW, SHStrDupW, ShellLink};

    /// A VT_LPWSTR value (what the shell wants for an AppUserModelID).
    fn text_value(s: &str) -> windows::core::Result<PROPVARIANT> {
        let mut v = PROPVARIANT::default();
        unsafe {
            let p = SHStrDupW(&HSTRING::from(s))?;
            let inner = &mut *v.Anonymous.Anonymous;
            inner.vt = VT_LPWSTR;
            inner.Anonymous.pwszVal = p;
        }
        Ok(v)
    }

    fn set_aumid(store: &IPropertyStore, id: &str) -> windows::core::Result<()> {
        let mut v = text_value(id)?;
        let r = unsafe { store.SetValue(&PKEY_AppUserModel_ID, &v) };
        unsafe {
            let _ = PropVariantClear(&mut v);
        }
        r?;
        unsafe { store.Commit() }
    }

    /// On the window's (UI) thread, where COM is already set up.
    pub fn window_aumid(hwnd: isize, id: &str) -> windows::core::Result<()> {
        let store: IPropertyStore =
            unsafe { SHGetPropertyStoreForWindow(HWND(hwnd as *mut core::ffi::c_void))? };
        set_aumid(&store, id)
    }

    /// Write the `.lnk` at `path`; runs on a thread of its own, which sets up COM.
    pub fn shortcut(
        path: &Path,
        exe: &Path,
        app_id: i64,
        name: &str,
        icon: &Path,
    ) -> windows::core::Result<()> {
        let (path, exe, icon, name) = (
            path.to_path_buf(),
            exe.to_path_buf(),
            icon.to_path_buf(),
            name.to_string(),
        );
        std::thread::spawn(move || unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let r = (|| {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                link.SetPath(&HSTRING::from(exe.as_os_str()))?;
                link.SetArguments(&HSTRING::from(format!(
                    "{} {app_id}",
                    crate::app_launch::APP_ARG
                )))?;
                if let Some(dir) = exe.parent() {
                    link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
                }
                if icon.exists() {
                    link.SetIconLocation(&HSTRING::from(icon.as_os_str()), 0)?;
                }
                link.SetDescription(&HSTRING::from(name.as_str()))?;
                set_aumid(&link.cast::<IPropertyStore>()?, &super::aumid(app_id))?;
                link.cast::<IPersistFile>()?
                    .Save(&HSTRING::from(path.as_os_str()), true)
            })();
            CoUninitialize();
            r
        })
        .join()
        .unwrap_or_else(|_| Err(windows::core::Error::from_hresult(windows::core::HRESULT(-1))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_name_keeps_only_what_windows_allows() {
        assert_eq!(link_name("Tip: A/B calc?"), "Tip A B calc");
        assert_eq!(link_name("  ..."), "Tinker app");
        assert_eq!(link_name("Notes."), "Notes");
        assert_eq!(link_name("Café ☕"), "Café ☕");
    }

    /// A real `.lnk`, read back through the shell: the program, the app and its AppUserModelID.
    #[cfg(windows)]
    #[test]
    fn a_shortcut_starts_tinker_with_the_app() {
        use windows::core::{Interface, HSTRING};
        use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED, STGM_READ,
        };
        use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
        use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Test app.lnk");
        let exe = std::env::current_exe().unwrap();
        win::shortcut(&path, &exe, 42, "Test app", &dir.path().join("none.ico")).unwrap();
        assert!(path.exists());
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.cast::<IPersistFile>()
                .unwrap()
                .Load(&HSTRING::from(path.as_os_str()), STGM_READ)
                .unwrap();
            let mut args = [0u16; 64];
            link.GetArguments(&mut args).unwrap();
            let args = String::from_utf16_lossy(&args);
            assert_eq!(args.trim_end_matches('\0'), "--app 42");
            let id = link
                .cast::<IPropertyStore>()
                .unwrap()
                .GetValue(&PKEY_AppUserModel_ID)
                .unwrap();
            assert_eq!(id.to_string(), aumid(42));
        }
    }

    #[test]
    fn an_icon_keeps_every_size_and_reads_back() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(256, 256, image::Rgba([10, 120, 200, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let ico = encode_ico(&png).unwrap();
        // The ICONDIR header: reserved 0, type 1 (icon), then the number of images.
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 6, 0]);
        assert_eq!(decode_ico(&ico).unwrap().width(), 256);
        assert!(encode_ico(b"not a png").is_err());
    }
}
