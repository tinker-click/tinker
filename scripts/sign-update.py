#!/usr/bin/env python3
"""Put finished installers under their fixed names for the downloads page, sign the
ones the app's self-update installs, and add those to latest.json.

    python scripts/sign-update.py --notes "What is new" FILE...

Every release has the same names in https://tinker.click/downloads/, the ones the
downloads page links (see NAMES): the Windows setup is always Tinker-click.exe, so
the page and Update now both get the newest one. FILE is copied into dist/updates/
under that name.

A NSIS setup .exe, a .msi, a macOS .app.tar.gz (build-macos.sh dmg makes it), an
.AppImage, a .deb or a .rpm is also signed and goes in latest.json. A .dmg or a
.flatpak is only copied: the updater does not install those. Run it last:
Authenticode signing or stapling changes the bytes, and the updater refuses a file
that differs from what was signed.

The builds come from different computers, so run it on each and keep dist/updates/
latest.json between them: entries of the same version are kept, an older version's
are dropped. Then upload everything in dist/updates/, installers first and
latest.json last, to /srv/tinker/media/downloads on the site's server
(docs/SERVER.md).

The key is ~/.tauri/tinker-updater.key, or TINKER_UPDATER_KEY; a password, if it has
one, is TINKER_UPDATER_KEY_PASSWORD.
"""

import argparse
import datetime
import json
import os
import pathlib
import shutil
import subprocess
import sys
import urllib.parse

ROOT = pathlib.Path(__file__).resolve().parent.parent
BASE_URL = "https://tinker.click/downloads/"


# (what a build's file ends with, its fixed name in the downloads folder, the keys in
# latest.json it serves: see `get_urls` in tauri-plugin-updater; none, not for the updater).
NAMES = [
    (("-setup.exe", "-setup_signed.exe"), "Tinker-click.exe", ["windows-x86_64-nsis"]),
    ((".msi",), "Tinker-click.msi", ["windows-x86_64-msi"]),
    # build-macos.sh makes a universal app.
    ((".app.tar.gz",), "Tinker-click.app.tar.gz", ["darwin-aarch64-app", "darwin-x86_64-app"]),
    ((".dmg",), "Tinker-click.dmg", []),
    ((".appimage",), "tinker-click.AppImage", ["linux-x86_64-appimage"]),
    ((".deb",), "tinker-click.deb", ["linux-x86_64-deb"]),
    ((".rpm",), "tinker-click.rpm", ["linux-x86_64-rpm"]),
    ((".flatpak",), "tinker-click.flatpak", []),
]


def published(name):
    """This file's fixed name in the downloads folder, and the latest.json keys it serves."""
    low = name.lower()
    for ends, fixed, targets in NAMES:
        if low.endswith(ends):
            return fixed, targets
    sys.exit(f"{name}: not an installer for the downloads page")


def sign(path, key):
    """The signature of `path`, written by the Tauri CLI next to it as `.sig`."""
    if shutil.which("cargo-tauri"):
        cli = ["cargo", "tauri"]
    elif shutil.which("npx"):
        cli = [shutil.which("npx"), "--yes", "@tauri-apps/cli@2"]
    else:
        sys.exit("Need Node.js (npx) or 'cargo install tauri-cli --version ^2 --locked'.")
    password = os.environ.get("TINKER_UPDATER_KEY_PASSWORD", "")
    subprocess.run([*cli, "signer", "sign", "-f", str(key), "-p", password, str(path)], check=True)
    return pathlib.Path(f"{path}.sig").read_text(encoding="utf-8").strip()


def merged(old, version, notes):
    """`latest.json` for `version`, keeping what `old` already has of that version."""
    same = old.get("version") == version
    return {
        "version": version,
        "notes": notes if notes is not None else (old.get("notes", "") if same else ""),
        "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "platforms": dict(old.get("platforms", {})) if same else {},
    }


def main():
    ap = argparse.ArgumentParser(description="Put installers under their fixed download names, sign them for self-update and add them to latest.json.")
    ap.add_argument("files", nargs="+", type=pathlib.Path)
    ap.add_argument("--notes", help="a line on what is new")
    ap.add_argument("--out", type=pathlib.Path, default=ROOT / "dist" / "updates" / "latest.json")
    args = ap.parse_args()

    default_key = pathlib.Path.home() / ".tauri" / "tinker-updater.key"
    key = pathlib.Path(os.environ.get("TINKER_UPDATER_KEY", default_key))
    if not key.is_file():
        sys.exit(f"No updater key at {key}.")
    version = json.loads((ROOT / "src-tauri" / "tauri.conf.json").read_text(encoding="utf-8"))["version"]

    for path in args.files:
        if not path.is_file():
            sys.exit(f"{path}: no such file")
        if version not in path.name and not path.name.endswith(".app.tar.gz"):
            sys.exit(f"{path.name} does not look like version {version}")
        published(path.name)

    old = json.loads(args.out.read_text(encoding="utf-8")) if args.out.is_file() else {}
    manifest = merged(old, version, args.notes)
    out_dir = args.out.parent
    out_dir.mkdir(parents=True, exist_ok=True)
    for path in args.files:
        fixed, targets = published(path.name)
        copy = out_dir / fixed
        if copy.exists() and copy.samefile(path):
            print(f"{path.name}: already at {copy}")
        else:
            shutil.copyfile(path, copy)
            print(f"{path.name} -> {copy}")
        if not targets:
            continue
        # Signed as published: the same bytes, under the name the updater downloads.
        entry = {"signature": sign(copy, key), "url": BASE_URL + urllib.parse.quote(fixed)}
        pathlib.Path(f"{copy}.sig").unlink(missing_ok=True)
        for target in targets:
            manifest["platforms"][target] = entry

    args.out.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(f"{args.out}: version {version} for {', '.join(sorted(manifest['platforms']))}")
    print(f"Upload {out_dir}/: the installers first, latest.json last.")


if __name__ == "__main__":
    main()
