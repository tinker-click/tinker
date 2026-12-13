//! Which model to use, and how to reach it.

use crate::{failed, CoreError};
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        OnceLock,
    },
    time::{SystemTime, UNIX_EPOCH},
};
use tinker_core::{
    llm::Client,
    provider::{ProviderId, EFFORTS},
};

#[derive(Clone, uniffi::Record)]
pub struct ModelSettings {
    /// `anthropic`, `openai`, `opencode-go`, `mistral`, `openrouter`, `local` or `custom[:name]`.
    pub provider: String,
    /// Empty for the provider's default.
    pub base_url: String,
    pub api_key: Option<String>,
    /// Empty for the provider's default model (where it has one).
    pub model: String,
    /// `low` … `max`; empty for `high`.
    pub effort: String,
    /// The model's context window in tokens; 0 for the usual one for the model.
    #[uniffi(default = 0)]
    pub context_window: u32,
}

#[derive(uniffi::Record)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
}

/// A provider the app offers in its model settings.
#[derive(uniffi::Record)]
pub struct ProviderInfo {
    pub key: String,
    pub label: String,
    /// Empty for a custom endpoint, which needs one.
    pub default_base_url: String,
    pub default_model: Option<String>,
    pub needs_key: bool,
}

/// The built-in providers, then a custom OpenAI-compatible endpoint.
#[uniffi::export]
pub fn providers() -> Vec<ProviderInfo> {
    ProviderId::BUILTIN
        .into_iter()
        .chain(ProviderId::from_key("custom"))
        .map(|p| ProviderInfo {
            key: p.key().into(),
            label: p.label().into(),
            default_base_url: p.default_base_url().into(),
            default_model: p.default_model().map(Into::into),
            needs_key: p.needs_key(),
        })
        .collect()
}

/// The context window the app uses for `model` of `provider` when none is set, in tokens.
#[uniffi::export]
pub fn usual_context_window(provider: String, model: String) -> u32 {
    let p = ProviderId::from_key(&provider).unwrap_or(ProviderId::OpenAi);
    tinker_core::llm::context::window(p, model.trim()) as u32
}

/// A context window as typed (`200000`, `200k`, `1m`): its tokens, 0 when empty
/// or `auto` (the usual one), `None` when it is not one.
#[uniffi::export]
pub fn parse_context_window(typed: String) -> Option<u32> {
    tinker_core::llm::context::parse_tokens(&typed).map(|n| n as u32)
}

/// Reasoning effort levels, lowest first.
#[uniffi::export]
pub fn efforts() -> Vec<String> {
    EFFORTS.iter().map(|e| e.to_string()).collect()
}

pub(crate) fn http() -> reqwest::Client {
    static HTTP: OnceLock<reqwest::Client> = OnceLock::new();
    HTTP.get_or_init(reqwest::Client::new).clone()
}

/// A per-conversation id for OpenCode Go (`x-opencode-session`).
pub(crate) fn new_session_id() -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "tinker-ios-{nanos:x}-{}",
        COUNT.fetch_add(1, Ordering::Relaxed)
    )
}

pub(crate) fn client(s: &ModelSettings, session: Option<&str>) -> Result<Client, CoreError> {
    let provider = ProviderId::from_key(&s.provider)
        .ok_or_else(|| failed(format!("Unknown provider “{}”.", s.provider)))?;
    let base_url = match s.base_url.trim() {
        "" => provider.default_base_url().to_string(),
        url => url.trim_end_matches('/').to_string(),
    };
    if base_url.is_empty() {
        return Err(failed("This provider needs a base URL."));
    }
    let model = match s.model.trim() {
        "" => provider.default_model().unwrap_or_default().to_string(),
        m => m.to_string(),
    };
    let api_key = s.api_key.clone().filter(|k| !k.trim().is_empty());
    if provider.needs_key() && api_key.is_none() {
        return Err(failed("Add an API key for this provider first."));
    }
    Ok(Client {
        http: http(),
        provider,
        base_url,
        api_key,
        model,
        effort: match s.effort.trim() {
            "" => "high".into(),
            e => e.to_string(),
        },
        session: (provider == ProviderId::OpenCodeGo)
            .then(|| session.map(str::to_string).unwrap_or_else(new_session_id)),
        context_window: s.context_window as usize,
    })
}

/// A client that is ready to answer: it has a model.
pub(crate) fn ready_client(s: &ModelSettings, session: Option<&str>) -> Result<Client, CoreError> {
    let c = client(s, session)?;
    if c.model.is_empty() {
        return Err(failed("Choose a model first."));
    }
    Ok(c)
}

/// The models the provider offers.
#[uniffi::export(async_runtime = "tokio")]
pub async fn list_models(settings: ModelSettings) -> Result<Vec<ModelInfo>, CoreError> {
    let models = client(&settings, None)?
        .list_models()
        .await
        .map_err(failed)?;
    Ok(models
        .into_iter()
        .map(|m| ModelInfo {
            id: m.id,
            name: m.name,
        })
        .collect())
}

/// A one-shot answer without tools, for an app's `tinker.ask()`: under the
/// app's system prompt (or a plain default), in the user's language.
#[uniffi::export(async_runtime = "tokio")]
pub async fn ask(
    settings: ModelSettings,
    prompt: String,
    system: Option<String>,
    language: String,
) -> Result<String, CoreError> {
    let system = tinker_core::prompt::ask_system(system.as_deref(), &language);
    ready_client(&settings, None)?
        .complete(&system, &prompt)
        .await
        .map_err(failed)
}

/// An earlier question of Ask a question, and its answer.
#[derive(uniffi::Record)]
pub struct ChatTurn {
    pub question: String,
    pub answer: String,
}

/// The app on screen, sent with the latest question.
#[derive(uniffi::Record)]
pub struct ChatApp {
    pub title: String,
    pub prompt: String,
    pub html: String,
}

/// How much of the app's HTML goes with a question.
const MAX_CHAT_APP_HTML: usize = 60_000;

/// Ask a question: a question about the app on screen or anything else, answered in text
/// under the Chat system prompt (`system`, the library's `chat` prompt), with the earlier
/// questions and the app on screen as it is now (the desktop's `chat_ask`).
#[uniffi::export(async_runtime = "tokio")]
pub async fn chat_ask(
    settings: ModelSettings,
    system: String,
    history: Vec<ChatTurn>,
    question: String,
    app: Option<ChatApp>,
    language: String,
) -> Result<String, CoreError> {
    use tinker_core::llm::Role;
    let system = tinker_core::prompt::ask_system(Some(&system), &language);
    // The app goes with the latest question only.
    let app = match app {
        Some(a) => format!(
            "The app on screen is \"{}\", made from the request \"{}\". Its HTML:\n\n```html\n{}\n```\n\n",
            a.title,
            a.prompt,
            tinker_core::tools::truncate(&a.html, MAX_CHAT_APP_HTML)
        ),
        None => "No app is on screen.\n\n".to_string(),
    };
    let mut turns: Vec<(Role, String)> = Vec::new();
    for t in history {
        turns.push((Role::User, t.question));
        turns.push((Role::Assistant, t.answer));
    }
    turns.push((Role::User, format!("{app}Question: {question}")));
    ready_client(&settings, None)?
        .converse(&system, &turns)
        .await
        .map_err(failed)
}

/// View source: an app's HTML laid out to read, one element, rule or statement per line
/// (the desktop's View source shows the same). Pass this text, not the saved one, to
/// `explain_app`, so the explanation's line numbers match the lines shown.
#[uniffi::export]
pub fn pretty_html(html: String) -> String {
    tinker_core::pretty::html(&html)
}

/// Hears View source's explanation as it is written.
#[uniffi::export(callback_interface)]
pub trait ExplainListener: Send + Sync {
    /// All of the explanation written so far.
    fn on_text(&self, text: String);
}

/// View source's Explain (the desktop's `explain_current_app`): the model's walk through an
/// app's code, in `language`, with "**Lines N–M**" pointing at the numbered lines. While it is
/// written, `listener` hears all of it so far; the answer is the whole of it.
#[uniffi::export(async_runtime = "tokio")]
pub async fn explain_app(
    settings: ModelSettings,
    title: String,
    prompt: String,
    html: String,
    language: String,
    listener: Box<dyn ExplainListener>,
) -> Result<String, CoreError> {
    let system = tinker_core::prompt::explain_system(&language);
    let question = tinker_core::prompt::explain_question(&title, &prompt, &html);
    let mut so_far = String::new();
    let mut on_text = |piece: &str| {
        so_far.push_str(piece);
        listener.on_text(so_far.clone());
    };
    let reply = ready_client(&settings, None)?
        .complete_streaming(&system, &question, &mut on_text)
        .await
        .map_err(failed)?;
    Ok(reply.trim().to_string())
}

/// A short name for an app, in the language of the request it was built for (the
/// desktop's `suggest_app_name`, for `/rename` with no name).
#[uniffi::export(async_runtime = "tokio")]
pub async fn suggest_app_name(
    settings: ModelSettings,
    title: String,
    prompt: String,
    html: String,
) -> Result<String, CoreError> {
    let html: String = html.chars().take(6_000).collect();
    let question = format!(
        "Current name: {title}\nWhat it was built for: {prompt}\n\nStart of its code:\n{html}"
    );
    let reply = ready_client(&settings, None)?
        .quick(
            "You name small apps. Reply with one short, descriptive name of two to four words, in the language of the request the app was built for. No quotes, no punctuation at the end, nothing else.",
            &question,
        )
        .await
        .map_err(failed)?;
    let name = reply
        .lines()
        .next()
        .unwrap_or_default()
        .trim()
        .trim_matches(|c: char| c == '"' || c == '“' || c == '”' || c == '.')
        .chars()
        .take(80)
        .collect::<String>();
    if name.is_empty() {
        return Err(failed("The model did not suggest a name."));
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn settings(provider: &str) -> ModelSettings {
        ModelSettings {
            provider: provider.into(),
            base_url: String::new(),
            api_key: Some("k".into()),
            model: String::new(),
            effort: String::new(),
            context_window: 0,
        }
    }

    #[test]
    fn fills_in_provider_defaults() {
        let c = client(&settings("anthropic"), None).unwrap();
        assert_eq!(c.base_url, "https://api.anthropic.com");
        assert_eq!(c.model, "claude-opus-5-5");
        assert_eq!(c.effort, "high");
        assert!(c.session.is_none());
        let c = client(&settings("opencode-go"), Some("s1")).unwrap();
        assert_eq!(c.session.as_deref(), Some("s1"));
        let c = client(&settings("openrouter"), Some("s1")).unwrap();
        assert_eq!(c.base_url, "https://openrouter.ai/api/v1");
        assert!(c.model.is_empty() && c.session.is_none());
    }

    #[test]
    fn refuses_missing_keys_models_and_unknown_providers() {
        let mut s = settings("openai");
        s.api_key = None;
        assert!(client(&s, None).is_err());
        assert!(client(&settings("nope"), None).is_err());
        assert!(ready_client(&settings("openai"), None).is_err());
        let mut local = settings("local");
        local.api_key = None;
        assert!(client(&local, None).is_ok());
    }

    #[test]
    fn lists_providers_with_custom_last() {
        let all = providers();
        assert_eq!(all[0].key, "anthropic");
        assert_eq!(all.last().unwrap().key, "custom");
        assert!(all.last().unwrap().default_base_url.is_empty());
        assert_eq!(efforts()[2], "high");
    }
}
