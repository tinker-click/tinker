//! The manifest as written in `connector.toml`, before it is checked.

use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) description: String,
    #[serde(default)]
    pub(super) version: String,
    #[serde(default)]
    pub(super) publisher: String,
    /// What the system prompt tells the model about using this connector.
    pub(super) guide: String,
    pub(super) allowed_hosts: Vec<String>,
    #[serde(default)]
    pub(super) fields: Vec<FieldRaw>,
    pub(super) tools: Vec<ToolRaw>,
    /// Request used by "Save and test"; without it there is nothing to test.
    pub(super) test: Option<HttpRaw>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FieldRaw {
    pub(super) key: String,
    pub(super) label: String,
    #[serde(default = "text_kind")]
    pub(super) kind: String,
    #[serde(default)]
    pub(super) required: bool,
    #[serde(default)]
    pub(super) default: String,
    #[serde(default)]
    pub(super) placeholder: String,
    #[serde(default)]
    pub(super) help: String,
    #[serde(default)]
    pub(super) options: Vec<String>,
}

fn text_kind() -> String {
    "text".into()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ToolRaw {
    /// The verb; the tool is called `<id>_<name>`.
    pub(super) name: String,
    pub(super) title: String,
    pub(super) description: String,
    #[serde(default = "read_access")]
    pub(super) access: String,
    #[serde(default)]
    pub(super) params: Vec<ParamRaw>,
    pub(super) http: HttpRaw,
}

fn read_access() -> String {
    "read".into()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ParamRaw {
    pub(super) name: String,
    #[serde(rename = "type", default = "string_type")]
    pub(super) ty: String,
    #[serde(default)]
    pub(super) description: String,
    #[serde(default)]
    pub(super) required: bool,
    #[serde(rename = "enum", default)]
    pub(super) options: Vec<String>,
}

fn string_type() -> String {
    "string".into()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HttpRaw {
    #[serde(default = "get_method")]
    pub(super) method: String,
    pub(super) url: String,
    #[serde(default)]
    pub(super) query: BTreeMap<String, String>,
    #[serde(default)]
    pub(super) headers: BTreeMap<String, String>,
    pub(super) body: Option<toml::Value>,
    /// `json` (default) or `form`.
    #[serde(default = "json_format")]
    pub(super) body_format: String,
    /// Dot path into the JSON response to return instead of all of it.
    #[serde(default)]
    pub(super) result_path: String,
}

fn get_method() -> String {
    "GET".into()
}

fn json_format() -> String {
    "json".into()
}
