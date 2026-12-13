//! A compiled plugin: the checked manifest, ready to run.

use super::PluginMeta;
use crate::connectors::{Access, Field};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Piece {
    Lit(String),
    /// A setting of the connector.
    Field(String),
    /// An argument of the tool call.
    Arg(String),
}

pub(super) type Template = Vec<Piece>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Ty {
    String,
    Integer,
    Number,
    Boolean,
}

impl Ty {
    pub(super) fn name(self) -> &'static str {
        match self {
            Ty::String => "string",
            Ty::Integer => "integer",
            Ty::Number => "number",
            Ty::Boolean => "boolean",
        }
    }
    pub(super) fn accepts(self, v: &Value) -> bool {
        match self {
            Ty::String => v.is_string(),
            Ty::Integer => v.is_i64() || v.is_u64(),
            Ty::Number => v.is_number(),
            Ty::Boolean => v.is_boolean(),
        }
    }
}

pub(super) struct Param {
    pub(super) name: String,
    pub(super) ty: Ty,
    pub(super) required: bool,
    pub(super) options: Vec<String>,
}

pub(super) enum Body {
    Json(Value),
    Form(Vec<(String, Template)>),
}

pub(super) struct Http {
    pub(super) method: reqwest::Method,
    pub(super) url: Template,
    pub(super) query: Vec<(String, Template)>,
    pub(super) headers: Vec<(String, Template)>,
    pub(super) body: Option<Body>,
    pub(super) result_path: Vec<String>,
}

pub(super) struct ToolDef {
    pub(super) name: &'static str,
    pub(super) title: &'static str,
    pub(super) description: &'static str,
    pub(super) schema: Value,
    pub(super) access: Access,
    pub(super) params: Vec<Param>,
    pub(super) http: Http,
}

pub struct HttpPlugin {
    pub(super) id: &'static str,
    pub(super) name: &'static str,
    pub(super) description: &'static str,
    pub(super) guide: &'static str,
    pub(super) fields: Vec<Field>,
    pub(super) tools: Vec<ToolDef>,
    pub(super) test: Option<Http>,
    pub(super) hosts: Vec<String>,
    pub(super) meta: PluginMeta,
}

pub(super) fn leak(s: impl Into<String>) -> &'static str {
    Box::leak(s.into().into_boxed_str())
}
