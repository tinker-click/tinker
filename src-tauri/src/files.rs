//! Virtual files: documents, pictures and any other file kept inside the
//! database (tables `vfiles` and `vfile_data`) instead of on disk. The model
//! and generated apps save, search, read and delete them with the `vfile_*`
//! tools. To use one in another program, `vfile_open` writes a read-only copy
//! to a temporary folder and opens it with the system's default app, and
//! `vfile_export` copies it to a real path.

use std::path::{Path, PathBuf};
pub use tenkts_store::files::{
    check_name, check_upload, check_upload_type, clean_tags, extension, folder_paths, guess_mime,
    place, with_folder, NewVFile, VFile, VFolder, ADDED_BY_USER, MAX_BYTES, UPLOAD_EXTENSIONS,
};
use tenkts_store::Store;

/// A single safe file name (no folders, no characters the shell treats
/// specially) for the copy written to disk.
pub fn disk_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name).trim();
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ' | '(' | ')') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches(|c| c == '.' || c == ' ').to_string();
    if cleaned.is_empty() {
        "file".into()
    } else {
        cleaned
    }
}

/// Programs and scripts are never launched from `vfile_open`; they can still
/// be exported.
pub fn is_launchable(name: &str) -> bool {
    !matches!(
        extension(name).as_str(),
        "exe"
            | "com"
            | "bat"
            | "cmd"
            | "ps1"
            | "psm1"
            | "vbs"
            | "vbe"
            | "js"
            | "jse"
            | "wsf"
            | "wsh"
            | "msi"
            | "msp"
            | "scr"
            | "pif"
            | "lnk"
            | "url"
            | "reg"
            | "hta"
            | "cpl"
            | "jar"
            | "dll"
            | "sh"
            | "command"
            | "app"
            | "appimage"
            | "desktop"
            | "py"
            | "pyw"
            | "scf"
            | "inf"
            | "gadget"
            | "msc"
            | "settingcontent-ms"
            | "library-ms"
    )
}

fn open_dir() -> PathBuf {
    std::env::temp_dir().join("tenkts-files")
}

/// Write a read-only copy under the temp folder, one subfolder per file id so
/// equal names never collide. Returns its path.
pub fn materialize(file: &VFile, bytes: &[u8]) -> Result<PathBuf, String> {
    let dir = open_dir().join(file.id.to_string());
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(disk_name(&file.name));
    if path.exists() {
        let mut perm = std::fs::metadata(&path)
            .map_err(|e| e.to_string())?
            .permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        let _ = std::fs::set_permissions(&path, perm);
    }
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    if let Ok(meta) = std::fs::metadata(&path) {
        let mut perm = meta.permissions();
        perm.set_readonly(true);
        let _ = std::fs::set_permissions(&path, perm);
    }
    Ok(path)
}

/// Read a file from the computer for import: bytes and modification time.
pub fn read_disk(path: &Path) -> Result<(Vec<u8>, Option<i64>), String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("That is not a file.".into());
    }
    if meta.len() > MAX_BYTES {
        return Err(format!("File is too large ({} bytes).", meta.len()));
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64);
    Ok((std::fs::read(path).map_err(|e| e.to_string())?, modified))
}

/// Open a stored file in the system's default app and count the opening.
/// Returns the path of the temporary copy.
pub fn open_stored(cache: &dyn Store, id: i64) -> Result<PathBuf, String> {
    let file = cache
        .vfile_get(id)
        .ok_or_else(|| format!("No stored file with id {id}."))?;
    if !is_launchable(&file.name) {
        return Err(
            "Programs and scripts are not opened from the database. Export it instead.".into(),
        );
    }
    let bytes = cache.vfile_data(id).ok_or("The file's data is missing.")?;
    let path = materialize(&file, &bytes)?;
    open_with_default_app(&path)?;
    cache.vfile_opened(id);
    Ok(path)
}

/// Remove the temporary copy of a deleted file.
pub fn forget_copy(id: i64) {
    let dir = open_dir().join(id.to_string());
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            if let Ok(mut perm) = e.metadata().map(|m| m.permissions()) {
                #[allow(clippy::permissions_set_readonly_false)]
                perm.set_readonly(false);
                let _ = std::fs::set_permissions(e.path(), perm);
            }
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Open a web address (or a `mailto:` one) in the system's browser (or email app).
/// On Windows not through explorer.exe: it takes its argument for a path, and a long
/// address full of `%` escapes (a sign-in page's) opens a folder window instead.
pub fn open_url(url: &str) -> Result<(), String> {
    let scheme = url.split_once(':').map(|(s, _)| s.to_ascii_lowercase());
    if !matches!(scheme.as_deref(), Some("https" | "http" | "mailto")) {
        return Err("Only web and email addresses can be opened.".into());
    }
    #[cfg(windows)]
    {
        // url.dll hands the address, as it is, to whatever handles its scheme.
        let mut c = std::process::Command::new("rundll32.exe");
        c.args(["url.dll,FileProtocolHandler", url]);
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
        c.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Could not open the browser: {e}"))
    }
    #[cfg(not(windows))]
    open_with_default_app(Path::new(url))
}

/// Open a path with the system's default app for its type.
pub fn open_with_default_app(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let mut cmd = {
        // explorer takes the path as one argument, so no shell quoting rules apply.
        let mut c = std::process::Command::new("explorer.exe");
        c.arg(path);
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(path);
        c
    };
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(path);
        c
    };
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not open the file: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tenkts_store::files::{kind_of, sha256_hex};

    #[test]
    fn names_and_kinds() {
        assert_eq!(disk_name("reports/q1: final?.pdf"), "q1_ final_.pdf");
        assert_eq!(disk_name("..."), "file");
        assert_eq!(
            guess_mime("a.DOCX"),
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
        );
        assert_eq!(kind_of(&guess_mime("a.png"), "a.png"), "image");
        assert_eq!(kind_of(&guess_mime("a.pdf"), "a.pdf"), "document");
        assert_eq!(kind_of(&guess_mime("a.bin"), "a.bin"), "other");
        assert!(!is_launchable("setup.EXE"));
        assert!(is_launchable("notes.txt"));
    }

    #[test]
    fn tags_are_cleaned() {
        assert_eq!(clean_tags(["Tax, 2024", "tax", " "]), vec!["tax", "2024"]);
    }

    #[test]
    fn hashes() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
