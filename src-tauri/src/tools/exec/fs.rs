//! Files and folders anywhere on the computer (always approved first).

use super::MAX_READ_BYTES;
use base64::Engine;
use serde_json::{json, Value};
use std::path::Path;

pub async fn read_file(path: &Path, base64: bool) -> Result<Value, String> {
    let meta = tokio::fs::metadata(path).await.map_err(|e| e.to_string())?;
    if meta.len() > MAX_READ_BYTES {
        return Err(format!("File is too large ({} bytes).", meta.len()));
    }
    let bytes = tokio::fs::read(path).await.map_err(|e| e.to_string())?;
    let content = if base64 {
        base64::engine::general_purpose::STANDARD.encode(&bytes)
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    Ok(json!({ "path": path.display().to_string(), "size": bytes.len(), "content": content }))
}

pub async fn write_file(path: &Path, content: &str) -> Result<Value, String> {
    if let Some(dir) = path.parent() {
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|e| e.to_string())?;
    }
    tokio::fs::write(path, content)
        .await
        .map_err(|e| e.to_string())?;
    Ok(json!({ "path": path.display().to_string(), "bytes": content.len() }))
}

pub async fn list_dir(path: &Path) -> Result<Value, String> {
    let mut rd = tokio::fs::read_dir(path).await.map_err(|e| e.to_string())?;
    let mut entries = Vec::new();
    while let Some(e) = rd.next_entry().await.map_err(|e| e.to_string())? {
        let meta = e.metadata().await.ok();
        entries.push(json!({
            "name": e.file_name().to_string_lossy(),
            "is_dir": meta.as_ref().is_some_and(|m| m.is_dir()),
            "size": meta.as_ref().map(|m| m.len()).unwrap_or(0),
        }));
        if entries.len() >= 2000 {
            break;
        }
    }
    entries.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(json!({ "path": path.display().to_string(), "entries": entries }))
}
