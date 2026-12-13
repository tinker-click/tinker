#!/usr/bin/env bash
# Run tinker-tui, the terminal UI to manage tenkts-server over ssh: accounts
# (add, block, passwords, roles, model logins, delete), error reports to read and
# copy into Claude, model logins, feedback, the audit log, backups and settings
# (ratings and Ask a question on or off for everyone, email, and sign-in with
# Google, GitHub and Apple: Enter on a "Sign in with" row asks for the client ID
# and secret, or for Apple the IDs and the .p8 file; no restart needed).
# Run it on the server, in your ssh session:
#   ./run-tui.sh                 press ? inside for the keys
#   ./run-tui.sh --data <dir>    another data folder
#
# It makes its changes through tinker-cli, so each one is backed up first and
# noted in the audit log under your name.
#
# On a server installed from a bundle this script is in ~/tinker-server and uses the
# installed /usr/local/bin/tinker-tui. In a checkout it uses, in order: that one,
# target/release, target/debug, else builds it (and tinker-cli) with cargo. The data folder is $TENKTS_SERVER_DATA,
# else /var/lib/tenkts when it exists (the systemd service), else ./data. A folder
# that belongs to the service user is opened through "sudo -u tenkts".
# That runs the whole TUI as tenkts, which cannot see the service's log or
# manage it; run-tui-admin.sh runs it as you instead, with only the database
# work done as tenkts.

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

# tinker-tui looks for tinker-cli beside itself; a checkout build may have only one.
if [ -z "${TINKER_CLI:-}" ] && [ ! -x "$(dirname "$BIN")/tinker-cli" ]; then
  for c in /usr/local/bin/tinker-cli target/release/tinker-cli target/debug/tinker-cli; do
    [ -x "$c" ] && { export TINKER_CLI="$(realpath "$c")"; break; }
  done
fi

if [ -z "${TENKTS_SERVER_DATA:-}" ] && [ -d /var/lib/tenkts ]; then
  export TENKTS_SERVER_DATA=/var/lib/tenkts
fi

DATA="${TENKTS_SERVER_DATA:-data}"
if [ -d "$DATA" ] && [ ! -w "$DATA" ] && id tenkts >/dev/null 2>&1 && [ "$(id -un)" != tenkts ]; then
  exec sudo -u tenkts env "TENKTS_SERVER_DATA=$DATA" ${TINKER_CLI:+"TINKER_CLI=$TINKER_CLI"} \
    ${TENKTS_SERVER_SECRET_FILE:+"TENKTS_SERVER_SECRET_FILE=$TENKTS_SERVER_SECRET_FILE"} \
    "TERM=${TERM:-xterm-256color}" "$(realpath "$BIN")" "$@"
fi
exec "$BIN" "$@"
