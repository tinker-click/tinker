#!/usr/bin/env bash
# Update tenkts-server on this machine: pull, build, install, restart. The super node's own
# checkout (/opt/tinker-gun, or TINKER_GUN_HOME), when there is one, is brought to the same commit
# (fetched from this checkout) and restarted too.
#
#   server/deploy/update.sh             update to the latest commit of the current branch
#   server/deploy/update.sh --no-pull   rebuild what is checked out (after copying files by hand;
#                                       the super node is left alone)
#
# Run it as the user that owns the checkout (not root); it asks for sudo only to
# install the binary and restart the service. If the build fails, nothing is
# installed and the running server is left alone. The previous binary is kept as
# /usr/local/bin/tenkts-server.previous.

set -euo pipefail

BIN=/usr/local/bin/tenkts-server
SERVICE=tenkts-server
URL="${TENKTS_HEALTH_URL:-http://127.0.0.1:8787/v1/health}"

cd "$(dirname "$0")/../.."

if [ "$(id -u)" -eq 0 ]; then
  echo "Run this as your normal user, not root (it uses sudo where needed)." >&2
  exit 1
fi

# cargo is usually installed per user and not on the PATH of a plain shell.
if ! command -v cargo >/dev/null 2>&1 && [ -f "$HOME/.cargo/env" ]; then
  . "$HOME/.cargo/env"
fi
command -v cargo >/dev/null 2>&1 || { echo "cargo not found: see docs/SERVER.md, step 1." >&2; exit 1; }

if [ "${1:-}" != "--no-pull" ]; then
  if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
    echo "The checkout has local changes; commit or stash them, or use --no-pull." >&2
    exit 1
  fi
  echo "==> git pull"
  git pull --ff-only
fi

echo "==> building ($(git rev-parse --short HEAD))"
cargo build --release -p tenkts-server -p tinker-tui

NEW=target/release/tenkts-server

# The super node (gun-node/) runs from its own checkout, /opt/tinker-gun, which this
# checkout's pull does not reach: bring it to this checkout's commit too, before the server
# restarts and asks it for what is new (group chats, `POST /group`). It fetches from this
# checkout, not from GitHub, so it needs no login there and the two are always on the same
# commit. Git runs as whoever owns it; nothing happens where there is no super node.
GUN="${TINKER_GUN_HOME:-/opt/tinker-gun}"
GUN_SERVICE=tinker-gun
GUN_URL="${TINKER_GUN_HEALTH_URL:-http://127.0.0.1:8765/health}"
if [ "${1:-}" != "--no-pull" ] && [ -d "$GUN/.git" ]; then
  GUN_OWNER="$(stat -c %U "$GUN")"
  HERE="$(pwd)"
  # The two checkouts have different owners, which git refuses without this.
  as_gun_owner() { sudo -u "$GUN_OWNER" -H git -c safe.directory='*' -C "$GUN" "$@"; }
  echo "==> updating the super node in $GUN (as $GUN_OWNER) to $(git rev-parse --short HEAD)"
  before="$(as_gun_owner rev-parse HEAD)"
  as_gun_owner fetch --quiet "$HERE" HEAD
  if ! as_gun_owner merge --ff-only --quiet FETCH_HEAD; then
    echo "$GUN has changes of its own, or commits this checkout does not have; update it by hand." >&2
    exit 1
  fi
  after="$(as_gun_owner rev-parse HEAD)"
  if [ "$before" = "$after" ]; then
    echo "    already at ${after:0:8}"
  else
    if ! as_gun_owner diff --quiet "$before" "$after" -- gun-node/package.json gun-node/package-lock.json; then
      echo "==> its packages changed: npm ci"
      (cd "$GUN/gun-node" && sudo -u "$GUN_OWNER" -H npm ci --omit=dev)
    fi
    echo "==> restarting $GUN_SERVICE"
    sudo systemctl restart "$GUN_SERVICE"
    gun_up=""
    for _ in 1 2 3 4 5 6 7 8 9 10; do
      if curl -fsS "$GUN_URL" >/dev/null 2>&1; then gun_up=1; break; fi
      sleep 1
    done
    if [ -n "$gun_up" ]; then
      echo "    the super node is running"
    else
      echo "The super node did not answer at $GUN_URL. Last log lines:" >&2
      sudo journalctl -u "$GUN_SERVICE" -n 15 --no-pager >&2
      echo "To go back: sudo -u $GUN_OWNER git -c safe.directory='*' -C $GUN reset --hard $before && sudo systemctl restart $GUN_SERVICE" >&2
      echo "Carrying on with the server." >&2
    fi
  fi
fi

echo "==> installing $("$NEW" --version)"
if [ -f "$BIN" ]; then
  sudo cp -p "$BIN" "$BIN.previous"
fi
sudo install -m 755 "$NEW" "$BIN"
# The tool that reads the error reports (see run-cli.sh).
sudo install -m 755 target/release/tinker-cli /usr/local/bin/tinker-cli
# The terminal UI over tinker-cli (see run-tui.sh).
sudo install -m 755 target/release/tinker-tui /usr/local/bin/tinker-tui

echo "==> restarting $SERVICE"
sudo systemctl restart "$SERVICE"

# Give it a moment to start (or to fail on a missing setting).
for _ in 1 2 3 4 5 6 7 8 9 10; do
  if curl -fsS "$URL" 2>/dev/null; then
    echo
    echo "Updated and running."
    exit 0
  fi
  sleep 1
done

echo >&2
echo "The server did not answer at $URL. Last log lines:" >&2
sudo journalctl -u "$SERVICE" -n 15 --no-pager >&2
echo >&2
echo "To go back: sudo install -m 755 $BIN.previous $BIN && sudo systemctl restart $SERVICE" >&2
exit 1
