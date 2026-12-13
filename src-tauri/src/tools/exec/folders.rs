//! The user's shared folders. Reads and additions run freely; deletions are approved first.

use super::MAX_READ_BYTES;
use crate::folders::{self, Folder, Scoped};
use base64::Engine;
use serde_json::{json, Value};

pub fn list_folders(folders: &[Folder]) -> Value {
    json!({
        "folders": folders.iter().map(|f| json!({ "name": f.name, "path": f.path })).collect::<Vec<_>>(),
    })
}

pub async fn list(at: &Scoped, exts: &[String], limit: usize) -> Result<Value, String> {
    let (at, exts, limit) = (at.clone(), exts.to_vec(), limit);
    blocking(move || folders::list(&at, &exts, limit)).await
}

pub async fn search(
    at: &Scoped,
    query: &str,
    exts: &[String],
    include_dirs: bool,
    limit: usize,
) -> Result<Value, String> {
    let (at, query, exts, include_dirs, limit) = (
        at.clone(),
        query.to_string(),
        exts.to_vec(),
        include_dirs,
        limit,
    );
    blocking(move || folders::search(&at, &query, &exts, include_dirs, limit)).await
}

pub async fn read(at: &Scoped, base64: bool) -> Result<Value, String> {
    let meta = tokio::fs::metadata(&at.path)
        .await
        .map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("That is not a file.".into());
    }
    if meta.len() > MAX_READ_BYTES {
        return Err(format!("File is too large ({} bytes).", meta.len()));
    }
    let bytes = tokio::fs::read(&at.path).await.map_err(|e| e.to_string())?;
    let content = if base64 {
        base64::engine::general_purpose::STANDARD.encode(&bytes)
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    Ok(json!({
        "folder": at.folder,
        "path": at.label(),
        "size": bytes.len(),
        "mime": folders::mime(&at.path),
        "content": content,
    }))
}

pub async fn write(at: &Scoped, content: &str, base64: bool) -> Result<Value, String> {
    use tokio::io::AsyncWriteExt;
    let bytes = if base64 {
        base64::engine::general_purpose::STANDARD
            .decode(content.trim())
            .map_err(|e| format!("Content is not valid base64: {e}"))?
    } else {
        content.as_bytes().to_vec()
    };
    if let Some(dir) = at.path.parent() {
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|e| e.to_string())?;
    }
    // create_new: adding a file must never replace an existing one.
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&at.path)
        .await
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => format!(
                "{} already exists. Choose another name; existing files are never overwritten.",
                at.label()
            ),
            _ => e.to_string(),
        })?;
    file.write_all(&bytes).await.map_err(|e| e.to_string())?;
    file.flush().await.map_err(|e| e.to_string())?;
    Ok(json!({ "path": at.label(), "bytes": bytes.len() }))
}

pub async fn delete(at: &Scoped) -> Result<Value, String> {
    let meta = tokio::fs::symlink_metadata(&at.path)
        .await
        .map_err(|e| e.to_string())?;
    if meta.is_dir() {
        return Err("Only files can be deleted, not folders.".into());
    }
    tokio::fs::remove_file(&at.path)
        .await
        .map_err(|e| e.to_string())?;
    Ok(json!({ "deleted": at.label() }))
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}
