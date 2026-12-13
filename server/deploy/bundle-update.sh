#!/usr/bin/env bash
# update.sh (in the server bundle): put this bundle's binaries on a server that server-install.sh
# already set up, restart tenkts-server and check its health. If it does not come up, the previous
# binaries are put back and restarted on their own.
#
#   ./update.sh               install this bundle
#   ./update.sh --rollback    put back the binaries from before the last update (*.previous)
#
# Run it as your normal login user, from the unpacked bundle; it uses sudo.
# server/deploy/push.sh update <host> uploads a new bundle and runs this for you.

set -euo pipefail
cd "$(dirname "$0")"

BINS=(tenkts-server tinker-cli tinker-tui tinker-site-tui)
DEST=/usr/local/bin
RUN_DIR="$HOME/tinker-server"   # the admin's launchers (run/ in the bundle); push.sh unpacks here too
SERVICE=tenkts-server
URL="${TENKTS_HEALTH_URL:-http://127.0.0.1:8787/v1/health}"

step() { printf '\n\033[1m==> %s\033[0m\n' "$*"; }
warn() { printf '\033[33m!!  %s\033[0m\n' "$*" >&2; }
die()  { printf '\033[31mxx  %s\033[0m\n' "$*" >&2; exit 1; }

healthy() {
  local _
  for _ in $(seq 1 15); do
    if curl -fsS "$URL" 2>/dev/null; then echo; return 0; fi
    sleep 1
  done
  return 1
}
restore_previous() {
  local b
  for b in "${BINS[@]}"; do
    [ -f "$DEST/$b.previous" ] && sudo install -m 755 "$DEST/$b.previous" "$DEST/$b"
  done
  sudo systemctl restart "$SERVICE"
}

[ "$(id -u)" -ne 0 ] || die "Run this as your normal user, not root (it uses sudo where needed)."
sudo true   # not `sudo -v`: 26.04's sudo-rs asks for a password there even with NOPASSWD
[ -f /etc/systemd/system/$SERVICE.service ] || die "$SERVICE is not installed here: run ./prep.sh and ./server-install.sh first."

if [ "${1:-}" = "--rollback" ]; then
  [ -f "$DEST/tenkts-server.previous" ] || die "No $DEST/tenkts-server.previous to go back to."
  step "Rolling back to $("$DEST/tenkts-server.previous" --version)"
  restore_previous
  healthy || { sudo journalctl -u "$SERVICE" -n 20 --no-pager >&2; die "The previous binary does not answer either."; }
  echo "Rolled back and running."
  exit 0
fi

[ -f BUILD-INFO ] && [ -x bin/tenkts-server ] || die "Run this from an unpacked server bundle."
. ./BUILD-INFO
step "Bundle $VERSION (${COMMIT:0:12}), built $BUILT_AT"
[ "$(uname -m)" = "$ARCH" ] || die "The bundle is for $ARCH, this machine is $(uname -m)."
here_glibc="$(getconf GNU_LIBC_VERSION | awk '{print $2}')"
if [ -n "$GLIBC_MIN" ] && [ "$(printf '%s\n%s\n' "$GLIBC_MIN" "$here_glibc" | sort -V | head -n1)" != "$GLIBC_MIN" ]; then
  die "The binaries need glibc $GLIBC_MIN, this machine has $here_glibc."
fi
sha256sum --quiet -c SHA256SUMS || die "The bundle's files do not match SHA256SUMS: upload it again."

running="$("$DEST/tenkts-server" --version 2>/dev/null | awk '{print $2}' || true)"
if [ -n "$running" ] && [ "$(printf '%s\n%s\n' "$running" "$VERSION" | sort -V | head -n1)" != "$running" ]; then
  warn "This bundle ($VERSION) is older than the running server ($running): its database may be newer than it knows."
  read -r -p "Install it anyway? [y/N] " a; [[ "$a" =~ ^[Yy] ]] || exit 1
fi

step "Backing up the database first"
if sudo test -f /var/lib/tenkts/tinker.sqlite && [ -f /etc/systemd/system/tenkts-backup.service ]; then
  sudo systemctl start tenkts-backup.service \
    || die "The backup failed (journalctl -u tenkts-backup); nothing was installed."
  echo "Backup in /var/backups/tenkts/$(date -u +%F)/."
else
  echo "No database or backup service yet; skipped."
fi

step "Installing ${running:-nothing} -> $VERSION"
for b in "${BINS[@]}"; do
  # The same binary again keeps *.previous as it is, so a rollback still reaches the older one.
  if cmp -s "bin/$b" "$DEST/$b"; then echo "$b unchanged."; continue; fi
  [ -f "$DEST/$b" ] && sudo cp -p "$DEST/$b" "$DEST/$b.previous"
  sudo install -m 755 "bin/$b" "$DEST/$b"
done
# The unit file and the backup script come with the bundle too; refresh them if they changed.
reload=""
if ! cmp -s server/deploy/tenkts-server.service /etc/systemd/system/$SERVICE.service; then
  sudo install -m 644 server/deploy/tenkts-server.service /etc/systemd/system/$SERVICE.service
  reload=1; echo "tenkts-server.service updated."
fi
if ! cmp -s server/deploy/tenkts-backup.sh /usr/local/sbin/tenkts-backup; then
  sudo install -m 755 server/deploy/tenkts-backup.sh /usr/local/sbin/tenkts-backup
  echo "tenkts-backup updated."
fi
[ -n "$reload" ] && sudo systemctl daemon-reload
# The launchers for the TUIs, in ~/tinker-server (yours, so no sudo).
if [ -d run ]; then
  for f in run/*.sh; do
    cmp -s "$f" "$RUN_DIR/${f#run/}" && continue
    install -D -m 755 "$f" "$RUN_DIR/${f#run/}"
    echo "${f#run/} updated in $RUN_DIR."
  done
fi

# The GUN super node: its code (and unit files) from the bundle, when they changed. The old code
# is kept in /opt/tinker-gun.previous and put back if the new one does not answer.
GUN_OPT=/opt/tinker-gun
gun_ok() {
  local token port _
  token="$(sudo sed -n 's/^TINKER_GUN_CONTROL_TOKEN=//p' /etc/tinker-gun.env | tail -n1)"
  port="$(sudo sed -n 's/^TINKER_GUN_CONTROL_PORT=//p' /etc/tinker-gun.env | tail -n1)"
  for _ in $(seq 1 15); do
    printf 'Authorization: Bearer %s\n' "$token" | curl -fsS -H @- "http://127.0.0.1:${port:-8766}/health" >/dev/null 2>&1 && return 0
    sleep 1
  done
  return 1
}
if [ -d gun/gun-node ] && [ -f /etc/systemd/system/tinker-gun.service ]; then
  if sudo diff -rq gun "$GUN_OPT" >/dev/null 2>&1; then
    echo "GUN super node unchanged."
  else
    step "Updating the GUN super node"
    sudo rm -rf "$GUN_OPT.previous"
    sudo cp -a "$GUN_OPT" "$GUN_OPT.previous"
    sudo rsync -a --delete --chown=root:root --chmod=D755,F644 gun/ "$GUN_OPT/"
    for u in tinker-gun.service tinker-gun-compact.service tinker-gun-compact.timer; do
      sudo install -m 644 "$GUN_OPT/gun-node/deploy/$u" "/etc/systemd/system/$u"
    done
    sudo systemctl daemon-reload
    sudo systemctl restart tinker-gun
    if gun_ok; then
      echo "tinker-gun updated and running."
    else
      warn "The new super node does not answer. Last log lines:"
      sudo journalctl -u tinker-gun -n 20 --no-pager >&2
      sudo rsync -a --delete "$GUN_OPT.previous/" "$GUN_OPT/"
      sudo systemctl restart tinker-gun
      gun_ok && warn "tinker-gun rolled back to its previous code." || warn "The previous super node does not answer either."
      gun_failed=1
    fi
  fi
elif [ -d gun/gun-node ]; then
  warn "tinker-gun is not installed here: run ./server-install.sh to set it up."
fi

step "Restarting $SERVICE"
sudo systemctl restart "$SERVICE"
if healthy; then
  echo "Updated to $VERSION and running."
  [ -z "${gun_failed:-}" ] || { warn "...but the GUN super node update failed (see above)."; exit 1; }
  exit 0
fi

warn "$VERSION did not answer at $URL. Last log lines:"
sudo journalctl -u "$SERVICE" -n 20 --no-pager >&2
if [ -f "$DEST/tenkts-server.previous" ]; then
  step "Putting back $("$DEST/tenkts-server.previous" --version)"
  restore_previous
  healthy && warn "Rolled back; the server runs the previous version." || warn "The previous version does not answer either."
fi
exit 1
