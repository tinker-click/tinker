//! Copying a whole library: export, import, and merging another library in.

use super::schema::SCHEMA_VERSION;
use super::SqliteStore;
use crate::db::{self, Db, Optional, Result};
use crate::params;
use rusqlite::Connection;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long a file being merged may take to read and upgrade. Nobody waits on it but its sender.
const MERGE_READING: Duration = Duration::from_secs(300);
/// How long adding it may hold the library's lock.
const MERGE_WRITING: Duration = Duration::from_secs(120);

/// What a file being merged holds, read before the library is locked.
struct MergeSource {
    apps: Vec<Vec<db::Value>>,
    versions: Vec<Vec<db::Value>>,
    windows: Vec<Vec<db::Value>>,
    prompts: Vec<Vec<db::Value>>,
    roots: Vec<Vec<db::Value>>,
    turns: Vec<Vec<db::Value>>,
    hosts: Vec<Vec<db::Value>>,
    folders: Vec<Vec<db::Value>>,
    vfolders: Vec<Vec<db::Value>>,
    files: Vec<Vec<db::Value>>,
    vault: Vec<Vec<db::Value>>,
    connectors: Vec<Vec<db::Value>>,
    connector_values: Vec<Vec<db::Value>>,
    plugins: Vec<Vec<db::Value>>,
}

/// Stops what `conn` is running once `limit` has passed, unless this was dropped by then.
struct InterruptAfter(#[allow(dead_code)] mpsc::Sender<()>);

impl InterruptAfter {
    fn new(conn: &Connection, limit: Duration) -> Self {
        let handle = conn.get_interrupt_handle();
        let (stop, stopped) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            if stopped.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout) {
                handle.interrupt();
            }
        });
        InterruptAfter(stop)
    }
}

impl SqliteStore {
    /// Every table with an `owner` column.
    const OWNED: [&'static str; 11] = [
        "vfolders",
        "apps",
        "prompts",
        "turns",
        "vfiles",
        "allowed_hosts",
        "folders",
        "meta",
        "connectors",
        "connector_values",
        "connector_plugins",
    ];

    /// The tables whose rows belong to a row of an owned table: (table, column, owned table).
    const BELONGING: [(&'static str, &'static str, &'static str); 4] = [
        ("app_versions", "app_id", "apps"),
        ("app_windows", "app_id", "apps"),
        ("app_thumbs", "app_id", "apps"),
        ("vfile_data", "file_id", "vfiles"),
    ];

    /// Write a consistent snapshot of this library to `dest` (replacing any
    /// existing file), as a library file of its own. From a file shared by
    /// several owners it holds this owner's rows only.
    pub fn export_to(&self, dest: &std::path::Path) -> anyhow::Result<()> {
        if dest.exists() {
            std::fs::remove_file(dest)?;
        }
        let conn = self.db();
        if self.owner.is_empty() {
            conn.execute("VACUUM INTO ?1", [dest.to_string_lossy().as_ref()])?;
            return Ok(());
        }
        let result = Self::export_owner(&conn, dest);
        if result.is_err() {
            let _ = std::fs::remove_file(dest);
        }
        result
    }

    /// A new library file with the rows of the owner `conn` works for. Only what is copied
    /// here is ever in it: a copy of the shared file with the others' rows deleted would
    /// still hold them, in the pages and the old segments of the full-text index.
    fn export_owner(conn: &Db, dest: &std::path::Path) -> anyhow::Result<()> {
        {
            let out = Connection::open(dest)?;
            Self::init(&out)?;
            out.pragma_update(None, "journal_mode", "DELETE")?;
        }
        conn.execute(
            "ATTACH DATABASE ?1 AS export",
            [dest.to_string_lossy().as_ref()],
        )?;
        let copied = Self::copy_owned_rows(conn);
        let detached = conn.execute_batch("DETACH DATABASE export");
        copied?;
        detached?;
        Ok(())
    }

    fn copy_owned_rows(conn: &Db) -> Result<()> {
        let tx = conn.begin()?;
        tx.execute_batch("PRAGMA defer_foreign_keys = ON")?;
        Self::copy_table(&tx, "categories", "1")?;
        for table in Self::OWNED {
            Self::copy_table(&tx, table, "owner = owner()")?;
        }
        for (table, column, parent) in Self::BELONGING {
            Self::copy_table(
                &tx,
                table,
                &format!("{column} IN (SELECT id FROM main.{parent} WHERE owner = owner())"),
            )?;
        }
        // Links to rows that are not the owner's (a turn can name any id): nothing to link to.
        for (table, column, parent) in [
            ("turns", "app_id", "apps"),
            ("turns", "prompt_id", "prompts"),
            ("prompts", "app_id", "apps"),
            ("prompts", "root_id", "prompts"),
        ] {
            tx.execute(
                &format!(
                    "UPDATE export.{table} SET {column} = NULL
                     WHERE {column} NOT IN (SELECT id FROM export.{parent})"
                ),
                params![],
            )?;
        }
        let committed = tx.commit();
        if committed.is_err() {
            // A COMMIT that fails on a foreign key leaves the transaction open.
            let _ = conn.execute_batch("ROLLBACK");
        }
        committed
    }

    /// Copy the rows of `table` that fit `filter`, naming the columns: an upgraded library
    /// can have them in another order than a new one. Rows lose their owner.
    fn copy_table(tx: &Db, table: &str, filter: &str) -> Result<()> {
        let columns: Vec<String> = tx
            .query(
                &format!("SELECT name FROM pragma_table_info('{table}', 'main')"),
                params![],
            )?
            .iter()
            .map(|r| r.get(0))
            .collect::<Result<_>>()?;
        let select: Vec<String> = columns
            .iter()
            .map(|c| {
                if c == "owner" {
                    "''".to_string()
                } else {
                    format!("\"{c}\"")
                }
            })
            .collect();
        let names: Vec<String> = columns.iter().map(|c| format!("\"{c}\"")).collect();
        tx.execute(
            &format!(
                "INSERT OR REPLACE INTO export.{table} ({}) SELECT {} FROM main.{table} WHERE {filter}",
                names.join(", "),
                select.join(", ")
            ),
            params![],
        )?;
        Ok(())
    }

    /// Replace the whole database with the contents of another TenKts
    /// database file (as written by `export_to`), migrating it if it is older.
    pub fn import_from(&self, src: &std::path::Path) -> anyhow::Result<()> {
        if !self.owner.is_empty() {
            anyhow::bail!(
                "a library in a shared database cannot be replaced; merge into it instead"
            );
        }
        let from = Connection::open_with_flags(src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| anyhow::anyhow!("that is not a database file"))?;
        let version: i32 = from
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|_| anyhow::anyhow!("that is not a Tinker database"))?;
        let has_apps: i64 = from
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'apps'",
                [],
                |r| r.get(0),
            )
            .map_err(|_| anyhow::anyhow!("that is not a Tinker database"))?;
        if has_apps == 0 {
            anyhow::bail!("that is not a Tinker database");
        }
        if version > SCHEMA_VERSION {
            anyhow::bail!("that database comes from a newer version of Tinker");
        }
        let mut guard = self.db();
        let conn = guard.conn_mut();
        {
            let backup = rusqlite::backup::Backup::new(&from, conn)?;
            backup.run_to_completion(256, std::time::Duration::from_millis(0), None)?;
        }
        Self::init(conn)?;
        Ok(())
    }

    /// `/import-local-db`: copy everything in a TenKts SQLite file into this
    /// library. Nothing here is replaced: rows are added
    /// with fresh ids (links between apps, versions, prompts and turns are
    /// kept), and rows already there (same app, prompt, turn or file) are
    /// skipped, so importing the same file twice adds nothing. Connector
    /// settings and vault settings are only copied while the remote has none.
    pub fn merge_from_file(&self, src: &std::path::Path) -> anyhow::Result<serde_json::Value> {
        self.merge_within(src, MERGE_READING, MERGE_WRITING)
    }

    /// The file is someone else's work and may be made to take forever, so all of it is read
    /// before the library is locked (on a server, the lock is everyone's), and adding it stops
    /// at `writing`.
    fn merge_within(
        &self,
        src: &std::path::Path,
        reading: Duration,
        writing: Duration,
    ) -> anyhow::Result<serde_json::Value> {
        use crate::db::Value;
        use serde_json::json;
        use std::collections::{HashMap, HashSet};

        // Work on a copy so an older file can be upgraded without touching it.
        let tmp = std::env::temp_dir().join(format!(
            "tenkts-import-{}.sqlite",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::copy(src, &tmp).map_err(|e| anyhow::anyhow!("could not read the file: {e}"))?;
        let result = (|| -> anyhow::Result<serde_json::Value> {
            let raw = Connection::open(&tmp)
                .map_err(|_| anyhow::anyhow!("that is not a database file"))?;
            let version: i32 = raw
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .map_err(|_| anyhow::anyhow!("that is not a Tinker database"))?;
            let has_apps: i64 = raw
                .query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'apps'",
                    [],
                    |r| r.get(0),
                )
                .map_err(|_| anyhow::anyhow!("that is not a Tinker database"))?;
            if has_apps == 0 {
                anyhow::bail!("that is not a Tinker database");
            }
            if version > SCHEMA_VERSION {
                anyhow::bail!("that database comes from a newer version of Tinker");
            }
            // A library has no views, and reading one can run anything.
            let views: i64 = raw
                .query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type = 'view'",
                    [],
                    |r| r.get(0),
                )
                .map_err(|_| anyhow::anyhow!("that is not a Tinker database"))?;
            if views > 0 {
                anyhow::bail!("that is not a Tinker database");
            }
            let limit = InterruptAfter::new(&raw, reading);
            let started = Instant::now();
            let source = (|| -> anyhow::Result<MergeSource> {
                Self::init(&raw)?;
                let local = Db::new(raw);
                let rows = |sql: &str| -> Result<Vec<Vec<Value>>> {
                    Ok(local
                        .query(sql, params![])?
                        .into_iter()
                        .map(db::Row::into_values)
                        .collect())
                };
                Ok(MergeSource {
                    apps: rows("SELECT id, prompt, prompt_norm, title, html, provider, model, created_at, updated_at, last_used_at, use_count, deleted_at, layout, language FROM apps ORDER BY id")?,
                    versions: rows("SELECT app_id, version, kind, request, prompt, title, html, html_bytes, sha256, lines_added, lines_removed, provider, model, restored_from, created_at, deleted_at FROM app_versions ORDER BY app_id, version")?,
                    windows: rows("SELECT app_id, idx, title, html FROM app_windows")?,
                    prompts: rows("SELECT id, text, app_id, from_cache, created_at FROM prompts ORDER BY id")?,
                    roots: rows("SELECT id, root_id FROM prompts WHERE root_id IS NOT NULL")?,
                    turns: rows("SELECT prompt_id, app_id, provider, model, effort, source, fresh, outcome, started_at, duration_ms, wait_ms, lookup_ms, first_token_ms, steps, tool_calls, renders, html_bytes, input_tokens, output_tokens, cache_read, cache_write, system_prompt, prompt_sections, prompt_hash, prompt_misses, tools_unused, tools_offered, tools_called, tools_granted, tool_requests FROM turns ORDER BY id")?,
                    hosts: rows("SELECT host, created_at FROM allowed_hosts")?,
                    folders: rows("SELECT name, path, created_at FROM folders")?,
                    vfolders: rows("SELECT id, parent_id, name, created_at, updated_at FROM vfolders ORDER BY id")?,
                    files: rows("SELECT f.name, f.mime, f.size, f.sha256, f.description, f.tags, f.source, f.source_path, f.original_modified_at, f.created_at, f.updated_at, f.last_opened_at, f.open_count, d.data, f.folder_id FROM vfiles f JOIN vfile_data d ON d.file_id = f.id ORDER BY f.id")?,
                    vault: rows("SELECT key, value FROM meta WHERE key LIKE 'vault\\_%' ESCAPE '\\'")?,
                    connectors: rows("SELECT id, enabled, updated_at FROM connectors")?,
                    connector_values: rows("SELECT connector, key, value, secret FROM connector_values")?,
                    plugins: rows("SELECT id, hash, approved_at FROM connector_plugins")?,
                })
            })()
            .map_err(|e| {
                if started.elapsed() >= reading {
                    anyhow::anyhow!("that file takes too long to read")
                } else {
                    e
                }
            })?;
            drop(limit);

            let guard = self.db();
            let tx = guard.begin()?;
            let deadline = Instant::now() + writing;
            let in_time = || -> anyhow::Result<()> {
                if Instant::now() >= deadline {
                    anyhow::bail!("that file is too much to merge at once");
                }
                Ok(())
            };
            let mapped = |m: &HashMap<i64, i64>, v: &Value| match v {
                Value::Int(i) => m.get(i).map_or(Value::Null, |n| Value::Int(*n)),
                _ => Value::Null,
            };
            let exists = |sql: &str, p: Vec<Value>| -> Result<bool> {
                Ok(tx.query_row(sql, p, |r| r.get::<_, i64>(0))? > 0)
            };

            // apps, their versions and extra windows
            let mut app_map: HashMap<i64, i64> = HashMap::new();
            let mut new_apps: HashSet<i64> = HashSet::new();
            let (mut apps_added, mut versions_added) = (0, 0);
            for r in source.apps {
                in_time()?;
                let Value::Int(old) = r[0] else { continue };
                let existing: Option<i64> = tx
                    .query_row(
                        "SELECT id FROM apps WHERE owner = owner() AND created_at = ?1 AND prompt = ?2 AND html = ?3 LIMIT 1",
                        params![r[7], r[1], r[4]],
                        |x| x.get(0),
                    )
                    .optional()?;
                match existing {
                    Some(id) => {
                        app_map.insert(old, id);
                    }
                    None => {
                        let id = tx.insert(
                            "INSERT INTO apps(owner, prompt, prompt_norm, title, html, provider, model, created_at, updated_at, last_used_at, use_count, deleted_at, layout, language)
                             VALUES (owner(), ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                            r[1..].to_vec(),
                        )?;
                        app_map.insert(old, id);
                        new_apps.insert(old);
                        apps_added += 1;
                    }
                }
            }
            for r in source.versions {
                let Value::Int(old) = r[0] else { continue };
                if !new_apps.contains(&old) {
                    continue;
                }
                let mut p = r.clone();
                p[0] = Value::Int(app_map[&old]);
                tx.execute(
                    "INSERT INTO app_versions(app_id, version, kind, request, prompt, title, html, html_bytes, sha256, lines_added, lines_removed, provider, model, restored_from, created_at, deleted_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
                    p,
                )?;
                versions_added += 1;
            }
            for r in source.windows {
                let Value::Int(old) = r[0] else { continue };
                if new_apps.contains(&old) {
                    let mut p = r.clone();
                    p[0] = Value::Int(app_map[&old]);
                    tx.execute(
                        "INSERT INTO app_windows(app_id, idx, title, html) VALUES (?1, ?2, ?3, ?4)",
                        p,
                    )?;
                }
            }

            // prompts and turns
            let mut prompt_map: HashMap<i64, i64> = HashMap::new();
            let mut prompts_added = 0;
            for r in source.prompts {
                in_time()?;
                let Value::Int(old) = r[0] else { continue };
                let existing: Option<i64> = tx
                    .query_row(
                        "SELECT id FROM prompts WHERE owner = owner() AND text = ?1 AND created_at = ?2 LIMIT 1",
                        params![r[1], r[4]],
                        |x| x.get(0),
                    )
                    .optional()?;
                let id = match existing {
                    Some(id) => id,
                    None => {
                        prompts_added += 1;
                        tx.insert(
                            "INSERT INTO prompts(owner, text, app_id, from_cache, created_at) VALUES (owner(), ?1, ?2, ?3, ?4)",
                            params![r[1], mapped(&app_map, &r[2]), r[3], r[4]],
                        )?
                    }
                };
                prompt_map.insert(old, id);
            }
            // Follow-ups point at their first request, which now has a new id.
            for r in source.roots {
                if let (Value::Int(old), Value::Int(root)) = (&r[0], &r[1]) {
                    if let (Some(id), Some(root)) = (prompt_map.get(old), prompt_map.get(root)) {
                        tx.execute(
                            "UPDATE prompts SET root_id = ?2 WHERE id = ?1 AND root_id IS NULL",
                            params![*id, *root],
                        )?;
                    }
                }
            }
            let mut turns_added = 0;
            for r in source.turns {
                in_time()?;
                if exists(
                    "SELECT count(*) FROM turns WHERE owner = owner() AND started_at = ?1 AND duration_ms = ?2 AND output_tokens = ?3 AND source = ?4",
                    params![r[8], r[9], r[18], r[5]],
                )? {
                    continue;
                }
                let mut p = r.clone();
                p[0] = mapped(&prompt_map, &r[0]);
                p[1] = mapped(&app_map, &r[1]);
                tx.execute(
                    "INSERT INTO turns(owner, prompt_id, app_id, provider, model, effort, source, fresh, outcome, started_at, duration_ms, wait_ms, lookup_ms, first_token_ms, steps, tool_calls, renders, html_bytes, input_tokens, output_tokens, cache_read, cache_write, system_prompt, prompt_sections, prompt_hash, prompt_misses, tools_unused, tools_offered, tools_called, tools_granted, tool_requests)
                     VALUES (owner(), ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30)",
                    p,
                )?;
                turns_added += 1;
            }

            // allowed hosts, shared folders, virtual files
            for r in source.hosts {
                tx.execute("INSERT INTO allowed_hosts(owner, host, created_at) VALUES (owner(), ?1, ?2) ON CONFLICT DO NOTHING", r)?;
            }
            for r in source.folders {
                tx.execute("INSERT INTO folders(owner, name, path, created_at) VALUES (owner(), ?1, ?2, ?3) ON CONFLICT DO NOTHING", r)?;
            }
            // Folders of stored files, parents before their subfolders; a folder of
            // the same name in the same place is the same folder.
            let mut folder_map: HashMap<i64, i64> = HashMap::new();
            let mut pending = source.vfolders;
            while !pending.is_empty() {
                let before = pending.len();
                let mut later = Vec::new();
                for r in pending {
                    in_time()?;
                    let Value::Int(old) = r[0] else { continue };
                    let parent = match r[1] {
                        Value::Int(p) => match folder_map.get(&p) {
                            Some(n) => Value::Int(*n),
                            None => {
                                later.push(r);
                                continue;
                            }
                        },
                        _ => Value::Null,
                    };
                    let existing: Option<i64> = tx
                        .query_row(
                            "SELECT id FROM vfolders WHERE owner = owner() AND coalesce(parent_id, 0) = coalesce(?1, 0) AND name = ?2",
                            params![parent.clone(), r[2].clone()],
                            |row| row.get(0),
                        )
                        .optional()?;
                    let id = match existing {
                        Some(id) => id,
                        None => tx.insert(
                            "INSERT INTO vfolders(owner, parent_id, name, created_at, updated_at) VALUES (owner(), ?1, ?2, ?3, ?4)",
                            params![parent, r[2].clone(), r[3].clone(), r[4].clone()],
                        )?,
                    };
                    folder_map.insert(old, id);
                }
                if later.len() == before {
                    break; // parents that are not there: leave those folders out
                }
                pending = later;
            }
            let mut files_added = 0;
            for r in source.files {
                in_time()?;
                let folder = mapped(&folder_map, &r[14]);
                if exists(
                    "SELECT count(*) FROM vfiles WHERE owner = owner() AND sha256 = ?1 AND name = ?2 AND coalesce(folder_id, 0) = coalesce(?3, 0)",
                    params![r[3].clone(), r[0].clone(), folder.clone()],
                )? {
                    continue;
                }
                let mut p = r[..13].to_vec();
                p.push(folder);
                let id = tx.insert(
                    "INSERT INTO vfiles(owner, name, mime, size, sha256, description, tags, source, source_path, original_modified_at, created_at, updated_at, last_opened_at, open_count, folder_id)
                     VALUES (owner(), ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                    p,
                )?;
                tx.execute(
                    "INSERT INTO vfile_data(file_id, data) VALUES (?1, ?2)",
                    params![id, r[13]],
                )?;
                files_added += 1;
            }

            // connectors, and the vault settings that seal their secrets
            let remote_has_connectors = exists("SELECT count(*) FROM connectors WHERE owner = owner()", params![])?
                || exists(
                    "SELECT count(*) FROM meta WHERE owner = owner() AND key LIKE 'vault\\_%' ESCAPE '\\'",
                    params![],
                )?;
            let mut connectors_added = 0;
            if !remote_has_connectors {
                for r in source.vault {
                    tx.execute(
                        "INSERT INTO meta(owner, key, value) VALUES (owner(), ?1, ?2) ON CONFLICT DO NOTHING",
                        r,
                    )?;
                }
                for r in source.connectors {
                    tx.execute(
                        "INSERT INTO connectors(owner, id, enabled, updated_at) VALUES (owner(), ?1, ?2, ?3)",
                        r,
                    )?;
                    connectors_added += 1;
                }
                for r in source.connector_values {
                    tx.execute("INSERT INTO connector_values(owner, connector, key, value, secret) VALUES (owner(), ?1, ?2, ?3, ?4)", r)?;
                }
                for r in source.plugins {
                    tx.execute(
                        "INSERT INTO connector_plugins(owner, id, hash, approved_at) VALUES (owner(), ?1, ?2, ?3)",
                        r,
                    )?;
                }
            }
            tx.commit()?;
            Ok(json!({
                "apps": apps_added, "versions": versions_added, "prompts": prompts_added,
                "turns": turns_added, "files": files_added, "connectors": connectors_added,
                "connectors_skipped": remote_has_connectors,
            }))
        })();
        let _ = std::fs::remove_file(&tmp);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TurnRecord;

    #[test]
    fn export_then_import_round_trips() {
        let dir = std::env::temp_dir().join(format!("tenkts-rt-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("out.sqlite");

        let a = SqliteStore::in_memory();
        a.insert_app("make a clock", "Clock", "<html>clock</html>", "p", "m", "")
            .unwrap();
        a.export_to(&file).unwrap();

        let b = SqliteStore::in_memory();
        b.insert_app("other", "Other", "<html>other</html>", "p", "m", "")
            .unwrap();
        b.import_from(&file).unwrap();
        assert!(b.find_by_html("<html>clock</html>").unwrap().is_some());
        assert!(b.find_by_html("<html>other</html>").unwrap().is_none());

        let junk = dir.join("junk.sqlite");
        std::fs::write(&junk, "not a database").unwrap();
        assert!(b.import_from(&junk).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn owners_in_one_file_cannot_see_each_other() {
        let base = SqliteStore::in_memory();
        // The server keeps its accounts in the same file: they never leave with an export.
        base.db()
            .execute_batch("CREATE TABLE users (email TEXT); INSERT INTO users VALUES ('bob@x');")
            .unwrap();
        let ann = base.for_owner("ann").unwrap();
        let bob = base.for_owner("bob").unwrap();
        let a = ann
            .insert_app("timer", "Timer", "<p>ann-secret</p>", "p", "m", "")
            .unwrap();
        let b = bob
            .insert_app("clock", "Clock", "<p>bob-secret</p>", "p", "m", "")
            .unwrap();
        assert_ne!(a, b); // one id space: an id never means two apps
        ann.set_connector_values("email", &[("user".into(), "ann".into(), false)])
            .unwrap();
        ann.meta_set("k", "ann");
        ann.log_prompt("ann prompt").unwrap();
        ann.set_plugin_approval("ann-plugin", "ann-hash");
        ann.set_app_thumb(a, Some("data:image/png;base64,AA"))
            .unwrap();
        // A turn can name an id that is not the owner's; the export must still work.
        ann.insert_turn(&TurnRecord {
            app_id: Some(b),
            outcome: "ok".into(),
            started_at: 1,
            ..Default::default()
        })
        .unwrap();
        ann.vfile_insert(
            &crate::files::NewVFile {
                name: "a.txt".into(),
                folder_id: None,
                mime: "text/plain".into(),
                description: String::new(),
                tags: vec![],
                source: "t".into(),
                source_path: None,
                original_modified_at: None,
            },
            b"abc",
        )
        .unwrap();

        // Bob reaches nothing of Ann's, by id or by listing.
        assert!(bob.get(a).unwrap().is_none());
        assert!(bob.versions(a).unwrap().is_none());
        assert!(bob.app_source(a, None).unwrap().is_none());
        assert!(!bob.set_app_public(a, true).unwrap());
        assert!(!bob.delete_app(a).unwrap());
        assert!(bob.delete_current(a).unwrap().is_none());
        assert!(bob.edit_app(a, "x", "<p>no</p>", None).unwrap().is_none());
        assert!(bob.update_app(a, "x", "<p>no</p>", "p", "m").is_err());
        assert!(bob.find_by_html("<p>ann-secret</p>").unwrap().is_none());
        assert_eq!(bob.list_apps().unwrap().len(), 1);
        assert_eq!(bob.count_apps().unwrap(), 1);
        assert!(bob.rank("timer", 0.1, 5).unwrap().is_empty());
        assert!(bob.recent_prompts(10).unwrap().is_empty());
        assert!(bob.connector_enabled("email").is_none());
        assert!(bob.connector_values("email").is_empty());
        assert!(bob.secret_rows().unwrap().is_empty());
        assert_eq!(bob.meta_get("k"), None);
        assert!(bob.vfile_list("", "", "", 10).unwrap().is_empty());
        assert!(bob.vfile_data(1).is_none());
        assert_eq!(ann.get(a).unwrap().unwrap().html, "<p>ann-secret</p>");
        assert_eq!(ann.meta_get("k").as_deref(), Some("ann"));

        // Everyone has their own folders and settings under the same names.
        bob.meta_set("k", "bob");
        assert_eq!(ann.meta_get("k").as_deref(), Some("ann"));
        assert!(!ann.folders().is_empty() && !bob.folders().is_empty());
        bob.remove_folder(&bob.folders()[0].name).unwrap();
        assert_eq!(ann.folders().len(), bob.folders().len() + 1);

        // Clearing and exporting touch one library only.
        bob.set_plugin_approval("bob-plugin", "bob-hash");
        bob.log_prompt("bob-history").unwrap();
        let gone = bob
            .insert_app("wombat", "Wombat", "<p>w</p>", "p", "m", "")
            .unwrap();
        bob.delete_app(gone).unwrap();
        bob.insert_app("platypus", "Quokka", "<p>q</p>", "p", "m", "")
            .unwrap();
        let dir = std::env::temp_dir().join(format!("tenkts-own-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("ann.sqlite");
        ann.export_to(&out).unwrap();
        let raw = std::fs::read(&out).unwrap();
        assert!(!raw.windows(10).any(|w| w == b"bob-secret"));
        assert!(!raw.windows(5).any(|w| w == b"bob@x"));
        // Nor in the full-text index, or in what has no foreign key to carry it away.
        for word in [
            "platypus",
            "quokka",
            "wombat",
            "bob-history",
            "bob-plugin",
            "bob-hash",
        ] {
            let word = word.as_bytes();
            assert!(!raw.windows(word.len()).any(|w| w == word), "{word:?}");
        }
        let copy = SqliteStore::open(out).unwrap();
        assert_eq!(copy.list_apps().unwrap().len(), 1);
        assert_eq!(copy.connector_values("email").len(), 1);
        assert_eq!(
            copy.plugin_approval("ann-plugin").as_deref(),
            Some("ann-hash")
        );
        assert_eq!(copy.plugin_approval("bob-plugin"), None);
        assert_eq!(copy.vfile_list("", "", "", 10).unwrap().len(), 1);
        assert!(copy
            .vfile_data(copy.vfile_list("", "", "", 10).unwrap()[0].id)
            .is_some());
        assert!(copy.app_thumb(a).unwrap().is_some());
        assert!(copy.get(a).unwrap().is_some());
        assert_eq!(copy.versions(a).unwrap().unwrap().versions.len(), 1);
        assert_eq!(copy.rank("timer", 0.5, 5).unwrap().len(), 1); // the index survived
        assert!(ann.import_from(&dir.join("ann.sqlite")).is_err());
        drop(copy);
        std::fs::remove_dir_all(&dir).ok();

        bob.clear_apps().unwrap();
        assert_eq!(bob.count_apps().unwrap(), 0);
        assert_eq!(ann.count_apps().unwrap(), 1);
    }

    fn a_library_file(dir: &std::path::Path) -> std::path::PathBuf {
        let file = dir.join("merge.sqlite");
        let a = SqliteStore::in_memory();
        a.insert_app("make a clock", "Clock", "<p>clock</p>", "p", "m", "")
            .unwrap();
        a.export_to(&file).unwrap();
        file
    }

    #[test]
    fn a_file_with_a_view_is_refused_before_anything_runs() {
        let dir = std::env::temp_dir().join(format!("tenkts-view-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = a_library_file(&dir);
        Connection::open(&file)
            .unwrap()
            .execute_batch(
                "DROP TABLE folders;
                 CREATE VIEW folders AS WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c)
                    SELECT 'n' AS name, 'p' AS path, (SELECT count(*) FROM c) AS created_at;",
            )
            .unwrap();
        let store = SqliteStore::in_memory();
        let err = store.merge_from_file(&file).unwrap_err().to_string();
        assert!(err.contains("not a Tinker database"), "{err}");
        assert_eq!(store.count_apps().unwrap(), 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn reading_a_file_stops_at_its_time_limit() {
        let conn = Connection::open_in_memory().unwrap();
        let _limit = InterruptAfter::new(&conn, Duration::from_millis(50));
        let endless: rusqlite::Result<i64> = conn.query_row(
            "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) SELECT count(*) FROM c",
            [],
            |r| r.get(0),
        );
        assert!(endless.is_err());
    }

    #[test]
    fn a_merge_past_its_time_limit_adds_nothing_and_frees_the_library() {
        let dir = std::env::temp_dir().join(format!("tenkts-slow-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = a_library_file(&dir);
        let store = SqliteStore::in_memory();
        let err = store
            .merge_within(&file, MERGE_READING, Duration::ZERO)
            .unwrap_err()
            .to_string();
        assert!(err.contains("too much"), "{err}");
        assert_eq!(store.count_apps().unwrap(), 0);
        assert_eq!(store.merge_from_file(&file).unwrap()["apps"], 1);
        assert_eq!(store.count_apps().unwrap(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn clearing_a_library_leaves_the_others_searchable() {
        let base = SqliteStore::in_memory();
        let ann = base.for_owner("ann").unwrap();
        let bob = base.for_owner("bob").unwrap();
        ann.insert_app("a platypus timer", "T", "<p>a</p>", "p", "m", "")
            .unwrap();
        bob.insert_app("a platypus clock", "C", "<p>b</p>", "p", "m", "")
            .unwrap();
        ann.clear_apps().unwrap();
        assert!(ann.rank("platypus", 0.1, 5).unwrap().is_empty());
        assert_eq!(bob.rank("platypus", 0.1, 5).unwrap().len(), 1);
        let conn = base.db();
        let left: i64 = conn
            .query_row(
                "SELECT count(*) FROM apps_fts WHERE apps_fts MATCH 'timer'",
                params![],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn an_export_knows_every_table_of_a_library() {
        let store = SqliteStore::in_memory();
        let conn = store.db();
        let tables: Vec<(String, bool)> = conn
            .query(
                "SELECT m.name, EXISTS (SELECT 1 FROM pragma_table_info(m.name) WHERE name = 'owner')
                 FROM sqlite_master m WHERE m.type = 'table'
                 AND m.name NOT LIKE 'sqlite!_%' ESCAPE '!' AND m.name NOT LIKE 'apps!_fts%' ESCAPE '!'",
                params![],
            )
            .unwrap()
            .iter()
            .map(|r| (r.get(0).unwrap(), r.get(1).unwrap()))
            .collect();
        for (table, owned) in tables {
            let known = if owned {
                SqliteStore::OWNED.contains(&table.as_str())
            } else {
                table == "categories" || SqliteStore::BELONGING.iter().any(|(t, ..)| *t == table)
            };
            assert!(known, "export_to does not copy the table {table}");
        }
    }

    #[test]
    fn merges_another_library_without_duplicating() {
        let path = std::env::temp_dir().join(format!(
            "tenkts-merge-{}.sqlite",
            uuid::Uuid::new_v4().simple()
        ));
        {
            let local = SqliteStore::open(path.clone()).unwrap();
            let pr = local.log_prompt("tic tac toe").unwrap();
            let id = local
                .insert_app("tic tac toe", "Tic tac toe", "<p>x</p>", "p", "m", "")
                .unwrap();
            local.link_prompt(pr, id, false).unwrap();
            local
                .update_app(id, "bigger", "<p>xx</p>", "p", "m")
                .unwrap();
            local
                .insert_turn(&TurnRecord {
                    prompt_id: Some(pr),
                    app_id: Some(id),
                    outcome: "ok".into(),
                    started_at: 1000,
                    duration_ms: 5,
                    system_prompt: Some("scholar".into()),
                    prompt_sections: vec!["Citations".into()],
                    prompt_hash: Some("feedfacecafebeef".into()),
                    prompt_misses: vec!["Themes".into()],
                    tools_unused: Some(vec!["split_ui".into()]),
                    tools_offered: Some(vec!["render_ui".into(), "split_ui".into()]),
                    tools_called: Some(vec!["render_ui".into()]),
                    tools_granted: Some(vec!["split_ui".into()]),
                    tool_requests: Some(vec![serde_json::json!({ "tool": "request_tools", "outcome": "granted" })]),
                    ..Default::default()
                })
                .unwrap();
            local
                .vfile_insert(
                    &crate::files::NewVFile {
                        name: "a.txt".into(),
                        folder_id: None,
                        mime: "text/plain".into(),
                        description: String::new(),
                        tags: vec![],
                        source: "t".into(),
                        source_path: None,
                        original_modified_at: None,
                    },
                    b"abc",
                )
                .unwrap();
            // the same file again, two folders down
            let (docs, _) = local.vfolder_create(None, "docs").unwrap();
            let (sub, _) = local.vfolder_create(Some(docs.id), "sub").unwrap();
            local
                .vfile_insert(
                    &crate::files::NewVFile {
                        name: "a.txt".into(),
                        folder_id: Some(sub.id),
                        mime: "text/plain".into(),
                        description: String::new(),
                        tags: vec![],
                        source: "t".into(),
                        source_path: None,
                        original_modified_at: None,
                    },
                    b"abc",
                )
                .unwrap();
            local
                .set_connector_values("email", &[("user".into(), "me".into(), false)])
                .unwrap();
        }
        let other = SqliteStore::in_memory();
        let first = other.merge_from_file(&path).unwrap();
        assert_eq!(first["apps"], 1);
        assert_eq!(first["versions"], 2);
        assert_eq!(first["turns"], 1);
        let copied: (String, String, String) = other
            .db()
            .query_row(
                "SELECT system_prompt, prompt_sections, prompt_hash FROM turns",
                params![],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            copied,
            (
                "scholar".into(),
                r#"["Citations"]"#.into(),
                "feedfacecafebeef".into()
            )
        );
        let copied: (String, String) = other
            .db()
            .query_row(
                "SELECT prompt_misses, tools_unused FROM turns",
                params![],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(copied, (r#"["Themes"]"#.into(), r#"["split_ui"]"#.into()));
        let copied: (String, String) = other
            .db()
            .query_row(
                "SELECT tools_offered, tools_called FROM turns",
                params![],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            copied,
            (
                r#"["render_ui","split_ui"]"#.into(),
                r#"["render_ui"]"#.into()
            )
        );
        let copied: (String, String) = other
            .db()
            .query_row(
                "SELECT tools_granted, tool_requests FROM turns",
                params![],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(copied.0, r#"["split_ui"]"#);
        assert!(copied.1.contains(r#""tool":"request_tools""#));
        assert_eq!(first["files"], 2);
        assert_eq!(first["connectors"], 1);
        let folders = other.vfolders().unwrap();
        let sub = folders.iter().find(|f| f.name == "sub").unwrap();
        let docs = folders.iter().find(|f| f.name == "docs").unwrap();
        assert_eq!(sub.parent_id, Some(docs.id));
        assert_eq!(other.vfile_folder(Some(sub.id)).unwrap().len(), 1);
        let app = other.list_apps().unwrap();
        assert_eq!(app.len(), 1);
        assert_eq!(
            other.versions(app[0].id).unwrap().unwrap().versions.len(),
            2
        );
        let again = other.merge_from_file(&path).unwrap();
        assert_eq!(again["apps"], 0);
        assert_eq!(again["turns"], 0);
        assert_eq!(again["files"], 0);
        assert_eq!(other.vfolders().unwrap().len(), 2);
        assert_eq!(other.count_apps().unwrap(), 1);
        let _ = std::fs::remove_file(path);
    }
}
