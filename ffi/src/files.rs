//! Stored files in folders, the parts the app needs besides the library calls:
//! where a saved file goes and how the tools show a file's folder
//! (`tenkts_store::files`, the same code the desktop's tools use).

use crate::{failed, CoreError};
use tenkts_store::files::{self, VFile, VFolder};

/// Where `vfile_save` puts a file: the folders on the way (from the root) and
/// the file's own name.
#[derive(Clone, Debug, uniffi::Record)]
pub struct FileSpot {
    pub folders: Vec<String>,
    pub name: String,
}

/// `folder` (a path such as "reports/2024", or empty) in front of `name`, split
/// into the folders to make and the file's name; an error for `..` and the like.
#[uniffi::export]
pub fn file_spot(folder: String, name: String) -> Result<FileSpot, CoreError> {
    let (folders, name) = files::split_path(&folder, &name).map_err(failed)?;
    Ok(FileSpot { folders, name })
}

/// A file's or folder's name is acceptable (no slashes, not empty, not `..`); the
/// error says why not, in words for the person.
#[uniffi::export]
pub fn check_file_name(name: String) -> Option<String> {
    files::check_name(name.trim()).err()
}

/// Files (a JSON array or one file object, as `vfile_list` / `vfile_get` answer)
/// with `folder`, the path of the folder each is in, in place of `folder_id`;
/// `folders` is `vfolders`' JSON. The answer is JSON of the same shape.
#[uniffi::export]
pub fn files_with_folders(files_json: String, folders_json: String) -> Result<String, CoreError> {
    let folders: Vec<VFolder> = serde_json::from_str(&folders_json).map_err(failed)?;
    let paths = files::folder_paths(&folders);
    let value: serde_json::Value = serde_json::from_str(&files_json).map_err(failed)?;
    let show = |v: serde_json::Value| -> Result<serde_json::Value, CoreError> {
        let file: VFile = serde_json::from_value(v).map_err(failed)?;
        Ok(files::with_folder(&file, &paths))
    };
    let out = match value {
        serde_json::Value::Array(list) => {
            serde_json::Value::Array(list.into_iter().map(show).collect::<Result<_, _>>()?)
        }
        one => show(one)?,
    };
    Ok(out.to_string())
}

/// A picture a person adds, as it should be stored instead (`picture_for_upload`).
#[derive(Clone, Debug, uniffi::Record)]
pub struct PictureUpload {
    pub name: String,
    pub data: Vec<u8>,
}

/// What to store for a picture a person adds, as the desktop does
/// (`tinker_core::upload_picture`): a camera raw photo (CR2, CR3, NEF, ARW, DNG…)
/// becomes the full-size JPEG in it, and a JPEG, PNG or WebP over `limit` bytes a
/// smaller JPEG that fits; both named `<stem>.jpg`. `None` when the file is fine as
/// it is. Slow for a large photo: call it off the main thread.
#[uniffi::export]
pub fn picture_for_upload(
    name: String,
    data: Vec<u8>,
    limit: u64,
) -> Result<Option<PictureUpload>, CoreError> {
    let out = tinker_core::upload_picture::for_upload(&name, &data, limit).map_err(failed)?;
    Ok(out.map(|(name, data)| PictureUpload { name, data }))
}

/// Is this a camera raw photo, by its name (`picture_for_upload` turns it into a JPEG)?
#[uniffi::export]
pub fn is_raw_photo(name: String) -> bool {
    tinker_core::upload_picture::is_raw_photo(&name)
}

/// The camera raw photos' extensions, for a file picker.
#[uniffi::export]
pub fn raw_photo_extensions() -> Vec<String> {
    tinker_core::upload_picture::RAW_PHOTOS
        .iter()
        .map(|e| e.to_string())
        .collect()
}

/// The most bytes a file may have: in the library on the device (`local_library`),
/// and on a server that does not say (`max_upload` in its `v1/health`).
#[uniffi::export]
pub fn upload_limit(on_device: bool) -> u64 {
    if on_device {
        files::MAX_BYTES
    } else {
        files::DEFAULT_UPLOAD_LIMIT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_made_fit_to_store() {
        assert!(is_raw_photo("IMG_6852.CR2".into()));
        assert!(raw_photo_extensions().contains(&"cr3".to_string()));
        assert!(picture_for_upload("a.txt".into(), vec![0; 100], 10)
            .unwrap()
            .is_none());
        assert!(upload_limit(true) > upload_limit(false));
    }

    #[test]
    fn splits_paths_and_shows_folders() {
        let spot = file_spot("/a/b/".into(), "c.txt".into()).unwrap();
        assert_eq!(
            (spot.folders, spot.name),
            (vec!["a".into(), "b".into()], "c.txt".into())
        );
        assert!(file_spot("..".into(), "c.txt".into()).is_err());
        assert!(check_file_name("a/b".into()).is_some());
        assert!(check_file_name("a.txt".into()).is_none());
        let folders = r#"[{"id":1,"parent_id":null,"name":"a","created_at":0,"updated_at":0}]"#;
        let file = r#"{"id":3,"name":"x.txt","folder_id":1,"mime":"text/plain","kind":"text","size":1,"sha256":"","description":"","tags":[],"source":"","source_path":null,"original_modified_at":null,"created_at":0,"updated_at":0,"last_opened_at":null,"open_count":0}"#;
        let out = files_with_folders(format!("[{file}]"), folders.into()).unwrap();
        assert!(
            out.contains(r#""folder":"a""#) && !out.contains("folder_id"),
            "{out}"
        );
    }
}
