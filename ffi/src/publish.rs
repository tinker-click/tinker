//! Publishing an app as a web page at `tinker.click/<handle>/<name>`: the page name from
//! the title, which stored pictures the page may carry, and the page itself with those
//! pictures cleaned of metadata and written into it (`tinker_core::publish`, the same
//! rules as the desktop's Publish card). The server calls are in the app.

use crate::{failed, CoreError};
use tinker_core::publish::{self, Picture};

/// The page name the Publish card starts with: the app's title in lower case, words joined by `-`.
#[uniffi::export]
pub fn publish_slug(title: String) -> String {
    publish::slugify(&title)
}

/// The title a page is published with: the one typed, else the app's own.
#[uniffi::export]
pub fn publish_page_title(typed: String, app_title: String) -> String {
    publish::page_title(Some(&typed), &app_title)
}

/// The key the library keeps a page's app under (`meta_set`), so the list of published
/// apps can open the app a page was made from.
#[uniffi::export]
pub fn publish_page_key(slug: String) -> String {
    publish::page_key(&slug)
}

/// The stored pictures the app's code names, in order (their ids).
#[uniffi::export]
pub fn publish_named_files(html: String) -> Vec<i64> {
    publish::referenced_ids(&html)
}

/// Which of these stored files (`names`, their names) the app's code names by name, as a
/// string of its own (`'logo.jpg'`): an app that finds its picture with `files.list` and
/// picks it by name names no id. All false for an app that reads no stored files.
#[uniffi::export]
pub fn publish_names_files(html: String, names: Vec<String>) -> Vec<bool> {
    let reads = publish::reads_files(&html);
    names
        .iter()
        .map(|n| reads && publish::names_file(&html, n))
        .collect()
}

/// Does the app read stored files (so the person should choose which pictures go with it)?
#[uniffi::export]
pub fn publish_reads_files(html: String) -> bool {
    publish::reads_files(&html)
}

/// Is a stored file of a type a page may carry (by its recorded type)?
#[uniffi::export]
pub fn publish_offers(mime: String) -> bool {
    publish::offered(&mime)
}

/// A stored picture chosen to go with the page.
#[derive(Clone, Debug, uniffi::Record)]
pub struct PublishPicture {
    pub id: i64,
    pub name: String,
    pub created_at: i64,
    pub data: Vec<u8>,
}

/// The page to send to the server: the app (its file header dropped) with the pictures
/// checked, cleaned and written into it. The error says what a picture or the whole page lacks.
#[uniffi::export]
pub fn publish_build_page(
    html: String,
    pictures: Vec<PublishPicture>,
) -> Result<String, CoreError> {
    let (_, html) = tinker_core::appfile::decode(&html);
    let pictures = pictures
        .iter()
        .map(|p| Picture::new(p.id, &p.name, p.created_at, &p.data))
        .collect::<Result<Vec<_>, _>>()
        .map_err(failed)?;
    publish::embed(&html, &pictures).map_err(failed)
}

/// A picture as a data URL, to look at in the Publish card.
#[uniffi::export]
pub fn publish_picture_preview(data: Vec<u8>) -> Result<String, CoreError> {
    publish::preview(&data).map_err(failed)
}

/// A handle to offer someone who has none, from their name or email (lower case, letters and digits).
/// The server offers one too (`handle_suggestion`); this is for a server that does not.
#[uniffi::export]
pub fn publish_handle_from(name: String, email: String) -> String {
    let alnum = |t: &str| -> String {
        t.chars()
            .flat_map(|c| c.to_lowercase())
            .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            .collect()
    };
    let local = email.split('@').next().unwrap_or("");
    [name.as_str(), local]
        .iter()
        .map(|t| alnum(t))
        .find(|b| b.len() >= 3)
        .map(|b| b.chars().take(26).collect())
        .unwrap_or_else(|| "user".into())
}

/// What the app's `tinker-shared` block declares, as JSON: `{"collections": …}`, or
/// `{"error": …}` when the block is wrong; `None` when it has none (the desktop's `shared_of`).
#[uniffi::export]
pub fn shared_block(html: String) -> Option<String> {
    tinker_core::shared::find(&html).map(|m| {
        match m {
            Ok(m) => serde_json::json!({ "collections": m }),
            Err(e) => serde_json::json!({ "error": e }),
        }
        .to_string()
    })
}

/// A picture the app made ready for its page: its bytes as the page carries them (a HEIC
/// photo already a JPEG) and where it came from. `kind` is `file` (a stored picture: `id`,
/// `name`, `created_at`), `folder` (a shared folder's: `folder`, `path`, `modified`) or `web`
/// (`url`); the other fields are empty.
#[derive(Clone, Debug, uniffi::Record)]
pub struct ReadyPicture {
    pub kind: String,
    pub id: i64,
    pub name: String,
    pub created_at: i64,
    pub folder: String,
    pub path: String,
    pub modified: i64,
    pub url: String,
    pub data: Vec<u8>,
}

/// A picture for the server, as it keeps it: cleaned, named by its SHA-256.
#[derive(Clone, Debug, uniffi::Record)]
pub struct KeptPicture {
    pub sha256: String,
    pub data: Vec<u8>,
}

/// A page for a server that keeps pictures apart from the pages: `html` lists them by
/// hash, `files` are the hashes to send with the page (`files` in `PUT /v1/site/apps/<slug>`),
/// and `uploads` the pictures themselves, to send the ones `POST /v1/site/files/missing`
/// names (`PUT /v1/site/files/<sha256>`, the bytes as the body).
#[derive(Clone, Debug, uniffi::Record)]
pub struct PreparedPage {
    pub html: String,
    pub files: Vec<String>,
    pub uploads: Vec<KeptPicture>,
}

/// The page to send to a server that keeps pictures (the desktop's way, publish_pictures.rs):
/// the app (its file header dropped) with its pictures checked, cleaned and listed by hash.
/// The error says what a picture or the whole page lacks. A server without those calls
/// (404) takes `publish_build_page` instead, with the stored pictures only.
#[uniffi::export]
pub fn publish_prepare_page(
    html: String,
    pictures: Vec<ReadyPicture>,
) -> Result<PreparedPage, CoreError> {
    let (page, list, uploads) = kept_page(&html, &pictures)?;
    Ok(PreparedPage {
        html: page,
        files: list.pictures().into_iter().map(|(sha, _)| sha).collect(),
        uploads,
    })
}

/// The app with its pictures checked, cleaned and listed by hash, the list, and the
/// pictures themselves (one of each hash).
fn kept_page(
    html: &str,
    pictures: &[ReadyPicture],
) -> Result<(String, publish::PageList, Vec<KeptPicture>), CoreError> {
    let (_, html) = tinker_core::appfile::decode(html);
    let mut list = publish::PageList::default();
    let mut uploads: Vec<KeptPicture> = Vec::new();
    for p in pictures {
        let label = match p.kind.as_str() {
            "folder" => format!("{}/{}", p.folder, p.path),
            "web" => p.url.clone(),
            _ => p.name.clone(),
        };
        let k = publish::Kept::new(&label, &p.data).map_err(failed)?;
        let (mime, size, sha256) = (k.mime.to_string(), k.bytes.len(), k.sha256.clone());
        match p.kind.as_str() {
            "file" => list.files.push(publish::ListedFile {
                id: p.id,
                name: p.name.clone(),
                mime,
                size,
                created_at: p.created_at,
                sha256,
            }),
            "folder" => list.folders.push(publish::ListedFolder {
                folder: p.folder.clone(),
                path: p.path.clone(),
                mime,
                size,
                modified: p.modified,
                sha256,
            }),
            "web" => list.fetched.push(publish::ListedWeb {
                url: p.url.clone(),
                mime,
                size,
                sha256,
            }),
            other => return Err(failed(format!("Unknown kind of picture “{other}”."))),
        }
        if !uploads.iter().any(|u| u.sha256 == k.sha256) {
            uploads.push(KeptPicture {
                sha256: k.sha256,
                data: k.bytes,
            });
        }
    }
    let page = publish::list(&html, &list).map_err(failed)?;
    Ok((page, list, uploads))
}

/// Publish's Preview as a visitor (the desktop's `publish_preview`): the pictures the page
/// would carry, checked as publishing checks them (the error is the one Publish would give),
/// as JSON for the preview's bridge (`visitorBridge` in ui/js/publish-preview.js):
/// `{"files": [...], "folders": [...], "fetched": [...]}`, each entry as the page lists it
/// with its bytes in `data` (base64). `kept`: the server keeps pictures apart from the
/// pages; without it only stored pictures go, inside the page.
#[uniffi::export]
pub fn publish_visitor_pictures(
    html: String,
    pictures: Vec<ReadyPicture>,
    kept: bool,
) -> Result<String, CoreError> {
    use base64::Engine;
    use serde_json::{json, Value};
    let with_data = |entry: Value, data: String| -> Value {
        let mut v = entry;
        if let Some(o) = v.as_object_mut() {
            o.insert("data".into(), Value::String(data));
        }
        v
    };
    if kept {
        let (_, list, uploads) = kept_page(&html, &pictures)?;
        let data_of = |sha: &str| {
            uploads
                .iter()
                .find(|u| u.sha256 == sha)
                .map(|u| base64::engine::general_purpose::STANDARD.encode(&u.data))
                .unwrap_or_default()
        };
        let files: Vec<Value> = list
            .files
            .iter()
            .map(|f| {
                with_data(
                    serde_json::to_value(f).unwrap_or_default(),
                    data_of(&f.sha256),
                )
            })
            .collect();
        let folders: Vec<Value> = list
            .folders
            .iter()
            .map(|f| {
                with_data(
                    serde_json::to_value(f).unwrap_or_default(),
                    data_of(&f.sha256),
                )
            })
            .collect();
        let fetched: Vec<Value> = list
            .fetched
            .iter()
            .map(|f| {
                with_data(
                    serde_json::to_value(f).unwrap_or_default(),
                    data_of(&f.sha256),
                )
            })
            .collect();
        return Ok(json!({ "files": files, "folders": folders, "fetched": fetched }).to_string());
    }
    if let Some(other) = pictures.iter().find(|p| p.kind != "file") {
        let label = if other.kind == "web" {
            other.url.clone()
        } else {
            format!("{}/{}", other.folder, other.path)
        };
        return Err(failed(format!(
            "“{label}”: this server cannot carry pictures from shared folders or the web. Untick it."
        )));
    }
    let (_, page) = tinker_core::appfile::decode(&html);
    let inline = pictures
        .iter()
        .map(|p| Picture::new(p.id, &p.name, p.created_at, &p.data))
        .collect::<Result<Vec<_>, _>>()
        .map_err(failed)?;
    publish::embed(&page, &inline).map_err(failed)?;
    let files: Vec<Value> = inline
        .iter()
        .map(|p| serde_json::to_value(p).unwrap_or_default())
        .collect();
    Ok(json!({ "files": files, "folders": [], "fetched": [] }).to_string())
}

/// Where the library keeps the record of the pictures app `app_id` showed (`meta_set`).
#[uniffi::export]
pub fn shown_record_key(app_id: i64) -> String {
    tinker_core::shown::record_key(app_id)
}

/// Note a bridge call of the app on screen (`html`, as the library keeps it) that may have
/// shown a picture: `method`, `args_json` as the app sent them, `result_json` what it got.
/// Answers the record to keep (`meta_set` under `shown_record_key`) when it changed, else
/// `None`. `record` is the one kept so far (`None` when there is none).
#[uniffi::export]
pub fn shown_note(
    record: Option<String>,
    html: String,
    method: String,
    args_json: String,
    result_json: String,
) -> Option<String> {
    let parse = |t: &str| serde_json::from_str(t).unwrap_or(serde_json::Value::Null);
    let picture = tinker_core::shown::from_call(&method, &parse(&args_json), &parse(&result_json))?;
    let mut kept = tinker_core::shown::Record::parse(record.as_deref());
    let version = tinker_core::shown::version_of(&html);
    kept.note(&version, picture).then(|| kept.to_text())
}

/// A picture the app showed: `kind` is `file` (`id`), `folder` (`folder`, `path`) or `web` (`url`).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ShownPicture {
    pub kind: String,
    pub id: i64,
    pub folder: String,
    pub path: String,
    pub url: String,
}

/// The pictures this version of the app (`html`) showed, in the order it first showed
/// them: what the Publish card ticks. Nothing for a record of another version.
#[uniffi::export]
pub fn shown_pictures(record: Option<String>, html: String) -> Vec<ShownPicture> {
    use tinker_core::shown::{Record, Shown};
    let kept = Record::parse(record.as_deref());
    let blank = |kind: &str| ShownPicture {
        kind: kind.into(),
        id: 0,
        folder: String::new(),
        path: String::new(),
        url: String::new(),
    };
    kept.of(&tinker_core::shown::version_of(&html))
        .iter()
        .map(|s| match s {
            Shown::File { id } => ShownPicture {
                id: *id,
                ..blank("file")
            },
            Shown::Folder { folder, path } => ShownPicture {
                folder: folder.clone(),
                path: path.clone(),
                ..blank("folder")
            },
            Shown::Web { url } => ShownPicture {
                url: url.clone(),
                ..blank("web")
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png() -> Vec<u8> {
        let chunk = |kind: &[u8], data: &[u8]| {
            let mut c = (data.len() as u32).to_be_bytes().to_vec();
            c.extend_from_slice(kind);
            c.extend_from_slice(data);
            c.extend_from_slice(&[0, 0, 0, 0]);
            c
        };
        let mut p = b"\x89PNG\r\n\x1a\n".to_vec();
        p.extend(chunk(b"IHDR", &[0; 13]));
        p.extend(chunk(b"tEXt", b"Location\0Lisbon"));
        p.extend(chunk(b"IEND", &[]));
        p
    }

    fn ready(kind: &str) -> ReadyPicture {
        ReadyPicture {
            kind: kind.into(),
            id: 7,
            name: "cat.png".into(),
            created_at: 1,
            folder: "pictures".into(),
            path: "2024/cat.png".into(),
            modified: 2,
            url: "https://example.com/cat.png".into(),
            data: png(),
        }
    }

    #[test]
    fn a_visitor_preview_gets_the_pictures_as_the_page_lists_them() {
        use base64::Engine;
        let all = vec![ready("file"), ready("folder"), ready("web")];
        let kept: serde_json::Value = serde_json::from_str(
            &publish_visitor_pictures("<p>cats</p>".into(), all.clone(), true).unwrap(),
        )
        .unwrap();
        for (list, key, want) in [
            ("files", "id", "7"),
            ("folders", "path", "\"2024/cat.png\""),
            ("fetched", "url", "\"https://example.com/cat.png\""),
        ] {
            let entry = &kept[list][0];
            assert_eq!(entry[key].to_string(), want, "{list}");
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(entry["data"].as_str().unwrap())
                .unwrap();
            assert!(
                bytes.starts_with(b"\x89PNG")
                    && !String::from_utf8_lossy(&bytes).contains("Lisbon"),
                "{list}: cleaned"
            );
            assert_eq!(entry["mime"], "image/png");
        }
        // An older server: stored pictures only, inside the page.
        assert!(publish_visitor_pictures("<p/>".into(), all, false).is_err());
        let inline: serde_json::Value = serde_json::from_str(
            &publish_visitor_pictures("<p/>".into(), vec![ready("file")], false).unwrap(),
        )
        .unwrap();
        assert_eq!(inline["files"][0]["name"], "cat.png");
        assert!(inline["files"][0]["data"]
            .as_str()
            .is_some_and(|d| !d.is_empty()));
        // What publishing refuses, the preview refuses too.
        let mut odd = ready("file");
        odd.data = b"not a picture".to_vec();
        assert!(publish_visitor_pictures("<p/>".into(), vec![odd], true).is_err());
    }

    #[test]
    fn a_page_lists_its_pictures_by_hash_and_sends_each_once() {
        let page = publish_prepare_page(
            "<p>cats</p>".into(),
            vec![ready("file"), ready("folder"), ready("web")],
        )
        .unwrap();
        assert_eq!(page.files.len(), 1, "one picture, three ways");
        assert_eq!(page.uploads.len(), 1);
        assert_eq!(page.uploads[0].sha256, page.files[0]);
        assert!(!String::from_utf8_lossy(&page.uploads[0].data).contains("Lisbon"));
        assert!(page.html.starts_with("<p>cats</p>"));
        for part in [
            "\"files\"",
            "\"folders\"",
            "\"fetched\"",
            "2024/cat.png",
            "example.com/cat.png",
        ] {
            assert!(page.html.contains(part), "{part}");
        }
        assert!(!page.html.contains("\"data\""));
        let odd = ReadyPicture {
            kind: "disk".into(),
            ..ready("file")
        };
        assert!(publish_prepare_page("".into(), vec![odd]).is_err());
        let text = ReadyPicture {
            data: b"hello".to_vec(),
            ..ready("file")
        };
        assert!(publish_prepare_page("".into(), vec![text]).is_err());
    }

    #[test]
    fn files_the_code_names_by_name_are_found() {
        let html = "const l = await tinker.files.list({}); l.find(f => f.name === 'logo.jpg')";
        let names = vec!["logo.jpg".into(), "cat.png".into()];
        assert_eq!(
            publish_names_files(html.into(), names.clone()),
            [true, false]
        );
        assert_eq!(
            publish_names_files("const n = 'logo.jpg'".into(), names),
            [false, false],
            "an app that reads no stored files"
        );
    }

    #[test]
    fn what_the_app_showed_is_noted_once_per_version() {
        let html = "<p>v1</p>".to_string();
        let args = serde_json::json!({ "id": 7 }).to_string();
        let result = serde_json::json!({ "file": { "id": 7, "mime": "image/png" } }).to_string();
        let kept = shown_note(
            None,
            html.clone(),
            "vfile_read".into(),
            args.clone(),
            result.clone(),
        )
        .unwrap();
        assert_eq!(
            shown_note(
                Some(kept.clone()),
                html.clone(),
                "vfile_read".into(),
                args,
                result
            ),
            None
        );
        let folder = serde_json::json!({
            "folder": "pictures", "path": "pictures/2024/a.jpg", "mime": "image/jpeg"
        });
        let kept = shown_note(
            Some(kept),
            html.clone(),
            "folder_read".into(),
            "{}".into(),
            folder.to_string(),
        )
        .unwrap();
        assert_eq!(
            shown_note(
                Some(kept.clone()),
                html.clone(),
                "vfile_info".into(),
                "{}".into(),
                "{}".into()
            ),
            None
        );
        let shown = shown_pictures(Some(kept.clone()), html);
        assert_eq!(
            shown
                .iter()
                .map(|s| (s.kind.as_str(), s.id, s.path.as_str()))
                .collect::<Vec<_>>(),
            vec![("file", 7, ""), ("folder", 0, "2024/a.jpg")]
        );
        assert!(
            shown_pictures(Some(kept), "<p>v2</p>".into()).is_empty(),
            "another version"
        );
        assert_eq!(shown_record_key(5), "app-shown:5");
    }
}
