#!/usr/bin/env python3
"""Leave this computer as if Tinker (TenKts) had never been run.

Removes the app's per-user folders (settings, library, saved window layouts,
connectors, webview data), its leftovers in the temp folder, and its entries in
the OS keychain (API keys, sessions, the library's vault key). It does not
uninstall the program itself: remove that from Settings > Apps first.

Every SQLite database found in the app's folders is copied to Documents before
anything is deleted, using SQLite's own backup (so a library in WAL mode is
copied whole). If a copy fails, nothing is deleted.

    python tools/reset_tinker.py --dry-run    show what would happen
    python tools/reset_tinker.py              ask, then do it
    python tools/reset_tinker.py --yes        do it without asking

Note: a library protected by a startup password is encrypted with a key kept in
the keychain. Deleting that key (the default) makes the copy in Documents
unreadable by a fresh install; pass --keep-vault-key to leave that one entry.
"""

import argparse
import os
import shutil
import sqlite3
import subprocess
import sys
import time
from pathlib import Path

APP_DIRS = ("Tinker", "TenKts")  # the current and the older folder name
IDENTIFIER = "com.gepsoft.tinker"  # the Tauri bundle id: webview data lives under it
KEYCHAIN_SERVICES = ("com.gepsoft.tinker", "dev.tinker.app", "dev.tenkts.app")  # the current name and the older ones
VAULT_KEY = "vault-key"
PROCESS_NAMES = ("tinkerclick", "tinker", "tenkts")
DB_SUFFIXES = (".sqlite", ".sqlite3", ".db")


def bases() -> list[Path]:
    """The OS folders the app writes under (config, data, local data, shared data)."""
    home = Path.home()
    if sys.platform == "win32":
        roaming = Path(os.environ.get("APPDATA", home / "AppData" / "Roaming"))
        local = Path(os.environ.get("LOCALAPPDATA", home / "AppData" / "Local"))
        out = [roaming, local]
        if os.environ.get("ProgramData"):
            out.append(Path(os.environ["ProgramData"]))
        return out
    if sys.platform == "darwin":
        return [home / "Library" / "Application Support", home / "Library" / "Caches", home / "Library" / "WebKit", home / "Library" / "Preferences", home / "Library" / "Saved Application State"]
    xdg = lambda var, default: Path(os.environ.get(var) or home / default)  # noqa: E731
    return [xdg("XDG_CONFIG_HOME", ".config"), xdg("XDG_DATA_HOME", ".local/share"), xdg("XDG_CACHE_HOME", ".cache")]


def targets() -> list[Path]:
    found: list[Path] = []
    names = (*APP_DIRS, IDENTIFIER)
    for base in bases():
        for name in names:
            found.append(base / name)
    if os.environ.get("TENKTS_HOME"):
        found.append(Path(os.environ["TENKTS_HOME"]))
    tmp = Path(os.environ.get("TEMP") or os.environ.get("TMPDIR") or "/tmp")
    found.append(tmp / "tenkts-files")  # the only temp folder the app itself makes
    if sys.platform == "darwin":
        found.append(Path.home() / "Library" / "Preferences" / f"{IDENTIFIER}.plist")
    seen: set[Path] = set()
    return [p for p in found if p.exists() and not (p in seen or seen.add(p))]


def documents_dir() -> Path:
    if sys.platform == "win32":
        try:  # honours a Documents folder moved to another drive or OneDrive
            import ctypes
            from ctypes import wintypes

            buf = ctypes.c_wchar_p()
            # FOLDERID_Documents {FDD39AD0-238F-46AF-ADB4-6C85480369C7}
            class GUID(ctypes.Structure):
                _fields_ = [("a", wintypes.DWORD), ("b", wintypes.WORD), ("c", wintypes.WORD), ("d", ctypes.c_ubyte * 8)]

            g = GUID(0xFDD39AD0, 0x238F, 0x46AF, (ctypes.c_ubyte * 8)(0xAD, 0xB4, 0x6C, 0x85, 0x48, 0x03, 0x69, 0xC7))
            if ctypes.windll.shell32.SHGetKnownFolderPath(ctypes.byref(g), 0, None, ctypes.byref(buf)) == 0 and buf.value:
                return Path(buf.value)
        except Exception:
            pass
    return Path.home() / "Documents"


def databases(roots: list[Path]) -> list[Path]:
    dbs: list[Path] = []
    for root in roots:
        # The webview's own caches are browser data, not a library.
        if root.is_file() or root.name == IDENTIFIER:
            continue
        dbs += [p for p in root.rglob("*") if p.is_file() and p.suffix.lower() in DB_SUFFIXES]
    return dbs


def running() -> list[str]:
    try:
        if sys.platform == "win32":
            out = subprocess.run(["tasklist", "/fo", "csv", "/nh"], capture_output=True, text=True).stdout
        else:
            out = subprocess.run(["ps", "-A", "-o", "comm="], capture_output=True, text=True).stdout
    except OSError:
        return []
    me = os.getpid()
    names = {line.split(",")[0].strip('"') if sys.platform == "win32" else line.strip() for line in out.splitlines() if line.strip()}
    return sorted(n for n in names if any(p in Path(n).stem.lower() for p in PROCESS_NAMES) and str(me) not in n)


def backup(db: Path, dest_dir: Path, stamp: str, used: set[str]) -> Path:
    """Copy one database with SQLite's backup API (consistent, includes the WAL)."""
    name = f"{db.parent.name}-{db.stem}-{stamp}{db.suffix}"
    while name in used:
        name = f"x-{name}"
    used.add(name)
    dest = dest_dir / name
    src = sqlite3.connect(f"file:{db.as_posix()}?mode=ro", uri=True)
    try:
        dst = sqlite3.connect(dest)
        try:
            src.backup(dst)
        finally:
            dst.close()
    finally:
        src.close()
    return dest


def keychain_entries() -> list[str]:
    """Windows: the Credential Manager targets the keyring crate wrote (`<user>.com.gepsoft.tinker`, or the older `dev.tinker.app` / `dev.tenkts.app`)."""
    if sys.platform != "win32":
        return []
    out = subprocess.run(["cmdkey", "/list"], capture_output=True, text=True).stdout
    targets = [line.split("Target:", 1)[1].strip() for line in out.splitlines() if "Target:" in line]
    return [t.removeprefix("LegacyGeneric:target=") for t in targets if t.endswith(KEYCHAIN_SERVICES)]


def delete_keychain(keep_vault_key: bool, dry: bool) -> int:
    n = 0
    if sys.platform == "win32":
        for target in keychain_entries():
            if keep_vault_key and target.endswith(VAULT_KEY):
                print(f"  keep    credential {target}")
                continue
            print(f"  delete  credential {target}")
            if not dry:
                subprocess.run(["cmdkey", f"/delete:{target}"], capture_output=True)
            n += 1
    elif sys.platform == "darwin":
        for service in KEYCHAIN_SERVICES:
            while not dry and subprocess.run(["security", "delete-generic-password", "-s", service], capture_output=True).returncode == 0:
                n += 1
            print(f"  {'would delete' if dry else 'deleted'} keychain items for {service}")
    elif shutil.which("secret-tool"):
        for service in KEYCHAIN_SERVICES:
            print(f"  clear   secret-service items for {service}")
            if not dry:
                subprocess.run(["secret-tool", "clear", "service", service], capture_output=True)
    return n


def remove(path: Path, dry: bool) -> None:
    print(f"  delete  {path}")
    if dry:
        return
    if path.is_dir() and not path.is_symlink():
        shutil.rmtree(path, onerror=lambda f, p, e: print(f"    could not remove {p}: {e[1]}", file=sys.stderr))
    else:
        path.unlink(missing_ok=True)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--dry-run", action="store_true", help="show what would happen, change nothing")
    ap.add_argument("--yes", action="store_true", help="do not ask first")
    ap.add_argument("--keep-vault-key", action="store_true", help="leave the library's encryption key in the keychain")
    ap.add_argument("--backup-dir", type=Path, help="where to copy databases (default: Documents)")
    args = ap.parse_args()

    busy = running()
    if busy and not args.dry_run:
        print(f"Quit Tinker first; still running: {', '.join(busy)}", file=sys.stderr)
        return 1

    paths = targets()
    dbs = databases(paths)
    dest_dir = args.backup_dir or documents_dir()

    print("Folders and files to delete:" if paths else "No Tinker folders found.")
    for p in paths:
        print(f"  {p}")
    print("Databases to copy first:" if dbs else "No SQLite databases found.")
    for d in dbs:
        print(f"  {d}  ->  {dest_dir}")
    creds = keychain_entries()
    if creds:
        print("Keychain entries to delete:")
        for c in creds:
            print(f"  {c}" + ("  (kept: --keep-vault-key)" if args.keep_vault_key and c.endswith(VAULT_KEY) else ""))

    if args.dry_run:
        print("\nDry run: nothing changed.")
        return 0
    if not args.yes and (paths or creds or sys.platform != "win32"):
        if input("\nProceed? Type 'yes': ").strip().lower() != "yes":
            print("Cancelled.")
            return 1

    # 1. Copy the databases. Any failure stops everything before a single delete.
    if dbs:
        dest_dir.mkdir(parents=True, exist_ok=True)
        stamp, used = time.strftime("%Y%m%d-%H%M%S"), set()
        for d in dbs:
            try:
                print(f"  copied  {backup(d, dest_dir, stamp, used)}")
            except Exception as e:  # noqa: BLE001
                print(f"Could not copy {d}: {e}\nNothing was deleted.", file=sys.stderr)
                return 1

    # 2. Delete.
    for p in paths:
        remove(p, False)
    delete_keychain(args.keep_vault_key, False)

    print("\nDone. Tinker's data is gone; the copy of your library (if any) is in " + str(dest_dir))
    return 0


if __name__ == "__main__":
    sys.exit(main())
