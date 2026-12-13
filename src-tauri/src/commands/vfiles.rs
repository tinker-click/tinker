//! Stored files (/files).
//!
//! The user's own actions from the /files screen, so none of them asks for approval.

use super::CmdResult;
use crate::state::AppState;
use serde_json::Value;
use std::borrow::Cow;
use tauri::{AppHandle, State};
use tenkts_store::Store;
use tinker_core::upload_picture as pictures;

/// Off the main thread, as the library may be a server.
#[tauri::command]
pub async fn vfiles_list(
    state: State<'_, AppState>,
    token: String,
    query: String,
    limit: Option<usize>,
) -> CmdResult<Vec<crate::files::VFile>> {
    state.check(&token)?;
    let cache = state.cache.clone();
    let limit = limit.unwrap_or(500).min(500);
    tauri::async_runtime::spawn_blocking(move || cache.vfile_list(query.trim(), "", "", limit))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// What the /files explorer shows: every folder (the page builds the tree) and one
/// page of the files in `folder` (`None`: the root), or, while `query` is not empty,
/// of the files in any folder that match it. A server from before pages has only
/// the whole list.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn vfiles_browse(
    state: State<'_, AppState>,
    token: String,
    folder: Option<i64>,
    query: String,
    sort: Option<String>,
    desc: Option<bool>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> CmdResult<Value> {
    state.check(&token)?;
    let cache = state.cache.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let folders = cache.vfolders()?;
        let q = tenkts_store::files::VFileQuery {
            folder,
            q: query.trim().to_string(),
            sort: sort.unwrap_or_default(),
            desc: desc.unwrap_or(false),
            limit,
            offset: offset.unwrap_or(0),
        };
        let page = cache.vfile_page(&q).or_else(|_| {
            let all = if q.q.is_empty() {
                cache.vfile_folder(folder)?
            } else {
                cache.vfile_list(&q.q, "", "", 500)?
            };
            Ok::<_, tenkts_store::db::Error>(q.page_of(all))
        })?;
        Ok::<_, tenkts_store::db::Error>(serde_json::json!({
            "folders": folders, "files": page.files, "next": page.next, "total": page.total,
        }))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// "New folder": a folder called `name` in `parent`; fails when there is one already.
#[tauri::command]
pub fn vfolder_create(
    state: State<'_, AppState>,
    token: String,
    parent: Option<i64>,
    name: String,
) -> CmdResult<crate::files::VFolder> {
    state.check(&token)?;
    let name = name.trim();
    let (folder, made) = state
        .cache
        .vfolder_create(parent, name)
        .map_err(|e| e.to_string())?;
    if !made {
        return Err(format!("There is already a folder called {name} there."));
    }
    Ok(folder)
}

#[tauri::command]
pub fn vfolder_rename(
    state: State<'_, AppState>,
    token: String,
    id: i64,
    name: String,
) -> CmdResult<()> {
    state.check(&token)?;
    state
        .cache
        .vfolder_rename(id, name.trim())
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Delete a folder with everything in it.
#[tauri::command]
pub fn vfolder_remove(state: State<'_, AppState>, token: String, id: i64) -> CmdResult<()> {
    state.check(&token)?;
    // The open copies of the files in it are forgotten too.
    let mut ids = vec![];
    let mut folders = vec![id];
    let all = state.cache.vfolders().map_err(|e| e.to_string())?;
    while let Some(f) = folders.pop() {
        ids.extend(
            state
                .cache
                .vfile_folder(Some(f))
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|v| v.id),
        );
        folders.extend(all.iter().filter(|c| c.parent_id == Some(f)).map(|c| c.id));
    }
    state.cache.vfolder_delete(id).map_err(|e| e.to_string())?;
    for id in ids {
        crate::files::forget_copy(id);
    }
    Ok(())
}

/// Move files and folders into `folder` (`None`: the root). Moves what it can
/// and says what could not be moved.
#[tauri::command]
pub fn vfiles_move(
    state: State<'_, AppState>,
    token: String,
    files: Vec<i64>,
    folders: Vec<i64>,
    folder: Option<i64>,
) -> CmdResult<Value> {
    state.check(&token)?;
    let mut failed = Vec::<String>::new();
    for id in files {
        if let Err(e) = state.cache.vfile_move(id, folder) {
            let name = state
                .cache
                .vfile_get(id)
                .map(|f| f.name)
                .unwrap_or_default();
            failed.push(format!("{name}: {e}"));
        }
    }
    for id in folders {
        if let Err(e) = state.cache.vfolder_move(id, folder) {
            failed.push(e.to_string());
        }
    }
    Ok(serde_json::json!({ "failed": failed }))
}

/// "Import folder": pick a folder on the computer and store it, with its
/// subfolders, in `folder` (`None`: the root). Only the types a person may add
/// are stored, each up to the upload limit; other files are skipped. `None`
/// when the person cancels; otherwise what `store_user_files` says, with
/// `skipped`, and the new folder's id.
#[tauri::command]
pub async fn vfiles_import_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    folder: Option<i64>,
) -> CmdResult<Option<Value>> {
    use tauri_plugin_dialog::DialogExt;
    state.check(&token)?;
    let start = dirs::document_dir().unwrap_or_else(crate::tools::home);
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Import folder")
            .set_directory(start)
            .blocking_pick_folder()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(dir) = picked.and_then(|p| p.into_path().ok()) else {
        return Ok(None);
    };
    let (cache, limit) = (state.cache.clone(), state.upload_limit());
    let report =
        tauri::async_runtime::spawn_blocking(move || import_dir(&*cache, limit, &dir, folder))
            .await
            .map_err(|e| e.to_string())??;
    Ok(Some(report))
}

/// Most files one folder import stores, so a whole drive is not copied by mistake.
const MAX_IMPORT: usize = 5000;

/// Store the folder `dir`, with its subfolders, as a folder of the same name
/// in `parent`. Hidden files and folders (".git") and links are left out.
fn import_dir(
    cache: &dyn Store,
    limit: u64,
    dir: &std::path::Path,
    parent: Option<i64>,
) -> Result<Value, String> {
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Imported".into());
    let (top, _) = cache
        .vfolder_create(parent, &name)
        .map_err(|e| e.to_string())?;
    let mut paths = Vec::new();
    let mut skipped = 0;
    let mut todo = vec![(dir.to_path_buf(), top.id)];
    while let Some((dir, id)) = todo.pop() {
        let mut entries: Vec<_> = std::fs::read_dir(&dir)
            .map_err(|e| format!("Could not read {}: {e}", dir.display()))?
            .filter_map(Result::ok)
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if name.starts_with('.') || kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                let (sub, _) = cache
                    .vfolder_create(Some(id), &name)
                    .map_err(|e| e.to_string())?;
                todo.push((entry.path(), sub.id));
            } else if crate::files::check_upload_type(&name).is_err() || paths.len() >= MAX_IMPORT {
                skipped += 1;
            } else {
                paths.push((entry.path(), id));
            }
        }
    }
    let mut report = Value::Object(Default::default());
    let (mut added, mut duplicates, mut failed) = (0, 0, Vec::<Value>::new());
    for (folder, group) in group_by_folder(paths) {
        let r = store_user_files(cache, limit, &group, Some(folder));
        added += r["added"].as_i64().unwrap_or(0);
        duplicates += r["duplicates"].as_i64().unwrap_or(0);
        failed.extend(r["failed"].as_array().cloned().unwrap_or_default());
    }
    report["added"] = added.into();
    report["duplicates"] = duplicates.into();
    report["failed"] = failed.into();
    report["skipped"] = skipped.into();
    report["folder"] = top.id.into();
    Ok(report)
}

/// The paths of each folder together, in the order the folders were met.
fn group_by_folder(paths: Vec<(std::path::PathBuf, i64)>) -> Vec<(i64, Vec<std::path::PathBuf>)> {
    let mut groups: Vec<(i64, Vec<std::path::PathBuf>)> = Vec::new();
    for (path, folder) in paths {
        match groups.iter_mut().find(|(f, _)| *f == folder) {
            Some((_, g)) => g.push(path),
            None => groups.push((folder, vec![path])),
        }
    }
    groups
}

/// Pick files with the system dialog and store them in `folder` (`None`: the
/// root). Returns how many were added, how many were already stored and the
/// files that failed.
#[tauri::command]
pub async fn vfiles_add(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    folder: Option<i64>,
) -> CmdResult<Value> {
    use tauri_plugin_dialog::DialogExt;
    state.check(&token)?;
    let start = dirs::document_dir().unwrap_or_else(crate::tools::home);
    let extensions: Vec<&str> = [crate::files::UPLOAD_EXTENSIONS, pictures::RAW_PHOTOS].concat();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Add files")
            .add_filter("Images, text and Excel files", &extensions)
            .set_directory(start)
            .blocking_pick_files()
    })
    .await
    .map_err(|e| e.to_string())?;
    let paths: Vec<std::path::PathBuf> = picked
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .collect();
    // Off the async runtime: a picture may be turned into a JPEG first.
    let (cache, limit) = (state.cache.clone(), state.upload_limit());
    tauri::async_runtime::spawn_blocking(move || store_user_files(&*cache, limit, &paths, folder))
        .await
        .map_err(|e| e.to_string())
}

/// Store files the person picked: only the types they may add
/// (`files::UPLOAD_EXTENSIONS`), each up to the upload `limit`
/// (`AppState::upload_limit`), in `folder`. Says how many were added, how many
/// were already stored and the files that failed.
fn store_user_files(
    cache: &dyn Store,
    limit: u64,
    paths: &[std::path::PathBuf],
    folder: Option<i64>,
) -> Value {
    let (mut added, mut duplicates, mut failed) = (0, 0, Vec::<String>::new());
    for p in paths {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let picture = pictures::is_raw_photo(&name) || shrinkable(&name);
        let checked = if pictures::is_raw_photo(&name) {
            Ok(())
        } else {
            crate::files::check_upload_type(&name)
        };
        let stored = checked
            .and_then(|()| std::fs::metadata(p).map_err(|e| e.to_string()))
            .and_then(|m| {
                if m.is_file() {
                    // `store_user_file` makes a picture over the limit smaller.
                    crate::files::check_upload(
                        m.len(),
                        if picture {
                            pictures::MAX_PICTURE_BYTES
                        } else {
                            limit
                        },
                    )
                } else {
                    Ok(()) // `read_disk` says what it is
                }
            })
            .and_then(|()| crate::files::read_disk(p))
            .and_then(|(bytes, modified)| {
                store_user_file(
                    cache,
                    limit,
                    &name,
                    folder,
                    &bytes,
                    Some(p.display().to_string()),
                    modified,
                )
            });
        match stored {
            Ok((_, true)) => added += 1,
            Ok((_, false)) => duplicates += 1,
            Err(e) => failed.push(format!("{name}: {e}")),
        }
    }
    serde_json::json!({ "added": added, "duplicates": duplicates, "failed": failed })
}

/// Store one file the person added, if it is of a type they may add and within
/// the upload limit. The stored file, and `true` when it is new, `false` when
/// it was already stored.
fn store_user_file(
    cache: &dyn Store,
    limit: u64,
    name: &str,
    folder: Option<i64>,
    bytes: &[u8],
    source_path: Option<String>,
    modified: Option<i64>,
) -> Result<(crate::files::VFile, bool), String> {
    let raw_photo = pictures::is_raw_photo(name);
    if !raw_photo {
        crate::files::check_upload_type(name)?;
    }
    // A picture over the limit is made smaller, so only a far larger one is refused.
    let picture = raw_photo || shrinkable(name);
    crate::files::check_upload(
        bytes.len() as u64,
        if picture {
            pictures::MAX_PICTURE_BYTES
        } else {
            limit
        },
    )?;
    // A camera raw photo becomes the full-size JPEG the camera put in it.
    let raw;
    let (name, bytes): (Cow<str>, &[u8]) = if raw_photo {
        raw = pictures::raw_to_jpeg(bytes, limit)?;
        let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
        (format!("{stem}.jpg").into(), &raw)
    } else {
        (name.into(), bytes)
    };
    let (name, bytes) = web_ready(&name, bytes)?;
    // A picture over the limit is made smaller instead of refused.
    let (name, bytes) = if bytes.len() as u64 > limit && shrinkable(&name) {
        let stem = name.rsplit_once('.').map_or(&*name, |(s, _)| s);
        (
            Cow::Owned(format!("{stem}.jpg")),
            Cow::Owned(pictures::shrink(&bytes, limit)?),
        )
    } else {
        (name, bytes)
    };
    crate::files::check_upload(bytes.len() as u64, limit)?;
    let new = crate::files::NewVFile {
        mime: crate::files::guess_mime(&name),
        name: name.to_string(),
        folder_id: folder,
        description: String::new(),
        tags: vec![],
        source: crate::files::ADDED_BY_USER.into(),
        source_path,
        original_modified_at: modified,
    };
    cache.vfile_insert(&new, &bytes).map_err(|e| e.to_string())
}

/// Pictures stored as they are: every browser shows them. A GIF can move and an
/// SVG is drawn, so turning either into a JPEG would lose something.
const WEB_PICTURES: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "svg"];

/// Pictures stored as a JPEG instead, since not every browser shows them (HEIC
/// photos from an iPhone or iCloud above all).
const JPEG_PICTURES: &[&str] = &["heic", "heif", "avif", "bmp", "tif", "tiff", "ico"];

/// The name and bytes to store for a file the person adds: a picture of a kind
/// not every browser shows becomes a JPEG named `<stem>.jpg`; anything else is
/// kept as it is. A photo whose bytes are HEIC is converted whatever its name
/// says, and one named `.heic` that is really a JPEG, PNG or WebP is only renamed.
fn web_ready<'a>(name: &'a str, bytes: &'a [u8]) -> Result<(Cow<'a, str>, Cow<'a, [u8]>), String> {
    let ext = crate::files::extension(name);
    let heif = is_heif(bytes);
    if !heif && !JPEG_PICTURES.contains(&ext.as_str()) {
        return Ok((name.into(), bytes.into()));
    }
    if heif && !WEB_PICTURES.contains(&ext.as_str()) && !JPEG_PICTURES.contains(&ext.as_str()) {
        return Ok((name.into(), bytes.into())); // not a picture by its name: left alone
    }
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    let renamed = |ext: &str| Cow::Owned(format!("{stem}.{ext}"));
    if !heif {
        match image::guess_format(bytes) {
            Ok(image::ImageFormat::Jpeg) => return Ok((renamed("jpg"), bytes.into())),
            Ok(image::ImageFormat::Png) => return Ok((renamed("png"), bytes.into())),
            Ok(image::ImageFormat::WebP) => return Ok((renamed("webp"), bytes.into())),
            _ => {}
        }
    }
    let jpeg = if heif {
        heic_to_jpeg_within(bytes, None, 90)?
    } else {
        picture_to_jpeg(bytes)?
    };
    Ok((renamed("jpg"), jpeg.into()))
}

/// Is this a HEIF photo of any kind (HEIC, or AVIF), by its bytes?
fn is_heif(bytes: &[u8]) -> bool {
    is_heic(bytes)
        || bytes.len() >= 12
            && &bytes[4..8] == b"ftyp"
            && matches!(&bytes[8..12], b"avif" | b"avis" | b"mif2" | b"mif3")
}

/// Decode a BMP, TIFF or ICO picture, turn it upright and encode it as a JPEG
/// (quality 90). JPEG has no transparency, so see-through parts become white.
fn picture_to_jpeg(bytes: &[u8]) -> Result<Vec<u8>, String> {
    pictures::to_jpeg(bytes)
}

/// Pictures that can be made smaller (as a JPEG) when over the upload limit, by
/// the name they are added with (`web_ready` turns the HEIC, BMP, TIFF and ICO ones
/// into JPEGs first). A GIF would stop moving and an SVG is drawn, so those are
/// refused instead.
fn shrinkable(name: &str) -> bool {
    let ext = crate::files::extension(name);
    !matches!(ext.as_str(), "gif" | "svg")
        && (WEB_PICTURES.contains(&ext.as_str()) || JPEG_PICTURES.contains(&ext.as_str()))
}

/// A file dropped on the message box: its bytes are the request's body, its
/// name (URI-encoded), the session token, its modification time (Unix
/// milliseconds, optional) and the folder to store it in (`x-folder`, optional;
/// the root without it) are headers. Returns `{file, added}`: the stored file,
/// and `added` false when it was already stored.
#[tauri::command]
pub async fn vfile_drop(
    state: State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> CmdResult<Value> {
    let header = |name: &str| {
        request
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
    };
    state.check(header("x-token"))?;
    // Headers carry only ASCII, so the page sends the name `encodeURIComponent`ed.
    let name = percent_encoding::percent_decode_str(header("x-name")).decode_utf8_lossy();
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default().trim();
    if name.is_empty() {
        return Err("The dropped file has no name.".into());
    }
    let modified = header("x-modified").parse::<i64>().ok().map(|ms| ms / 1000);
    let folder = header("x-folder").parse::<i64>().ok();
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("The dropped file's contents did not arrive.".into());
    };
    // Off the async runtime: a picture may be turned into a JPEG first.
    let (name, bytes) = (name.to_string(), bytes.clone());
    let (cache, limit) = (state.cache.clone(), state.upload_limit());
    let (file, added) = tauri::async_runtime::spawn_blocking(move || {
        store_user_file(&*cache, limit, &name, folder, &bytes, None, modified)
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(serde_json::json!({ "file": file, "added": added }))
}

/// A zip file dropped on the message box or in /files: what is in it is stored,
/// with its subfolders, in a folder named after the zip in `x-folder` (the root
/// without it). Headers and body as for `vfile_drop`; the result is what
/// `vfiles_import_folder` says.
#[tauri::command]
pub async fn vfile_drop_zip(
    state: State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> CmdResult<Value> {
    let header = |name: &str| {
        request
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
    };
    state.check(header("x-token"))?;
    let name = percent_encoding::percent_decode_str(header("x-name")).decode_utf8_lossy();
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default().trim();
    let stem = name
        .rsplit_once('.')
        .map_or(name, |(s, _)| s)
        .trim()
        .to_string();
    let folder = header("x-folder").parse::<i64>().ok();
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("The dropped file's contents did not arrive.".into());
    };
    let bytes = bytes.clone();
    let (cache, limit) = (state.cache.clone(), state.upload_limit());
    tauri::async_runtime::spawn_blocking(move || {
        let stem = if stem.is_empty() { "Unzipped" } else { &stem };
        import_zip(&*cache, limit, &bytes, stem, folder)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Most bytes one zip unpacks to, so a small zip cannot fill the disk.
const MAX_UNZIPPED: u64 = 4 << 30;

/// Store what is in the zip `bytes` as a folder called `name` in `parent`, its
/// folders as folders. Hidden files and folders (".git", "__MACOSX") are left
/// out; when everything is in one folder, that folder's contents go straight
/// into the new one.
fn import_zip(
    cache: &dyn Store,
    limit: u64,
    bytes: &[u8],
    name: &str,
    parent: Option<i64>,
) -> Result<Value, String> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|_| "This is not a zip file, or it is damaged.".to_string())?;
    // Each entry's folders and name, without what is hidden.
    let hidden = |p: &[String]| p.iter().any(|c| c.starts_with('.') || c == "__MACOSX");
    let mut entries: Vec<(usize, Vec<String>, bool)> = (0..zip.len())
        .filter_map(|i| {
            let entry = zip.by_index_raw(i).ok()?;
            let path: Vec<String> = entry
                .enclosed_name()?
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            (!path.is_empty() && !hidden(&path)).then(|| (i, path, entry.is_dir()))
        })
        .collect();
    let first = entries.first().map(|(_, p, _)| p[0].clone());
    let one_folder = entries
        .iter()
        .all(|(_, p, dir)| (p.len() > 1 || *dir) && Some(&p[0]) == first.as_ref());
    if one_folder {
        for (_, p, _) in &mut entries {
            p.remove(0);
        }
        entries.retain(|(_, p, _)| !p.is_empty());
    }
    let (top, _) = cache
        .vfolder_create(parent, name)
        .map_err(|e| e.to_string())?;
    let mut folders = std::collections::HashMap::<Vec<String>, i64>::new();
    folders.insert(vec![], top.id);
    let mut folder_of = |dirs: &[String]| -> Result<i64, String> {
        for n in 1..=dirs.len() {
            if !folders.contains_key(&dirs[..n]) {
                let (sub, _) = cache
                    .vfolder_create(Some(folders[&dirs[..n - 1]]), &dirs[n - 1])
                    .map_err(|e| e.to_string())?;
                folders.insert(dirs[..n].to_vec(), sub.id);
            }
        }
        Ok(folders[dirs])
    };
    let (mut added, mut duplicates, mut skipped) = (0, 0, 0);
    let mut failed = Vec::<String>::new();
    let (mut stored, mut total) = (0, 0u64);
    for (i, path, dir) in entries {
        if dir {
            folder_of(&path)?;
            continue;
        }
        let (name, dirs) = path.split_last().expect("not empty");
        if crate::files::check_upload_type(name).is_err() || stored >= MAX_IMPORT {
            skipped += 1;
            continue;
        }
        stored += 1;
        let read = (|| {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            crate::files::check_upload(entry.size(), limit)?;
            let modified = entry.last_modified().and_then(unix_time);
            let mut data = Vec::new();
            entry
                .by_ref()
                .take(limit + 1)
                .read_to_end(&mut data)
                .map_err(|e| e.to_string())?;
            crate::files::check_upload(data.len() as u64, limit)?;
            Ok::<_, String>((data, modified))
        })();
        let result = read.and_then(|(data, modified)| {
            total += data.len() as u64;
            if total > MAX_UNZIPPED {
                return Err("The zip unpacks to too much.".to_string());
            }
            store_user_file(
                cache,
                limit,
                name,
                Some(folder_of(dirs)?),
                &data,
                None,
                modified,
            )
        });
        match result {
            Ok((_, true)) => added += 1,
            Ok((_, false)) => duplicates += 1,
            Err(e) => failed.push(format!("{}: {e}", path.join("/"))),
        }
    }
    Ok(serde_json::json!({
        "added": added,
        "duplicates": duplicates,
        "failed": failed,
        "skipped": skipped,
        "folder": top.id,
    }))
}

/// A zip entry's time (local, taken as UTC) in Unix seconds.
fn unix_time(t: zip::DateTime) -> Option<i64> {
    let date = chrono::NaiveDate::from_ymd_opt(t.year().into(), t.month().into(), t.day().into())?;
    let time = date.and_hms_opt(t.hour().into(), t.minute().into(), t.second().into())?;
    Some(time.and_utc().timestamp())
}

/// The text of a file dropped on the message box, to attach to the next request.
/// Its raw bytes are the body and its name the `x-name` header, as for `vfile_drop`.
/// `None` when it is neither a document nor a text file (the page stores it
/// instead); a failure is `too_large`, `empty` or `unreadable`.
#[tauri::command]
pub async fn extract_text(
    state: State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> CmdResult<Option<String>> {
    let header = |name: &str| {
        request
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
    };
    state.check(header("x-token"))?;
    let name = percent_encoding::percent_decode_str(header("x-name"))
        .decode_utf8_lossy()
        .into_owned();
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("The dropped file's contents did not arrive.".into());
    };
    let bytes = bytes.clone();
    let text = tauri::async_runtime::spawn_blocking(move || {
        tinker_core::documents::extract_text(&name, &bytes)
    })
    .await
    .map_err(|e| e.to_string())?;
    use tinker_core::documents::Error;
    match text {
        Ok(text) => Ok(Some(text)),
        Err(Error::Unsupported) => Ok(None),
        Err(Error::TooLarge) => Err("too_large".into()),
        Err(Error::Empty) => Err("empty".into()),
        Err(Error::Unreadable) => Err("unreadable".into()),
    }
}

/// The text of a stored file, to attach to the next request as if it had been dropped
/// on the message box (same results as `extract_text`).
#[tauri::command]
pub async fn vfile_text(
    state: State<'_, AppState>,
    token: String,
    id: i64,
) -> CmdResult<Option<String>> {
    state.check(&token)?;
    let file = state
        .cache
        .vfile_get(id)
        .ok_or("That file no longer exists.")?;
    let bytes = state
        .cache
        .vfile_data(id)
        .ok_or("The file's data is missing.")?;
    let name = file.name;
    let text = tauri::async_runtime::spawn_blocking(move || {
        tinker_core::documents::extract_text(&name, &bytes)
    })
    .await
    .map_err(|e| e.to_string())?;
    use tinker_core::documents::Error;
    match text {
        Ok(text) => Ok(Some(text)),
        Err(Error::Unsupported) => Ok(None),
        Err(Error::TooLarge) => Err("too_large".into()),
        Err(Error::Empty) => Err("empty".into()),
        Err(Error::Unreadable) => Err("unreadable".into()),
    }
}

/// A stored picture's media type and base64 data, for the page to scale and attach
/// to the next request.
#[tauri::command]
pub async fn vfile_picture(
    state: State<'_, AppState>,
    token: String,
    id: i64,
) -> CmdResult<serde_json::Value> {
    use base64::Engine;
    state.check(&token)?;
    let file = state
        .cache
        .vfile_get(id)
        .ok_or("That file no longer exists.")?;
    let bytes = state
        .cache
        .vfile_data(id)
        .ok_or("The file's data is missing.")?;
    Ok(serde_json::json!({
        "mime": file.mime,
        "data": base64::engine::general_purpose::STANDARD.encode(bytes),
    }))
}

#[tauri::command]
pub async fn vfile_open_ui(state: State<'_, AppState>, token: String, id: i64) -> CmdResult<()> {
    state.check(&token)?;
    crate::files::open_stored(&state.cache, id).map(|_| ())
}

/// Save a stored file to a place the user picks. Returns the path, or `None`
/// when they cancel. The dialog asks before replacing an existing file.
#[tauri::command]
pub async fn vfile_export_ui(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    id: i64,
) -> CmdResult<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    state.check(&token)?;
    let file = state
        .cache
        .vfile_get(id)
        .ok_or("That file no longer exists.")?;
    let name = crate::files::disk_name(&file.name);
    let dir = dirs::document_dir().unwrap_or_else(crate::tools::home);
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Save file")
            .set_directory(dir)
            .set_file_name(name)
            .blocking_save_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(path) = picked.and_then(|p| p.into_path().ok()) else {
        return Ok(None);
    };
    let bytes = state
        .cache
        .vfile_data(id)
        .ok_or("The file's data is missing.")?;
    std::fs::write(&path, bytes).map_err(|e| format!("Could not save: {e}"))?;
    Ok(Some(path.display().to_string()))
}

#[tauri::command]
pub fn vfile_remove(state: State<'_, AppState>, token: String, id: i64) -> CmdResult<()> {
    state.check(&token)?;
    state.cache.vfile_delete(id).map_err(|e| e.to_string())?;
    crate::files::forget_copy(id);
    Ok(())
}

#[tauri::command]
pub fn vfile_update(
    state: State<'_, AppState>,
    token: String,
    id: i64,
    name: String,
    description: String,
    tags: String,
) -> CmdResult<()> {
    state.check(&token)?;
    let name = name.trim().to_string();
    // A name from before folders may keep its slashes; a new one has none.
    let old = state
        .cache
        .vfile_get(id)
        .map(|f| f.name)
        .unwrap_or_default();
    if name != old {
        crate::files::check_name(&name)?;
    }
    let tags = crate::files::clean_tags([tags.as_str()]);
    state
        .cache
        .vfile_update(id, &name, description.trim(), &tags)
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// "Create database": put the data of a stored CSV or Excel file in
/// `<name>.sqlite` (in the TenKts data folder, under `databases`) and add it
/// to the SQLite connector. `name` is the database's name (default: the
/// file's). Returns the database's file name, path and tables, or, when that
/// database already exists and `replace` is false, `{exists: true, name,
/// suggestion}` with a name that is still free.
#[tauri::command]
pub async fn vfile_create_database(
    state: State<'_, AppState>,
    token: String,
    id: i64,
    name: Option<String>,
    replace: bool,
) -> CmdResult<Value> {
    state.check(&token)?;
    crate::tabular::create_database(&state, id, name.as_deref(), replace).await
}

/// View > Databases: the databases made from stored CSV and Excel files.
#[tauri::command]
pub fn databases_list(state: State<'_, AppState>, token: String) -> CmdResult<Vec<Value>> {
    state.check(&token)?;
    Ok(crate::databases::list(&state))
}

/// Delete a database made by "Create database" (the stored file stays).
#[tauri::command]
pub fn database_delete(state: State<'_, AppState>, token: String, name: String) -> CmdResult<()> {
    state.check(&token)?;
    crate::databases::delete(&state, &name)
}

/// Link a database to the stored CSV or Excel file it was made from.
#[tauri::command]
pub fn database_relink(
    state: State<'_, AppState>,
    token: String,
    name: String,
    id: i64,
) -> CmdResult<()> {
    state.check(&token)?;
    crate::databases::relink(&state, &name, id)
}

/// Build a database again from the stored file it was made from.
#[tauri::command]
pub async fn database_recreate(
    state: State<'_, AppState>,
    token: String,
    name: String,
) -> CmdResult<Value> {
    state.check(&token)?;
    crate::databases::recreate(&state, &name).await
}

/// "Convert to JPG": replace a stored HEIC photo with a JPEG of the same name
/// (`.jpg`), keeping its description and tags. Returns the new file.
#[tauri::command]
pub async fn vfile_convert_heic(
    state: State<'_, AppState>,
    token: String,
    id: i64,
) -> CmdResult<crate::files::VFile> {
    state.check(&token)?;
    let file = state
        .cache
        .vfile_get(id)
        .ok_or("That file no longer exists.")?;
    if !matches!(
        crate::files::extension(&file.name).as_str(),
        "heic" | "heif"
    ) {
        return Err("Only HEIC files can be converted.".into());
    }
    let bytes = state
        .cache
        .vfile_data(id)
        .ok_or("The file's data is missing.")?;
    let jpeg = tauri::async_runtime::spawn_blocking(move || heic_to_jpeg(&bytes))
        .await
        .map_err(|e| e.to_string())??;
    let stem = file
        .name
        .rsplit_once('.')
        .map_or(file.name.as_str(), |(s, _)| s);
    let new = crate::files::NewVFile {
        name: format!("{stem}.jpg"),
        folder_id: file.folder_id,
        mime: "image/jpeg".into(),
        description: file.description.clone(),
        tags: file.tags.clone(),
        source: file.source.clone(),
        source_path: file.source_path.clone(),
        original_modified_at: file.original_modified_at,
    };
    let (converted, _) = state
        .cache
        .vfile_insert(&new, &jpeg)
        .map_err(|e| e.to_string())?;
    state.cache.vfile_delete(id).map_err(|e| e.to_string())?;
    crate::files::forget_copy(id);
    Ok(converted)
}

/// Decode a HEIC photo and encode it as a JPEG (quality 90).
fn heic_to_jpeg(bytes: &[u8]) -> Result<Vec<u8>, String> {
    heic_to_jpeg_within(bytes, None, 90)
}

/// Is this a HEIC/HEIF photo, by its bytes (an ISO `ftyp` box with a HEIF brand)?
pub(crate) fn is_heic(bytes: &[u8]) -> bool {
    bytes.len() >= 12
        && &bytes[4..8] == b"ftyp"
        && matches!(
            &bytes[8..12],
            b"heic"
                | b"heix"
                | b"hevc"
                | b"hevx"
                | b"heim"
                | b"heis"
                | b"hevm"
                | b"hevs"
                | b"mif1"
                | b"msf1"
        )
}

/// Decode a HEIC photo and encode it as a JPEG, scaled down (never up) so its longer
/// side is at most `max_side` when one is given.
pub(crate) fn heic_to_jpeg_within(
    bytes: &[u8],
    max_side: Option<u32>,
    quality: u8,
) -> Result<Vec<u8>, String> {
    let out = heic::DecoderConfig::new()
        .decode(bytes, heic::PixelLayout::Rgb8)
        .map_err(|e| format!("Could not read the HEIC file: {e}"))?;
    let (w, h) = (out.width, out.height);
    let img = image::RgbImage::from_raw(w, h, out.data)
        .ok_or("Could not read the HEIC file: the picture is damaged")?;
    let img = match max_side {
        Some(max) if w.max(h) > max => {
            let scale = max as f64 / w.max(h) as f64;
            let nw = ((w as f64 * scale).round() as u32).max(1);
            let nh = ((h as f64 * scale).round() as u32).max(1);
            image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle)
        }
        _ => img,
    };
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, quality)
        .encode(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|e| format!("Could not write the JPG: {e}"))?;
    Ok(jpeg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tenkts_store::SqliteStore;

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, data) in entries {
            if name.ends_with('/') {
                z.add_directory(*name, zip::write::SimpleFileOptions::default())
                    .unwrap();
            } else {
                z.start_file(*name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                z.write_all(data).unwrap();
            }
        }
        z.finish().unwrap().into_inner()
    }

    fn picture(format: image::ImageFormat) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(4, 3, image::Rgba([200, 10, 10, 0]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    #[test]
    fn pictures_not_every_browser_shows_are_stored_as_jpeg() {
        for (name, format) in [
            ("scan.bmp", image::ImageFormat::Bmp),
            ("Scan.TIFF", image::ImageFormat::Tiff),
            ("icon.ico", image::ImageFormat::Ico),
        ] {
            let original = picture(format);
            let (stored, bytes) = web_ready(name, &original).unwrap();
            assert_eq!(stored.rsplit_once('.').unwrap().1, "jpg", "{name}");
            assert_eq!(
                image::guess_format(&bytes).unwrap(),
                image::ImageFormat::Jpeg
            );
            // See-through became white, not black.
            let px = image::load_from_memory(&bytes)
                .unwrap()
                .to_rgb8()
                .get_pixel(1, 1)
                .0;
            assert!(px.iter().all(|&c| c > 240), "{name}: {px:?}");
        }
    }

    #[test]
    fn web_pictures_and_other_files_are_kept_as_they_are() {
        let png = picture(image::ImageFormat::Png);
        for name in ["a.png", "b.gif", "c.svg", "notes.txt"] {
            let (stored, bytes) = web_ready(name, &png).unwrap();
            assert_eq!((stored.as_ref(), bytes.as_ref()), (name, png.as_slice()));
        }
        // Named HEIC but really a PNG: only renamed.
        let (stored, bytes) = web_ready("IMG_1.HEIC", &png).unwrap();
        assert_eq!(
            (stored.as_ref(), bytes.as_ref()),
            ("IMG_1.png", png.as_slice())
        );
    }

    /// A picture of noise, which a JPEG cannot squeeze much.
    fn noise(w: u32, h: u32) -> image::RgbImage {
        let mut seed = 1u32;
        image::RgbImage::from_fn(w, h, |_, _| {
            let mut next = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            };
            image::Rgb([next(), next(), next()])
        })
    }

    #[test]
    fn a_picture_over_the_limit_is_made_smaller() {
        let store = SqliteStore::in_memory();
        let mut png = std::io::Cursor::new(Vec::new());
        noise(800, 600)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let limit = 100_000;
        assert!(png.len() as u64 > limit);
        let (file, _) = store_user_file(&store, limit, "big.png", None, &png, None, None).unwrap();
        assert_eq!(file.name, "big.jpg");
        let bytes = store.vfile_data(file.id).unwrap();
        assert!(bytes.len() as u64 <= limit, "{}", bytes.len());
        let img = image::load_from_memory(&bytes).unwrap();
        assert!(img.width() < 800 && img.width() as f64 / img.height() as f64 > 1.3);
        // A GIF is not made smaller: it would stop moving.
        assert!(store_user_file(&store, 10, "a.gif", None, &[b'G'; 100], None, None).is_err());
    }

    #[test]
    fn a_raw_photo_is_stored_as_the_jpeg_in_it_upright() {
        let store = SqliteStore::in_memory();
        let mut preview = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut preview, 90)
            .encode_image(&noise(300, 200))
            .unwrap();
        let mut thumb = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut thumb)
            .encode_image(&noise(30, 20))
            .unwrap();
        // A little-endian TIFF whose first IFD says "rotate 90° clockwise" (6).
        let mut raw = b"II*\0\x08\0\0\0".to_vec();
        raw.extend([
            1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ]);
        raw.extend(&thumb);
        raw.extend(b"raw sensor data \xFF\xD8\xFF not a jpeg");
        raw.extend(&preview);
        let (file, _) =
            store_user_file(&store, 1 << 20, "IMG_1.CR2", None, &raw, None, None).unwrap();
        assert_eq!(file.name, "IMG_1.jpg");
        let bytes = store.vfile_data(file.id).unwrap();
        let img = image::load_from_memory(&bytes).unwrap();
        assert_eq!((img.width(), img.height()), (200, 300));
        assert!(
            store_user_file(&store, 1 << 20, "x.nef", None, b"II*\0nothing", None, None).is_err()
        );
    }

    #[test]
    fn a_damaged_picture_is_refused() {
        assert!(web_ready("x.heic", b"\0\0\0\x18ftypheic\0\0\0\0mif1heic").is_err());
        assert!(web_ready("x.bmp", b"not a picture").is_err());
    }

    #[test]
    fn unzips_into_a_folder_with_its_subfolders() {
        let store = SqliteStore::in_memory();
        let bytes = zip_of(&[
            ("notes.txt", b"hello"),
            ("pics/a.png", b"png"),
            ("pics/deep/b.md", b"# b"),
            ("tool.exe", b"MZ"),
            ("__MACOSX/._notes.txt", b"x"),
            (".hidden.txt", b"x"),
            ("../escape.txt", b"x"),
        ]);
        let r = import_zip(&store, 1 << 20, &bytes, "stuff", None).unwrap();
        assert_eq!(r["added"], 3);
        assert_eq!(r["skipped"], 1);
        assert_eq!(r["failed"].as_array().unwrap().len(), 0);
        let folders = store.vfolders().unwrap();
        let id = |name: &str| folders.iter().find(|f| f.name == name).unwrap().id;
        assert_eq!(r["folder"], id("stuff"));
        let names = |f| -> Vec<String> {
            store
                .vfile_folder(Some(f))
                .unwrap()
                .into_iter()
                .map(|v| v.name)
                .collect()
        };
        assert_eq!(names(id("stuff")), ["notes.txt"]);
        assert_eq!(names(id("pics")), ["a.png"]);
        assert_eq!(names(id("deep")), ["b.md"]);
    }

    #[test]
    fn a_single_top_folder_is_not_repeated_and_large_files_fail() {
        let store = SqliteStore::in_memory();
        let bytes = zip_of(&[
            ("photos/", b""),
            ("photos/a.txt", b"a"),
            ("photos/big.txt", &[b'x'; 64]),
        ]);
        let r = import_zip(&store, 16, &bytes, "photos", None).unwrap();
        assert_eq!(r["added"], 1);
        assert_eq!(r["failed"].as_array().unwrap().len(), 1);
        assert_eq!(store.vfolders().unwrap().len(), 1);
        assert!(import_zip(&store, 16, b"not a zip", "x", None).is_err());
    }
}
