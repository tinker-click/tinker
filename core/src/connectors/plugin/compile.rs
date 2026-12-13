//! Checking a manifest and compiling it into an `HttpPlugin`.

use super::manifest::{HttpRaw, Manifest, ParamRaw};
use super::model::{leak, Body, Http, HttpPlugin, Param, Piece, Template, ToolDef, Ty};
use super::{PluginMeta, Source, MANIFEST};
use crate::connectors::{Access, Field, Kind};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};

/// What templates in one request may refer to.
pub(super) struct Scope<'a> {
    pub(super) fields: &'a HashSet<String>,
    pub(super) params: &'a [Param],
}

fn ident(s: &str, max: usize, underscore: bool) -> bool {
    let mut chars = s.chars();
    s.len() <= max
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || (underscore && c == '_'))
}

pub(super) fn text(what: &str, s: &str, max: usize, multiline: bool) -> Result<(), String> {
    if s.trim().is_empty() {
        return Err(format!("{what} is empty."));
    }
    if s.chars().count() > max {
        return Err(format!("{what} is longer than {max} characters."));
    }
    if s.chars()
        .any(|c| c.is_control() && !(multiline && (c == '\n' || c == '\t')))
    {
        return Err(format!("{what} has control characters."));
    }
    Ok(())
}

fn host_pattern(p: &str) -> Result<String, String> {
    let p = p.trim().to_ascii_lowercase();
    let bad = || {
        format!("`{p}` is not a host name (write `example.com` or `*.example.com`, without https:// or a path).")
    };
    let body = p.strip_prefix("*.").unwrap_or(&p);
    if p == "[::1]" {
        return Ok(p);
    }
    let labels: Vec<&str> = body.split('.').collect();
    let ok = !body.is_empty()
        && labels.iter().all(|l| {
            !l.is_empty()
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        });
    if !ok {
        return Err(bad());
    }
    if p.starts_with("*.") && labels.len() < 2 {
        return Err(format!("`{p}` would match a whole top-level domain."));
    }
    Ok(p)
}

pub(super) fn host_matches(pattern: &str, host: &str) -> bool {
    let host = host.trim_end_matches('.');
    match pattern.strip_prefix("*.") {
        Some(rest) => host.len() > rest.len() + 1 && host.ends_with(&format!(".{rest}")),
        None => host == pattern,
    }
}

pub(super) fn is_loopback(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

pub(super) fn parse_template(s: &str, scope: &Scope) -> Result<Template, String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(start) = rest.find("{{") {
        if start > 0 {
            out.push(Piece::Lit(rest[..start].to_string()));
        }
        let after = &rest[start + 2..];
        let end = after
            .find("}}")
            .ok_or_else(|| format!("`{s}` has a {{{{ without a closing }}}}."))?;
        let name = after[..end].trim();
        if let Some(arg) = name.strip_prefix("args.") {
            if !scope.params.iter().any(|p| p.name == arg) {
                return Err(format!(
                    "`{{{{{name}}}}}` in `{s}`: the tool has no parameter `{arg}`."
                ));
            }
            out.push(Piece::Arg(arg.to_string()));
        } else if scope.fields.contains(name) {
            out.push(Piece::Field(name.to_string()));
        } else {
            return Err(format!(
                "`{{{{{name}}}}}` in `{s}` is neither a field of the connector nor `args.<parameter>`."
            ));
        }
        rest = &after[end + 2..];
    }
    if !rest.is_empty() {
        out.push(Piece::Lit(rest.to_string()));
    }
    Ok(out)
}

fn toml_to_json(v: &toml::Value) -> Result<Value, String> {
    Ok(match v {
        toml::Value::String(s) => Value::String(s.clone()),
        toml::Value::Integer(i) => json!(i),
        toml::Value::Float(f) => json!(f),
        toml::Value::Boolean(b) => json!(b),
        toml::Value::Array(a) => {
            Value::Array(a.iter().map(toml_to_json).collect::<Result<_, _>>()?)
        }
        toml::Value::Table(t) => Value::Object(
            t.iter()
                .map(|(k, v)| Ok((k.clone(), toml_to_json(v)?)))
                .collect::<Result<Map<_, _>, String>>()?,
        ),
        toml::Value::Datetime(_) => {
            return Err("dates are not supported in a body; use a string.".into())
        }
    })
}

/// Check every string inside a JSON body template.
fn check_json_templates(v: &Value, scope: &Scope) -> Result<(), String> {
    match v {
        Value::String(s) => parse_template(s, scope).map(|_| ()),
        Value::Array(a) => a.iter().try_for_each(|v| check_json_templates(v, scope)),
        Value::Object(m) => m.values().try_for_each(|v| check_json_templates(v, scope)),
        _ => Ok(()),
    }
}

pub(super) fn scalar_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn compile_http(
    raw: HttpRaw,
    scope: &Scope,
    access: Option<Access>,
    what: &str,
) -> Result<Http, String> {
    let method = raw.method.to_ascii_uppercase();
    if !matches!(method.as_str(), "GET" | "POST" | "PUT" | "PATCH" | "DELETE") {
        return Err(format!(
            "{what}: method must be GET, POST, PUT, PATCH or DELETE."
        ));
    }
    if method != "GET" && access == Some(Access::Read) {
        return Err(format!(
            "{what}: a {method} request changes data, so the tool needs access = \"change\" or \"send\"."
        ));
    }
    let url = parse_template(&raw.url, scope).map_err(|e| format!("{what}: {e}"))?;
    // A missing optional argument would leave a hole in the address.
    for piece in &url {
        if let Piece::Arg(a) = piece {
            if scope.params.iter().any(|p| &p.name == a && !p.required) {
                return Err(format!(
                    "{what}: `args.{a}` is used in the url, so it must be required."
                ));
            }
        }
    }
    if !matches!(url.first(), Some(Piece::Field(_)))
        && !matches!(url.first(), Some(Piece::Lit(l)) if l.starts_with("http"))
    {
        return Err(format!(
            "{what}: the url must start with https:// or with a setting such as {{{{base_url}}}}."
        ));
    }
    let list =
        |m: BTreeMap<String, String>, kind: &str| -> Result<Vec<(String, Template)>, String> {
            m.into_iter()
                .map(|(k, v)| {
                    let t = parse_template(&v, scope)
                        .map_err(|e| format!("{what}, {kind} `{k}`: {e}"))?;
                    Ok((k, t))
                })
                .collect()
        };
    let query = list(raw.query, "query")?;
    let headers = list(raw.headers, "header")?;
    for (name, _) in &headers {
        let lower = name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "host" | "content-length" | "connection" | "transfer-encoding" | "upgrade"
        ) {
            return Err(format!("{what}: the header `{name}` can't be set."));
        }
        if reqwest::header::HeaderName::from_bytes(name.as_bytes()).is_err() {
            return Err(format!("{what}: `{name}` is not a valid header name."));
        }
    }
    let body = match raw.body {
        None => None,
        Some(_) if method == "GET" => return Err(format!("{what}: a GET request has no body.")),
        Some(b) => {
            let json = toml_to_json(&b).map_err(|e| format!("{what}, body: {e}"))?;
            if !json.is_object() {
                return Err(format!("{what}: the body must be a table."));
            }
            match raw.body_format.as_str() {
                "json" => {
                    check_json_templates(&json, scope).map_err(|e| format!("{what}, body: {e}"))?;
                    Some(Body::Json(json))
                }
                "form" => {
                    let mut pairs = Vec::new();
                    for (k, v) in json.as_object().into_iter().flatten() {
                        let s = scalar_text(v).ok_or_else(|| {
                            format!("{what}: form field `{k}` must be text, a number or on/off.")
                        })?;
                        pairs.push((
                            k.clone(),
                            parse_template(&s, scope).map_err(|e| format!("{what}, body: {e}"))?,
                        ));
                    }
                    Some(Body::Form(pairs))
                }
                other => {
                    return Err(format!(
                        "{what}: body_format `{other}` is not json or form."
                    ))
                }
            }
        }
    };
    let result_path = raw
        .result_path
        .split('.')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    Ok(Http {
        method: reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?,
        url,
        query,
        headers,
        body,
        result_path,
    })
}

fn compile_params(raw: Vec<ParamRaw>, tool: &str) -> Result<(Vec<Param>, Value), String> {
    let mut params = Vec::new();
    let mut props = Map::new();
    let mut required = Vec::new();
    for p in raw {
        if !ident(&p.name, 32, true) {
            return Err(format!(
                "tool `{tool}`: parameter name `{}` must be lowercase letters, digits and _.",
                p.name
            ));
        }
        if params.iter().any(|q: &Param| q.name == p.name) {
            return Err(format!(
                "tool `{tool}`: parameter `{}` appears twice.",
                p.name
            ));
        }
        let ty = match p.ty.as_str() {
            "string" => Ty::String,
            "integer" => Ty::Integer,
            "number" => Ty::Number,
            "boolean" => Ty::Boolean,
            other => return Err(format!("tool `{tool}`, parameter `{}`: type `{other}` is not string, integer, number or boolean.", p.name)),
        };
        if !p.options.is_empty() && ty != Ty::String {
            return Err(format!(
                "tool `{tool}`, parameter `{}`: enum is only for strings.",
                p.name
            ));
        }
        if !p.description.is_empty() {
            text(
                &format!("description of parameter `{}`", p.name),
                &p.description,
                300,
                false,
            )
            .map_err(|e| format!("tool `{tool}`: {e}"))?;
        }
        let mut schema = json!({ "type": ty.name(), "description": p.description });
        if !p.options.is_empty() {
            schema["enum"] = json!(p.options);
        }
        props.insert(p.name.clone(), schema);
        if p.required {
            required.push(p.name.clone());
        }
        params.push(Param {
            name: p.name,
            ty,
            required: p.required,
            options: p.options,
        });
    }
    let schema = json!({
        "type": "object",
        "properties": props,
        "required": required,
        "additionalProperties": false,
    });
    Ok((params, schema))
}

impl HttpPlugin {
    /// Compile a manifest given as text, hashing it like a file read from disk.
    /// A plugin from a manifest's text, with no folder (tests).
    #[doc(hidden)]
    pub fn compile_for_test(text_in: &str) -> Self {
        let hash = Sha256::digest(text_in.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Self::compile(
            text_in,
            hash,
            Source::User,
            Path::new("test/connector.toml"),
        )
        .unwrap()
    }

    pub(super) fn compile(
        text_in: &str,
        hash: String,
        source: Source,
        path: &Path,
    ) -> Result<Self, String> {
        let m: Manifest =
            toml::from_str(text_in).map_err(|e| format!("{MANIFEST}: {}", e.message()))?;

        if !ident(&m.id, 24, false) || m.id.len() < 2 {
            return Err("id must be 2 to 24 lowercase letters and digits, starting with a letter (no underscores).".into());
        }
        text("name", &m.name, 40, false)?;
        text("description", &m.description, 200, false)?;
        text("guide", &m.guide, 2000, true)?;
        if !m.version.is_empty() {
            text("version", &m.version, 20, false)?;
        }
        if !m.publisher.is_empty() {
            text("publisher", &m.publisher, 60, false)?;
        }
        if m.allowed_hosts.is_empty() {
            return Err("allowed_hosts must list the hosts the connector may call.".into());
        }
        let hosts = m
            .allowed_hosts
            .iter()
            .map(|h| host_pattern(h))
            .collect::<Result<Vec<_>, _>>()?;
        if m.tools.is_empty() || m.tools.len() > 40 {
            return Err("a connector needs between 1 and 40 tools.".into());
        }
        if m.fields.len() > 32 {
            return Err("a connector can have at most 32 fields.".into());
        }

        // Settings.
        let mut keys = HashSet::new();
        let mut fields = Vec::new();
        for f in m.fields {
            if !ident(&f.key, 32, true) {
                return Err(format!(
                    "field key `{}` must be lowercase letters, digits and _.",
                    f.key
                ));
            }
            if !keys.insert(f.key.clone()) {
                return Err(format!("field `{}` appears twice.", f.key));
            }
            text(&format!("label of `{}`", f.key), &f.label, 60, false)?;
            let kind = match f.kind.as_str() {
                "text" => Kind::Text,
                "number" => Kind::Number,
                "password" => Kind::Password,
                "select" => Kind::Select,
                "bool" => Kind::Bool,
                other => {
                    return Err(format!(
                        "field `{}`: kind `{other}` is not text, number, password, select or bool.",
                        f.key
                    ))
                }
            };
            if kind == Kind::Select && f.options.is_empty() {
                return Err(format!("field `{}`: a select needs options.", f.key));
            }
            if kind == Kind::Password && !f.default.is_empty() {
                return Err(format!(
                    "field `{}`: a password can't have a default.",
                    f.key
                ));
            }
            let options: &'static [&'static str] = Box::leak(
                f.options
                    .into_iter()
                    .map(leak)
                    .collect::<Vec<_>>()
                    .into_boxed_slice(),
            );
            let mut field = Field::new(leak(f.key), leak(f.label), kind)
                .default(leak(f.default))
                .placeholder(leak(f.placeholder))
                .help(leak(f.help))
                .options(options);
            field.required = f.required;
            fields.push(field);
        }

        // Tools.
        let mut names = HashSet::new();
        let mut tools = Vec::new();
        for t in m.tools {
            if !ident(&t.name, 40, true) {
                return Err(format!(
                    "tool name `{}` must be lowercase letters, digits and _.",
                    t.name
                ));
            }
            if !names.insert(t.name.clone()) {
                return Err(format!("tool `{}` appears twice.", t.name));
            }
            text(&format!("title of `{}`", t.name), &t.title, 60, false)?;
            text(
                &format!("description of `{}`", t.name),
                &t.description,
                1000,
                true,
            )?;
            let access = match t.access.as_str() {
                "read" => Access::Read,
                "change" => Access::Change,
                "send" => Access::Send,
                other => {
                    return Err(format!(
                        "tool `{}`: access `{other}` is not read, change or send.",
                        t.name
                    ))
                }
            };
            let (params, schema) = compile_params(t.params, &t.name)?;
            let scope = Scope {
                fields: &keys,
                params: &params,
            };
            let http = compile_http(t.http, &scope, Some(access), &format!("tool `{}`", t.name))?;
            tools.push(ToolDef {
                name: leak(format!("{}_{}", m.id, t.name)),
                title: leak(t.title),
                description: leak(t.description),
                schema,
                access,
                params,
                http,
            });
        }
        let test = match m.test {
            None => None,
            Some(raw) => {
                let scope = Scope {
                    fields: &keys,
                    params: &[],
                };
                Some(compile_http(raw, &scope, None, "[test]")?)
            }
        };
        if let Some(t) = &test {
            if t.method != reqwest::Method::GET {
                return Err("[test]: the test request must be a GET.".into());
            }
        }

        Ok(Self {
            id: leak(m.id),
            name: leak(m.name),
            description: leak(m.description),
            guide: leak(m.guide),
            fields,
            tools,
            test,
            hosts: hosts.clone(),
            meta: PluginMeta {
                source,
                publisher: m.publisher,
                version: m.version,
                hosts,
                command: String::new(),
                hash,
                path: path.display().to_string(),
            },
        })
    }
}
