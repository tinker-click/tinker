//! The prompt coach on iOS and Android (`tinker_core::coach`): the questions
//! that turn a short first request into a good one, and the request with the
//! picked choices' sentences. Deterministic, no model; the prompt clarifier
//! (`Clarifier`) may decide instead when the server gives one.

use tinker_core::clarify;
use tinker_core::coach::{self, Choice, Question, Suggestion};

/// A short request's questions.
#[derive(Clone, Debug, uniffi::Record)]
pub struct CoachSuggestion {
    pub rule: String,
    pub questions: Vec<CoachQuestion>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct CoachQuestion {
    pub id: String,
    pub text: String,
    /// More than one choice may be picked.
    pub multi: bool,
    /// Asked only once one of these choices ("question.option") is picked; empty: always.
    pub after: Vec<String>,
    pub options: Vec<CoachChoice>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct CoachChoice {
    pub id: String,
    pub label: String,
    /// The sentence it adds to the request.
    pub adds: String,
    /// The request already says it, so it starts out picked.
    pub chosen: bool,
}

/// A picked choice: its question's id and its own.
#[derive(Clone, Debug, uniffi::Record)]
pub struct CoachPick {
    pub question: String,
    pub option: String,
}

impl From<Suggestion> for CoachSuggestion {
    fn from(s: Suggestion) -> Self {
        Self {
            rule: s.rule,
            questions: s
                .questions
                .into_iter()
                .map(|q| CoachQuestion {
                    id: q.id,
                    text: q.text,
                    multi: q.multi,
                    after: q.after,
                    options: q
                        .options
                        .into_iter()
                        .map(|o| CoachChoice {
                            id: o.id,
                            label: o.label,
                            adds: o.adds,
                            chosen: o.chosen,
                        })
                        .collect(),
                })
                .collect(),
        }
    }
}

impl From<CoachSuggestion> for Suggestion {
    fn from(s: CoachSuggestion) -> Self {
        Self {
            rule: s.rule,
            questions: s
                .questions
                .into_iter()
                .map(|q| Question {
                    id: q.id,
                    text: q.text,
                    multi: q.multi,
                    after: q.after,
                    options: q
                        .options
                        .into_iter()
                        .map(|o| Choice {
                            id: o.id,
                            label: o.label,
                            adds: o.adds,
                            chosen: o.chosen,
                        })
                        .collect(),
                })
                .collect(),
        }
    }
}

/// The questions for `request` in the interface language `lang`, or none.
#[uniffi::export]
pub fn coach_suggest(request: String, lang: String) -> Option<CoachSuggestion> {
    coach::suggest(&request, &lang).map(Into::into)
}

/// `request` with the sentences the picked choices add.
#[uniffi::export]
pub fn coach_compose(
    request: String,
    suggestion: CoachSuggestion,
    picked: Vec<CoachPick>,
) -> String {
    let s: Suggestion = suggestion.into();
    let picked: Vec<(&str, &str)> = picked
        .iter()
        .map(|p| (p.question.as_str(), p.option.as_str()))
        .collect();
    coach::compose(&request, &s, &picked)
}

/// The prompt clarifier (`tinker_core::clarify`): TypeSafe's Jev, asked about a
/// first request before the coach. The app makes one from the server's
/// `GET /v1/clarifier-login` and keeps it in memory only, dropping it at sign-out.
/// The coach's calls stay synchronous: while the person types, `suggest` asks
/// Jev and remembers the answer; `known` then gives it at once.
#[derive(uniffi::Object)]
pub struct Clarifier(clarify::Clarifier);

impl Clarifier {
    /// The engine's clarifier, for the conversation's routing (`Conversation::route`).
    pub(crate) fn inner(&self) -> &clarify::Clarifier {
        &self.0
    }
}

/// Ask a login being set up a small question (`clarify::check`), to save it
/// only when it answers.
#[uniffi::export(async_runtime = "tokio")]
pub async fn clarifier_check(
    endpoint: String,
    api_key: String,
    model: String,
    wait_ms: u64,
) -> Result<(), crate::CoreError> {
    let login = clarify::Login {
        endpoint,
        api_key,
        model,
    };
    clarify::check(
        &crate::model::http(),
        &login,
        std::time::Duration::from_millis(wait_ms),
    )
    .await
    .map_err(|e| crate::failed(e.to_string()))
}

/// What Jev said about a request: its questions, or none (detailed enough, or
/// not a request for an app).
#[derive(Clone, Debug, uniffi::Record)]
pub struct ClarifierAnswer {
    pub questions: Option<CoachSuggestion>,
}

#[uniffi::export(async_runtime = "tokio")]
impl Clarifier {
    #[uniffi::constructor]
    pub fn new(endpoint: String, api_key: String, model: String) -> Self {
        Self(clarify::Clarifier::new(clarify::Login {
            endpoint,
            api_key,
            model,
        }))
    }

    /// The model it asks (`/status` shows the classification model in use).
    pub fn model(&self) -> String {
        self.0.model().to_string()
    }

    /// Where it is asked (its base URL): with a database's privacy on, text for a
    /// clarifier elsewhere goes through the scrubber.
    pub fn endpoint(&self) -> String {
        self.0.endpoint().to_string()
    }

    /// The questions for `request`: Jev's view when it answers within
    /// `wait_ms`, else the coach's own rules (as `coach_suggest`).
    pub async fn suggest(
        &self,
        request: String,
        lang: String,
        wait_ms: u64,
    ) -> Option<CoachSuggestion> {
        let wait = std::time::Duration::from_millis(wait_ms.min(1500));
        self.0
            .suggest(&crate::model::http(), &request, &lang, wait)
            .await
            .map(Into::into)
    }

    /// What Jev said about `request`, if it was the last request it answered;
    /// `None` when it has not answered for it (use `coach_suggest`).
    pub fn known(&self, request: String, lang: String) -> Option<ClarifierAnswer> {
        self.0.known(&request, &lang).map(|s| ClarifierAnswer {
            questions: s.map(Into::into),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_clarifier_that_cannot_be_reached_falls_back_to_the_coach() {
        let c = Clarifier::new("http://127.0.0.1:9".into(), "k".into(), "jev-latest".into());
        let s = c.suggest("a timer".into(), "en".into(), 500).await;
        assert_eq!(s.map(|s| s.rule), Some("timer".into()));
        assert!(
            c.known("a timer".into(), "en".into()).is_none(),
            "only Jev's answers are kept"
        );
    }

    #[test]
    fn asks_and_composes() {
        let s = coach_suggest("a timer".into(), "en".into()).expect("a timer has questions");
        assert!(!s.questions.is_empty());
        let q = &s.questions[0];
        let pick = CoachPick {
            question: q.id.clone(),
            option: q.options[0].id.clone(),
        };
        let text = coach_compose("a timer".into(), s.clone(), vec![pick]);
        assert!(text.starts_with("a timer") && text.contains(&q.options[0].adds));
    }
}
