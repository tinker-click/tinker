#!/usr/bin/env bash
# Run tinker-cli, the command line tools for tenkts-server (error reports,
# accounts, model logins, the audit log and backups).
# Run it on the server; every argument goes to tinker-cli.
#   ./run-cli.sh users                          the accounts; users block <email> locks one out
#   ./run-cli.sh audit --since 7d               the changes made with tinker-cli
#   ./run-cli.sh errors                         newest 50 error reports
#   ./run-cli.sh errors summary --since 7d       counts by kind, version and message
#   ./run-cli.sh errors list --kind panic,server --since 24h
#   ./run-cli.sh errors show 1312                one report with its stack
#   ./run-cli.sh --help                         all options and the JSON output shape
# Output is JSON when piped (made for agents), text on a terminal.
#
# Uses, in order: the installed /usr/local/bin/tinker-cli, target/release, target/debug,
# else builds it with cargo. The data folder is $TENKTS_SERVER_DATA, else /var/lib/tenkts
# when it exists (the systemd service), else ./data. A folder that belongs to the
# service user is read through "sudo -u tenkts".

cd "$(dirname "$0")" || exit 1

if ! command -v cargo >/dev/null 2>&1 && [ -f "$HOME/.cargo/env" ]; then
  . "$HOME/.cargo/env"
fi

BIN=""
for c in /usr/local/bin/tinker-cli target/release/tinker-cli target/debug/tinker-cli; do
  [ -x "$c" ] && { BIN="$c"; break; }
done
if [ -z "$BIN" ]; then
  command -v cargo >/dev/null 2>&1 || { echo '{"error":"tinker-cli not built and cargo not found: run server/deploy/update.sh"}' >&2; exit 1; }
  cargo build --release -q -p tenkts-server --bin tinker-cli >&2 || exit 1
  BIN=target/release/tinker-cli
fi

if [ -z "${TENKTS_SERVER_DATA:-}" ] && [ -d /var/lib/tenkts ]; then
  export TENKTS_SERVER_DATA=/var/lib/tenkts
fi

DATA="${TENKTS_SERVER_DATA:-data}"
if [ -d "$DATA" ] && [ ! -w "$DATA" ] && id tenkts >/dev/null 2>&1 && [ "$(id -un)" != tenkts ]; then
  exec sudo -u tenkts env "TENKTS_SERVER_DATA=$DATA" "$(realpath "$BIN")" "$@"
fi
exec "$BIN" "$@"
