//! Shared folders: the rules and the file operations are the engine's
//! (`tinker_core::folders`, shared with the iOS app); here the desktop's
//! folders are found, with `~` expanded.

pub use tinker_core::folders::{
    clean_name, list, mime, search, Folder, Scoped, DEFAULT_LIMIT, MAX_LIMIT,
};

/// Resolve `rel` inside the named folder, refusing anything that escapes it.
pub fn scope(folders: &[Folder], name: &str, rel: &str) -> Result<Scoped, String> {
    tinker_core::folders::scope_with(folders, name, rel, crate::tools::resolve_path)
}
