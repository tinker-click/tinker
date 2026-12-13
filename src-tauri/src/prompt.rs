//! System prompt: a base guide plus a generated environment section.
//! The base is the default entry of the prompt library: the built-in guides
//! (built from the blocks in `core/prompts/`) and the user's own prompts.
//! The library lives in `prompts/` next to `config.toml`: `index.json` names
//! the default and the user's prompts, and `<id>.json` holds a prompt's parts
//! (for a built-in one, only once the user has changed it).
//! `/prompt-select-system` picks the default and edits prompts. The tools
//! turned off in `/model-tools` are kept in the library (the
//! `model_tools_off` meta row), so they follow the person to every device that
//! uses the same server. Each request gets the prompt's parts whole, or in
//! the automatic mode those the prompt clarifier says it needs
//! (`tinker_core::compose`).

use crate::folders::Folder;
use std::path::Path;
use tinker_core::blocks::{self, Part};
use tinker_core::guide;

use tenkts_store::Store;
pub use tinker_core::prompt::today_utc;
use tinker_core::prompts::{for_screen, mode, switches, DEFAULT_ID};
pub use tinker_core::prompts::{Library, PromptEntry, OPENUI_ID, SCHOLAR_ID};

/// The user's library, after moving in a prompt saved by the former `/system` command.
pub fn library() -> Library {
    let config = crate::config::Config::path();
    let lib = Library::at(config.with_file_name("prompts"));
    migrate(&lib, &config.with_file_name("system.md"));
    lib
}

/// An edited prompt from before the library (`system.md` next to
/// `config.toml`) becomes "My prompt" and the default; the old file is kept as
/// `system.md.migrated`.
fn migrate(lib: &Library, legacy: &Path) {
    let Ok(text) = std::fs::read_to_string(legacy) else {
        return;
    };
    if lib.adopt(&text).is_ok() {
        let _ = std::fs::rename(legacy, legacy.with_extension("md.migrated"));
    }
}

/// Whether the Scholar prompt is the one chosen in `/prompt-select-system`.
pub fn scholar_is_default() -> bool {
    library().default_id() == SCHOLAR_ID
}

/// Whether the OpenUI prompt is the one chosen in `/prompt-select-system`.
pub fn openui_is_default() -> bool {
    library().default_id() == OPENUI_ID
}

/// Facts about this machine, regenerated for every request.
pub fn environment(folders: &[Folder], connectors: &str) -> String {
    let shell = if cfg!(feature = "appstore") {
        String::new()
    } else {
        let shell = if cfg!(windows) { "PowerShell" } else { "sh" };
        format!("- Shell used by run_command: {shell}\n")
    };
    let mut out = format!(
        "# Environment\n- Operating system: {os}\n- Home directory: {home}\n{shell}- Today's date (UTC): {date}\n",
        os = std::env::consts::OS,
        home = crate::tools::home().display(),
        date = today_utc(),
    );
    if folders.is_empty() {
        out.push_str("- Shared folders: none configured (the folder tools are unavailable)\n");
    } else {
        out.push_str("- Shared folders (use these names with the folder tools):\n");
        for f in folders {
            out.push_str(&format!("  - {}: {}\n", f.name, f.path));
        }
    }
    if !connectors.is_empty() {
        out.push_str("- Connectors (see the Connectors section; use their tools and never ask for credentials):\n");
        for line in connectors.lines() {
            out.push_str(&format!("  {line}\n"));
        }
    }
    out
}

/// What a request knows about itself and the screen, for the prompt's markers.
pub struct Now<'a> {
    pub folders: &'a [Folder],
    pub theme: &'a str,
    pub language: &'a str,
    pub model: &'a str,
    pub windows: usize,
    pub tools: &'a [&'a str],
}

/// The value of every marker a prompt's text may hold (`tinker_core::markers`).
pub fn marker_values(now: &Now) -> Vec<(&'static str, String)> {
    let folders: Vec<&str> = now.folders.iter().map(|f| f.name.as_str()).collect();
    tinker_core::markers::values(&tinker_core::markers::Facts {
        windows: now.windows,
        language: now.language,
        theme: now.theme,
        model: now.model,
        os: std::env::consts::OS,
        shell: if cfg!(windows) { "PowerShell" } else { "sh" },
        home: &crate::tools::home().display().to_string(),
        folders: &folders,
        tools: now.tools,
    })
}

/// The tools turned off in `/model-tools`. The first read after a tool becomes
/// off by default turns it off in switches saved before (`switches::apply_defaults`).
pub fn tools_off(cache: &dyn Store) -> Vec<String> {
    let off = switches::parse(cache.meta_get(switches::KEY).as_deref());
    let mut off =
        match switches::apply_defaults(&off, cache.meta_get(switches::DEFAULTED_KEY).as_deref()) {
            Some((off, done)) => {
                cache.meta_set(switches::KEY, &switches::to_stored(&off));
                cache.meta_set(switches::DEFAULTED_KEY, &done);
                off
            }
            None => off,
        };
    // Always off where this build cannot run them, whatever a library shared
    // with other devices says.
    for name in UNAVAILABLE_TOOLS {
        if !off.iter().any(|t| t == name) {
            off.push(name.to_string());
        }
    }
    off
}

/// Tools this build cannot run: the App Sandbox stops shell commands.
pub const UNAVAILABLE_TOOLS: &[&str] = if cfg!(feature = "appstore") {
    &["run_command"]
} else {
    &[]
};

/// Turn off exactly these tools (all the others on).
pub fn set_tools_off(cache: &dyn Store, names: &[String]) {
    cache.meta_set(switches::KEY, &switches::to_stored(names));
}

/// Whether each request first shows the tools the prompt clarifier picked,
/// to turn some on or off before the model is asked (`/model-tools`). Off
/// until the user turns it on; kept in the library, like the tool switches.
pub fn review_tools(cache: &dyn Store) -> bool {
    cache.meta_get(switches::REVIEW_KEY).as_deref() == Some("1")
}

pub fn set_review_tools(cache: &dyn Store, on: bool) {
    cache.meta_set(switches::REVIEW_KEY, if on { "1" } else { "0" });
}

/// Whether the prompt is composed for each request by the prompt clarifier
/// (only the parts and tools it needs, `tinker_core::compose`) rather than
/// sent whole: off until the user turns it on (experimental). Kept in the
/// library, like the tool switches.
pub fn auto_prompt(cache: &dyn Store) -> bool {
    mode::is_auto(cache.meta_get(mode::KEY).as_deref())
}

/// Whether each request in the automatic mode first shows the parts of the
/// prompt the prompt clarifier picked, to turn some on or off before the model
/// is asked (`/prompt-select-system`). Off until the user turns it on; kept in
/// the library, like the prompt mode.
pub fn review_parts(cache: &dyn Store) -> bool {
    cache.meta_get(mode::REVIEW_KEY).as_deref() == Some("1")
}

pub fn set_review_parts(cache: &dyn Store, on: bool) {
    cache.meta_set(mode::REVIEW_KEY, if on { "1" } else { "0" });
}

pub fn set_auto_prompt(cache: &dyn Store, auto: bool) {
    cache.meta_set(mode::KEY, mode::to_stored(auto));
}

/// Which system prompt a request got, for its turn record.
pub struct Used {
    /// The prompt's id in the library.
    pub id: String,
    /// The marked sections it kept (in the automatic mode, every part the
    /// prompt clarifier kept).
    pub sections: Vec<String>,
    /// The marked sections it left out.
    pub left_out: Vec<guide::Section>,
    /// The first 16 hex digits of the SHA-256 of the prompt's whole text.
    pub hash: String,
    /// The prompt's length in characters, whole and as sent (before the
    /// environment, language and theme sections).
    pub chars: usize,
    pub sent_chars: usize,
    /// Composed by the prompt clarifier rather than sent whole.
    pub auto: bool,
}

/// Which prompt a request gets besides the default (`system`).
pub struct Pick {
    pub scholar: bool,
    pub openui: bool,
}

/// The prompt a request from the message box gets and its parts: the default
/// prompt, or Scholar when `pick.scholar`, or else OpenUI when `pick.openui`
/// (an OpenUI app is on screen). With more than one window on screen
/// (`windows`), Compact gives way to Multiple windows (`for_screen`); the
/// screen is read again for every request, so opening or closing windows
/// between requests switches back and forth.
pub fn chosen(pick: &Pick, windows: bool) -> (String, Vec<Part>) {
    let lib = library();
    let id = if pick.scholar {
        SCHOLAR_ID.to_string()
    } else if pick.openui {
        OPENUI_ID.to_string()
    } else {
        for_screen(lib.default_id(), windows)
    };
    let parts = lib.parts(&id).filter(|p| !p.is_empty()).unwrap_or_else(|| {
        blocks::parts_of(blocks::recipe(DEFAULT_ID).expect("the default prompt"))
    });
    (id, parts)
}

/// What the automatic mode composes a request's prompt from
/// (`compose::pool_of`): the same whichever prompt is the default.
pub fn pool(windows: bool) -> tinker_core::compose::Pool {
    tinker_core::compose::pool_of(&library(), windows)
}

/// The whole system prompt from the prompt `id`'s `parts` as `built` for this
/// request (whole, or composed when `auto`), and which prompt that was.
/// `design` is the text of the design system the user's new apps use, if
/// they picked one. The parts' markers (`<now/>`, `<window_count/>`…) get the
/// `markers` values.
#[allow(clippy::too_many_arguments)]
pub fn system(
    folders: &[Folder],
    connectors: &str,
    design: &str,
    theme: &str,
    language: &str,
    id: String,
    parts: &[Part],
    built: guide::Built,
    auto: bool,
    markers: &[(&str, String)],
) -> (String, Used) {
    let texts: Vec<&str> = parts.iter().map(Part::text).collect();
    let base = blocks::join(parts);
    let mut system = tinker_core::prompt::compose(
        &tinker_core::markers::fill(&built.text, markers),
        &environment(folders, connectors),
        theme,
        language,
    );
    if !design.trim().is_empty() {
        system.push_str(&tinker_core::design::design_section(design));
    }
    let left_out = guide::left_out_parts(&texts, &built);
    let used = Used {
        id,
        left_out,
        hash: short_hash(&base),
        chars: base.chars().count(),
        sent_chars: built.text.chars().count(),
        sections: built.sections,
        auto,
    };
    (system, used)
}

fn short_hash(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes())[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_custom_prompt_is_moved_in() {
        let dir = std::env::temp_dir().join(format!(
            "tenkts-prompts-migrate-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let legacy = dir.join("system.md");
        std::fs::write(&legacy, "Old custom prompt").unwrap();
        let lib = Library::at(dir.join("prompts"));
        migrate(&lib, &legacy);
        assert_eq!(lib.text(&lib.default_id()).unwrap(), "Old custom prompt");
        assert!(!legacy.exists() && dir.join("system.md.migrated").exists());
    }

    #[test]
    fn prompt_hashes_are_short_and_stable() {
        let h = short_hash("Be brief.");
        assert_eq!(h.len(), 16);
        assert_eq!(h, short_hash("Be brief."));
        assert_ne!(h, short_hash("Be brief!"));
    }
}
