//! The privacy log: what was sent to a model elsewhere while privacy was on,
//! for the person to check (`/privacy-log`). Each entry keeps the text exactly
//! as it was sent, sealed like the placeholders, and a count of what it hid.
//! It lives in `privacy.sqlite` on this computer, for `KEEP_DAYS` days.

use super::tokens::Tokens;
use regex::Regex;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// How long entries are kept.
pub const KEEP_DAYS: i64 = 30;
/// The most entries kept, oldest dropped first.
const KEEP_ENTRIES: i64 = 5000;
/// The most text kept of one entry.
const MAX_TEXT: usize = 200_000;

/// A placeholder, or the mark of a withheld value.
static MARK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[[a-z]{2,8}-[0-9a-f]{8,16}\]|\[withheld\]").expect("a valid pattern")
});

pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS log (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    task INTEGER NOT NULL,
    kind TEXT NOT NULL,
    source TEXT NOT NULL,
    model TEXT NOT NULL,
    counts TEXT NOT NULL,
    sent TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS log_at ON log (at);";

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// What a text hid: placeholders by kind, withheld values, and the rows and
/// groups a private-mode result left out.
pub fn counts(text: &str) -> BTreeMap<String, u64> {
    let mut out: BTreeMap<String, u64> = BTreeMap::new();
    for m in MARK.find_iter(text) {
        let s = m.as_str();
        let kind = if s == "[withheld]" {
            "withheld"
        } else {
            s[1..].split('-').next().unwrap_or("value")
        };
        *out.entry(kind.to_string()).or_default() += 1;
    }
    if let Ok(v) = serde_json::from_str::<Value>(text) {
        for key in ["rows_withheld", "groups_withheld"] {
            if let Some(n) = v[key].as_u64().filter(|n| *n > 0) {
                out.insert(key.to_string(), n);
            }
        }
    }
    out
}

/// Drop what is past keeping.
pub fn prune(conn: &Connection) -> Result<(), String> {
    conn.execute(
        "DELETE FROM log WHERE at < ?1",
        [now() - KEEP_DAYS * 86_400],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM log WHERE id <= (SELECT id FROM log ORDER BY id DESC LIMIT 1 OFFSET ?1)",
        [KEEP_ENTRIES],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// One thing sent.
pub struct Sent<'a> {
    pub task: u64,
    /// `request` (the person's prompt), `tool` (a tool result), `app` (an app's `tinker.ask`),
    /// `clarifier` (a question to the prompt clarifier), or `chat`, `name`, `explain`.
    pub kind: &'a str,
    /// The tool's name, for a tool result.
    pub source: &'a str,
    /// `provider/model`.
    pub model: &'a str,
    pub text: &'a str,
}

pub fn insert(tokens: &Tokens, sent: &Sent) -> Result<(), String> {
    let Some(conn) = tokens.db() else {
        return Ok(());
    };
    let mut text = sent.text;
    let cut;
    if text.len() > MAX_TEXT {
        let mut end = MAX_TEXT;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        cut = format!("{}\n…", &text[..end]);
        text = &cut;
    }
    let counts = json!(counts(sent.text)).to_string();
    let sealed = tokens.seal("privacy/log", text)?;
    conn.execute(
        "INSERT INTO log (at, task, kind, source, model, counts, sent) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![now(), sent.task as i64, sent.kind, sent.source, sent.model, counts, sealed],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn row_json(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    let counts: String = r.get(6)?;
    Ok(json!({
        "id": r.get::<_, i64>(0)?,
        "at": r.get::<_, i64>(1)?,
        "task": r.get::<_, i64>(2)?,
        "kind": r.get::<_, String>(3)?,
        "source": r.get::<_, String>(4)?,
        "model": r.get::<_, String>(5)?,
        "counts": serde_json::from_str::<Value>(&counts).unwrap_or(json!({})),
    }))
}

/// The most of a prompt shown in the list.
const PROMPT_CHARS: usize = 160;

/// The first line of a request's text, cut short: the prompt as it was sent
/// (the context the app adds goes after it).
fn prompt_line(text: &str) -> String {
    let line = text.trim_start().lines().next().unwrap_or("").trim();
    match line.char_indices().nth(PROMPT_CHARS) {
        Some((at, _)) => format!("{}…", line[..at].trim_end()),
        None => line.to_string(),
    }
}

/// The newest entries first, without their text. Each has the `prompt` of the
/// request it came from, as sent (the latest request of its task before it),
/// when there is one.
pub fn list(tokens: &Tokens, limit: usize) -> Result<Vec<Value>, String> {
    let Some(conn) = tokens.db() else {
        return Ok(Vec::new());
    };
    let mut stmt = conn
        .prepare(
            "SELECT id, at, task, kind, source, model, counts FROM log ORDER BY id DESC LIMIT ?1",
        )
        .map_err(|e| e.to_string())?;
    let mut entries: Vec<Value> = stmt
        .query_map([limit as i64], row_json)
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    let mut request = conn
        .prepare(
            "SELECT id, sent FROM log WHERE kind = 'request' AND task = ?1 AND id <= ?2 ORDER BY id DESC LIMIT 1",
        )
        .map_err(|e| e.to_string())?;
    // A request's prompt, opened once for all the entries of its turn.
    let mut prompts: BTreeMap<i64, Option<String>> = BTreeMap::new();
    for e in &mut entries {
        let task = e["task"].as_i64().unwrap_or(0);
        if task == 0 {
            continue; // not tied to a request (the clarifier's questions)
        }
        let id = e["id"].as_i64().unwrap_or(0);
        let Some((rid, sealed)) = request
            .query_row(params![task, id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .optional()
            .map_err(|e| e.to_string())?
        else {
            continue;
        };
        let prompt = prompts.entry(rid).or_insert_with(|| {
            tokens
                .unseal("privacy/log", &sealed)
                .ok()
                .map(|t| prompt_line(&t))
                .filter(|p| !p.is_empty())
        });
        if let Some(p) = prompt {
            e["prompt"] = json!(p);
        }
    }
    Ok(entries)
}

/// The ids of the newest `limit` entries whose text has `query` in it, ignoring
/// case: as it was sent, or as the real value behind one of its placeholders
/// (so a person's name finds what was sent about them).
pub fn search(tokens: &Tokens, query: &str, limit: usize) -> Result<Vec<i64>, String> {
    let q = query.trim().to_lowercase();
    let Some(conn) = tokens.db().filter(|_| !q.is_empty()) else {
        return Ok(Vec::new());
    };
    let mut stmt = conn
        .prepare("SELECT id, sent FROM log ORDER BY id DESC LIMIT ?1")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([limit as i64], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let mut found = Vec::new();
    for (id, sealed) in rows {
        // An entry that can't be opened is left out, not an error for the rest.
        let Ok(text) = tokens.unseal("privacy/log", &sealed) else {
            continue;
        };
        let hit = text.to_lowercase().contains(&q)
            || MARK.find_iter(&text).any(|m| {
                tokens
                    .real_text(m.as_str())
                    .is_some_and(|r| r.to_lowercase().contains(&q))
            });
        if hit {
            found.push(id);
        }
    }
    Ok(found)
}

/// The text of an entry in parts, placeholders apart: `{text}` for plain text,
/// `{text, kind, placeholder, real}` for a placeholder, with the real value
/// as `text` when `reveal` is asked and it is known here.
pub fn parts(text: &str, tokens: &Tokens, reveal: bool) -> Vec<Value> {
    let mut out = Vec::new();
    let mut cursor = 0;
    for m in MARK.find_iter(text) {
        if m.start() > cursor {
            out.push(json!({ "text": &text[cursor..m.start()] }));
        }
        let mark = m.as_str();
        if mark == "[withheld]" {
            out.push(json!({ "text": mark, "kind": "withheld" }));
        } else {
            let kind = mark[1..].split('-').next().unwrap_or("value");
            let real = reveal.then(|| tokens.real_text(mark)).flatten();
            out.push(json!({
                "text": real.as_deref().unwrap_or(mark),
                "kind": kind,
                "placeholder": mark,
                "real": real.is_some(),
            }));
        }
        cursor = m.end();
    }
    if cursor < text.len() {
        out.push(json!({ "text": &text[cursor..] }));
    }
    out
}

/// One run of an entry's text as the phones show it (the desktop does the same in
/// `ui/js/commands/privacy-log.js`): its look and whether the search found it.
/// `style` is `plain`, JSON's `key`, `string`, `number`, `literal` or `punct`,
/// or for a placeholder `placeholder`, `real` (its real value shown) or `withheld`.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Span {
    pub text: String,
    pub style: &'static str,
    pub hit: bool,
    /// For a placeholder, what was sent (`[name-1a2b3c4d]`, `[withheld]`), so its places can be marked; empty elsewhere.
    pub mark: String,
}

/// One placeholder of an entry, once (the desktop's `replacements`): what was sent, its real value when shown and
/// known here, and how many times it appears.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Replacement {
    pub mark: String,
    pub real: Option<String>,
    pub withheld: bool,
    pub count: u32,
}

/// Each placeholder in an entry's `parts` once, the most frequent first (ties in the order they first appear).
pub fn replacements(parts: &[Value]) -> Vec<Replacement> {
    let mut rows: Vec<Replacement> = Vec::new();
    for p in parts.iter().filter(|p| p.get("kind").is_some()) {
        let mark = p["placeholder"].as_str().unwrap_or("[withheld]");
        match rows.iter_mut().find(|r| r.mark == mark) {
            Some(r) => r.count += 1,
            None => rows.push(Replacement {
                mark: mark.to_string(),
                real: (p["real"] == true).then(|| p["text"].as_str().unwrap_or("").to_string()),
                withheld: p.get("placeholder").is_none(),
                count: 1,
            }),
        }
    }
    rows.sort_by(|a, b| b.count.cmp(&a.count));
    rows
}

/// The length of the number or `true`/`false`/`null` at the start of `t`, or 0.
fn literal_len(t: &[char]) -> usize {
    for w in ["true", "false", "null"] {
        if t.len() >= w.len() && t[..w.len()].iter().copied().eq(w.chars()) {
            return w.len();
        }
    }
    let mut i = usize::from(t.first() == Some(&'-'));
    if !t.get(i).is_some_and(char::is_ascii_digit) {
        return 0;
    }
    i += 1;
    while t
        .get(i)
        .is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
    {
        i += 1;
    }
    i
}

/// Color the JSON in `t` from `at` (a `{` or `[`) to its matching close, or the
/// end; where it stopped.
fn lex_json(t: &[char], at: usize, cls: &mut [&'static str]) -> usize {
    let (mut i, mut depth) = (at, 0i32);
    while i < t.len() {
        match t[i] {
            '"' => {
                let mut j = i + 1;
                while j < t.len() && t[j] != '"' {
                    j += if t[j] == '\\' { 2 } else { 1 };
                }
                let j = (j + 1).min(t.len());
                let mut k = j;
                while k < t.len() && t[k].is_whitespace() {
                    k += 1;
                }
                cls[i..j].fill(if t.get(k) == Some(&':') {
                    "key"
                } else {
                    "string"
                });
                i = j;
            }
            '{' | '[' => {
                depth += 1;
                cls[i] = "punct";
                i += 1;
            }
            '}' | ']' => {
                cls[i] = "punct";
                i += 1;
                depth -= 1;
                if depth <= 0 {
                    return i;
                }
            }
            ',' | ':' => {
                cls[i] = "punct";
                i += 1;
            }
            c => {
                let after_word = i > 0 && (t[i - 1].is_alphanumeric() || t[i - 1] == '_');
                let n = if after_word { 0 } else { literal_len(&t[i..]) };
                if n > 0 {
                    let style = if c.is_ascii_lowercase() {
                        "literal"
                    } else {
                        "number"
                    };
                    cls[i..i + n].fill(style);
                    i += n;
                } else {
                    i += 1;
                }
            }
        }
    }
    i
}

/// Whether what follows a `{` or `[` looks like JSON.
fn opens_json(rest: &[char]) -> bool {
    let rest: Vec<char> = rest
        .iter()
        .copied()
        .skip_while(|c| c.is_whitespace())
        .take(5)
        .collect();
    match rest.first() {
        Some('"' | '{' | '[' | ']' | '}' | '-') => true,
        Some(c) if c.is_ascii_digit() => true,
        _ => literal_len(&rest) > 0,
    }
}

/// The JSON look of each character of `t` (`plain` elsewhere): JSON starts with
/// `{` or `[` at the start of a line and its close ends a line (or the text, cut
/// short), so prose such as "[1] Sales chart" stays plain.
fn json_classes(t: &[char]) -> Vec<&'static str> {
    let mut cls = vec!["plain"; t.len()];
    let mut line = 0;
    while line < t.len() {
        let mut at = line;
        while at < t.len() && matches!(t[at], ' ' | '\t') {
            at += 1;
        }
        let mut next = at;
        if at < t.len() && matches!(t[at], '{' | '[') && opens_json(&t[at + 1..]) {
            let end = lex_json(t, at, &mut cls);
            let mut k = end;
            while k < t.len() && matches!(t[k], ' ' | '\t' | '\r') {
                k += 1;
            }
            if k < t.len() && t[k] != '\n' {
                cls[at..end].fill("plain");
            }
            next = end.max(at + 1);
        }
        match t[next.min(t.len())..].iter().position(|c| *c == '\n') {
            Some(n) => line = next + n + 1,
            None => break,
        }
    }
    cls
}

/// Each character lower-cased one for one, so places line up with the text.
fn lowered(t: &[char]) -> Vec<char> {
    t.iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect()
}

/// Where `query` is in `t`, ignoring case, as a flag for each character.
fn hit_flags(t: &[char], query: &str) -> Vec<bool> {
    let mut flags = vec![false; t.len()];
    let q = lowered(&query.trim().chars().collect::<Vec<_>>());
    if q.is_empty() || q.len() > t.len() {
        return flags;
    }
    let low = lowered(t);
    let mut i = 0;
    while i + q.len() <= low.len() {
        if low[i..i + q.len()] == q[..] {
            flags[i..i + q.len()].fill(true);
            i += q.len();
        } else {
            i += 1;
        }
    }
    flags
}

/// An entry's `parts` (from `parts`) as runs to show: JSON colored, the
/// placeholders apart, and what `query` matches (ignoring case) marked. The
/// placeholders are left out of the JSON reading (a real value may have quotes
/// in it): they are always values.
pub fn spans(parts: &[Value], query: &str) -> Vec<Span> {
    let texts: Vec<Vec<char>> = parts
        .iter()
        .map(|p| p["text"].as_str().unwrap_or("").chars().collect())
        .collect();
    let is_mark = |p: &Value| p.get("kind").is_some();
    let masked: Vec<char> = parts
        .iter()
        .zip(&texts)
        .flat_map(|(p, t)| {
            if is_mark(p) {
                vec!['x'; t.len()]
            } else {
                t.clone()
            }
        })
        .collect();
    let cls = json_classes(&masked);
    let hits = hit_flags(&texts.concat(), query);
    let mut out = Vec::new();
    let mut off = 0;
    for (p, t) in parts.iter().zip(&texts) {
        let end = off + t.len();
        if is_mark(p) {
            let style = if p["kind"] == "withheld" {
                "withheld"
            } else if p["real"] == true {
                "real"
            } else {
                "placeholder"
            };
            out.push(Span {
                text: t.iter().collect(),
                style,
                hit: hits[off..end].contains(&true),
                mark: p["placeholder"].as_str().unwrap_or("[withheld]").to_string(),
            });
        } else {
            let mut i = off;
            while i < end {
                let mut j = i + 1;
                while j < end && cls[j] == cls[i] && hits[j] == hits[i] {
                    j += 1;
                }
                out.push(Span {
                    text: t[i - off..j - off].iter().collect(),
                    style: cls[i],
                    hit: hits[i],
                    mark: String::new(),
                });
                i = j;
            }
        }
        off = end;
    }
    out
}

/// One entry with its text in parts.
pub fn get(tokens: &Tokens, id: i64, reveal: bool) -> Result<Option<Value>, String> {
    let Some(conn) = tokens.db() else {
        return Ok(None);
    };
    let found = conn
        .query_row(
            "SELECT id, at, task, kind, source, model, counts, sent FROM log WHERE id = ?1",
            [id],
            |r| Ok((row_json(r)?, r.get::<_, String>(7)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((mut entry, sealed)) = found else {
        return Ok(None);
    };
    let text = tokens.unseal("privacy/log", &sealed)?;
    entry["parts"] = json!(parts(&indent_json(&text), tokens, reveal));
    Ok(Some(entry))
}

/// A JSON text laid out on lines for reading, its keys and values left as
/// they were sent (re-serializing would sort the keys). Other text as it is.
fn indent_json(text: &str) -> String {
    let trimmed = text.trim_start();
    if !(trimmed.starts_with('{') || trimmed.starts_with('['))
        || serde_json::from_str::<serde::de::IgnoredAny>(text).is_err()
    {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() * 5 / 4);
    let mut depth = 0usize;
    let (mut in_string, mut escaped) = (false, false);
    let mut chars = text.chars().peekable();
    let newline = |out: &mut String, depth: usize| {
        out.push('\n');
        out.push_str(&"  ".repeat(depth));
    };
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => in_string = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '{' | '[' => {
                out.push(c);
                // `{}` and `[]` stay on one line.
                if matches!(chars.peek(), Some('}' | ']')) {
                    out.push(chars.next().unwrap());
                } else {
                    depth += 1;
                    newline(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    out
}

pub fn clear(tokens: &Tokens) -> Result<(), String> {
    if let Some(conn) = tokens.db() {
        conn.execute("DELETE FROM log", [])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The counts of a list entry, summed: for the card's heading.
pub fn total(entries: &[Value]) -> Map<String, Value> {
    let mut sum: BTreeMap<String, u64> = BTreeMap::new();
    for e in entries {
        if let Some(c) = e["counts"].as_object() {
            for (k, v) in c {
                *sum.entry(k.clone()).or_default() += v.as_u64().unwrap_or(0);
            }
        }
    }
    sum.into_iter().map(|(k, v)| (k, json!(v))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::privacy::classify::Category;

    #[test]
    fn counts_what_a_text_hid() {
        let text = r#"{"rows":[{"a":"[name-0123abcd]","b":"[name-0123abce]","c":"[withheld]","d":"[email-89abcdef]"}]}"#;
        let c = counts(text);
        assert_eq!(c.get("name"), Some(&2));
        assert_eq!(c.get("email"), Some(&1));
        assert_eq!(c.get("withheld"), Some(&1));
        let c = counts(r#"{"row_count": 40, "rows_withheld": 40}"#);
        assert_eq!(c.get("rows_withheld"), Some(&40));
        assert!(counts("nothing here").is_empty());
    }

    /// The spans as `style:text` (with `!` for a hit), plain whitespace left out.
    fn looks(parts: &[Value], query: &str) -> Vec<String> {
        spans(parts, query)
            .into_iter()
            .filter(|s| !(s.style == "plain" && s.text.trim().is_empty()))
            .map(|s| format!("{}{}:{}", s.style, if s.hit { "!" } else { "" }, s.text))
            .collect()
    }

    #[test]
    fn json_is_colored_and_prose_is_not() {
        let parts = [
            json!({ "text": "Make a chart for 2026.\n[1] Sales chart\n{\"open\": [\"sales\"], \"n\": -3e2, \"ok\": true}\n" }),
        ];
        assert_eq!(
            looks(&parts, ""),
            [
                "plain:Make a chart for 2026.\n[1] Sales chart\n",
                "punct:{",
                "key:\"open\"",
                "punct::",
                "punct:[",
                "string:\"sales\"",
                "punct:],",
                "key:\"n\"",
                "punct::",
                "number:-3e2",
                "punct:,",
                "key:\"ok\"",
                "punct::",
                "literal:true",
                "punct:}",
            ]
        );
    }

    #[test]
    fn placeholders_stay_apart_and_a_quote_in_a_real_value_breaks_nothing() {
        let parts = [
            json!({ "text": "{\"name\": \"" }),
            json!({ "text": "Maria \"Mia\" Pereira", "kind": "name", "placeholder": "[name-1a2b3c4d]", "real": true }),
            json!({ "text": "\", \"note\": \"" }),
            json!({ "text": "[withheld]", "kind": "withheld" }),
            json!({ "text": "\", \"total\": 12}" }),
        ];
        assert_eq!(
            looks(&parts, "mia"),
            [
                "punct:{",
                "key:\"name\"",
                "punct::",
                "string:\"",
                "real!:Maria \"Mia\" Pereira",
                "string:\"",
                "punct:,",
                "key:\"note\"",
                "punct::",
                "string:\"",
                "withheld:[withheld]",
                "string:\"",
                "punct:,",
                "key:\"total\"",
                "punct::",
                "number:12",
                "punct:}",
            ]
        );
        // A search hit inside a run splits it; none for an empty query.
        let hit = looks(&[json!({ "text": "{\"rows_withheld\": 3}" })], "ROWS");
        assert_eq!(hit[1..3], ["key:\"".to_string(), "key!:rows".to_string()]);
        assert!(looks(&parts, "  ").iter().all(|s| !s.contains('!')));
    }

    #[test]
    fn each_placeholder_is_listed_once_the_most_frequent_first() {
        let maria = |real: bool| {
            json!({ "text": if real { "Maria" } else { "[name-1a2b3c4d]" }, "kind": "name", "placeholder": "[name-1a2b3c4d]", "real": real })
        };
        let parts = [
            json!({ "text": "[email-0f0f0f0f]", "kind": "email", "placeholder": "[email-0f0f0f0f]", "real": false }),
            json!({ "text": ", " }),
            maria(true),
            json!({ "text": "[withheld]", "kind": "withheld" }),
            maria(true),
        ];
        let rows = replacements(&parts);
        let short: Vec<(&str, Option<&str>, bool, u32)> =
            rows.iter().map(|r| (r.mark.as_str(), r.real.as_deref(), r.withheld, r.count)).collect();
        assert_eq!(
            short,
            [
                ("[name-1a2b3c4d]", Some("Maria"), false, 2),
                ("[email-0f0f0f0f]", None, false, 1),
                ("[withheld]", None, true, 1),
            ]
        );
        // Each run of a placeholder knows which it is, so its places can be marked.
        let marks: Vec<String> = spans(&parts, "").into_iter().map(|s| s.mark).collect();
        assert_eq!(marks, ["[email-0f0f0f0f]", "", "[name-1a2b3c4d]", "[withheld]", "[name-1a2b3c4d]"]);
        assert_eq!(replacements(&[maria(false)])[0].real, None);
    }

    #[test]
    fn json_cut_short_is_colored_to_the_end() {
        let parts = [json!({ "text": "[\n  {\"a\": 1},\n  {\"b\": \"cut…" })];
        let s = spans(&parts, "");
        assert!(
            s.iter()
                .all(|s| s.style != "plain" || s.text.trim().is_empty()),
            "{s:?}"
        );
    }

    #[test]
    fn json_is_laid_out_without_changing_it() {
        let text = r#"{"b":[1,{"x":"a, {b}: \"c\""}],"a":{},"e":[]}"#;
        let shown = indent_json(text);
        assert_eq!(
            shown,
            "{\n  \"b\": [\n    1,\n    {\n      \"x\": \"a, {b}: \\\"c\\\"\"\n    }\n  ],\n  \"a\": {},\n  \"e\": []\n}"
        );
        // Same JSON, same key order.
        let compact: String = shown.lines().map(str::trim).collect::<Vec<_>>().join("");
        assert_eq!(compact.replace("\": ", "\":"), text);
        assert_eq!(indent_json("Hello {world}"), "Hello {world}");
    }

    #[test]
    fn kept_sealed_listed_revealed_and_cleared() {
        let dir =
            std::env::temp_dir().join(format!("tenkts-plog-{}", uuid::Uuid::new_v4().simple()));
        let path = dir.join("privacy.sqlite");
        let vault = [9u8; 32];
        let mut t = Tokens::open(
            &path,
            |a: &str, p: &str| crate::vault::seal_with(&vault, a, p),
            |a: &str, s: &str| crate::vault::open_with(&vault, a, s),
        )
        .unwrap();
        let maria = t.token(Category::Name, &json!("Maria Pereira"));
        t.flush().unwrap();
        let text = format!("Customer {maria} owes 40 euros.");
        insert(
            &t,
            &Sent {
                task: 7,
                kind: "tool",
                source: "postgres_query",
                model: "anthropic/claude",
                text: &text,
            },
        )
        .unwrap();

        // Sealed on disk: neither the text nor the value can be read there.
        let raw = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
        assert!(!raw.contains("owes 40 euros") && !raw.contains("Maria"));

        let entries = list(&t, 10).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].get("prompt").is_none(), "no request in task 7");
        assert_eq!(entries[0]["source"], "postgres_query");
        assert_eq!(entries[0]["counts"]["name"], 1);
        assert_eq!(total(&entries)["name"], 1);
        let id = entries[0]["id"].as_i64().unwrap();

        let shown = get(&t, id, false).unwrap().unwrap();
        let p = shown["parts"].as_array().unwrap();
        assert_eq!(p[0]["text"], "Customer ");
        assert_eq!(p[1]["text"], maria.as_str());
        assert_eq!(p[1]["kind"], "name");
        assert_eq!(p[1]["real"], false);
        let revealed = get(&t, id, true).unwrap().unwrap();
        assert_eq!(revealed["parts"][1]["text"], "Maria Pereira");
        assert_eq!(revealed["parts"][1]["real"], true);
        assert_eq!(revealed["parts"][1]["placeholder"], maria.as_str());

        // Found by what was sent, by a placeholder's real value, ignoring case.
        assert_eq!(search(&t, "OWES 40", 10).unwrap(), vec![id]);
        assert_eq!(search(&t, "maria pereira", 10).unwrap(), vec![id]);
        assert_eq!(search(&t, &maria[1..9], 10).unwrap(), vec![id]);
        assert!(search(&t, "Joana", 10).unwrap().is_empty());
        assert!(search(&t, "  ", 10).unwrap().is_empty());

        // Each entry has the prompt of the latest request of its task before it.
        let sent = |task, kind, text: &str| {
            insert(
                &t,
                &Sent {
                    task,
                    kind,
                    source: "",
                    model: "m",
                    text,
                },
            )
            .unwrap();
        };
        sent(
            8,
            "request",
            &format!("A chart of {maria}'s orders\n\nThe apps on screen: …"),
        );
        sent(8, "tool", "{}");
        sent(8, "request", &format!("Now by month {}", "x".repeat(300)));
        sent(8, "tool", "{}");
        sent(0, "clarifier", "{}");
        let e = list(&t, 10).unwrap();
        assert!(e[0].get("prompt").is_none(), "the clarifier has no request");
        let later = e[1]["prompt"].as_str().unwrap();
        assert!(
            later.starts_with("Now by month x") && later.ends_with('…'),
            "{later}"
        );
        assert_eq!(later.chars().count(), PROMPT_CHARS + 1);
        assert_eq!(e[2]["prompt"], later);
        assert_eq!(e[3]["prompt"], format!("A chart of {maria}'s orders"));
        assert_eq!(e[4]["prompt"], e[3]["prompt"]);

        clear(&t).unwrap();
        assert!(list(&t, 10).unwrap().is_empty());
        drop(t);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
