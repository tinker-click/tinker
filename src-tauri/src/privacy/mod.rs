//! Privacy for the database connectors: what the AI model may see of the
//! data. It is set for each database connector (`privacy` in its settings):
//!
//! - **off**: query results reach the model as they are (the default);
//! - **pseudonymize**: personal data in results is replaced by placeholders
//!   (`[name-1a2b3c4d]`) that stand for one real value each and turn back
//!   into it on this computer, in `params` of later calls and in the text the
//!   user reads;
//! - **private**: the model sees the structure and a summary of each column,
//!   never rows, plus aggregates whose groups are big enough.
//!
//! Apps on screen are not affected: their own `tinker.connector` calls get the
//! real data.
//!
//! While any database has privacy on, everything else sent to a remote model
//! (the prompt, every tool result, an app's `tinker.ask`) goes through the
//! scrubber (`scrub.rs`), which masks known real values and what the detectors
//! recognise; a model on this computer (`is_remote`) is spared that. Each
//! text is scrubbed once, when it enters the conversation, so what was sent
//! stays the same from turn to turn (and the provider's prompt cache keeps
//! working).

use tinker_core::privacy::tokens::{Tokens, TAG};
pub use tinker_core::privacy::{
    is_remote, is_remote_url, mask, policy, SQL_CONNECTORS,
};
use tinker_core::privacy::{log, scrub, Crypt, Session};

use crate::connectors;
use crate::state::AppState;
use crate::tools::SysOp;
use mask::{Mode, Policy};
use serde_json::{json, Value};
use std::sync::{LazyLock, Mutex};

/// A ready database connector's settings.
fn settings_of(
    state: &AppState,
    connector: &str,
) -> Option<(&'static dyn connectors::Connector, connectors::Values)> {
    if !SQL_CONNECTORS.contains(&connector) {
        return None;
    }
    let c = connectors::get(connector)?;
    if !connectors::is_ready(state, c) {
        return None;
    }
    Some((c, connectors::load(state, c).ok()?))
}

/// Is privacy on for any of this database connector's connections?
fn is_on(state: &AppState, connector: &str) -> bool {
    settings_of(state, connector)
        .is_some_and(|(c, v)| tinker_core::privacy::any_part_on(&c.parts(&v)))
}

/// The privacy of the connection a call with `args` uses, when it is on.
fn policy_of(state: &AppState, connector: &str, args: &Value) -> Option<Policy> {
    let (c, values) = settings_of(state, connector)?;
    let p = policy(&c.part_values(&values, args));
    (p.mode != Mode::Off).then_some(p)
}

/// Is privacy on for any database the model can use?
pub fn any_on(state: &AppState) -> bool {
    SQL_CONNECTORS.iter().any(|c| is_on(state, c))
}

/// Should text sent to this model go through the scrubber?
pub fn guards(state: &AppState, client: &tinker_core::llm::Client) -> bool {
    is_remote(client) && any_on(state)
}

/// Should text sent to this address (the prompt clarifier's) go through the
/// scrubber?
pub fn guards_endpoint(state: &AppState, endpoint: &str) -> bool {
    is_remote_url(endpoint) && any_on(state)
}

/// The placeholders, the values seen and the databases' structure, for this computer.
static SESSION: LazyLock<Mutex<Session>> = LazyLock::new(|| {
    Mutex::new(Session::new(
        crate::state::data_dir().join("privacy.sqlite"),
    ))
});

/// Run `f` with the session, its placeholders sealed with the vault.
fn with_session<R>(state: &AppState, f: impl FnOnce(&mut Session, Crypt, Crypt) -> R) -> R {
    let mut session = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    // The data folder can be moved for a run or a test.
    session.set_path(crate::state::data_dir().join("privacy.sqlite"));
    let seal = |aad: &str, plain: &str| state.vault.seal(aad, plain);
    let open = |aad: &str, sealed: &str| state.vault.open(aad, sealed);
    f(&mut session, &seal, &open)
}

/// Text for a remote model with its personal data masked. An error when the
/// placeholders can't be opened: then nothing should be sent.
pub fn scrub(state: &AppState, text: &str) -> Result<String, String> {
    with_session(state, |s, seal, open| s.scrub(seal, open, text))
}

/// Keep what was just sent to a model elsewhere in the privacy log. `kind`
/// is `request`, `tool`, `app`, `chat`, `name` or `explain` (`clarifier` comes
/// from `log_clarifier`); `source` names the tool.
pub fn record(
    state: &AppState,
    task: crate::state::TaskId,
    kind: &str,
    source: &str,
    client: &tinker_core::llm::Client,
    text: &str,
) {
    let model = format!("{}/{}", client.provider.key(), client.model);
    record_for(state, task, kind, source, &model, text);
}

/// `record`, with the model named as it is in the log (`provider/model`).
fn record_for(
    state: &AppState,
    task: crate::state::TaskId,
    kind: &str,
    source: &str,
    model: &str,
    text: &str,
) {
    let sent = log::Sent {
        task,
        kind,
        source,
        model,
        text,
    };
    if let Err(e) = with_session(state, |s, seal, open| s.record(seal, open, &sent)) {
        eprintln!("TenKts: could not write the privacy log: {e}");
    }
}

/// Keep each question sent to a prompt clarifier elsewhere in the privacy log
/// while privacy is on (kind `clarifier`, `source` what it was asked for).
/// Its questions are not tied to one task: they are logged under task 0.
pub fn log_clarifier(app: tauri::AppHandle) {
    use tauri::Manager;
    tinker_core::clarify::on_sent(move |endpoint, model, asking, body| {
        let state = app.state::<AppState>();
        if !guards_endpoint(&state, endpoint) {
            return;
        }
        let text = serde_json::to_string_pretty(body).unwrap_or_default();
        record_for(
            &state,
            0,
            "clarifier",
            asking,
            &format!("clarifier/{model}"),
            &text,
        );
    });
}

/// The privacy log, newest first, for `/privacy-log`.
pub fn log_list(state: &AppState) -> Result<Value, String> {
    let on = any_on(state);
    with_session(state, |s, seal, open| s.log_list(seal, open, on))
}

/// One entry of the privacy log with its text, the real values put back
/// when `reveal` is asked (for the screen only).
pub fn log_entry(state: &AppState, id: i64, reveal: bool) -> Result<Value, String> {
    with_session(state, |s, seal, open| s.log_entry(seal, open, id, reveal))
}

/// The ids of the log's entries whose text has `query` in it, as sent or as
/// a placeholder's real value.
pub fn log_search(state: &AppState, query: &str) -> Result<Vec<i64>, String> {
    with_session(state, |s, seal, open| s.log_search(seal, open, query))
}

pub fn log_clear(state: &AppState) -> Result<(), String> {
    with_session(state, |s, seal, open| s.log_clear(seal, open))
}

/// Text from the model with its placeholders turned back into real values.
pub fn reverse(state: &AppState, text: &str) -> String {
    with_session(state, |s, seal, open| s.reverse(seal, open, text))
}

/// Run `f` with the placeholders, when this computer has ever made one (`Session::stored_tokens`).
fn stored_tokens<R>(state: &AppState, f: impl FnOnce(&Tokens) -> R) -> Option<R> {
    with_session(state, |s, seal, open| s.stored_tokens(seal, open, f))
}

/// An event for the screen with the placeholders in its text turned back
/// into real values (titles, captions, activity lines). Ids are left alone.
pub fn reverse_event(state: &AppState, payload: &mut Value) {
    if !TAG.is_match(&payload.to_string()) {
        return;
    }
    fn walk(v: &mut Value, t: &Tokens) {
        match v {
            Value::String(s) if TAG.is_match(s) => *s = scrub::reverse(s, t),
            Value::Array(a) => a.iter_mut().for_each(|v| walk(v, t)),
            Value::Object(o) => o
                .iter_mut()
                .filter(|(k, _)| k.as_str() != "id")
                .for_each(|(_, v)| walk(v, t)),
            _ => {}
        }
    }
    stored_tokens(state, |t| walk(payload, t));
}

/// For an app page the model wrote placeholders into: a script that shows
/// their real values on screen (`Session::reveal_script`).
pub fn reveal_script(state: &AppState, html: &str) -> Option<String> {
    with_session(state, |s, seal, open| s.reveal_script(seal, open, html))
}

/// Reverses a streamed reply piece by piece, for the screen.
#[derive(Default)]
pub struct Display {
    inner: scrub::StreamReverser,
}

impl Display {
    pub fn feed(&mut self, state: &AppState, piece: &str) -> String {
        with_session(state, |s, seal, open| {
            s.with_tokens(seal, open, |t, _| self.inner.feed(piece, t))
        })
        .unwrap_or_else(|_| piece.to_string())
    }

    pub fn flush(&mut self, state: &AppState) -> String {
        with_session(state, |s, seal, open| {
            s.with_tokens(seal, open, |t, _| self.inner.flush(t))
        })
        .unwrap_or_default()
    }
}

/// A database call's arguments with the placeholders in `params` turned back
/// into the real values (see `Session::detokenize`).
pub fn detokenize(state: &AppState, args: &Value) -> Result<Value, String> {
    with_session(state, |s, seal, open| s.detokenize(seal, open, args))
}

/// What the model gets back from a database tool: `value` masked as the
/// connector's privacy setting says.
pub async fn model_result(
    state: &AppState,
    connector: &str,
    tool: &str,
    args: &Value,
    mut value: Value,
) -> Result<Value, String> {
    let Some(policy) = policy_of(state, connector, args) else {
        // Where columns come from is for judging them, not for the model.
        if let Some(o) = value.as_object_mut() {
            o.remove("origins");
        }
        return Ok(value);
    };
    let known = tool.ends_with("_schema")
        || SESSION
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .known_schema(connector, args, &policy);
    // The structure of the database the call is about, read when it is not known.
    let read = if known {
        None
    } else {
        match connectors::get(connector) {
            Some(c) => connectors::call(
                state,
                c,
                &format!("{connector}_schema"),
                &json!({ "database": args["database"], "connection": args["connection"] }),
            )
            .await
            .ok(),
            None => None,
        }
    };
    with_session(state, |s, seal, open| {
        s.model_result(
            seal,
            open,
            connector,
            tool,
            args,
            &policy,
            read.as_ref(),
            value,
        )
    })
}

/// The programs that reach each kind of database from a command line.
const CLIENTS: &[(&str, &[&str])] = &[
    (
        "sqlite",
        &["sqlite3", "litecli", "sqlite_utils", "datasette"],
    ),
    (
        "postgres",
        &["psql", "pg_dump", "pg_dumpall", "pgcli", "pg_restore"],
    ),
    (
        "sqlserver",
        &["sqlcmd", "bcp", "sqlpackage", "invoke_sqlcmd", "mssql_cli"],
    ),
];

/// A command that would reach a database with privacy on around its
/// connector: one of its command-line clients, or a protected SQLite file by
/// name. Anything a program does is beyond knowing, so this catches the plain
/// ways; the user still approves every command, and what it prints goes
/// through the scrubber.
fn blocks_command(state: &AppState, command: &str) -> Option<String> {
    for (connector, programs) in CLIENTS {
        if !is_on(state, connector) {
            continue;
        }
        let files: Vec<String> = if *connector == "sqlite" {
            connectors::sqlite::configured_paths(state)
                .iter()
                .filter_map(|p| p.file_name())
                .map(|f| f.to_string_lossy().into_owned())
                .collect()
        } else {
            Vec::new()
        };
        if reaches(command, programs, &files) {
            let name = connectors::get(connector).map_or(*connector, |c| c.name());
            return Some(format!(
                "This command would reach the {name} database around its privacy setting. Use the connector's tools instead (they keep personal data out of what you see)."
            ));
        }
    }
    None
}

/// Does `command` run one of `programs` or name one of `files`?
fn reaches(command: &str, programs: &[&str], files: &[String]) -> bool {
    let lower = command.to_lowercase();
    let runs = lower
        .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
        .any(|w| programs.contains(&w.replace('-', "_").as_str()));
    runs || files.iter().any(|f| lower.contains(&f.to_lowercase()))
}

/// A file read or a command that would hand the model a protected database
/// whole, around its connector.
pub fn blocks_raw_read(state: &AppState, op: &SysOp) -> Option<String> {
    let path = match op {
        SysOp::ReadFile { path, .. } => path.clone(),
        SysOp::FolderRead { at, .. } => at.path.clone(),
        SysOp::Run { command, .. } => return blocks_command(state, command),
        _ => return None,
    };
    is_on(state, "sqlite").then_some(())?;
    let target = path.canonicalize().ok()?;
    connectors::sqlite::configured_paths(state)
        .iter()
        .filter_map(|p| p.canonicalize().ok())
        .any(|p| p == target)
        .then(|| "This database file is protected by the SQLite connector's privacy setting. Read it with sqlite_query instead.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_that_reach_a_database_around_its_connector() {
        let sqlite = CLIENTS[0].1;
        let files = vec!["Clientes.db".to_string()];
        assert!(reaches("sqlite3 data/x.db .dump", sqlite, &[]));
        assert!(reaches(r"C:\tools\sqlite3.exe x", sqlite, &[]));
        assert!(reaches("python -c \"import sqlite3\"", sqlite, &[]));
        assert!(reaches(r"type C:\data\clientes.DB", sqlite, &files));
        assert!(reaches(
            "Invoke-Sqlcmd -Query 'select 1'",
            CLIENTS[2].1,
            &[]
        ));
        assert!(!reaches("ls -la", sqlite, &files));
        assert!(!reaches("cat notes_about_sqlite.txt", sqlite, &files));
        assert!(!reaches("psqlx --help", CLIENTS[1].1, &[]));
    }
}
