//! Model providers and the wire format each one speaks.

use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
};

/// Reasoning effort levels for Claude models, lowest first (`high` is the default).
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderId {
    Anthropic,
    OpenAi,
    OpenCodeGo,
    Mistral,
    OpenRouter,
    Local,
    /// A user-defined OpenAI-compatible endpoint. The payload is its config
    /// key: `custom` (the original single slot) or `custom:<slug>`.
    Custom(&'static str),
}

/// Which HTTP API shape a provider speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wire {
    /// Anthropic Messages API (`/v1/messages`).
    Anthropic,
    /// OpenAI-compatible Chat Completions (`/chat/completions`).
    OpenAi,
    /// OpenAI Responses API (`/responses`).
    Responses,
}

impl ProviderId {
    pub const BUILTIN: [ProviderId; 6] = [
        ProviderId::Anthropic,
        ProviderId::OpenAi,
        ProviderId::OpenCodeGo,
        ProviderId::Mistral,
        ProviderId::OpenRouter,
        ProviderId::Local,
    ];

    pub fn key(self) -> &'static str {
        match self {
            ProviderId::Anthropic => "anthropic",
            ProviderId::OpenAi => "openai",
            ProviderId::OpenCodeGo => "opencode-go",
            ProviderId::Mistral => "mistral",
            ProviderId::OpenRouter => "openrouter",
            ProviderId::Local => "local",
            ProviderId::Custom(key) => key,
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        if let Some(p) = Self::BUILTIN.into_iter().find(|p| p.key() == key) {
            return Some(p);
        }
        (key == "custom" || key.strip_prefix("custom:").is_some_and(|s| !s.is_empty()))
            .then(|| ProviderId::Custom(intern(key)))
    }

    pub fn label(self) -> &'static str {
        match self {
            ProviderId::Anthropic => "Anthropic (Claude)",
            ProviderId::OpenAi => "OpenAI",
            ProviderId::OpenCodeGo => "OpenCode Go",
            ProviderId::Mistral => "Mistral",
            ProviderId::OpenRouter => "OpenRouter",
            ProviderId::Local => "Local (Ollama, LM Studio, llama.cpp)",
            ProviderId::Custom(_) => "Custom OpenAI-compatible",
        }
    }

    pub fn wire(self) -> Wire {
        match self {
            ProviderId::Anthropic => Wire::Anthropic,
            _ => Wire::OpenAi,
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            ProviderId::Anthropic => "https://api.anthropic.com",
            ProviderId::OpenAi => "https://api.openai.com/v1",
            ProviderId::OpenCodeGo => "https://opencode.ai/zen/go/v1",
            ProviderId::Mistral => "https://api.mistral.ai/v1",
            ProviderId::OpenRouter => "https://openrouter.ai/api/v1",
            ProviderId::Local => "http://localhost:1234/v1",
            ProviderId::Custom(_) => "",
        }
    }

    pub fn default_model(self) -> Option<&'static str> {
        match self {
            ProviderId::Anthropic => Some("claude-opus-5-5"),
            _ => None,
        }
    }

    pub fn needs_key(self) -> bool {
        !matches!(self, ProviderId::Local | ProviderId::Custom(_))
    }

    /// Environment variable that overrides the stored key, if any.
    pub fn env_key(self) -> Option<&'static str> {
        match self {
            ProviderId::Anthropic => Some("ANTHROPIC_API_KEY"),
            ProviderId::OpenAi => Some("OPENAI_API_KEY"),
            ProviderId::OpenCodeGo => Some("OPENCODE_API_KEY"),
            ProviderId::Mistral => Some("MISTRAL_API_KEY"),
            ProviderId::OpenRouter => Some("OPENROUTER_API_KEY"),
            ProviderId::Local | ProviderId::Custom(_) => None,
        }
    }
}

/// Config keys are interned so `ProviderId` can stay `Copy`; the set of custom
/// providers is small, so the leak is bounded.
fn intern(key: &str) -> &'static str {
    static KEYS: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let mut keys = KEYS.get_or_init(Default::default).lock().unwrap();
    if let Some(k) = keys.get(key) {
        return k;
    }
    let leaked: &'static str = Box::leak(key.to_string().into_boxed_str());
    keys.insert(key.to_string(), leaked);
    leaked
}
