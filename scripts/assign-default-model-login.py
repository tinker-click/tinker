#!/usr/bin/env python3
"""Give every existing account the default Model Login.

Run on the server, as the user the server runs as:

  sudo -u tenkts env TENKTS_SERVER_DATA=/var/lib/tenkts python3 /tmp/assign-default-model-login.py

Needs tinker-cli on PATH (or next to this script, or set TINKER_CLI).
Any extra arguments (e.g. --data <folder>) go to tinker-cli. Safe to run again.
"""
import json
import os
import shutil
import subprocess
import sys


def find_cli():
    for c in (os.environ.get("TINKER_CLI"), shutil.which("tinker-cli"),
              os.path.join(os.path.dirname(os.path.abspath(__file__)), "tinker-cli")):
        if c and os.path.isfile(c):
            return c
    sys.exit("tinker-cli not found: put it on PATH or set TINKER_CLI=/path/to/tinker-cli")


def run(cli, args, extra):
    r = subprocess.run([cli, *args, "--json", *extra], capture_output=True, text=True)
    if r.returncode:
        sys.exit((r.stderr or r.stdout).strip() or f"tinker-cli {' '.join(args)} failed")
    return json.loads(r.stdout)


def main():
    extra = sys.argv[1:]
    cli = find_cli()
    logins = run(cli, ["model-logins", "list"], extra)["model_logins"]
    default = next((l["name"] for l in logins if l["default"]), None)
    if not default:
        sys.exit("there is no default model login yet; add one first (add-opencode-go-login.py)")
    users = run(cli, ["model-logins", "users"], extra)["users"]
    for u in users:
        r = subprocess.run([cli, "model-logins", "assign", u["email"], default, *extra],
                           capture_output=True, text=True)
        if r.returncode:
            sys.exit(f"could not assign {u['email']}: {(r.stderr or r.stdout).strip()}")
    print(f"{len(users)} accounts now use the default model login \"{default}\"")


if __name__ == "__main__":
    main()
