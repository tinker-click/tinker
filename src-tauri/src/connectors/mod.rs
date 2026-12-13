//! Connectors: integrations with outside services (email today; calendars,
//! chat, storage… later) that the model and the apps it builds can use.
//!
//! A connector is a small module that declares
//!
//! - its **configuration fields** (shown by `/connectors` as a form, saved in
//!   the library database; password-like fields are sealed by `vault.rs`), and
//! - its **tools** (`email_list_messages`, …), which become model tools and
//!   `tinker.connector(id, tool, args)` calls in generated apps once the
//!   connector is configured and enabled.
//!
//! Credentials never reach the model or the generated page: they are read
//! from the database inside the Rust process when a tool runs.
//!
//! There are two ways to add a connector. A built-in one implements
//! [`Connector`] in a new file and is listed in [`builtin`]. An organization's
//! own connector is a plugin: a `connector.toml` in a plugin folder (see
//! `plugin.rs`), loaded at startup and by [`reload_plugins`], and usable only
//! after the user approves it.

pub mod apps;
pub mod mcp;
mod settings;
pub mod sqlite;
pub mod stored;

pub use tinker_core::connectors::{
    email, plugin, postgres, sqlserver, Access, Connector, Field, Kind, Tool, Values,
};

pub use settings::{approve_plugin, clear, save, set_enabled, test, views, ConnectorView};
pub use stored::Stored;
use tenkts_store::model::ConnectorState;

use crate::{llm::ToolSpec, state::AppState};
use serde_json::{json, Value};
use std::sync::RwLock;

static APPS: apps::Apps = apps::Apps;

static EMAIL: email::Email = email::Email;

static SQLITE: sqlite::Sqlite = sqlite::Sqlite;

static POSTGRES: postgres::Postgres = postgres::Postgres;

static SQLSERVER: sqlserver::SqlServer = sqlserver::SqlServer;

/// The connectors that ship with TenKts. Add new built-in ones here.
pub fn builtin() -> [&'static dyn Connector; 5] {
    [&EMAIL, &SQLITE, &POSTGRES, &SQLSERVER, &APPS]
}

/// Plugins found by the last scan, and what was wrong with the ones that were not.
static PLUGINS: RwLock<Vec<&'static dyn Connector>> = RwLock::new(Vec::new());

static PROBLEMS: RwLock<Vec<plugin::Problem>> = RwLock::new(Vec::new());

/// Every connector TenKts knows: built-in ones first, then plugins.
pub fn all() -> Vec<&'static dyn Connector> {
    let mut v: Vec<&'static dyn Connector> = builtin().to_vec();
    v.extend(PLUGINS.read().unwrap().iter().copied());
    v
}

/// `op` is a connector call the person need not confirm (see
/// `Connector::needs_no_approval`).
pub fn call_needs_no_approval(state: &AppState, op: &crate::tools::SysOp) -> bool {
    let crate::tools::SysOp::Connector {
        connector,
        tool,
        access,
        args,
        ..
    } = op
    else {
        return false;
    };
    let Some(c) = get(connector) else {
        return false;
    };
    load(state, c).is_ok_and(|values| c.needs_no_approval(&values, tool, *access, args))
}

pub fn get(id: &str) -> Option<&'static dyn Connector> {
    all().into_iter().find(|c| c.id() == id)
}

/// Where plugins are looked for, machine-wide first so that what IT deploys
/// wins over a user's own plugin with the same id.
pub fn plugin_dirs() -> Vec<(std::path::PathBuf, plugin::Source)> {
    let machine = if cfg!(windows) {
        std::env::var_os("ProgramData").map(|d| {
            std::path::PathBuf::from(d)
                .join("TenKts")
                .join("connectors")
        })
    } else if cfg!(target_os = "macos") {
        Some(std::path::PathBuf::from(
            "/Library/Application Support/TenKts/connectors",
        ))
    } else {
        Some(std::path::PathBuf::from("/etc/tenkts/connectors"))
    };
    let user = crate::config::home_override()
        .or_else(|| dirs::data_dir().map(crate::config::app_dir_in))
        .map(|d| d.join("connectors"));
    machine
        .map(|d| (d, plugin::Source::Machine))
        .into_iter()
        .chain(user.map(|d| (d, plugin::Source::User)))
        .collect()
}

/// Scan the plugin folders again (at startup, and when the user asks).
pub fn reload_plugins() {
    let (found, problems) =
        plugin::discover(&plugin_dirs(), &|id| builtin().iter().any(|c| c.id() == id));
    let mut found: Vec<&'static dyn Connector> = found
        .into_iter()
        .map(|p| p as &'static dyn Connector)
        .collect();
    let mut problems = problems;
    let taken: Vec<&str> = found.iter().map(|c| c.id()).collect();
    let (servers, more) = mcp::discover(&plugin_dirs(), &|id| {
        builtin().iter().any(|c| c.id() == id) || taken.contains(&id)
    });
    found.extend(servers);
    problems.extend(more);
    *PLUGINS.write().unwrap() = found;
    *PROBLEMS.write().unwrap() = problems;
}

pub fn plugin_problems() -> Vec<plugin::Problem> {
    PROBLEMS.read().unwrap().clone()
}

/// The connector and tool a tool name belongs to.
pub fn find_tool(name: &str) -> Option<(&'static dyn Connector, Tool)> {
    all().into_iter().find_map(|c| {
        c.tools()
            .into_iter()
            .find(|t| t.name == name)
            .map(|t| (c, t))
    })
}

/// Saved, decrypted settings, or why the connector can't be used.
pub fn load(state: &AppState, c: &dyn Connector) -> Result<Values, String> {
    let (values, _) = load_all(state, c)?;
    Ok(values)
}

/// Like `load`, and also says which secret fields are set but can't be read
/// (sealed under another key), so the settings page can ask for them again.
fn load_all(state: &AppState, c: &dyn Connector) -> Result<(Values, Vec<String>), String> {
    decode(state, c, stored::get(state, c.id())?.values)
}

/// `load_all` for values already read from the store.
fn decode(
    state: &AppState,
    c: &dyn Connector,
    stored: Vec<(String, String, bool)>,
) -> Result<(Values, Vec<String>), String> {
    let fields = c.fields();
    let mut values = Values::new();
    let mut unreadable = Vec::new();
    for (key, value, secret) in stored {
        if secret {
            match state.vault.open(&format!("{}/{key}", c.id()), &value) {
                Ok(v) => {
                    values.insert(key, v);
                }
                Err(e) if state.vault.status(&state.cache).locked => return Err(e),
                Err(_) => unreadable.push(key),
            }
        } else {
            values.insert(key, value);
        }
    }
    c.upgrade(&mut values);
    for f in &fields {
        if !f.default.is_empty() {
            values
                .entry(f.key.to_string())
                .or_insert_with(|| f.default.to_string());
        }
    }
    Ok((values, unreadable))
}

fn missing(c: &dyn Connector, values: &Values) -> Vec<&'static str> {
    c.fields()
        .into_iter()
        .filter(|f| f.required && values.get(f.key).map_or(true, |v| v.trim().is_empty()))
        .map(|f| f.label)
        .collect()
}

/// A plugin must be approved, in the form it has now.
fn ensure_approved(state: &AppState, c: &dyn Connector) -> Result<(), String> {
    let Some(p) = c.plugin() else {
        return Ok(());
    };
    match stored::get(state, c.id())?.approval {
        Some(h) if h == p.hash => Ok(()),
        Some(_) => Err(format!(
            "The {} connector has changed since it was approved. Ask the user to review it with /connectors.",
            c.name()
        )),
        None => Err(format!(
            "The {} connector has not been approved yet. Ask the user to review it with /connectors.",
            c.name()
        )),
    }
}

/// Settings for running a tool: the connector must be approved (plugins),
/// saved, enabled and complete.
pub fn runtime(state: &AppState, c: &dyn Connector) -> Result<Values, String> {
    ensure_approved(state, c)?;
    match stored::get(state, c.id())?.enabled {
        None => {
            return Err(format!(
                "The {} connector is not set up. Ask the user to type /connectors to configure it.",
                c.name()
            ))
        }
        Some(false) => {
            return Err(format!(
                "The {} connector is turned off. Ask the user to turn it on with /connectors.",
                c.name()
            ))
        }
        Some(true) => {}
    }
    let values = load(state, c)?;
    let gaps = missing(c, &values);
    if !gaps.is_empty() {
        return Err(format!(
            "The {} connector is missing: {}. Ask the user to complete it with /connectors.",
            c.name(),
            gaps.join(", ")
        ));
    }
    Ok(values)
}

/// A connector is usable by the model when it is saved, enabled and complete.
pub fn is_ready(state: &AppState, c: &dyn Connector) -> bool {
    runtime(state, c).is_ok()
}

/// Start the ready connectors whose tools are not known yet (MCP servers), so
/// that `specs` can list them. Waits for the first start, which may download
/// the server; later calls return at once.
pub async fn warm(state: &AppState) {
    let cold: Vec<_> = all()
        .into_iter()
        .filter(|c| !c.is_warm())
        .filter_map(|c| runtime(state, c).ok().map(|v| (c, v)))
        .collect();
    futures_util::future::join_all(cold.iter().map(|(c, v)| async move {
        let _ = c.warm(v).await; // a failure is kept by the connector, see `note`
    }))
    .await;
}

/// Tool definitions for the connectors that are ready.
pub fn specs(state: &AppState) -> Vec<ToolSpec> {
    all()
        .into_iter()
        .filter(|c| is_ready(state, *c))
        .flat_map(|c| c.tools())
        .map(|t| ToolSpec {
            name: t.name,
            description: t.description,
            schema: t.schema,
            eager: false,
        })
        .collect()
}

/// The tools of the ready connectors with these ids (`tinker_core::like_app::connectors_used`).
pub fn tool_names(state: &AppState, ids: &[String]) -> Vec<&'static str> {
    all()
        .into_iter()
        .filter(|c| ids.iter().any(|id| id == c.id()) && is_ready(state, *c))
        .flat_map(|c| c.tools())
        .map(|t| t.name)
        .collect()
}

/// Facts for the system prompt: which connectors can be used right now.
pub fn prompt_section(state: &AppState) -> String {
    let mut out = String::new();
    for c in all() {
        if is_ready(state, c) {
            out.push_str(&format!("- {} ({}): {}\n", c.id(), c.name(), c.guide()));
            if crate::privacy::SQL_CONNECTORS.contains(&c.id()) {
                // Each connection has its own privacy.
                let values = load(state, c).unwrap_or_default();
                for note in tinker_core::privacy::connection_notes(&c.parts(&values)) {
                    out.push_str(&format!("  {note}\n"));
                }
            }
            if let Some(note) = load(state, c).ok().and_then(|v| c.prompt_note(&v)) {
                out.push_str(&format!("  {note}\n"));
            }
            // An MCP server is started with these settings, but its tools often
            // need them again as arguments (a repository path, say).
            if c.plugin().is_some_and(|p| !p.command.is_empty()) {
                let values = load(state, c).unwrap_or_default();
                let set: Vec<String> = c
                    .fields()
                    .iter()
                    .filter(|f| !f.secret())
                    .filter_map(|f| {
                        let v = values.get(f.key).filter(|v| !v.trim().is_empty())?;
                        Some(format!("{} = {}", f.label, v))
                    })
                    .collect();
                if !set.is_empty() {
                    out.push_str(&format!("  Set up with: {}\n", set.join("; ")));
                }
            }
            let names: Vec<&str> = c.tools().iter().map(|t| t.name).collect();
            match c.note() {
                Some(note) if names.is_empty() => {
                    out.push_str(&format!("  Not working: {note}\n"));
                }
                _ => out.push_str(&format!("  Tools: {}\n", names.join(", "))),
            }
        } else {
            out.push_str(&format!(
                "- {} ({}): not set up. If the user asks for something that needs it, tell them to type /connectors; do not ask for credentials in chat.\n",
                c.id(),
                c.name()
            ));
        }
    }
    out
}

/// What `tinker.connectors()` returns to apps: never any values.
pub fn summary(state: &AppState) -> Value {
    json!({
        "connectors": all().into_iter().map(|c| json!({
            "id": c.id(),
            "name": c.name(),
            "ready": is_ready(state, c),
            "tools": c.tools().iter().map(|t| json!({
                "name": t.name,
                "description": t.description,
                "schema": t.schema,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>()
    })
}

/// Run a tool, after the user has approved it.
pub async fn call(
    state: &AppState,
    c: &'static dyn Connector,
    tool: &str,
    args: &Value,
) -> Result<Value, String> {
    let values = runtime(state, c)?;
    // A placeholder the model saw (privacy) stands for a real value here,
    // whether the model or an app it wrote passes it on.
    if crate::privacy::SQL_CONNECTORS.contains(&c.id()) {
        let args = crate::privacy::detokenize(state, args)?;
        return c.call(tool, &values, &args).await;
    }
    // The app library works on TenKts' own data.
    if c.id() == apps::Apps.id() {
        return apps::Apps.call_local(state, tool, &values, args).await;
    }
    c.call(tool, &values, args).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn saves_secrets_sealed_and_keeps_them_on_blank() {
        let state = AppState::for_test();
        let mut input: HashMap<String, String> = [
            ("address", "me@example.com"),
            ("password", "hunter2"),
            ("imap_host", "imap.example.com"),
            ("smtp_host", "smtp.example.com"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();

        // Required fields and bad values are refused; nothing is saved.
        let mut missing = input.clone();
        missing.remove("imap_host");
        assert!(save(&state, "email", &missing, true)
            .unwrap_err()
            .contains("IMAP server"));
        assert!(state.cache.connector_enabled("email").is_none());
        let mut bad_port = input.clone();
        bad_port.insert("imap_port".into(), "abc".into());
        assert!(save(&state, "email", &bad_port, true).is_err());
        assert!(save(&state, "nope", &input, true).is_err());

        save(&state, "email", &input, true).unwrap();
        let stored = state.cache.connector_values("email");
        let pw = stored.iter().find(|(k, _, _)| k == "password").unwrap();
        assert!(pw.2 && !pw.1.contains("hunter2"), "password must be sealed");
        let host = stored.iter().find(|(k, _, _)| k == "imap_host").unwrap();
        assert_eq!(host.1, "imap.example.com");

        // Defaults fill in; the password round-trips.
        let values = runtime(&state, get("email").unwrap()).unwrap();
        assert_eq!(values["password"], "hunter2");
        assert_eq!(values["imap_port"], "993");

        // The settings page never receives the secret, and a blank keeps it.
        let v = &views(&state)[0];
        let f = v.fields.iter().find(|f| f.field.key == "password").unwrap();
        assert!(f.value.is_empty() && f.has_value);
        input.insert("password".into(), String::new());
        input.insert("display_name".into(), "Me".into());
        save(&state, "email", &input, true).unwrap();
        assert_eq!(
            load(&state, get("email").unwrap()).unwrap()["password"],
            "hunter2"
        );

        // Turning it off stops the tools; removing it forgets everything.
        assert!(specs(&state).iter().any(|s| s.name == "email_send"));
        set_enabled(&state, "email", false).unwrap();
        assert!(specs(&state).is_empty());
        assert!(runtime(&state, get("email").unwrap())
            .unwrap_err()
            .contains("turned off"));
        clear(&state, "email").unwrap();
        assert!(state.cache.connector_values("email").is_empty());
        assert!(runtime(&state, get("email").unwrap())
            .unwrap_err()
            .contains("not set up"));
    }

    #[test]
    fn tool_names_are_unique_and_prefixed() {
        let mut seen = std::collections::HashSet::new();
        for c in all() {
            for t in c.tools() {
                assert!(t.name.starts_with(&format!("{}_", c.id())), "{}", t.name);
                assert!(seen.insert(t.name), "duplicate tool {}", t.name);
                assert!(find_tool(t.name).is_some());
            }
            // Secrets must be password fields; keys are unique.
            let keys: std::collections::HashSet<_> = c.fields().iter().map(|f| f.key).collect();
            assert_eq!(keys.len(), c.fields().len());
        }
    }

    const PLUGIN: &str = r#"
id = "approvaltest"
name = "Approval test"
description = "Used by the tests."
guide = "a test connector."
allowed_hosts = ["127.0.0.1"]

[[fields]]
key = "base_url"
label = "Server"
required = true

[[tools]]
name = "ping"
title = "Ping"
description = "Ping."
[tools.http]
url = "{{base_url}}/ping"
"#;

    fn plugin_connector(hash_of: &str) -> &'static dyn Connector {
        let p =
            plugin::HttpPlugin::compile_for_test(&PLUGIN.replace("Used by the tests.", hash_of));
        let c: &'static dyn Connector = plugin::PluginRef::new(Box::leak(Box::new(p)));
        let mut list = PLUGINS.write().unwrap();
        list.retain(|x| x.id() != c.id());
        list.push(c);
        c
    }

    #[test]
    fn plugins_need_approval_for_their_current_manifest() {
        let state = AppState::for_test();
        let input: HashMap<String, String> =
            [("base_url".to_string(), "http://127.0.0.1:1".to_string())].into();

        let c = plugin_connector("v1");
        let hash = c.plugin().unwrap().hash.clone();

        // Nothing works before approval: no setup, no tools, not in the prompt as usable.
        assert!(save(&state, "approvaltest", &input, true)
            .unwrap_err()
            .contains("not been approved"));
        assert!(state.cache.connector_enabled("approvaltest").is_none());
        assert!(runtime(&state, c)
            .unwrap_err()
            .contains("not been approved"));
        assert!(
            !views(&state)
                .iter()
                .find(|v| v.id == "approvaltest")
                .unwrap()
                .plugin
                .as_ref()
                .unwrap()
                .approved
        );

        // Approving a different manifest than the one shown is refused.
        assert!(approve_plugin(&state, "approvaltest", "0000").is_err());
        assert!(approve_plugin(&state, "email", &hash).is_err());
        approve_plugin(&state, "approvaltest", &hash).unwrap();
        // base_url is required and has no default: still to be filled in.
        assert!(state.cache.connector_enabled("approvaltest").is_none());
        save(&state, "approvaltest", &input, true).unwrap();
        assert!(runtime(&state, c).is_ok());
        assert!(specs(&state).iter().any(|s| s.name == "approvaltest_ping"));
        assert!(prompt_section(&state).contains("approvaltest (Approval test): a test connector."));

        // The file changes: approval no longer holds until it is given again.
        let c = plugin_connector("v2");
        assert_ne!(c.plugin().unwrap().hash, hash);
        assert!(runtime(&state, c).unwrap_err().contains("changed since"));
        assert!(specs(&state).iter().all(|s| s.name != "approvaltest_ping"));
        let v = views(&state);
        let v = v
            .iter()
            .find(|v| v.id == "approvaltest")
            .unwrap()
            .plugin
            .as_ref()
            .unwrap();
        assert!(!v.approved && v.changed);
        approve_plugin(&state, "approvaltest", &c.plugin().unwrap().hash.clone()).unwrap();
        assert!(runtime(&state, c).is_ok());

        // Removing it forgets the approval as well.
        clear(&state, "approvaltest").unwrap();
        assert!(state.cache.plugin_approval("approvaltest").is_none());
        PLUGINS
            .write()
            .unwrap()
            .retain(|x| x.id() != "approvaltest");
    }

    #[test]
    fn a_plugin_with_nothing_to_fill_in_is_ready_once_approved() {
        let state = AppState::for_test();
        let text = PLUGIN.replace("approvaltest", "readyontest").replace(
            "required = true",
            "required = true
default = \"http://127.0.0.1:1\"",
        );
        let p = plugin::HttpPlugin::compile_for_test(&text);
        let c: &'static dyn Connector = plugin::PluginRef::new(Box::leak(Box::new(p)));
        PLUGINS.write().unwrap().push(c);

        assert!(!is_ready(&state, c));
        approve_plugin(&state, "readyontest", &c.plugin().unwrap().hash.clone()).unwrap();
        assert!(is_ready(&state, c));
        assert!(specs(&state).iter().any(|s| s.name == "readyontest_ping"));
        // A later approval does not undo what the user chose.
        set_enabled(&state, "readyontest", false).unwrap();
        approve_plugin(&state, "readyontest", &c.plugin().unwrap().hash.clone()).unwrap();
        assert!(!is_ready(&state, c));
        PLUGINS.write().unwrap().retain(|x| x.id() != "readyontest");
    }
}
