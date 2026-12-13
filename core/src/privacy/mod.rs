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

pub mod classify;
pub mod detect;
pub mod log;
pub mod mask;
pub mod scrub;
mod session;
pub mod tokens;

pub use session::{Crypt, Session};

use crate::connectors::{Field, Kind, Values};
use mask::{Mode, Policy};

/// The connectors privacy applies to.
pub const SQL_CONNECTORS: [&str; 3] = ["sqlite", "postgres", "sqlserver"];

const MODES: &[&str] = &["off", "pseudonymize", "private"];

/// The settings every database connector adds to its own.
pub fn fields() -> Vec<Field> {
    vec![
        Field::new("privacy", "Privacy (what the AI model sees)", Kind::Select)
            .options(MODES)
            .default("off")
            .help("off: query results reach the model as they are. pseudonymize: names, emails, phone and tax numbers, IBANs, addresses and notes are replaced by placeholders before results reach the model. private: the model sees the structure and summaries, never rows. Apps on screen always show the real data."),
        Field::new("privacy_protect", "Always protect columns", Kind::Text)
            .placeholder("salary; customers.notes")
            .help("With privacy on: more columns to protect, as column or table.column, separated by semicolons."),
        Field::new("privacy_allow", "Never protect columns", Kind::Text)
            .placeholder("products.name")
            .help("With privacy on: columns that look personal but are not."),
    ]
}

/// A connector's privacy settings from its saved values.
pub fn policy(values: &Values) -> Policy {
    let list = |k: &str| classify::parse_list(values.get(k).map_or("", String::as_str));
    Policy {
        mode: Mode::parse(values.get("privacy").map_or("", String::as_str)),
        protect: list("privacy_protect"),
        allow: list("privacy_allow"),
    }
}

/// Should this database connector say where each result column comes from
/// (`connectors::sql::Rows::origins`)? Only when its privacy is on: it can cost
/// the database a second look at the statement.
pub fn wants_origins(values: &Values) -> bool {
    policy(values).mode != Mode::Off
}

/// Does the model run somewhere other than this computer?
pub fn is_remote(client: &crate::llm::Client) -> bool {
    is_remote_url(&client.base_url)
}

/// Is this address somewhere other than this computer?
pub fn is_remote_url(base: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(base) else {
        return true;
    };
    !matches!(
        url.host_str(),
        Some("localhost" | "127.0.0.1" | "::1" | "[::1]")
    ) && !url.host_str().is_some_and(|h| h.ends_with(".localhost"))
}

/// The privacy lines a database connector's line in the system prompt gets,
/// for its connections (`Connector::parts`, by name): one note when there is
/// one connection; with several, each note says which connections it is for.
pub fn connection_notes(parts: &[(String, Values)]) -> Vec<String> {
    if parts.len() < 2 {
        return parts.iter().filter_map(|(_, v)| prompt_note(v)).collect();
    }
    // Connections with the same privacy share one note.
    let mut grouped: Vec<(String, Vec<&str>)> = Vec::new();
    for (name, v) in parts {
        let Some(note) = prompt_note(v) else { continue };
        match grouped.iter_mut().find(|(n, _)| *n == note) {
            Some((_, names)) => names.push(name),
            None => grouped.push((note, vec![name])),
        }
    }
    let off: Vec<&str> = parts
        .iter()
        .filter(|(_, v)| prompt_note(v).is_none())
        .map(|(n, _)| n.as_str())
        .collect();
    let quoted = |names: &[&str]| {
        names
            .iter()
            .map(|n| format!("\"{n}\""))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut out: Vec<String> = grouped
        .iter()
        .map(|(note, names)| format!("For the connections {}: {note}", quoted(names)))
        .collect();
    if !out.is_empty() && !off.is_empty() {
        out.push(format!(
            "Privacy is off for the connections {}: their results arrive as they are.",
            quoted(&off)
        ));
    }
    out
}

/// Is privacy on for any of a connector's connections (`Connector::parts`)?
pub fn any_part_on(parts: &[(String, Values)]) -> bool {
    parts.iter().any(|(_, v)| policy(v).mode != Mode::Off)
}

/// What the system prompt adds to a database connector's line.
pub fn prompt_note(values: &Values) -> Option<String> {
    match policy(values).mode {
        Mode::Off => None,
        Mode::Pseudonymize => Some(
            "Privacy is on (pseudonymize): personal data in results arrives as placeholders such as [name-1a2b3c4d] or [email-…]; postcodes keep their first characters, birth dates only the year, and free-text notes are withheld. A placeholder stands for one real value: pass it in `params` to match it exactly (never in the SQL text); it cannot be matched with LIKE or ranges. Group and count by placeholders freely. The schema marks the protected columns. Apps on screen get the real data, so build them to query the database themselves, and never ask the user for the real values.".into(),
        ),
        Mode::Private => Some(format!(
            "Privacy is on (private): you never see rows. A query returns its row count and each column's type and null and distinct counts. To see figures, run an aggregate (GROUP BY) that outputs no personal column and includes COUNT(*) AS n; groups with n < {} are left out. Apps on screen get the real data, so build them to query the database themselves.",
            mask::MIN_GROUP
        )),
    }
}
