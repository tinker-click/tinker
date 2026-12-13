//! The schema, and upgrading older library files to it.

use super::SqliteStore;
use crate::model::*;
use rusqlite::Connection;

pub(super) const SCHEMA_VERSION: i32 = 29;

/// The categories an app can be put in, in the order to show them ("other", the
/// one for apps with none, is always last). To add one, add its id here and its
/// `apps.category.<id>` name to every file in `ui/locales`; each library gets it
/// the next time it is opened (see `seed_categories`).
const DEFAULT_CATEGORIES: [&str; 12] = [
    "games",
    "stories",
    "tools",
    "work",
    "office",
    "music",
    "education",
    "development",
    "science",
    "exploration",
    "art",
    "other",
];

const SCHEMA: &str = "
-- The categories an app can be put in (see `DEFAULT_CATEGORIES`): the id an app
-- keeps in `apps.category`, and the place in the lists. The interface names a
-- category by its id (`apps.category.<id>`).
CREATE TABLE IF NOT EXISTS categories (
    id       TEXT PRIMARY KEY,
    position INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS prompts (
    id          INTEGER PRIMARY KEY,
    owner       TEXT NOT NULL DEFAULT '',
    text        TEXT NOT NULL,
    app_id      INTEGER REFERENCES apps(id) ON DELETE SET NULL,
    from_cache  INTEGER NOT NULL DEFAULT 0,
    created_at  INTEGER NOT NULL,
    -- the first request of the conversation it was asked in; NULL: it is one
    root_id     INTEGER REFERENCES prompts(id) ON DELETE SET NULL
);
CREATE TABLE IF NOT EXISTS apps (
    id           INTEGER PRIMARY KEY,
    owner        TEXT NOT NULL DEFAULT '',   -- whose library it is (see `SqliteStore::for_owner`)
    prompt       TEXT NOT NULL,      -- the request(s) that produced it, joined with ' → '
    prompt_norm  TEXT NOT NULL,
    title        TEXT NOT NULL,
    html         TEXT NOT NULL,
    provider     TEXT,
    model        TEXT,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL,
    last_used_at INTEGER NOT NULL,
    use_count    INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS apps_prompt_norm ON apps(prompt_norm);
-- Every saved state of an app (see `SqliteStore::record_version`). `apps` always holds
-- the latest one, which is the only one the library searches and opens; older
-- rows exist for `/app-versions`. `tools/migrate_app_versions.py` backfills
-- databases created before this table existed; keep the two definitions in sync.
CREATE TABLE IF NOT EXISTS app_versions (
    id            INTEGER PRIMARY KEY,
    app_id        INTEGER NOT NULL REFERENCES apps(id) ON DELETE CASCADE,
    version       INTEGER NOT NULL,     -- 1, 2, 3 … per app
    kind          TEXT NOT NULL,        -- created | refined | restored | migrated
    request       TEXT NOT NULL,        -- the user request behind this version
    prompt        TEXT NOT NULL,        -- the app's whole request chain at this point
    title         TEXT NOT NULL,
    html          TEXT NOT NULL,
    html_bytes    INTEGER NOT NULL,
    sha256        TEXT NOT NULL,
    lines_added   INTEGER NOT NULL,     -- against the previous version
    lines_removed INTEGER NOT NULL,
    provider      TEXT,
    model         TEXT,
    restored_from INTEGER,              -- version number a 'restored' version copies
    created_at    INTEGER NOT NULL,
    UNIQUE (app_id, version)
);
-- The extra windows of an app (window 1, 2, … to the right of the app itself),
-- saved as they stand: only the app has versions. Their widths live in
-- `apps.layout` (see `SqliteStore::set_windows`).
CREATE TABLE IF NOT EXISTS app_windows (
    app_id INTEGER NOT NULL REFERENCES apps(id) ON DELETE CASCADE,
    idx    INTEGER NOT NULL,     -- 1, 2, 3 … left to right
    title  TEXT NOT NULL,
    html   TEXT NOT NULL,
    PRIMARY KEY (app_id, idx)
);
-- The picture of an app taken when its owner made it public (a small image data URL).
CREATE TABLE IF NOT EXISTS app_thumbs (
    app_id INTEGER PRIMARY KEY REFERENCES apps(id) ON DELETE CASCADE,
    data   TEXT NOT NULL,
    rev    TEXT
);
-- Hosts the user allowed for web requests; kept across tasks and restarts.
CREATE TABLE IF NOT EXISTS allowed_hosts (
    owner      TEXT NOT NULL DEFAULT '',
    host       TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (owner, host)
);
-- Folders shared with the agent and the apps it builds (see `folders.rs`).
CREATE TABLE IF NOT EXISTS folders (
    owner      TEXT NOT NULL DEFAULT '',
    name       TEXT NOT NULL COLLATE NOCASE,
    path       TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (owner, name)
);
-- Folders of virtual files. `parent_id` NULL is the root; deleting a folder
-- deletes what is in it.
CREATE TABLE IF NOT EXISTS vfolders (
    id         INTEGER PRIMARY KEY,
    owner      TEXT NOT NULL DEFAULT '',
    parent_id  INTEGER REFERENCES vfolders(id) ON DELETE CASCADE,
    name       TEXT NOT NULL COLLATE NOCASE,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS vfolders_name ON vfolders(owner, coalesce(parent_id, 0), name);
-- Virtual files (see `files.rs`): metadata here, bytes in `vfile_data`, so
-- listing and searching never load file contents. `folder_id` NULL is the root.
CREATE TABLE IF NOT EXISTS vfiles (
    id                   INTEGER PRIMARY KEY,
    owner                TEXT NOT NULL DEFAULT '',
    name                 TEXT NOT NULL,
    folder_id            INTEGER REFERENCES vfolders(id) ON DELETE CASCADE,
    mime                 TEXT NOT NULL,
    size                 INTEGER NOT NULL,
    sha256               TEXT NOT NULL,
    description          TEXT NOT NULL DEFAULT '',
    tags                 TEXT NOT NULL DEFAULT '',   -- comma-separated, lowercase
    source               TEXT NOT NULL DEFAULT '',
    source_path          TEXT,
    original_modified_at INTEGER,
    created_at           INTEGER NOT NULL,
    updated_at           INTEGER NOT NULL,
    last_opened_at       INTEGER,
    open_count           INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS vfile_data (
    file_id INTEGER PRIMARY KEY REFERENCES vfiles(id) ON DELETE CASCADE,
    data    BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS meta (
    owner TEXT NOT NULL DEFAULT '',
    key   TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (owner, key)
);
-- Connectors (email, …): one row per connector, one per configuration value.
-- Secret values (passwords, tokens) are stored sealed; see `vault.rs`.
CREATE TABLE IF NOT EXISTS connectors (
    owner      TEXT NOT NULL DEFAULT '',
    id         TEXT NOT NULL,
    enabled    INTEGER NOT NULL DEFAULT 1,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (owner, id)
);
CREATE TABLE IF NOT EXISTS connector_values (
    owner     TEXT NOT NULL DEFAULT '',
    connector TEXT NOT NULL,
    key       TEXT NOT NULL,
    value     TEXT NOT NULL,
    secret    INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (owner, connector, key),
    FOREIGN KEY (owner, connector) REFERENCES connectors(owner, id) ON DELETE CASCADE
);
-- Connector plugins the user has approved: the hash of the manifest that was
-- shown on the approval card. A plugin whose files changed is asked again.
CREATE TABLE IF NOT EXISTS connector_plugins (
    owner       TEXT NOT NULL DEFAULT '',
    id          TEXT NOT NULL,
    hash        TEXT NOT NULL,
    approved_at INTEGER NOT NULL,
    PRIMARY KEY (owner, id)
);
-- One row per user request that reached the agent (see `TurnRecord`).
CREATE TABLE IF NOT EXISTS turns (
    id             INTEGER PRIMARY KEY,
    owner          TEXT NOT NULL DEFAULT '',
    prompt_id      INTEGER REFERENCES prompts(id) ON DELETE SET NULL,
    app_id         INTEGER REFERENCES apps(id) ON DELETE SET NULL,
    provider       TEXT,
    model          TEXT,
    effort         TEXT,
    source         TEXT NOT NULL,       -- 'model' or 'library'
    fresh          INTEGER NOT NULL,    -- 1: first request of a conversation, 0: a refinement
    outcome        TEXT NOT NULL,       -- ok | error | refused | cancelled
    started_at     INTEGER NOT NULL,
    duration_ms    INTEGER NOT NULL,    -- wall clock, including time the user spent answering dialogs
    wait_ms        INTEGER NOT NULL,    -- the part spent waiting for the user (approvals, choices)
    lookup_ms      INTEGER NOT NULL,    -- library search
    first_token_ms INTEGER,             -- start of the turn to the first streamed event
    steps          INTEGER NOT NULL,    -- model calls
    tool_calls     INTEGER NOT NULL,
    renders        INTEGER NOT NULL,
    html_bytes     INTEGER NOT NULL,
    input_tokens   INTEGER NOT NULL,
    output_tokens  INTEGER NOT NULL,
    cache_read     INTEGER NOT NULL,
    cache_write    INTEGER NOT NULL,
    system_prompt  TEXT,                -- the prompt library id; NULL without a model call
    prompt_sections TEXT,               -- JSON array of the marked sections it got
    prompt_hash    TEXT,                -- 16 hex digits of the SHA-256 of the prompt's text
    prompt_misses  TEXT,                -- JSON array: sections left out whose tools were called
    tools_unused   TEXT,                -- JSON array: tools offered but not called (first turn only)
    tools_offered  TEXT,                -- JSON array: tools offered to the model; NULL without a model call
    tools_called   TEXT,                -- JSON array: tools the model called, each once, in first-call order
    tools_granted  TEXT,                -- JSON array: tools added because the model asked for them
    tool_requests  TEXT                 -- JSON array: each call asking for tools, what it asked and how it ended
);
CREATE VIRTUAL TABLE IF NOT EXISTS apps_fts USING fts5(
    prompt, title, content='apps', content_rowid='id', tokenize='unicode61 remove_diacritics 2'
);
CREATE TRIGGER IF NOT EXISTS apps_ai AFTER INSERT ON apps BEGIN
    INSERT INTO apps_fts(rowid, prompt, title) VALUES (new.id, new.prompt, new.title);
END;
CREATE TRIGGER IF NOT EXISTS apps_ad AFTER DELETE ON apps BEGIN
    INSERT INTO apps_fts(apps_fts, rowid, prompt, title) VALUES ('delete', old.id, old.prompt, old.title);
END;
CREATE TRIGGER IF NOT EXISTS apps_au AFTER UPDATE OF prompt, title ON apps BEGIN
    INSERT INTO apps_fts(apps_fts, rowid, prompt, title) VALUES ('delete', old.id, old.prompt, old.title);
    INSERT INTO apps_fts(rowid, prompt, title) VALUES (new.id, new.prompt, new.title);
END;
";

impl SqliteStore {
    pub(super) fn init(conn: &Connection) -> rusqlite::Result<()> {
        super::tune(conn)?;
        let version: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        conn.execute_batch(SCHEMA)?;
        if version < 7 {
            Self::migrate_v7(conn)?;
        }
        if version < 8 {
            Self::migrate_v8(conn)?;
        }
        if version < 9 {
            Self::migrate_v9(conn)?;
        }
        if version < 10 {
            Self::migrate_v10(conn)?;
        }
        if version < 11 {
            Self::migrate_v11(conn)?;
        }
        if version < 12 {
            Self::migrate_v12(conn)?;
        }
        if version < 13 {
            Self::migrate_v13(conn)?;
        }
        if version < 15 {
            Self::migrate_v15(conn)?;
        }
        if version < 16 {
            Self::migrate_v16(conn)?;
        }
        if version < 17 {
            Self::migrate_v17(conn)?;
        }
        if version < 18 {
            Self::migrate_v18(conn)?;
        }
        if version < 19 {
            Self::migrate_v19(conn)?;
        }
        if version < 20 {
            Self::migrate_v20(conn)?;
        }
        if version < 21 {
            Self::migrate_v21(conn)?;
        }
        if version < 22 {
            Self::migrate_v22(conn)?;
        }
        if version < 23 {
            Self::migrate_v23(conn)?;
        }
        if version < 24 {
            Self::migrate_v24(conn)?;
        }
        if version < 25 {
            Self::migrate_v25(conn)?;
        }
        if version < 26 {
            Self::migrate_v26(conn)?;
        }
        if version < 27 {
            Self::migrate_v27(conn)?;
        }
        if version < 28 {
            Self::migrate_v28(conn)?;
        }
        if version < 29 {
            Self::migrate_v29(conn)?;
        }
        if version == 1 {
            Self::migrate_v2(conn)?;
        }
        // After the migrations: a file from before version 15 has no `owner` column until then.
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS apps_owner ON apps(owner, last_used_at);
             CREATE INDEX IF NOT EXISTS apps_public ON apps(owner) WHERE public = 1 AND deleted_at IS NULL;
             CREATE INDEX IF NOT EXISTS meta_key ON meta(key);
             CREATE INDEX IF NOT EXISTS prompts_owner ON prompts(owner, id);
             CREATE INDEX IF NOT EXISTS prompts_root ON prompts(root_id);
             CREATE INDEX IF NOT EXISTS vfiles_created ON vfiles(owner, created_at);
             CREATE INDEX IF NOT EXISTS vfiles_folder ON vfiles(owner, folder_id);
             CREATE INDEX IF NOT EXISTS turns_started ON turns(owner, started_at);",
        )?;
        Self::seed_categories(conn)?;
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)
    }

    /// Add columns to `apps` and `app_versions` unless they already exist.
    fn add_columns(conn: &Connection, columns: &[(&str, &str)]) -> rusqlite::Result<()> {
        for table in ["apps", "app_versions"] {
            for (name, kind) in columns {
                let has: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name = ?2",
                    [table, name],
                    |r| r.get(0),
                )?;
                if has == 0 {
                    conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {name} {kind};"))?;
                }
            }
        }
        Ok(())
    }

    /// Version 7 adds soft delete (`/app-delete`): `deleted_at` on apps and versions.
    fn migrate_v7(conn: &Connection) -> rusqlite::Result<()> {
        Self::add_columns(conn, &[("deleted_at", "INTEGER")])
    }

    /// Version 8 saves the second window of a split screen with the app:
    /// its HTML and title, and the first window's width in percent.
    fn migrate_v8(conn: &Connection) -> rusqlite::Result<()> {
        Self::add_columns(
            conn,
            &[("html2", "TEXT"), ("title2", "TEXT"), ("split", "INTEGER")],
        )
    }

    /// Version 9 replaces the single second window with any number of them:
    /// rows in `app_windows` and the widths in `apps.layout`. A second window
    /// saved by version 8 (`html2`, `title2`, `split`) becomes window 1; those
    /// columns stay where they are, unused.
    fn migrate_v9(conn: &Connection) -> rusqlite::Result<()> {
        let has: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('apps') WHERE name = 'layout'",
            [],
            |r| r.get(0),
        )?;
        if has == 0 {
            conn.execute_batch("ALTER TABLE apps ADD COLUMN layout TEXT;")?;
        }
        conn.execute_batch(
            "INSERT OR IGNORE INTO app_windows(app_id, idx, title, html)
                 SELECT id, 1, coalesce(title2, ''), html2 FROM apps WHERE html2 IS NOT NULL;
             UPDATE apps SET layout = '[' || coalesce(split, 50) || ',' || (100 - coalesce(split, 50)) || ']'
                 WHERE html2 IS NOT NULL AND layout IS NULL;",
        )
    }

    /// Version 10 records the interface language an app was created in
    /// (`apps.language`, a code such as `fr-ca`; NULL when unknown, as for apps
    /// made before this version or imported from a file).
    fn migrate_v10(conn: &Connection) -> rusqlite::Result<()> {
        let has: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('apps') WHERE name = 'language'",
            [],
            |r| r.get(0),
        )?;
        if has == 0 {
            conn.execute_batch("ALTER TABLE apps ADD COLUMN language TEXT;")?;
        }
        Ok(())
    }

    /// Version 11 adds `apps.public`: 1 when the owner shares the app with the
    /// other people on a TenKts server (0, the default, keeps it private).
    fn migrate_v11(conn: &Connection) -> rusqlite::Result<()> {
        let has: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('apps') WHERE name = 'public'",
            [],
            |r| r.get(0),
        )?;
        if has == 0 {
            conn.execute_batch("ALTER TABLE apps ADD COLUMN public INTEGER NOT NULL DEFAULT 0;")?;
        }
        Ok(())
    }

    /// Version 12 adds `apps.anon_readable`: 1 when the app (once it is public) may
    /// be read by people who are not signed in to the server.
    fn migrate_v12(conn: &Connection) -> rusqlite::Result<()> {
        let has: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('apps') WHERE name = 'anon_readable'",
            [],
            |r| r.get(0),
        )?;
        if has == 0 {
            conn.execute_batch(
                "ALTER TABLE apps ADD COLUMN anon_readable INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        Ok(())
    }

    /// Version 13 adds `apps.category`: the user's category for the app (see
    /// `categories`); NULL, the default, counts as "other".
    fn migrate_v13(conn: &Connection) -> rusqlite::Result<()> {
        let has: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('apps') WHERE name = 'category'",
            [],
            |r| r.get(0),
        )?;
        if has == 0 {
            conn.execute_batch("ALTER TABLE apps ADD COLUMN category TEXT;")?;
        }
        Ok(())
    }

    /// Version 21 adds `apps.prompts_public`: 1 when the people a public app is
    /// shared with also see the requests that made it. Apps already public showed
    /// them before, so they keep doing so; from now on it is off unless asked for.
    fn migrate_v21(conn: &Connection) -> rusqlite::Result<()> {
        let has: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('apps') WHERE name = 'prompts_public'",
            [],
            |r| r.get(0),
        )?;
        if has == 0 {
            conn.execute_batch(
                "ALTER TABLE apps ADD COLUMN prompts_public INTEGER NOT NULL DEFAULT 0;
                 UPDATE apps SET prompts_public = 1 WHERE public = 1;",
            )?;
        }
        Ok(())
    }

    /// Version 22 adds `apps.design_system`: the name of the design system selected
    /// on the app's last turn, when it was a built-in or public one (the gallery
    /// filters by it). NULL, the default, shows as none: nothing recorded it before.
    fn migrate_v22(conn: &Connection) -> rusqlite::Result<()> {
        let has: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('apps') WHERE name = 'design_system'",
            [],
            |r| r.get(0),
        )?;
        if has == 0 {
            conn.execute_batch("ALTER TABLE apps ADD COLUMN design_system TEXT;")?;
        }
        Ok(())
    }

    /// Version 23 renames the built-in design systems: apps recorded under an old
    /// name take the new one, so the gallery's filter shows only the new ones.
    fn migrate_v23(conn: &Connection) -> rusqlite::Result<()> {
        for (old, new) in tinker_core::design::RENAMED {
            conn.execute(
                "UPDATE apps SET design_system = ?2 WHERE design_system = ?1",
                [old, new],
            )?;
        }
        Ok(())
    }

    /// Version 24 adds `app_thumbs.rev`, a fingerprint of the picture, so listing the
    /// public apps does not read every picture to work it out.
    fn migrate_v24(conn: &Connection) -> rusqlite::Result<()> {
        let has: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('app_thumbs') WHERE name = 'rev'",
            [],
            |r| r.get(0),
        )?;
        if has == 0 {
            conn.execute_batch("ALTER TABLE app_thumbs ADD COLUMN rev TEXT")?;
        }
        let thumbs: Vec<(i64, String)> = conn
            .prepare("SELECT app_id, data FROM app_thumbs WHERE rev IS NULL")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, data) in thumbs {
            conn.execute(
                "UPDATE app_thumbs SET rev = ?2 WHERE app_id = ?1",
                rusqlite::params![id, Self::thumb_rev(&data)],
            )?;
        }
        Ok(())
    }

    /// Version 26 adds `apps.description`: what the gallery says about the app, written
    /// as it is made public. NULL, the default, shows its first request instead.
    fn migrate_v26(conn: &Connection) -> rusqlite::Result<()> {
        let has: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('apps') WHERE name = 'description'",
            [],
            |r| r.get(0),
        )?;
        if has == 0 {
            conn.execute_batch("ALTER TABLE apps ADD COLUMN description TEXT;")?;
        }
        Ok(())
    }

    /// Version 27 adds `apps.completed`: 1 when the owner marked the app completed
    /// (App > Lock, `/app-lock`). A completed app is frozen: it
    /// is not refined, edited, restored to another version or stepped through
    /// until it is unlocked (App > Edit) (see `SqliteStore::ensure_editable`).
    fn migrate_v27(conn: &Connection) -> rusqlite::Result<()> {
        let has: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('apps') WHERE name = 'completed'",
            [],
            |r| r.get(0),
        )?;
        if has == 0 {
            conn.execute_batch("ALTER TABLE apps ADD COLUMN completed INTEGER NOT NULL DEFAULT 0;")?;
        }
        Ok(())
    }

    /// Version 25 gives back their first request to the apps saved as new from the
    /// app on screen (the model gave a refinement a new title), which were keyed by
    /// that follow-up alone, so lists described them by it. Such an app's request
    /// was a follow-up in a conversation whose first request made or opened an
    /// earlier app: it now starts with that app's first request.
    fn migrate_v25(conn: &Connection) -> rusqlite::Result<()> {
        let found: Vec<(i64, String, String)> = conn
            .prepare(
                "SELECT a.id, a.prompt, f.prompt FROM apps a
                 JOIN prompts p ON p.id = (SELECT min(id) FROM prompts
                                           WHERE app_id = a.id AND from_cache = 0 AND owner = a.owner)
                 JOIN prompts r ON r.id = p.root_id
                 JOIN apps f ON f.id = r.app_id AND f.id <> a.id AND f.owner = a.owner
                            AND f.created_at <= a.created_at
                 WHERE instr(a.prompt, ' → ') = 0
                   AND coalesce(a.provider, '') NOT IN ('shared', 'sample', 'file')",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let tx = conn.unchecked_transaction()?;
        for (id, prompt, from) in found {
            let first = from.split(" → ").next().unwrap_or_default().trim();
            if first.is_empty() || first == prompt.trim() {
                continue;
            }
            let chain = format!("{first} → {}", prompt.trim());
            tx.execute(
                "UPDATE apps SET prompt = ?2, prompt_norm = ?3 WHERE id = ?1",
                rusqlite::params![id, chain, normalize(&chain)],
            )?;
        }
        tx.commit()
    }

    /// Version 17 adds `prompts.root_id`: the first request of the conversation a
    /// prompt was a follow-up in (`/prompts-show` shows them as a tree). Nothing
    /// recorded that before, so it is worked out from the turns: a first request
    /// (`fresh`) starts a conversation, and a follow-up belongs to the latest one
    /// active in the last 12 hours whose app is not a different one. Prompts with
    /// no turn stay roots.
    fn migrate_v17(conn: &Connection) -> rusqlite::Result<()> {
        let has: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('prompts') WHERE name = 'root_id'",
            [],
            |r| r.get(0),
        )?;
        if has > 0 {
            return Ok(());
        }
        conn.execute_batch(
            "ALTER TABLE prompts ADD COLUMN root_id INTEGER REFERENCES prompts(id) ON DELETE SET NULL;",
        )?;
        Self::backfill_prompt_roots(conn)
    }

    /// Which system prompt each turn got. Older turns keep NULL.
    fn migrate_v18(conn: &Connection) -> rusqlite::Result<()> {
        Self::add_turn_columns(
            conn,
            &[
                ("system_prompt", "TEXT"),
                ("prompt_sections", "TEXT"),
                ("prompt_hash", "TEXT"),
            ],
        )
    }

    /// Which sections a turn missed, and which tools a first turn left unused.
    fn migrate_v19(conn: &Connection) -> rusqlite::Result<()> {
        Self::add_turn_columns(conn, &[("prompt_misses", "TEXT"), ("tools_unused", "TEXT")])
    }

    /// Which tools each turn was offered and which it called. Older turns keep NULL.
    fn migrate_v28(conn: &Connection) -> rusqlite::Result<()> {
        Self::add_turn_columns(conn, &[("tools_offered", "TEXT"), ("tools_called", "TEXT")])
    }

    /// Which tools each turn was given because the model asked for them, and
    /// each call that asked. Older turns keep NULL.
    fn migrate_v29(conn: &Connection) -> rusqlite::Result<()> {
        Self::add_turn_columns(conn, &[("tools_granted", "TEXT"), ("tool_requests", "TEXT")])
    }

    /// Version 20 puts stored files in folders (`vfolders`): `vfiles.folder_id`,
    /// NULL for the root, where every file stored before stays.
    fn migrate_v20(conn: &Connection) -> rusqlite::Result<()> {
        let has: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('vfiles') WHERE name = 'folder_id'",
            [],
            |r| r.get(0),
        )?;
        if has == 0 {
            conn.execute_batch(
                "ALTER TABLE vfiles ADD COLUMN folder_id INTEGER REFERENCES vfolders(id) ON DELETE CASCADE;",
            )?;
        }
        Ok(())
    }

    /// Add columns to `turns` unless they already exist.
    fn add_turn_columns(conn: &Connection, columns: &[(&str, &str)]) -> rusqlite::Result<()> {
        for (name, kind) in columns {
            let has: i64 = conn.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('turns') WHERE name = ?1",
                [name],
                |r| r.get(0),
            )?;
            if has == 0 {
                conn.execute_batch(&format!("ALTER TABLE turns ADD COLUMN {name} {kind};"))?;
            }
        }
        Ok(())
    }

    fn backfill_prompt_roots(conn: &Connection) -> rusqlite::Result<()> {
        struct Root {
            id: i64,
            at: i64,
            app: Option<i64>,
        }
        const WINDOW: i64 = 12 * 3600;
        let turns: Vec<(String, i64, bool, i64, Option<i64>)> = conn
            .prepare(
                "SELECT t.owner, t.prompt_id, t.fresh, t.started_at, p.app_id
                 FROM turns t JOIN prompts p ON p.id = t.prompt_id ORDER BY t.owner, t.id",
            )?
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get::<_, i64>(2)? != 0,
                    r.get(3)?,
                    r.get(4)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let tx = conn.unchecked_transaction()?;
        let mut owner: Option<String> = None;
        let mut roots: Vec<Root> = Vec::new(); // the conversations still open, oldest first
        for (who, id, fresh, at, app) in turns {
            if owner.as_deref() != Some(who.as_str()) {
                roots.clear();
                owner = Some(who);
            }
            roots.retain(|r| at - r.at <= WINDOW);
            let open = if fresh {
                None
            } else {
                roots
                    .iter_mut()
                    .rev()
                    .find(|r| app.is_none() || r.app.is_none() || r.app == app)
            };
            match open {
                Some(r) => {
                    if r.id != id {
                        tx.execute("UPDATE prompts SET root_id = ?1 WHERE id = ?2", [r.id, id])?;
                    }
                    r.at = at;
                    r.app = r.app.or(app);
                }
                None => {
                    roots.push(Root { id, at, app });
                    if roots.len() > 10 {
                        roots.remove(0);
                    }
                }
            }
        }
        tx.commit()
    }

    /// Version 16 adds `apps.citations`: the sources the app cites, as set by the
    /// model's `set_citations` with the Scholar prompt (a JSON array in the form
    /// of `tinker_core::tools::citations`); NULL when it cites none.
    fn migrate_v16(conn: &Connection) -> rusqlite::Result<()> {
        let has: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('apps') WHERE name = 'citations'",
            [],
            |r| r.get(0),
        )?;
        if has == 0 {
            conn.execute_batch("ALTER TABLE apps ADD COLUMN citations TEXT;")?;
        }
        Ok(())
    }

    /// Version 15 lets one file hold the libraries of many people: an `owner`
    /// column on what belongs to a person (every existing row gets the owner `""`,
    /// the owner of a library from before), and the tables keyed by a name or id
    /// are rebuilt with the owner in their key. `tools/migrate_to_single_db.py`
    /// merges the per-user files of a server into one file.
    fn migrate_v15(conn: &Connection) -> rusqlite::Result<()> {
        let has_owner = |table: &str| -> rusqlite::Result<bool> {
            Ok(conn.query_row(
                "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name = 'owner'",
                [table],
                |r| r.get::<_, i64>(0),
            )? > 0)
        };
        for table in ["apps", "prompts", "turns", "vfiles"] {
            if !has_owner(table)? {
                conn.execute_batch(&format!(
                    "ALTER TABLE {table} ADD COLUMN owner TEXT NOT NULL DEFAULT '';"
                ))?;
            }
        }
        if has_owner("meta")? {
            return Ok(());
        }
        // The rebuild steps of https://sqlite.org/lang_altertable.html, with foreign keys off.
        conn.pragma_update(None, "foreign_keys", "OFF")?;
        let rebuilt = conn.execute_batch(
            "BEGIN;
             CREATE TABLE allowed_hosts_new (
                 owner TEXT NOT NULL DEFAULT '', host TEXT NOT NULL, created_at INTEGER NOT NULL,
                 PRIMARY KEY (owner, host));
             INSERT INTO allowed_hosts_new(owner, host, created_at) SELECT '', host, created_at FROM allowed_hosts;
             DROP TABLE allowed_hosts;
             ALTER TABLE allowed_hosts_new RENAME TO allowed_hosts;

             CREATE TABLE folders_new (
                 owner TEXT NOT NULL DEFAULT '', name TEXT NOT NULL COLLATE NOCASE, path TEXT NOT NULL,
                 created_at INTEGER NOT NULL, PRIMARY KEY (owner, name));
             INSERT INTO folders_new(owner, name, path, created_at) SELECT '', name, path, created_at FROM folders;
             DROP TABLE folders;
             ALTER TABLE folders_new RENAME TO folders;

             CREATE TABLE meta_new (
                 owner TEXT NOT NULL DEFAULT '', key TEXT NOT NULL, value TEXT NOT NULL,
                 PRIMARY KEY (owner, key));
             INSERT INTO meta_new(owner, key, value) SELECT '', key, value FROM meta;
             DROP TABLE meta;
             ALTER TABLE meta_new RENAME TO meta;

             CREATE TABLE connector_plugins_new (
                 owner TEXT NOT NULL DEFAULT '', id TEXT NOT NULL, hash TEXT NOT NULL,
                 approved_at INTEGER NOT NULL, PRIMARY KEY (owner, id));
             INSERT INTO connector_plugins_new(owner, id, hash, approved_at)
                 SELECT '', id, hash, approved_at FROM connector_plugins;
             DROP TABLE connector_plugins;
             ALTER TABLE connector_plugins_new RENAME TO connector_plugins;

             CREATE TABLE connectors_new (
                 owner TEXT NOT NULL DEFAULT '', id TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 1,
                 updated_at INTEGER NOT NULL, PRIMARY KEY (owner, id));
             INSERT INTO connectors_new(owner, id, enabled, updated_at)
                 SELECT '', id, enabled, updated_at FROM connectors;
             CREATE TABLE connector_values_new (
                 owner TEXT NOT NULL DEFAULT '', connector TEXT NOT NULL, key TEXT NOT NULL,
                 value TEXT NOT NULL, secret INTEGER NOT NULL DEFAULT 0,
                 PRIMARY KEY (owner, connector, key),
                 FOREIGN KEY (owner, connector) REFERENCES connectors(owner, id) ON DELETE CASCADE);
             INSERT INTO connector_values_new(owner, connector, key, value, secret)
                 SELECT '', connector, key, value, secret FROM connector_values;
             DROP TABLE connector_values;
             DROP TABLE connectors;
             ALTER TABLE connectors_new RENAME TO connectors;
             ALTER TABLE connector_values_new RENAME TO connector_values;
             COMMIT;",
        );
        if rebuilt.is_err() {
            let _ = conn.execute_batch("ROLLBACK");
        }
        conn.pragma_update(None, "foreign_keys", "ON")?;
        rebuilt
    }

    /// Make sure every category in `DEFAULT_CATEGORIES` is in the table, each
    /// time a library is opened: a category added to the list reaches every
    /// library without a script. Rows are only added, never changed or removed.
    fn seed_categories(conn: &Connection) -> rusqlite::Result<()> {
        for (position, id) in DEFAULT_CATEGORIES.iter().enumerate() {
            conn.execute(
                "INSERT OR IGNORE INTO categories(id, position) VALUES (?1, ?2)",
                rusqlite::params![id, position as i64 + 1],
            )?;
        }
        Ok(())
    }

    /// Pictures and Documents, once per owner: after that the list belongs
    /// to the user, even if they empty it.
    pub(super) fn seed_folders(&self) -> rusqlite::Result<()> {
        let db = self.db();
        let conn = db.conn();
        let seeded: i64 = conn.query_row(
            "SELECT count(*) FROM meta WHERE owner = owner() AND key = 'folders_seeded'",
            [],
            |r| r.get(0),
        )?;
        if seeded > 0 {
            return Ok(());
        }
        for f in crate::files::default_folders() {
            conn.execute(
                "INSERT OR IGNORE INTO folders(owner, name, path, created_at) VALUES (owner(), ?1, ?2, ?3)",
                rusqlite::params![f.name, f.path, now()],
            )?;
        }
        conn.execute(
            "INSERT INTO meta(owner, key, value) VALUES (owner(), 'folders_seeded', '1')",
            [],
        )?;
        Ok(())
    }

    /// v1 could store titles polluted with leaked tool-call markup, and stored
    /// the whole conversation's requests as an app's prompt. Repair both: the
    /// prompt becomes the (non-cache) requests actually linked to the app.
    fn migrate_v2(conn: &Connection) -> rusqlite::Result<()> {
        let apps: Vec<(i64, String, String, String)> = conn
            .prepare("SELECT id, title, html, prompt FROM apps")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, title, html, prompt) in apps {
            let linked: Vec<String> = conn
                .prepare(
                    "SELECT text FROM prompts WHERE app_id = ?1 AND from_cache = 0 ORDER BY id",
                )?
                .query_map([id], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let prompt = if linked.is_empty() {
                prompt
            } else {
                linked.join(" → ")
            };
            let title = clean_title(&title, &html, &prompt);
            conn.execute(
                "UPDATE apps SET title = ?2, prompt = ?3, prompt_norm = ?4 WHERE id = ?1",
                rusqlite::params![id, title, prompt, normalize(&prompt)],
            )?;
        }
        conn.execute_batch("INSERT INTO apps_fts(apps_fts) VALUES ('rebuild');")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params;
    use crate::screen::{Window, Windows};

    /// A library file as an older release left it: the columns added since
    /// are dropped and `user_version` is set, with one app and one version saved.
    fn old_library(path: &std::path::Path, version: i32) {
        let conn = Connection::open(path).unwrap();
        SqliteStore::init(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO apps(prompt, prompt_norm, title, html, created_at, updated_at, last_used_at)
             VALUES ('timer', 'timer', 'Timer', '<p>t</p>', 1, 1, 1);
             INSERT INTO app_versions(app_id, version, kind, request, prompt, title, html, html_bytes,
                 sha256, lines_added, lines_removed, created_at)
             VALUES (1, 1, 'created', 'timer', 'timer', 'Timer', '<p>t</p>', 8, 'x', 1, 0, 1);",
        )
        .unwrap();
        conn.execute_batch("DROP INDEX apps_public;").unwrap(); // added with version 24
        let mut dropped = vec!["split", "title2", "html2"];
        if version < 7 {
            dropped.push("deleted_at");
        }
        for table in ["apps", "app_versions"] {
            for column in &dropped {
                conn.execute_batch(&format!("ALTER TABLE {table} DROP COLUMN {column};"))
                    .unwrap();
            }
        }
        conn.execute_batch("ALTER TABLE apps DROP COLUMN language;")
            .unwrap(); // added by version 10
        conn.execute_batch("ALTER TABLE apps DROP COLUMN public;")
            .unwrap(); // added by version 11
        conn.execute_batch("ALTER TABLE apps DROP COLUMN anon_readable;")
            .unwrap(); // added by version 12
        conn.execute_batch("ALTER TABLE apps DROP COLUMN category;")
            .unwrap(); // added by version 13
        conn.execute_batch("ALTER TABLE apps DROP COLUMN citations;")
            .unwrap(); // added by version 16
        conn.execute_batch("ALTER TABLE apps DROP COLUMN prompts_public;")
            .unwrap(); // added by version 21
        conn.execute_batch("ALTER TABLE apps DROP COLUMN design_system;")
            .unwrap(); // added by version 22
        conn.execute_batch("ALTER TABLE apps DROP COLUMN description;")
            .unwrap(); // added by version 26
        conn.execute_batch("ALTER TABLE apps DROP COLUMN completed;")
            .unwrap(); // added by version 27
        conn.pragma_update(None, "user_version", version).unwrap();
    }

    #[test]
    fn upgrades_version_6_and_7_databases_on_open() {
        for version in [6, 7] {
            let dir = std::env::temp_dir()
                .join(format!("tenkts-upgrade-{version}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("library.sqlite");
            let _ = std::fs::remove_file(&path);
            old_library(&path, version);

            let cache = SqliteStore::open(path.clone()).unwrap();
            let app = cache.get(1).unwrap().unwrap();
            assert_eq!(
                (app.html.as_str(), app.windows.clone()),
                ("<p>t</p>", Windows::default()),
                "v{version}"
            );
            assert_eq!(cache.versions(1).unwrap().unwrap().versions.len(), 1);
            // Apps from before version 10 have no recorded language, and new ones can.
            assert_eq!(cache.list_apps().unwrap()[0].language, None, "v{version}");
            cache
                .insert_app("clock", "Clock", "<p>c</p>", "p", "m", "de")
                .unwrap();
            assert!(cache
                .list_apps()
                .unwrap()
                .iter()
                .any(|a| a.language.as_deref() == Some("de")));
            // The new features work on the upgraded file.
            let mut screen = Windows::default();
            screen
                .set(
                    1,
                    Window {
                        title: "Side".into(),
                        html: "<p>s</p>".into(),
                        shell: false,
                    },
                    None,
                    4,
                )
                .unwrap();
            cache.set_windows(1, &screen).unwrap();
            assert_eq!(cache.get(1).unwrap().unwrap().windows, screen);
            assert!(cache.delete_current(1).unwrap().is_some());
            drop(cache);

            let conn = Connection::open(&path).unwrap();
            let stored: i32 = conn
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .unwrap();
            assert_eq!(stored, SCHEMA_VERSION, "v{version}");
            assert_eq!(SCHEMA_VERSION, 29);
            drop(conn);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn upgrading_to_version_23_renames_the_built_in_design_systems_on_apps() {
        let conn = Connection::open_in_memory().unwrap();
        SqliteStore::init(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO apps(prompt, prompt_norm, title, html, created_at, updated_at, last_used_at, design_system)
             VALUES ('a', 'a', 'A', '<p>a</p>', 1, 1, 1, 'Stripe'),
                    ('b', 'b', 'B', '<p>b</p>', 1, 1, 1, 'Hermès'),
                    ('c', 'c', 'C', '<p>c</p>', 1, 1, 1, 'Someone''s own'),
                    ('d', 'd', 'D', '<p>d</p>', 1, 1, 1, NULL);
             PRAGMA user_version = 22;",
        )
        .unwrap();
        SqliteStore::init(&conn).unwrap();
        let names: Vec<Option<String>> = conn
            .prepare("SELECT design_system FROM apps ORDER BY prompt")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            names,
            [
                Some("Luminous Docs".to_string()),
                Some("Atelier Orange".to_string()),
                Some("Someone's own".to_string()),
                None
            ]
        );
    }

    #[test]
    fn version_24_keeps_a_fingerprint_of_the_pictures_already_there() {
        let conn = Connection::open_in_memory().unwrap();
        SqliteStore::init(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO apps(prompt, prompt_norm, title, html, created_at, updated_at, last_used_at)
             VALUES ('t', 't', 'T', '<p>t</p>', 1, 1, 1);
             ALTER TABLE app_thumbs DROP COLUMN rev;
             INSERT INTO app_thumbs(app_id, data) VALUES (1, 'data:image/png;base64,AA');
             PRAGMA user_version = 23;",
        )
        .unwrap();
        SqliteStore::init(&conn).unwrap();
        let rev: String = conn
            .query_row("SELECT rev FROM app_thumbs WHERE app_id = 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(rev, SqliteStore::thumb_rev("data:image/png;base64,AA"));
    }

    #[test]
    fn upgrades_a_version_14_library_to_the_owner_columns() {
        let _dir_tmp = tempfile::tempdir().unwrap();
        let dir = _dir_tmp.path().to_path_buf();
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("library.sqlite");
        let _ = std::fs::remove_file(&path);
        {
            // A version 14 file: no owner columns, tables keyed by name alone.
            let conn = Connection::open(&path).unwrap();
            SqliteStore::init(&conn).unwrap();
            conn.execute_batch(
                "DROP INDEX apps_public; DROP INDEX apps_owner; DROP INDEX prompts_owner; DROP INDEX vfiles_created; DROP INDEX vfiles_folder; DROP INDEX turns_started;
                 ALTER TABLE apps DROP COLUMN owner; ALTER TABLE prompts DROP COLUMN owner;
                 ALTER TABLE turns DROP COLUMN owner; ALTER TABLE vfiles DROP COLUMN owner;
                 DROP TABLE connector_values; DROP TABLE connectors; DROP TABLE connector_plugins;
                 DROP TABLE meta; DROP TABLE folders; DROP TABLE allowed_hosts;
                 CREATE TABLE allowed_hosts (host TEXT PRIMARY KEY, created_at INTEGER NOT NULL);
                 CREATE TABLE folders (name TEXT PRIMARY KEY COLLATE NOCASE, path TEXT NOT NULL, created_at INTEGER NOT NULL);
                 CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 CREATE TABLE connectors (id TEXT PRIMARY KEY, enabled INTEGER NOT NULL DEFAULT 1, updated_at INTEGER NOT NULL);
                 CREATE TABLE connector_values (connector TEXT NOT NULL REFERENCES connectors(id) ON DELETE CASCADE,
                     key TEXT NOT NULL, value TEXT NOT NULL, secret INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (connector, key));
                 CREATE TABLE connector_plugins (id TEXT PRIMARY KEY, hash TEXT NOT NULL, approved_at INTEGER NOT NULL);
                 INSERT INTO apps(prompt, prompt_norm, title, html, created_at, updated_at, last_used_at)
                     VALUES ('timer', 'timer', 'Timer', '<p>t</p>', 1, 1, 1);
                 INSERT INTO allowed_hosts VALUES ('example.com', 1);
                 INSERT INTO folders VALUES ('Docs', 'C:/docs', 1);
                 INSERT INTO meta VALUES ('k', 'v');
                 INSERT INTO connectors VALUES ('email', 1, 1);
                 INSERT INTO connector_values VALUES ('email', 'user', 'me', 0);
                 INSERT INTO connector_plugins VALUES ('p', 'h', 1);",
            )
            .unwrap();
            conn.pragma_update(None, "user_version", 14).unwrap();
        }
        let c = SqliteStore::open(path).unwrap();
        assert_eq!(c.list_apps().unwrap().len(), 1);
        assert_eq!(c.allowed_hosts(), vec!["example.com".to_string()]);
        assert!(c.folders().iter().any(|f| f.name == "Docs"));
        assert_eq!(c.meta_get("k").as_deref(), Some("v"));
        assert_eq!(c.connector_values("email").len(), 1);
        assert_eq!(c.plugin_approval("p").as_deref(), Some("h"));
        // The old rows belong to the owner "", and a new owner starts empty.
        let other = c.for_owner("ann").unwrap();
        assert!(other.list_apps().unwrap().is_empty() && other.allowed_hosts().is_empty());
        drop((c, other));
    }

    #[test]
    fn a_version_8_second_window_becomes_window_one() {
        let c = SqliteStore::in_memory();
        let id = c
            .insert_app("old", "Old", "<p>l</p>", "p", "m", "")
            .unwrap();
        {
            let conn = c.db();
            conn.execute("DELETE FROM app_windows", params![]).unwrap();
            conn.execute(
                "UPDATE apps SET html2 = '<p>r</p>', title2 = 'Right', split = 65, layout = NULL WHERE id = ?1",
                [id],
            )
            .unwrap();
            SqliteStore::migrate_v9(conn.conn()).unwrap();
            SqliteStore::migrate_v9(conn.conn()).unwrap(); // running it twice changes nothing
        }
        let w = c.get(id).unwrap().unwrap().windows;
        assert_eq!(
            (w.extra.len(), w.extra[0].title.as_str(), w.describe()),
            (1, "Right", "right[65% 0, 35% 1]".to_string())
        );
        assert_eq!(w.columns, crate::screen::MAX_COLUMNS); // the old screen stays one row
    }

    #[test]
    fn works_out_which_prompts_were_follow_ups() {
        let c = SqliteStore::in_memory();
        let app1 = c
            .insert_app("tic tac toe", "Tic", "<p>1</p>", "p", "m", "")
            .unwrap();
        let app2 = c
            .insert_app("weather", "Weather", "<p>2</p>", "p", "m", "")
            .unwrap();
        // Two conversations side by side, then a follow-up long after both.
        let turns = [
            ("tic tac toe", Some(app1), true, 1000),
            ("weather", Some(app2), true, 1010),
            ("bigger board", Some(app1), false, 1020), // belongs to tic tac toe: same app
            ("in celsius", None, false, 1030),         // the latest conversation: weather
            ("late", None, false, 1030 + 13 * 3600),   // nothing open any more: a root
        ];
        let mut ids = Vec::new();
        for (text, app, fresh, at) in turns {
            let p = c.log_prompt(text).unwrap();
            if let Some(a) = app {
                c.link_prompt(p, a, false).unwrap();
            }
            c.insert_turn(&TurnRecord {
                prompt_id: Some(p),
                fresh,
                model: "m1".into(),
                started_at: at,
                duration_ms: 2000,
                outcome: "ok".into(),
                usage: TokenUsage {
                    input: 10,
                    output: 5,
                    ..Default::default()
                },
                ..Default::default()
            })
            .unwrap();
            ids.push(p);
        }
        SqliteStore::backfill_prompt_roots(c.db().conn()).unwrap();
        let all = c.prompt_threads(10).unwrap();
        assert_eq!(
            all[1].costs["in celsius"],
            PromptCost {
                ms: 2000,
                tokens: 15,
                model: Some("m1".into())
            }
        );
        assert_eq!(all[1].costs.len(), 2);
        let thread = |text: &str, follow_ups: &[&str]| PromptThread {
            text: text.into(),
            follow_ups: follow_ups.iter().map(|s| s.to_string()).collect(),
            costs: Default::default(),
        };
        let without_costs = |v: Vec<PromptThread>| {
            v.into_iter()
                .map(|t| PromptThread {
                    costs: Default::default(),
                    ..t
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            without_costs(all),
            vec![
                thread("late", &[]),
                thread("weather", &["in celsius"]),
                thread("tic tac toe", &["bigger board"])
            ]
        );

        // Recorded as they happen, and a whole conversation deleted at once.
        c.set_prompt_root(ids[4], Some(ids[0])).unwrap();
        assert_eq!(c.delete_prompt("weather", true).unwrap(), 2);
        assert_eq!(
            without_costs(c.prompt_threads(10).unwrap()),
            vec![thread("tic tac toe", &["bigger board", "late"])]
        );
        c.set_prompt_root(ids[4], None).unwrap();
        assert_eq!(
            without_costs(c.prompt_threads(10).unwrap())[0],
            thread("late", &[])
        );
        // Deleting a first request alone leaves its follow-ups as first requests.
        assert_eq!(c.delete_prompt("tic tac toe", false).unwrap(), 1);
        assert_eq!(
            without_costs(c.prompt_threads(10).unwrap()),
            vec![thread("late", &[]), thread("bigger board", &[])]
        );
    }

    #[test]
    fn apps_made_from_the_one_on_screen_get_back_their_first_request() {
        let c = SqliteStore::in_memory();
        // "tic tac toe" made Tic and was refined; "make it 3D" retitled it, so it
        // was saved as a new app keyed by the follow-up alone.
        let tic = c
            .insert_app("tic tac toe", "Tic", "<p>1</p>", "p", "m", "")
            .unwrap();
        c.update_app(tic, "bigger", "<p>2</p>", "p", "m").unwrap();
        let cube = c
            .insert_app("make it 3D", "Cube", "<p>3</p>", "p", "m", "")
            .unwrap();
        // A first request of its own, and an app copied from the gallery.
        let clock = c
            .insert_app("a clock", "Clock", "<p>4</p>", "p", "m", "")
            .unwrap();
        let copy = c
            .insert_app("a copy", "Copy", "<p>5</p>", "shared", "", "")
            .unwrap();
        let link = |text: &str, app: i64, root: Option<i64>| {
            let p = c.log_prompt(text).unwrap();
            c.link_prompt(p, app, false).unwrap();
            c.set_prompt_root(p, root).unwrap();
            p
        };
        let root = link("tic tac toe", tic, None);
        link("bigger", tic, Some(root));
        link("make it 3D", cube, Some(root));
        link("a clock", clock, None);
        link("a copy", copy, Some(root));
        SqliteStore::migrate_v25(c.db().conn()).unwrap();
        let prompt = |id| c.meta(id).unwrap().unwrap().1;
        assert_eq!(prompt(cube), "tic tac toe → make it 3D");
        assert_eq!(prompt(tic), "tic tac toe → bigger");
        assert_eq!(prompt(clock), "a clock");
        assert_eq!(prompt(copy), "a copy");
    }

    #[test]
    fn migrates_v1_rows() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute_batch(
            "INSERT INTO apps(id, prompt, prompt_norm, title, html, created_at, updated_at, last_used_at)
               VALUES (2, 'I want to play tic tac toe → I want to send an email', '',
                       'Compose Email</parameter>
<parameter=html>
<!DOCTYPE html>', '<html></html>', 0, 0, 0);
             INSERT INTO prompts(text, app_id, from_cache, created_at) VALUES ('I want to send an email', 2, 0, 0);",
        )
        .unwrap();
        SqliteStore::init(&conn).unwrap();
        let (title, prompt): (String, String) = conn
            .query_row("SELECT title, prompt FROM apps WHERE id = 2", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(title, "Compose Email");
        assert_eq!(prompt, "I want to send an email");
        let v: i32 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, SCHEMA_VERSION);
    }
}
