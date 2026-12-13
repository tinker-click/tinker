#!/usr/bin/env python3
"""Give a library database that predates app versioning its first version records.

TenKts keeps one `app_versions` row per saved state of an app (see `cache.rs`).
Databases made by older builds have apps but no version rows. This script adds
one version 1 for every app that has none, copied from the app as it is now, so
`/app-versions` shows something and the next refinement becomes version 2.

Run it with TenKts closed. It is safe to run again: apps that already have
versions are left alone. A backup copy is written next to the database first.

    python tools/migrate_app_versions.py            # the default library
    python tools/migrate_app_versions.py PATH.sqlite
    python tools/migrate_app_versions.py --dry-run

Only the standard library is used.
"""

import argparse
import hashlib
import os
import shutil
import sqlite3
import sys
import time
from pathlib import Path

# Keep in sync with SCHEMA in src-tauri/src/cache.rs.
DDL = """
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
    UNIQUE (app_id, version)
);
"""


def default_db() -> Path:
    """Where TenKts keeps the library (see `Cache::default_path`)."""
    home = os.environ.get("TENKTS_HOME")
    if home:
        return Path(home) / "library.sqlite"
    if sys.platform == "win32":
        base = Path(os.environ.get("APPDATA", Path.home() / "AppData" / "Roaming"))
    elif sys.platform == "darwin":
        base = Path.home() / "Library" / "Application Support"
    else:
        base = Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local" / "share"))
    new, old = base / "Tinker", base / "TenKts"
    return (old if old.exists() and not new.exists() else new) / "library.sqlite"


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("db", nargs="?", type=Path, help="library.sqlite (default: the TenKts data directory)")
    ap.add_argument("--dry-run", action="store_true", help="show what would change, write nothing")
    ap.add_argument("--no-backup", action="store_true", help="do not copy the database first")
    args = ap.parse_args()

    db = args.db or default_db()
    if not db.is_file():
        print(f"No database at {db}", file=sys.stderr)
        return 1

    con = sqlite3.connect(db)
    try:
        has_apps = con.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='apps'").fetchone()
        if not has_apps:
            print("This database has no apps table; nothing to do.", file=sys.stderr)
            return 1
        con.execute("PRAGMA foreign_keys = ON")

        have = {
            r[0]
            for r in con.execute(
                "SELECT name FROM sqlite_master WHERE type='table' AND name='app_versions'"
            )
        }
        todo = con.execute(
            "SELECT id, prompt, title, html, provider, model, created_at FROM apps "
            + ("WHERE id NOT IN (SELECT app_id FROM app_versions) " if have else "")
            + "ORDER BY id"
        ).fetchall()
        print(f"{db}: {len(todo)} app(s) without a version record.")
        if args.dry_run or not todo:
            return 0

        if not args.no_backup:
            backup = db.with_name(f"{db.name}.{time.strftime('%Y%m%d-%H%M%S')}.bak")
            # The online backup API also captures anything still in the WAL file.
            dest = sqlite3.connect(backup)
            with dest:
                con.backup(dest)
            dest.close()
            print(f"Backup: {backup}")

        with con:
            con.executescript(DDL)
            for app_id, prompt, title, html, provider, model, created in todo:
                request = prompt.split(" → ")[0] if prompt else title
                added = len(html.splitlines())
                con.execute(
                    "INSERT INTO app_versions(app_id, version, kind, request, prompt, title, html,"
                    " html_bytes, sha256, lines_added, lines_removed, provider, model,"
                    " restored_from, created_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                    (
                        app_id, 1, "migrated", request, prompt, title, html,
                        len(html.encode("utf-8")),
                        hashlib.sha256(html.encode("utf-8")).hexdigest(),
                        added, 0, provider, model, None, created,
                    ),
                )
        print(f"Added {len(todo)} version record(s).")
    finally:
        con.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
