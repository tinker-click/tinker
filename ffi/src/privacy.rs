//! Privacy for the database connectors on iOS and Android, as on the desktop
//! (`tinker_core::privacy`): with a database's privacy on, query results reach the
//! model with personal data as placeholders (pseudonymize) or only as summaries
//! (private), and everything else sent to a model elsewhere goes through the
//! scrubber. The placeholders and the privacy log stay on the device
//! (`privacy.sqlite`), sealed with the vault's key.

use crate::{failed, CoreError};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use tinker_core::connectors::{Connector as _, Values};
use tinker_core::privacy::{self, log, mask::Mode, Session};
use tinker_core::vault;

/// The connectors privacy applies to.
#[uniffi::export]
pub fn privacy_connectors() -> Vec<String> {
    privacy::SQL_CONNECTORS
        .iter()
        .map(|s| s.to_string())
        .collect()
}

/// A database connector's privacy, from its settings (decoded): `off`, `pseudonymize` or `private`.
/// Each SQL Server connection has its own; this is the strictest of them, so that the
/// answer says whether privacy is on for any (the settings of other connectors are one).
#[uniffi::export]
pub fn privacy_mode(values: String) -> String {
    let values: Values = serde_json::from_str(&values).unwrap_or_default();
    let rank = |m: &Mode| match m {
        Mode::Off => 0,
        Mode::Pseudonymize => 1,
        Mode::Private => 2,
    };
    let strictest = tinker_core::connectors::sqlserver::SqlServer
        .parts(&values)
        .iter()
        .map(|(_, v)| privacy::policy(v).mode)
        .max_by_key(rank)
        .unwrap_or(Mode::Off);
    match strictest {
        Mode::Off => "off",
        Mode::Pseudonymize => "pseudonymize",
        Mode::Private => "private",
    }
    .into()
}

/// Whether a model at `base_url` runs somewhere other than this device (then what is sent is scrubbed).
#[uniffi::export]
pub fn privacy_is_remote(base_url: String) -> bool {
    privacy::is_remote_url(&base_url)
}

/// One run of a log entry's text as shown (`tinker_core::privacy::log::Span`):
/// `style` is `plain`, `key`, `string`, `number`, `literal`, `punct`,
/// `placeholder`, `real` or `withheld`; `hit` when the search found it; `mark`, for a
/// placeholder, what was sent (`[name-1a2b3c4d]`), so its places can be marked.
#[derive(uniffi::Record)]
pub struct LogSpan {
    pub text: String,
    pub style: String,
    pub hit: bool,
    pub mark: String,
}

/// One placeholder of an entry, once (`tinker_core::privacy::log::Replacement`): what
/// was sent, its real value when shown and known here, and how often it appears.
#[derive(uniffi::Record)]
pub struct LogReplacement {
    pub mark: String,
    pub real: Option<String>,
    pub withheld: bool,
    pub count: u32,
}

/// An entry as shown: its text in runs, what was replaced (the most frequent first),
/// and the rows and small groups left out of it altogether.
#[derive(uniffi::Record)]
pub struct LogEntryView {
    pub spans: Vec<LogSpan>,
    pub replacements: Vec<LogReplacement>,
    pub rows_withheld: u64,
    pub groups_withheld: u64,
}

/// The device's placeholders, the values seen, and the privacy log.
#[derive(uniffi::Object)]
pub struct Privacy {
    inner: Arc<Inner>,
}

struct Inner {
    session: Mutex<Session>,
    /// The vault's key (none while it is locked).
    key: Mutex<Option<vault::Key>>,
    /// The prompt clarifier gets text scrubbed (a database's privacy on, the
    /// clarifier elsewhere), as the app last worked out: its questions go in the log.
    clarifier_guarded: AtomicBool,
}

/// The `Privacy` the clarifier's questions are logged to: the latest made (an
/// app may make a new one when it starts again in the same process).
static LATEST: Mutex<Weak<Inner>> = Mutex::new(Weak::new());

/// Log each question sent to a prompt clarifier elsewhere while the app says it
/// is guarded (kind `clarifier`, `source` what it was asked for), as the desktop
/// does. Its questions are not tied to a task: they are logged under task 0.
fn log_clarifier() {
    tinker_core::clarify::on_sent(|endpoint, model, asking, body| {
        let Some(p) = LATEST.lock().unwrap().upgrade() else {
            return;
        };
        if !p.clarifier_guarded.load(Ordering::Relaxed) || !privacy::is_remote_url(endpoint) {
            return;
        }
        let text = serde_json::to_string_pretty(body).unwrap_or_default();
        p.record(0, "clarifier", asking, &format!("clarifier/{model}"), &text);
    });
}

impl Inner {
    fn record(&self, task: u64, kind: &str, source: &str, model: &str, text: &str) {
        let sent = log::Sent {
            task,
            kind,
            source,
            model,
            text,
        };
        if let Err(e) = self.run(|s, seal, open| s.record(seal, open, &sent)) {
            eprintln!("Tinker: could not write the privacy log: {e}");
        }
    }

    fn run<R>(&self, f: impl FnOnce(&mut Session, privacy::Crypt, privacy::Crypt) -> R) -> R {
        let key = *self.key.lock().unwrap();
        let seal = |aad: &str, plain: &str| match &key {
            Some(k) => vault::seal_with(k, aad, plain),
            None => Err("The vault is locked.".to_string()),
        };
        let open = |aad: &str, sealed: &str| match &key {
            Some(k) => vault::open_with(k, aad, sealed),
            None => Err("The vault is locked.".to_string()),
        };
        let mut session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut session, &seal, &open)
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl Privacy {
    /// The placeholders kept in `path` (`privacy.sqlite`, out of backups).
    #[uniffi::constructor]
    pub fn new(path: String) -> Self {
        let inner = Arc::new(Inner {
            session: Mutex::new(Session::new(PathBuf::from(path))),
            key: Mutex::new(None),
            clarifier_guarded: AtomicBool::new(false),
        });
        *LATEST.lock().unwrap() = Arc::downgrade(&inner);
        log_clarifier();
        Self { inner }
    }

    /// The vault's key (base64), or none while it is locked.
    pub fn set_key(&self, key: Option<String>) {
        *self.inner.key.lock().unwrap() = key.as_deref().and_then(vault::key_from_text);
    }

    /// Whether text for the prompt clarifier is scrubbed now (a database's privacy
    /// on, the clarifier elsewhere): then its questions go in the privacy log. The
    /// app says so each time it works it out, before the clarifier is asked.
    pub fn set_clarifier_guarded(&self, on: bool) {
        self.inner.clarifier_guarded.store(on, Ordering::Relaxed);
    }

    /// Text for a model elsewhere with its personal data masked. An error when the
    /// placeholders can't be opened: then nothing should be sent.
    pub fn scrub(&self, text: String) -> Result<String, CoreError> {
        self.inner
            .run(|s, seal, open| s.scrub(seal, open, &text))
            .map_err(failed)
    }

    /// Text from the model with its placeholders turned back into real values, for the screen.
    pub fn reverse(&self, text: String) -> String {
        self.inner.run(|s, seal, open| s.reverse(seal, open, &text))
    }

    /// For an app page the model wrote placeholders into: a script for its `<head>`
    /// that shows their real values on screen (the page as kept keeps the placeholders).
    pub fn reveal_script(&self, html: String) -> Option<String> {
        self.inner
            .run(|s, seal, open| s.reveal_script(seal, open, &html))
    }

    /// A database call's arguments (JSON) with the placeholders in `params` turned back into real values.
    pub fn detokenize(&self, args: String) -> Result<String, CoreError> {
        let args: Value = serde_json::from_str(&args).map_err(failed)?;
        self.inner
            .run(|s, seal, open| s.detokenize(seal, open, &args))
            .map(|v| v.to_string())
            .map_err(failed)
    }

    /// What the model gets of a database tool's answer (`value`, JSON), masked as the
    /// connector's privacy says (`values`: its settings, decoded). The structure of the
    /// database is read with its `<id>_schema` tool when it is not known.
    pub async fn model_result(
        &self,
        connector: String,
        tool: String,
        values: String,
        args: String,
        value: String,
    ) -> Result<String, CoreError> {
        let settings: Values = serde_json::from_str(&values).unwrap_or_default();
        let args_v: Value = serde_json::from_str(&args).unwrap_or(Value::Null);
        // The privacy of the connection the call used (SQL Server has several).
        let part = crate::connectors::get(&connector)
            .map_or_else(|_| settings.clone(), |c| c.part_values(&settings, &args_v));
        let policy = privacy::policy(&part);
        if policy.mode == Mode::Off {
            return Ok(value);
        }
        let value_v: Value = serde_json::from_str(&value).unwrap_or(Value::String(value));
        let known = tool.ends_with("_schema")
            || self
                .inner
                .session
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .known_schema(&connector, &args_v, &policy);
        let read = if known {
            None
        } else {
            let schema_args =
                serde_json::json!({ "database": args_v["database"], "connection": args_v["connection"] })
                    .to_string();
            crate::connectors::connector_call(
                connector.clone(),
                format!("{connector}_schema"),
                values,
                schema_args,
            )
            .await
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        };
        self.inner
            .run(|s, seal, open| {
                s.model_result(
                    seal,
                    open,
                    &connector,
                    &tool,
                    &args_v,
                    &policy,
                    read.as_ref(),
                    value_v,
                )
            })
            .map(|v| v.to_string())
            .map_err(failed)
    }

    /// Keep what was just sent to a model elsewhere in the privacy log: `kind` is
    /// `request`, `tool`, `app`, `chat`, `name` or `explain` (`clarifier` is logged by the engine itself),
    /// `source` names the tool, `model` is `provider/model`.
    pub fn record(&self, task: u64, kind: String, source: String, model: String, text: String) {
        self.inner.record(task, &kind, &source, &model, &text);
    }

    /// The log, newest first (JSON: `total`, `keep_days`, `on`, `entries`).
    pub fn log_list(&self, on: bool) -> Result<String, CoreError> {
        self.inner
            .run(|s, seal, open| s.log_list(seal, open, on))
            .map(|v| v.to_string())
            .map_err(failed)
    }

    /// One entry with what was sent, the real values put back when `reveal` (for the screen only).
    pub fn log_entry(&self, id: i64, reveal: bool) -> Result<String, CoreError> {
        self.inner
            .run(|s, seal, open| s.log_entry(seal, open, id, reveal))
            .map(|v| v.to_string())
            .map_err(failed)
    }

    /// One entry as shown: its text as runs (JSON colored, the placeholders apart, their
    /// real values when `reveal`, what `query` matches marked) and what was replaced.
    pub fn log_entry_view(
        &self,
        id: i64,
        reveal: bool,
        query: String,
    ) -> Result<LogEntryView, CoreError> {
        let entry = self
            .inner
            .run(|s, seal, open| s.log_entry(seal, open, id, reveal))
            .map_err(failed)?;
        let parts = entry["parts"].as_array().cloned().unwrap_or_default();
        let count = |k: &str| entry["counts"][k].as_u64().unwrap_or(0);
        Ok(LogEntryView {
            spans: log::spans(&parts, &query)
                .into_iter()
                .map(|s| LogSpan {
                    text: s.text,
                    style: s.style.into(),
                    hit: s.hit,
                    mark: s.mark,
                })
                .collect(),
            replacements: log::replacements(&parts)
                .into_iter()
                .map(|r| LogReplacement {
                    mark: r.mark,
                    real: r.real,
                    withheld: r.withheld,
                    count: r.count,
                })
                .collect(),
            rows_withheld: count("rows_withheld"),
            groups_withheld: count("groups_withheld"),
        })
    }

    /// The ids of the listed entries whose text has `query` in it (ignoring case),
    /// as sent or as the real value behind a placeholder.
    pub fn log_search(&self, query: String) -> Result<Vec<i64>, CoreError> {
        self.inner
            .run(|s, seal, open| s.log_search(seal, open, &query))
            .map_err(failed)
    }

    pub fn log_clear(&self) -> Result<(), CoreError> {
        self.inner
            .run(|s, seal, open| s.log_clear(seal, open))
            .map_err(failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test at a time makes a `Privacy`: the clarifier's questions go to the latest made.
    static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[tokio::test]
    async fn personal_data_reaches_the_model_as_placeholders_and_comes_back() {
        let _one = ONE_AT_A_TIME.lock().await;
        let _dir_tmp = tempfile::tempdir().unwrap();
        let dir = _dir_tmp.path().to_path_buf();
        let db = dir.join("people.sqlite");
        let values = serde_json::json!({ "paths": db.display().to_string(), "create": "true", "privacy": "pseudonymize" }).to_string();
        let call = |tool: &str, args: &str| {
            crate::connectors::connector_call(
                "sqlite".into(),
                tool.into(),
                values.clone(),
                args.into(),
            )
        };
        call(
            "sqlite_execute",
            r#"{"sql":"CREATE TABLE people (name TEXT, email TEXT)"}"#,
        )
        .await
        .unwrap();
        call("sqlite_execute", r#"{"sql":"INSERT INTO people VALUES (?, ?)","params":["Ada Lovelace","ada@example.com"]}"#).await.unwrap();
        let args = r#"{"sql":"SELECT name, email FROM people"}"#;
        let rows = call("sqlite_query", args).await.unwrap();

        let p = Privacy::new(dir.join("privacy.sqlite").display().to_string());
        assert!(p.scrub("hi".into()).is_err(), "locked: nothing is sent");
        p.set_key(Some(vault::key_to_text(&vault::random_key())));
        let masked = p
            .model_result(
                "sqlite".into(),
                "sqlite_query".into(),
                values.clone(),
                args.into(),
                rows,
            )
            .await
            .unwrap();
        assert!(!masked.contains("ada@example.com"), "{masked}");
        assert!(masked.contains("[email-"), "{masked}");
        assert!(p.reverse(masked.clone()).contains("ada@example.com"));
        let at = masked.find("[email-").unwrap();
        let token = &masked[at..=at + masked[at..].find(']').unwrap()];
        let script = p.reveal_script(format!("<p>{token}</p>")).unwrap();
        assert!(
            script.contains("__tkReveal") && script.contains("ada@example.com"),
            "{script}"
        );
        assert!(p.reveal_script("<p>nothing</p>".into()).is_none());
        assert_eq!(privacy_mode(values), "pseudonymize");
        assert!(privacy_is_remote("https://api.anthropic.com".into()));
        assert!(!privacy_is_remote("http://localhost:11434/v1".into()));
        p.record(
            1,
            "tool".into(),
            "sqlite_query".into(),
            "m/x".into(),
            masked,
        );
        assert!(p.log_list(true).unwrap().contains("sqlite_query"));

        // The entry is found by the real value behind its placeholder, and shown
        // as runs: JSON colored, the placeholder apart and marked as found.
        let id = p.log_search("ADA@example".into()).unwrap()[0];
        assert!(p.log_search("nobody@else".into()).unwrap().is_empty());
        let view = p.log_entry_view(id, true, "ada@".into()).unwrap();
        let spans = &view.spans;
        assert!(spans.iter().any(|s| s.style == "key"), "no JSON key");
        assert!(spans
            .iter()
            .any(|s| s.style == "real" && s.hit && s.text == "ada@example.com"));
        // What was replaced: the email once, its real value shown.
        let email = view.replacements.iter().find(|r| r.mark.starts_with("[email-")).unwrap();
        assert_eq!((email.real.as_deref(), email.count), (Some("ada@example.com"), 1));
        let view = p.log_entry_view(id, false, String::new()).unwrap();
        assert!(view.spans.iter().any(|s| s.style == "placeholder"
            && s.text.starts_with("[email-")
            && s.mark == s.text
            && !s.hit));
        assert!(view.replacements.iter().all(|r| r.real.is_none()));
    }

    #[tokio::test]
    async fn questions_to_a_clarifier_elsewhere_are_logged_while_guarded() {
        let _one = ONE_AT_A_TIME.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let p = Privacy::new(dir.path().join("privacy.sqlite").display().to_string());
        p.set_key(Some(vault::key_to_text(&vault::random_key())));
        let logged = |p: &Privacy| -> Vec<Value> {
            let list: Value = serde_json::from_str(&p.log_list(true).unwrap()).unwrap();
            list["entries"].as_array().unwrap().clone()
        };
        // Nowhere to be reached: the question is still sent (and logged) first.
        let remote = crate::coach::Clarifier::new(
            "http://jev.invalid".into(),
            "k".into(),
            "jev-latest".into(),
        );
        let local =
            crate::coach::Clarifier::new("http://127.0.0.1:9".into(), "k".into(), "jev".into());

        remote
            .suggest("a [name-1a2b3c4d] tracker".into(), "en".into(), 300)
            .await;
        assert!(logged(&p).is_empty(), "not guarded: nothing logged");

        p.set_clarifier_guarded(true);
        local.suggest("a local one".into(), "en".into(), 300).await;
        assert!(
            logged(&p).is_empty(),
            "a clarifier on this device: nothing logged"
        );
        remote
            .suggest("an expense tracker".into(), "en".into(), 300)
            .await;
        let entries = logged(&p);
        assert_eq!(entries.len(), 1, "{entries:?}");
        assert_eq!(entries[0]["kind"], "clarifier");
        assert_eq!(entries[0]["source"], "coach");
        assert_eq!(entries[0]["model"], "clarifier/jev-latest");
        let id = entries[0]["id"].as_i64().unwrap();
        assert!(p
            .log_entry(id, false)
            .unwrap()
            .contains("an expense tracker"));
    }
}
