#!/usr/bin/env python3
"""Export the desktop's slash commands as JSON for the mobile apps: for each
interface language, each command's name in that language (`cmdname./x`, the
names typed in place of the English ones) and its description (`cmd./x`), from
ui/locales/<lang>/*.js. A language without its own text has the English.

    python3 scripts/export-commands.py [out.json]   (default: ios/Tinker/Runtime/commands.json)

scripts/build-ios-core.sh runs it on every build when python3 is there; the output
is committed, so a build without python3 still has it.
"""
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LOCALES = ROOT / "ui/locales"
OUT = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "ios/Tinker/Runtime/commands.json"

# The desktop's languages the iOS app uses (its own codes on the left).
LANGS = {"en": "en", "de": "de", "fr": "fr", "fr-CA": "fr-ca", "es": "es", "nl": "nl",
         "pt-PT": "pt", "pt-BR": "pt-br"}

ENTRY = re.compile(r'^\s*"(cmd(?:name)?\./[^"]+)"\s*:\s*("(?:[^"\\]|\\.)*")', re.M)


def read(lang):
    names, about = {}, {}
    for f in sorted((LOCALES / lang).glob("*.js")):
        for key, value in ENTRY.findall(f.read_text(encoding="utf-8")):
            text = json.loads(value)
            kind, cmd = key.split(".", 1)
            (names if kind == "cmdname" else about)[cmd] = text
    return names, about


def main():
    _, english = read("en")
    out = {}
    for ios, desktop in LANGS.items():
        names, about = read(desktop)
        out[ios] = {"names": dict(sorted(names.items())),
                    "about": {k: about.get(k, v) for k, v in sorted(english.items())}}
    OUT.write_text(json.dumps(out, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
