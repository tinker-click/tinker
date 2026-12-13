//! The system prompt library on iOS: the built-in guides and the person's own
//! prompts, kept in a folder in the app's Application Support, the same format
//! as the desktop's (`tinker_core::prompts`).

use crate::{failed, CoreError};
use std::path::PathBuf;
use tinker_core::blocks::{self, Part};
use tinker_core::prompts::Library;

/// One prompt in the list.
#[derive(Debug, uniffi::Record)]
pub struct PromptEntry {
    pub id: String,
    pub name: String,
    pub builtin: bool,
    /// A built-in prompt that has been changed.
    pub edited: bool,
    pub is_default: bool,
    pub chars: u32,
}

/// One part of a prompt, as the parts editor lists it: a block as it is, a
/// block with the person's text in its place, or text of their own.
#[derive(Debug, Clone, uniffi::Record)]
pub struct PromptPart {
    /// The block it comes from; none for text of the person's own.
    pub block: Option<String>,
    pub text: String,
    /// The person's text replaces the block's.
    pub edited: bool,
    /// The heading the part starts with; none for text before any heading.
    pub title: Option<String>,
    pub level: u32,
}

/// A block a part can be made from.
#[derive(Debug, uniffi::Record)]
pub struct PromptBlock {
    pub id: String,
    pub title: Option<String>,
    pub level: u32,
    pub text: String,
    /// The built-in prompts that use it.
    pub used_by: Vec<String>,
}

fn part_of(p: &Part) -> PromptPart {
    let text = p.text().to_string();
    let (title, level) = blocks::first_heading(&text);
    PromptPart {
        block: p.block.clone(),
        edited: p.edited(),
        text,
        title,
        level: level as u32,
    }
}

#[derive(uniffi::Object)]
pub struct PromptLibrary {
    lib: Library,
}

#[uniffi::export]
impl PromptLibrary {
    /// The library kept in `folder`.
    #[uniffi::constructor]
    pub fn new(folder: String) -> Self {
        Self {
            lib: Library::at(PathBuf::from(folder)),
        }
    }

    pub fn list(&self) -> Vec<PromptEntry> {
        self.lib
            .list()
            .into_iter()
            .map(|p| PromptEntry {
                id: p.id,
                name: p.name,
                builtin: p.builtin,
                edited: p.edited,
                is_default: p.default,
                chars: p.chars as u32,
            })
            .collect()
    }

    /// A prompt's parts, in order (a built-in prompt that was never changed: its blocks).
    pub fn parts(&self, id: String) -> Vec<PromptPart> {
        self.lib
            .parts(&id)
            .unwrap_or_default()
            .iter()
            .map(part_of)
            .collect()
    }

    /// Save a prompt as these parts. A block whose text is the block's own
    /// keeps following the built-in one; for a built-in prompt, the built-in
    /// parts (or none) remove the saved copy.
    pub fn save_parts(&self, id: String, parts: Vec<PromptPart>) -> Result<(), CoreError> {
        let parts = parts
            .into_iter()
            .map(|p| Part {
                block: p.block,
                text: Some(p.text),
            })
            .collect();
        self.lib.save_parts(&id, parts).map_err(failed)
    }

    /// Every block, the default prompt's first.
    pub fn blocks(&self) -> Vec<PromptBlock> {
        blocks::catalog()
            .into_iter()
            .map(|b| PromptBlock {
                id: b.id,
                title: b.title,
                level: b.level as u32,
                text: b.text.to_string(),
                used_by: b.used_by,
            })
            .collect()
    }

    /// A new prompt of the person's that starts with the default blocks;
    /// returns its id.
    pub fn create_new(&self, name: String) -> Result<String, CoreError> {
        self.lib.create_new(&name).map_err(failed)
    }

    /// A new prompt with the parts of `id`, so the blocks it uses as they are
    /// keep following the built-in ones; returns its id.
    pub fn copy(&self, id: String, name: String) -> Result<String, CoreError> {
        self.lib.copy(&id, &name).map_err(failed)
    }

    pub fn default_id(&self) -> String {
        self.lib.default_id()
    }

    /// The text every request starts with.
    pub fn default_text(&self) -> String {
        self.lib.default_text()
    }

    pub fn text(&self, id: String) -> Option<String> {
        self.lib.text(&id)
    }

    /// What "Reset" restores; none for the person's own prompts.
    pub fn builtin_text(&self, id: String) -> Option<String> {
        self.lib.builtin_text(&id).map(str::to_string)
    }

    pub fn name(&self, id: String) -> Option<String> {
        self.lib.name(&id)
    }

    /// Empty text, or the built-in text, resets a built-in prompt.
    pub fn save(&self, id: String, text: String) -> Result<(), CoreError> {
        self.lib.save(&id, &text).map_err(failed)
    }

    pub fn set_default(&self, id: String) -> Result<(), CoreError> {
        self.lib.set_default(&id).map_err(failed)
    }

    /// A new prompt with this text; returns its id.
    pub fn create(&self, name: String, text: String) -> Result<String, CoreError> {
        self.lib.create(&name, &text).map_err(failed)
    }

    pub fn rename(&self, id: String, name: String) -> Result<(), CoreError> {
        self.lib.rename(&id, &name).map_err(failed)
    }

    pub fn delete(&self, id: String) -> Result<(), CoreError> {
        self.lib.delete(&id).map_err(failed)
    }

    /// The single prompt kept before the library: it becomes "My prompt", the default.
    pub fn adopt(&self, text: String) -> Result<(), CoreError> {
        self.lib.adopt(&text).map_err(failed)
    }
}

/// The `meta` key of the prompt mode (automatic or manual), shared with the desktop.
#[uniffi::export]
pub fn prompt_mode_key() -> String {
    tinker_core::prompts::mode::KEY.to_string()
}

/// The `meta` key of the `/prompt-select-system` review toggle (automatic mode
/// only, shared with the desktop): `1` when on (`TurnRequest::review_parts`).
#[uniffi::export]
pub fn parts_review_key() -> String {
    tinker_core::prompts::mode::REVIEW_KEY.to_string()
}

/// Whether a stored prompt mode is the automatic one (off until turned on).
#[uniffi::export]
pub fn prompt_mode_is_auto(stored: Option<String>) -> bool {
    tinker_core::prompts::mode::is_auto(stored.as_deref())
}

/// What to store for the prompt mode.
#[uniffi::export]
pub fn prompt_mode_stored(automatic: bool) -> String {
    tinker_core::prompts::mode::to_stored(automatic).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_is_edited_by_its_parts() {
        let _dir_tmp = tempfile::tempdir().unwrap();
        let dir = _dir_tmp.path().to_path_buf();
        let lib = PromptLibrary::new(dir.to_string_lossy().into());
        let id = lib.create_new("Mine".into()).unwrap();
        let mut parts = lib.parts(id.clone());
        assert_eq!(parts.len(), tinker_core::prompts::NEW_PROMPT_BLOCKS.len());
        assert!(parts.iter().all(|p| !p.edited));
        parts[1].text.push_str("\nBe brief.");
        parts.swap(0, 1);
        lib.save_parts(id.clone(), parts).unwrap();
        let parts = lib.parts(id.clone());
        assert!(parts[0].edited && !parts[1].edited);
        assert!(lib.text(id).unwrap().contains("Be brief."));
        assert!(lib.blocks().iter().any(|b| b.id == "intro"));
    }

    #[test]
    fn the_prompt_mode_is_manual_until_turned_on() {
        assert!(!prompt_mode_is_auto(None));
        assert!(prompt_mode_is_auto(Some(prompt_mode_stored(true))));
    }
}
