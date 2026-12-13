//! The TenKts library store: every prompt, app, version, file and setting the
//! app keeps. It has no UI or Tauri dependency, so the same code runs inside
//! the desktop app and inside `tenkts-server`.
//!
//! * [`store::Store`]: what the app needs from storage.
//! * [`sqlite::SqliteStore`]: the library in a local SQLite file.
//! * [`api::ApiStore`]: the library on a `tenkts-server`, over HTTP.
//! * [`api::dispatch`]: what the server runs for each request.

pub mod api;
pub mod db;
pub mod diff;
pub mod files;
pub mod model;
// The matcher and the window tiling are shared with the apps (they live in the engine).
pub use tinker_core::{fuzzy, screen};
pub mod sqlite;
pub mod store;

#[cfg(feature = "client")]
pub use api::{ApiStore, SiteInfo, SitePage, SitePublishShared, SiteSpace};
pub use model::*;
pub use sqlite::SqliteStore;
pub use store::Store;
