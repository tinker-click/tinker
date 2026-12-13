//! The prompt coach: a few questions that turn a short first request ("a
//! timer") into a good one ("a Pomodoro timer that plays a sound when time is
//! up"). Rules in the manner of AIML: a request matching a rule's patterns
//! gets the rule's questions, and each choice adds a sentence to the request.
//! It is deterministic and needs no model.
//!
//! The rules are built in, in `coach/`:
//! - `rules.toml`: the rules, their questions and choices, by id only, plus
//!   when a question is asked (`after`) and how long a request may be.
//! - `<language>.toml`: per rule, the patterns that bring it up and every
//!   text people read, keyed by question and choice (`en.toml` explains the
//!   format). A variant such as `pt-br` holds only what it says differently
//!   from its base language; English fills in what a language lacks.
//!
//! The English patterns are tried in every language, and the texts come in
//! the interface language.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;

const RULES: &str = include_str!("../coach/rules.toml");

/// The language files (code, text). A code from `prompt::LANGUAGES` without
/// a file of its own uses its base language's (`de-formal` uses `de`).
const TEXTS: &[(&str, &str)] = &[
    ("en", include_str!("../coach/en.toml")),
    ("de", include_str!("../coach/de.toml")),
    ("es", include_str!("../coach/es.toml")),
    ("fr", include_str!("../coach/fr.toml")),
    ("nl", include_str!("../coach/nl.toml")),
    ("pt", include_str!("../coach/pt.toml")),
    ("pt-br", include_str!("../coach/pt-br.toml")),
];

const FALLBACK: &str = "en";

#[derive(Deserialize)]
struct RuleFile {
    max_words: usize,
    rule: Vec<RuleDef>,
}

#[derive(Deserialize)]
struct RuleDef {
    id: String,
    max_words: Option<usize>,
    #[serde(default)]
    question: Vec<QuestionDef>,
}

#[derive(Deserialize)]
struct QuestionDef {
    id: String,
    #[serde(default)]
    multi: bool,
    #[serde(default)]
    after: Vec<String>,
    options: Vec<String>,
}

/// One rule's part of a language file.
#[derive(Deserialize, Default)]
struct RuleTexts {
    patterns: Option<Vec<String>>,
    #[serde(flatten)]
    text: HashMap<String, String>,
}

type LangFile = HashMap<String, RuleTexts>;

struct Catalog {
    rules: RuleFile,
    langs: HashMap<&'static str, LangFile>,
}

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| Catalog {
        rules: toml::from_str(RULES).expect("coach/rules.toml"),
        langs: TEXTS
            .iter()
            .map(|(code, text)| {
                (
                    *code,
                    toml::from_str(text).unwrap_or_else(|e| panic!("coach/{code}.toml: {e}")),
                )
            })
            .collect(),
    })
}

/// A short request's questions.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Suggestion {
    pub rule: String,
    pub questions: Vec<Question>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Question {
    pub id: String,
    pub text: String,
    /// More than one choice may be picked.
    pub multi: bool,
    /// Asked only once one of these choices ("question.option") is picked;
    /// empty: always.
    pub after: Vec<String>,
    pub options: Vec<Choice>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Choice {
    pub id: String,
    pub label: String,
    /// The sentence it adds to the request.
    pub adds: String,
    /// The request already says it (its label is a word of the request), so
    /// it starts out picked.
    pub chosen: bool,
}

/// The files a language's texts come from, most specific first: the code
/// itself, its base language, then English. Unknown codes get English.
fn chain(code: &str) -> Vec<&'static str> {
    let langs = &catalog().langs;
    let code = code.trim().to_lowercase().replace('_', "-");
    let base = code.split('-').next().unwrap_or_default().to_string();
    let mut out = Vec::new();
    for c in [code.as_str(), base.as_str(), FALLBACK] {
        if let Some((k, _)) = langs.get_key_value(c) {
            if !out.contains(k) {
                out.push(*k);
            }
        }
    }
    out
}

fn text(chain: &[&str], rule: &str, key: &str) -> String {
    let langs = &catalog().langs;
    chain
        .iter()
        .find_map(|c| langs.get(c)?.get(rule)?.text.get(key))
        .cloned()
        .unwrap_or_else(|| key.to_string())
}

/// A rule's patterns in a language (the most specific file that has them),
/// and the English ones.
fn patterns(chain: &[&str], rule: &str) -> Vec<String> {
    let langs = &catalog().langs;
    let mut out: Vec<String> = chain
        .iter()
        .find_map(|c| langs.get(c)?.get(rule)?.patterns.clone())
        .unwrap_or_default();
    if let Some(en) = langs
        .get(FALLBACK)
        .and_then(|l| l.get(rule))
        .and_then(|r| r.patterns.as_ref())
    {
        out.extend(en.iter().cloned());
    }
    out
}

/// The questions for a first request, in the interface language `lang`, or
/// none when no rule matches or the request is already detailed.
pub fn suggest(request: &str, lang: &str) -> Option<Suggestion> {
    let words = words(request);
    if words.is_empty() {
        return None;
    }
    let cat = catalog();
    let chain = chain(lang);
    let mut best: Option<(usize, &RuleDef)> = None;
    for rule in &cat.rules.rule {
        if words.len() > rule.max_words.unwrap_or(cat.rules.max_words) {
            continue;
        }
        let hit = patterns(&chain, &rule.id)
            .iter()
            .filter_map(|p| score(&parse(p), &words))
            .max();
        if let Some(s) = hit {
            if best.map_or(true, |(b, _)| s > b) {
                best = Some((s, rule));
            }
        }
    }
    let (_, rule) = best?;
    Some(Suggestion {
        rule: rule.id.clone(),
        questions: questions(rule, &words, &chain),
    })
}

/// A rule's questions for a request of these words.
fn questions(rule: &RuleDef, words: &[String], chain: &[&str]) -> Vec<Question> {
    rule.question
        .iter()
        .map(|q| Question {
            id: q.id.clone(),
            text: text(chain, &rule.id, &q.id),
            multi: q.multi,
            after: q.after.clone(),
            options: q
                .options
                .iter()
                .map(|o| {
                    let key = format!("{}.{o}", q.id);
                    let label = text(chain, &rule.id, &key);
                    Choice {
                        id: o.clone(),
                        chosen: says(words, &label),
                        adds: text(chain, &rule.id, &format!("{key}.adds")),
                        label,
                    }
                })
                .collect(),
        })
        .collect()
}

fn rule_def(id: &str) -> Option<&'static RuleDef> {
    catalog().rules.rule.iter().find(|r| r.id == id)
}

/// The general rule, for a request that names no kind of app. It is never a
/// choice of "What do you mean?".
pub const GENERAL: &str = "app";

/// The rules' ids, with what each is about in English (for the prompt
/// clarifier, which describes them to its model).
pub fn rules() -> Vec<(&'static str, String)> {
    catalog()
        .rules
        .rule
        .iter()
        .map(|r| (r.id.as_str(), text(&[FALLBACK], &r.id, "definition")))
        .collect()
}

/// The questions of the rule `id` for `request`, whatever its length or
/// patterns (the prompt clarifier decided it applies); `None` for an unknown id.
pub fn suggest_rule(id: &str, request: &str, lang: &str) -> Option<Suggestion> {
    let rule = rule_def(id)?;
    Some(Suggestion {
        rule: rule.id.clone(),
        questions: questions(rule, &words(request), &chain(lang)),
    })
}

/// For a request that could be any of the rules `ids` ("a tracker"): first
/// "What do you mean?", one choice per rule, then each rule's questions, asked
/// once its choice is picked (their ids become `<rule>.<question>`). Unknown
/// ids and the general rule are left out; `None` when fewer than two remain.
pub fn combine(ids: &[&str], request: &str, lang: &str) -> Option<Suggestion> {
    let rules: Vec<&RuleDef> = ids
        .iter()
        .filter(|id| **id != GENERAL)
        .filter_map(|id| rule_def(id))
        .collect();
    if rules.len() < 2 {
        return None;
    }
    let words = words(request);
    let chain = chain(lang);
    let mut out = vec![Question {
        id: MEANING.into(),
        text: text(&chain, CLARIFY, MEANING),
        multi: false,
        after: Vec::new(),
        options: rules
            .iter()
            .map(|r| {
                let label = text(&chain, &r.id, MEANING);
                Choice {
                    id: r.id.clone(),
                    chosen: says(&words, &label),
                    adds: text(&chain, &r.id, &format!("{MEANING}.adds")),
                    label,
                }
            })
            .collect(),
    }];
    for r in &rules {
        for mut q in questions(r, &words, &chain) {
            q.id = format!("{}.{}", r.id, q.id);
            q.after = if q.after.is_empty() {
                vec![format!("{MEANING}.{}", r.id)]
            } else {
                q.after.iter().map(|a| format!("{}.{a}", r.id)).collect()
            };
            out.push(q);
        }
    }
    Some(Suggestion {
        rule: CLARIFY.into(),
        questions: out,
    })
}

/// The table of the language files that holds texts of no rule, and the
/// suggestion `combine` makes.
const CLARIFY: &str = "clarify";
/// The "What do you mean?" question, its key and its id.
const MEANING: &str = "meaning";

/// The request with what the picked choices (question id, option id) add, in
/// the order of the questions. A single-choice question keeps its first pick;
/// a question whose `after` is not met by the choices kept adds nothing.
pub fn compose(request: &str, s: &Suggestion, picked: &[(&str, &str)]) -> String {
    let mut kept: Vec<(&str, &Choice)> = Vec::new();
    for q in &s.questions {
        let asked = q.after.is_empty()
            || kept
                .iter()
                .any(|(kq, c)| q.after.contains(&format!("{kq}.{}", c.id)));
        if !asked {
            continue;
        }
        let picks = picked.iter().filter(|(pq, _)| *pq == q.id);
        let chosen: Vec<&Choice> = if q.multi {
            q.options
                .iter()
                .filter(|o| picks.clone().any(|(_, po)| *po == o.id))
                .collect()
        } else {
            picks
                .filter_map(|(_, po)| q.options.iter().find(|o| o.id == *po))
                .take(1)
                .collect()
        };
        kept.extend(chosen.into_iter().map(|c| (q.id.as_str(), c)));
    }
    let adds: Vec<&str> = kept.iter().map(|(_, c)| c.adds.as_str()).collect();
    let request = request.trim();
    if adds.is_empty() {
        return request.to_string();
    }
    let stop = if request.ends_with(|c: char| c.is_alphanumeric()) {
        "."
    } else {
        ""
    };
    format!("{request}{stop} {}", adds.join(" "))
}

/// Lowercase, without accents.
fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => out.push('a'),
            'ç' => out.push('c'),
            'è' | 'é' | 'ê' | 'ë' => out.push('e'),
            'ì' | 'í' | 'î' | 'ï' => out.push('i'),
            'ñ' => out.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => out.push('o'),
            'ù' | 'ú' | 'û' | 'ü' => out.push('u'),
            'ý' | 'ÿ' => out.push('y'),
            'ß' => out.push_str("ss"),
            'æ' => out.push_str("ae"),
            'œ' => out.push_str("oe"),
            _ => out.push(c),
        }
    }
    out
}

fn words(s: &str) -> Vec<String> {
    fold(s)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// The label's words are words of the request, in a row. A label word of four
/// letters or more also matches the words it starts ("week" in "weekly").
fn says(words: &[String], label: &str) -> bool {
    let label = self::words(label);
    let same =
        |l: &String, w: &String| l == w || (l.chars().count() >= 4 && w.starts_with(l.as_str()));
    !label.is_empty()
        && words
            .windows(label.len())
            .any(|w| label.iter().zip(w).all(|(l, w)| same(l, w)))
}

#[derive(Debug, PartialEq)]
enum Tok {
    /// A lone `*`: one or more words.
    Any,
    Starts(String),
    Ends(String),
    Contains(String),
    Exact(String),
}

/// A pattern as tokens. A word written with punctuation inside ("to-do")
/// becomes several words that each match the start of a word.
fn parse(pattern: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    for raw in pattern.split_whitespace() {
        if raw == "*" {
            out.push(Tok::Any);
            continue;
        }
        let (exact, rest) = match raw.strip_prefix('=') {
            Some(r) => (true, r),
            None => (false, raw),
        };
        let lead = rest.starts_with('*');
        let trail = rest.len() > 1 && rest.ends_with('*');
        let parts = words(rest.trim_matches('*'));
        if parts.len() == 1 {
            let w = parts.into_iter().next().unwrap_or_default();
            out.push(match (exact, lead, trail) {
                (true, ..) => Tok::Exact(w),
                (_, true, true) => Tok::Contains(w),
                (_, true, false) => Tok::Ends(w),
                _ => Tok::Starts(w),
            });
        } else {
            out.extend(parts.into_iter().map(Tok::Starts));
        }
    }
    out
}

fn word_matches(tok: &Tok, word: &str) -> bool {
    match tok {
        Tok::Any => true,
        Tok::Starts(w) => word.starts_with(w.as_str()),
        Tok::Ends(w) => word.ends_with(w.as_str()),
        Tok::Contains(w) => word.contains(w.as_str()),
        Tok::Exact(w) => word == w,
    }
}

/// The tokens match the words from the start of `words`.
fn matches_here(toks: &[Tok], words: &[String]) -> bool {
    match toks.split_first() {
        None => true,
        Some((Tok::Any, rest)) => (1..=words.len()).any(|n| matches_here(rest, &words[n..])),
        Some((tok, rest)) => {
            words.first().is_some_and(|w| word_matches(tok, w)) && matches_here(rest, &words[1..])
        }
    }
}

/// How well a pattern matches somewhere in the request: the number of its
/// words, so the more specific of two matching rules wins. None: no match.
fn score(toks: &[Tok], words: &[String]) -> Option<usize> {
    let literal = toks.iter().filter(|t| **t != Tok::Any).count();
    if literal == 0 {
        return None;
    }
    (0..words.len())
        .any(|i| matches_here(toks, &words[i..]))
        .then_some(literal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::LANGUAGES;

    /// Every key a language file may hold for a rule (but `definition`, which
    /// only English has).
    fn keys(rule: &RuleDef) -> Vec<String> {
        let mut out = Vec::new();
        if rule.id != GENERAL {
            out.push(MEANING.to_string());
            out.push(format!("{MEANING}.adds"));
        }
        for q in &rule.question {
            out.push(q.id.clone());
            for o in &q.options {
                out.push(format!("{}.{o}", q.id));
                out.push(format!("{}.{o}.adds", q.id));
            }
        }
        out
    }

    #[test]
    fn the_rules_are_consistent() {
        let rules = &catalog().rules.rule;
        assert!(!rules.is_empty());
        for r in rules {
            assert!(!r.question.is_empty(), "{}: no questions", r.id);
            for (i, q) in r.question.iter().enumerate() {
                assert!(!q.options.is_empty(), "{}.{}: no options", r.id, q.id);
                for a in &q.after {
                    let (aq, ao) = a
                        .split_once('.')
                        .unwrap_or_else(|| panic!("{}.{}: after {a}", r.id, q.id));
                    assert!(
                        r.question[..i]
                            .iter()
                            .any(|p| p.id == aq && p.options.iter().any(|o| o == ao)),
                        "{}.{}: after names a choice of an earlier question: {a}",
                        r.id,
                        q.id
                    );
                }
            }
        }
    }

    /// Each language of the interface reads every text in its own language:
    /// its file and its base language's cover every key without English.
    #[test]
    fn every_interface_language_is_translated() {
        let cat = catalog();
        for (code, _) in LANGUAGES {
            let own: Vec<&str> = chain(code)
                .into_iter()
                .filter(|c| *c != FALLBACK || code == FALLBACK)
                .collect();
            assert!(
                !own.is_empty(),
                "{code}: no coach file (add core/coach/{code}.toml or its base language's)"
            );
            assert!(
                own.iter().any(|c| cat.langs[c]
                    .get(CLARIFY)
                    .is_some_and(|t| t.text.contains_key(MEANING))),
                "{code}: [{CLARIFY}] is missing {MEANING}"
            );
            for r in &cat.rules.rule {
                let has_patterns = own.iter().any(|c| {
                    cat.langs[c]
                        .get(&r.id)
                        .is_some_and(|t| t.patterns.is_some())
                });
                assert!(has_patterns, "{code}: rule {} has no patterns", r.id);
                for key in keys(r) {
                    let has = own.iter().any(|c| {
                        cat.langs[c]
                            .get(&r.id)
                            .is_some_and(|t| t.text.contains_key(&key))
                    });
                    assert!(has, "{code}: rule {} is missing {key}", r.id);
                }
            }
        }
    }

    /// A language file holds only rules and keys that exist, so a typo does
    /// not go unnoticed, and only languages the interface has.
    #[test]
    fn language_files_hold_no_unknown_keys() {
        let cat = catalog();
        for (code, file) in &cat.langs {
            assert!(
                LANGUAGES.iter().any(|(c, _)| c == code),
                "{code}.toml: not an interface language"
            );
            for (rule, t) in file {
                if rule == CLARIFY {
                    assert!(
                        t.patterns.is_none(),
                        "{code}.toml: [{CLARIFY}] has patterns"
                    );
                    for key in t.text.keys() {
                        assert_eq!(key, MEANING, "{code}.toml: [{CLARIFY}] unknown key {key}");
                    }
                    continue;
                }
                let def = cat.rules.rule.iter().find(|r| &r.id == rule);
                let def = def.unwrap_or_else(|| panic!("{code}.toml: unknown rule {rule}"));
                let mut known = keys(def);
                if *code == FALLBACK {
                    known.push("definition".into());
                }
                for key in t.text.keys() {
                    assert!(
                        known.contains(key),
                        "{code}.toml: [{rule}] unknown key {key}"
                    );
                }
                for p in t.patterns.iter().flatten() {
                    assert!(
                        !parse(p).is_empty(),
                        "{code}.toml: [{rule}] empty pattern {p:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_rule_says_in_english_what_it_is_about() {
        for (id, definition) in rules() {
            assert!(
                definition != "definition" && !definition.trim().is_empty(),
                "en.toml: [{id}] has no definition"
            );
        }
        assert!(rules().iter().any(|(id, _)| *id == GENERAL));
    }

    #[test]
    fn a_rule_can_be_asked_for_by_id() {
        // Too long for the coach's own rules, but the clarifier decided.
        let s = suggest_rule(
            "timer",
            "something to time my pomodoro sessions at work please",
            "en",
        )
        .unwrap();
        assert_eq!(s.rule, "timer");
        assert!(s.questions[0]
            .options
            .iter()
            .any(|o| o.id == "pomodoro" && o.chosen));
        assert!(suggest_rule("no-such-rule", "x", "en").is_none());
    }

    #[test]
    fn an_ambiguous_request_asks_what_it_means_first() {
        let s = combine(&["habit", "budget", "app", "nope"], "a tracker", "en").unwrap();
        assert_eq!(s.rule, CLARIFY);
        let meaning = &s.questions[0];
        assert_eq!(meaning.id, MEANING);
        assert_eq!(meaning.text, "What do you mean?");
        assert!(!meaning.multi && meaning.after.is_empty());
        let ids: Vec<&str> = meaning.options.iter().map(|o| o.id.as_str()).collect();
        assert_eq!(
            ids,
            ["habit", "budget"],
            "the general rule and unknown ids are left out"
        );
        assert_eq!(meaning.options[0].label, "Habits");
        // Each rule's questions wait for its choice; their own `after`s keep working.
        let kind = s.questions.iter().find(|q| q.id == "budget.kind").unwrap();
        assert_eq!(kind.after, ["meaning.budget"]);
        let s = combine(&["timer", "clock"], "timer", "en").unwrap();
        let alert = s.questions.iter().find(|q| q.id == "timer.alert").unwrap();
        assert_eq!(alert.after, ["timer.kind.pomodoro", "timer.kind.countdown"]);
        let out = compose(
            "timer",
            &s,
            &[
                ("meaning", "timer"),
                ("timer.kind", "countdown"),
                ("timer.alert", "sound"),
                ("clock.kind", "alarm"),
            ],
        );
        assert_eq!(
            out,
            "timer. Make it a timer. Make it a countdown from a time I set. Play a sound when time is up."
        );
        assert!(
            combine(&["habit", "app"], "x", "en").is_none(),
            "one rule is no choice"
        );
        // In the interface language.
        let s = combine(&["habit", "budget"], "ein Tracker", "de").unwrap();
        assert_ne!(s.questions[0].text, "What do you mean?");
    }

    #[test]
    fn a_short_request_gets_its_rules_questions() {
        let s = suggest("timer", "en").unwrap();
        assert_eq!(s.rule, "timer");
        assert_eq!(s.questions[0].text, "What kind of timer?");
        assert_eq!(suggest("a calculator", "en").unwrap().rule, "calculator");
        assert_eq!(suggest("Make me a TO-DO list", "en").unwrap().rule, "todo");
        assert_eq!(suggest("bar charts", "en").unwrap().rule, "chart");
    }

    #[test]
    fn detailed_or_unrelated_requests_get_none() {
        assert!(suggest("", "en").is_none());
        assert!(suggest("a haiku about autumn", "en").is_none());
        assert!(suggest(
            "a timer that counts down from ten minutes and then rings a bell",
            "en"
        )
        .is_none());
        assert!(
            suggest("my playlist", "en").is_none(),
            "=play is the whole word only"
        );
        assert_eq!(suggest("let's play", "en").unwrap().rule, "game");
    }

    #[test]
    fn what_the_request_already_says_starts_out_picked() {
        let picked = |req: &str, q: usize, o: &str| {
            let s = suggest(req, "en").unwrap();
            s.questions[q]
                .options
                .iter()
                .find(|c| c.id == o)
                .unwrap()
                .chosen
        };
        assert!(
            picked("weekly planner", 0, "week"),
            "a longer label word matches the words it starts"
        );
        assert!(picked("a pie chart", 1, "pie"));
        assert!(
            !picked("a piece chart", 1, "pie"),
            "short labels match whole words only"
        );
        let s = suggest("a pomodoro timer", "en").unwrap();
        let kind = &s.questions[0];
        assert!(
            kind.options
                .iter()
                .find(|o| o.id == "pomodoro")
                .unwrap()
                .chosen
        );
        assert!(
            !kind
                .options
                .iter()
                .find(|o| o.id == "countdown")
                .unwrap()
                .chosen
        );
    }

    #[test]
    fn texts_come_in_the_interface_language() {
        let s = suggest("Küchentimer", "de").unwrap();
        assert_eq!(s.rule, "timer");
        assert_eq!(s.questions[0].text, "Welche Art von Timer?");
        // English words work in every language; the texts stay in the interface language.
        assert_eq!(
            suggest("calculator", "fr").unwrap().questions[0].text,
            "Quel genre de calculatrice ?"
        );
        // Accents are optional.
        assert_eq!(suggest("um cronometro", "pt").unwrap().rule, "timer");
        assert_eq!(
            suggest("conversão de moedas", "pt").unwrap().rule,
            "converter"
        );
        assert_eq!(suggest("una calculadora", "es").unwrap().rule, "calculator");
        assert_eq!(suggest("een kaartspel", "nl").unwrap().rule, "game");
    }

    #[test]
    fn variants_fall_back_to_their_base_language_then_english() {
        assert_eq!(chain("de-formal"), ["de", "en"]);
        assert_eq!(chain("pt-br"), ["pt-br", "pt", "en"]);
        assert_eq!(chain("pt_BR"), ["pt-br", "pt", "en"]);
        assert_eq!(chain("ja"), ["en"]);
        let s = suggest("um temporizador", "pt-br").unwrap();
        let stopwatch = s.questions[0]
            .options
            .iter()
            .find(|o| o.id == "stopwatch")
            .unwrap();
        assert_eq!(stopwatch.label, "Cronômetro"); // pt-br's own
        assert_eq!(s.questions[1].text, "Quando o tempo acabar?"); // from pt
    }

    #[test]
    fn patterns_support_wildcards() {
        let w = words("please convert miles to km now");
        assert_eq!(score(&parse("convert * to *"), &w), Some(2));
        assert_eq!(score(&parse("convert * from"), &w), None);
        assert_eq!(score(&parse("*iles"), &w), Some(1));
        assert_eq!(score(&parse("*il*"), &w), Some(1));
        assert_eq!(score(&parse("=mile"), &w), None);
        assert_eq!(score(&parse("mile"), &w), Some(1));
        assert_eq!(score(&parse("*"), &w), None);
        assert_eq!(
            parse("to-do"),
            [Tok::Starts("to".into()), Tok::Starts("do".into())]
        );
    }

    #[test]
    fn compose_adds_the_picked_choices_in_order() {
        let s = suggest("timer", "en").unwrap();
        assert_eq!(compose(" timer ", &s, &[]), "timer");
        let out = compose(
            "timer",
            &s,
            &[
                ("extras", "log"),
                ("kind", "pomodoro"),
                ("alert", "sound"),
                ("extras", "big"),
            ],
        );
        assert_eq!(
            out,
            "timer. Use Pomodoro cycles: 25 minutes of focus, then a 5-minute break, with a longer break after four rounds. \
             Play a sound when time is up. Show the time in large digits that can be read from across the room. \
             Keep a log of finished sessions."
        );
        // A single-choice question keeps its first pick; "alert" is not asked for a stopwatch.
        let out = compose(
            "a timer!",
            &s,
            &[
                ("kind", "stopwatch"),
                ("kind", "countdown"),
                ("alert", "sound"),
            ],
        );
        assert_eq!(
            out,
            "a timer! Make it a stopwatch that counts up, with laps."
        );
    }

    #[test]
    fn a_request_that_names_no_kind_of_app_gets_the_general_questions() {
        let rule = |req: &str, lang: &str| suggest(req, lang).map(|s| s.rule);
        assert_eq!(rule("Make an app", "en").as_deref(), Some("app"));
        assert_eq!(rule("build me a tool", "en").as_deref(), Some("app"));
        assert_eq!(rule("Mach mir eine App", "de").as_deref(), Some("app"));
        assert_eq!(rule("une application", "fr").as_deref(), Some("app"));
        assert_eq!(rule("haz una herramienta", "es").as_deref(), Some("app"));
        assert_eq!(rule("maak een programma", "nl").as_deref(), Some("app"));
        assert_eq!(rule("faz uma aplicação", "pt").as_deref(), Some("app"));
        // A kind of app wins over the general rule, whatever the order of the words.
        assert_eq!(rule("a game app", "en").as_deref(), Some("game"));
        assert_eq!(rule("an app for my notes", "en").as_deref(), Some("notes"));
        // Not requests for an app, or words that only start like one.
        assert_eq!(rule("Hi", "en"), None);
        assert_eq!(rule("an apple pie", "en"), None);
        assert_eq!(rule("my appointment", "en"), None);
    }

    #[test]
    fn the_newer_rules_match_their_requests() {
        let rule = |req: &str, lang: &str| suggest(req, lang).map(|s| s.rule);
        for (req, lang, want) in [
            ("a habit tracker", "en", "habit"),
            ("budget", "en", "budget"),
            ("flashcards", "en", "study"),
            ("world clock", "en", "clock"),
            ("random password generator", "en", "password"),
            ("roll dice", "en", "random"),
            ("a drawing app", "en", "drawing"),
            ("weekly planner", "en", "planner"),
            ("kanban board", "en", "kanban"),
            ("workout log", "en", "workout"),
            ("recipe book", "en", "recipe"),
            ("ein Haushaltsbuch", "de", "budget"),
            ("eine Weltzeituhr", "de", "clock"),
            ("un mot de passe", "fr", "password"),
            ("liste de courses", "fr", "recipe"),
            ("un calendario", "es", "planner"),
            ("een dobbelsteen", "nl", "random"),
            ("um orçamento", "pt", "budget"),
        ] {
            assert_eq!(rule(req, lang).as_deref(), Some(want), "{req} ({lang})");
        }
        for (req, lang, want) in [
            ("meal planner", "en", "recipe"),
            ("eine Webseite", "de", "website"),
            ("ein Stundenzettel", "de", "time"),
            ("une facture", "fr", "document"),
            ("la météo", "fr", "weather"),
            ("un marcador", "es", "scoreboard"),
            ("una encuesta", "es", "form"),
            ("een woordenteller", "nl", "text"),
            ("een kleurenkiezer", "nl", "color"),
            ("um placar", "pt", "scoreboard"),
            ("jogo do galo", "pt", "game"),
            ("um fluxograma", "pt-br", "drawing"),
        ] {
            assert_eq!(rule(req, lang).as_deref(), Some(want), "{req} ({lang})");
        }
        // Common words that must not bring a rule up.
        assert_eq!(rule("mach mal was", "de"), None);
        assert_eq!(rule("tabela de dados", "pt"), None);
        assert_eq!(rule("la liste des choses", "fr"), None);
        assert_eq!(rule("doe het nog eens weer", "nl"), None);
        assert_eq!(rule("mais força", "pt"), None);
    }
}
