//! Connectors: integrations with outside services (email, SQL databases,
//! an organization's own plugins) that the model and the apps it builds can
//! use, shared by the desktop app and the iOS and Android apps.
//!
//! A connector declares
//!
//! - its **configuration fields** (shown by `/connectors` as a form, saved in
//!   the library database; password-like fields are sealed by [`crate::vault`]), and
//! - its **tools** (`email_list_messages`, …), which become model tools and
//!   `tinker.connector(id, tool, args)` calls in generated apps once the
//!   connector is configured and enabled.
//!
//! Credentials never reach the model or the generated page: each app reads
//! them from its library and passes them to [`Connector::call`] when a tool runs.
//! Where the settings are kept, which connectors there are and how the user is
//! asked are the apps' own (`src-tauri/src/connectors`, `ffi/src/connectors.rs`).

pub mod email;
pub mod plugin;
pub mod postgres;
pub mod sql;
pub mod sqlite;
pub mod sqlserver;

use futures_util::future::BoxFuture;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;

/// Decrypted configuration values of one connector, by field key.
pub type Values = HashMap<String, String>;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Text,
    Number,
    /// Hidden while typing and sealed in the database.
    Password,
    /// One of `options`.
    Select,
    Bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    pub required: bool,
    pub default: &'static str,
    pub placeholder: &'static str,
    pub help: &'static str,
    pub options: &'static [&'static str],
}

impl Field {
    pub const fn new(key: &'static str, label: &'static str, kind: Kind) -> Self {
        Self {
            key,
            label,
            kind,
            required: false,
            default: "",
            placeholder: "",
            help: "",
            options: &[],
        }
    }
    pub const fn required(mut self) -> Self {
        self.required = true;
        self
    }
    pub const fn default(mut self, v: &'static str) -> Self {
        self.default = v;
        self
    }
    pub const fn placeholder(mut self, v: &'static str) -> Self {
        self.placeholder = v;
        self
    }
    pub const fn help(mut self, v: &'static str) -> Self {
        self.help = v;
        self
    }
    pub const fn options(mut self, v: &'static [&'static str]) -> Self {
        self.options = v;
        self
    }
    pub fn secret(&self) -> bool {
        self.kind == Kind::Password
    }
}

/// How much a tool can do, which decides how the user is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Looks at data. Asked once, then allowed for the session.
    Read,
    /// Changes data in place (flags, folders). Asked once per session.
    Change,
    /// Sends something to other people. Asked every time, with the content.
    Send,
}

pub struct Tool {
    /// Globally unique, `<connector id>_<verb>`.
    pub name: &'static str,
    /// Heading of the permission dialog.
    pub title: &'static str,
    pub description: &'static str,
    pub schema: Value,
    pub access: Access,
}

pub trait Connector: Send + Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn description(&self) -> &'static str;
    /// What the system prompt tells the model about using this connector.
    fn guide(&self) -> &'static str;
    fn fields(&self) -> Vec<Field>;
    fn tools(&self) -> Vec<Tool>;
    /// Bring settings saved by an older version up to the current fields.
    fn upgrade(&self, _values: &mut Values) {}
    /// Extra checks on top of "required fields are filled in".
    fn validate(&self, _values: &Values) -> Result<(), String> {
        Ok(())
    }
    /// The value to store for the secret field `key` when the form gives
    /// `input` (never blank: a blank keeps what is stored). `stored` is the
    /// current value, opened; `unreadable` says one is stored that this
    /// computer can't open (sealed with another computer's key), so `stored`
    /// is `None` although something would be overwritten. The default replaces
    /// it; a connector whose secret holds several values (one per connection)
    /// merges them, since the form never sees the stored ones.
    fn merge_secret(
        &self,
        _key: &str,
        _stored: Option<&str>,
        _unreadable: bool,
        input: &str,
    ) -> Result<String, String> {
        Ok(input.to_string())
    }
    /// After the form's values are merged and before they are checked: move
    /// values between fields (a connection's password into the main one, say).
    /// Answers the keys it changed, so they are stored too.
    fn settle(&self, _values: &mut Values) -> Vec<&'static str> {
        Vec::new()
    }
    /// The connector's connections, each by name with the settings it is used
    /// with (SQL Server has several, each with its own sign-in and privacy).
    /// The default is one, unnamed, with all the settings.
    fn parts(&self, values: &Values) -> Vec<(String, Values)> {
        vec![(String::new(), values.clone())]
    }
    /// The settings a call with `args` is made with: those of the connection
    /// it names (see `parts`). The default is all of them.
    fn part_values(&self, values: &Values, _args: &Value) -> Values {
        values.clone()
    }
    /// A line for the system prompt that depends on the saved settings (the
    /// names of a database connector's connections, say). Never secrets.
    fn prompt_note(&self, _values: &Values) -> Option<String> {
        None
    }
    /// Try the saved settings against the real service.
    fn test<'a>(&'a self, values: &'a Values) -> BoxFuture<'a, Result<String, String>>;
    /// Try one of the connector's connections, by name (SQL Server). The
    /// default tries the whole connector.
    fn test_connection<'a>(
        &'a self,
        values: &'a Values,
        _name: &'a str,
    ) -> BoxFuture<'a, Result<String, String>> {
        self.test(values)
    }
    fn call<'a>(
        &'a self,
        tool: &'a str,
        values: &'a Values,
        args: &'a Value,
    ) -> BoxFuture<'a, Result<Value, String>>;
    /// Text of the permission dialog for one call.
    fn describe(&self, tool: &str, args: &Value) -> String;
    /// A read the person need not confirm, because what it reads is theirs and
    /// made by them in the app (`values` are the saved settings). Asked only for
    /// tools with `Access::Read`; everything else is always confirmed.
    fn read_needs_no_approval(&self, _values: &Values, _tool: &str, _args: &Value) -> bool {
        false
    }
    /// A call the person need not confirm, whatever its `access`. The default
    /// is `read_needs_no_approval` for reads; changes and sends are confirmed.
    fn needs_no_approval(&self, values: &Values, tool: &str, access: Access, args: &Value) -> bool {
        access == Access::Read && self.read_needs_no_approval(values, tool, args)
    }
    /// Set for connectors loaded from a plugin folder; they need the user's
    /// approval before they can be set up or used.
    fn plugin(&self) -> Option<&plugin::PluginMeta> {
        None
    }
    /// The tools are not known until the connector has been started (MCP
    /// servers): false until `warm` has run, or failed recently.
    fn is_warm(&self) -> bool {
        true
    }
    /// Start the connector and learn its tools.
    fn warm<'a>(&'a self, _values: &'a Values) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
    /// A problem the model should know about when it is ready but not working.
    fn note(&self) -> Option<String> {
        None
    }
}
