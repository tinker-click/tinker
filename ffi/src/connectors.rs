//! The desktop's connectors on iOS and Android (`tinker_core::connectors`): SQLite,
//! Postgres and SQL Server databases, email (IMAP and SMTP) and an organization's
//! plugins (`connector.toml`). The app keeps each connector's settings in the
//! library as the desktop does (`connector_values`, secrets sealed by the vault
//! under `<id>/<field>`); here are the rules for them (`connector_decode`,
//! `connector_encode`), the tools, and the calls. The app asks before a call
//! (`connector_describe`, `connector_needs_no_approval`).

use crate::{failed, CoreError};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::RwLock;
use tinker_core::connectors::{self, plugin, Access, Connector, Kind, Values};
use tinker_core::vault;

static EMAIL: connectors::email::Email = connectors::email::Email;
static SQLITE: connectors::sqlite::Sqlite = connectors::sqlite::Sqlite;
static POSTGRES: connectors::postgres::Postgres = connectors::postgres::Postgres;
static SQLSERVER: connectors::sqlserver::SqlServer = connectors::sqlserver::SqlServer;

/// The plugins found by the last `plugins_scan`.
static PLUGINS: RwLock<Vec<&'static dyn Connector>> = RwLock::new(Vec::new());

fn builtin() -> [&'static dyn Connector; 4] {
    [&EMAIL, &SQLITE, &POSTGRES, &SQLSERVER]
}

fn all() -> Vec<&'static dyn Connector> {
    let mut v = builtin().to_vec();
    v.extend(PLUGINS.read().unwrap().iter().copied());
    v
}

pub(crate) fn get(id: &str) -> Result<&'static dyn Connector, CoreError> {
    all()
        .into_iter()
        .find(|c| c.id() == id)
        .ok_or_else(|| failed(format!("There is no connector {id}.")))
}

fn values_of(json: &str) -> Result<Values, CoreError> {
    if json.trim().is_empty() {
        return Ok(Values::new());
    }
    serde_json::from_str(json).map_err(|e| failed(format!("Bad settings: {e}")))
}

fn json_of(json: &str) -> Result<Value, CoreError> {
    if json.trim().is_empty() {
        return Ok(Value::Object(Default::default()));
    }
    serde_json::from_str(json).map_err(|e| failed(format!("Bad arguments: {e}")))
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Text => "text",
        Kind::Number => "number",
        Kind::Password => "password",
        Kind::Select => "select",
        Kind::Bool => "bool",
    }
}

fn access_name(a: Access) -> &'static str {
    match a {
        Access::Read => "read",
        Access::Change => "change",
        Access::Send => "send",
    }
}

/// A setting of a connector, as its form shows it.
#[derive(Clone, uniffi::Record)]
pub struct ConnectorField {
    pub key: String,
    pub label: String,
    /// `text`, `number`, `password` (hidden, sealed), `select` (one of `options`) or `bool`.
    pub kind: String,
    pub required: bool,
    pub default_value: String,
    pub placeholder: String,
    pub help: String,
    pub options: Vec<String>,
}

/// A tool of a connector.
#[derive(Clone, uniffi::Record)]
pub struct ConnectorToolInfo {
    pub name: String,
    /// The heading of the question before a call.
    pub title: String,
    pub description: String,
    /// Its arguments, a JSON schema.
    pub schema: String,
    /// `read` (asked once a session), `change` (once a session) or `send` (every time, with what is sent).
    pub access: String,
}

/// What a plugin is, for the question before it is turned on.
#[derive(Clone, uniffi::Record)]
pub struct PluginInfo {
    pub publisher: String,
    pub version: String,
    /// The hosts it may call.
    pub hosts: Vec<String>,
    /// The SHA-256 of its manifest: an approval is for this one.
    pub hash: String,
    pub path: String,
}

/// A connector the app can offer.
#[derive(Clone, uniffi::Record)]
pub struct ConnectorInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub fields: Vec<ConnectorField>,
    pub tools: Vec<ConnectorToolInfo>,
    /// Set for a plugin, which needs the person's approval first.
    pub plugin: Option<PluginInfo>,
}

fn info(c: &dyn Connector) -> ConnectorInfo {
    ConnectorInfo {
        id: c.id().into(),
        name: c.name().into(),
        description: c.description().into(),
        fields: c
            .fields()
            .into_iter()
            .map(|f| ConnectorField {
                key: f.key.into(),
                label: f.label.into(),
                kind: kind_name(f.kind).into(),
                required: f.required,
                default_value: f.default.into(),
                placeholder: f.placeholder.into(),
                help: f.help.into(),
                options: f.options.iter().map(|o| o.to_string()).collect(),
            })
            .collect(),
        tools: c.tools().into_iter().map(tool_info).collect(),
        plugin: c.plugin().map(|p| PluginInfo {
            publisher: p.publisher.clone(),
            version: p.version.clone(),
            hosts: p.hosts.clone(),
            hash: p.hash.clone(),
            path: p.path.clone(),
        }),
    }
}

fn tool_info(t: connectors::Tool) -> ConnectorToolInfo {
    ConnectorToolInfo {
        name: t.name.into(),
        title: t.title.into(),
        description: t.description.into(),
        schema: t.schema.to_string(),
        access: access_name(t.access).into(),
    }
}

/// Where the SQLite connector's paths start and where "Create database" puts the
/// databases it makes (`created`; a turn's spreadsheets are in its `attached` folder).
#[uniffi::export]
pub fn connectors_set_folders(home: String, created: String) {
    connectors::sqlite::set_folders(connectors::sqlite::Folders {
        home: PathBuf::from(home),
        created: PathBuf::from(created),
    });
}

/// The connectors there are: the built-in ones, then the plugins found.
#[uniffi::export]
pub fn connector_list() -> Vec<ConnectorInfo> {
    all().into_iter().map(info).collect()
}

/// Look for plugins in `folder` (each in a folder of its own holding a
/// `connector.toml`); they join the list. Answers what was wrong with the ones that are not plugins.
#[uniffi::export]
pub fn plugins_scan(folder: String) -> Vec<String> {
    let dirs = [(PathBuf::from(folder), plugin::Source::User)];
    let (found, problems) = plugin::discover(&dirs, &|id| builtin().iter().any(|c| c.id() == id));
    *PLUGINS.write().unwrap() = found
        .into_iter()
        .map(|p| p as &'static dyn Connector)
        .collect();
    problems
        .into_iter()
        .map(|p| format!("{}: {}", p.path, p.error))
        .collect()
}

/// A connector's settings from the library: `stored` are its rows, secrets still sealed.
#[derive(Clone, uniffi::Record)]
pub struct StoredValue {
    pub key: String,
    pub value: String,
    pub secret: bool,
}

/// The settings a connector is used with.
#[derive(Clone, uniffi::Record)]
pub struct DecodedValues {
    /// Every setting, secrets opened and defaults filled in, as a JSON object.
    pub values: String,
    /// The secrets that could not be opened (sealed with another key): to enter again.
    pub unreadable: Vec<String>,
    /// The required settings still empty, by their labels.
    pub missing: Vec<String>,
}

/// Open a connector's stored settings with the vault's key (base64; none when locked).
#[uniffi::export]
pub fn connector_decode(
    id: String,
    stored: Vec<StoredValue>,
    key: Option<String>,
) -> Result<DecodedValues, CoreError> {
    let c = get(&id)?;
    let key = key.as_deref().and_then(vault::key_from_text);
    let mut values = Values::new();
    let mut unreadable = Vec::new();
    for s in stored {
        if s.secret {
            let opened = key
                .as_ref()
                .ok_or_else(|| "The vault is locked.".to_string())
                .and_then(|k| vault::open_with(k, &format!("{id}/{}", s.key), &s.value));
            match opened {
                Ok(v) => {
                    values.insert(s.key, v);
                }
                Err(_) if key.is_none() => {
                    return Err(failed("The vault is locked. Unlock it in /security."))
                }
                Err(_) => unreadable.push(s.key),
            }
        } else {
            values.insert(s.key, s.value);
        }
    }
    c.upgrade(&mut values);
    for f in c.fields() {
        if !f.default.is_empty() {
            values
                .entry(f.key.to_string())
                .or_insert_with(|| f.default.to_string());
        }
    }
    let missing = missing(c, &values);
    Ok(DecodedValues {
        values: serde_json::to_string(&values).map_err(failed)?,
        unreadable,
        missing,
    })
}

fn missing(c: &dyn Connector, values: &Values) -> Vec<String> {
    c.fields()
        .into_iter()
        .filter(|f| f.required && values.get(f.key).map_or(true, |v| v.trim().is_empty()))
        .map(|f| f.label.to_string())
        .collect()
}

/// The rows to store from what the settings form gave (`input`, a JSON object):
/// each value checked, secrets sealed with the vault's key. A blank secret keeps
/// the stored one (it is not among the rows). `current` is what is stored now
/// (decoded), to check that nothing required is left empty.
#[uniffi::export]
pub fn connector_encode(
    id: String,
    input: String,
    current: String,
    key: Option<String>,
) -> Result<Vec<StoredValue>, CoreError> {
    let c = get(&id)?;
    let input = values_of(&input)?;
    let mut merged = values_of(&current)?;
    let key = key.as_deref().and_then(vault::key_from_text);
    let mut rows = Vec::new();
    for f in c.fields() {
        let Some(raw) = input.get(f.key) else {
            continue;
        };
        let raw = raw.trim();
        match f.kind {
            Kind::Password if raw.is_empty() => continue, // keep what is stored
            Kind::Number if !raw.is_empty() && raw.parse::<u32>().is_err() => {
                return Err(failed(format!("{} must be a number.", f.label)));
            }
            Kind::Select if !raw.is_empty() && !f.options.contains(&raw) => {
                return Err(failed(format!(
                    "{}: choose one of {}.",
                    f.label,
                    f.options.join(", ")
                )));
            }
            Kind::Bool if !matches!(raw, "true" | "false" | "") => {
                return Err(failed(format!("{} must be on or off.", f.label)));
            }
            _ => {}
        }
        let raw = if f.secret() {
            // `current` does not say which stored secrets this device could not open: taken as none.
            c.merge_secret(f.key, merged.get(f.key).map(String::as_str), false, raw)
                .map_err(failed)?
        } else {
            raw.to_string()
        };
        let raw = raw.as_str();
        merged.insert(f.key.to_string(), raw.to_string());
        let value = if f.secret() {
            let k = key
                .as_ref()
                .ok_or_else(|| failed("The vault is locked. Unlock it in /security."))?;
            vault::seal_with(k, &format!("{id}/{}", f.key), raw).map_err(failed)?
        } else {
            raw.to_string()
        };
        rows.push(StoredValue {
            key: f.key.into(),
            value,
            secret: f.secret(),
        });
    }
    // A connector may move values between its fields (a password to another connection).
    for field in c.settle(&mut merged) {
        let Some(f) = c.fields().into_iter().find(|f| f.key == field) else {
            continue;
        };
        let raw = merged.get(field).cloned().unwrap_or_default();
        let value = if f.secret() {
            let k = key
                .as_ref()
                .ok_or_else(|| failed("The vault is locked. Unlock it in /security."))?;
            vault::seal_with(k, &format!("{id}/{field}"), &raw).map_err(failed)?
        } else {
            raw
        };
        rows.retain(|r| r.key != field);
        rows.push(StoredValue {
            key: field.into(),
            value,
            secret: f.secret(),
        });
    }
    let gaps = missing(c, &merged);
    if !gaps.is_empty() {
        return Err(failed(format!("Fill in: {}.", gaps.join(", "))));
    }
    c.validate(&merged).map_err(failed)?;
    Ok(rows)
}

/// Try the settings (`values`, decoded) against the real service.
#[uniffi::export(async_runtime = "tokio")]
pub async fn connector_test(id: String, values: String) -> Result<String, CoreError> {
    let c = get(&id)?;
    let values = values_of(&values)?;
    let gaps = missing(c, &values);
    if !gaps.is_empty() {
        return Err(failed(format!("Fill in: {}.", gaps.join(", "))));
    }
    c.test(&values).await.map_err(failed)
}

/// Run a tool, once the person has allowed it. `args` and the answer are JSON.
#[uniffi::export(async_runtime = "tokio")]
pub async fn connector_call(
    id: String,
    tool: String,
    values: String,
    args: String,
) -> Result<String, CoreError> {
    let c = get(&id)?;
    let values = values_of(&values)?;
    let args = json_of(&args)?;
    let out = c.call(&tool, &values, &args).await.map_err(failed)?;
    Ok(out.to_string())
}

/// The text of the question before a call.
#[uniffi::export]
pub fn connector_describe(id: String, tool: String, args: String) -> String {
    match (get(&id), json_of(&args)) {
        (Ok(c), Ok(args)) => c.describe(&tool, &args),
        _ => format!("{id}: {tool}"),
    }
}

/// A call the person need not confirm (a read of a database made in the app, say).
#[uniffi::export]
pub fn connector_needs_no_approval(id: String, tool: String, values: String, args: String) -> bool {
    let (Ok(c), Ok(values), Ok(args)) = (get(&id), values_of(&values), json_of(&args)) else {
        return false;
    };
    let Some(t) = c.tools().into_iter().find(|t| t.name == tool) else {
        return false;
    };
    c.needs_no_approval(&values, &tool, t.access, &args)
}

/// The connector's lines in the system prompt (the desktop's `prompt_section`): what it is
/// for and its tools, and with privacy on a database's note. `values` are its settings (decoded).
#[uniffi::export]
pub fn connector_prompt_line(id: String, values: String) -> String {
    let (Ok(c), Ok(values)) = (get(&id), values_of(&values)) else {
        return String::new();
    };
    let mut out = format!("- {} ({}): {}\n", c.id(), c.name(), c.guide());
    if tinker_core::privacy::SQL_CONNECTORS.contains(&c.id()) {
        // Each connection has its own privacy.
        for note in tinker_core::privacy::connection_notes(&c.parts(&values)) {
            out.push_str(&format!("  {note}\n"));
        }
    }
    if let Some(note) = c.prompt_note(&values) {
        out.push_str(&format!("  {note}\n"));
    }
    let names: Vec<&str> = c.tools().iter().map(|t| t.name).collect();
    out.push_str(&format!("  Tools: {}\n", names.join(", ")));
    out
}

/// The line for a connector that is not set up: the model sends the person to `/connectors`.
#[uniffi::export]
pub fn connector_not_set_up_line(id: String) -> String {
    match get(&id) {
        Ok(c) => format!(
            "- {} ({}): not set up. If the user asks for something that needs it, tell them to type /connectors; do not ask for credentials in chat.\n",
            c.id(),
            c.name()
        ),
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_sealed_checked_and_opened_again() {
        let key = vault::key_to_text(&vault::random_key());
        let input = r#"{"address":"me@example.com","password":"hunter2","imap_host":"imap.example.com","smtp_host":"smtp.example.com"}"#;
        let rows =
            connector_encode("email".into(), input.into(), "{}".into(), Some(key.clone())).unwrap();
        let pw = rows.iter().find(|r| r.key == "password").unwrap();
        assert!(pw.secret && !pw.value.contains("hunter2"));
        let opened = connector_decode("email".into(), rows.clone(), Some(key)).unwrap();
        let values: Values = serde_json::from_str(&opened.values).unwrap();
        assert_eq!(values["password"], "hunter2");
        assert!(opened.missing.is_empty() && opened.unreadable.is_empty());
        // Another key cannot open it; without one the vault is locked.
        let other = vault::key_to_text(&vault::random_key());
        assert_eq!(
            connector_decode("email".into(), rows.clone(), Some(other))
                .unwrap()
                .unreadable,
            ["password"]
        );
        assert!(connector_decode("email".into(), rows, None).is_err());
        // A secret needs a key, and required settings must be there.
        assert!(connector_encode("email".into(), input.into(), "{}".into(), None).is_err());
        assert!(connector_encode(
            "email".into(),
            r#"{"address":"me@example.com"}"#.into(),
            "{}".into(),
            None
        )
        .is_err());
    }

    #[tokio::test]
    async fn a_sqlite_database_is_read_and_written() {
        let _dir_tmp = tempfile::tempdir().unwrap();
        let dir = _dir_tmp.path().to_path_buf();
        let path = dir.join("notes.sqlite");
        let values = serde_json::json!({ "paths": path.display().to_string(), "create": "true" })
            .to_string();
        connector_call(
            "sqlite".into(),
            "sqlite_execute".into(),
            values.clone(),
            r#"{"sql":"CREATE TABLE notes (text TEXT)"}"#.into(),
        )
        .await
        .unwrap();
        connector_call(
            "sqlite".into(),
            "sqlite_execute".into(),
            values.clone(),
            r#"{"sql":"INSERT INTO notes VALUES (?)","params":["hi"]}"#.into(),
        )
        .await
        .unwrap();
        let rows = connector_call(
            "sqlite".into(),
            "sqlite_query".into(),
            values.clone(),
            r#"{"sql":"SELECT text FROM notes"}"#.into(),
        )
        .await
        .unwrap();
        assert!(rows.contains("hi"), "{rows}");
        assert!(
            connector_call(
                "sqlite".into(),
                "sqlite_query".into(),
                values.clone(),
                r#"{"sql":"DELETE FROM notes"}"#.into()
            )
            .await
            .is_err(),
            "queries are read only"
        );
        assert!(connector_describe(
            "sqlite".into(),
            "sqlite_execute".into(),
            r#"{"sql":"DELETE FROM notes"}"#.into()
        )
        .contains("DELETE"));
        assert!(connector_prompt_line("sqlite".into(), values).contains("sqlite_query"));
    }
}
