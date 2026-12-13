//! `mcp.toml` as written, and checking it.

use super::{leak, McpServer, MANIFEST};
use crate::connectors::plugin::{PluginMeta, Source};
use crate::connectors::{Field, Kind};
use serde::Deserialize;
use std::{collections::BTreeMap, collections::HashSet, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    id: String,
    name: String,
    description: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    publisher: String,
    /// What the system prompt tells the model about using this server.
    #[serde(default)]
    guide: String,
    /// The program to run (`npx`, `uvx`, a path…).
    command: String,
    #[serde(default)]
    args: Vec<String>,
    /// Environment variables for the program. Values may use `{{key}}`.
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    fields: Vec<FieldRaw>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FieldRaw {
    key: String,
    label: String,
    #[serde(default = "text_kind")]
    kind: String,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    default: String,
    #[serde(default)]
    placeholder: String,
    #[serde(default)]
    help: String,
    #[serde(default)]
    options: Vec<String>,
}

fn text_kind() -> String {
    "text".into()
}

fn ident(s: &str, max: usize) -> bool {
    let mut chars = s.chars();
    s.len() <= max
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn text(what: &str, s: &str, max: usize) -> Result<(), String> {
    if s.trim().is_empty() {
        return Err(format!("{what} is empty."));
    }
    if s.chars().count() > max {
        return Err(format!("{what} is longer than {max} characters."));
    }
    Ok(())
}

/// The `{{key}}` names a string uses.
fn keys_used(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(a) = rest.find("{{") {
        let Some(b) = rest[a..].find("}}") else { break };
        out.push(rest[a + 2..a + b].trim());
        rest = &rest[a + b + 2..];
    }
    out
}

pub(super) fn compile(
    text_in: &str,
    hash: String,
    source: Source,
    path: &Path,
) -> Result<McpServer, String> {
    let m: Raw = toml::from_str(text_in).map_err(|e| format!("{MANIFEST}: {e}"))?;
    if !ident(&m.id, 24) {
        return Err(format!(
            "id `{}` must be lowercase letters, digits and _ (at most 24).",
            m.id
        ));
    }
    text("name", &m.name, 40)?;
    text("description", &m.description, 300)?;
    text("command", &m.command, 300)?;
    if m.guide.chars().count() > 2000 {
        return Err("guide is longer than 2000 characters.".into());
    }

    let mut fields = Vec::new();
    let mut keys = HashSet::new();
    for f in m.fields {
        if !ident(&f.key, 40) {
            return Err(format!(
                "field key `{}` must be lowercase letters, digits and _.",
                f.key
            ));
        }
        if !keys.insert(f.key.clone()) {
            return Err(format!("field `{}` appears twice.", f.key));
        }
        let kind = match f.kind.as_str() {
            "text" => Kind::Text,
            "number" => Kind::Number,
            "password" => Kind::Password,
            "select" => Kind::Select,
            "bool" => Kind::Bool,
            other => return Err(format!("field `{}`: unknown kind `{other}`.", f.key)),
        };
        text(&format!("label of `{}`", f.key), &f.label, 60)?;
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
    for s in m.args.iter().chain(m.env.values()) {
        for k in keys_used(s) {
            if !keys.contains(k) {
                return Err(format!("`{{{{{k}}}}}` is not one of the fields."));
            }
        }
    }
    for k in m.env.keys() {
        if k.is_empty() || k.contains(['=', '\0']) {
            return Err(format!("`{k}` is not a name for an environment variable."));
        }
    }

    let command_line = std::iter::once(m.command.as_str())
        .chain(m.args.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join(" ");
    let guide = if m.guide.trim().is_empty() {
        format!("{} (an MCP server).", m.description.trim())
    } else {
        m.guide
    };
    Ok(McpServer {
        id: leak(m.id),
        name: leak(m.name),
        description: leak(m.description),
        guide: leak(guide),
        fields,
        command: m.command,
        args: m.args,
        env: m.env.into_iter().collect(),
        meta: PluginMeta {
            source,
            publisher: m.publisher,
            version: m.version,
            hosts: Vec::new(),
            command: command_line,
            hash,
            path: path.display().to_string(),
        },
        running: Default::default(),
        tools: Default::default(),
        listed: Default::default(),
        failed: Default::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const OK: &str = r#"
id = "files"
name = "Files"
description = "Reads files."
command = "npx"
args = ["-y", "server", "{{folder}}"]
[env]
TOKEN = "{{token}}"
[[fields]]
key = "folder"
label = "Folder"
required = true
[[fields]]
key = "token"
label = "Token"
kind = "password"
"#;

    fn build(text: &str) -> Result<McpServer, String> {
        compile(text, "h".into(), Source::User, Path::new("mcp.toml"))
    }

    #[test]
    fn compiles_and_checks_templates() {
        let s = build(OK).unwrap();
        assert_eq!(s.meta.command, "npx -y server {{folder}}");
        assert!(build(&OK.replace("{{folder}}", "{{nope}}")).is_err());
        assert!(build(&OK.replace("files", "Files")).is_err());
        assert!(build(&OK.replace("command = \"npx\"", "command = \"\"")).is_err());
        assert!(build(&format!("{OK}\nsurprise = 1")).is_err());
    }
}
