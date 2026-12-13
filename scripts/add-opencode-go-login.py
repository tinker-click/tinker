#!/usr/bin/env python3
"""Add (or replace) the default Model Login of the Official Tinker Node: OpenCode Go.

Run on the server. Sets the model to DeepSeek 4.1 Flash and makes it the default login. Asks only for the API key (typed hidden, passed to tinker-cli on
stdin so it never shows in `ps` or the shell history).

  TENKTS_SERVER_DATA=/var/lib/tenkts ./add-opencode-go-login.py
  ./add-opencode-go-login.py --data /var/lib/tenkts      # same, explicit

Needs tinker-cli on PATH (or next to this script, or set TINKER_CLI).
"""
import getpass
import os
import shutil
import subprocess
import sys

NAME = "opencode-go"
PROVIDER = "opencode-go"
BASE_URL = "https://opencode.ai/zen/go/v1"
MODEL = "deepseek-v4.1-flash"  # DeepSeek 4.1 Flash


def find_cli():
    for c in (os.environ.get("TINKER_CLI"), shutil.which("tinker-cli"),
              os.path.join(os.path.dirname(os.path.abspath(__file__)), "tinker-cli")):
        if c and os.path.isfile(c):
            return c
    sys.exit("tinker-cli not found: put it on PATH or set TINKER_CLI=/path/to/tinker-cli")


def check_database(extra):
    """Stop before asking for the key if the server's database is not where we look."""
    data = os.environ.get("TENKTS_SERVER_DATA", "data")
    if "--data" in extra and extra.index("--data") + 1 < len(extra):
        data = extra[extra.index("--data") + 1]
    file = os.path.join(data, "tinker.sqlite")
    if not os.path.isfile(file):
        sys.exit(
            "\n".join([
                f"{file} not found.",
                "Use the data folder the server really runs with (TENKTS_SERVER_DATA, or --data <folder>).",
                "To see it:  systemctl cat tenkts-server | grep -i data",
                "            sudo find / -name tinker.sqlite 2>/dev/null",
            ])
        )
    if not os.access(file, os.W_OK):
        sys.exit(f"cannot write {file}: run this as the user the server runs as (sudo -u tenkts ...)")


def main():
    extra = sys.argv[1:]  # e.g. --data <folder>
    cli = find_cli()
    check_database(extra)
    key = getpass.getpass("OpenCode Go API key: ").strip()
    if not key:
        sys.exit("no key entered; nothing changed")
    add = [cli, "model-logins", "add", NAME, "--provider", PROVIDER,
           "--base-url", BASE_URL, "--model", MODEL, "--api-key", "-", *extra]
    if subprocess.run(add, input=key + "\n", text=True).returncode:
        sys.exit("could not add the model login")
    if subprocess.run([cli, "model-logins", "set-default", NAME, *extra]).returncode:
        sys.exit("added, but could not make it the default")
    subprocess.run([cli, "model-logins", "list", *extra])


if __name__ == "__main__":
    main()
