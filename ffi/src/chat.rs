//! Ask a question (the desktop's File > Ask a question): the Chat prompt's id. The call itself,
//! `chat_ask`, lives in `model.rs`.

/// The Chat prompt as built in (a copy the person edited is passed to `chat_ask` instead).
#[uniffi::export]
pub fn chat_prompt_id() -> String {
    tinker_core::prompts::CHAT_ID.to_string()
}
