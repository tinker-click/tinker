//! Shared page data: the owner's settings sent with a publish, and what is left of the old
//! engine until it has moved.
//!
//! Shared data lives on GUN, held by the super node (`gun.rs`, docs/GUN-SHARED-DATA-DESIGN.md).
//! Servers that ran before kept it here, in `shared_pages`, `shared_records` and
//! `shared_removed`; this reads those rows for `Auth::move_old_pages`, which moves each page
//! onto GUN and deletes its rows, and drops the tables once they are empty. Nothing writes
//! them any more, and a new database never has them.

use super::err;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use tinker_core::shared::Manifest;

/// How long the data of an unpublished page is kept for its owner.
pub const KEEP_UNPUBLISHED: i64 = 30 * 24 * 3600;

/// The owner's choices sent with a publish. Older apps also send `code`, `open`, `app` and
/// `answers`, for the old engine; those are ignored (the access code and whether visitors
/// may write are in the app's space now).
#[derive(Deserialize, Debug, Default, Clone)]
pub struct Settings {
    /// The app's space on GUN (`{owner, uid}`), for a page that shares data: the server has
    /// the super node keep it (see `gun`).
    #[serde(default)]
    pub gun: Option<super::gun::Space>,
}

/// A page still on the old engine.
#[derive(Debug, Clone)]
pub(super) struct OldPage {
    pub user: String,
    pub slug: String,
    pub manifest: Manifest,
    pub code: String,
    pub open: bool,
    /// The app's lasting id, '' for pages published before apps had one.
    pub app: String,
    pub unpublished_at: Option<i64>,
}

/// Whether this database still has the old engine's tables.
pub(super) fn has_old(conn: &Connection) -> bool {
    conn.query_row(
        "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'shared_pages'",
        [],
        |r| r.get(0),
    )
    .unwrap_or(false)
}

fn old_row(r: &rusqlite::Row) -> rusqlite::Result<OldPage> {
    Ok(OldPage {
        user: r.get(0)?,
        slug: r.get(1)?,
        manifest: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default(),
        code: r.get(3)?,
        open: r.get(4)?,
        app: r.get(5)?,
        unpublished_at: r.get(6)?,
    })
}

const OLD_COLUMNS: &str = "user_id, slug, manifest, code, open, app, unpublished_at";

/// Every page still on the old engine.
pub(super) fn old_pages(conn: &Connection) -> Result<Vec<OldPage>, String> {
    if !has_old(conn) {
        return Ok(Vec::new());
    }
    let mut s = conn
        .prepare(&format!(
            "SELECT {OLD_COLUMNS} FROM shared_pages ORDER BY user_id, slug"
        ))
        .map_err(err)?;
    let rows = s.query_map([], old_row).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// Page `slug` of `user`, while it is still on the old engine.
pub(super) fn old_page(
    conn: &Connection,
    user: &str,
    slug: &str,
) -> Result<Option<OldPage>, String> {
    if !has_old(conn) {
        return Ok(None);
    }
    conn.query_row(
        &format!("SELECT {OLD_COLUMNS} FROM shared_pages WHERE user_id = ?1 AND slug = ?2"),
        params![user, slug],
        old_row,
    )
    .optional()
    .map_err(err)
}

/// How the old engine named who wrote a record: "owner", or a short id per visitor (what
/// the data host's `importRecords` marks a moved record with).
fn author_label(author: &str) -> String {
    if author.is_empty() {
        "owner".into()
    } else {
        format!("v{}", &author[..8.min(author.len())])
    }
}

/// The page's rules as the data host's `publish` takes them: `{name: {write, read, perVisitor, max}}`.
pub(super) fn rules(page: &OldPage) -> Value {
    let mut out = Map::new();
    for (name, c) in &page.manifest {
        out.insert(
            name.clone(),
            json!({ "write": c.write, "read": c.read, "perVisitor": c.per_visitor, "max": c.max }),
        );
    }
    Value::Object(out)
}

/// Everything the page holds, as the owner saw it: `{collections: {name: {records: [{key,
/// value, author, at, updated}]}}}`, for `importRecords`. Records of collections the page no
/// longer declares are left out: the space has no place for them.
pub(super) fn records(conn: &Connection, page: &OldPage) -> Result<Value, String> {
    let mut collections = Map::new();
    for name in page.manifest.keys() {
        collections.insert(name.clone(), json!({ "records": [] }));
    }
    let mut s = conn
        .prepare(
            "SELECT collection, key, value, author, created_at, updated_at FROM shared_records
             WHERE user_id = ?1 AND slug = ?2 ORDER BY created_at, key",
        )
        .map_err(err)?;
    let rows = s
        .query_map(params![page.user, page.slug], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
            ))
        })
        .map_err(err)?;
    for row in rows {
        let (collection, key, value, author, at, updated) = row.map_err(err)?;
        let Some(entry) = collections.get_mut(&collection) else {
            continue;
        };
        entry["records"].as_array_mut().unwrap().push(json!({
            "key": key,
            "value": serde_json::from_str::<Value>(&value).unwrap_or(Value::Null),
            "author": author_label(&author),
            "at": at,
            "updated": updated,
        }));
    }
    Ok(json!({ "collections": collections }))
}

/// Mark page `slug` unpublished on the old engine (it moves as unpublished, its 30 days
/// counting from then); `delete` forgets it at once.
pub(super) fn unpublished(
    conn: &Connection,
    user: &str,
    slug: &str,
    delete: bool,
) -> Result<(), String> {
    if !has_old(conn) {
        return Ok(());
    }
    if delete {
        return forget(conn, user, Some(slug));
    }
    conn.execute(
        "UPDATE shared_pages SET unpublished_at = ?3 WHERE user_id = ?1 AND slug = ?2 AND unpublished_at IS NULL",
        params![user, slug, super::now()],
    )
    .map_err(err)?;
    Ok(())
}

/// Forget a page's old rows (`slug` `None`: all of the person's): moved, taken down, or
/// the account deleted.
pub(super) fn forget(conn: &Connection, user: &str, slug: Option<&str>) -> Result<(), String> {
    if !has_old(conn) {
        return Ok(());
    }
    for table in ["shared_records", "shared_removed", "shared_pages"] {
        conn.execute(
            &format!("DELETE FROM {table} WHERE user_id = ?1 AND (?2 IS NULL OR slug = ?2)"),
            params![user, slug],
        )
        .map_err(err)?;
    }
    Ok(())
}

/// Drop the old tables once every page has moved. True when they are gone.
pub(super) fn drop_if_empty(conn: &Connection) -> bool {
    if !has_old(conn) {
        return true;
    }
    let left: i64 = conn
        .query_row("SELECT COUNT(*) FROM shared_pages", [], |r| r.get(0))
        .unwrap_or(1);
    left == 0
        && conn
            .execute_batch(
                "DROP TABLE shared_removed; DROP TABLE shared_records; DROP TABLE shared_pages;",
            )
            .is_ok()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// The old engine's tables as servers before GUN made them, for tests of moving.
    pub const OLD_SCHEMA: &str = "
        CREATE TABLE shared_pages (user_id TEXT NOT NULL, slug TEXT NOT NULL COLLATE NOCASE,
            manifest TEXT NOT NULL DEFAULT '{}', code TEXT NOT NULL DEFAULT '', open INTEGER NOT NULL DEFAULT 1,
            seq INTEGER NOT NULL DEFAULT 0, app TEXT NOT NULL DEFAULT '', unpublished_at INTEGER,
            reset_seq INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (user_id, slug));
        CREATE TABLE shared_records (user_id TEXT NOT NULL, slug TEXT NOT NULL COLLATE NOCASE,
            collection TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, author TEXT NOT NULL,
            created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, changed_seq INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (user_id, slug, collection, key));
        CREATE TABLE shared_removed (user_id TEXT NOT NULL, slug TEXT NOT NULL COLLATE NOCASE,
            collection TEXT NOT NULL, key TEXT NOT NULL, seq INTEGER NOT NULL,
            PRIMARY KEY (user_id, slug, collection, key));";

    /// An old page with a slot the owner put and a visitor's booking.
    pub fn old_party(conn: &Connection, user: &str, app: &str) {
        conn.execute_batch(OLD_SCHEMA).ok();
        let manifest = r#"{"slots":{"write":"owner","read":"public","perVisitor":10,"max":500},"bookings":{"write":"visitors","read":"private","perVisitor":1,"max":500}}"#;
        conn.execute(
            "INSERT INTO shared_pages (user_id, slug, manifest, code, open, seq, app) VALUES (?1, 'party', ?2, 'sesame', 1, 3, ?3)",
            params![user, manifest, app],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO shared_records VALUES (?1, 'party', 'slots', 'mon', '\"Monday\"', '', 10, 11, 1),
                                               (?1, 'party', 'bookings', 'b1', '{\"name\":\"Bo\"}', 'abcdef0123456789', 20, 20, 2),
                                               (?1, 'party', 'gone', 'x', '1', '', 5, 5, 0)",
            params![user],
        )
        .unwrap();
    }

    #[test]
    fn the_old_rows_read_as_the_data_host_imports_them_and_go() {
        let conn = Connection::open_in_memory().unwrap();
        assert!(old_pages(&conn).unwrap().is_empty());
        old_party(&conn, "u1", "app1");
        let pages = old_pages(&conn).unwrap();
        assert_eq!(pages.len(), 1);
        let page = &pages[0];
        assert_eq!(
            (page.code.as_str(), page.open, page.app.as_str()),
            ("sesame", true, "app1")
        );
        assert_eq!(rules(page)["bookings"]["read"], "private");
        let recs = records(&conn, page).unwrap();
        assert_eq!(
            recs["collections"]["slots"]["records"][0]["author"],
            "owner"
        );
        assert_eq!(
            recs["collections"]["bookings"]["records"][0]["author"],
            "vabcdef01"
        );
        assert_eq!(
            recs["collections"]["bookings"]["records"][0]["value"]["name"],
            "Bo"
        );
        assert!(
            recs["collections"].get("gone").is_none(),
            "undeclared collections stay behind"
        );
        assert!(!drop_if_empty(&conn));
        forget(&conn, "u1", Some("party")).unwrap();
        assert!(drop_if_empty(&conn));
        assert!(!has_old(&conn));
        assert!(old_page(&conn, "u1", "party").unwrap().is_none());
    }
}
