//! The connector settings kept in the library, held in memory for a short while.
//!
//! With the library on a server, reading a connector's settings is a request,
//! and every connector call needs them (is it on, which files, the sealed
//! secrets) even when the connector itself is local, like a SQLite file. An app
//! may make many calls at once: a dashboard's twenty queries were some eighty
//! requests, more than the server lets one address make in a burst, and the
//! refused ones read as "not set up". So the settings of every connector are
//! read in one request (`connector_states`) and kept for [`FRESH`]; whatever
//! changes them here calls [`Stored::forget`]. A change made on another
//! computer shows up once [`FRESH`] has passed.
//!
//! A read that fails is an error that says so, never an empty answer that would
//! look like a connector nobody set up.

use super::all;
use crate::state::AppState;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tenkts_store::model::ConnectorState;

/// How long settings read from the library are used before they are read again.
const FRESH: Duration = Duration::from_secs(30);

type Snapshot = (Instant, HashMap<String, ConnectorState>);

/// The settings last read, and when. One lock: calls that arrive together while
/// nothing is held wait for a single read instead of each making their own.
#[derive(Default)]
pub struct Stored(Mutex<Option<Snapshot>>);

impl Stored {
    /// Read the settings again next time (they were changed, or the library or
    /// the person signed in to it changed).
    pub fn forget(&self) {
        *self.slot() = None;
    }

    fn slot(&self) -> MutexGuard<'_, Option<Snapshot>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What is stored for connector `id`; a state with nothing in it when it has
/// never been saved.
pub fn get(state: &AppState, id: &str) -> Result<ConnectorState, String> {
    let mut slot = state.connector_settings.slot();
    if !slot.as_ref().is_some_and(|(at, _)| at.elapsed() < FRESH) {
        *slot = Some((Instant::now(), fetch(state)?));
    }
    Ok(slot
        .as_ref()
        .and_then(|(_, by_id)| by_id.get(id).cloned())
        .unwrap_or_else(|| ConnectorState {
            id: id.to_string(),
            ..Default::default()
        }))
}

/// Read every connector's settings afresh (the settings page) and keep them.
pub fn refresh(state: &AppState) -> Result<HashMap<String, ConnectorState>, String> {
    let mut slot = state.connector_settings.slot();
    let fresh = fetch(state)?;
    *slot = Some((Instant::now(), fresh.clone()));
    Ok(fresh)
}

fn fetch(state: &AppState) -> Result<HashMap<String, ConnectorState>, String> {
    match state.cache.connector_states() {
        Ok(v) => Ok(v.into_iter().map(|s| (s.id.clone(), s)).collect()),
        // A server from before `connector_states`: ask per connector. Those
        // calls cannot report a failure, which is why they are only the fallback.
        Err(e) if e.to_string().contains("unknown method") => Ok(all()
            .into_iter()
            .map(|c| {
                let id = c.id().to_string();
                let s = ConnectorState {
                    enabled: state.cache.connector_enabled(c.id()),
                    values: state.cache.connector_values(c.id()),
                    approval: c.plugin().and_then(|_| state.cache.plugin_approval(c.id())),
                    id: id.clone(),
                };
                (id, s)
            })
            .collect()),
        Err(e) => Err(format!(
            "Could not read the connector settings from your library: {e}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap as Map;

    #[test]
    fn reads_once_and_reads_again_after_a_change_here() {
        let state = AppState::for_test();
        let sqlite = super::super::get("sqlite").unwrap();
        let dir = std::env::temp_dir().join(format!("tk-stored-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.sqlite"), dir.join("b.sqlite"));
        for p in [&a, &b] {
            rusqlite::Connection::open(p).unwrap();
        }
        let input = |p: &std::path::Path| -> Map<String, String> {
            [("paths".to_string(), p.display().to_string())].into()
        };
        super::super::save(&state, "sqlite", &input(&a), true).unwrap();
        let paths = |s: &AppState| super::super::runtime(s, sqlite).unwrap()["paths"].clone();
        assert_eq!(paths(&state), a.display().to_string());

        // A change behind its back (another computer) is not seen while fresh…
        state
            .cache
            .set_connector_values(
                "sqlite",
                &[("paths".into(), b.display().to_string(), false)],
            )
            .unwrap();
        assert_eq!(paths(&state), a.display().to_string());
        // …and is once the settings are read again.
        state.connector_settings.forget();
        assert_eq!(paths(&state), b.display().to_string());

        // Changes made here are seen at once.
        super::super::save(&state, "sqlite", &input(&a), true).unwrap();
        assert_eq!(paths(&state), a.display().to_string());
        super::super::set_enabled(&state, "sqlite", false).unwrap();
        assert!(super::super::runtime(&state, sqlite)
            .unwrap_err()
            .contains("turned off"));
        super::super::clear(&state, "sqlite").unwrap();
        assert!(super::super::runtime(&state, sqlite)
            .unwrap_err()
            .contains("not set up"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
