//! Finding plugin folders and loading their manifests.

use super::connector::PluginRef;
use super::model::HttpPlugin;
use super::{Problem, Source, MANIFEST};
use crate::connectors::Connector;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

const MAX_MANIFEST_BYTES: u64 = 128 * 1024;

/// Plugins already compiled, by manifest hash and source, so that scanning
/// again does not allocate them again.
fn loaded() -> &'static Mutex<HashMap<(String, Source), &'static PluginRef>> {
    static LOADED: OnceLock<Mutex<HashMap<(String, Source), &'static PluginRef>>> = OnceLock::new();
    LOADED.get_or_init(Default::default)
}

fn read_manifest(file: &Path) -> Result<(String, String), String> {
    let meta = std::fs::metadata(file).map_err(|e| e.to_string())?;
    if meta.len() > MAX_MANIFEST_BYTES {
        return Err(format!(
            "{MANIFEST} is larger than {} KB.",
            MAX_MANIFEST_BYTES / 1024
        ));
    }
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
    let hash = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let text = String::from_utf8(bytes).map_err(|_| format!("{MANIFEST} is not UTF-8 text."))?;
    Ok((text, hash))
}

/// Read every plugin folder under `dirs`. `reserved` says which ids belong to
/// built-in connectors. Problems never stop the others from loading.
pub fn discover(
    dirs: &[(PathBuf, Source)],
    reserved: &dyn Fn(&str) -> bool,
) -> (Vec<&'static PluginRef>, Vec<Problem>) {
    let mut found: Vec<&'static PluginRef> = Vec::new();
    let mut problems = Vec::new();
    for (dir, source) in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue; // the folder does not exist: nothing deployed here
        };
        let mut folders: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        folders.sort();
        for folder in folders {
            let file = folder.join(MANIFEST);
            if !file.is_file() {
                continue;
            }
            let problem = |error: String| Problem {
                path: file.display().to_string(),
                error,
            };
            let (text, hash) = match read_manifest(&file) {
                Ok(x) => x,
                Err(e) => {
                    problems.push(problem(e));
                    continue;
                }
            };
            let cached = loaded()
                .lock()
                .unwrap()
                .get(&(hash.clone(), *source))
                .copied();
            let plugin = match cached {
                Some(p) => p,
                None => match HttpPlugin::compile(&text, hash.clone(), *source, &file) {
                    Ok(p) => {
                        let r = PluginRef::new(Box::leak(Box::new(p)));
                        loaded().lock().unwrap().insert((hash, *source), r);
                        r
                    }
                    Err(e) => {
                        problems.push(problem(e));
                        continue;
                    }
                },
            };
            let id = plugin.id();
            if reserved(id) {
                problems.push(problem(format!(
                    "`{id}` is the id of a built-in connector."
                )));
            } else if let Some(other) = found.iter().find(|p| p.id() == id) {
                problems.push(problem(format!(
                    "`{id}` is already provided by {}.",
                    other.0.meta.path
                )));
            } else {
                found.push(plugin);
            }
        }
    }
    (found, problems)
}
