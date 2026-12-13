#!/usr/bin/env bash
# Nightly backup of the TenKts server: its one database, tinker.sqlite (accounts,
# sessions, ratings, error reports and every person's library).
#
# Install (replaces the older script that also backed up accounts.sqlite and users/*):
#   sudo install -m 755 server/deploy/tenkts-backup.sh /usr/local/sbin/tenkts-backup
# Run it as the service user, e.g. from a systemd timer: User=tenkts
#
# Uses `sqlite3 .backup`, which is consistent while the server runs (needs: apt install sqlite3).
# Output: $BACKUP_DIR/<date>/tinker.sqlite (folder 700, file 600); the last $KEEP days are kept.
# The backups are on the same disk as the data: copy them off the machine too.
set -euo pipefail

DATA="${TENKTS_SERVER_DATA:-/var/lib/tenkts}"
BACKUP_DIR="${BACKUP_DIR:-/var/backups/tenkts}"
KEEP="${KEEP:-14}"
DB="$DATA/tinker.sqlite"

if [ ! -f "$DB" ]; then
  echo "tenkts-backup: $DB not found (is the data folder right? old servers: run tools/migrate_to_single_db.py)" >&2
  exit 1
fi

umask 077
day="$BACKUP_DIR/$(date -u +%Y-%m-%d)"
mkdir -p "$day"
tmp="$day/tinker.sqlite.partial"
rm -f "$tmp"
sqlite3 "$DB" ".backup '$tmp'"
# A backup that is not a sound database is worse than none: check before keeping it.
[ "$(sqlite3 "$tmp" 'PRAGMA integrity_check;')" = "ok" ] || { rm -f "$tmp"; echo "tenkts-backup: integrity check failed" >&2; exit 1; }
mv -f "$tmp" "$day/tinker.sqlite"
chmod 600 "$day/tinker.sqlite"

# Drop backup folders older than $KEEP days.
find "$BACKUP_DIR" -mindepth 1 -maxdepth 1 -type d -name '20??-??-??' -mtime +"$KEEP" -exec rm -rf {} +
echo "tenkts-backup: $day/tinker.sqlite"
