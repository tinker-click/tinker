#!/usr/bin/env bash
# Run tinker-tui as yourself, for an administrator with sudo rights (run-tui.sh
# runs all of it as the tenkts account instead).
#   ./run-tui-admin.sh                 press ? inside for the keys
#   ./run-tui-admin.sh --data <dir>    another data folder
#
# The TUI runs under your account, so the service state, its log (journalctl)
# and anything else you may do work as for you. Only the database work goes
# through "sudo -u tenkts tinker-cli", as in run-tui.sh: each change is still
# backed up first and noted in the audit log under your name.
#
# When your sudo rules let you run commands as tenkts without a password
# (NOPASSWD), nothing is asked. Otherwise sudo asks for your password once,
# here; tinker-tui keeps it fresh while it is open, and asks again (outside the
# screen) should it go stale. (No "sudo -v": that asks for a password unless
# every sudo rule of yours is NOPASSWD, even when the commands need none.)
#
# tinker-cli must be somewhere tenkts can run it: the installed
# /usr/local/bin/tinker-cli (the installer and update.sh put it there; on a server
# installed from a bundle this script is in ~/tinker-server). A build in
# your home folder usually is not reachable for tenkts.

cd "$(dirname "$0")" || exit 1

if ! command -v cargo >/dev/null 2>&1 && [ -f "$HOME/.cargo/env" ]; then
  . "$HOME/.cargo/env"
fi

BIN=""
for c in /usr/local/bin/tinker-tui target/release/tinker-tui target/debug/tinker-tui; do
  [ -x "$c" ] && { BIN="$c"; break; }
done
if [ -z "$BIN" ]; then
  command -v cargo >/dev/null 2>&1 || { echo "tinker-tui is not installed: from the build machine, server/deploy/push.sh update <host> (in a checkout, install cargo)" >&2; exit 1; }
  cargo build --release -q -p tenkts-server --bin tinker-cli -p tinker-tui || exit 1
  BIN=target/release/tinker-tui
fi

CLI="${TINKER_CLI:-}"
if [ -z "$CLI" ]; then
  for c in /usr/local/bin/tinker-cli target/release/tinker-cli target/debug/tinker-cli; do
    [ -x "$c" ] && { CLI="$(realpath "$c")"; break; }
  done
fi
[ -n "$CLI" ] || { echo "tinker-cli not found: from the build machine, server/deploy/push.sh update <host>" >&2; exit 1; }

if [ -z "${TENKTS_SERVER_DATA:-}" ] && [ -d /var/lib/tenkts ]; then
  export TENKTS_SERVER_DATA=/var/lib/tenkts
fi
DATA="${TENKTS_SERVER_DATA:-data}"

# Your own database (a checkout's ./data, or you are tenkts): no sudo needed.
if [ ! -d "$DATA" ] || [ -w "$DATA" ] || ! id tenkts >/dev/null 2>&1 || [ "$(id -un)" = tenkts ]; then
  exec "$BIN" --cli "$CLI" --data "$DATA" "$@"
fi

if [ "$(id -u)" -eq 0 ]; then
  echo "Run this as your own account, not root: the audit log notes who made each change." >&2
  exit 1
fi

# Without a password if the sudo rules allow it; else sudo asks, once.
if ! sudo -n -u tenkts true 2>/dev/null; then
  echo "sudo needs your password to run tinker-cli as tenkts:"
  sudo -u tenkts true || exit 1
fi
if ! sudo -n -u tenkts test -x "$CLI"; then
  echo "tenkts cannot run $CLI; install it in /usr/local/bin (server/deploy/push.sh update <host>)." >&2
  exit 1
fi

exec "$BIN" --as tenkts --cli "$CLI" --data "$DATA" "$@"
