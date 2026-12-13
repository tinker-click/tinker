//! What privacy keeps while an app runs: the placeholders (`tokens`, in their
//! own SQLite file, sealed with the vault), the real values seen so far (for the
//! scrubber) and each database's structure for a while. The desktop keeps one
//! for the computer (`src-tauri/src/privacy`), the mobile apps one per device
//! (`ffi/src/privacy.rs`). Opening the placeholders needs the vault: each app
//! passes its own `seal` and `open`.

use super::mask::{self, Mode, Policy, Schema};
use super::tokens::{Tokens, TAG};
use super::{log, scrub};
use crate::connectors::sql;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a database's structure is trusted before it is read again.
const SCHEMA_TTL: Duration = Duration::from_secs(600);

/// Shows the real values where an app page holds placeholders (`reveal_script`).
const REVEAL_JS: &str = include_str!("reveal.js");

/// Seals or opens one value for the placeholders' own key, under its context.
pub type Crypt<'a> = &'a dyn Fn(&str, &str) -> Result<String, String>;

pub struct Session {
    path: PathBuf,
    tokens: Option<Tokens>,
    known: scrub::Known,
    /// Each database's structure, by `schema_key`, with when it was read.
    schemas: HashMap<String, (Instant, Arc<Schema>)>,
}

impl Session {
    /// The placeholders are kept in `path` (`privacy.sqlite`), opened on first use.
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            tokens: None,
            known: scrub::Known::new(),
            schemas: HashMap::new(),
        }
    }

    /// Where the placeholders are kept: the next use opens that file.
    pub fn set_path(&mut self, path: PathBuf) {
        if path != self.path {
            self.path = path;
            self.tokens = None;
        }
    }

    /// Run `f` with the placeholders (opened on first use) and save what it made.
    pub fn with_tokens<R>(
        &mut self,
        seal: Crypt,
        open: Crypt,
        f: impl FnOnce(&mut Tokens, &mut scrub::Known) -> R,
    ) -> Result<R, String> {
        if self.tokens.is_none() {
            let tokens = Tokens::open(&self.path, seal, open)
                .map_err(|e| format!("Privacy is on, but its placeholders can't be opened ({e}). Unlock the vault with /security, or turn privacy off in /connectors."))?;
            self.tokens = Some(tokens);
        }
        let tokens = self.tokens.as_mut().expect("opened above");
        let out = f(tokens, &mut self.known);
        if let Err(e) = tokens.flush() {
            eprintln!("Tinker: could not save privacy placeholders: {e}");
        }
        Ok(out)
    }

    /// Has this computer ever made a placeholder? Without the store, no text can
    /// hold one, so nothing needs opening (or the vault unlocking) to show it.
    pub fn has_store(&self) -> bool {
        self.tokens.is_some() || self.path.exists()
    }

    /// Text for a remote model with its personal data masked. An error when the
    /// placeholders can't be opened: then nothing should be sent.
    pub fn scrub(&mut self, seal: Crypt, open: Crypt, text: &str) -> Result<String, String> {
        self.with_tokens(seal, open, |t, k| scrub::scrub(text, t, k))
    }

    /// Text from the model with its placeholders turned back into real values.
    pub fn reverse(&mut self, seal: Crypt, open: Crypt, text: &str) -> String {
        if !TAG.is_match(text) || !self.has_store() {
            return text.to_string();
        }
        self.with_tokens(seal, open, |t, _| scrub::reverse(text, t))
            .unwrap_or_else(|_| text.to_string())
    }

    /// Run `f` with the placeholders, when this computer has ever made one and
    /// they can be opened. Without the store no text can hold a placeholder, so
    /// nothing needs opening (or the vault unlocking).
    pub fn stored_tokens<R>(
        &mut self,
        seal: Crypt,
        open: Crypt,
        f: impl FnOnce(&Tokens) -> R,
    ) -> Option<R> {
        if !self.has_store() {
            return None;
        }
        self.with_tokens(seal, open, |t, _| f(t)).ok()
    }

    /// For an app page the model wrote placeholders into: a script that shows
    /// their real values in the page's text (`reveal.js`), to go in its
    /// `<head>`. The page as kept, and as sent to the model again, keeps the
    /// placeholders.
    pub fn reveal_script(&mut self, seal: Crypt, open: Crypt, html: &str) -> Option<String> {
        if !TAG.is_match(html) {
            return None;
        }
        let map = self
            .stored_tokens(seal, open, |t| {
                TAG.find_iter(html)
                    .filter_map(|m| {
                        Some((
                            m.as_str().to_string(),
                            Value::String(t.real_text(m.as_str())?),
                        ))
                    })
                    .collect::<serde_json::Map<String, Value>>()
            })
            .filter(|m| !m.is_empty())?;
        // Inside a <script>: no `</` may close it early.
        let map = Value::Object(map).to_string().replace("</", "<\\/");
        Some(format!(
            "<script>window.__tkReveal={map};</script><script>{REVEAL_JS}</script>"
        ))
    }

    /// Keep what was just sent to a model elsewhere in the privacy log.
    pub fn record(&mut self, seal: Crypt, open: Crypt, sent: &log::Sent) -> Result<(), String> {
        self.with_tokens(seal, open, |t, _| log::insert(t, sent))?
    }

    /// The privacy log, newest first; `on` says whether privacy is on anywhere.
    pub fn log_list(&mut self, seal: Crypt, open: Crypt, on: bool) -> Result<Value, String> {
        self.with_tokens(seal, open, |t, _| {
            let entries = log::list(t, 500)?;
            Ok(json!({
                "total": log::total(&entries),
                "keep_days": log::KEEP_DAYS,
                "on": on,
                "entries": entries,
            }))
        })?
    }

    /// One entry of the log with its text, the real values put back when `reveal`
    /// is asked (for the screen only).
    pub fn log_entry(
        &mut self,
        seal: Crypt,
        open: Crypt,
        id: i64,
        reveal: bool,
    ) -> Result<Value, String> {
        self.with_tokens(seal, open, |t, _| log::get(t, id, reveal))??
            .ok_or_else(|| "That log entry is no longer kept.".to_string())
    }

    /// The ids of the listed entries (`log_list`) whose text has `query` in it,
    /// as sent or as a placeholder's real value.
    pub fn log_search(
        &mut self,
        seal: Crypt,
        open: Crypt,
        query: &str,
    ) -> Result<Vec<i64>, String> {
        self.with_tokens(seal, open, |t, _| log::search(t, query, 500))?
    }

    pub fn log_clear(&mut self, seal: Crypt, open: Crypt) -> Result<(), String> {
        self.with_tokens(seal, open, |t, _| log::clear(t))?
    }

    /// A database call's arguments with the placeholders in `params` turned back
    /// into the real values. Placeholders in the SQL text are refused: putting
    /// values into SQL text would undo the quoting `params` does.
    pub fn detokenize(&mut self, seal: Crypt, open: Crypt, args: &Value) -> Result<Value, String> {
        if !TAG.is_match(&args.to_string()) {
            return Ok(args.clone());
        }
        if args["sql"].as_str().is_some_and(|s| TAG.is_match(s)) {
            return Err("The SQL text contains a privacy placeholder. Put each placeholder in `params` and use a placeholder (?, $1 or @P1) in the SQL instead.".into());
        }
        self.with_tokens(seal, open, |t, _| {
            let mut out = args.clone();
            if let Some(params) = out["params"].as_array_mut() {
                for p in params.iter_mut() {
                    let Value::String(s) = p else { continue };
                    if TAG
                        .find(s)
                        .is_some_and(|m| m.start() == 0 && m.end() == s.len())
                    {
                        *p = t
                            .real(s)
                            .cloned()
                            .ok_or_else(|| format!("`{s}` is not a placeholder this device made; use one from a query result."))?;
                    } else if TAG.is_match(s) {
                        *p = Value::String(scrub::reverse(s, t));
                    }
                }
            }
            Ok(out)
        })?
    }

    /// The database structure a call is about, when it is known (and recent).
    /// Without it the caller reads it with the connector's `<id>_schema` tool and
    /// gives it to [`Session::model_result`].
    pub fn known_schema(&self, connector: &str, args: &Value, policy: &Policy) -> bool {
        self.cached_schema(&schema_key(connector, args, policy))
            .is_some()
    }

    fn cached_schema(&self, key: &str) -> Option<Arc<Schema>> {
        let (at, schema) = self.schemas.get(key)?;
        (at.elapsed() < SCHEMA_TTL).then(|| schema.clone())
    }

    /// What the model gets back from a database tool: `value` masked as the
    /// connector's privacy `policy` says. `schema_read` is the result of its
    /// `<id>_schema` tool when [`Session::known_schema`] said it was needed (or
    /// it failed: then columns are judged by their names and values alone).
    #[allow(clippy::too_many_arguments)]
    pub fn model_result(
        &mut self,
        seal: Crypt,
        open: Crypt,
        connector: &str,
        tool: &str,
        args: &Value,
        policy: &Policy,
        schema_read: Option<&Value>,
        mut value: Value,
    ) -> Result<Value, String> {
        // Where columns come from is for judging them here, not for the model.
        let origins = value.as_object_mut().and_then(|o| o.remove("origins"));
        if policy.mode == Mode::Off {
            return Ok(value);
        }
        let key = schema_key(connector, args, policy);
        if tool.ends_with("_schema") {
            let schema = Arc::new(Schema::from_result(&value, policy));
            mask::annotate_schema(&mut value, &schema, policy.mode);
            self.schemas.insert(key, (Instant::now(), schema));
            return Ok(value);
        }
        let sql_text = args["sql"].as_str().unwrap_or("").to_string();
        let schema = match self.cached_schema(&key) {
            Some(s) => s,
            None => {
                let s = Arc::new(
                    schema_read.map_or_else(Schema::default, |v| Schema::from_result(v, policy)),
                );
                self.schemas
                    .insert(key.clone(), (Instant::now(), s.clone()));
                s
            }
        };
        if tool.ends_with("_execute")
            && ["create", "alter", "drop", "rename"]
                .iter()
                .any(|w| sql::has_word(&sql_text, w))
        {
            self.schemas.remove(&key);
        }
        if let Some(origins) = origins {
            value["origins"] = origins;
        }
        let mut out = match policy.mode {
            Mode::Private => mask::private(&value, &sql_text, &schema, policy),
            Mode::Pseudonymize => {
                self.with_tokens(seal, open, |t, _| {
                    mask::pseudonymize(&mut value, &sql_text, &schema, policy, t)
                })?;
                value
            }
            Mode::Off => value,
        };
        if let Some(o) = out.as_object_mut() {
            o.remove("origins");
        }
        Ok(out)
    }
}

/// Which database a call is about: the connector, then the file (`database`,
/// SQLite) or the connection (`connection`, SQL Server) it names.
fn schema_key(connector: &str, args: &Value, policy: &Policy) -> String {
    format!(
        "{connector}\u{0}{}\u{0}{}\u{0}{}\u{0}{}",
        args["database"].as_str().unwrap_or(""),
        args["connection"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_lowercase(),
        policy.protect.join(";"),
        policy.allow.join(";")
    )
}
