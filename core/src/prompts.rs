//! The system prompt library: the built-in guides (Original, Compact, Scholar
//! and OpenUI, each built from blocks, see `blocks`) and the person's own
//! prompts, kept in one folder. `index.json` names the default and the
//! person's prompts, and `<id>.json` holds a prompt's parts (for a built-in
//! one, only once it has been changed). A prompt saved as text (`<id>.md`)
//! before prompts were parts is split into parts the first time it is read,
//! and the old file kept as `<id>.md.migrated`. The desktop keeps the library
//! next to `config.toml`, the iPad and iPhone app in its Application Support
//! folder.

use crate::blocks::{self, Part, Recipe};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// The prompt used until the person picks another.
pub const DEFAULT_ID: &str = "compact";

/// The prompt that cites its sources: chosen as the default, or for one
/// request with `/scholar`. The host offers `set_citations` with it.
pub const SCHOLAR_ID: &str = "scholar";

/// The prompt that can also build apps in openui-lang. The host offers
/// `render_openui` with it.
pub const OPENUI_ID: &str = "openui";

/// The prompt of File > Ask a question, which answers in text and builds
/// nothing.
pub const CHAT_ID: &str = "chat";

/// Compact with one section for several windows: sent in place of Compact
/// while more than one window is on screen (`for_screen`).
pub const MULTIPLE_WINDOWS_ID: &str = "multiple-windows";

/// The prompt a request gets when `picked` is the person's prompt: Multiple
/// windows in place of Compact while more than one window is on screen (or
/// the request opens one), Compact again once only one is left. Any other
/// prompt the person picked stays as it is.
pub fn for_screen(picked: String, windows: bool) -> String {
    if windows && picked == DEFAULT_ID {
        MULTIPLE_WINDOWS_ID.to_string()
    } else {
        picked
    }
}

/// The blocks a new prompt starts with: who the assistant is, how it
/// responds, how it builds an interface and fixes the errors an app reports,
/// its own tools, and themes and design systems.
pub const NEW_PROMPT_BLOCKS: [&str; 7] = [
    "intro",
    "how-to-respond",
    "building-the-interface",
    "fixing-reported-errors",
    "your-tools",
    "themes",
    "design-systems",
];

fn builtin(id: &str) -> Option<&'static Recipe> {
    blocks::recipe(id)
}

#[derive(Serialize, Deserialize, Default)]
struct Index {
    #[serde(default)]
    default: Option<String>,
    #[serde(default)]
    prompts: Vec<Custom>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Custom {
    id: String,
    name: String,
}

/// What `<id>.json` holds.
#[derive(Serialize, Deserialize, Default)]
struct Saved {
    #[serde(default)]
    parts: Vec<Part>,
}

/// One row of the library, as `/prompt-select-system` lists it.
#[derive(Serialize, Clone, Debug)]
pub struct PromptEntry {
    pub id: String,
    pub name: String,
    pub builtin: bool,
    /// A built-in prompt the person has changed.
    pub edited: bool,
    pub default: bool,
    pub chars: usize,
}

pub struct Library {
    dir: PathBuf,
}

impl Library {
    pub fn at(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn index(&self) -> Index {
        std::fs::read_to_string(self.dir.join("index.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn save_index(&self, index: &Index) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let json = serde_json::to_string_pretty(index).map_err(|e| e.to_string())?;
        std::fs::write(self.dir.join("index.json"), json).map_err(|e| e.to_string())
    }

    /// Where a prompt's parts are saved. Only for known ids, which are never paths.
    pub fn file(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    /// Where a prompt's text was saved before prompts were parts.
    fn legacy(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.md"))
    }

    fn custom(&self, id: &str) -> Option<Custom> {
        self.index().prompts.into_iter().find(|p| p.id == id)
    }

    fn check(&self, id: &str) -> Result<(), String> {
        if builtin(id).is_some() || self.custom(id).is_some() {
            Ok(())
        } else {
            Err(format!("There is no system prompt \"{id}\"."))
        }
    }

    pub fn default_id(&self) -> String {
        self.index()
            .default
            .filter(|id| self.check(id).is_ok())
            .unwrap_or_else(|| DEFAULT_ID.to_string())
    }

    /// A prompt's parts: the saved ones, else (for a built-in prompt) its blocks.
    pub fn parts(&self, id: &str) -> Option<Vec<Part>> {
        self.check(id).ok()?;
        let base = builtin(id).map(blocks::parts_of);
        self.saved(id)
            .or_else(|| self.migrate(id, base.as_deref().unwrap_or_default()))
            .or(base)
    }

    fn saved(&self, id: &str) -> Option<Vec<Part>> {
        let json = std::fs::read_to_string(self.file(id)).ok()?;
        let saved: Saved = serde_json::from_str(&json).ok()?;
        let parts = blocks::tidy(saved.parts);
        (!parts.is_empty()).then_some(parts)
    }

    /// A prompt saved as text, split into parts (`base` are the parts it
    /// started from) and saved as parts; the text file is kept, renamed.
    fn migrate(&self, id: &str, base: &[Part]) -> Option<Vec<Part>> {
        let path = self.legacy(id);
        let text = std::fs::read_to_string(&path)
            .ok()
            .filter(|s| !s.trim().is_empty())?;
        let parts = blocks::split(&text, base);
        self.save_parts(id, parts.clone()).ok()?;
        let _ = std::fs::rename(&path, path.with_extension("md.migrated"));
        Some(parts)
    }

    /// A prompt's current text: its parts joined.
    pub fn text(&self, id: &str) -> Option<String> {
        self.parts(id).map(|p| blocks::join(&p))
    }

    /// The default prompt's text.
    pub fn default_text(&self) -> String {
        self.text(&self.default_id())
            .unwrap_or_else(|| crate::prompt::default_base().to_string())
    }

    /// The built-in text of a built-in prompt (what "Reset" restores).
    pub fn builtin_text(&self, id: &str) -> Option<&'static str> {
        blocks::builtin(id)
    }

    pub fn name(&self, id: &str) -> Option<String> {
        builtin(id)
            .map(|r| r.name.clone())
            .or_else(|| self.custom(id).map(|p| p.name))
    }

    pub fn list(&self) -> Vec<PromptEntry> {
        let default = self.default_id();
        let entry = |id: &str, name: &str, built: Option<&str>| {
            let text = self.text(id).unwrap_or_default();
            PromptEntry {
                id: id.to_string(),
                name: name.to_string(),
                builtin: built.is_some(),
                edited: built.is_some_and(|b| b != text),
                default: id == default,
                chars: text.chars().count(),
            }
        };
        let mut out: Vec<_> = blocks::recipes()
            .iter()
            .map(|r| entry(&r.id, &r.name, blocks::builtin(&r.id)))
            .collect();
        out.extend(
            self.index()
                .prompts
                .iter()
                .map(|p| entry(&p.id, &p.name, None)),
        );
        out
    }

    /// Save a prompt's text, as parts (see `blocks::split`). For a built-in
    /// prompt, empty text or its built-in text removes the saved copy.
    pub fn save(&self, id: &str, text: &str) -> Result<(), String> {
        self.check(id)?;
        if text.trim().is_empty() && builtin(id).is_some() {
            return self.save_parts(id, Vec::new());
        }
        let like = self.parts(id).unwrap_or_default();
        self.save_parts(id, blocks::split(text, &like))
    }

    /// Save a prompt's parts. For a built-in prompt, no parts or its built-in
    /// text removes the saved copy.
    pub fn save_parts(&self, id: &str, parts: Vec<Part>) -> Result<(), String> {
        self.check(id)?;
        let parts = blocks::tidy(parts);
        let path = self.file(id);
        if let Some(b) = blocks::builtin(id) {
            if parts.is_empty() || blocks::join(&parts).trim() == b.trim() {
                return match std::fs::remove_file(path) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                    _ => Ok(()),
                };
            }
        } else if blocks::join(&parts).trim().is_empty() {
            return Err("A system prompt cannot be empty.".into());
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let json = serde_json::to_string_pretty(&Saved { parts }).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| e.to_string())
    }

    pub fn set_default(&self, id: &str) -> Result<(), String> {
        self.check(id)?;
        let mut index = self.index();
        index.default = Some(id.to_string());
        self.save_index(&index)
    }

    /// A new entry of the person's in the index; returns its id.
    fn add(&self, name: &str) -> Result<String, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Give the prompt a name.".into());
        }
        let mut index = self.index();
        let id = new_id(|id| index.prompts.iter().any(|p| p.id == id));
        index.prompts.push(Custom {
            id: id.clone(),
            name: name.to_string(),
        });
        self.save_index(&index)?;
        Ok(id)
    }

    /// Add a prompt of the person's with this text; returns its id.
    pub fn create(&self, name: &str, text: &str) -> Result<String, String> {
        let id = self.add(name)?;
        self.save(&id, text)?;
        Ok(id)
    }

    /// Add a new prompt of the person's, to put together from parts: it
    /// starts with `NEW_PROMPT_BLOCKS`; returns its id.
    pub fn create_new(&self, name: &str) -> Result<String, String> {
        let id = self.add(name)?;
        self.save_parts(&id, NEW_PROMPT_BLOCKS.iter().map(|b| Part::of(b)).collect())?;
        Ok(id)
    }

    /// Add a prompt of the person's with the parts of `id`, so the blocks it
    /// uses as they are keep following the built-in ones; returns its id.
    pub fn copy(&self, id: &str, name: &str) -> Result<String, String> {
        let parts = self
            .parts(id)
            .ok_or_else(|| format!("There is no system prompt \"{id}\"."))?;
        let created = self.add(name)?;
        self.save_parts(&created, parts)?;
        Ok(created)
    }

    pub fn rename(&self, id: &str, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Give the prompt a name.".into());
        }
        let mut index = self.index();
        let p = index
            .prompts
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or("Built-in prompts cannot be renamed.")?;
        p.name = name.to_string();
        self.save_index(&index)
    }

    /// Delete one of the person's prompts. If it was the default, `DEFAULT_ID`
    /// becomes the default again.
    pub fn delete(&self, id: &str) -> Result<(), String> {
        let mut index = self.index();
        let before = index.prompts.len();
        index.prompts.retain(|p| p.id != id);
        if index.prompts.len() == before {
            return Err("Built-in prompts cannot be deleted.".into());
        }
        if index.default.as_deref() == Some(id) {
            index.default = None;
        }
        self.save_index(&index)?;
        let _ = std::fs::remove_file(self.file(id));
        let _ = std::fs::remove_file(self.legacy(id));
        Ok(())
    }

    /// A prompt kept before the library existed becomes "My prompt" and the
    /// default, unless it is empty or the Original guide (what the old single
    /// prompt started from).
    pub fn adopt(&self, text: &str) -> Result<(), String> {
        if text.trim().is_empty() || text.trim() == crate::prompt::original_base().trim() {
            return Ok(());
        }
        let id = self.create("My prompt", text)?;
        self.set_default(&id)
    }
}

/// `p-` and 12 hex digits from the clock, not taken yet.
fn new_id(taken: impl Fn(&str) -> bool) -> String {
    let mut n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    loop {
        let id = format!("p-{:012x}", n & 0xffff_ffff_ffff);
        if !taken(&id) {
            return id;
        }
        n = n.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::{compact_base, original_base};

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "tinker-prompts-{name}-{}-{}",
            std::process::id(),
            new_id(|_| false)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn several_windows_swap_compact_for_multiple_windows() {
        assert_eq!(for_screen(DEFAULT_ID.into(), true), MULTIPLE_WINDOWS_ID);
        assert_eq!(for_screen(DEFAULT_ID.into(), false), DEFAULT_ID);
        assert_eq!(for_screen(SCHOLAR_ID.into(), true), SCHOLAR_ID);
        assert_eq!(for_screen("mine".into(), true), "mine");
        assert!(blocks::recipe(MULTIPLE_WINDOWS_ID).is_some());
    }

    #[test]
    fn seeds_are_listed_and_compact_is_the_default() {
        let lib = Library::at(temp("seeds").join("prompts"));
        let list = lib.list();
        assert_eq!(
            list.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            [
                "original",
                "compact",
                "scholar",
                "openui",
                "multiple-windows",
                "chat"
            ]
        );
        assert!(!list[0].default && list[1].default && !list[2].default && !list[3].default);
        assert!(list.iter().all(|p| p.builtin && !p.edited));
        assert_eq!(lib.text("compact").unwrap(), compact_base());
        assert_eq!(lib.default_text(), compact_base());
        assert_eq!(lib.name("openui").unwrap(), "OpenUI");
    }

    #[test]
    fn editing_a_builtin_and_resetting_it() {
        let lib = Library::at(temp("edit").join("prompts"));
        lib.save("compact", "Be brief.").unwrap();
        assert_eq!(lib.text("compact").unwrap(), "Be brief.");
        assert!(lib.list()[1].edited);
        lib.save("compact", compact_base()).unwrap();
        assert!(!lib.file("compact").exists());
        lib.save("compact", "Be brief.").unwrap();
        lib.save("compact", "").unwrap();
        assert!(!lib.file("compact").exists());
        assert!(lib.save("../x", "y").is_err());
    }

    #[test]
    fn an_edited_builtin_keeps_the_blocks_it_did_not_change() {
        let lib = Library::at(temp("parts").join("prompts"));
        let text = compact_base().replace("## Games\n", "## Games\nMine.\n");
        lib.save("compact", &text).unwrap();
        assert_eq!(lib.text("compact").unwrap(), text);
        let parts = lib.parts("compact").unwrap();
        assert_eq!(parts.len(), blocks::recipe("compact").unwrap().blocks.len());
        assert_eq!(parts.iter().filter(|p| p.text.is_some()).count(), 1);
        // Only the edited block's text is saved.
        let saved = std::fs::read_to_string(lib.file("compact")).unwrap();
        assert!(saved.contains("Mine.") && !saved.contains("# Windows"));
    }

    #[test]
    fn parts_can_be_picked() {
        let lib = Library::at(temp("pick").join("prompts"));
        let id = lib.create("Mine", "Be brief.\n").unwrap();
        lib.save_parts(&id, vec![Part::own("Be brief.\n"), Part::of("games")])
            .unwrap();
        assert_eq!(
            lib.text(&id).unwrap(),
            format!("Be brief.\n{}", blocks::block("games").unwrap())
        );
        assert!(lib.save_parts(&id, vec![Part::own(" ")]).is_err());
        // A new prompt starts with the default blocks, every one of them a block there is.
        let new = lib.create_new("From scratch").unwrap();
        assert_eq!(lib.parts(&new).unwrap(), NEW_PROMPT_BLOCKS.map(Part::of));
        assert!(NEW_PROMPT_BLOCKS.iter().all(|b| blocks::block(b).is_some()));
        assert!(lib.create_new(" ").is_err());
        // Copies keep the blocks as blocks.
        let copy = lib.copy("scholar", "Scholar for me").unwrap();
        assert_eq!(
            lib.parts(&copy).unwrap(),
            blocks::parts_of(blocks::recipe("scholar").unwrap())
        );
        assert_eq!(
            lib.text(&copy).unwrap(),
            lib.builtin_text("scholar").unwrap()
        );
    }

    #[test]
    fn prompts_saved_as_text_become_parts() {
        let dir = temp("migrate").join("prompts");
        let lib = Library::at(dir.clone());
        let id = lib.create("Mine", "x").unwrap();
        // As the library saved them before prompts were parts.
        let _ = std::fs::remove_file(lib.file(&id));
        let mine = format!("Be brief.\n\n{}", blocks::block("games").unwrap());
        std::fs::write(dir.join(format!("{id}.md")), &mine).unwrap();
        let edited = original_base().replace("# Themes\n", "# Themes\nMine.\n");
        std::fs::write(dir.join("original.md"), &edited).unwrap();

        assert_eq!(lib.text(&id).unwrap(), mine);
        // The text before any heading takes the place of the intro.
        let intro = Part {
            block: Some("intro".into()),
            text: Some("Be brief.\n\n".into()),
        };
        assert_eq!(lib.parts(&id).unwrap(), [intro, Part::of("games")]);
        assert_eq!(lib.text("original").unwrap(), edited);
        let themes = lib
            .parts("original")
            .unwrap()
            .into_iter()
            .find(|p| p.text.is_some())
            .unwrap();
        assert_eq!(themes.block.as_deref(), Some("themes-original"));
        assert!(lib.list()[0].edited);
        for f in [id.to_string(), "original".to_string()] {
            assert!(dir.join(format!("{f}.json")).exists());
            assert!(
                !dir.join(format!("{f}.md")).exists()
                    && dir.join(format!("{f}.md.migrated")).exists()
            );
        }
        // An untouched built-in prompt saved as text is the built-in prompt again.
        std::fs::write(dir.join("compact.md"), compact_base()).unwrap();
        assert!(!lib.list()[1].edited && !lib.file("compact").exists());
    }

    #[test]
    fn own_prompts_can_be_default_renamed_and_deleted() {
        let lib = Library::at(temp("own").join("prompts"));
        let id = lib.create("Mine", "Hello").unwrap();
        let other = lib.create("Mine too", "Hi").unwrap();
        assert_ne!(id, other);
        lib.set_default(&id).unwrap();
        assert_eq!(lib.default_id(), id);
        assert_eq!(lib.default_text(), "Hello");
        lib.rename(&id, "Ours").unwrap();
        assert_eq!(lib.name(&id).unwrap(), "Ours");
        assert!(lib.save(&id, " ").is_err());
        assert!(lib.delete("original").is_err());
        lib.delete(&id).unwrap();
        assert_eq!(lib.default_id(), DEFAULT_ID);
        assert!(lib.text(&id).is_none());
    }

    #[test]
    fn an_old_prompt_is_adopted_unless_it_was_the_original() {
        let lib = Library::at(temp("adopt").join("prompts"));
        lib.adopt(original_base()).unwrap();
        lib.adopt("  ").unwrap();
        assert_eq!(lib.list().len(), blocks::recipes().len());
        lib.adopt("Old prompt").unwrap();
        assert_eq!(lib.default_text(), "Old prompt");
        assert_eq!(lib.name(&lib.default_id()).unwrap(), "My prompt");
    }
}

/// The `/model-tools` switches: the tools a person turned off. They are kept
/// in their library (the `meta` row with this key, a JSON array), so a library
/// on a server brings them to every device. A tool that is off is not offered
/// to the model, and the guide's sections about it are left out.
pub mod switches {
    /// The `meta` key.
    pub const KEY: &str = "model_tools_off";

    /// The `meta` key of the `/model-tools` toggle that shows, after each
    /// request, the tools the prompt clarifier picked (and the others) to
    /// change before the model is asked: `1` when on, off otherwise.
    pub const REVIEW_KEY: &str = "model_tools_review";

    /// The tool every request has: without it nothing can be shown or asked.
    pub const ALWAYS_ON: &str = "render_ui";

    /// The tools that are off until the person turns them on: running shell
    /// commands can do anything the person can on their computer.
    pub const OFF_BY_DEFAULT: &[&str] = &["run_command"];

    /// Whether the switches leave this tool on.
    pub fn on(off: &[String], name: &str) -> bool {
        name == ALWAYS_ON || !off.iter().any(|t| t == name)
    }

    /// The stored value, or the tools off by default when there is none (or it is unreadable).
    pub fn parse(stored: Option<&str>) -> Vec<String> {
        stored
            .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
            .map(|v| clean(&v))
            .unwrap_or_else(|| OFF_BY_DEFAULT.iter().map(|s| s.to_string()).collect())
    }

    /// Sorted, without duplicates, blanks or `render_ui`.
    pub fn clean(names: &[String]) -> Vec<String> {
        let mut off: Vec<String> = names
            .iter()
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty() && n != ALWAYS_ON)
            .collect();
        off.sort();
        off.dedup();
        off
    }

    /// What to store for these tools.
    pub fn to_stored(names: &[String]) -> String {
        serde_json::to_string(&clean(names)).unwrap_or_else(|_| "[]".into())
    }

    /// The `meta` key listing the tools of `OFF_BY_DEFAULT` already turned off
    /// once in switches saved before they became off by default.
    pub const DEFAULTED_KEY: &str = "model_tools_defaulted";

    /// Turn off, once, the tools off by default that `defaulted` (the stored
    /// `DEFAULTED_KEY`) does not list yet, so switches saved before a tool
    /// became off by default get it off too; a person who turns it back on
    /// keeps it on. The new switches and `DEFAULTED_KEY` to store, or nothing
    /// when every such tool was already handled.
    pub fn apply_defaults(
        off: &[String],
        defaulted: Option<&str>,
    ) -> Option<(Vec<String>, String)> {
        let mut done: Vec<String> = defaulted
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        let new: Vec<String> = OFF_BY_DEFAULT
            .iter()
            .filter(|t| !done.iter().any(|d| d == *t))
            .map(|t| t.to_string())
            .collect();
        if new.is_empty() {
            return None;
        }
        let mut off = off.to_vec();
        off.extend(new.iter().cloned());
        done.extend(new);
        Some((
            clean(&off),
            serde_json::to_string(&done).unwrap_or_else(|_| "[]".into()),
        ))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn tools_can_be_turned_off_but_not_render_ui() {
            assert_eq!(parse(None), vec!["run_command"]);
            assert_eq!(parse(Some("not json")), vec!["run_command"]);
            assert!(parse(Some("[]")).is_empty());
            let names =
                ["email_send", "render_ui", " ", "email_send", "apps_list"].map(String::from);
            let stored = to_stored(&names);
            assert_eq!(stored, r#"["apps_list","email_send"]"#);
            let off = parse(Some(&stored));
            assert!(!on(&off, "email_send") && on(&off, "email_list") && on(&off, "render_ui"));
            assert!(parse(Some(r#"["render_ui"]"#)).is_empty());
        }

        #[test]
        fn tools_off_by_default_are_turned_off_once() {
            let (off, done) = apply_defaults(&["email_send".into()], None).unwrap();
            assert_eq!(off, vec!["email_send", "run_command"]);
            assert_eq!(done, r#"["run_command"]"#);
            // Turned back on afterwards, it stays on.
            assert!(apply_defaults(&[], Some(&done)).is_none());
        }
    }
}

/// How the chosen prompt is sent: automatic (the general part and only the
/// marked sections a request needs, see `guide`) or manual (the whole prompt,
/// every request). Kept in the person's library like the tool switches, so it
/// follows them to every device. Automatic is experimental, so manual is the
/// default until they turn it on.
pub mod mode {
    /// The `meta` key; its value is `auto` or `manual`.
    pub const KEY: &str = "prompt_mode";
    /// The `meta` key of the `/prompt-select-system` toggle that shows, after
    /// each request in the automatic mode, the parts of the prompt the prompt
    /// clarifier picked (and the others) to change before the model is asked:
    /// `1` when on, off otherwise.
    pub const REVIEW_KEY: &str = "prompt_parts_review";
    pub const AUTO: &str = "auto";
    pub const MANUAL: &str = "manual";

    /// Whether the stored value means automatic (only `auto` does).
    pub fn is_auto(stored: Option<&str>) -> bool {
        stored.map(str::trim) == Some(AUTO)
    }

    pub fn to_stored(auto: bool) -> &'static str {
        if auto {
            AUTO
        } else {
            MANUAL
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn manual_unless_automatic_was_chosen() {
            assert!(!is_auto(None) && !is_auto(Some("odd")) && !is_auto(Some("manual")));
            assert!(is_auto(Some("auto")) && !is_auto(Some(to_stored(false))));
            assert!(is_auto(Some(to_stored(true))));
        }
    }
}
