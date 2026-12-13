//! Tinker's engine for the iOS app. UniFFI turns this into a static library and
//! Swift bindings (`scripts/build-ios-core.sh`).
//!
//! - `appfile`: saved-app `.html` files, as the desktop reads and writes them.
//! - `coach`: the prompt coach's questions for a short first request.
//! - `debug`: what the engine did, for the debug log, and the errors it reported.
//! - `design`: design systems, the model's and the built-in ones.
//! - `documents`: the text of documents and text files attached to the message box.
//! - `files`: stored files in folders (where a file goes, folder paths for the tools).
//! - `folders`: shared folders the person picked in Files.
//! - `layouts`: saved layouts (a whole screen of windows) as files.
//! - `local`: the library on the device, for using Tinker without a server.
//! - `mcp`: connectors that are MCP servers reached by an address.
//! - `model`: which model to use (`ModelSettings`), the providers, `listModels`, `ask`.
//! - `library`: whether a request opens a saved app, and how a new one is saved.
//! - `prompts`: the system prompt library (built-in guides and the person's own).
//! - `publish`: publishing an app as a web page: its name, pictures and the page itself.
//! - `screen`: the windows of an app, tiled like a split view (`split_ui`).
//! - `soundfonts`: the SoundFonts `tk.synth` plays, kept on the device.
//! - `speech`: the speech models dictation uses (downloaded, none ships), and transcribing.
//! - `theme`: custom themes the model designs (`create_theme`).
//! - `web`: web requests and addresses for apps and the model.
//! - `conversation`: a `Conversation` that runs requests through the shared
//!   agent loop, calling back into a Swift `TurnListener`.

mod appfile;
mod chat;
mod coach;
mod connectors;
mod conversation;
mod debug;
mod design;
mod documents;
mod files;
mod folders;
mod layouts;
mod library;
mod local;
mod mcp;
mod model;
mod privacy;
mod prompt_test;
mod prompts;
mod publish;
mod screen;
mod shared;
mod soundfonts;
mod speech;
mod tabular;
mod theme;
mod vault;
mod web;

pub use appfile::*;
pub use chat::*;
pub use coach::*;
pub use connectors::*;
pub use conversation::*;
pub use debug::*;
pub use design::*;
pub use documents::*;
pub use files::*;
pub use folders::*;
pub use layouts::*;
pub use library::*;
pub use local::*;
pub use mcp::*;
pub use model::*;
pub use privacy::*;
pub use prompts::*;
pub use publish::*;
pub use screen::*;
pub use shared::*;
pub use soundfonts::*;
pub use speech::*;
pub use theme::*;
pub use vault::*;
pub use web::*;

use std::fmt;

uniffi::setup_scaffolding!();

#[derive(Debug, uniffi::Error)]
pub enum CoreError {
    /// Anything that went wrong, in words for the user.
    Failed { reason: String },
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CoreError::Failed { reason } => f.write_str(reason),
        }
    }
}

impl std::error::Error for CoreError {}

fn failed(message: impl ToString) -> CoreError {
    CoreError::Failed {
        reason: message.to_string(),
    }
}

#[uniffi::export]
pub fn core_version() -> String {
    tinker_core::VERSION.to_string()
}

/// The text the model gets after the request when the app on screen reported
/// errors (empty without any).
#[uniffi::export]
pub fn error_context(errors: Vec<String>) -> String {
    tinker_core::agent::error_context(&errors)
}
