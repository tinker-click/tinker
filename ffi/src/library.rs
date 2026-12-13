//! The library decisions the app needs: whether a request opens a saved app,
//! and whether a new interface is a new app or a new version. The app runs the
//! queries and the saving against the server.

use crate::coach::Clarifier;
use std::sync::Arc;
use tinker_core::library::{self as lib, Candidate, Decision, Save};

/// What to ask the server's `rank` for.
#[derive(uniffi::Record)]
pub struct RankQuery {
    pub min_score: f32,
    pub limit: u32,
}

/// `strict`: a message in the middle of a conversation (see `decide_lookup`).
#[uniffi::export]
pub fn rank_query(strict: bool) -> RankQuery {
    let (min_score, limit) = lib::rank_query(strict);
    RankQuery {
        min_score,
        limit: limit as u32,
    }
}

/// A saved app the server ranked for the request, best first.
#[derive(uniffi::Record)]
pub struct LookupCandidate {
    pub title: String,
    /// The requests it was built from, joined by ` → `.
    pub prompt: String,
    pub score: f32,
}

/// What a lookup found. Indexes point into the candidates it was given.
#[derive(Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LookupDecision {
    Open { index: u32 },
    Choose { indexes: Vec<u32> },
    Nothing,
}

impl From<Decision> for LookupDecision {
    fn from(d: Decision) -> Self {
        match d {
            Decision::Open(i) => LookupDecision::Open { index: i as u32 },
            Decision::Choose(v) => LookupDecision::Choose {
                indexes: v.into_iter().map(|i| i as u32).collect(),
            },
            Decision::Nothing => LookupDecision::Nothing,
        }
    }
}

#[uniffi::export(callback_interface)]
pub trait LookupListener: Send + Sync {
    /// The prompt clarifier is being asked which saved apps fit.
    fn on_check(&self);
}

/// Decide whether the request opens a saved app. A fresh request (`strict`
/// false) may ask the prompt clarifier when the scores are unsure; a message in
/// the middle of a conversation only matches apps that contain every word of it.
#[uniffi::export(async_runtime = "tokio")]
pub async fn decide_lookup(
    clarifier: Option<Arc<Clarifier>>,
    prompt: String,
    lang: String,
    candidates: Vec<LookupCandidate>,
    strict: bool,
    listener: Box<dyn LookupListener>,
) -> LookupDecision {
    let ranked: Vec<Candidate<'_>> = candidates
        .iter()
        .map(|c| Candidate {
            title: &c.title,
            prompt: &c.prompt,
            score: c.score,
        })
        .collect();
    if strict {
        return lib::decide_strict(&prompt, &ranked).into();
    }
    lib::decide(
        clarifier.as_deref().map(|c| c.inner()),
        &crate::model::http(),
        &prompt,
        &lang,
        &ranked,
        || listener.on_check(),
    )
    .await
    .into()
}

/// How to save an interface that was just shown.
#[derive(Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SaveAction {
    /// A refinement: a new version of this app.
    Update { id: i64 },
    /// A new app.
    Insert,
    /// Nothing to save (someone who may not add apps, with no app on screen).
    Skip,
}

/// See `tinker_core::library::save_action`: with an app on screen, always a new
/// version of it. The titles no longer decide anything; they stay in the
/// signature so the generated Swift and Kotlin bindings keep working.
#[uniffi::export]
pub fn save_action(
    current_id: Option<i64>,
    _current_title: String,
    _title: String,
    may_create: bool,
) -> SaveAction {
    match lib::save_action(current_id, may_create) {
        Some(Save::Update(id)) => SaveAction::Update { id },
        Some(Save::Insert) => SaveAction::Insert,
        None => SaveAction::Skip,
    }
}

/// A short, plain title for a new app (from the model's title, else the
/// page's `<title>`, else the request).
#[uniffi::export]
pub fn clean_title(raw: String, html: String, prompt: String) -> String {
    lib::clean_title(&raw, &html, &prompt)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Quiet;
    impl LookupListener for Quiet {
        fn on_check(&self) {}
    }

    fn cand(title: &str, prompt: &str, score: f32) -> LookupCandidate {
        LookupCandidate {
            title: title.into(),
            prompt: prompt.into(),
            score,
        }
    }

    async fn decide(candidates: Vec<LookupCandidate>, strict: bool) -> LookupDecision {
        decide_lookup(
            None,
            "clock".into(),
            "en".into(),
            candidates,
            strict,
            Box::new(Quiet),
        )
        .await
    }

    #[tokio::test]
    async fn without_a_clarifier_the_scores_decide() {
        let strong = || vec![cand("Clock", "a clock", 0.9)];
        assert_eq!(
            decide(strong(), true).await,
            LookupDecision::Open { index: 0 }
        );
        assert_eq!(
            decide(strong(), false).await,
            LookupDecision::Open { index: 0 }
        );
        assert_eq!(decide(vec![], false).await, LookupDecision::Nothing);
        let partial = vec![cand("Clock", "a clock", 0.6)];
        assert_eq!(
            decide(partial, false).await,
            LookupDecision::Choose { indexes: vec![0] }
        );
        let weak = vec![cand("Clock", "a clock", 0.3)];
        assert_eq!(decide(weak, false).await, LookupDecision::Nothing);
    }

    #[test]
    fn save_actions() {
        assert_eq!(
            save_action(Some(3), "Clock".into(), "Clock".into(), true),
            SaveAction::Update { id: 3 }
        );
        // A new title is still a new version of the app on screen.
        assert_eq!(
            save_action(Some(3), "Clock".into(), "Timer".into(), true),
            SaveAction::Update { id: 3 }
        );
        assert_eq!(
            save_action(None, String::new(), "Clock".into(), true),
            SaveAction::Insert
        );
        assert_eq!(
            save_action(None, String::new(), "Clock".into(), false),
            SaveAction::Skip
        );
        assert_eq!(
            clean_title("".into(), "".into(), "a clock → bigger".into()),
            "a clock"
        );
    }
}
