//! Shared page data: what a published page lets its visitors send back (bookings,
//! sign-ups, answers), and what its owner sees in the original app. The app declares
//! its collections in one JSON block,
//!
//! ```html
//! <script type="application/json" id="tinker-shared">
//! { "offered": { "write": "owner" }, "bookings": { "perVisitor": 1 } }
//! </script>
//! ```
//!
//! and the server keeps to it: a visitor can send requests without the app, so the
//! rules come from the page as it was published, never from a call. The server, the
//! desktop's Publish dialog and the mobile apps all read the block with `find`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAX_COLLECTIONS: usize = 10;
/// Records one visitor may keep in a collection, unless the app says fewer.
pub const DEFAULT_PER_VISITOR: u32 = 10;
pub const MAX_PER_VISITOR: u32 = 100;
/// Records in one collection, unless the app says fewer.
pub const DEFAULT_MAX: u32 = 500;
pub const MAX_RECORDS: u32 = 2000;
/// A visitor's record, as JSON.
pub const MAX_VISITOR_VALUE: usize = 4 * 1024;
/// A record the owner writes (the list of slots on offer, say).
pub const MAX_OWNER_VALUE: usize = 64 * 1024;
/// All the records of one page, as JSON.
pub const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_KEY: usize = 100;

/// Who may add records.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Write {
    Owner,
    Visitors,
    /// The people the owner shared the app's data with (shared data on GUN; on the old
    /// engine nobody but the owner).
    Members,
}

/// Who sees what is in a record. Everyone always sees which keys are taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Read {
    /// Everyone sees every record.
    Public,
    /// Only the owner and the visitor who sent it.
    Private,
    /// The owner and the people they shared the app's data with.
    Members,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    pub write: Write,
    pub read: Read,
    pub per_visitor: u32,
    pub max: u32,
}

/// The collections of one page, by name.
pub type Manifest = BTreeMap<String, Collection>;

/// The block as the app writes it: everything but the names may be left out.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Declared {
    write: Option<Write>,
    read: Option<Read>,
    per_visitor: Option<u32>,
    max: Option<u32>,
}

/// A collection name: letters, digits, `_` and `-`, up to 40.
pub fn check_name(name: &str) -> Result<(), String> {
    let ok = (1..=40).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "“{name}” is not a collection name: use letters, digits, _ and - (up to 40)."
        ))
    }
}

/// A record key: 1 to 100 characters, no control characters.
pub fn check_key(key: &str) -> Result<(), String> {
    if key.is_empty() || key.chars().count() > MAX_KEY || key.chars().any(char::is_control) {
        return Err(format!(
            "A key is 1 to {MAX_KEY} characters, without line breaks."
        ));
    }
    Ok(())
}

/// The manifest from the block's JSON, with the defaults filled in. A collection the
/// owner writes is public unless it says otherwise; one visitors write is private.
pub fn parse(json: &str) -> Result<Manifest, String> {
    let declared: BTreeMap<String, Declared> = serde_json::from_str(json)
        .map_err(|e| format!("The tinker-shared block is not valid: {e}"))?;
    if declared.is_empty() {
        return Err("The tinker-shared block names no collections.".into());
    }
    if declared.len() > MAX_COLLECTIONS {
        return Err(format!(
            "A page can have up to {MAX_COLLECTIONS} shared collections."
        ));
    }
    let mut out = Manifest::new();
    for (name, d) in declared {
        check_name(&name)?;
        let write = d.write.unwrap_or(Write::Visitors);
        let read = d.read.unwrap_or(match write {
            Write::Owner => Read::Public,
            Write::Visitors | Write::Members => Read::Private,
        });
        if read == Read::Members && write == Write::Visitors {
            return Err(format!(
                "“{name}”: visitors cannot write what only members read."
            ));
        }
        let per_visitor = d.per_visitor.unwrap_or(DEFAULT_PER_VISITOR);
        if !(1..=MAX_PER_VISITOR).contains(&per_visitor) {
            return Err(format!(
                "perVisitor of “{name}” must be 1 to {MAX_PER_VISITOR}."
            ));
        }
        let max = d.max.unwrap_or(DEFAULT_MAX);
        if !(1..=MAX_RECORDS).contains(&max) {
            return Err(format!("max of “{name}” must be 1 to {MAX_RECORDS}."));
        }
        out.insert(
            name,
            Collection {
                write,
                read,
                per_visitor,
                max,
            },
        );
    }
    Ok(out)
}

/// The text of the `tinker-shared` block, if the page has one.
pub fn block(html: &str) -> Option<&str> {
    let lower = html.to_ascii_lowercase();
    let at = [
        "id=\"tinker-shared\"",
        "id='tinker-shared'",
        "id=tinker-shared",
    ]
    .iter()
    .find_map(|n| lower.find(n))?;
    let open = lower[..at].rfind("<script")?;
    // The id must belong to this script tag, not to some element after it.
    if lower[open..at].contains('>') {
        return None;
    }
    let start = at + lower[at..].find('>')? + 1;
    let end = start + lower[start..].find("</script")?;
    Some(&html[start..end])
}

/// The page's manifest: `None` when it shares nothing, `Err` when the block is wrong.
pub fn find(html: &str) -> Option<Result<Manifest, String>> {
    block(html).map(parse)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_follow_who_writes() {
        let m = parse(r#"{"offered": {"write": "owner"}, "bookings": {"perVisitor": 1}}"#).unwrap();
        assert_eq!(m["offered"].write, Write::Owner);
        assert_eq!(m["offered"].read, Read::Public);
        assert_eq!(m["bookings"].write, Write::Visitors);
        assert_eq!(m["bookings"].read, Read::Private);
        assert_eq!(m["bookings"].per_visitor, 1);
        assert_eq!(m["bookings"].max, DEFAULT_MAX);
    }

    #[test]
    fn members_collections() {
        let m = parse(r#"{"notes": {"write": "members", "read": "members"}}"#).unwrap();
        assert_eq!(m["notes"].write, Write::Members);
        assert_eq!(m["notes"].read, Read::Members);
        assert!(parse(r#"{"a": {"read": "members"}}"#).is_err());
    }

    #[test]
    fn wrong_blocks_are_refused() {
        assert!(parse("{}").is_err());
        assert!(parse(r#"{"a b": {}}"#).is_err());
        assert!(parse(r#"{"a": {"write": "everyone"}}"#).is_err());
        assert!(parse(r#"{"a": {"perVisitor": 0}}"#).is_err());
        assert!(parse(r#"{"a": {"max": 99999}}"#).is_err());
        assert!(parse(r#"{"a": {"colour": "red"}}"#).is_err());
        let many: Vec<String> = (0..11).map(|i| format!("\"c{i}\": {{}}")).collect();
        assert!(parse(&format!("{{{}}}", many.join(","))).is_err());
    }

    #[test]
    fn the_block_is_found_in_a_page() {
        let html = r#"<html><head><script type="application/json" id="tinker-shared">
            {"guests": {"read": "public"}}
        </script></head><body><p id="tinker-shared-note">hi</p></body></html>"#;
        let m = find(html).unwrap().unwrap();
        assert_eq!(m["guests"].read, Read::Public);
        assert!(find("<html><body>nothing shared</body></html>").is_none());
        // An id on another element is not the block.
        assert!(find(r#"<script>let x</script><div id="tinker-shared">x</div>"#).is_none());
        assert!(
            find(r#"<SCRIPT id='tinker-shared' type="application/json">{"a":{}}</SCRIPT>"#)
                .unwrap()
                .is_ok()
        );
    }

    #[test]
    fn keys_and_names_are_checked() {
        assert!(check_key("slot-tue-14:00").is_ok());
        assert!(check_key("").is_err());
        assert!(check_key("a\nb").is_err());
        assert!(check_key(&"x".repeat(101)).is_err());
        assert!(check_name("bookings_2").is_ok());
        assert!(check_name("").is_err());
    }
}
