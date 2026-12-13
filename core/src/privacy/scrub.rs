//! The safety net for text on its way to a model: the user's prompt, tool
//! results, error reports, an app's `tinker.ask`. Two things are replaced by
//! placeholders: every real value that already has one (so a name masked in a
//! query result is masked in a file read or an error message too), and
//! whatever the detectors recognise. Text coming back is turned into real
//! values again only where the user reads it.

use super::detect;
use super::tokens::{Tokens, MAX_TAG_LEN, TAG};
use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use serde_json::Value;

/// Known values shorter than this are not looked for: "Ana" or "12" would
/// match everywhere.
const MIN_KNOWN_LEN: usize = 4;

/// The automaton over the known values, rebuilt when the set grows.
#[derive(Default)]
pub struct Known {
    generation: u64,
    built: bool,
    matcher: Option<AhoCorasick>,
    tokens: Vec<String>,
}

impl Known {
    pub const fn new() -> Self {
        Self {
            generation: 0,
            built: false,
            matcher: None,
            tokens: Vec::new(),
        }
    }

    fn refresh(&mut self, tokens: &Tokens) {
        if self.built && self.generation == tokens.generation() {
            return;
        }
        let mut patterns = Vec::new();
        let mut placeholders = Vec::new();
        for (token, real) in tokens.pairs() {
            let text = match real {
                Value::String(s) => s.trim().to_string(),
                Value::Number(n) => n.to_string(),
                _ => continue,
            };
            // Short values and bare small numbers match far too much.
            let digits_only = text
                .chars()
                .all(|c| c.is_ascii_digit() || c == '.' || c == '-');
            if text.chars().count() < MIN_KNOWN_LEN || (digits_only && text.len() < 6) {
                continue;
            }
            patterns.push(text);
            placeholders.push(token.clone());
        }
        self.matcher = if patterns.is_empty() {
            None
        } else {
            AhoCorasickBuilder::new()
                .ascii_case_insensitive(true)
                .match_kind(MatchKind::LeftmostLongest)
                .build(&patterns)
                .ok()
        };
        self.tokens = placeholders;
        self.generation = tokens.generation();
        self.built = true;
    }
}

fn is_word_char(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric() || c == '_')
}

/// `text` with the personal data it carries replaced by placeholders.
pub fn scrub(text: &str, tokens: &mut Tokens, known: &mut Known) -> String {
    if text.is_empty() {
        return String::new();
    }
    // Placeholders already in the text stay as they are.
    let kept: Vec<(usize, usize)> = TAG.find_iter(text).map(|m| (m.start(), m.end())).collect();
    let inside_kept = |s: usize, e: usize| kept.iter().any(|&(a, b)| s < b && e > a);
    // (start, end, replacement)
    let mut spans: Vec<(usize, usize, String)> = Vec::new();
    known.refresh(tokens);
    if let Some(m) = &known.matcher {
        for hit in m.find_iter(text) {
            let (s, e) = (hit.start(), hit.end());
            let before = text[..s].chars().next_back();
            let after = text[e..].chars().next();
            if is_word_char(before) || is_word_char(after) || inside_kept(s, e) {
                continue;
            }
            spans.push((s, e, known.tokens[hit.pattern().as_usize()].clone()));
        }
    }
    for (s, e, category) in detect::find(text) {
        if inside_kept(s, e) {
            continue;
        }
        let token = tokens.token(category, &Value::String(text[s..e].to_string()));
        spans.push((s, e, token));
    }
    if spans.is_empty() {
        return text.to_string();
    }
    spans.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for (s, e, token) in spans {
        if s < cursor {
            continue;
        }
        out.push_str(&text[cursor..s]);
        out.push_str(&token);
        cursor = e;
    }
    out.push_str(&text[cursor..]);
    out
}

/// `text` with the placeholders made here turned back into real values.
pub fn reverse(text: &str, tokens: &Tokens) -> String {
    if !text.contains('[') {
        return text.to_string();
    }
    TAG.replace_all(text, |c: &regex::Captures| {
        let tag = &c[0];
        tokens.real_text(tag).unwrap_or_else(|| tag.to_string())
    })
    .into_owned()
}

/// Reverses a streamed text: the end of each piece that could be the start
/// of a placeholder is held back until the next piece shows what it is.
#[derive(Default)]
pub struct StreamReverser {
    held: String,
}

impl StreamReverser {
    /// The part of the text so far that can be shown, reversed.
    pub fn feed(&mut self, piece: &str, tokens: &Tokens) -> String {
        self.held.push_str(piece);
        let cut = match self.held.rfind('[') {
            // An open bracket near the end may still become a placeholder.
            Some(i) if !self.held[i..].contains(']') && self.held.len() - i < MAX_TAG_LEN => i,
            _ => self.held.len(),
        };
        let ready: String = self.held[..cut].to_string();
        self.held.drain(..cut);
        reverse(&ready, tokens)
    }

    /// What is still held back, at the end of the stream.
    pub fn flush(&mut self, tokens: &Tokens) -> String {
        let rest = std::mem::take(&mut self.held);
        reverse(&rest, tokens)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::privacy::classify::Category;
    use serde_json::json;

    #[test]
    fn known_values_and_detected_ones_are_replaced() {
        let mut t = Tokens::in_memory([5; 32]);
        let mut k = Known::default();
        let maria = t.token(Category::Name, &json!("Maria Pereira"));
        let text = "Error in row: maria pereira, maria.p@x.pt, NIF 123456789. Pereira alone stays.";
        let out = scrub(text, &mut t, &mut k);
        assert!(out.contains(&maria), "{out}");
        assert!(
            !out.contains("maria.p@x.pt") && out.contains("[email-"),
            "{out}"
        );
        assert!(!out.contains("123456789") && out.contains("[id-"), "{out}");
        assert!(out.contains("Pereira alone stays"));
        // Placeholders already there are not touched, and scrubbing twice changes nothing.
        assert_eq!(scrub(&out, &mut t, &mut k), out);
        // And back.
        let back = reverse(&out, &t);
        assert!(back.contains("Maria Pereira") && back.contains("maria.p@x.pt"));
    }

    #[test]
    fn known_values_match_whole_words_only() {
        let mut t = Tokens::in_memory([5; 32]);
        let mut k = Known::default();
        t.token(Category::Name, &json!("Rosa"));
        t.token(Category::Name, &json!("Ana"));
        assert_eq!(
            scrub("Rosalind and Ana", &mut t, &mut k),
            "Rosalind and Ana"
        );
        let out = scrub("Ask Rosa.", &mut t, &mut k);
        assert!(
            out.starts_with("Ask [name-") && out.ends_with("]."),
            "{out}"
        );
    }

    #[test]
    fn streams_are_reversed_across_pieces() {
        let mut t = Tokens::in_memory([5; 32]);
        let token = t.token(Category::Name, &json!("Maria Pereira"));
        let (a, b) = token.split_at(6);
        let mut r = StreamReverser::default();
        let mut shown = r.feed("Hello ", &t);
        shown += &r.feed(a, &t);
        shown += &r.feed(b, &t);
        shown += &r.feed(", welcome [back]", &t);
        shown += &r.flush(&t);
        assert_eq!(shown, "Hello Maria Pereira, welcome [back]");
    }
}
