//! A guide (a system prompt of the library) is general instructions plus
//! sections that are only for some tools or some screens. The guide sent with
//! a request is built from it on the fly.
//!
//! A section is a heading and what follows it, up to the next heading of the
//! same or a higher level. A comment line right under the heading marks it:
//!
//! ```text
//! ## Email (`email`)
//! <!-- tools: email_* -->
//! ```
//!
//! - `tools`: the section is kept only while at least one of these tools is
//!   offered (a trailing `*` matches a prefix).
//! - `mode: auto`: the section is only for the automatic prompt mode, where
//!   the prompt clarifier composes the prompt (`compose`); the manual mode
//!   (`whole`) leaves it out, so it sends what it sent before such sections
//!   existed.
//! - `screen: windows`: the section is kept only while more than one window
//!   is on screen, in both modes.
//!
//! A section without a comment follows the section it is in, and the text
//! before the first heading is always kept. The comments never reach the model.
//! Prompts saved before may still hold `when: …` words (the former matching
//! patterns): they are read as a comment and ignored.
//!
//! The guide is picked part by part (`whole_parts`): a prompt of the library
//! is a list of parts (see `blocks`), and each part is kept or left out whole,
//! by the comment under the heading it starts with. A part without a heading
//! follows the part before it. A guide that is only text (`whole`) is picked
//! the same way, each section a part.

/// What a section's comment says.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Marker {
    pub tools: Vec<String>,
    /// `mode: auto`: only the automatic prompt mode sends it.
    pub auto_only: bool,
    /// `screen: windows`: only while more than one window is on screen.
    pub windows: bool,
}

/// One heading of a guide, as the prompt editor can list it.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub level: usize,
    pub title: String,
    pub marker: Option<Marker>,
    /// The characters of its own text: the heading and what follows it up to
    /// the next heading, without the comment.
    pub chars: usize,
}

impl Marker {
    /// The comment line for this marker, or none when it says nothing (the
    /// section is then sent with every request).
    pub fn to_line(&self) -> Option<String> {
        let mut parts = Vec::new();
        if self.auto_only {
            parts.push("mode: auto".to_string());
        }
        if self.windows {
            parts.push("screen: windows".to_string());
        }
        if !self.tools.is_empty() {
            parts.push(format!("tools: {}", self.tools.join(", ")));
        }
        (!parts.is_empty()).then(|| format!("<!-- {} -->", parts.join("; ")))
    }
}

/// The comment of a marked section, or none for any other line.
pub fn marker(line: &str) -> Option<Marker> {
    let inner = line
        .trim()
        .strip_prefix("<!--")?
        .strip_suffix("-->")?
        .trim();
    let mut m = Marker::default();
    let mut any = false;
    for part in inner.split(';') {
        let Some((key, list)) = part.split_once(':') else {
            continue;
        };
        let list = list
            .split(',')
            .map(|w| w.trim().to_string())
            .filter(|w| !w.is_empty());
        match key.trim() {
            "tools" => m.tools.extend(list),
            "mode" => m.auto_only |= list.into_iter().any(|v| v == "auto"),
            "screen" => m.windows |= list.into_iter().any(|v| v == "windows"),
            // The former matching patterns: still a marker comment, so it is
            // never sent, but it decides nothing.
            "when" => {}
            _ => continue,
        }
        any = true;
    }
    any.then_some(m)
}

/// `## Title` → (2, "Title"), outside code blocks only (the caller tracks them).
pub(crate) fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.chars().take_while(|c| *c == '#').count();
    let rest = &line[level..];
    (level > 0 && level <= 6 && (rest.is_empty() || rest.starts_with(' ')))
        .then(|| (level, rest.trim()))
}

/// The guide's headings with their markers.
pub fn sections(guide: &str) -> Vec<Section> {
    let mut out = Vec::new();
    let mut fenced = false;
    let mut lines = guide.lines().peekable();
    while let Some(line) = lines.next() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if let Some((level, title)) = heading(line).filter(|_| !fenced) {
            let marker = lines.peek().and_then(|l| marker(l));
            out.push(Section {
                level,
                title: title.to_string(),
                marker,
                chars: 0,
            });
        }
        if let Some(s) = out.last_mut() {
            if fenced || marker(line).is_none() {
                s.chars += line.chars().count() + 1;
            }
        }
    }
    out
}

fn matches(pattern: &str, tool: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => tool.starts_with(prefix),
        None => tool == pattern,
    }
}

impl Marker {
    /// The section is about this tool.
    pub fn covers(&self, tool: &str) -> bool {
        self.tools.iter().any(|p| matches(p, tool))
    }
}

/// The marked sections of `guide` that `built` left out.
pub fn left_out(guide: &str, built: &Built) -> Vec<Section> {
    left_out_parts(&split(guide), built)
}

/// The marked parts that `built` left out.
pub fn left_out_parts(parts: &[&str], built: &Built) -> Vec<Section> {
    parts
        .iter()
        .filter_map(|p| head(p))
        .filter(|s| s.marker.is_some() && !built.sections.contains(&s.title))
        .collect()
}

/// The sections that were left out although the model called one of their
/// tools: the request needed them and the prompt missed it. Each title once,
/// in the guide's order.
pub fn misses(left_out: &[Section], called: &[String]) -> Vec<String> {
    left_out
        .iter()
        .filter(|s| {
            s.marker
                .as_ref()
                .is_some_and(|m| called.iter().any(|t| m.covers(t)))
        })
        .map(|s| s.title.clone())
        .collect()
}

/// A guide cut down for one request.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Built {
    pub text: String,
    /// The titles of the sections it kept that were decided on their own:
    /// the marked ones (the general part is always there), and in the
    /// automatic mode every part the prompt clarifier was asked about.
    pub sections: Vec<String>,
}

/// The whole guide without the comments: what the manual prompt mode sends.
/// Every section but those marked `mode: auto` and, unless `windows` (more
/// than one window on screen), those marked `screen: windows`.
pub fn whole(guide: &str, windows: bool) -> Built {
    whole_parts(&split(guide), windows)
}

/// Every part but those marked `mode: auto` and those the screen is not as
/// they need it, joined, without the comments.
pub fn whole_parts(parts: &[&str], windows: bool) -> Built {
    pick(parts, |m| !m.auto_only && (!m.windows || windows))
}

/// As `whole_parts`, but also leaving out the sections about tools none of
/// which is `offered`: the manual prompt mode once the prompt clarifier has
/// ruled out some tools (`clarify::pick_tools`).
pub fn whole_parts_offered(parts: &[&str], offered: &[&str], windows: bool) -> Built {
    pick(parts, |m| {
        !m.auto_only
            && (!m.windows || windows)
            && (m.tools.is_empty() || offered.iter().any(|t| m.covers(t)))
    })
}

/// A text guide as parts: one per section (a heading and its text up to the
/// next heading), and the text before the first heading.
pub(crate) fn split(guide: &str) -> Vec<&str> {
    let mut starts = vec![0];
    let mut fenced = false;
    let mut at = 0;
    for line in guide.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        } else if !fenced && at > 0 && heading(line.trim_end_matches(['\n', '\r'])).is_some() {
            starts.push(at);
        }
        at += line.len();
    }
    starts.push(guide.len());
    starts
        .windows(2)
        .map(|w| &guide[w[0]..w[1]])
        .filter(|p| !p.is_empty())
        .collect()
}

/// The section a part starts with: its heading and marker, and the characters
/// of its text without the marker. None for a part that starts without a heading.
pub(crate) fn head(part: &str) -> Option<Section> {
    let mut lines = part.lines();
    let (level, title) = heading(lines.next()?)?;
    let marker = lines.next().and_then(marker);
    Some(Section {
        level,
        title: title.to_string(),
        marker,
        chars: without_comments(part).chars().count(),
    })
}

/// A part without its marker comments (outside code blocks).
pub(crate) fn without_comments(part: &str) -> String {
    let mut out = String::with_capacity(part.len());
    let mut fenced = false;
    for line in part.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        } else if !fenced && marker(line).is_some() {
            continue;
        }
        out.push_str(line);
    }
    out
}

/// The parts `keep` accepts the markers of. A marked part is decided by its
/// marker; an unmarked one follows the part it is in (the last one before it
/// with a higher heading), and one without a heading the part before it.
fn pick(parts: &[&str], keep: impl Fn(&Marker) -> bool) -> Built {
    let mut out = String::new();
    let mut kept = Vec::new();
    // The levels of the open sections and whether each is kept.
    let mut open: Vec<(usize, bool)> = Vec::new();
    let mut last = true;
    for part in parts {
        let keep = match head(part) {
            Some(s) => {
                while open.last().is_some_and(|(l, _)| *l >= s.level) {
                    open.pop();
                }
                let k = match &s.marker {
                    Some(m) => {
                        let k = keep(m);
                        if k {
                            kept.push(s.title);
                        }
                        k
                    }
                    None => open.last().map_or(true, |(_, k)| *k),
                };
                open.push((s.level, k));
                k
            }
            None => last,
        };
        last = keep;
        if keep {
            out.push_str(&without_comments(part));
        }
    }
    Built {
        text: out,
        sections: kept,
    }
}

/// The parts `keep` accepts, each part with a heading decided on its own
/// (`keep` gets its index and section) but only within a part that is kept
/// (the last one before it with a higher heading); a part without a heading
/// follows the part before it. What the automatic prompt mode sends once the
/// prompt clarifier has said which parts a request needs (`compose`).
#[cfg(any(feature = "llm", test))]
pub(crate) fn pick_each(parts: &[&str], keep: impl Fn(usize, &Section) -> bool) -> Built {
    let mut out = String::new();
    let mut kept = Vec::new();
    let mut open: Vec<(usize, bool)> = Vec::new();
    let mut last = true;
    for (i, part) in parts.iter().enumerate() {
        let k = match head(part) {
            Some(s) => {
                while open.last().is_some_and(|(l, _)| *l >= s.level) {
                    open.pop();
                }
                let k = open.last().map_or(true, |(_, k)| *k) && keep(i, &s);
                open.push((s.level, k));
                if k {
                    kept.push(s.title);
                }
                k
            }
            None => last,
        };
        last = k;
        if k {
            out.push_str(&without_comments(part));
        }
    }
    Built {
        text: out,
        sections: kept,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::{compact_base, openui_base, original_base, scholar_base};

    const GUIDE: &str = "Intro.\n\n# General\nAlways.\n\n# Email\n<!-- tools: email_* -->\nEmail rules.\n\n## Reading\nNested.\n\n## Sending\n<!-- tools: email_send -->\nSend rules.\n\n# Slides\n<!-- mode: auto -->\n```js\n# not a heading\n```\nDeck.\n";

    #[test]
    fn reads_markers() {
        assert_eq!(
            marker("<!-- tools: a, b_* ; screen: windows -->"),
            Some(Marker {
                tools: vec!["a".into(), "b_*".into()],
                auto_only: false,
                windows: true,
            })
        );
        let m = marker("<!-- mode: auto; tools: deck -->").unwrap();
        assert!(m.auto_only && m.tools == ["deck"]);
        assert_eq!(m.to_line().unwrap(), "<!-- mode: auto; tools: deck -->");
        assert_eq!(marker("<!-- just a comment -->"), None);
        assert_eq!(marker("tools: a"), None);
        let s = sections(GUIDE);
        assert_eq!(
            s.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(),
            ["General", "Email", "Reading", "Sending", "Slides"]
        );
        assert!(s[0].marker.is_none() && s[3].marker.is_some());
    }

    #[test]
    fn old_matching_patterns_are_never_sent_and_decide_nothing() {
        let m = marker("<!-- tools: email_*; when: mail, inbox -->").unwrap();
        assert_eq!(m.tools, ["email_*"]);
        assert_eq!(m.to_line().unwrap(), "<!-- tools: email_* -->");
        let m = marker("<!-- when: slide, deck -->").unwrap();
        assert_eq!(m, Marker::default());
        let parts = ["Intro.\n", "# Slides\n<!-- when: slide -->\nDeck.\n"];
        let all = whole_parts(&parts, false);
        assert_eq!(all.text, "Intro.\n# Slides\nDeck.\n");
    }

    #[test]
    fn a_windows_section_only_with_more_than_one_window() {
        let m = marker("<!-- screen: windows -->").unwrap();
        assert!(m.windows && m.tools.is_empty());
        assert_eq!(m.to_line().unwrap(), "<!-- screen: windows -->");
        let parts = [
            "Intro.\n",
            "# Windows\n<!-- screen: windows -->\nSeveral.\n",
        ];
        for windows in [false, true] {
            assert_eq!(
                whole_parts(&parts, windows).text.contains("Several."),
                windows
            );
        }
        for guide in [compact_base(), scholar_base(), openui_base()] {
            let title = "More than one window".to_string();
            assert!(!whole(guide, false).sections.contains(&title));
            assert!(whole(guide, true).sections.contains(&title));
        }
    }

    #[test]
    fn built_in_guides_are_marked() {
        for guide in [
            original_base(),
            compact_base(),
            scholar_base(),
            openui_base(),
        ] {
            let marked = sections(guide)
                .iter()
                .filter(|s| s.marker.is_some())
                .count();
            assert!(marked >= 8, "{marked} marked sections");
            assert!(!guide.contains("when:"), "no matching patterns left");
            let all = whole_parts_offered(&split(guide), &["render_ui"], false).text;
            assert!(all.contains("# How to respond") && !all.contains("<!--"));
            assert!(!all.contains("email_send") && !all.contains("PptxGenJS"));
        }
    }

    #[test]
    fn built_in_prompts_pick_the_same_by_parts_as_by_text() {
        for r in crate::blocks::recipes() {
            let parts: Vec<&str> = r
                .blocks
                .iter()
                .filter_map(|b| crate::blocks::block(b))
                .collect();
            let text = crate::blocks::builtin(&r.id).unwrap();
            for windows in [false, true] {
                assert_eq!(
                    whole_parts(&parts, windows),
                    whole(text, windows),
                    "{}",
                    r.id
                );
            }
            let built = whole_parts_offered(&parts, &["render_ui", "render_openui"], false);
            assert_eq!(
                left_out_parts(&parts, &built),
                left_out(text, &built),
                "{}",
                r.id
            );
        }
    }

    #[test]
    fn a_part_is_kept_or_left_out_whole() {
        let parts = [
            "Intro.\n",
            "# Email\n<!-- tools: email_* -->\nRules.\n\n## Inside\n<!-- tools: email_* -->\nKept with Email.\n",
            "Text without a heading follows Email.\n",
            "## Mine\nUnmarked: follows the part it is in.\n",
            "# Always\nSent.\n",
        ];
        let out = whole_parts_offered(&parts, &["email_list"], false).text;
        assert!(
            out.contains("Kept with Email.")
                && out.contains("follows Email")
                && out.contains("Unmarked")
        );
        assert!(!out.contains("<!--"));
        let out = whole_parts_offered(&parts, &["render_ui"], false);
        assert_eq!(out.text, "Intro.\n# Always\nSent.\n");
        assert!(out.sections.is_empty());
    }

    #[test]
    fn each_part_can_be_decided_on_its_own() {
        let parts = [
            "Intro.\n",
            "# Email\nRules.\n",
            "## Sending\nNested.\n",
            "Follows Sending.\n",
            "# Games\nPlay.\n",
            "## Scores\nHigh.\n",
        ];
        // Email out takes Sending with it; Scores is kept only within Games.
        let built = pick_each(&parts, |_, s| s.title != "Email");
        assert_eq!(built.text, "Intro.\n# Games\nPlay.\n## Scores\nHigh.\n");
        assert_eq!(built.sections, ["Games", "Scores"]);
        let built = pick_each(&parts, |i, _| i != 5);
        assert!(built.text.contains("Follows Sending.") && !built.text.contains("High."));
    }

    #[test]
    fn sections_know_their_size() {
        let s = sections(GUIDE);
        let slides = s.iter().find(|s| s.title == "Slides").unwrap();
        // "# Slides\n```js\n# not a heading\n```\nDeck.\n" without the comment line.
        assert_eq!(
            slides.chars,
            "# Slides\n```js\n# not a heading\n```\nDeck.\n".len()
        );
        assert_eq!(s[0].chars, "# General\nAlways.\n\n".len());
    }

    #[test]
    fn the_whole_guide_keeps_every_section_but_not_the_comments() {
        let all = whole(GUIDE, false);
        assert_eq!(all.sections, ["Email", "Sending"]);
        assert!(!all.text.contains("<!--") && !all.text.contains("Deck."));
        assert!(all.text.contains("Send rules."));
        // A guide without comments is sent as it is.
        assert_eq!(whole("# A\nText.\n", false).text, "# A\nText.\n");
    }

    #[test]
    fn a_tool_called_without_its_section_is_a_miss() {
        let built = whole_parts_offered(&split(GUIDE), &["render_ui"], false);
        let out = left_out(GUIDE, &built);
        assert_eq!(
            out.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(),
            ["Email", "Sending", "Slides"]
        );
        let called = ["render_ui", "email_list", "email_send"].map(String::from);
        assert_eq!(misses(&out, &called), ["Email", "Sending"]);
        // Slides has no tools, so it is never a miss; nothing called, nothing missed.
        assert!(misses(&out, &["render_ui".to_string()]).is_empty());
    }

    #[test]
    fn the_manual_mode_sends_no_domain_sections() {
        for guide in [
            original_base(),
            compact_base(),
            scholar_base(),
            openui_base(),
        ] {
            let manual = whole(guide, false);
            for s in [
                "Games",
                "Charts and dashboards",
                "Calculators and converters",
                "Music and audio",
                "Web, news and video",
            ] {
                assert!(
                    !manual.sections.contains(&s.to_string())
                        && !manual.text.contains(&format!("## {s}\n")),
                    "{s}"
                );
            }
            for s in [
                "Separate windows",
                "Presentations",
                "Fixing reported errors",
                "Themes",
            ] {
                assert!(manual.text.contains(s), "{s}");
            }
            // Every request learns tk.synth exists, music section or not.
            assert!(manual.text.contains("`tk.synth`"));
        }
    }
}
