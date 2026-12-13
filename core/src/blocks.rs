//! The system prompts as parts. A block (`prompts/blocks/<id>.md`) is a heading,
//! its marker comment and its text up to the next heading (the `intro` block
//! has no heading). A recipe (`prompts/recipes.toml`) names a built-in prompt
//! and its blocks in order; the prompt's text is its blocks joined.
//!
//! A person's prompt is a list of parts too (`Part`): a block as it is, a block
//! with their own text in its place, or text of their own. Blocks used as they
//! are pick up the changes a new version brings; edited ones keep the person's
//! text. The desktop edits a prompt only by its parts; `split` turns a whole
//! prompt's text back into parts for what still saves whole text (the iPad
//! and iPhone app) and for prompts saved before the blocks existed.

use crate::guide;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

include!(concat!(env!("OUT_DIR"), "/blocks.rs"));

/// One built-in prompt: its id, name and blocks.
#[derive(Deserialize, Debug)]
pub struct Recipe {
    pub id: String,
    pub name: String,
    pub blocks: Vec<String>,
}

#[derive(Deserialize)]
struct Recipes {
    prompt: Vec<Recipe>,
}

static RECIPES: LazyLock<Vec<Recipe>> = LazyLock::new(|| {
    toml::from_str::<Recipes>(include_str!("../prompts/recipes.toml"))
        .expect("core/prompts/recipes.toml")
        .prompt
});

/// The built-in prompts' texts, in the order of `RECIPES`.
static TEXTS: LazyLock<Vec<String>> = LazyLock::new(|| {
    RECIPES
        .iter()
        .map(|r| r.blocks.iter().filter_map(|b| block(b)).collect())
        .collect()
});

/// The built-in prompts, in the order the library lists them.
pub fn recipes() -> &'static [Recipe] {
    &RECIPES
}

pub fn recipe(id: &str) -> Option<&'static Recipe> {
    RECIPES.iter().find(|r| r.id == id)
}

/// A built-in prompt's text: its blocks joined.
pub fn builtin(id: &str) -> Option<&'static str> {
    let i = RECIPES.iter().position(|r| r.id == id)?;
    Some(TEXTS[i].as_str())
}

/// A block's text.
pub fn block(id: &str) -> Option<&'static str> {
    BLOCKS.iter().find(|(b, _)| *b == id).map(|(_, text)| *text)
}

/// A block, as the parts editor lists it.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct BlockInfo {
    pub id: String,
    /// The first heading; none for text before any heading.
    pub title: Option<String>,
    pub level: usize,
    pub chars: usize,
    pub text: &'static str,
    /// The built-in prompts that use it.
    pub used_by: Vec<String>,
}

/// Every block, in the order of the built-in prompts (the default prompt's
/// first), then those no built-in prompt uses.
pub fn catalog() -> Vec<BlockInfo> {
    let mut ids: Vec<&str> = Vec::new();
    let first = recipe(crate::prompts::DEFAULT_ID).into_iter();
    for r in first.chain(RECIPES.iter()) {
        for b in &r.blocks {
            if !ids.contains(&b.as_str()) {
                ids.push(b);
            }
        }
    }
    for (b, _) in BLOCKS {
        if !ids.contains(b) {
            ids.push(b);
        }
    }
    ids.into_iter()
        .filter_map(|id| {
            let text = block(id)?;
            let (title, level) = first_heading(text);
            Some(BlockInfo {
                id: id.to_string(),
                title,
                level,
                chars: text.chars().count(),
                text,
                used_by: RECIPES
                    .iter()
                    .filter(|r| r.blocks.iter().any(|b| b == id))
                    .map(|r| r.id.clone())
                    .collect(),
            })
        })
        .collect()
}

/// One part of a person's prompt: `block` alone is that block as it is,
/// `block` with `text` is the person's text in its place, `text` alone is
/// text of their own.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Part {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

impl Part {
    pub fn of(block: &str) -> Self {
        Self {
            block: Some(block.to_string()),
            text: None,
        }
    }

    pub fn own(text: &str) -> Self {
        Self {
            block: None,
            text: Some(text.to_string()),
        }
    }

    /// Its text: the person's, else the block's (empty for a block that is gone).
    pub fn text(&self) -> &str {
        self.text
            .as_deref()
            .or_else(|| self.block.as_deref().and_then(block))
            .unwrap_or("")
    }

    /// The person's text replaces a block's.
    pub fn edited(&self) -> bool {
        self.block.is_some() && self.text.is_some()
    }

    /// Text equal to the block's goes, so the part follows the block again.
    fn tidy(mut self) -> Self {
        if let (Some(b), Some(t)) = (self.block.as_deref().and_then(block), &self.text) {
            if b == t {
                self.text = None;
            }
        }
        self
    }
}

/// A built-in prompt as parts: its blocks, as they are.
pub fn parts_of(recipe: &Recipe) -> Vec<Part> {
    recipe.blocks.iter().map(|b| Part::of(b)).collect()
}

/// The prompt the parts make.
pub fn join(parts: &[Part]) -> String {
    parts.iter().map(Part::text).collect()
}

/// Parts without the empty ones, and with edits equal to their block undone.
pub fn tidy(parts: Vec<Part>) -> Vec<Part> {
    parts
        .into_iter()
        .map(Part::tidy)
        .filter(|p| !p.text().is_empty())
        .collect()
}

/// The heading a block or part starts with (title, level); none and 0 for
/// text that does not start with one.
pub fn first_heading(text: &str) -> (Option<String>, usize) {
    match headings(text).first() {
        Some(&(at, level)) if at == 0 => (title_at(text, at), level),
        _ => (None, 0),
    }
}

fn title_at(text: &str, at: usize) -> Option<String> {
    let line = text[at..].lines().next()?;
    guide::heading(line).map(|(_, t)| t.to_string())
}

/// The byte offset and level of every heading, outside code blocks.
fn headings(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut fenced = false;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        if bare.trim_start().starts_with("```") {
            fenced = !fenced;
        } else if !fenced {
            if let Some((level, _)) = guide::heading(bare) {
                out.push((at, level));
            }
        }
        at += line.len();
    }
    out
}

/// A whole prompt's text as parts. Text that is a block becomes that block;
/// a section whose heading is a block's (preferring the blocks of `like`, the
/// prompt's parts so far) becomes that block with this text; anything else is
/// text of its own. The parts join to exactly `text`, but for whitespace at
/// its very end.
pub fn split(text: &str, like: &[Part]) -> Vec<Part> {
    let marks = headings(text);
    // Where each section starts: the start of the text and every heading.
    let mut starts: Vec<usize> = marks.iter().map(|(at, _)| *at).collect();
    if starts.first() != Some(&0) {
        starts.insert(0, 0);
    }
    let level_at = |at: usize| marks.iter().find(|(a, _)| *a == at).map(|(_, l)| *l);
    let boundary = |at: usize| at == text.len() || starts.contains(&at);
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < text.len() {
        let rest = &text[pos..];
        // The longest block the text goes on with, ending where a section starts.
        let whole = BLOCKS
            .iter()
            .filter(|(_, b)| !b.is_empty() && rest.starts_with(b) && boundary(pos + b.len()))
            .max_by_key(|(_, b)| b.len());
        if let Some((id, b)) = whole {
            out.push(Part::of(id));
            pos += b.len();
            continue;
        }
        let title = level_at(pos).and_then(|_| title_at(text, pos));
        let same = find_by_title(title.as_deref(), like);
        // A block with sections of its own takes the text up to the next
        // heading of its level or higher.
        let level = level_at(pos).unwrap_or(0);
        let deep = same.and_then(block).is_some_and(|b| headings(b).len() > 1);
        let end = starts
            .iter()
            .copied()
            .filter(|&s| s > pos)
            .find(|&s| !deep || level_at(s).is_some_and(|l| l <= level))
            .unwrap_or(text.len());
        let chunk = &text[pos..end];
        // At the very end, a block that only lost its last newlines is still that block.
        let unchanged =
            |b: &str| b == chunk || (end == text.len() && b.trim_end() == chunk.trim_end());
        out.push(match same {
            Some(id) if block(id).is_some_and(unchanged) => Part::of(id),
            Some(id) => Part {
                block: Some(id.to_string()),
                text: Some(chunk.to_string()),
            },
            None => Part::own(chunk),
        });
        pos = end;
    }
    out
}

/// The block for a section with this heading (none: the text before any
/// heading): one of `like`'s first, else the first in the catalog.
fn find_by_title(title: Option<&str>, like: &[Part]) -> Option<&'static str> {
    let titled = |id: &str| block(id).is_some_and(|b| first_heading(b).0.as_deref() == title);
    let known = |id: &str| BLOCKS.iter().map(|(b, _)| *b).find(|b| *b == id);
    like.iter()
        .filter_map(|p| p.block.as_deref())
        .find(|id| titled(id))
        .and_then(known)
        .or_else(|| {
            catalog()
                .into_iter()
                .find(|b| titled(&b.id))
                .and_then(|b| known(&b.id))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_recipe_names_known_blocks() {
        assert_eq!(
            recipes().iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            [
                "original",
                "compact",
                "scholar",
                "openui",
                "multiple-windows",
                "chat"
            ]
        );
        for r in recipes() {
            for b in &r.blocks {
                assert!(block(b).is_some(), "{}: no block {b}", r.id);
            }
        }
    }

    #[test]
    fn every_block_is_one_section() {
        for (id, text) in BLOCKS {
            let marks = headings(text);
            if *id == "intro" {
                assert!(marks.is_empty(), "{id}");
                continue;
            }
            assert_eq!(
                marks.first().map(|m| m.0),
                Some(0),
                "{id} starts with a heading"
            );
            // Only the OpenUI block, which is generated whole, has sections of its own.
            assert!(
                marks.len() == 1 || *id == "openui",
                "{id} has {} headings",
                marks.len()
            );
            assert!(text.ends_with('\n'), "{id}");
        }
    }

    #[test]
    fn built_in_prompts_split_into_their_blocks() {
        for r in recipes() {
            let text = builtin(&r.id).unwrap();
            assert_eq!(split(text, &[]), parts_of(r), "{}", r.id);
        }
    }

    #[test]
    fn edits_stay_with_their_block() {
        let compact = recipe("compact").unwrap();
        let text = builtin("compact")
            .unwrap()
            .replace("## Games\n", "## Games\nMy own rule.\n")
            + "# Mine\nExtra.\n";
        let parts = split(&text, &parts_of(compact));
        assert_eq!(join(&parts), text);
        let games = parts
            .iter()
            .find(|p| p.block.as_deref() == Some("games"))
            .unwrap();
        assert!(games.edited() && games.text().contains("My own rule."));
        assert_eq!(parts.last().unwrap(), &Part::own("# Mine\nExtra.\n"));
        assert_eq!(parts.iter().filter(|p| p.edited()).count(), 1);

        // The Original prompt's variant is matched for the Original prompt.
        let original = recipe("original").unwrap();
        let text = builtin("original")
            .unwrap()
            .replace("# Themes\n", "# Themes\nMine.\n");
        let parts = split(&text, &parts_of(original));
        let themes = parts.iter().find(|p| p.edited()).unwrap();
        assert_eq!(themes.block.as_deref(), Some("themes-original"));

        // An edited OpenUI section stays one part.
        let openui = recipe("openui").unwrap();
        let text = builtin("openui")
            .unwrap()
            .replace("## openui-lang\n", "## openui-lang\nMine.\n");
        let parts = split(&text, &parts_of(openui));
        assert_eq!(parts.len(), openui.blocks.len());
        assert_eq!(join(&parts), text);
    }

    #[test]
    fn untouched_text_is_tidied_back_to_its_block() {
        let games = block("games").unwrap();
        let parts = tidy(vec![
            Part {
                block: Some("games".into()),
                text: Some(games.into()),
            },
            Part::of("no-such-block"),
            Part::own(""),
        ]);
        assert_eq!(parts, [Part::of("games")]);
    }

    #[test]
    fn the_catalog_lists_every_block_once() {
        let c = catalog();
        assert_eq!(c.len(), BLOCKS.len());
        assert_eq!(c[0].id, "intro");
        let games = c.iter().find(|b| b.id == "games").unwrap();
        assert_eq!(games.title.as_deref(), Some("Games"));
        assert_eq!(games.level, 2);
        assert_eq!(
            games.used_by,
            [
                "original",
                "compact",
                "scholar",
                "openui",
                "multiple-windows"
            ]
        );
        assert_eq!(
            c.iter().find(|b| b.id == "citations").unwrap().used_by,
            ["scholar"]
        );
    }
}
