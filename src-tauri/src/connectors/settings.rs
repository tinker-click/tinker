//! The `/connectors` settings pages: what they show, and saving, clearing, testing
//! and approving a connector.

use super::{
    all, decode, ensure_approved, get, load, load_all, missing, plugin, stored, Access, Connector,
    ConnectorState, Field, Kind,
};
use crate::state::AppState;
use serde::Serialize;
use std::collections::HashMap;

/// One field as the settings page needs it. Secret values are never sent.
#[derive(Serialize)]
pub struct FieldView {
    #[serde(flatten)]
    pub field: Field,
    /// Current value; empty for secrets.
    pub value: String,
    /// A secret is stored (it is kept when left blank on save).
    pub has_value: bool,
    /// A stored secret that can't be decrypted any more.
    pub unreadable: bool,
}

#[derive(Serialize)]
pub struct ConnectorView {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub configured: bool,
    pub enabled: bool,
    pub ready: bool,
    pub fields: Vec<FieldView>,
    pub tools: Vec<ToolView>,
    /// Only for plugins: where it came from and whether it may be used.
    pub plugin: Option<PluginView>,
}

#[derive(Serialize)]
pub struct ToolView {
    pub name: &'static str,
    pub title: &'static str,
    /// `read`, `change` or `send`.
    pub access: &'static str,
}

#[derive(Serialize)]
pub struct PluginView {
    #[serde(flatten)]
    pub meta: plugin::PluginMeta,
    pub approved: bool,
    /// Approved before, but the manifest is different now.
    pub changed: bool,
    /// What the plugin asks the assistant to do with it, shown on the card.
    pub guide: &'static str,
}

/// The settings page, read afresh from the library (one request with the
/// library on a server). When the library can't be read, every connector
/// shows as not set up, as before; the page's own load reports the error.
pub fn views(state: &AppState) -> Vec<ConnectorView> {
    let mut stored = stored::refresh(state).unwrap_or_else(|e| {
        eprintln!("tenkts: {e}");
        HashMap::new()
    });
    all()
        .into_iter()
        .map(|c| {
            let st = stored.remove(c.id()).unwrap_or_else(|| ConnectorState {
                id: c.id().to_string(),
                ..Default::default()
            });
            view(state, c, st)
        })
        .collect()
}

fn view(state: &AppState, c: &'static dyn Connector, st: ConnectorState) -> ConnectorView {
    let saved = st.enabled;
    let has: Vec<String> = st.values.iter().map(|(k, _, _)| k.clone()).collect();
    let loaded = decode(state, c, st.values);
    // As `is_ready`: approved (plugins), saved, enabled and complete.
    let ready = c
        .plugin()
        .map_or(true, |p| st.approval.as_deref() == Some(p.hash.as_str()))
        && saved == Some(true)
        && loaded.as_ref().is_ok_and(|(v, _)| missing(c, v).is_empty());
    let (values, unreadable) = loaded.unwrap_or_default();
    ConnectorView {
        id: c.id(),
        name: c.name(),
        description: c.description(),
        configured: saved.is_some(),
        enabled: saved.unwrap_or(false),
        ready,
        fields: c
            .fields()
            .into_iter()
            .map(|f| {
                let secret = f.secret();
                let has_value = secret && has.iter().any(|k| k == f.key);
                FieldView {
                    value: if secret {
                        String::new()
                    } else {
                        values.get(f.key).cloned().unwrap_or_default()
                    },
                    has_value,
                    unreadable: unreadable.iter().any(|k| k == f.key),
                    field: f,
                }
            })
            .collect(),
        tools: c
            .tools()
            .iter()
            .map(|t| ToolView {
                name: t.name,
                title: t.title,
                access: match t.access {
                    Access::Read => "read",
                    Access::Change => "change",
                    Access::Send => "send",
                },
            })
            .collect(),
        plugin: c.plugin().map(|p| {
            let approval = st.approval;
            PluginView {
                meta: p.clone(),
                approved: approval.as_deref() == Some(p.hash.as_str()),
                changed: approval.as_ref().is_some_and(|h| *h != p.hash),
                guide: c.guide(),
            }
        }),
    }
}

/// The user approved a plugin as shown on its card. `hash` is the manifest
/// hash the card showed, so a file swapped in the meantime is not approved.
pub fn approve_plugin(state: &AppState, id: &str, hash: &str) -> Result<(), String> {
    let c = get(id).ok_or("Unknown connector.")?;
    let p = c
        .plugin()
        .ok_or("That connector is built in and needs no approval.")?;
    if p.hash != hash {
        return Err("The connector changed while you were reviewing it. Review it again.".into());
    }
    state.cache.set_plugin_approval(id, hash);
    state.connector_settings.forget();
    // Nothing left to ask (every required setting has a default): it is ready
    // now, without a visit to the settings form. Settings saved earlier stay.
    if stored::get(state, id)?.enabled.is_none() {
        let (values, _) = load_all(state, c)?;
        if missing(c, &values).is_empty() {
            let saved = state
                .cache
                .set_connector_values(id, &[])
                .map_err(|e| e.to_string());
            state.connector_settings.forget();
            saved?;
        }
    }
    Ok(())
}

/// What is stored now with the settings page's `input` on top: each value
/// checked, a blank secret kept, a secret holding several values merged. Also
/// the fields that change, by key (secrets still open), with whether each is secret.
fn merge_input(
    state: &AppState,
    c: &dyn Connector,
    input: &HashMap<String, String>,
) -> Result<(super::Values, Vec<(String, bool)>), String> {
    let (mut merged, unreadable) = load_all(state, c)?;
    let fields = c.fields();
    let mut changed: Vec<(String, bool)> = Vec::new();
    for f in &fields {
        let Some(raw) = input.get(f.key) else {
            continue;
        };
        let raw = raw.trim();
        match f.kind {
            Kind::Password if raw.is_empty() => continue, // keep what is stored
            Kind::Number if !raw.is_empty() && raw.parse::<u32>().is_err() => {
                return Err(format!("{} must be a number.", f.label));
            }
            Kind::Select if !raw.is_empty() && !f.options.contains(&raw) => {
                return Err(format!(
                    "{}: choose one of {}.",
                    f.label,
                    f.options.join(", ")
                ));
            }
            Kind::Bool if !matches!(raw, "true" | "false" | "") => {
                return Err(format!("{} must be on or off.", f.label));
            }
            _ => {}
        }
        let raw = if f.secret() {
            let sealed_elsewhere = unreadable.iter().any(|k| k == f.key);
            c.merge_secret(
                f.key,
                merged.get(f.key).map(String::as_str),
                sealed_elsewhere,
                raw,
            )?
        } else {
            raw.to_string()
        };
        merged.insert(f.key.to_string(), raw);
        changed.push((f.key.to_string(), f.secret()));
    }
    // A connector may move values between its fields (a password to another connection).
    for key in c.settle(&mut merged) {
        if let Some(f) = fields.iter().find(|f| f.key == key) {
            if !changed.iter().any(|(k, _)| k == key) {
                changed.push((key.to_string(), f.secret()));
            }
        }
    }
    let gaps = missing(c, &merged);
    if !gaps.is_empty() {
        return Err(format!("Fill in: {}.", gaps.join(", ")));
    }
    c.validate(&merged)?;
    Ok((merged, changed))
}

/// Save settings from the settings page. A blank secret keeps the stored one.
pub fn save(
    state: &AppState,
    id: &str,
    input: &HashMap<String, String>,
    enabled: bool,
) -> Result<(), String> {
    let c = get(id).ok_or("Unknown connector.")?;
    ensure_approved(state, c)?;
    let (merged, changed) = merge_input(state, c, input)?;
    let mut changes: Vec<(String, String, bool)> = Vec::new();
    for (key, secret) in changed {
        let raw = merged.get(&key).cloned().unwrap_or_default();
        let stored = if secret {
            state.vault.seal(&format!("{}/{key}", c.id()), &raw)?
        } else {
            raw
        };
        changes.push((key, stored, secret));
    }
    let saved = state
        .cache
        .set_connector_values(c.id(), &changes)
        .map_err(|e| e.to_string());
    if saved.is_ok() {
        state.cache.set_connector_enabled(c.id(), enabled);
    }
    state.connector_settings.forget();
    saved
}

/// Turn a saved connector on or off.
pub fn set_enabled(state: &AppState, id: &str, enabled: bool) -> Result<(), String> {
    if stored::get(state, id)?.enabled.is_none() {
        return Err("Set the connector up first.".into());
    }
    state.cache.set_connector_enabled(id, enabled);
    state.connector_settings.forget();
    Ok(())
}

/// Forget a connector and everything saved for it (a plugin's approval too).
pub fn clear(state: &AppState, id: &str) -> Result<(), String> {
    get(id).ok_or("Unknown connector.")?;
    state.cache.delete_connector(id);
    state.connector_settings.forget();
    Ok(())
}

/// Test the saved settings against the real service, or with `draft` (the
/// settings page's values, not saved) on top of them. `connection` tests one
/// connection of a connector that has several (SQL Server).
pub async fn test(
    state: &AppState,
    id: &str,
    connection: Option<&str>,
    draft: Option<&HashMap<String, String>>,
) -> Result<String, String> {
    let c = get(id).ok_or("Unknown connector.")?;
    ensure_approved(state, c)?;
    let values = match draft {
        Some(input) => merge_input(state, c, input)?.0,
        None => {
            if stored::get(state, id)?.enabled.is_none() {
                return Err("Save the settings first.".into());
            }
            let values = load(state, c)?;
            let gaps = missing(c, &values);
            if !gaps.is_empty() {
                return Err(format!("Fill in: {}.", gaps.join(", ")));
            }
            values
        }
    };
    let result = match connection.map(str::trim).filter(|n| !n.is_empty()) {
        Some(name) => c.test_connection(&values, name).await,
        None => c.test(&values).await,
    };
    // A password saved on another computer was left out: say so, it is likely why it failed.
    result.map_err(|e| {
        let (_, unreadable) = load_all(state, c).unwrap_or_default();
        if unreadable.is_empty() {
            e
        } else {
            format!("{e} {UNREADABLE_HINT}")
        }
    })
}

/// Why a password that is saved may still not be used here.
const UNREADABLE_HINT: &str = "(A password saved for this connector can't be opened on this computer: it was saved on another one. Enter it again, or set a vault password in /security on each computer.)";
