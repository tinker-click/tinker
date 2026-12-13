//! The prompts to send and the system prompt to send them under.

use crate::bench::System;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};
use tinker_core::{coach, prompt, prompts::Library};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Prompt {
    pub id: String,
    #[serde(default)]
    pub title: String,
    pub prompt: String,
}

/// What Tinker is mostly asked to do: a one-line answer, then small apps of
/// growing size.
const BUILTIN: &[(&str, &str, &str)] = &[
    ("short-answer", "Short answer", "What is the capital of Portugal, and what river is it on? One sentence."),
    ("tip-calc", "Tip calculator", "A tip calculator: bill amount, tip percentage buttons (10, 15, 20) and number of people. Show tip and amount per person."),
    ("pomodoro", "Pomodoro timer", "A pomodoro timer with 25 minute work and 5 minute break phases, start/pause/reset buttons and a progress ring."),
    ("unit-converter", "Unit converter", "A unit converter for length, weight and temperature with live conversion as I type and a swap button."),
    ("sales-chart", "Sales dashboard", "A sales dashboard with a bar chart of monthly revenue for 12 months (made-up data, drawn in inline SVG) and a table of the top 5 products beside it."),
    ("kanban", "Kanban board", "A kanban board with To do, Doing and Done columns. I can add cards, drag them between columns, and delete them. Remember cards between visits."),
];

fn builtin() -> Vec<Prompt> {
    BUILTIN
        .iter()
        .map(|(id, title, prompt)| Prompt {
            id: id.to_string(),
            title: title.to_string(),
            prompt: prompt.to_string(),
        })
        .collect()
}

/// The sets the terminal UI offers to pick from: the built-in six, and the
/// short and the vague first requests the coach is tried on.
pub fn sets() -> Vec<(&'static str, Vec<Prompt>)> {
    vec![
        ("Built-in", builtin()),
        (
            "Short first requests",
            from_text(include_str!("../short-prompts.txt"), "short"),
        ),
        (
            "Vague first requests",
            from_text(include_str!("../vague-prompts.txt"), "vague"),
        ),
    ]
}

/// Prompts split by lines of `---`, with ids `<prefix>1`, `<prefix>2`, …
fn from_text(raw: &str, prefix: &str) -> Vec<Prompt> {
    let mut list: Vec<Prompt> = raw
        .replace("\r\n", "\n")
        .split("\n---\n")
        .map(|s| s.trim().trim_end_matches("---").trim())
        .filter(|s| !s.is_empty())
        .map(|s| Prompt {
            id: String::new(),
            title: String::new(),
            prompt: s.to_string(),
        })
        .collect();
    name(&mut list, prefix);
    list
}

/// Ids and titles for prompts without them.
fn name(list: &mut [Prompt], prefix: &str) {
    for (i, p) in list.iter_mut().enumerate() {
        if p.id.is_empty() {
            p.id = format!("{prefix}{}", i + 1);
        }
        if p.title.is_empty() {
            p.title = title_of(&p.prompt);
        }
    }
}

/// A title for a prompt: its first 48 characters on one line.
pub fn title_of(prompt: &str) -> String {
    prompt
        .chars()
        .take(48)
        .collect::<String>()
        .replace('\n', " ")
}

pub fn load(path: Option<&Path>) -> Result<Vec<Prompt>> {
    let Some(path) = path else {
        return Ok(builtin());
    };
    let raw = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let is_json = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    let mut list: Vec<Prompt> = if is_json {
        let v: serde_json::Value = serde_json::from_str(&raw).context("parsing prompts")?;
        let items = v
            .as_array()
            .ok_or_else(|| anyhow!("prompts JSON must be an array"))?;
        items
            .iter()
            .map(|item| match item {
                serde_json::Value::String(s) => Ok(Prompt {
                    id: String::new(),
                    title: String::new(),
                    prompt: s.clone(),
                }),
                other => {
                    serde_json::from_value(other.clone()).context("a prompt needs a `prompt` field")
                }
            })
            .collect::<Result<_>>()?
    } else {
        from_text(&raw, "p")
    };
    if list.is_empty() {
        bail!("{} holds no prompts", path.display());
    }
    name(&mut list, "p");
    Ok(list)
}

/// `--coach`: after each prompt the prompt coach has questions for, the same
/// prompt as the coach would leave it (`<id>+coach`), so the report puts the
/// short request and the coached one side by side. Each question that is asked
/// gets what the request already says, otherwise its first choice (every
/// choice of a multiple-choice question).
pub fn with_coached(list: Vec<Prompt>, lang: &str) -> Vec<Prompt> {
    let mut out = Vec::with_capacity(list.len() * 2);
    for p in list {
        let coached = coach::suggest(&p.prompt, lang).map(|s| {
            let picks = default_picks(&s);
            let picks: Vec<(&str, &str)> = picks
                .iter()
                .map(|(q, o)| (q.as_str(), o.as_str()))
                .collect();
            Prompt {
                id: format!("{}+coach", p.id),
                title: format!("{} (coached)", p.title),
                prompt: coach::compose(&p.prompt, &s, &picks),
            }
        });
        out.push(p);
        out.extend(coached);
    }
    out
}

fn default_picks(s: &coach::Suggestion) -> Vec<(String, String)> {
    let mut picks: Vec<(String, String)> = Vec::new();
    for q in &s.questions {
        let asked = q.after.is_empty()
            || picks
                .iter()
                .any(|(pq, po)| q.after.contains(&format!("{pq}.{po}")));
        if !asked {
            continue;
        }
        let chosen: Vec<&coach::Choice> = q.options.iter().filter(|o| o.chosen).collect();
        let take: Vec<&coach::Choice> = match (q.multi, chosen.first()) {
            (true, _) => q.options.iter().collect(),
            (false, Some(c)) => vec![*c],
            (false, None) => q.options.first().into_iter().collect(),
        };
        picks.extend(take.into_iter().map(|o| (q.id.clone(), o.id.clone())));
    }
    picks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt(id: &str, text: &str) -> Prompt {
        Prompt {
            id: id.into(),
            title: text.into(),
            prompt: text.into(),
        }
    }

    #[test]
    fn coached_prompts_follow_the_ones_the_coach_knows() {
        let out = with_coached(
            vec![
                prompt("a", "a pomodoro timer"),
                prompt("b", "What is the capital of Portugal?"),
            ],
            "en",
        );
        let ids: Vec<&str> = out.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["a", "a+coach", "b"]);
        let coached = &out[1].prompt;
        assert!(
            coached.starts_with("a pomodoro timer. Use Pomodoro cycles"),
            "{coached}"
        );
        assert!(
            coached.contains("Play a sound"),
            "the alert question follows Pomodoro: {coached}"
        );
        assert!(
            coached.contains("large digits") && coached.contains("log"),
            "every extra: {coached}"
        );
    }

    #[test]
    fn the_sets_are_split_and_named() {
        let sets = sets();
        assert_eq!(sets[0].1.len(), 6);
        let vague = &sets[2].1;
        assert_eq!(vague.len(), 100);
        assert_eq!(
            (vague[0].id.as_str(), vague[0].prompt.as_str()),
            ("vague1", "timer")
        );
        assert!(sets
            .iter()
            .flat_map(|(_, l)| l)
            .all(|p| !p.prompt.contains("---")));
    }

    /// eval/vague-prompts.txt: a hundred short, vague first requests, each of
    /// which the coach has questions for.
    #[test]
    fn the_coach_has_questions_for_every_vague_prompt() {
        let list = load(Some(Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/vague-prompts.txt"
        ))))
        .unwrap();
        assert_eq!(list.len(), 100);
        let missed: Vec<&str> = list
            .iter()
            .filter(|p| coach::suggest(&p.prompt, "en").is_none())
            .map(|p| p.prompt.as_str())
            .collect();
        assert!(
            missed.is_empty(),
            "no questions for {} prompts: {missed:?}",
            missed.len()
        );
    }
}

/// A system prompt by name (`compact`, `original`, `scholar`, `openui`,
/// `none`), the id of one of the person's own in the desktop's library, or a file.
pub fn system(name: &str) -> Result<System> {
    let text = match name {
        "compact" => prompt::compact_base().to_string(),
        "original" => prompt::original_base().to_string(),
        "scholar" => prompt::scholar_base().to_string(),
        "openui" => prompt::openui_base().to_string(),
        "none" => String::new(),
        id => {
            let lib = library();
            match lib.list().iter().find(|e| !e.builtin && e.id == id) {
                Some(e) => lib.text(&e.id).unwrap_or_default(),
                None => {
                    fs::read_to_string(id).with_context(|| format!("reading system prompt {id}"))?
                }
            }
        }
    };
    Ok(System {
        name: name.to_string(),
        text,
    })
}

/// The desktop's system prompt library (in `prompts/` next to `config.toml`).
fn library() -> Library {
    Library::at(crate::store::app_dir().join("prompts"))
}

/// A system prompt the terminal UI offers.
#[derive(Clone, Debug)]
pub struct SystemChoice {
    /// The library id, `none`, or the file's path.
    pub id: String,
    pub name: String,
    pub note: String,
    pub text: String,
}

/// The library's prompts as the desktop has them (a built-in one with the
/// person's changes, if any), then no system prompt at all, then `files`.
pub fn system_choices(files: &[String]) -> Vec<SystemChoice> {
    let lib = library();
    let mut out: Vec<SystemChoice> = lib
        .list()
        .into_iter()
        .map(|e| SystemChoice {
            text: lib.text(&e.id).unwrap_or_default(),
            note: match (e.builtin, e.edited) {
                (true, true) => "built-in, changed in the desktop".into(),
                (true, false) => "built-in".into(),
                _ => "your library".into(),
            },
            id: e.id,
            name: e.name,
        })
        .collect();
    out.push(SystemChoice {
        id: "none".into(),
        name: "No system prompt".into(),
        note: String::new(),
        text: String::new(),
    });
    for f in files {
        let (text, note) = match fs::read_to_string(f) {
            Ok(t) => (t, "file".to_string()),
            Err(e) => (String::new(), format!("file, cannot be read: {e}")),
        };
        out.push(SystemChoice {
            id: f.clone(),
            name: Path::new(f)
                .file_name()
                .map_or_else(|| f.clone(), |n| n.to_string_lossy().into_owned()),
            note,
            text,
        });
    }
    out
}
