//! What the app needs from storage. One list of methods (below) generates the
//! `Store` trait, the forwarding implementation for `SqliteStore` and the HTTP
//! client implementation for `ApiStore`, so the three cannot drift apart. The
//! server side of the same list is `api::dispatch`; the shared test in
//! `api.rs` runs both ends against each other.
//!
//! Methods marked `plain` cannot fail as far as callers are concerned (they
//! return a default): a failing `ApiStore` logs the error and returns the
//! default. Methods marked `fallible` return the error.

use crate::{
    db::Result,
    files::{Folder, NewVFile, VFile, VFilePage, VFileQuery, VFolder},
    model::*,
    screen::Windows,
};

macro_rules! store_methods {
    (
        $( $(#[$m:meta])* $kind:ident fn $name:ident ( $($arg:ident : $ty:ty),* ) -> $ret:ty; )*
    ) => {
        /// The library the app keeps its prompts, apps, versions, files and
        /// settings in. Implemented by `SqliteStore` (a file on this computer)
        /// and `ApiStore` (a `tenkts-server`).
        pub trait Store: Send + Sync {
            /// Short name of the kind of store: `sqlite` or `api`.
            fn kind(&self) -> &'static str;
            /// Where the library is, for display: a file path or a URL.
            fn location(&self) -> String;
            /// Write a snapshot of the whole library to `dest` (a SQLite file).
            fn export_to(&self, dest: &std::path::Path) -> anyhow::Result<()>;
            /// Replace the whole library with another TenKts database file.
            fn import_from(&self, src: &std::path::Path) -> anyhow::Result<()>;
            /// Add everything in another TenKts database file that is not
            /// here yet. Nothing is replaced. Gives the number of rows added.
            fn merge_from_file(&self, src: &std::path::Path) -> anyhow::Result<serde_json::Value>;
            /// Re-encrypt every sealed connector value with `f(aad, sealed)`
            /// and set the given meta entries, all or nothing.
            fn reseal_secrets(
                &self,
                f: &dyn Fn(&str, &str) -> std::result::Result<String, String>,
                meta: &[(&str, &str)],
            ) -> std::result::Result<(), String>;

            $( $(#[$m])* fn $name(&self, $($arg: $ty),*) -> $ret; )*
        }

        impl Store for crate::sqlite::SqliteStore {
            fn kind(&self) -> &'static str {
                "sqlite"
            }
            fn location(&self) -> String {
                self.path().display().to_string()
            }
            fn export_to(&self, dest: &std::path::Path) -> anyhow::Result<()> {
                crate::sqlite::SqliteStore::export_to(self, dest)
            }
            fn import_from(&self, src: &std::path::Path) -> anyhow::Result<()> {
                crate::sqlite::SqliteStore::import_from(self, src)
            }
            fn merge_from_file(&self, src: &std::path::Path) -> anyhow::Result<serde_json::Value> {
                crate::sqlite::SqliteStore::merge_from_file(self, src)
            }
            fn reseal_secrets(
                &self,
                f: &dyn Fn(&str, &str) -> std::result::Result<String, String>,
                meta: &[(&str, &str)],
            ) -> std::result::Result<(), String> {
                crate::sqlite::SqliteStore::reseal_secrets(self, f, meta)
            }
            $( fn $name(&self, $($arg: $ty),*) -> $ret {
                crate::sqlite::SqliteStore::$name(self, $($arg),*)
            } )*
        }

        /// A shared store is a store, so `&state.cache` works wherever `&dyn Store` does.
        impl<T: Store + ?Sized> Store for std::sync::Arc<T> {
            fn kind(&self) -> &'static str {
                (**self).kind()
            }
            fn location(&self) -> String {
                (**self).location()
            }
            fn export_to(&self, dest: &std::path::Path) -> anyhow::Result<()> {
                (**self).export_to(dest)
            }
            fn import_from(&self, src: &std::path::Path) -> anyhow::Result<()> {
                (**self).import_from(src)
            }
            fn merge_from_file(&self, src: &std::path::Path) -> anyhow::Result<serde_json::Value> {
                (**self).merge_from_file(src)
            }
            fn reseal_secrets(
                &self,
                f: &dyn Fn(&str, &str) -> std::result::Result<String, String>,
                meta: &[(&str, &str)],
            ) -> std::result::Result<(), String> {
                (**self).reseal_secrets(f, meta)
            }
            $( fn $name(&self, $($arg: $ty),*) -> $ret {
                (**self).$name($($arg),*)
            } )*
        }

        #[cfg(feature = "client")]
        impl Store for crate::api::ApiStore {
            fn kind(&self) -> &'static str {
                "api"
            }
            fn location(&self) -> String {
                self.url().to_string()
            }
            fn export_to(&self, dest: &std::path::Path) -> anyhow::Result<()> {
                crate::api::ApiStore::export_to(self, dest)
            }
            fn import_from(&self, _src: &std::path::Path) -> anyhow::Result<()> {
                anyhow::bail!("replacing the whole library is not available with an API server; use /import-local-db to add a local library instead")
            }
            fn merge_from_file(&self, src: &std::path::Path) -> anyhow::Result<serde_json::Value> {
                crate::api::ApiStore::merge_from_file(self, src)
            }
            fn reseal_secrets(
                &self,
                f: &dyn Fn(&str, &str) -> std::result::Result<String, String>,
                meta: &[(&str, &str)],
            ) -> std::result::Result<(), String> {
                crate::api::ApiStore::reseal_secrets(self, f, meta)
            }
            $( fn $name(&self, $($arg: $ty),*) -> $ret {
                store_methods!(@client $kind self $name ($($arg),*))
            } )*
        }
    };
    (@client plain $s:ident $name:ident ($($arg:ident),*)) => {
        $s.call_plain(stringify!($name), &($($arg,)*))
    };
    (@client fallible $s:ident $name:ident ($($arg:ident),*)) => {
        $s.call(stringify!($name), &($($arg,)*))
    };
    (@client manual $s:ident $name:ident ($($arg:ident),*)) => {
        crate::api::ApiStore::$name($s, $($arg),*)
    };
}

store_methods! {
    // ---- allowed hosts, shared folders
    plain fn allowed_hosts() -> Vec<String>;
    plain fn allow_host(host: &str) -> ();
    plain fn remove_host(host: &str) -> ();
    plain fn folders() -> Vec<Folder>;
    fallible fn add_folder(name: &str, path: &str) -> Result<()>;
    fallible fn remove_folder(name: &str) -> Result<()>;

    // ---- virtual files
    /// Store a file, or find the one with the same content and name. The flag is false when an identical file (same name and content) was already there.
    manual fn vfile_insert(f: &NewVFile, data: &[u8]) -> Result<(VFile, bool)>;
    plain fn vfile_get(id: i64) -> Option<VFile>;
    manual fn vfile_data(id: i64) -> Option<Vec<u8>>;
    fallible fn vfile_list(query: &str, mime: &str, tag: &str, limit: usize) -> Result<Vec<VFile>>;
    fallible fn vfile_update(id: i64, name: &str, description: &str, tags: &[String]) -> Result<bool>;
    plain fn vfile_opened(id: i64) -> ();
    fallible fn vfile_delete(id: i64) -> Result<bool>;
    /// Every file in one folder (`None`: the root), by name.
    fallible fn vfile_folder(folder: Option<i64>) -> Result<Vec<VFile>>;
    fallible fn vfile_move(id: i64, folder: Option<i64>) -> Result<bool>;
    fallible fn vfolders() -> Result<Vec<VFolder>>;
    /// The folder of that name in `parent`, made when it is not there yet (the flag is true then).
    fallible fn vfolder_create(parent: Option<i64>, name: &str) -> Result<(VFolder, bool)>;
    fallible fn vfolder_rename(id: i64, name: &str) -> Result<bool>;
    fallible fn vfolder_move(id: i64, parent: Option<i64>) -> Result<bool>;
    /// Deletes its subfolders and every file in them too.
    fallible fn vfolder_delete(id: i64) -> Result<bool>;

    // ---- settings, connectors
    plain fn meta_get(key: &str) -> Option<String>;
    plain fn meta_set(key: &str, value: &str) -> ();
    plain fn meta_delete(key: &str) -> ();
    plain fn connector_values(id: &str) -> Vec<(String, String, bool)>;
    fallible fn set_connector_values(id: &str, values: &[(String, String, bool)]) -> Result<()>;
    plain fn connector_enabled(id: &str) -> Option<bool>;
    plain fn set_connector_enabled(id: &str, enabled: bool) -> ();
    plain fn delete_all_connectors() -> ();
    plain fn delete_connector(id: &str) -> ();
    plain fn plugin_approval(id: &str) -> Option<String>;
    plain fn set_plugin_approval(id: &str, hash: &str) -> ();
    /// Every saved or approved connector in one call (the `/connectors` page).
    fallible fn connector_states() -> Result<Vec<ConnectorState>>;

    // ---- prompts and apps
    fallible fn log_prompt(text: &str) -> Result<i64>;
    fallible fn link_prompt(prompt_id: i64, app_id: i64, from_cache: bool) -> Result<()>;
    fallible fn insert_app(prompt: &str, title: &str, html: &str, provider: &str, model: &str, language: &str) -> Result<i64>;
    fallible fn set_prompt(id: i64, prompt: &str, title: &str) -> Result<()>;
    fallible fn set_app_title(id: i64, title: &str) -> Result<bool>;
    fallible fn set_app_completed(id: i64, completed: bool) -> Result<bool>;
    fallible fn app_completed(id: i64) -> Result<bool>;
    fallible fn update_app(id: i64, refinement: &str, html: &str, provider: &str, model: &str) -> Result<()>;
    fallible fn edit_app(id: i64, request: &str, html: &str, title: Option<&str>) -> Result<Option<bool>>;
    fallible fn app_infos(query: &str, limit: usize) -> Result<Vec<serde_json::Value>>;
    fallible fn app_source(id: i64, version: Option<i64>) -> Result<Option<(String, String, String, i64)>>;
    plain fn version_row(app_id: i64, version: i64) -> Option<i64>;
    fallible fn versions(app_id: i64) -> Result<Option<VersionList>>;
    fallible fn version_diff(app_id: i64, version_id: i64) -> Result<Option<VersionDiff>>;
    fallible fn restore_version(app_id: i64, version_id: i64) -> Result<Option<i64>>;
    fallible fn step_version(app_id: i64, delta: i64) -> Result<Option<i64>>;
    fallible fn touch(id: i64) -> Result<()>;
    fallible fn get(id: i64) -> Result<Option<CachedApp>>;
    fallible fn rank(prompt: &str, min_score: f32, limit: usize) -> Result<Vec<Ranked>>;
    fallible fn recent_prompts(limit: usize) -> Result<Vec<String>>;
    fallible fn prompt_threads(limit: usize) -> Result<Vec<PromptThread>>;
    fallible fn set_prompt_root(prompt_id: i64, root: Option<i64>) -> Result<()>;
    fallible fn delete_prompt(text: &str, thread: bool) -> Result<usize>;
    fallible fn find_by_html(html: &str) -> Result<Option<i64>>;
    fallible fn meta(id: i64) -> Result<Option<(String, String)>>;
    fallible fn list_apps() -> Result<Vec<AppSummary>>;
    fallible fn set_app_public(app_id: i64, public: bool) -> Result<bool>;
    fallible fn app_public(app_id: i64) -> Result<bool>;
    fallible fn categories() -> Result<Vec<String>>;
    fallible fn set_app_category(app_id: i64, category: &str) -> Result<bool>;
    fallible fn set_app_design_system(app_id: i64, name: Option<&str>) -> Result<bool>;
    fallible fn set_app_citations(app_id: i64, citations: &str) -> Result<bool>;
    fallible fn app_citations(app_id: i64) -> Result<Option<String>>;
    fallible fn set_app_anon_readable(app_id: i64, readable: bool) -> Result<bool>;
    fallible fn app_anon_readable(app_id: i64) -> Result<bool>;
    fallible fn set_app_prompts_public(app_id: i64, public: bool) -> Result<bool>;
    fallible fn app_prompts_public(app_id: i64) -> Result<bool>;
    fallible fn set_app_description(app_id: i64, description: &str) -> Result<bool>;
    fallible fn app_description(app_id: i64) -> Result<Option<String>>;
    fallible fn set_app_thumb(app_id: i64, data: Option<&str>) -> Result<bool>;
    fallible fn app_thumb(app_id: i64) -> Result<Option<String>>;
    fallible fn app_thumbs() -> Result<Vec<(i64, String)>>;
    fallible fn app_thumb_revs() -> Result<Vec<(i64, String)>>;
    fallible fn app_briefs(limit: usize) -> Result<Vec<AppSummary>>;
    fallible fn apps_page(query: &AppsQuery) -> Result<AppsPage>;
    fallible fn app_revs() -> Result<Vec<(i64, String)>>;
    fallible fn apps_by_ids(ids: &[i64]) -> Result<Vec<AppSummary>>;
    fallible fn vfile_page(query: &VFileQuery) -> Result<VFilePage>;
    fallible fn set_windows(app_id: i64, windows: &Windows) -> Result<()>;

    // ---- deleting and restoring
    fallible fn delete_current(app_id: i64) -> Result<Option<DeleteOutcome>>;
    fallible fn restore_deleted(app_id: i64, version_id: Option<i64>) -> Result<Option<String>>;
    fallible fn deleted_items() -> Result<Vec<DeletedItem>>;
    fallible fn purge(app_id: i64, version_id: Option<i64>) -> Result<bool>;
    fallible fn purge_all() -> Result<usize>;
    fallible fn delete_app(id: i64) -> Result<bool>;
    fallible fn count_apps() -> Result<i64>;
    fallible fn clear_apps() -> Result<()>;

    // ---- the halves of `reseal_secrets`, for a store that cannot run its closure
    fallible fn secret_rows() -> Result<Vec<(String, String, String)>>;
    fallible fn apply_reseal(rows: &[(String, String, String, String)], meta: &[(String, String)]) -> Result<()>;

    // ---- statistics
    fallible fn insert_turn(t: &TurnRecord) -> Result<()>;
    fallible fn stats() -> Result<serde_json::Value>;
}
