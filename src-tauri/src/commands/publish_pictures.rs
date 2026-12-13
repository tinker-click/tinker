//! The pictures a published page carries, and where each comes from: a stored picture, a
//! picture in a shared folder, or one from the web. The Publish dialog names each by a key
//! (`file:7`, `folder:["pictures","2024/a.jpg"]`, `web:https://…`), and they are made ready
//! here as the page carries them: a HEIC photo as a web-sized JPEG (no browser shows HEIC),
//! the others as they are. Checking and cleaning them is `tinker_core::publish`'s.

use crate::state::AppState;
use serde_json::Value;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tenkts_store::files::VFile;
use tinker_core::publish as publish_files;
use tinker_core::shown::Shown;

/// The longest side of a HEIC photo once it is a JPEG on a page: plenty for a screen,
/// and small enough to stay well within the page's picture limits.
const WEB_SIDE: u32 = 2560;
const WEB_QUALITY: u8 = 85;
/// The most read from a shared folder or the web for one picture (a HEIC photo is made
/// smaller; anything else over the server's limit is refused when it is checked).
const MAX_READ: u64 = 30 * 1024 * 1024;

/// Where a picture of the page comes from.
#[derive(Clone, Debug)]
pub enum Source {
    File(Box<VFile>),
    Folder { folder: String, path: String },
    Web { url: String },
}

impl Source {
    /// The dialog's name for it.
    pub fn key(&self) -> String {
        match self {
            Source::File(f) => format!("file:{}", f.id),
            Source::Folder { folder, path } => {
                format!("folder:{}", serde_json::json!([folder, path]))
            }
            Source::Web { url } => format!("web:{url}"),
        }
    }

    /// `file`, `folder` or `web`.
    pub fn kind(&self) -> &'static str {
        match self {
            Source::File(_) => "file",
            Source::Folder { .. } => "folder",
            Source::Web { .. } => "web",
        }
    }

    /// What the dialog calls it.
    pub fn label(&self) -> String {
        match self {
            Source::File(f) => page_name(f),
            Source::Folder { folder, path } => format!("{folder}/{path}"),
            Source::Web { url } => url.clone(),
        }
    }

    /// The picture a key names; a stored file must still be there and be a picture a
    /// page can carry.
    pub fn parse(state: &AppState, key: &str) -> Result<Source, String> {
        let gone = || "A picture you chose is no longer there.".to_string();
        if let Some(id) = key.strip_prefix("file:") {
            let f = id
                .parse()
                .ok()
                .and_then(|id| state.cache.vfile_get(id))
                .ok_or_else(gone)?;
            return publishable(&f)
                .then(|| Source::File(Box::new(f)))
                .ok_or_else(gone);
        }
        if let Some(pair) = key.strip_prefix("folder:") {
            let v: Value = serde_json::from_str(pair).map_err(|_| gone())?;
            let (Some(folder), Some(path)) = (v[0].as_str(), v[1].as_str()) else {
                return Err(gone());
            };
            return Ok(Source::Folder {
                folder: folder.to_string(),
                path: path.to_string(),
            });
        }
        if let Some(url) = key.strip_prefix("web:") {
            if url.starts_with("https://") || url.starts_with("http://") {
                return Ok(Source::Web {
                    url: url.to_string(),
                });
            }
        }
        Err(gone())
    }

    /// A picture the app showed, as a source.
    pub fn of_shown(state: &AppState, shown: &Shown) -> Option<Source> {
        match shown {
            Shown::File { id } => state
                .cache
                .vfile_get(*id)
                .filter(publishable)
                .map(|f| Source::File(Box::new(f))),
            Shown::Folder { folder, path } => Some(Source::Folder {
                folder: folder.clone(),
                path: path.clone(),
            }),
            Shown::Web { url } => Some(Source::Web { url: url.clone() }),
        }
    }

    /// Its size on the disk or in the library, when that is known without reading it.
    pub fn known_size(&self, state: &AppState) -> Option<i64> {
        match self {
            Source::File(f) => Some(f.size),
            Source::Folder { folder, path } => {
                let at = crate::folders::scope(&state.cache.folders(), folder, path).ok()?;
                let meta = std::fs::metadata(&at.path).ok()?;
                meta.is_file().then_some(meta.len() as i64)
            }
            Source::Web { .. } => None,
        }
    }
}

/// Is a stored file a HEIC photo, which a page carries as a JPEG?
pub fn is_heic_file(f: &VFile) -> bool {
    let mime = f.mime.to_ascii_lowercase();
    matches!(crate::files::extension(&f.name).as_str(), "heic" | "heif")
        || mime.starts_with("image/heic")
        || mime.starts_with("image/heif")
}

/// Can the page carry this stored file (as it is, or a HEIC photo as a JPEG)?
pub fn publishable(f: &VFile) -> bool {
    publish_files::offered(&f.mime) || is_heic_file(f)
}

/// The name a stored picture has on the page: a HEIC photo becomes `<name>.jpg`.
pub fn page_name(f: &VFile) -> String {
    if !is_heic_file(f) {
        return f.name.clone();
    }
    let stem = f.name.rsplit_once('.').map_or(f.name.as_str(), |(s, _)| s);
    format!("{stem}.jpg")
}

/// A picture made ready for the page: its bytes as the page carries them, and what the
/// page's list says of it.
#[derive(Clone)]
pub struct Ready {
    pub source: Source,
    pub bytes: Arc<Vec<u8>>,
    /// When it was stored, or last changed in its folder (seconds; 0 when unknown).
    pub when: i64,
}

impl Ready {
    /// The name it has on the page (a stored picture's; the path or address otherwise).
    pub fn name(&self) -> String {
        self.source.label()
    }
}

/// Made-ready pictures, kept for a while: the dialog's thumbnails, its preview and the
/// publish all need them, and a HEIC photo or a picture from the web is slow to get.
fn kept_ready() -> &'static Mutex<Vec<(String, Ready)>> {
    static KEPT: OnceLock<Mutex<Vec<(String, Ready)>>> = OnceLock::new();
    KEPT.get_or_init(Default::default)
}

/// The picture `source` names, made ready for the page.
pub async fn ready(state: &AppState, source: &Source) -> Result<Ready, String> {
    // A stored file's key changes with its contents (its size), others' with nothing:
    // a folder picture or a web one is read again after a few uses at most.
    let key = match source {
        Source::File(f) => format!("{}:{}", source.key(), f.size),
        _ => source.key(),
    };
    if let Some((_, r)) = kept_ready().lock().unwrap().iter().find(|(k, _)| *k == key) {
        return Ok(r.clone());
    }
    let label = source.label();
    let (bytes, when) = match source {
        Source::File(f) => {
            let bytes = state
                .cache
                .vfile_data(f.id)
                .ok_or("A picture you chose is missing its data.")?;
            (bytes, f.created_at)
        }
        Source::Folder { folder, path } => {
            let at = crate::folders::scope(&state.cache.folders(), folder, path)?;
            tauri::async_runtime::spawn_blocking(move || {
                let meta = std::fs::metadata(&at.path).map_err(|e| e.to_string())?;
                if !meta.is_file() || meta.len() > MAX_READ {
                    return Err("it is not a picture a page can carry".to_string());
                }
                let when = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs() as i64);
                Ok((std::fs::read(&at.path).map_err(|e| e.to_string())?, when))
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("“{label}”: {e}."))?
        }
        Source::Web { url } => (
            fetch(state, url)
                .await
                .map_err(|e| format!("“{label}”: {e}."))?,
            0,
        ),
    };
    let heic =
        matches!(source, Source::File(f) if is_heic_file(f)) || super::vfiles::is_heic(&bytes);
    let bytes = if heic {
        tauri::async_runtime::spawn_blocking(move || {
            super::vfiles::heic_to_jpeg_within(&bytes, Some(WEB_SIDE), WEB_QUALITY)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("“{label}”: {e}."))?
    } else {
        bytes
    };
    let made = Ready {
        source: source.clone(),
        bytes: Arc::new(bytes),
        when,
    };
    let mut list = kept_ready().lock().unwrap();
    list.retain(|(k, _)| *k != key);
    list.push((key, made.clone()));
    if list.len() > 12 {
        list.remove(0);
    }
    Ok(made)
}

/// A picture from the web, as the app got it: a plain GET, within `MAX_READ`.
async fn fetch(state: &AppState, url: &str) -> Result<Vec<u8>, String> {
    let resp = state
        .http
        .get(url)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("the web answered {}", resp.status()));
    }
    if resp.content_length().is_some_and(|n| n > MAX_READ) {
        return Err("it is too large".into());
    }
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_READ {
        return Err("it is too large".into());
    }
    Ok(bytes.to_vec())
}

/// The pictures as the server keeps them, and the page's list of them.
pub fn kept_list(
    ready: &[Ready],
) -> Result<(Vec<publish_files::Kept>, publish_files::PageList), String> {
    let mut kept = Vec::new();
    let mut list = publish_files::PageList::default();
    for r in ready {
        let k = publish_files::Kept::new(&r.name(), &r.bytes)?;
        let (mime, size, sha256) = (k.mime.to_string(), k.bytes.len(), k.sha256.clone());
        match &r.source {
            Source::File(f) => list.files.push(publish_files::ListedFile {
                id: f.id,
                name: page_name(f),
                mime,
                size,
                created_at: r.when,
                sha256,
            }),
            Source::Folder { folder, path } => list.folders.push(publish_files::ListedFolder {
                folder: folder.clone(),
                path: path.clone(),
                mime,
                size,
                modified: r.when,
                sha256,
            }),
            Source::Web { url } => list.fetched.push(publish_files::ListedWeb {
                url: url.clone(),
                mime,
                size,
                sha256,
            }),
        }
        if !kept
            .iter()
            .any(|x: &publish_files::Kept| x.sha256 == k.sha256)
        {
            kept.push(k);
        }
    }
    Ok((kept, list))
}

/// The stored pictures as an older server's page carries them, inside it. Pictures from
/// shared folders or the web cannot go: such a server has nowhere to keep them.
pub fn inline_pictures(ready: &[Ready]) -> Result<Vec<publish_files::Picture>, String> {
    ready
        .iter()
        .map(|r| match &r.source {
            Source::File(f) => publish_files::Picture::new(f.id, &page_name(f), r.when, &r.bytes),
            _ => Err(format!(
                "“{}”: this server cannot carry pictures from shared folders or the web. Untick it.",
                r.name()
            )),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(id: i64, name: &str, mime: &str) -> VFile {
        VFile {
            id,
            name: name.into(),
            folder_id: None,
            mime: mime.into(),
            kind: "image".into(),
            size: 1,
            sha256: String::new(),
            description: String::new(),
            tags: Vec::new(),
            source: String::new(),
            source_path: None,
            original_modified_at: None,
            created_at: 0,
            updated_at: 0,
            last_opened_at: None,
            open_count: 0,
        }
    }

    #[test]
    fn keys_name_where_a_picture_comes_from() {
        assert_eq!(
            Source::File(Box::new(file(7, "a.png", "image/png"))).key(),
            "file:7"
        );
        let folder = Source::Folder {
            folder: "pictures".into(),
            path: "2024/\"a\".jpg".into(),
        };
        assert_eq!(folder.key(), r#"folder:["pictures","2024/\"a\".jpg"]"#);
        assert_eq!(folder.kind(), "folder");
        assert_eq!(folder.label(), "pictures/2024/\"a\".jpg");
        let web = Source::Web {
            url: "https://x.org/a.png".into(),
        };
        assert_eq!(
            (web.key().as_str(), web.kind()),
            ("web:https://x.org/a.png", "web")
        );
    }
}
