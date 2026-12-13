//! The plain data behind virtual files and shared folders, shared by every
//! store (the app adds the disk and OS parts on top).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

/// Largest file that can be stored or read through a tool.
pub const MAX_BYTES: u64 = 25 * 1024 * 1024;

/// Largest file a person may add themselves (picked or dropped on the app)
/// until an administrator sets another limit.
pub const DEFAULT_UPLOAD_LIMIT: u64 = 3 * 1024 * 1024;

/// The `source` of a file the person added themselves; the upload limit applies to those.
pub const ADDED_BY_USER: &str = "added by the user";

/// `bytes` as megabytes for messages ("3 MB", "2.5 MB").
pub fn megabytes(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    let text = format!("{mb:.1}");
    format!("{} MB", text.strip_suffix(".0").unwrap_or(&text))
}

/// The extensions of the files a person may add themselves: images, text
/// (txt, md, csv) and Excel workbooks.
pub const UPLOAD_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "tif", "tiff", "ico", "heic", "heif", "avif", "txt",
    "md", "csv", "xls", "xlsx", "xlsm",
];

/// `Err` with a message for the person when a file they add is not of a type
/// they may add (`UPLOAD_EXTENSIONS`).
pub fn check_upload_type(name: &str) -> Result<(), String> {
    if UPLOAD_EXTENSIONS.contains(&extension(name).as_str()) {
        Ok(())
    } else {
        Err("Only images, text (txt, md, csv) and Excel files can be added.".into())
    }
}

/// `Err` with a message for the person when a file they add is over `limit` bytes.
pub fn check_upload(size: u64, limit: u64) -> Result<(), String> {
    if size > limit {
        Err(format!(
            "File is too large ({}); the limit is {}.",
            megabytes(size),
            megabytes(limit)
        ))
    } else {
        Ok(())
    }
}

/// One page of stored files.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VFilePage {
    pub files: Vec<VFile>,
    /// The `offset` of the next page; `None` on the last one.
    pub next: Option<usize>,
    /// How many files the query matches.
    pub total: usize,
}

/// Which stored files to show: those in `folder` (`None`: the root), or, with `q`, the ones
/// in any folder with every word of it in their name, description, tags or source.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VFileQuery {
    pub folder: Option<i64>,
    pub q: String,
    /// `name` (the default), `modified`, `type`, `size` or `folder`.
    pub sort: String,
    pub desc: bool,
    /// How many, at most `VFILE_PAGE_MAX`.
    pub limit: Option<usize>,
    pub offset: usize,
}

/// The most files one page holds.
pub const VFILE_PAGE_MAX: usize = 1000;

impl VFileQuery {
    pub fn take(&self) -> usize {
        self.limit
            .unwrap_or(VFILE_PAGE_MAX)
            .clamp(1, VFILE_PAGE_MAX)
    }

    /// The page of a whole list: what a client does itself with a server from before pages.
    pub fn page_of(&self, mut files: Vec<VFile>) -> VFilePage {
        files.sort_by(|a, b| {
            let by_name = || a.name.to_lowercase().cmp(&b.name.to_lowercase());
            let order = match self.sort.as_str() {
                "modified" => a
                    .original_modified_at
                    .unwrap_or(a.updated_at)
                    .cmp(&b.original_modified_at.unwrap_or(b.updated_at)),
                "type" => a.mime.cmp(&b.mime),
                "size" => a.size.cmp(&b.size),
                "folder" => a.folder_id.cmp(&b.folder_id),
                _ => by_name(),
            };
            let order = if self.desc { order.reverse() } else { order };
            order.then_with(by_name).then(a.id.cmp(&b.id))
        });
        let total = files.len();
        let files: Vec<VFile> = files
            .into_iter()
            .skip(self.offset)
            .take(self.take())
            .collect();
        let next = (self.offset + files.len() < total).then_some(self.offset + files.len());
        VFilePage { files, next, total }
    }
}

/// Metadata of a stored file (everything except its bytes).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct VFile {
    pub id: i64,
    /// The file's name. Files stored before folders existed may still have
    /// slashes in it ("reports/q1.pdf").
    pub name: String,
    /// The folder it is in (`VFolder::id`); `None` is the root.
    #[serde(default)]
    pub folder_id: Option<i64>,
    pub mime: String,
    /// image | audio | video | document | text | archive | other
    pub kind: String,
    pub size: i64,
    pub sha256: String,
    pub description: String,
    pub tags: Vec<String>,
    /// Where it came from: "generated", a URL, an email, "imported from disk"...
    pub source: String,
    /// Original location when imported from the computer.
    pub source_path: Option<String>,
    /// Modification time of the original file (Unix seconds), when known.
    pub original_modified_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_opened_at: Option<i64>,
    pub open_count: i64,
}

/// What `vfile_save` hands to the database.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NewVFile {
    pub name: String,
    /// The folder to store it in; `None` is the root.
    #[serde(default)]
    pub folder_id: Option<i64>,
    pub mime: String,
    pub description: String,
    pub tags: Vec<String>,
    pub source: String,
    pub source_path: Option<String>,
    pub original_modified_at: Option<i64>,
}

/// A folder of stored files. Folders nest; `parent_id` `None` is the root.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct VFolder {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// `Err` with a message for the person when `name` cannot name a file or folder.
pub fn check_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() || name == "." || name == ".." || name.contains(['/', '\\']) {
        Err("A name cannot be empty, `.` or `..`, or contain `/` or `\\`.".into())
    } else {
        Ok(())
    }
}

/// Where a file goes when saved: `folder` (a path such as "reports/2024", or
/// empty) in front of `name` (which may carry folders too). Gives the folders
/// on the way, from the root, and the file's own name; `Err` for a path that
/// is empty or has `..`, `.` or empty parts.
pub fn split_path(folder: &str, name: &str) -> Result<(Vec<String>, String), String> {
    let folder = folder.trim().trim_matches(['/', '\\']);
    let full = if folder.is_empty() {
        name.to_string()
    } else {
        format!("{folder}/{name}")
    };
    let full = full.replace('\\', "/").trim_matches('/').to_string();
    if full.is_empty()
        || full
            .split('/')
            .any(|p| p == ".." || p == "." || p.trim().is_empty())
    {
        return Err("`name` must be a file name, optionally with folders, without `..`.".into());
    }
    let mut parts: Vec<String> = full.split('/').map(|p| p.trim().to_string()).collect();
    let base = parts.pop().unwrap_or_default();
    check_name(&base)?;
    Ok((parts, base))
}

/// The folder at `path` (folder names from the root; empty is the root), with
/// the folders on the way made when they are not there yet.
pub fn place(store: &dyn crate::Store, path: &[String]) -> Result<Option<i64>, String> {
    let mut folder = None;
    for part in path.iter().filter(|p| !p.is_empty()) {
        let (f, _) = store
            .vfolder_create(folder, part.trim())
            .map_err(|e| e.to_string())?;
        folder = Some(f.id);
    }
    Ok(folder)
}

/// Every folder's path from the root ("reports/2024"), by id.
pub fn folder_paths(all: &[VFolder]) -> std::collections::HashMap<i64, String> {
    let by_id: std::collections::HashMap<i64, &VFolder> = all.iter().map(|f| (f.id, f)).collect();
    all.iter()
        .map(|f| {
            let mut parts = vec![f.name.as_str()];
            let mut up = f.parent_id;
            // A cycle cannot be stored, but a broken row must not loop forever.
            while let Some(p) = up
                .and_then(|id| by_id.get(&id))
                .filter(|_| parts.len() < 64)
            {
                parts.push(&p.name);
                up = p.parent_id;
            }
            parts.reverse();
            (f.id, parts.join("/"))
        })
        .collect()
}

/// A file as the tools show it: its metadata with `folder`, the path of the
/// folder it is in ("" for the root), in place of the folder's id.
pub fn with_folder(
    file: &VFile,
    paths: &std::collections::HashMap<i64, String>,
) -> serde_json::Value {
    let mut v = serde_json::json!(file);
    let folder = file
        .folder_id
        .and_then(|id| paths.get(&id).cloned())
        .unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.remove("folder_id");
        o.insert("folder".into(), folder.into());
    }
    v
}

pub fn kind_of(mime: &str, name: &str) -> &'static str {
    let ext = extension(name);
    match mime.split('/').next().unwrap_or("") {
        "image" => "image",
        "audio" => "audio",
        "video" => "video",
        "text" => "text",
        _ => match ext.as_str() {
            "zip" | "7z" | "rar" | "tar" | "gz" => "archive",
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp"
            | "rtf" | "epub" => "document",
            "json" | "xml" | "yaml" | "yml" | "toml" => "text",
            _ => "other",
        },
    }
}

pub fn extension(name: &str) -> String {
    Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Mime type from the file name; falls back to the shared-folder table.
pub fn guess_mime(name: &str) -> String {
    let m = match extension(name).as_str() {
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "doc" => "application/msword",
        "xls" => "application/vnd.ms-excel",
        "ppt" => "application/vnd.ms-powerpoint",
        "odt" => "application/vnd.oasis.opendocument.text",
        "rtf" => "application/rtf",
        "xml" => "application/xml",
        "zip" => "application/zip",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "mov" => "video/quicktime",
        "tif" | "tiff" => "image/tiff",
        "ico" => "image/x-icon",
        "yaml" | "yml" => "application/yaml",
        _ => return mime(Path::new(name)).to_string(),
    };
    m.to_string()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Tags typed as a list or a comma-separated string, lowercased and deduplicated.
pub fn clean_tags<'a>(raw: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in raw {
        for part in t.split(',') {
            let t = part.trim().to_lowercase();
            if !t.is_empty() && !out.contains(&t) {
                out.push(t);
            }
        }
    }
    out
}

pub use tinker_core::folders::{mime, Folder};

/// Pictures and Documents, when the system has them. Seeded once per database.
pub fn default_folders() -> Vec<Folder> {
    [
        ("pictures", dirs::picture_dir()),
        ("documents", dirs::document_dir()),
    ]
    .into_iter()
    .filter_map(|(name, dir)| {
        Some(Folder {
            name: name.into(),
            path: dir?.display().to_string(),
        })
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_split_and_show_folders() {
        assert_eq!(
            split_path("/reports/2024/", "q1.pdf").unwrap(),
            (
                vec!["reports".to_string(), "2024".to_string()],
                "q1.pdf".to_string()
            )
        );
        assert_eq!(split_path("", "a/b.txt").unwrap().0, vec!["a"]);
        assert!(split_path("x/../y", "a.txt").is_err());
        assert!(split_path("", "").is_err());
        let f = |id, parent_id, name: &str| VFolder {
            id,
            parent_id,
            name: name.into(),
            created_at: 0,
            updated_at: 0,
        };
        let paths = folder_paths(&[f(1, None, "reports"), f(2, Some(1), "2024")]);
        assert_eq!(paths[&2], "reports/2024");
    }

    #[test]
    fn uploads_over_the_limit_are_refused() {
        assert_eq!(megabytes(DEFAULT_UPLOAD_LIMIT), "3 MB");
        assert_eq!(megabytes(5 * 1024 * 1024 / 2), "2.5 MB");
        assert!(check_upload(DEFAULT_UPLOAD_LIMIT, DEFAULT_UPLOAD_LIMIT).is_ok());
        let err = check_upload(DEFAULT_UPLOAD_LIMIT + 1, DEFAULT_UPLOAD_LIMIT).unwrap_err();
        assert!(err.contains("the limit is 3 MB"), "{err}");
    }

    #[test]
    fn only_images_text_and_excel_can_be_added() {
        for ok in [
            "a.PNG",
            "b.jpeg",
            "notes.txt",
            "README.md",
            "data.csv",
            "q1.xlsx",
            "old.xls",
        ] {
            assert!(check_upload_type(ok).is_ok(), "{ok}");
        }
        for no in ["a.pdf", "b.docx", "setup.exe", "page.html", "noextension"] {
            assert!(check_upload_type(no).is_err(), "{no}");
        }
    }
}
