//! The library, as every host sees it: whether a request opens a saved app
//! (fuzzy scores first, the prompt clarifier when unsure), and how a new
//! interface is saved. The host runs the queries (`rank`) and the saving; this
//! decides.

use crate::fuzzy;

/// Fuzzy-score thresholds (see `fuzzy.rs`).
pub const STRONG_MATCH: f32 = 0.8;

pub const LIKELY_MATCH: f32 = 0.5;

pub const WEAK_MATCH: f32 = 0.2;

pub const MAX_CHOICES: usize = 6;

/// How many ranked apps to ask the store for, and from what score: a fresh
/// request looks wider (the prompt clarifier can confirm weak matches) than a
/// message in the middle of a conversation.
pub fn rank_query(strict: bool) -> (f32, usize) {
    if strict {
        (LIKELY_MATCH, MAX_CHOICES * 2)
    } else {
        (WEAK_MATCH, MAX_CHOICES * 2)
    }
}

/// A saved app the store ranked for a request, best first.
#[derive(Clone, Copy, Debug)]
pub struct Candidate<'a> {
    pub title: &'a str,
    /// The requests it was built from, joined by ` → `.
    pub prompt: &'a str,
    pub score: f32,
}

/// What a lookup found. The numbers index the candidates it was given.
#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    /// Open this one.
    Open(usize),
    /// Let the user pick one of these, or create a new app.
    Choose(Vec<usize>),
    Nothing,
}

/// A fresh request (a new conversation, or `/w`):
/// - one strong match opens directly;
/// - several likely matches go to the user as choices;
/// - one uncertain match, or only weak overlaps, go to the prompt clarifier,
///   which understands synonyms the scorer can't. Without its answer (no
///   clarifier, slow, failing) the uncertain match goes to the user as a choice
///   and weak overlaps count for nothing: no other model is asked.
///
/// `on_check` runs before the clarifier is asked, so the host can say so.
#[cfg(feature = "llm")]
pub async fn decide(
    clarifier: Option<&crate::clarify::Clarifier>,
    http: &reqwest::Client,
    prompt: &str,
    lang: &str,
    ranked: &[Candidate<'_>],
    on_check: impl FnOnce(),
) -> Decision {
    let likely: Vec<usize> = (0..ranked.len())
        .filter(|&i| ranked[i].score >= LIKELY_MATCH)
        .take(MAX_CHOICES)
        .collect();
    let (checked, unanswered): (Vec<usize>, Decision) = match likely.len() {
        0 if ranked.is_empty() => return Decision::Nothing,
        0 => (
            (0..ranked.len()).take(MAX_CHOICES).collect(),
            Decision::Nothing,
        ),
        1 if ranked[likely[0]].score >= STRONG_MATCH => return Decision::Open(likely[0]),
        // A lone partial match ("image browser" for "database browser"): let the
        // clarifier decide whether it really fits, instead of asking or opening blindly.
        1 => (likely.clone(), Decision::Choose(likely)),
        _ => return Decision::Choose(likely),
    };
    let Some(clarifier) = clarifier else {
        return unanswered;
    };
    on_check();
    let apps: Vec<(&str, &str)> = checked
        .iter()
        .map(|&i| (ranked[i].title, ranked[i].prompt))
        .collect();
    let Some(fit) = clarifier
        .fitting(http, prompt, lang, &apps, CHECK_WAIT)
        .await
    else {
        return unanswered;
    };
    let picks: Vec<usize> = fit.into_iter().map(|n| checked[n]).collect();
    match picks.len() {
        0 => Decision::Nothing,
        1 => Decision::Open(picks[0]),
        _ => Decision::Choose(picks),
    }
}

/// Mid-conversation lookup: only saved apps whose name or original request
/// contains every word of the message. No model check, so refinements of the
/// app on screen are never second-guessed.
pub fn decide_strict(prompt: &str, ranked: &[Candidate<'_>]) -> Decision {
    let matches: Vec<usize> = (0..ranked.len())
        .filter(|&i| {
            let c = &ranked[i];
            let original = c.prompt.split(" → ").next().unwrap_or_default();
            c.score >= LIKELY_MATCH
                && (fuzzy::covers(prompt, c.title) || fuzzy::covers(prompt, original))
        })
        .take(MAX_CHOICES)
        .collect();
    match matches.len() {
        0 => Decision::Nothing,
        1 if ranked[matches[0]].score >= STRONG_MATCH => Decision::Open(matches[0]),
        _ => Decision::Choose(matches),
    }
}

/// How long the prompt clarifier may take to say which saved apps fit.
#[cfg(feature = "llm")]
const CHECK_WAIT: std::time::Duration = std::time::Duration::from_millis(1200);

/// How to save an interface that was just shown.
#[derive(Debug, PartialEq, Eq)]
pub enum Save {
    /// A refinement of the app on screen: a new version of it.
    Update(i64),
    /// A new app.
    Insert,
}

/// A render while an app is on screen is always a new version of that app,
/// whatever title the model gave it: a new app is made from one on screen only
/// by `/app-duplicate`, and only `/rename` changes its name. With no app on
/// screen it is a new app, unless the person may not add apps (then nothing is
/// saved).
pub fn save_action(current: Option<i64>, may_create: bool) -> Option<Save> {
    match current {
        Some(id) => Some(Save::Update(id)),
        None if may_create => Some(Save::Insert),
        None => None,
    }
}

/// The request chain of an app saved as new while another is on screen (the
/// one on screen was deleted from the library meanwhile): that app's chain with
/// `request` appended, as a refinement would be, so the new app keeps the
/// request that started it.
pub fn follow_on(chain: &str, request: &str) -> String {
    let (chain, request) = (chain.trim(), request.trim());
    if chain.is_empty() {
        request.to_string()
    } else {
        format!("{chain} → {request}")
    }
}

/// A short, plain title. Some local servers leak tool-call markup into string
/// arguments (`Tic Tac Toe</parameter><parameter=html>…`), so keep only the
/// text before any markup; fall back to the page's `<title>`, then the request.
pub fn clean_title(raw: &str, html: &str, prompt: &str) -> String {
    let plain = |s: &str| -> String {
        let s = s.split('<').next().unwrap_or_default();
        let s = s.lines().next().unwrap_or_default();
        let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
        let s = s.trim_matches(|c: char| c == '"' || c == '\'' || c.is_whitespace());
        match s.char_indices().nth(80) {
            Some((i, _)) => format!("{}…", &s[..i]),
            None => s.to_string(),
        }
    };
    let t = plain(raw);
    if !t.is_empty() {
        return t;
    }
    let lower = html.to_ascii_lowercase();
    if let Some(start) = lower.find("<title>") {
        let t = plain(&html[start + 7..]);
        if !t.is_empty() {
            return t;
        }
    }
    plain(prompt.split(" → ").next().unwrap_or(prompt))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(title: &'static str, prompt: &'static str, score: f32) -> Candidate<'static> {
        Candidate {
            title,
            prompt,
            score,
        }
    }

    #[cfg(feature = "llm")]
    #[tokio::test]
    async fn without_the_clarifier_no_model_is_asked() {
        let http = reqwest::Client::new();
        let decide_none = |ranked: Vec<Candidate<'static>>| {
            let http = http.clone();
            async move { decide(None, &http, "x", "en", &ranked, || panic!("nothing to ask")).await }
        };
        assert_eq!(decide_none(vec![]).await, Decision::Nothing);
        assert_eq!(
            decide_none(vec![c("Clock", "a clock", 0.9)]).await,
            Decision::Open(0)
        );
        assert_eq!(
            decide_none(vec![c("Clock", "a clock", 0.6), c("Timer", "a timer", 0.5)]).await,
            Decision::Choose(vec![0, 1])
        );
        assert_eq!(
            decide_none(vec![c("Clock", "a clock", 0.6)]).await,
            Decision::Choose(vec![0]),
            "one uncertain match: the person decides"
        );
        assert_eq!(
            decide_none(vec![c("Clock", "a clock", 0.3)]).await,
            Decision::Nothing,
            "weak overlaps: a new app"
        );
    }

    #[cfg(feature = "llm")]
    #[tokio::test]
    async fn a_clarifier_that_cannot_be_reached_counts_as_no_answer() {
        let http = reqwest::Client::new();
        let clarifier = crate::clarify::Clarifier::new(crate::clarify::Login {
            endpoint: "http://127.0.0.1:9".into(),
            api_key: "k".into(),
            model: "jev".into(),
        });
        let partial = [c("Clock", "a clock", 0.6)];
        let d = decide(Some(&clarifier), &http, "x", "en", &partial, || {}).await;
        assert_eq!(d, Decision::Choose(vec![0]));
        let weak = [c("Clock", "a clock", 0.3)];
        let d = decide(Some(&clarifier), &http, "x", "en", &weak, || {}).await;
        assert_eq!(d, Decision::Nothing);
    }

    #[test]
    fn strict_lookup_needs_every_word() {
        let ranked = [
            c("Tic Tac Toe", "I want to play tic tac toe", 0.9),
            c("Pomodoro", "a pomodoro timer", 0.6),
        ];
        assert_eq!(decide_strict("tic tac toe", &ranked), Decision::Open(0));
        assert_eq!(
            decide_strict("make the board bigger", &ranked),
            Decision::Nothing
        );
    }

    #[test]
    fn a_render_on_an_open_app_is_always_a_new_version() {
        assert_eq!(save_action(Some(4), true), Some(Save::Update(4)));
        assert_eq!(save_action(Some(4), false), Some(Save::Update(4)));
        assert_eq!(save_action(None, true), Some(Save::Insert));
        assert_eq!(save_action(None, false), None);
    }

    #[test]
    fn a_new_app_from_the_one_on_screen_keeps_its_first_request() {
        assert_eq!(
            follow_on("a clock → bigger", " with a timer "),
            "a clock → bigger → with a timer"
        );
        assert_eq!(follow_on("", "a timer"), "a timer");
    }
}
