//! Connector plugins: connectors an organization adds without rebuilding
//! TenKts. A plugin is a folder holding one `connector.toml`; the file says
//! which settings the connector needs, which tools it offers, and, for each
//! tool, the one web request it stands for. There is no code in a plugin.
//!
//! Plugins are read from two places, the machine-wide folder (which IT can
//! deploy to) first, then the user's own:
//!
//! - Windows `%ProgramData%\TenKts\connectors`, macOS
//!   `/Library/Application Support/TenKts/connectors`, Linux
//!   `/etc/tenkts/connectors`;
//! - `<TenKts data folder>/connectors`.
//!
//! What keeps a plugin contained:
//!
//! - it can only call the hosts it lists in `allowed_hosts` (https, or http on
//!   this computer), and never follows a redirect;
//! - it is off until the user approves it on a card that shows its hosts and
//!   tools; the SHA-256 of the manifest is remembered, so a changed file has to
//!   be approved again;
//! - settings and secrets go through the same form and vault as every other
//!   connector, and are filled into the request inside the Rust process;
//! - a tool that is not a plain read must say so (`access`), and the usual
//!   permission dialogs apply.
//!
//! See `docs/CONNECTORS.md` for the manifest format.
//!
//! Here: `manifest` (the file as written), `model` (a compiled plugin),
//! `compile` (checking a manifest), `request` (running a tool's web request),
//! `connector` (the `Connector` impl) and `discover` (finding plugin folders).

mod compile;
mod connector;
mod discover;
mod manifest;
mod model;
mod request;
#[cfg(test)]
mod tests;

pub use connector::PluginRef;
pub use discover::discover;
pub use model::HttpPlugin;

use serde::Serialize;

const MANIFEST: &str = "connector.toml";

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Deployed for every user of the computer (usually by IT).
    Machine,
    /// In the user's own TenKts folder.
    User,
}

#[derive(Clone, Debug, Serialize)]
pub struct PluginMeta {
    pub source: Source,
    pub publisher: String,
    pub version: String,
    /// Hosts the plugin may call.
    pub hosts: Vec<String>,
    /// For an MCP server, the command line it runs (no hosts then).
    pub command: String,
    /// SHA-256 of the manifest (hex): what an approval is bound to.
    pub hash: String,
    pub path: String,
}

/// A plugin folder that could not be loaded, and why.
#[derive(Clone, Debug, Serialize)]
pub struct Problem {
    pub path: String,
    pub error: String,
}
