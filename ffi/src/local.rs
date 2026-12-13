//! The library on the device, for using Tinker without a server (the desktop's
//! `/app-mode local`). It is the same SQLite library the server keeps for each
//! person (`tenkts_store::SqliteStore`), and every call goes through the
//! server's own dispatcher (`tenkts_store::api::dispatch`), so the app speaks
//! to it exactly as it speaks to a server: a method name and JSON arguments
//! in, `{"ok": …}` or `{"error": …}` out.

use crate::{failed, CoreError};
use serde_json::Value;
use std::path::{Path, PathBuf};
use tenkts_store::api::{dispatch, DispatchError, Reply, WireError};
use tenkts_store::files::{NewVFile, MAX_BYTES};
use tenkts_store::SqliteStore;

#[derive(uniffi::Object)]
pub struct LocalLibrary {
    store: SqliteStore,
    folder: PathBuf,
}

fn reply(r: Result<Value, tenkts_store::db::Error>) -> String {
    let reply = match r {
        Ok(v) => Reply::Ok(v),
        Err(e) => Reply::Error(WireError::from(&e)),
    };
    serde_json::to_string(&reply).unwrap_or_else(|_| r#"{"ok":null}"#.into())
}

impl LocalLibrary {
    /// A scratch file next to the library, removed when done.
    fn scratch(
        &self,
        what: &str,
        f: impl FnOnce(&Path) -> anyhow::Result<Value>,
    ) -> anyhow::Result<Value> {
        let tmp = self
            .folder
            .join(format!(".{what}-{}.sqlite", std::process::id()));
        let r = f(&tmp);
        let _ = std::fs::remove_file(&tmp);
        r
    }
}

#[uniffi::export]
impl LocalLibrary {
    /// The library in `path` (a SQLite file), made if it is not there.
    #[uniffi::constructor]
    pub fn open(path: String) -> Result<Self, CoreError> {
        let path = PathBuf::from(path);
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        std::fs::create_dir_all(&folder).map_err(failed)?;
        let store = SqliteStore::open(path).map_err(failed)?;
        Ok(Self { store, folder })
    }

    /// `POST /v1/rpc/<method>`: `args` is the JSON body (empty for none); the
    /// answer is the JSON reply.
    pub fn rpc(&self, method: String, args: String) -> Result<String, CoreError> {
        let args: Value = if args.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&args).map_err(failed)?
        };
        match dispatch(&self.store, &method, args) {
            Ok(v) => Ok(reply(Ok(v))),
            Err(DispatchError::Store(e)) => Ok(reply(Err(e))),
            Err(DispatchError::UnknownMethod(m)) => Err(failed(format!("unknown method {m}"))),
            Err(DispatchError::BadArguments(m)) => Err(failed(format!("bad arguments: {m}"))),
        }
    }

    /// `POST /v1/files`: `meta` is the `NewVFile` JSON; the answer is the JSON reply.
    pub fn file_put(&self, meta: String, data: Vec<u8>) -> Result<String, CoreError> {
        let meta: NewVFile = serde_json::from_str(&meta).map_err(failed)?;
        if data.len() as u64 > MAX_BYTES {
            return Err(failed("The file is too large."));
        }
        Ok(reply(self.store.vfile_insert(&meta, &data).and_then(|v| {
            serde_json::to_value(v).map_err(|e| tenkts_store::db::msg(e.to_string()))
        })))
    }

    /// `GET /v1/files/<id>/data`.
    pub fn file_data(&self, id: i64) -> Option<Vec<u8>> {
        self.store.vfile_data(id)
    }

    /// `GET /v1/export`: the whole library as a SQLite file.
    pub fn export(&self) -> Result<Vec<u8>, CoreError> {
        let mut out = Vec::new();
        self.scratch("export", |tmp| {
            self.store.export_to(tmp)?;
            out = std::fs::read(tmp)?;
            Ok(Value::Null)
        })
        .map_err(failed)?;
        Ok(out)
    }

    /// `POST /v1/merge`: what is missing from such a file joins the library;
    /// the answer is the JSON reply with the counts.
    pub fn merge(&self, data: Vec<u8>) -> String {
        let r = self.scratch("merge", |tmp| {
            std::fs::write(tmp, &data)?;
            self.store.merge_from_file(tmp)
        });
        reply(r.map_err(|e| tenkts_store::db::msg(e.to_string())))
    }

    /// `/import-all` (the desktop's, local libraries only): the library becomes
    /// the one in such a file, everything it had before replaced.
    pub fn replace(&self, data: Vec<u8>) -> Result<(), CoreError> {
        self.scratch("replace", |tmp| {
            std::fs::write(tmp, &data)?;
            self.store.import_from(tmp)?;
            Ok(Value::Null)
        })
        .map(|_| ())
        .map_err(failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_go_through_the_dispatcher() {
        let _dir_tmp = tempfile::tempdir().unwrap();
        let dir = _dir_tmp.path().to_path_buf();
        let lib = LocalLibrary::open(dir.join("library.sqlite").display().to_string()).unwrap();
        let id = lib
            .rpc(
                "insert_app".into(),
                r#"["a counter","Counter","<p>1</p>","p","m","en"]"#.into(),
            )
            .unwrap();
        assert!(id.starts_with(r#"{"ok":"#), "{id}");
        let apps = lib.rpc("list_apps".into(), String::new()).unwrap();
        assert!(apps.contains("Counter"), "{apps}");
        assert!(lib.rpc("no_such_method".into(), String::new()).is_err());
        let copy = lib.export().unwrap();
        let other = LocalLibrary::open(dir.join("other.sqlite").display().to_string()).unwrap();
        assert!(other.merge(copy).contains("ok"));
        assert!(other
            .rpc("list_apps".into(), String::new())
            .unwrap()
            .contains("Counter"));
        // Replacing: the other library's own apps go, the file's come.
        let third = LocalLibrary::open(dir.join("third.sqlite").display().to_string()).unwrap();
        third
            .rpc(
                "insert_app".into(),
                r#"["a clock","Clock","<p>2</p>","p","m","en"]"#.into(),
            )
            .unwrap();
        third.replace(lib.export().unwrap()).unwrap();
        let apps = third.rpc("list_apps".into(), String::new()).unwrap();
        assert!(
            apps.contains("Counter") && !apps.contains("Clock"),
            "{apps}"
        );
    }

    #[test]
    fn files_live_in_folders() {
        let _dir_tmp = tempfile::tempdir().unwrap();
        let dir = _dir_tmp.path().to_path_buf();
        let lib = LocalLibrary::open(dir.join("library.sqlite").display().to_string()).unwrap();
        let made = lib
            .rpc("vfolder_create".into(), r#"[null,"docs"]"#.into())
            .unwrap();
        assert!(made.contains(r#""name":"docs""#), "{made}");
        let meta = r#"{"name":"a.txt","folder_id":1,"mime":"text/plain","description":"","tags":[],"source":"t","source_path":null,"original_modified_at":null}"#;
        lib.file_put(meta.into(), b"abc".to_vec()).unwrap();
        let inside = lib.rpc("vfile_folder".into(), "[1]".into()).unwrap();
        assert!(inside.contains("a.txt"), "{inside}");
        let root = lib.rpc("vfile_folder".into(), "[null]".into()).unwrap();
        assert!(!root.contains("a.txt"), "{root}");
    }
}
