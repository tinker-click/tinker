//! Approximate matching of a new request against saved apps, so "tic tac toe",
//! "tictactoe" and "tik tak toe please" all find "I want to play tic tac toe".

use std::collections::HashSet;

/// Words that say nothing about *which* app is wanted.
const STOPWORDS: &[&str] = &[
    "a",
    "an",
    "the",
    "and",
    "or",
    "of",
    "to",
    "for",
    "in",
    "on",
    "with",
    "by",
    "at",
    "from",
    "is",
    "it",
    "be",
    "me",
    "my",
    "i",
    "im",
    "id",
    "you",
    "we",
    "us",
    "please",
    "pls",
    "thanks",
    "can",
    "could",
    "would",
    "will",
    "want",
    "need",
    "like",
    "lets",
    "let",
    "make",
    "create",
    "build",
    "show",
    "give",
    "generate",
    "write",
    "do",
    "get",
    "use",
    "using",
    "play",
    "open",
    "app",
    "tool",
    "simple",
    "some",
    "something",
    "thing",
    "that",
    "this",
    "which",
    "what",
    "new",
    "small",
    "little",
    "quick",
    "one",
    "just",
    "again",
    "now",
];

/// Lowercased, meaningful, de-duplicated words.
pub fn tokens(s: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    s.split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 2 && !STOPWORDS.contains(&w.as_str()))
        .filter(|w| seen.insert(w.clone()))
        .collect()
}

fn levenshtein(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(ca != *cb))
                .min(prev[j + 1] + 1)
                .min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Same word, allowing plurals/prefixes ("timer"/"timers") and small typos.
fn word_match(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let short = a.chars().count().min(b.chars().count());
    if short >= 4 && (a.starts_with(b) || b.starts_with(a)) {
        return true;
    }
    let max_edits = match short {
        0..=2 => 0,
        3..=6 => 1,
        _ => 2,
    };
    max_edits > 0 && levenshtein(a, b) <= max_edits
}

/// Fraction of `a`'s words that appear (approximately) in `b`.
fn coverage(a: &[String], b: &[String]) -> f32 {
    if a.is_empty() {
        return 0.0;
    }
    let hits = a
        .iter()
        .filter(|x| b.iter().any(|y| word_match(x, y)))
        .count();
    hits as f32 / a.len() as f32
}

/// Dice coefficient over character trigrams; catches "tictactoe" vs "tic tac toe".
fn trigram_dice(a: &str, b: &str) -> f32 {
    let grams = |s: &str| -> HashSet<[char; 3]> {
        let c: Vec<char> = s.chars().collect();
        c.windows(3).map(|w| [w[0], w[1], w[2]]).collect()
    };
    let (ga, gb) = (grams(a), grams(b));
    if ga.is_empty() || gb.is_empty() {
        return 0.0;
    }
    2.0 * ga.intersection(&gb).count() as f32 / (ga.len() + gb.len()) as f32
}

/// 0..=1 similarity between a request and a piece of saved text.
pub fn similarity(query: &str, text: &str) -> f32 {
    let (q, t) = (tokens(query), tokens(text));
    if q.is_empty() || t.is_empty() {
        return 0.0;
    }
    let (cq, ct) = (coverage(&q, &t), coverage(&t, &q));
    let words = if cq + ct > 0.0 {
        2.0 * cq * ct / (cq + ct)
    } else {
        0.0
    };
    let chars = 0.9 * trigram_dice(&q.concat(), &t.concat());
    words.max(chars)
}

/// Every meaningful word of the request appears in `text` (approximately),
/// or the request is the same words run together ("tictactoe"). Used mid-
/// conversation to tell "tic tac toe" (a new request for a saved app) from
/// "tic tac toe with a bigger board" (a refinement of what is on screen).
pub fn covers(query: &str, text: &str) -> bool {
    let (q, t) = (tokens(query), tokens(text));
    if q.is_empty() || t.is_empty() {
        return false;
    }
    coverage(&q, &t) >= 1.0 || 0.9 * trigram_dice(&q.concat(), &t.concat()) >= 0.8
}

/// Best match of the request against an app's title, its original request,
/// and its whole request chain ("tic tac toe → bigger board").
pub fn app_score(query: &str, title: &str, prompt: &str) -> f32 {
    let first = prompt.split(" → ").next().unwrap_or(prompt);
    similarity(query, title)
        .max(similarity(query, first))
        .max(similarity(query, prompt))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rephrasings_match_strongly() {
        let saved = "I want to play tic tac toe";
        for q in [
            "tic tac toe please",
            "tic tac toe",
            "Tic-Tac-Toe!",
            "tictactoe",
            "tik tak toe",
        ] {
            let s = app_score(q, "Tic Tac Toe", saved);
            assert!(s >= 0.8, "{q}: {s}");
        }
    }

    #[test]
    fn variants_are_partial_and_unrelated_is_low() {
        let variant = app_score(
            "tic tac toe",
            "Tic Tac Toe vs AI",
            "tic tac toe against the computer with hard mode",
        );
        assert!((0.5..1.0).contains(&variant), "{variant}");
        assert!(app_score("pomodoro timer", "Tic Tac Toe", "tic tac toe") < 0.2);
        assert!(app_score("make me something", "Tic Tac Toe", "tic tac toe") < 0.2);
        // One word against a two-word title is a likely (not certain) match.
        assert!(app_score("timers", "Pomodoro timer", "focus timer") >= 0.5);
    }

    #[test]
    fn coverage_separates_new_requests_from_refinements() {
        assert!(covers("tic tac toe", "I want to play tic tac toe"));
        assert!(covers("play tic tac toe please", "Tic Tac Toe"));
        assert!(covers("tictactoe", "Tic Tac Toe"));
        assert!(!covers("tic tac toe with a bigger board", "Tic Tac Toe"));
        assert!(!covers("make it bigger", "Tic Tac Toe"));
        assert!(!covers("add a reset button", "I want to play tic tac toe"));
    }

    #[test]
    fn edit_distance() {
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert!(word_match("tik", "tic"));
        assert!(!word_match("to", "do"));
    }
}
