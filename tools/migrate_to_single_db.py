#!/usr/bin/env python3
"""Merge every database of a TenKts server into one: `<data>/tinker.sqlite`.

Older servers kept `<data>/accounts.sqlite` (accounts, sessions, ratings, error
reports) and one library per person, `<data>/users/<id>/library.sqlite` (plus
`<data>/library.sqlite` from before there were accounts). The server now has a single
database. Its library tables have an `owner` column holding the person's id (see
`store/src/sqlite/schema.rs`, version 15) and its account tables are the ones of
`server/src/auth.rs`. This script copies everything into it:

* the accounts: users, sign-in identities, sessions (people stay signed in), ratings and
  error reports;
* every library: apps, versions, windows, pictures, prompts, turns, stored files, allowed
  hosts, shared folders, connectors (secrets stay sealed, they are copied as they are),
  connector plugin approvals and the per-library settings;
* ids are shifted so that they stay unique in the one file: an app that was number 1
  in two libraries becomes two different apps. Links between rows are kept, and the
  ratings of public apps, which name an app by its id, are shifted the same way.

The old files are only read (from a temporary copy), never changed or deleted: once you
are happy, remove `accounts.sqlite` and `users/` yourself. Run it with the server
stopped. It is safe to run again: what was already moved is skipped. A backup of
`tinker.sqlite` is written first, when it already exists.

    python tools/migrate_to_single_db.py --data /var/lib/tenkts
    python tools/migrate_to_single_db.py --data ./data --dry-run
    python tools/migrate_to_single_db.py --data ./data --legacy-owner <user id>

`--legacy-owner` names the person who gets `<data>/library.sqlite` (the library from
before accounts); by default it goes to the only account, if there is exactly one.
Run it as the user that owns the data folder (e.g. `sudo -u tenkts`) so the new file
has the right owner. Only the standard library is used.
"""

import argparse
import os
import shutil
import sqlite3
import sys
import tempfile
import time
from pathlib import Path

SCHEMA_VERSION = 15
DATABASE_FILE = "tinker.sqlite"

# Keep in sync with SCHEMA, the migrations and DEFAULT_CATEGORIES in
# store/src/sqlite/schema.rs and with SCHEMA in server/src/auth.rs. This is what a new
# database of the server looks like.
DDL = """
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
    created_at  INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS apps (
    id           INTEGER PRIMARY KEY,
    owner        TEXT NOT NULL DEFAULT '',
    prompt       TEXT NOT NULL,
    prompt_norm  TEXT NOT NULL,
    title        TEXT NOT NULL,
    html         TEXT NOT NULL,
    provider     TEXT,
    model        TEXT,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL,
    last_used_at INTEGER NOT NULL,
    use_count    INTEGER NOT NULL DEFAULT 0,
    deleted_at   INTEGER,
    html2        TEXT,
    title2       TEXT,
    split        INTEGER,
    layout       TEXT,
    language     TEXT,
    public       INTEGER NOT NULL DEFAULT 0,
    anon_readable INTEGER NOT NULL DEFAULT 0,
    category     TEXT
);
CREATE INDEX IF NOT EXISTS apps_prompt_norm ON apps(prompt_norm);
CREATE TABLE IF NOT EXISTS app_versions (
    id            INTEGER PRIMARY KEY,
    app_id        INTEGER NOT NULL REFERENCES apps(id) ON DELETE CASCADE,
    version       INTEGER NOT NULL,
    kind          TEXT NOT NULL,
    request       TEXT NOT NULL,
    prompt        TEXT NOT NULL,
    title         TEXT NOT NULL,
    html          TEXT NOT NULL,
    html_bytes    INTEGER NOT NULL,
    sha256        TEXT NOT NULL,
    lines_added   INTEGER NOT NULL,
    lines_removed INTEGER NOT NULL,
    provider      TEXT,
    model         TEXT,
    restored_from INTEGER,
    created_at    INTEGER NOT NULL,
    deleted_at    INTEGER,
    html2         TEXT,
    title2        TEXT,
    split         INTEGER,
    UNIQUE (app_id, version)
);
CREATE TABLE IF NOT EXISTS app_windows (
    app_id INTEGER NOT NULL REFERENCES apps(id) ON DELETE CASCADE,
    idx    INTEGER NOT NULL,
    title  TEXT NOT NULL,
    html   TEXT NOT NULL,
    PRIMARY KEY (app_id, idx)
);
CREATE TABLE IF NOT EXISTS app_thumbs (
    app_id INTEGER PRIMARY KEY REFERENCES apps(id) ON DELETE CASCADE,
    data   TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS allowed_hosts (
    owner      TEXT NOT NULL DEFAULT '',
    host       TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (owner, host)
);
CREATE TABLE IF NOT EXISTS folders (
    owner      TEXT NOT NULL DEFAULT '',
    name       TEXT NOT NULL COLLATE NOCASE,
    path       TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (owner, name)
);
CREATE TABLE IF NOT EXISTS vfiles (
    id                   INTEGER PRIMARY KEY,
    owner                TEXT NOT NULL DEFAULT '',
    name                 TEXT NOT NULL,
    mime                 TEXT NOT NULL,
    size                 INTEGER NOT NULL,
    sha256               TEXT NOT NULL,
    description          TEXT NOT NULL DEFAULT '',
    tags                 TEXT NOT NULL DEFAULT '',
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
CREATE TABLE IF NOT EXISTS connector_plugins (
    owner       TEXT NOT NULL DEFAULT '',
    id          TEXT NOT NULL,
    hash        TEXT NOT NULL,
    approved_at INTEGER NOT NULL,
    PRIMARY KEY (owner, id)
);
CREATE TABLE IF NOT EXISTS turns (
    id             INTEGER PRIMARY KEY,
    owner          TEXT NOT NULL DEFAULT '',
    prompt_id      INTEGER REFERENCES prompts(id) ON DELETE SET NULL,
    app_id         INTEGER REFERENCES apps(id) ON DELETE SET NULL,
    provider       TEXT,
    model          TEXT,
    effort         TEXT,
    source         TEXT NOT NULL,
    fresh          INTEGER NOT NULL,
    outcome        TEXT NOT NULL,
    started_at     INTEGER NOT NULL,
    duration_ms    INTEGER NOT NULL,
    wait_ms        INTEGER NOT NULL,
    lookup_ms      INTEGER NOT NULL,
    first_token_ms INTEGER,
    steps          INTEGER NOT NULL,
    tool_calls     INTEGER NOT NULL,
    renders        INTEGER NOT NULL,
    html_bytes     INTEGER NOT NULL,
    input_tokens   INTEGER NOT NULL,
    output_tokens  INTEGER NOT NULL,
    cache_read     INTEGER NOT NULL,
    cache_write    INTEGER NOT NULL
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
CREATE TABLE IF NOT EXISTS users (
    id         TEXT PRIMARY KEY,
    email      TEXT NOT NULL UNIQUE,
    name       TEXT NOT NULL,
    password_hash TEXT,
    disabled   INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    last_login INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS identities (
    provider TEXT NOT NULL,
    subject  TEXT NOT NULL,
    user_id  TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    PRIMARY KEY (provider, subject)
);
CREATE TABLE IF NOT EXISTS sessions (
    token_hash TEXT PRIMARY KEY,
    user_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS ratings (
    owner_id   TEXT NOT NULL,
    app_id     INTEGER NOT NULL,
    user_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    stars      INTEGER NOT NULL CHECK (stars BETWEEN 1 AND 5),
    comment    TEXT NOT NULL DEFAULT '',
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (owner_id, app_id, user_id)
);
CREATE TABLE IF NOT EXISTS error_reports (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    received_at INTEGER NOT NULL,
    user_id     TEXT,
    kind        TEXT NOT NULL,
    message     TEXT NOT NULL,
    stack       TEXT NOT NULL DEFAULT '',
    context     TEXT NOT NULL DEFAULT '',
    app_version TEXT NOT NULL DEFAULT '',
    os          TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS apps_owner ON apps(owner, last_used_at);
CREATE INDEX IF NOT EXISTS prompts_owner ON prompts(owner, id);
CREATE INDEX IF NOT EXISTS vfiles_created ON vfiles(owner, created_at);
CREATE INDEX IF NOT EXISTS turns_started ON turns(owner, started_at);
"""

# Only this script uses these: where each person's ids start, so a run can be repeated.
BOOKKEEPING = """
CREATE TABLE IF NOT EXISTS migration_log (
    owner         TEXT PRIMARY KEY,
    app_offset    INTEGER NOT NULL,
    migrated_at   INTEGER NOT NULL,
    source        TEXT NOT NULL
);
"""
ACCOUNTS_KEY = "*accounts*"  # the migration_log row that says the accounts are in

# What to copy, parents first. Columns named in the dict get the owner's offset for the
# table they point to added; `own_id` tables keep their ids (shifted) because other rows
# point at them.
TABLES = [
    # (table, own_id, {column: offset of the table it points to})
    ("apps", True, {}),
    ("app_versions", False, {"app_id": "apps"}),
    ("app_windows", False, {"app_id": "apps"}),
    ("app_thumbs", False, {"app_id": "apps"}),
    ("prompts", True, {"app_id": "apps"}),
    ("turns", False, {"app_id": "apps", "prompt_id": "prompts"}),
    ("vfiles", True, {}),
    ("vfile_data", False, {"file_id": "vfiles"}),
    ("allowed_hosts", False, {}),
    ("folders", False, {}),
    ("meta", False, {}),
    ("connectors", False, {}),
    ("connector_values", False, {}),
    ("connector_plugins", False, {}),
]


# Rows nobody points at: they get new row numbers. (`id` of the other tables with an
# `id` column is a name, like a connector's, and is copied as it is.)
FRESH_ID = {"app_versions", "turns"}


def columns(db: sqlite3.Connection, schema: str, table: str) -> list[str]:
    return [r[1] for r in db.execute(f"PRAGMA {schema}.table_info({table})")]


def has_table(db: sqlite3.Connection, schema: str, table: str) -> bool:
    return db.execute(
        f"SELECT COUNT(*) FROM {schema}.sqlite_master WHERE type = 'table' AND name = ?",
        (table,),
    ).fetchone()[0] > 0


def snapshot(src: Path, into: Path) -> Path:
    """A private copy of a database with its write-ahead log, so the original is untouched."""
    out = into / src.name
    shutil.copy2(src, out)
    for suffix in ("-wal", "-shm"):
        side = Path(str(src) + suffix)
        if side.exists():
            shutil.copy2(side, Path(str(out) + suffix))
    # Fold the log in, so the copy is one plain file.
    db = sqlite3.connect(out)
    try:
        db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    finally:
        db.close()
    return out


def counts(db: sqlite3.Connection, schema: str) -> dict[str, int]:
    out = {}
    for table in ("apps", "app_versions", "prompts", "turns", "vfiles", "connectors"):
        if has_table(db, schema, table):
            out[table] = db.execute(f"SELECT COUNT(*) FROM {schema}.{table}").fetchone()[0]
    return out


def copy_library(db: sqlite3.Connection, owner: str) -> int:
    """Copy the attached database `src` into `main` for `owner`; returns the app id offset."""
    offsets = {
        t: db.execute(f"SELECT COALESCE(MAX(id), 0) FROM main.{t}").fetchone()[0]
        for t in ("apps", "prompts", "vfiles")
    }
    for table, own_id, shifted in TABLES:
        if not has_table(db, "src", table):
            continue
        src_cols = columns(db, "src", table)
        dst_cols = columns(db, "main", table)
        names, values, args = [], [], []
        for c in dst_cols:
            if c == "owner":
                names.append(c)
                values.append("?")
                args.append(owner)
            elif c == "id" and table in FRESH_ID:
                continue  # a new row number
            elif c not in src_cols:
                continue  # the column is new: its default
            elif c == "id" and own_id:
                names.append(c)
                values.append(f"id + {offsets[table]}")
            elif c in shifted:
                names.append(c)
                values.append(f"{c} + {offsets[shifted[c]]}")  # NULL stays NULL
            else:
                names.append(c)
                values.append(c)
        order = " ORDER BY id" if "id" in src_cols else ""
        db.execute(
            f"INSERT INTO main.{table}({', '.join(names)}) "
            f"SELECT {', '.join(values)} FROM src.{table}{order}",
            args,
        )
    # Categories somebody added by hand are shared by everyone.
    if has_table(db, "src", "categories"):
        db.execute("INSERT OR IGNORE INTO main.categories(id, position) SELECT id, position FROM src.categories")
    return offsets["apps"]


def copy_accounts(db: sqlite3.Connection) -> dict[str, int]:
    """Copy the attached `acc` database (accounts.sqlite) into `main`; ratings follow their app."""
    done = {}
    # An earlier version of this script renumbered ratings inside accounts.sqlite itself.
    already = set()
    if has_table(db, "acc", "migration_ratings"):
        already = {r[0] for r in db.execute("SELECT owner_id FROM acc.migration_ratings")}
    for table in ("users", "identities", "sessions", "ratings", "error_reports"):
        if not has_table(db, "acc", table):
            continue
        src_cols = columns(db, "acc", table)
        names, values = [], []
        for c in columns(db, "main", table):
            if c == "id" and table == "error_reports":
                continue
            if c not in src_cols:
                continue
            names.append(c)
            if table == "ratings" and c == "app_id":
                shifted = ", ".join("'" + o.replace("'", "''") + "'" for o in already) or "''"
                values.append(
                    f"app_id + CASE WHEN owner_id IN ({shifted}) THEN 0 ELSE "
                    "COALESCE((SELECT app_offset FROM main.migration_log WHERE owner = owner_id), 0) END"
                )
            else:
                values.append(c)
        order = " ORDER BY id" if table == "error_reports" else ""
        done[table] = db.execute(
            f"INSERT OR IGNORE INTO main.{table}({', '.join(names)}) "
            f"SELECT {', '.join(values)} FROM acc.{table}{order}"
        ).rowcount
    return done


def default_data_dir() -> Path:
    return Path(os.environ.get("TENKTS_SERVER_DATA", "data"))


def accounts_users(accounts: Path) -> list[str]:
    if not accounts.exists():
        return []
    db = sqlite3.connect(f"file:{accounts}?mode=ro", uri=True)
    try:
        return [r[0] for r in db.execute("SELECT id FROM users ORDER BY created_at")]
    except sqlite3.Error:
        return [r[0] for r in db.execute("SELECT id FROM users")]
    finally:
        db.close()


def main() -> int:
    ap = argparse.ArgumentParser(
        description="Move per-user TenKts server libraries into one shared database.",
        formatter_class=argparse.RawDescriptionHelpFormatter,
        epilog=__doc__.split("\n\n", 1)[1],
    )
    ap.add_argument("--data", type=Path, default=default_data_dir(),
                    help="the server's data folder (default: $TENKTS_SERVER_DATA or ./data)")
    ap.add_argument("--dry-run", action="store_true", help="only show what would be moved")
    ap.add_argument("--legacy-owner", metavar="USER_ID",
                    help="who gets <data>/library.sqlite, the library from before accounts")
    args = ap.parse_args()

    data: Path = args.data
    accounts = data / "accounts.sqlite"
    target = data / DATABASE_FILE
    if not data.is_dir():
        print(f"error: {data} is not a folder (use --data)", file=sys.stderr)
        return 2

    # What there is to move: (owner id, file).
    sources: list[tuple[str, Path]] = []
    users_dir = data / "users"
    if users_dir.is_dir():
        for d in sorted(users_dir.iterdir()):
            f = d / "library.sqlite"
            if d.is_dir() and f.exists():
                sources.append((d.name, f))
    legacy = data / "library.sqlite"
    if legacy.exists():
        have = {o for o, _ in sources}
        owner = args.legacy_owner
        if owner is None:
            users = accounts_users(accounts)
            owner = users[0] if len(users) == 1 else None
        if owner is None:
            print(f"warning: {legacy} belongs to nobody yet: pass --legacy-owner <user id> "
                  f"(one of: {', '.join(accounts_users(accounts)) or 'no accounts'})", file=sys.stderr)
        elif owner in have:
            print(f"note: {owner} already has a library in users/, so {legacy} is left alone")
        else:
            sources.append((owner, legacy))
    if not sources and not accounts.exists():
        print("nothing to move: no accounts.sqlite and no <data>/users/<id>/library.sqlite found")
        return 0
    if accounts.exists():
        print(f"accounts: {accounts} ({len(accounts_users(accounts))} users)")

    known = set(accounts_users(accounts))
    for owner, f in sources:
        flag = "" if not known or owner in known else "   (no such account)"
        print(f"{owner}: {f}{flag}")

    if args.dry_run:
        with tempfile.TemporaryDirectory() as tmp:
            for owner, f in sources:
                copy = snapshot(f, Path(tempfile.mkdtemp(dir=tmp)))
                db = sqlite3.connect(copy)
                try:
                    print(f"  {owner}: {counts(db, 'main')}")
                finally:
                    db.close()
        print("dry run: nothing was written")
        return 0

    stamp = time.strftime("%Y%m%d-%H%M%S")
    if target.exists():
        shutil.copy2(target, data / f"{DATABASE_FILE}.bak-{stamp}")

    db = sqlite3.connect(target, isolation_level=None)
    db.execute("PRAGMA journal_mode = WAL")
    # Off while copying (rows are checked at the end, and an old library with a loose
    # row should not stop the move).
    db.execute("PRAGMA foreign_keys = OFF")
    db.executescript(DDL + BOOKKEEPING)
    if db.execute("PRAGMA user_version").fetchone()[0] < SCHEMA_VERSION:
        db.execute(f"PRAGMA user_version = {SCHEMA_VERSION}")
    # The categories the server seeds itself, so an owner's own list is complete.
    for position, cid in enumerate(
        ["games", "stories", "tools", "work", "office", "music", "education", "development", "other"], 1
    ):
        db.execute("INSERT OR IGNORE INTO categories(id, position) VALUES (?, ?)", (cid, position))

    offsets: dict[str, int] = {}
    moved = skipped = 0
    with tempfile.TemporaryDirectory() as tmp:
        for owner, f in sources:
            row = db.execute("SELECT app_offset FROM migration_log WHERE owner = ?", (owner,)).fetchone()
            if row:
                offsets[owner] = row[0]
                skipped += 1
                print(f"{owner}: already moved, skipped")
                continue
            copy = snapshot(f, Path(tempfile.mkdtemp(dir=tmp)))
            db.execute("ATTACH DATABASE ? AS src", (str(copy),))
            try:
                db.execute("BEGIN IMMEDIATE")
                try:
                    off = copy_library(db, owner)
                    db.execute(
                        "INSERT INTO migration_log(owner, app_offset, migrated_at, source) VALUES (?, ?, ?, ?)",
                        (owner, off, int(time.time()), str(f)),
                    )
                    db.execute("COMMIT")
                except BaseException:
                    db.execute("ROLLBACK")
                    raise
            finally:
                db.execute("DETACH DATABASE src")
            offsets[owner] = off
            moved += 1
            check_db = sqlite3.connect(copy)
            try:
                n = counts(check_db, "main")
            finally:
                check_db.close()
            print(f"{owner}: moved {n.get('apps', 0)} apps, {n.get('prompts', 0)} prompts, "
                  f"{n.get('vfiles', 0)} files (app ids shifted by {off})")
    check = db.execute("PRAGMA foreign_key_check").fetchall()
    if check:
        print(f"warning: {len(check)} rows point at something missing (first: {check[0]})", file=sys.stderr)
    db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    db.close()

    # The accounts, with the ratings shifted by where each owner's apps now start.
    if accounts.exists():
        db = sqlite3.connect(target, isolation_level=None)
        try:
            db.execute("PRAGMA foreign_keys = OFF")
            if db.execute("SELECT 1 FROM migration_log WHERE owner = ?", (ACCOUNTS_KEY,)).fetchone():
                print("accounts: already moved, skipped")
            else:
                with tempfile.TemporaryDirectory() as tmp:
                    copy = snapshot(accounts, Path(tmp))
                    db.execute("ATTACH DATABASE ? AS acc", (str(copy),))
                    try:
                        db.execute("BEGIN IMMEDIATE")
                        try:
                            done = copy_accounts(db)
                            db.execute(
                                "INSERT INTO migration_log(owner, app_offset, migrated_at, source) VALUES (?, 0, ?, ?)",
                                (ACCOUNTS_KEY, int(time.time()), str(accounts)),
                            )
                            db.execute("COMMIT")
                        except BaseException:
                            db.execute("ROLLBACK")
                            raise
                    finally:
                        db.execute("DETACH DATABASE acc")
                print("accounts: moved " + ", ".join(f"{n} {t}" for t, n in done.items()))
            db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
        finally:
            db.close()

    print(f"\n{moved} libraries moved, {skipped} already there.")
    print(f"The server's database is {target}.")
    print("Start the server and check it; the old files were not touched. Once you are sure,")
    print(f"you can remove {accounts}, {users_dir} and {legacy}.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
