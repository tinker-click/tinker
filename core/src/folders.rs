//! Shared folders: a short, user-chosen list of directories that the model
//! and generated apps can list, search, read and add files to without a
//! prompt. Deleting asks every time (the host does the asking). The desktop
//! keeps Pictures and Documents by default; the iOS app the folders the
//! person picks in Files.
//!
//! Every path is given relative to a named folder and confined to it: no
//! absolute paths, no `..`, and symlinks that lead outside are refused.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::{Component, Path, PathBuf},
    time::UNIX_EPOCH,
};

/// A folder the agent (and the apps it builds) may work in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    /// Short handle the model uses, e.g. "pictures". Matched case-insensitively.
    pub name: String,
    pub path: String,
}

/// A name the model can use: lowercase letters, digits, `-` and `_`.
pub fn clean_name(raw: &str) -> String {
    let mut out = String::new();
    for c in raw.trim().to_lowercase().chars() {
        let c = if c.is_alphanumeric() || c == '_' || c == '-' {
            c
        } else {
            '-'
        };
        if c != '-' || !out.ends_with('-') {
            out.push(c);
        }
    }
    out.trim_matches('-').to_string()
}

pub const DEFAULT_LIMIT: usize = 200;
pub const MAX_LIMIT: usize = 2000;
/// Directory entries visited by one search, so a huge tree can't hang the app.
const MAX_VISITED: usize = 200_000;

/// A path inside a shared folder, already checked to stay within it.
#[derive(Debug, Clone)]
pub struct Scoped {
    pub folder: String,
    pub root: PathBuf,
    pub path: PathBuf,
}

impl Scoped {
    /// `pictures/2024/a.jpg`: how the path is shown to the user.
    pub fn label(&self) -> String {
        let rel = rel_string(&self.root, &self.path);
        if rel.is_empty() {
            self.folder.clone()
        } else {
            format!("{}/{rel}", self.folder)
        }
    }
}

pub fn find<'a>(folders: &'a [Folder], name: &str) -> Result<&'a Folder, String> {
    let name = name.trim();
    folders
        .iter()
        .find(|f| f.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| {
            if folders.is_empty() {
                "No shared folders are configured.".to_string()
            } else {
                let names: Vec<&str> = folders.iter().map(|f| f.name.as_str()).collect();
                format!("Unknown folder `{name}`. Available: {}.", names.join(", "))
            }
        })
}

/// Resolve `rel` inside the named folder, refusing anything that escapes it.
/// `resolve` turns a folder's stored path into a directory (the desktop
/// expands `~`; the iOS app keeps absolute paths).
pub fn scope_with(
    folders: &[Folder],
    name: &str,
    rel: &str,
    resolve: impl Fn(&str) -> PathBuf,
) -> Result<Scoped, String> {
    let folder = find(folders, name)?;
    let root = resolve(&folder.path);
    let rel = rel.trim();
    // A drive (`C:\…`) is not a relative path, on any system.
    if rel.as_bytes().get(1) == Some(&b':') {
        return Err("Paths must be relative to the folder, without `..`.".into());
    }
    let mut path = root.clone();
    for part in Path::new(&rel.replace('\\', "/")).components() {
        match part {
            Component::Normal(p) => path.push(p),
            Component::CurDir => {}
            _ => return Err("Paths must be relative to the folder, without `..`.".into()),
        }
    }
    // Symlinks (and junctions) must not lead out of the folder: check the
    // deepest part of the path that exists.
    let canon_root = root
        .canonicalize()
        .map_err(|e| format!("The folder `{}` is not available: {e}", folder.name))?;
    let mut probe = path.as_path();
    let canon = loop {
        match probe.canonicalize() {
            Ok(c) => break c,
            Err(_) => probe = probe.parent().ok_or("Invalid path.")?,
        }
    };
    if !canon.starts_with(&canon_root) {
        return Err("That path leads outside the shared folder.".into());
    }
    Ok(Scoped {
        folder: folder.name.clone(),
        root,
        path,
    })
}

fn rel_string(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn entry(root: &Path, path: &Path, meta: &std::fs::Metadata) -> Value {
    json!({
        "path": rel_string(root, path),
        "name": path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        "is_dir": meta.is_dir(),
        "size": if meta.is_dir() { 0 } else { meta.len() },
        "modified": meta.modified().ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs()),
    })
}

fn matches_ext(path: &Path, exts: &[String]) -> bool {
    exts.is_empty()
        || path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .is_some_and(|e| exts.contains(&e))
}

/// Entries directly inside a folder, directories first.
pub fn list(s: &Scoped, exts: &[String], limit: usize) -> Result<Value, String> {
    let mut entries = Vec::new();
    for e in std::fs::read_dir(&s.path)
        .map_err(|e| e.to_string())?
        .flatten()
    {
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_file() && !matches_ext(&e.path(), exts) {
            continue;
        }
        entries.push(entry(&s.root, &e.path(), &meta));
    }
    entries.sort_by(|a, b| {
        let key = |v: &Value| {
            (
                !v["is_dir"].as_bool().unwrap_or(false),
                v["name"].as_str().unwrap_or_default().to_lowercase(),
            )
        };
        key(a).cmp(&key(b))
    });
    let total = entries.len();
    entries.truncate(limit);
    Ok(json!({
        "folder": s.folder,
        "path": rel_string(&s.root, &s.path),
        "entries": entries,
        "total": total,
        "truncated": total > limit,
    }))
}

/// Recursive search by name. Every word of `query` must appear in the file
/// name or its folder path (case-insensitive); `exts` limits file types.
/// Symlinked directories are not followed.
pub fn search(
    s: &Scoped,
    query: &str,
    exts: &[String],
    include_dirs: bool,
    limit: usize,
) -> Result<Value, String> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut found = Vec::new();
    let mut stack = vec![s.path.clone()];
    let mut visited = 0usize;
    let mut truncated = false;
    'walk: while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            visited += 1;
            if visited > MAX_VISITED {
                truncated = true;
                break 'walk;
            }
            let path = e.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            let is_dir = meta.is_dir();
            if is_dir {
                stack.push(path.clone());
            }
            if is_dir && !include_dirs {
                continue;
            }
            if !is_dir && !matches_ext(&path, exts) {
                continue;
            }
            let hay = rel_string(&s.root, &path).to_lowercase();
            if words.iter().all(|w| hay.contains(w.as_str())) {
                if found.len() >= limit {
                    truncated = true;
                    break 'walk;
                }
                found.push(entry(&s.root, &path, &meta));
            }
        }
    }
    found.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    Ok(json!({ "folder": s.folder, "results": found, "truncated": truncated }))
}

/// The mime type of a file, by its extension.
pub fn mime(path: &Path) -> &'static str {
    match path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .as_deref()
    {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("bmp") => "image/bmp",
        Some("svg") => "image/svg+xml",
        Some("avif") => "image/avif",
        Some("pdf") => "application/pdf",
        Some("txt" | "md" | "log") => "text/plain",
        Some("csv") => "text/csv",
        Some("json") => "application/json",
        Some("html" | "htm") => "text/html",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        _ => "application/octet-stream",
    }
}

/// Largest file `folder_read` returns.
pub const MAX_READ_BYTES: u64 = 20 * 1024 * 1024;

/// `folder_read`: a file's text, or its bytes in base64.
pub fn read(at: &Scoped, base64: bool) -> Result<Value, String> {
    let meta = std::fs::metadata(&at.path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("That is not a file.".into());
    }
    if meta.len() > MAX_READ_BYTES {
        return Err(format!("File is too large ({} bytes).", meta.len()));
    }
    let bytes = std::fs::read(&at.path).map_err(|e| e.to_string())?;
    let content = if base64 {
        encode_base64(&bytes)
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    Ok(json!({
        "folder": at.folder,
        "path": at.label(),
        "size": bytes.len(),
        "mime": mime(&at.path),
        "content": content,
    }))
}

/// `folder_write`: add a file; an existing one is never replaced.
pub fn write(at: &Scoped, content: &str, base64: bool) -> Result<Value, String> {
    use std::io::Write;
    if at.path == at.root {
        return Err("Give a file path inside the folder.".into());
    }
    let bytes = if base64 {
        decode_base64(content.trim()).ok_or("Content is not valid base64.")?
    } else {
        content.as_bytes().to_vec()
    };
    if let Some(dir) = at.path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&at.path)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => format!(
                "{} already exists. Choose another name; existing files are never overwritten.",
                at.label()
            ),
            _ => e.to_string(),
        })?;
    file.write_all(&bytes).map_err(|e| e.to_string())?;
    Ok(json!({ "path": at.label(), "bytes": bytes.len() }))
}

/// `folder_delete`: remove a file (never a folder). The caller asks first.
pub fn delete(at: &Scoped) -> Result<Value, String> {
    if at.path == at.root {
        return Err("Give a file path inside the folder.".into());
    }
    let meta = std::fs::symlink_metadata(&at.path).map_err(|e| e.to_string())?;
    if meta.is_dir() {
        return Err("Only files can be deleted, not folders.".into());
    }
    std::fs::remove_file(&at.path).map_err(|e| e.to_string())?;
    Ok(json!({ "deleted": at.label() }))
}

/// Run one of the folder tools (`list_folders`, `folder_list`, `folder_search`,
/// `folder_read`, `folder_write`, `folder_delete`) with its JSON input, the
/// way the desktop parses it. Asking before a delete is the caller's job.
pub fn run(
    tool: &str,
    input: &Value,
    folders: &[Folder],
    resolve: impl Fn(&str) -> PathBuf,
) -> Result<Value, String> {
    if tool == "list_folders" {
        return Ok(json!({
            "folders": folders.iter().map(|f| json!({ "name": f.name, "path": f.path })).collect::<Vec<_>>(),
        }));
    }
    let base64 = input["encoding"].as_str() == Some("base64");
    let folder = input["folder"]
        .as_str()
        .ok_or("Missing string argument `folder`.")?;
    let at = scope_with(
        folders,
        folder,
        input["path"].as_str().unwrap_or(""),
        resolve,
    )?;
    let limit = input["limit"]
        .as_u64()
        .map_or(DEFAULT_LIMIT, |n| (n as usize).clamp(1, MAX_LIMIT));
    let exts: Vec<String> = input["extensions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| e.as_str())
        .map(|e| e.trim_start_matches('.').to_lowercase())
        .collect();
    match tool {
        "folder_list" => list(&at, &exts, limit),
        "folder_search" => search(
            &at,
            input["query"].as_str().unwrap_or(""),
            &exts,
            input["include_dirs"].as_bool().unwrap_or(false),
            limit,
        ),
        "folder_read" => read(&at, base64),
        "folder_write" => write(
            &at,
            input["content"]
                .as_str()
                .ok_or("Missing string argument `content`.")?,
            base64,
        ),
        "folder_delete" => delete(&at),
        other => Err(format!("Unknown folder tool `{other}`.")),
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn encode_base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace()) {
        if c == b'=' {
            break;
        }
        let v = B64.iter().position(|&b| b == c)? as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits & 0xff) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(f: &[Folder], name: &str, rel: &str) -> Result<Scoped, String> {
        scope_with(f, name, rel, |p: &str| PathBuf::from(p))
    }

    fn folder(dir: &Path) -> Vec<Folder> {
        vec![Folder {
            name: "Docs".into(),
            path: dir.display().to_string(),
        }]
    }

    /// A folder of the test's own, removed when what it returns is dropped.
    fn tmp(name: &str) -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix(&format!("tenkts-folders-{name}-"))
            .tempdir()
            .unwrap()
    }

    #[test]
    fn cleans_names() {
        assert_eq!(clean_name("  My Photos! "), "my-photos");
        assert_eq!(clean_name("a  b"), "a-b");
        assert_eq!(clean_name("***"), "");
    }

    #[test]
    fn confines_paths() {
        let _d_tmp = tmp("confine");
        let d = _d_tmp.path().to_path_buf();
        let f = folder(&d);
        assert!(scope(&f, "docs", "a/b.txt").is_ok());
        assert!(scope(&f, "DOCS", "").is_ok());
        assert!(scope(&f, "docs", "../x").is_err());
        assert!(scope(&f, "docs", "a/../../x").is_err());
        assert!(scope(&f, "docs", "/etc/passwd").is_err());
        assert!(scope(&f, "docs", "C:\\Windows").is_err());
        assert!(scope(&f, "nope", "a")
            .unwrap_err()
            .contains("Available: Docs"));
    }

    #[test]
    fn searches_by_name_and_extension() {
        let _d_tmp = tmp("search");
        let d = _d_tmp.path().to_path_buf();
        std::fs::create_dir_all(d.join("trips")).unwrap();
        std::fs::write(d.join("trips/Paris Hotel.pdf"), "x").unwrap();
        std::fs::write(d.join("paris.jpg"), "x").unwrap();
        std::fs::write(d.join("rome.jpg"), "x").unwrap();
        let f = folder(&d);
        let s = scope(&f, "docs", "").unwrap();
        let r = search(&s, "paris", &[], false, 10).unwrap();
        assert_eq!(r["results"].as_array().unwrap().len(), 2);
        let r = search(&s, "hotel trips", &[], false, 10).unwrap();
        assert_eq!(r["results"][0]["path"], "trips/Paris Hotel.pdf");
        let r = search(&s, "", &["jpg".into()], false, 10).unwrap();
        assert_eq!(r["results"].as_array().unwrap().len(), 2);
        let r = search(&s, "", &[], false, 1).unwrap();
        assert_eq!(r["truncated"], true);
        let l = list(&s, &[], 10).unwrap();
        assert_eq!(l["entries"][0]["name"], "trips");
    }

    #[test]
    fn reads_adds_and_deletes_files() {
        let _d_tmp = tmp("rw");
        let d = _d_tmp.path().to_path_buf();
        let f = folder(&d);
        let run = |tool: &str, input: Value| run(tool, &input, &f, |p: &str| PathBuf::from(p));
        let w = run(
            "folder_write",
            json!({"folder": "docs", "path": "notes/a.txt", "content": "hi"}),
        )
        .unwrap();
        assert_eq!(w["bytes"], 2);
        assert!(run(
            "folder_write",
            json!({"folder": "docs", "path": "notes/a.txt", "content": "x"})
        )
        .unwrap_err()
        .contains("already exists"));
        let r = run(
            "folder_read",
            json!({"folder": "docs", "path": "notes/a.txt"}),
        )
        .unwrap();
        assert_eq!(r["content"], "hi");
        let r = run(
            "folder_read",
            json!({"folder": "docs", "path": "notes/a.txt", "encoding": "base64"}),
        )
        .unwrap();
        assert_eq!(r["content"], "aGk=");
        run(
            "folder_write",
            json!({"folder": "docs", "path": "b.bin", "content": "AAEC/w==", "encoding": "base64"}),
        )
        .unwrap();
        assert_eq!(std::fs::read(d.join("b.bin")).unwrap(), vec![0, 1, 2, 255]);
        assert!(run("folder_delete", json!({"folder": "docs", "path": "notes"})).is_err());
        run(
            "folder_delete",
            json!({"folder": "docs", "path": "notes/a.txt"}),
        )
        .unwrap();
        assert!(!d.join("notes/a.txt").exists());
        assert_eq!(
            run("list_folders", json!({})).unwrap()["folders"][0]["name"],
            "Docs"
        );
    }
}
