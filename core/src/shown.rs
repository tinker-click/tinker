//! The pictures an app has shown: what it read through the bridge while it ran here
//! (a stored picture, a picture in a shared folder, a picture from the web). Publishing
//! cannot tell from the code alone which pictures an app needs when it picks them at run
//! time, so it asks this record. The record is kept with the library, never leaves the
//! device, and belongs to one version of the app: once the app is changed it starts
//! again, so a picture an old version showed is not offered as one the app needs.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Most pictures one record keeps (the first ones shown).
pub const MAX_SHOWN: usize = 500;

/// One picture an app showed.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Shown {
    /// A stored file (`tinker.files.read`).
    File { id: i64 },
    /// A file in a shared folder (`tinker.folder.read`).
    Folder { folder: String, path: String },
    /// A picture from the web (`tinker.fetch` with `encoding: "base64"`).
    Web { url: String },
}

fn is_picture(mime: Option<&str>) -> bool {
    mime.is_some_and(|m| m.trim().to_ascii_lowercase().starts_with("image/"))
}

/// The picture a bridge call read, if it read one: `method` and `args` as the app sent
/// them, `result` what it got back.
pub fn from_call(method: &str, args: &Value, result: &Value) -> Option<Shown> {
    match method {
        "vfile_read" => {
            let file = &result["file"];
            if !is_picture(file["mime"].as_str()) {
                return None;
            }
            let id = file["id"].as_i64().or_else(|| args["id"].as_i64())?;
            Some(Shown::File { id })
        }
        "folder_read" => {
            if !is_picture(result["mime"].as_str()) {
                return None;
            }
            // The result names the file as it is shown (`pictures/2024/a.jpg`): the path is
            // what follows the folder's name, as the app gives it to `tinker.folder.read`.
            let folder = result["folder"].as_str()?;
            let label = result["path"].as_str()?;
            let path = label
                .strip_prefix(folder)
                .and_then(|p| p.strip_prefix('/'))
                .unwrap_or(label);
            Some(Shown::Folder {
                folder: folder.to_string(),
                path: path.to_string(),
            })
        }
        "http_request" => {
            let base64 = args["encoding"].as_str() == Some("base64");
            let ok = result["status"]
                .as_u64()
                .is_some_and(|s| (200..300).contains(&s));
            let method = args["method"].as_str().unwrap_or("GET");
            let headers = result["headers"].as_object()?;
            let mime = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                .and_then(|(_, v)| v.as_str());
            if !(base64 && ok && method.eq_ignore_ascii_case("GET") && is_picture(mime)) {
                return None;
            }
            Some(Shown::Web {
                url: args["url"].as_str()?.to_string(),
            })
        }
        _ => None,
    }
}

/// A version of an app: a hash of its HTML (FNV-1a, the same on every device and build).
pub fn version_of(html: &str) -> String {
    let hash = html.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}-{}", html.len())
}

/// The pictures one version of an app has shown, in the order it first showed them.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Record {
    pub version: String,
    pub shown: Vec<Shown>,
}

impl Record {
    /// A record as kept (`None`, or one that does not read, is an empty one).
    pub fn parse(text: Option<&str>) -> Record {
        text.and_then(|t| serde_json::from_str(t).ok())
            .unwrap_or_default()
    }

    pub fn to_text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Note that `version` of the app showed `picture`; a record of another version
    /// starts again. Whether the record changed (and should be kept again).
    pub fn note(&mut self, version: &str, picture: Shown) -> bool {
        if self.version != version {
            *self = Record {
                version: version.to_string(),
                shown: Vec::new(),
            };
        }
        if self.shown.len() >= MAX_SHOWN || self.shown.contains(&picture) {
            return false;
        }
        self.shown.push(picture);
        true
    }

    /// What this version of the app showed (nothing, for a record of another version).
    pub fn of(&self, version: &str) -> &[Shown] {
        if self.version == version {
            &self.shown
        } else {
            &[]
        }
    }

    /// The stored files among them, by id.
    pub fn file_ids(&self, version: &str) -> Vec<i64> {
        self.of(version)
            .iter()
            .filter_map(|s| match s {
                Shown::File { id } => Some(*id),
                _ => None,
            })
            .collect()
    }
}

/// Where the library keeps the record of app `id`.
pub fn record_key(id: i64) -> String {
    format!("app-shown:{id}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stored_pictures_are_noticed_and_other_files_are_not() {
        let png = json!({ "file": { "id": 7, "mime": "image/png" }, "content": "…" });
        assert_eq!(
            from_call("vfile_read", &json!({ "id": 7 }), &png),
            Some(Shown::File { id: 7 })
        );
        let text = json!({ "file": { "id": 8, "mime": "text/plain" }, "content": "hi" });
        assert_eq!(from_call("vfile_read", &json!({ "id": 8 }), &text), None);
        assert_eq!(from_call("vfile_info", &json!({ "id": 7 }), &png), None);
    }

    #[test]
    fn folder_pictures_are_noticed_by_their_folder_and_path() {
        let r = json!({ "folder": "pictures", "path": "pictures/2024/a.jpg", "mime": "image/jpeg", "content": "…" });
        assert_eq!(
            from_call("folder_read", &json!({}), &r),
            Some(Shown::Folder {
                folder: "pictures".into(),
                path: "2024/a.jpg".into()
            })
        );
        let doc =
            json!({ "folder": "docs", "path": "a.txt", "mime": "text/plain", "content": "…" });
        assert_eq!(from_call("folder_read", &json!({}), &doc), None);
    }

    #[test]
    fn web_pictures_are_ones_fetched_as_base64_that_came_back() {
        let url = "https://example.com/a.png";
        let args = json!({ "url": url, "encoding": "base64" });
        let ok = json!({ "status": 200, "headers": { "Content-Type": "image/png" }, "body": "…" });
        assert_eq!(
            from_call("http_request", &args, &ok),
            Some(Shown::Web { url: url.into() })
        );
        let missing =
            json!({ "status": 404, "headers": { "content-type": "image/png" }, "body": "" });
        assert_eq!(from_call("http_request", &args, &missing), None);
        let html =
            json!({ "status": 200, "headers": { "content-type": "text/html" }, "body": "…" });
        assert_eq!(from_call("http_request", &args, &html), None);
        assert_eq!(
            from_call("http_request", &json!({ "url": url }), &ok),
            None,
            "as text it is not shown as a picture"
        );
        let post = json!({ "url": url, "encoding": "base64", "method": "POST" });
        assert_eq!(from_call("http_request", &post, &ok), None);
    }

    #[test]
    fn a_record_belongs_to_one_version_of_the_app() {
        let (v1, v2) = (version_of("<p>1</p>"), version_of("<p>2</p>"));
        assert_ne!(v1, v2);
        let mut r = Record::default();
        assert!(r.note(&v1, Shown::File { id: 1 }));
        assert!(!r.note(&v1, Shown::File { id: 1 }), "once");
        assert!(r.note(&v1, Shown::Web { url: "u".into() }));
        assert_eq!(r.file_ids(&v1), vec![1]);
        assert!(r.of(&v2).is_empty());
        let kept = Record::parse(Some(&r.to_text()));
        assert_eq!(kept, r);
        assert!(
            r.note(&v2, Shown::File { id: 2 }),
            "a changed app starts again"
        );
        assert_eq!(r.file_ids(&v2), vec![2]);
        assert!(r.of(&v1).is_empty());
        assert_eq!(Record::parse(Some("not json")), Record::default());
    }

    #[test]
    fn a_record_keeps_a_limited_number() {
        let mut r = Record::default();
        for id in 0..MAX_SHOWN as i64 + 10 {
            r.note("v", Shown::File { id });
        }
        assert_eq!(r.shown.len(), MAX_SHOWN);
    }
}
