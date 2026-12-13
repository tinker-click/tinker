#!/usr/bin/env bash
# Allow more people to sign in to tenkts-server by adding to TENKTS_SERVER_ALLOW.
#
#   server/deploy/add_email.sh ann@example.com [bob@example.com ...]
#   server/deploy/add_email.sh --list
#
# Entries may also be @domain or github:name (see docs/SERVER.md); note that
# password accounts are admitted only by exact email address. Edits
# /etc/tenkts/server.env (keeping a .bak copy) and restarts the service.
# Uses sudo when not run as root.

set -euo pipefail

ENV_FILE=/etc/tenkts/server.env
SERVICE=tenkts-server
URL="${TENKTS_HEALTH_URL:-http://127.0.0.1:8787/v1/health}"

if [ "$(id -u)" -ne 0 ]; then
  exec sudo -- "$0" "$@"
fi

[ -f "$ENV_FILE" ] || { echo "$ENV_FILE not found." >&2; exit 1; }

current() { sed -n 's/^TENKTS_SERVER_ALLOW=//p' "$ENV_FILE" | tail -n1; }

if [ "$#" -eq 0 ]; then
  echo "usage: $0 <email|@domain|github:name> [...]   |   $0 --list" >&2
  exit 1
fi

if [ "$1" = "--list" ]; then
  current | tr ',' '\n' | sed '/^$/d'
  exit 0
fi

list="$(current)"
if [ "$list" = "*" ]; then
  echo "TENKTS_SERVER_ALLOW is '*' (anyone may sign in); nothing to add." >&2
  exit 1
fi

changed=0
for raw in "$@"; do
  entry="$(printf '%s' "$raw" | tr -d '[:space:]' | tr 'A-Z' 'a-z')"
  if [[ "$entry" == "*" ]]; then
    echo "Refusing '*': it would let anyone create an account. Edit $ENV_FILE by hand if you really want that." >&2
    exit 1
  fi
  if ! [[ "$entry" =~ ^[a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}$ \
       || "$entry" =~ ^@[a-z0-9.-]+\.[a-z]{2,}$ \
       || "$entry" =~ ^github:[a-z0-9-]+$ ]]; then
    echo "Not a valid email, @domain or github:name: $raw" >&2
    exit 1
  fi
  if printf '%s' ",$list," | tr 'A-Z' 'a-z' | grep -qF ",$entry,"; then
    echo "already allowed: $entry"
    continue
  fi
  list="${list:+$list,}$entry"
  echo "adding:          $entry"
  changed=1
done

if [ "$changed" -eq 0 ]; then
  echo "No changes."
  exit 0
fi

cp -p "$ENV_FILE" "$ENV_FILE.bak"
tmp="$(mktemp "$ENV_FILE.XXXXXX")"
trap 'rm -f "$tmp"' EXIT
grep -v '^TENKTS_SERVER_ALLOW=' "$ENV_FILE" > "$tmp" || true
printf 'TENKTS_SERVER_ALLOW=%s\n' "$list" >> "$tmp"
chown --reference="$ENV_FILE" "$tmp"
chmod --reference="$ENV_FILE" "$tmp"
mv "$tmp" "$ENV_FILE"
trap - EXIT

echo "==> restarting $SERVICE"
systemctl restart "$SERVICE"
for _ in 1 2 3 4 5 6 7 8 9 10; do
  if curl -fsS "$URL" >/dev/null 2>&1; then
    echo "Done. Allowed now:"
    current | tr ',' '\n' | sed 's/^/  /'
    exit 0
  fi
  sleep 1
done

echo "The server did not come back. Restoring the previous list." >&2
mv "$ENV_FILE.bak" "$ENV_FILE"
systemctl restart "$SERVICE" || true
journalctl -u "$SERVICE" -n 10 --no-pager >&2
exit 1
