//! Tinker's engine, shared by the desktop app and the mobile apps: the model
//! clients, the tool definitions, the system prompt and the agent loop. It has
//! no UI and no storage; a host plugs those in (see `agent::Host`).
//!
//! - `provider`: the model providers and the API each one speaks.
//! - `llm`: streaming clients for the Anthropic, OpenAI-compatible and Responses APIs.
//! - `tools`: the tool definitions and helpers for running them.
//! - `prompt`: the built-in guide and the sections every host adds to it.
//! - `blocks`: the prompts as parts: the built-in blocks and the recipes that join them.
//! - `guide`: cutting a guide down to the sections a request needs.
//! - `agent`: the loop that turns a request into tool calls and an answer.
//! - `appfile`: saved-app `.html` files (the app with its title and request).
//! - `folders`: shared folders (`folder_list`, `folder_read`, …), confined to each folder.
//! - `fuzzy`: matching a request against saved apps.
//! - `coach`: questions that turn a short first request into a good one.
//! - `layouts`: saved layouts (a whole screen of windows) as files.
//! - `theme`: custom themes (`create_theme`) and the tokens apps get from them.
//! - `design`: design systems (`create_design_system`, `get_design_system`).
//! - `screen`: the windows of an app, tiled like a split view (`split_ui`).
//! - `openui`: apps written in openui-lang (`render_openui`), kept as HTML documents.
//! - `library`: deciding whether a request opens a saved app, and how one is saved.
//! - `library_tools`: the app library as tools (`apps_list`, `apps_open`, …).
//! - `like_app`: `/like-app`, a new app built with something of a saved one.
//! - `trace`: where requests, streamed events and errors are reported.
//! - `mcp` (feature `llm`): Model Context Protocol servers as connectors: their tools, and the client over HTTP.
//! - `publish` (feature `llm`): the page name, title and embedded pictures of an app published as a web page.
//! - `shared`: the shared data a published page declares (the `tinker-shared` block): who writes, who reads.
//! - `web`: turning what someone typed into an address, and web requests.
//! - `documents` (feature `documents`): the text of a dropped document or text file.
//! - `soundfonts` (feature `soundfonts`): the SoundFont catalog and the fonts kept on the device.
//! - `speech` (feature `speech`): the speech model catalog, the models kept on the device and Whisper.
//! - `voices` (feature `voices`): text to speech with Kokoro voices, downloaded the same way.
//!
//! Without the default `llm` feature only `appfile`, `blocks`, `coach`, `compose` (minus asking), `design`, `folders`, `fuzzy`, `guide`, `library` (minus
//! the model check), `layouts`, `like_app`, `openui`, `prompt`, `provider`, `screen`, `shared` and `trace` are built.

#[cfg(feature = "llm")]
pub mod agent;
pub mod appfile;
pub mod blocks;
pub mod clarify;
pub mod coach;
pub mod compose;
#[cfg(feature = "connectors")]
pub mod connectors;
pub mod databases;
pub mod design;
#[cfg(feature = "documents")]
pub mod documents;
pub mod folders;
pub mod fuzzy;
pub mod guide;
#[cfg(feature = "llm")]
pub mod grants;
#[cfg(feature = "images")]
pub mod image_fit;
#[cfg(feature = "images")]
pub mod upload_picture;
pub mod layouts;
pub mod library;
pub mod library_tools;
pub mod like_app;
#[cfg(feature = "llm")]
pub mod llm;
pub mod markers;
#[cfg(feature = "llm")]
pub mod mcp;
pub mod openui;
#[cfg(feature = "connectors")]
pub mod privacy;
pub mod pretty;
pub mod prompt;
#[cfg(feature = "llm")]
pub mod prompt_test;
pub mod prompts;
pub mod provider;
#[cfg(feature = "llm")]
pub mod publish;
pub mod screen;
pub mod shared;
pub mod shown;
#[cfg(feature = "soundfonts")]
pub mod soundfonts;
#[cfg(feature = "speech")]
pub mod speech;
#[cfg(feature = "tabular")]
pub mod tabular;
#[cfg(feature = "llm")]
pub mod theme;
#[cfg(feature = "llm")]
pub mod tools;
pub mod trace;
#[cfg(feature = "connectors")]
pub mod vault;
#[cfg(feature = "voices")]
pub mod voices;
#[cfg(feature = "llm")]
pub mod web;

/// The engine's version, so a host can show which one it runs.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
