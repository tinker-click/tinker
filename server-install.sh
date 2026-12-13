#!/usr/bin/env bash
# Install the whole Tinker server on this machine, as on production (SERVER-SETUP.md, sections 6 to 16):
# tenkts-server, tinker-cli/tui, tinker-site-tui, the GUN super node (tinker-gun), the tinker.click site and its
# auto-deploy, the two Python services,
# nginx with Let's Encrypt, firewall, fail2ban, automatic updates and nightly backups.
#
#   ./server-install.sh            from the checkout made by server-prep.sh (builds here), or
#                                  from an unpacked server bundle (prebuilt binaries in bin/, nothing
#                                  is built; see server/deploy/push.sh and docs/SERVER-INSTALL-PREBUILT.md)
#
# Two ways to run it:
#   * Clone of an existing server: give the old server's ssh address when asked. The database,
#     model-logins key, errors key, site deploy key, site media and (optionally) the TLS certificates
#     are copied from it. Connect to this machine with `ssh -A` so it can use your ssh key to reach
#     the old one.
#   * New, empty instance: leave the old server empty. A deploy key is made and added to GitHub with
#     gh, and you can add a model login at the end.
#
# Payments: at the end it asks for the Paddle API key and sets the server up from that Paddle
# account (paddle-sync.py, docs/PADDLE-SETUP.md); Enter skips it.
#
# Safe to run again: each step skips what is already in place, and nothing that exists is overwritten
# without asking. If DNS does not point here yet, it stops before nginx's HTTPS sites; run it again
# once DNS has moved. Your answers are kept in ~/.tinker-install.env (no secrets in it).

set -euo pipefail

cd "$(dirname "$0")"
CHECKOUT="$(pwd)"
ANSWERS="$HOME/.tinker-install.env"
REPO_SITE="tinker-click/tinker-click-site"
GITHUB_ED25519="SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU"
DATA=/var/lib/tenkts
SITE=/srv/tinker/site
MEDIA=/srv/tinker/media
OPT=/opt/tinker-subscribe

step() { printf '\n\033[1m==> %s\033[0m\n' "$*"; }
note() { printf '    %s\n' "$*"; }
warn() { printf '\033[33m!!  %s\033[0m\n' "$*" >&2; }
die()  { printf '\033[31mxx  %s\033[0m\n' "$*" >&2; exit 1; }
yes_no() { # yes_no "question" [default y|n]
  local a d="${2:-n}" hint="[y/N]"; [ "$d" = y ] && hint="[Y/n]"
  read -r -p "$1 $hint " a; a="${a:-$d}"; [[ "$a" =~ ^[Yy] ]]
}
ask_val() { # ask_val VAR "question" default
  local a
  read -r -p "$2 [${3:-none}]: " a
  printf -v "$1" '%s' "${a:-$3}"
}
old() { ssh -o BatchMode=yes -o ConnectTimeout=10 "$OLD_HOST" "$@"; }
as_tenkts() { sudo -u tenkts env TENKTS_SERVER_DATA="$DATA" "$@"; }

# ---------------------------------------------------------------------------
step "Checks"
[ "$(id -u)" -ne 0 ] || die "Run this as your normal user, not root (it uses sudo where needed)."
[ -f server/deploy/tenkts-server.service ] || die "Run this from the ten-thousand-tokens-per-second checkout or an unpacked server bundle."
# A server bundle (server/deploy/make-bundle.sh) carries the binaries, built elsewhere, in bin/.
if [ -x bin/tenkts-server ] && [ -f BUILD-INFO ]; then
  PREBUILT=1
  . ./BUILD-INFO
  sha256sum --quiet -c SHA256SUMS || die "The bundle's files do not match SHA256SUMS: upload it again."
  needs=(nginx certbot git sqlite3 python3 ufw fail2ban-client curl openssl)
  prep_hint="run ./prep.sh first"
else
  PREBUILT=""
  [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
  needs=(cargo nginx certbot git sqlite3 python3 ufw fail2ban-client curl openssl)
  prep_hint="run server-prep.sh first"
fi
for c in "${needs[@]}"; do
  command -v "$c" >/dev/null || die "$c is missing: $prep_hint."
done
# The tenkts-server version this run installs.
if [ -n "$PREBUILT" ]; then new_ver="$VERSION ($(printf '%.12s' "$COMMIT"))"; else new_ver="$(git rev-parse --short HEAD)"; fi
sudo true   # not `sudo -v`: 26.04's sudo-rs asks for a password there even with NOPASSWD
command -v rsync >/dev/null || sudo apt-get install -y rsync

# ---------------------------------------------------------------------------
step "Settings"
if [ -f "$ANSWERS" ]; then
  . "$ANSWERS"
  note "Using the answers in $ANSWERS (delete it to be asked again):"
  sed 's/^/      /' "$ANSWERS"
else
  echo "Press Enter to keep the value shown in brackets. A question with no value is asked until it is answered."
  until [ -n "${OLD_HOST:-}" ]; do ask_val OLD_HOST "ssh address of the server to clone, like ubuntu@203.0.113.10 (\"-\" for a new, empty instance)" ""; done
  ask_val API_DOMAIN   "Main API hostname" "app.tinker.click"
  ask_val API_DOMAIN_OLD "Second API hostname (\"-\" for none)" "tenkts.gepsoft.com"
  ask_val SITE_DOMAIN  "Website hostname (www. is added)" "tinker.click"
  until [ -n "${ACME_EMAIL:-}" ]; do ask_val ACME_EMAIL "Let's Encrypt contact email" ""; done
  ask_val ALLOW        "Who may sign up (TENKTS_SERVER_ALLOW: *, emails, @domain)" "*"
  echo "    With sign-up open (*), administrator or power-user lets anyone on the internet use the"
  echo "    Tools menu (import, export), and administrator also the Model menu and system prompts."
  ask_val DEFAULT_ROLE "Role of new accounts (administrator, power-user, verified-user, user, guest)" "user"
  [ "$API_DOMAIN_OLD" = "-" ] && API_DOMAIN_OLD=""
  [ "$OLD_HOST" = "-" ] && OLD_HOST=""
  cat > "$ANSWERS" <<EOF
OLD_HOST='$OLD_HOST'
API_DOMAIN='$API_DOMAIN'
API_DOMAIN_OLD='$API_DOMAIN_OLD'
SITE_DOMAIN='$SITE_DOMAIN'
ACME_EMAIL='$ACME_EMAIL'
ALLOW='$ALLOW'
DEFAULT_ROLE='$DEFAULT_ROLE'
EOF
  chmod 600 "$ANSWERS"
fi
case "$DEFAULT_ROLE" in administrator|power-user|verified-user|user|guest) ;; *) die "Unknown role: $DEFAULT_ROLE";; esac

if [ -n "$OLD_HOST" ]; then
  old 'sudo -n true' 2>/dev/null || die "Cannot reach $OLD_HOST with ssh and sudo. Reconnect to this machine with 'ssh -A' (your key must open $OLD_HOST) and run again."
  note "Cloning from $OLD_HOST ($(old hostname))."
  if [ -n "$PREBUILT" ]; then
    old_ver="$(old 'tenkts-server --version' 2>/dev/null | awk '{print $2}' || true)"
    if [ -n "$old_ver" ] && [ "$(printf '%s\n%s\n' "$old_ver" "$VERSION" | sort -V | head -n1)" != "$old_ver" ]; then
      warn "The old server runs $old_ver, newer than this bundle's $VERSION: its database may be too new for it."
      yes_no "Continue anyway?" n || exit 1
    fi
  else
    old_rev="$(old 'git -C ~/ten-thousand-tokens-per-second rev-parse --short HEAD' 2>/dev/null || true)"
    if [ -n "$old_rev" ] && [ "$old_rev" != "$new_ver" ]; then
      warn "This checkout is at $new_ver, the old server's at $old_rev. The binaries are built from this one."
      yes_no "Continue anyway?" y || exit 1
    fi
  fi
else
  note "New, empty instance."
fi

# ---------------------------------------------------------------------------
step "Service accounts and folders"
id tenkts     >/dev/null 2>&1 || sudo useradd --system --home "$DATA" --shell /usr/sbin/nologin tenkts
id tinkersite >/dev/null 2>&1 || sudo useradd --system --home /var/lib/tinkersite --shell /usr/sbin/nologin tinkersite
id tinkerphp  >/dev/null 2>&1 || sudo useradd --system --no-create-home --home /nonexistent --shell /usr/sbin/nologin tinkerphp
sudo install -d -o tenkts     -g tenkts     -m 750 "$DATA"
sudo install -d -o root       -g tenkts     -m 750 /etc/tenkts
sudo install -d -o tenkts     -g tenkts     -m 700 /var/backups/tenkts
sudo install -d -o tinkersite -g tinkersite -m 750 /var/lib/tinkersite
sudo install -d -o tinkersite -g tinkersite -m 700 /var/lib/tinkersite/.ssh
sudo install -d -o tinkersite -g tinkersite -m 755 /srv/tinker
sudo install -d -o "$USER"    -g "$USER"    -m 755 "$MEDIA" "$MEDIA/downloads" "$MEDIA/videos"
sudo install -d -o root       -g root       -m 755 /var/www/acme "$OPT"
note "tenkts, tinkersite, tinkerphp and their folders are in place."

# ---------------------------------------------------------------------------
if [ -n "$PREBUILT" ]; then
  step "Installing tenkts-server, tinker-cli, tinker-tui and tinker-site-tui $new_ver, built on $BUILT_ON"
  bin_dir=bin
else
  step "Building tenkts-server, tinker-cli, tinker-tui and tinker-site-tui ($new_ver)"
  cargo build --release -p tenkts-server -p tinker-tui -p tinker-site-tui
  bin_dir=target/release
fi
if [ -f /usr/local/bin/tenkts-server ]; then
  sudo cp -p /usr/local/bin/tenkts-server /usr/local/bin/tenkts-server.previous
fi
sudo install -m 755 "$bin_dir/tenkts-server" /usr/local/bin/tenkts-server
sudo install -m 755 "$bin_dir/tinker-cli"    /usr/local/bin/tinker-cli
sudo install -m 755 "$bin_dir/tinker-tui"    /usr/local/bin/tinker-tui
sudo install -m 755 "$bin_dir/tinker-site-tui" /usr/local/bin/tinker-site-tui
note "$(tenkts-server --version)"
# From a bundle, the launchers go in ~/tinker-server (a checkout has them at its root already).
if [ -n "$PREBUILT" ] && [ -d run ]; then
  for f in run/*.sh; do install -D -m 755 "$f" "$HOME/tinker-server/${f#run/}"; done
  note "run-tui.sh, run-tui-admin.sh and run-site-tui.sh in ~/tinker-server."
fi

# ---------------------------------------------------------------------------
step "/etc/tenkts/server.env"
if sudo test -f /etc/tenkts/server.env; then
  note "Exists; left as it is. Edit it by hand to change it."
  # Older installs did not write it, and the server's default is https://tinker.click: on any
  # other site, published pages would link to production.
  if ! sudo grep -q '^TENKTS_SERVER_SITE_URL=' /etc/tenkts/server.env; then
    printf 'TENKTS_SERVER_SITE_URL=https://%s\n' "$SITE_DOMAIN" | sudo tee -a /etc/tenkts/server.env >/dev/null
    note "TENKTS_SERVER_SITE_URL=https://$SITE_DOMAIN added."
  fi
else
  errors_line=""
  if [ -n "$OLD_HOST" ]; then
    errors_line="$(old "sudo -n grep '^TENKTS_SERVER_ERRORS_KEY=' /etc/tenkts/server.env | tail -n1" || true)"
    [ -n "$errors_line" ] && note "TENKTS_SERVER_ERRORS_KEY copied from $OLD_HOST."
  fi
  if [ -z "$errors_line" ]; then
    errors_line="TENKTS_SERVER_ERRORS_KEY=$(openssl rand -hex 32)"
    note "TENKTS_SERVER_ERRORS_KEY generated."
  fi
  {
    printf 'TENKTS_SERVER_PUBLIC_URL=https://%s\n' "$API_DOMAIN"
    printf 'TENKTS_SERVER_SITE_URL=https://%s\n' "$SITE_DOMAIN"
    printf 'TENKTS_SERVER_ALLOW=%s\n' "$ALLOW"
    printf 'TENKTS_SERVER_DEFAULT_ROLE=%s\n' "$DEFAULT_ROLE"
    printf '%s\n' "$errors_line"
  } | sudo tee /etc/tenkts/server.env >/dev/null
  unset errors_line
  sudo chown root:tenkts /etc/tenkts/server.env
  sudo chmod 640 /etc/tenkts/server.env
  note "Written (TENKTS_SERVER_ALLOW=$ALLOW, TENKTS_SERVER_DEFAULT_ROLE=$DEFAULT_ROLE)."
fi

# ---------------------------------------------------------------------------
step "tenkts-server service"
sudo install -m 644 server/deploy/tenkts-server.service /etc/systemd/system/tenkts-server.service
sudo install -d /etc/systemd/system/tenkts-server.service.d
sudo tee /etc/systemd/system/tenkts-server.service.d/hardening.conf >/dev/null <<'EOF'
[Service]
CapabilityBoundingSet=
AmbientCapabilities=
UMask=0077
ProtectKernelModules=true
ProtectKernelLogs=true
ProtectClock=true
ProtectHostname=true
ProtectProc=invisible
ProcSubset=pid
LockPersonality=true
MemoryDenyWriteExecute=true
RestrictNamespaces=true
RestrictRealtime=true
RestrictSUIDSGID=true
RemoveIPC=true
SystemCallArchitectures=native
SystemCallFilter=@system-service
SystemCallFilter=~@privileged @resources
PrivateUsers=true
EOF
sudo systemctl daemon-reload
sudo systemctl enable tenkts-server >/dev/null 2>&1

# ---------------------------------------------------------------------------
if [ -n "$OLD_HOST" ]; then
  step "Data from $OLD_HOST"
  if ! sudo test -f "$DATA/model-logins.key"; then
    old 'sudo -n cat /var/lib/tenkts/model-logins.key' | sudo -u tenkts sh -c 'umask 077; cat > "$1"' _ "$DATA/model-logins.key"
    note "model-logins.key copied."
  else
    note "model-logins.key exists; kept."
  fi

  copy_db=1
  if sudo test -f "$DATA/tinker.sqlite"; then
    warn "$DATA/tinker.sqlite already exists here."
    yes_no "Replace it with a fresh copy of $OLD_HOST's database?" n || copy_db=""
  fi
  if [ -n "$copy_db" ]; then
    note "The old server keeps running and taking changes; for the final cut-over, stop it first"
    note "(sudo systemctl stop tenkts-server there) and run this step again."
    sudo systemctl stop tenkts-server 2>/dev/null || true
    tmp="$DATA/tinker.sqlite.incoming"
    old "sudo -n -u tenkts sqlite3 /var/lib/tenkts/tinker.sqlite \".backup '/var/lib/tenkts/migrate.sqlite'\" \
         && sudo -n cat /var/lib/tenkts/migrate.sqlite; rc=\$?; sudo -n rm -f /var/lib/tenkts/migrate.sqlite; exit \$rc" \
      | sudo -u tenkts sh -c 'umask 022; cat > "$1"' _ "$tmp"
    [ "$(sudo -u tenkts sqlite3 "$tmp" 'PRAGMA integrity_check;')" = ok ] || { sudo rm -f "$tmp"; die "The copied database failed its integrity check."; }
    sudo rm -f "$DATA/tinker.sqlite-wal" "$DATA/tinker.sqlite-shm"
    sudo -u tenkts mv -f "$tmp" "$DATA/tinker.sqlite"
    note "tinker.sqlite copied ($(sudo du -h "$DATA/tinker.sqlite" | cut -f1), integrity ok)."
  fi
fi

# ---------------------------------------------------------------------------
# gun-node/README.md, "Install". Before tenkts-server starts, so that it starts with GUN set.
step "GUN super node (tinker-gun)"
GUN_OPT=/opt/tinker-gun
GUN_DATA=/var/lib/tinker-gun
GUN_CONTROL_PORT=8766
command -v node >/dev/null || die "node is missing: $prep_hint."
if [ -n "$PREBUILT" ]; then
  gun_src="$CHECKOUT/gun"
  [ -f "$gun_src/gun-node/src/main.js" ] || die "The bundle has no gun/ folder: make it again with make-bundle.sh."
else
  # From a checkout: lay it out as the bundle does, with npm installing the modules.
  command -v npm >/dev/null || die "npm is missing (sudo apt install npm): it installs gun-node's modules."
  gun_src="$(mktemp -d)"
  trap 'rm -rf "$gun_src"' EXIT
  mkdir -p "$gun_src/gun-node/src" "$gun_src/gun-node/deploy" "$gun_src/ui/js/data"
  cp gun-node/package.json gun-node/package-lock.json "$gun_src/gun-node/"
  cp gun-node/src/*.js "$gun_src/gun-node/src/"
  cp gun-node/deploy/tinker-gun.service gun-node/deploy/tinker-gun-compact.service gun-node/deploy/tinker-gun-compact.timer "$gun_src/gun-node/deploy/"
  cp ui/js/data/shared-rules.js ui/js/data/gun-host.js "$gun_src/ui/js/data/"
  printf '{ "type": "module" }\n' > "$gun_src/ui/js/data/package.json"
  (cd "$gun_src/gun-node" && npm ci --omit=dev --ignore-scripts --no-audit --no-fund --loglevel=error)
fi
id tinkergun >/dev/null 2>&1 || sudo useradd --system --home "$GUN_DATA" --shell /usr/sbin/nologin tinkergun
sudo install -d -o tinkergun -g tinkergun -m 750 "$GUN_DATA"
sudo install -d -o root      -g root      -m 755 "$GUN_OPT"
sudo rsync -a --delete --chown=root:root --chmod=D755,F644 "$gun_src/" "$GUN_OPT/"
note "Code in $GUN_OPT (Node $(node --version))."

if ! sudo test -f /etc/tinker-gun.env; then
  if [ -n "$OLD_HOST" ] && old 'sudo -n test -f /etc/tinker-gun.env' 2>/dev/null; then
    old 'sudo -n cat /etc/tinker-gun.env' | sudo tee /etc/tinker-gun.env >/dev/null
    note "/etc/tinker-gun.env copied from $OLD_HOST."
  else
    sudo tee /etc/tinker-gun.env >/dev/null <<EOF
TINKER_GUN_DIR=$GUN_DATA
TINKER_GUN_PORT=8765
TINKER_GUN_CONTROL_PORT=$GUN_CONTROL_PORT
# The same value is tenkts-server's TENKTS_GUN_CONTROL_TOKEN (/etc/tenkts/server.env).
TINKER_GUN_CONTROL_TOKEN=$(openssl rand -hex 32)
# Records per owner, all their apps together, in MB (0: no limit).
TINKER_GUN_QUOTA_MB=50
EOF
    note "/etc/tinker-gun.env written, with a new control token."
  fi
  sudo chown root:tinkergun /etc/tinker-gun.env
  sudo chmod 640 /etc/tinker-gun.env
else
  note "/etc/tinker-gun.env exists; kept."
fi
gun_token="$(sudo sed -n 's/^TINKER_GUN_CONTROL_TOKEN=//p' /etc/tinker-gun.env | tail -n1)"
GUN_CONTROL_PORT="$(sudo sed -n 's/^TINKER_GUN_CONTROL_PORT=//p' /etc/tinker-gun.env | tail -n1)"
GUN_CONTROL_PORT="${GUN_CONTROL_PORT:-8766}"
[ -n "$gun_token" ] && [ "$gun_token" != change-me ] || die "Set TINKER_GUN_CONTROL_TOKEN in /etc/tinker-gun.env (openssl rand -hex 32)."

# Clone: the old node's store (pins, arbiter key, records) comes too.
if [ -n "$OLD_HOST" ] && old 'sudo -n test -d /var/lib/tinker-gun' 2>/dev/null; then
  copy_gun=1
  if sudo test -n "$(sudo ls -A "$GUN_DATA")"; then
    yes_no "Replace $GUN_DATA with a fresh copy of $OLD_HOST's super node store?" n || copy_gun=""
  fi
  if [ -n "$copy_gun" ]; then
    sudo systemctl stop tinker-gun 2>/dev/null || true
    sudo find "$GUN_DATA" -mindepth 1 -delete
    old 'sudo -n tar -C /var/lib/tinker-gun -cf - .' | sudo tar -C "$GUN_DATA" -xf -
    sudo chown -R tinkergun:tinkergun "$GUN_DATA"
    note "Store copied from $OLD_HOST ($(sudo du -sh "$GUN_DATA" | cut -f1))."
  fi
fi

for u in tinker-gun.service tinker-gun-compact.service tinker-gun-compact.timer; do
  sudo install -m 644 "$GUN_OPT/gun-node/deploy/$u" "/etc/systemd/system/$u"
done
sudo systemctl daemon-reload
sudo systemctl enable tinker-gun tinker-gun-compact.timer >/dev/null 2>&1
sudo systemctl restart tinker-gun
sudo systemctl start tinker-gun-compact.timer
gun_health() { printf 'Authorization: Bearer %s\n' "$gun_token" | curl -fsS -H @- "http://127.0.0.1:$GUN_CONTROL_PORT/health"; }
health=""
for _ in $(seq 1 15); do health="$(gun_health 2>/dev/null)" && break; sleep 1; done
[ -n "$health" ] || { sudo journalctl -u tinker-gun -n 20 --no-pager >&2; die "tinker-gun did not answer on 127.0.0.1:$GUN_CONTROL_PORT."; }
note "Running: $health"

# tenkts-server talks to it. The first start with these settings moves any shared page data the
# server kept itself onto GUN and deletes the old rows, so the database is copied first.
if ! sudo grep -q '^TENKTS_GUN_RELAY=' /etc/tenkts/server.env; then
  if sudo test -f "$DATA/tinker.sqlite"; then
    sudo systemctl stop tenkts-server 2>/dev/null || true
    before="/var/backups/tenkts/before-gun-$(date -u +%Y%m%d-%H%M%S).sqlite"
    sudo -u tenkts sqlite3 "$DATA/tinker.sqlite" ".backup '$before'"
    [ "$(sudo -u tenkts sqlite3 "$before" 'PRAGMA integrity_check;')" = ok ] || die "The backup before GUN failed its integrity check."
    note "Database copied to $before before moving shared data onto GUN."
  fi
  printf 'TENKTS_GUN_RELAY=wss://%s/gun\nTENKTS_GUN_CONTROL=http://127.0.0.1:%s\nTENKTS_GUN_CONTROL_TOKEN=%s\n' \
    "$SITE_DOMAIN" "$GUN_CONTROL_PORT" "$gun_token" | sudo tee -a /etc/tenkts/server.env >/dev/null
  note "TENKTS_GUN_* added to /etc/tenkts/server.env (relay wss://$SITE_DOMAIN/gun)."
elif [ "$(sudo sed -n 's/^TENKTS_GUN_CONTROL_TOKEN=//p' /etc/tenkts/server.env | tail -n1)" != "$gun_token" ]; then
  warn "TENKTS_GUN_CONTROL_TOKEN in /etc/tenkts/server.env differs from /etc/tinker-gun.env: tenkts-server cannot reach the super node."
fi
unset gun_token

step "Starting tenkts-server"
sudo systemctl restart tenkts-server
health=""
for _ in $(seq 1 15); do
  health="$(curl -fsS http://127.0.0.1:8787/v1/health 2>/dev/null)" && break
  sleep 1
done
[ -n "$health" ] || { sudo journalctl -u tenkts-server -n 20 --no-pager >&2; die "tenkts-server did not answer on 127.0.0.1:8787."; }
note "$health"

# ---------------------------------------------------------------------------
step "Site deploy key"
key=/var/lib/tinkersite/.ssh/id_ed25519
if sudo test -f "$key"; then
  note "Exists; kept."
elif [ -n "$OLD_HOST" ]; then
  old 'sudo -n tar -C /var/lib/tinkersite/.ssh -cf - id_ed25519 id_ed25519.pub' | sudo tar -C /var/lib/tinkersite/.ssh -xf -
  sudo chown tinkersite:tinkersite "$key" "$key.pub"
  sudo chmod 600 "$key"; sudo chmod 644 "$key.pub"
  note "Copied from $OLD_HOST (the same read-only key on GitHub serves both servers)."
else
  sudo -u tinkersite ssh-keygen -q -t ed25519 -N '' -C "tinker-deploy@$(hostname)" -f "$key"
  echo "    A new deploy key was made. It must be added to github.com/$REPO_SITE (read-only)."
  if command -v gh >/dev/null && gh auth status >/dev/null 2>&1 && yes_no "Add it now with gh?" y; then
    sudo cat "$key.pub" | gh repo deploy-key add - --repo "$REPO_SITE" --title "tinker-deploy@$(hostname)"
  else
    echo
    sudo cat "$key.pub"
    echo
    echo "    Add this key, read-only, at https://github.com/$REPO_SITE/settings/keys"
    echo "    (or from your own machine, in another terminal:"
    echo "     ssh $USER@$(hostname -I | awk '{print $1}') sudo cat $key.pub | gh repo deploy-key add - --repo $REPO_SITE --title tinker-deploy@$(hostname))"
    read -r -p "    Then press Enter. "
  fi
fi
if ! sudo -u tinkersite ssh-keygen -F github.com -f /var/lib/tinkersite/.ssh/known_hosts >/dev/null 2>&1; then
  scan="$(ssh-keyscan -t ed25519 github.com 2>/dev/null)"
  [ "$(printf '%s\n' "$scan" | ssh-keygen -lf - | awk '{print $2}')" = "$GITHUB_ED25519" ] \
    || die "github.com's host key does not match GitHub's published fingerprint."
  printf '%s\n' "$scan" | sudo -u tinkersite tee -a /var/lib/tinkersite/.ssh/known_hosts >/dev/null
  note "github.com host key checked and trusted."
fi

step "Site checkout in $SITE"
if sudo test -d "$SITE/.git"; then
  note "Exists; tinker-deploy keeps it up to date."
else
  sudo -u tinkersite git clone --depth 1 --branch main "git@github.com:$REPO_SITE.git" "$SITE"
fi
# Published pages read their shared data from GUN only with the site release that has it.
sudo test -f "$SITE/public/_tinker/gun-visitor.js" \
  || warn "$SITE has no public/_tinker/gun-visitor.js: published pages cannot reach their shared data on GUN until the site release that serves it is on main (gun-node/README.md, step 5)."

step "Site auto-deploy (tinker-deploy)"
sudo install -m 755 "$SITE/deploy/tinker-deploy"           /usr/local/bin/tinker-deploy
sudo install -m 755 "$SITE/deploy/tinker-install-services" /usr/local/bin/tinker-install-services
sudo install -m 644 "$SITE/deploy/tinker-deploy.service"   /etc/systemd/system/tinker-deploy.service
sudo install -m 644 "$SITE/deploy/tinker-deploy.timer"     /etc/systemd/system/tinker-deploy.timer
sudo install -d /etc/systemd/system/tinker-deploy.service.d
sudo install -m 644 "$SITE/deploy/tinker-deploy-install.conf" /etc/systemd/system/tinker-deploy.service.d/install.conf
# tinker-install-services (run after each pull) try-restarts these two; on a first install they
# must exist already, or the restart of a unit that is "not found" fails the whole deploy.
sudo install -m 644 "$SITE/service/tinker-subscribe.service" /etc/systemd/system/tinker-subscribe.service
sudo install -m 644 "$SITE/service/tinker-pages.service"     /etc/systemd/system/tinker-pages.service
sudo systemctl daemon-reload
sudo systemctl start tinker-deploy.service
[ -f "$OPT/pages_service.py" ] && [ -f "$OPT/subscribe_service.py" ] || die "tinker-deploy did not install the services in $OPT (journalctl -u tinker-deploy)."
note "Pulled; services copied to $OPT."

# ---------------------------------------------------------------------------
step "tinker-subscribe and tinker-pages"
sudo install -m 644 "$SITE/service/tinker-subscribe.service" /etc/systemd/system/tinker-subscribe.service
sudo install -m 644 "$SITE/service/tinker-pages.service"     /etc/systemd/system/tinker-pages.service
if ! sudo test -f /etc/tinker-subscribe.env; then
  if [ -n "$OLD_HOST" ]; then
    old 'sudo -n cat /etc/tinker-subscribe.env' | sudo tee /etc/tinker-subscribe.env >/dev/null
  else
    sudo tee /etc/tinker-subscribe.env >/dev/null <<'EOF'
# Your Mautic's address, and the number and short name of the form signups go to.
# Until these are set, a signup fails with a line in the journal.
MAUTIC_URL=
MAUTIC_FORM_ID=0
MAUTIC_FORM_NAME=
MAUTIC_EMAIL_FIELD=email
RATE_LIMIT_PER_HOUR=10
TRUST_PROXY_HEADERS=1
EOF
    note "No mailing list is set yet. Fill in MAUTIC_URL, MAUTIC_FORM_ID and MAUTIC_FORM_NAME in /etc/tinker-subscribe.env, then: sudo systemctl restart tinker-subscribe"
  fi
  sudo chown root:tinkerphp /etc/tinker-subscribe.env; sudo chmod 640 /etc/tinker-subscribe.env
fi
if ! sudo test -f /etc/tinker-pages.env; then
  if [ -n "$OLD_HOST" ]; then
    old 'sudo -n cat /etc/tinker-pages.env' | sudo tee /etc/tinker-pages.env >/dev/null
  else
    sudo tee /etc/tinker-pages.env >/dev/null <<'EOF'
# Where the Tinker server (tenkts-server) lives; published apps are read from it.
TENKTS_API_URL=http://127.0.0.1:8787
# How long a fetched page is kept. An unpublished app can stay visible this long.
PAGE_CACHE_SECONDS=30
# Shown as "Report" under every published app (a mailto link). Leave empty to hide it.
REPORT_EMAIL=
TRUST_PROXY_HEADERS=1
PAGES_PORT=8792
EOF
  fi
  sudo chown root:root /etc/tinker-pages.env; sudo chmod 644 /etc/tinker-pages.env
fi
sudo systemctl daemon-reload
sudo systemctl enable tinker-subscribe tinker-pages >/dev/null 2>&1
sudo systemctl restart tinker-subscribe tinker-pages
sleep 2
systemctl is-active --quiet tinker-subscribe && systemctl is-active --quiet tinker-pages \
  || die "tinker-subscribe or tinker-pages did not start (journalctl -u tinker-pages -u tinker-subscribe)."
note "Both running (127.0.0.1:8791, 127.0.0.1:8792)."

# ---------------------------------------------------------------------------
step "Site media in $MEDIA"
if [ -n "$OLD_HOST" ]; then
  rsync -a --info=progress2 -e "ssh -o BatchMode=yes" "$OLD_HOST:$MEDIA/" "$MEDIA/"
  note "Synced from $OLD_HOST ($(du -sh "$MEDIA" | cut -f1))."
else
  note "Nothing to copy. Upload installers to $MEDIA/downloads and videos to $MEDIA/videos."
fi

# ---------------------------------------------------------------------------
step "Backups (nightly at 03:15 UTC)"
sudo install -m 755 server/deploy/tenkts-backup.sh /usr/local/sbin/tenkts-backup
sudo tee /etc/systemd/system/tenkts-backup.service >/dev/null <<'EOF'
[Unit]
Description=TenKts database backup
[Service]
Type=oneshot
User=tenkts
Group=tenkts
ExecStart=/usr/local/sbin/tenkts-backup
ProtectSystem=strict
ProtectHome=true
PrivateTmp=true
NoNewPrivileges=true
ReadWritePaths=/var/backups/tenkts /var/lib/tenkts
EOF
sudo tee /etc/systemd/system/tenkts-backup.timer >/dev/null <<'EOF'
[Unit]
Description=Nightly TenKts backup
[Timer]
OnCalendar=*-*-* 03:15:00
Persistent=true
RandomizedDelaySec=10m
[Install]
WantedBy=timers.target
EOF
sudo systemctl daemon-reload
sudo systemctl enable --now tenkts-backup.timer >/dev/null 2>&1
if sudo test -f "$DATA/tinker.sqlite"; then
  sudo systemctl start tenkts-backup.service && note "First backup made in /var/backups/tenkts/$(date -u +%F)/."
else
  note "No database yet; the first backup runs tonight."
fi

# ---------------------------------------------------------------------------
step "Firewall, fail2ban, automatic updates"
sudo ufw default deny incoming >/dev/null
sudo ufw default allow outgoing >/dev/null
for p in 22 80 443; do sudo ufw allow "$p/tcp" >/dev/null; done
sudo ufw --force enable >/dev/null
note "ufw: deny incoming except 22, 80, 443."
sudo tee /etc/fail2ban/jail.d/local.conf >/dev/null <<'EOF'
[DEFAULT]
bantime = 1h
findtime = 10m
maxretry = 5
[sshd]
enabled = true
backend = systemd
[nginx-http-auth]
enabled = true
[nginx-botsearch]
enabled = true
EOF
sudo systemctl enable fail2ban >/dev/null 2>&1
sudo systemctl restart fail2ban
note "fail2ban: sshd, nginx-http-auth, nginx-botsearch."
printf 'APT::Periodic::Update-Package-Lists "1";\nAPT::Periodic::Unattended-Upgrade "1";\n' \
  | sudo tee /etc/apt/apt.conf.d/20auto-upgrades >/dev/null
sudo systemctl enable --now unattended-upgrades sysstat >/dev/null 2>&1 || true
note "unattended-upgrades and sysstat on."

# ---------------------------------------------------------------------------
step "nginx: base config"
sudo rm -f /etc/nginx/sites-enabled/default
# Older Ubuntus ship "# server_tokens off;", 26.04 "server_tokens build;": either becomes off.
sudo sed -i -E 's/^(\s*)#?\s*server_tokens\s+[a-z]+;.*$/\1server_tokens off;/' /etc/nginx/nginx.conf
grep -q '^\s*server_tokens off;' /etc/nginx/nginx.conf || warn "Could not turn server_tokens off in nginx.conf; do it by hand."
sudo tee /etc/nginx/conf.d/00-hardening.conf >/dev/null <<'EOF'
limit_req_zone $binary_remote_addr zone=tk_auth:10m rate=10r/m;
# The app asks every 1.5 s whether the browser sign-in is done; each ask carries a secret
# key, so it needs no stricter limit than that pace.
limit_req_zone $binary_remote_addr zone=tk_poll:10m rate=2r/s;
limit_req_zone $binary_remote_addr zone=tk_api:10m rate=30r/s;
limit_conn_zone $binary_remote_addr zone=tk_conn:10m;
limit_req_zone $binary_remote_addr zone=tk_pages:10m rate=10r/s;
# Shared page data: reading is polled every few seconds; sending is rarer and stricter.
limit_req_zone $binary_remote_addr zone=tk_shared:10m rate=5r/s;
# Requests that are not POST have an empty key, which limit_req does not count.
map $request_method $tk_shared_send_key { POST $binary_remote_addr; default ""; }
limit_req_zone $tk_shared_send_key zone=tk_shared_send:10m rate=20r/m;
# The GUN super node's relay (wss://<site>/gun, gun-node/deploy/nginx-gun.conf).
limit_req_zone $binary_remote_addr zone=gun:10m rate=20r/s;
limit_req_status 429;
# The server's own pages (sign-in, confirming an address, a new password) send a policy
# that lets their inline style through; two policies would both apply, so the strict
# default goes only on answers that carry none.
map $upstream_http_content_security_policy $tk_api_csp {
    "" "default-src 'none'; frame-ancestors 'none'";
    default "";
}
EOF
sudo tee /etc/nginx/snippets/tenkts-proxy.conf >/dev/null <<'EOF'
proxy_pass http://127.0.0.1:8787;
proxy_http_version 1.1;
proxy_set_header Host $host;
proxy_set_header X-Real-IP $remote_addr;
proxy_set_header X-Forwarded-For $remote_addr;
proxy_set_header X-Forwarded-Proto https;
proxy_read_timeout 120s;
EOF
sudo install -d /etc/letsencrypt/renewal-hooks/deploy
printf '#!/bin/sh\nsystemctl reload nginx\n' | sudo tee /etc/letsencrypt/renewal-hooks/deploy/reload-nginx >/dev/null
sudo chmod 755 /etc/letsencrypt/renewal-hooks/deploy/reload-nginx

# ---------------------------------------------------------------------------
step "TLS certificates"
# cert name -> the names it covers
declare -A CERTS=( ["$API_DOMAIN"]="$API_DOMAIN" ["$SITE_DOMAIN"]="$SITE_DOMAIN www.$SITE_DOMAIN" )
[ -n "$API_DOMAIN_OLD" ] && CERTS["$API_DOMAIN_OLD"]="$API_DOMAIN_OLD"

missing=()
for c in "${!CERTS[@]}"; do sudo test -f "/etc/letsencrypt/live/$c/fullchain.pem" || missing+=("$c"); done

my_ips=" $(hostname -I) "
points_here() { local ip; ip="$(getent ahostsv4 "$1" | awk 'NR==1{print $1}')"; [ -n "$ip" ] && [[ "$my_ips" == *" $ip "* ]]; }

if [ ${#missing[@]} -gt 0 ] && [ -n "$OLD_HOST" ]; then
  not_here=()
  for c in "${missing[@]}"; do for n in ${CERTS[$c]}; do points_here "$n" || not_here+=("$n"); done; done
  if [ ${#not_here[@]} -gt 0 ]; then
    echo "    DNS does not point here yet for: ${not_here[*]}"
    echo "    Copying $OLD_HOST's certificates lets HTTPS work now (test with curl --resolve)."
    if yes_no "Copy /etc/letsencrypt from $OLD_HOST?" y; then
      old 'sudo -n tar -C /etc -czf - letsencrypt' | sudo tar -C /etc -xzf -
      note "Copied. Once DNS points here, renewals continue on this server."
      missing=()
      for c in "${!CERTS[@]}"; do sudo test -f "/etc/letsencrypt/live/$c/fullchain.pem" || missing+=("$c"); done
    fi
  fi
fi

if [ ${#missing[@]} -gt 0 ]; then
  # Port 80 must answer ACME challenges: the real default server does, otherwise a bootstrap one.
  if [ ! -e /etc/nginx/sites-enabled/tenkts ]; then
    sudo tee /etc/nginx/sites-available/acme-bootstrap >/dev/null <<'EOF'
server {
    listen 80 default_server; listen [::]:80 default_server;
    server_name _;
    location /.well-known/acme-challenge/ { root /var/www/acme; }
    location / { return 404; }
}
EOF
    sudo ln -sf /etc/nginx/sites-available/acme-bootstrap /etc/nginx/sites-enabled/acme-bootstrap
  fi
  sudo nginx -t -q && sudo systemctl reload nginx
  failed=()
  for c in "${missing[@]}"; do
    args=(); ok=1
    for n in ${CERTS[$c]}; do
      args+=(-d "$n")
      points_here "$n" || { warn "$n does not resolve to this machine ($(hostname -I | xargs))."; ok=""; }
    done
    if [ -z "$ok" ]; then failed+=("$c"); continue; fi
    sudo certbot certonly --webroot -w /var/www/acme --key-type ecdsa --cert-name "$c" \
      --email "$ACME_EMAIL" --agree-tos --no-eff-email --non-interactive "${args[@]}" || failed+=("$c")
  done
  if [ ${#failed[@]} -gt 0 ]; then
    echo
    warn "No certificate yet for: ${failed[*]}"
    echo "    Everything else is installed. Point the DNS A records of those names at this machine"
    echo "    (the provider's firewall must also allow ports 80 and 443), then run ./server-install.sh again."
    exit 2
  fi
  sudo rm -f /etc/nginx/sites-enabled/acme-bootstrap /etc/nginx/sites-available/acme-bootstrap
fi
note "Certificates: ${!CERTS[*]}"

# ---------------------------------------------------------------------------
step "nginx: sites"
# The files are written with @API_DOMAIN@ etc. and filled in afterwards, since nginx itself uses $names.
fill() { sed -e "s/@API_DOMAIN@/$API_DOMAIN/g" -e "s/@API_DOMAIN_OLD@/$API_DOMAIN_OLD/g" -e "s/@SITE_DOMAIN@/$SITE_DOMAIN/g"; }

api_block() { # api_block <hostname> <with OCSP stapling: 1 or empty>
  cat <<'EOF' | sed "s/@HOST@/$1/g"
server {
    listen 443 ssl; listen [::]:443 ssl;
    http2 on;
    server_name @HOST@;

    ssl_certificate     /etc/letsencrypt/live/@HOST@/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/@HOST@/privkey.pem;
    ssl_protocols TLSv1.2 TLSv1.3;
    ssl_prefer_server_ciphers off;
    ssl_session_cache shared:SSL:10m;
    ssl_session_timeout 1d;
    ssl_session_tickets off;
@STAPLING@
    add_header Strict-Transport-Security "max-age=63072000; includeSubDomains" always;
    add_header X-Content-Type-Options nosniff always;
    add_header X-Frame-Options DENY always;
    add_header Referrer-Policy no-referrer always;
    add_header Content-Security-Policy $tk_api_csp always;

    client_max_body_size 64m;
    client_body_timeout 30s; client_header_timeout 15s; send_timeout 60s;
    limit_conn tk_conn 40;

    location ~ ^/v1/auth/(register|password|start|confirm) {
        limit_req zone=tk_auth burst=10 nodelay;
        include /etc/nginx/snippets/tenkts-proxy.conf;
    }
    location = /v1/auth/poll {
        limit_req zone=tk_poll burst=10 nodelay;
        include /etc/nginx/snippets/tenkts-proxy.conf;
    }
    location /v1/ {
        limit_req zone=tk_api burst=60 nodelay;
        include /etc/nginx/snippets/tenkts-proxy.conf;
    }
    # The billing pages: /billing (buy credit, change plan, the Paddle portal) and /pay,
    # the Paddle default payment link (docs/PADDLE-SETUP.md).
    location ~ ^/(billing|pay)(/|$) {
        limit_req zone=tk_api burst=60 nodelay;
        include /etc/nginx/snippets/tenkts-proxy.conf;
    }
    location / { return 404; }
}
EOF
}
stapling() { # replaces the @STAPLING@ line
  if [ -n "$1" ]; then
    sed 's/^@STAPLING@$/    ssl_stapling on; ssl_stapling_verify on;\n    resolver 1.1.1.1 9.9.9.9 valid=300s;\n/'
  else
    sed 's/^@STAPLING@$//'
  fi
}

# tenkts: the default servers (unknown names on 80 go to the API host; on 443 the handshake is
# refused), then the second API hostname, as on production.
{
  cat <<'EOF' | fill
server {
    listen 80 default_server; listen [::]:80 default_server;
    server_name _;
    location /.well-known/acme-challenge/ { root /var/www/acme; }
    location / { return 301 https://@API_DOMAIN@$request_uri; }
}
# Unknown hostnames / bare IP on 443: refuse the TLS handshake
server {
    listen 443 ssl default_server; listen [::]:443 ssl default_server;
    ssl_reject_handshake on;
}
EOF
  # No OCSP stapling (Let's Encrypt ended OCSP in 2025): "stapling 1" would only warn.
  if [ -n "$API_DOMAIN_OLD" ]; then api_block "$API_DOMAIN_OLD" | stapling ""; fi
} | sudo tee /etc/nginx/sites-available/tenkts >/dev/null

# tenkts-tinker: the main API hostname.
{
  cat <<'EOF' | fill
server {
    listen 80; listen [::]:80;
    server_name @API_DOMAIN@;
    location /.well-known/acme-challenge/ { root /var/www/acme; }
    location / { return 301 https://@API_DOMAIN@$request_uri; }
}
EOF
  api_block "$API_DOMAIN" | stapling ""
} | sudo tee /etc/nginx/sites-available/tenkts-tinker >/dev/null

# tinker-site: the website, published apps and shared page data.
cat <<'EOF' | fill | sudo tee /etc/nginx/sites-available/tinker-site >/dev/null
server {
    listen 80; listen [::]:80;
    server_name @SITE_DOMAIN@ www.@SITE_DOMAIN@;
    location /.well-known/acme-challenge/ { root /var/www/acme; }
    location / { return 301 https://@SITE_DOMAIN@$request_uri; }
}
server {
    listen 443 ssl; listen [::]:443 ssl;
    http2 on;
    server_name @SITE_DOMAIN@ www.@SITE_DOMAIN@;
    access_log /var/log/nginx/@SITE_DOMAIN@.access.log;

    ssl_certificate     /etc/letsencrypt/live/@SITE_DOMAIN@/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/@SITE_DOMAIN@/privkey.pem;
    ssl_protocols TLSv1.2 TLSv1.3;
    ssl_prefer_server_ciphers off;
    ssl_session_cache shared:SSL:10m;
    ssl_session_timeout 1d;
    ssl_session_tickets off;
    # No OCSP stapling: Let's Encrypt ended OCSP in 2025, its certificates have no responder.

    add_header Strict-Transport-Security "max-age=63072000; includeSubDomains" always;
    add_header X-Content-Type-Options nosniff always;
    add_header X-Frame-Options DENY always;
    add_header Referrer-Policy strict-origin-when-cross-origin always;
    add_header Content-Security-Policy "default-src 'self'; img-src 'self' data:; style-src 'self'; script-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'self'" always;

    if ($host = www.@SITE_DOMAIN@) { return 301 https://@SITE_DOMAIN@$request_uri; }

    root /srv/tinker/site/public;
    index index.html;
    autoindex off;
    client_max_body_size 16k;
    client_body_timeout 30s; client_header_timeout 15s; send_timeout 60s;
    limit_conn tk_conn 40;
    limit_req zone=tk_api burst=60 nodelay;

    # signup endpoint (Python service, tinker-subscribe)
    location = /subscribe.php {
        limit_except POST { deny all; }
        limit_req zone=tk_auth burst=5 nodelay;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header Accept $http_accept;
        proxy_pass http://127.0.0.1:8791;
        proxy_read_timeout 25s;
    }
    location ~* \.php$ { return 404; }
    location ~ /\. { deny all; }          # also covers .htaccess

    # Big files, uploaded by hand (not from git). A plain prefix location, so the
    # .php and dotfile rules above still win for anything under /media/.
    location /media/ {
        alias /srv/tinker/media/;
        autoindex off;
        limit_except GET HEAD { deny all; }
    }

    # The installers, at the short address the site links to.
    location /downloads/ {
        alias /srv/tinker/media/downloads/;
        autoindex off;
        limit_except GET HEAD { deny all; }
    }

    # The videos, same way.
    location /videos/ {
        alias /srv/tinker/media/videos/;
        autoindex off;
        limit_except GET HEAD { deny all; }
    }

    # The folder used to be called secret.
    location ~ ^/media/secret/(.*)$ { return 301 /videos/$1; }

    location / {
        limit_except GET HEAD { deny all; }
        try_files $uri $uri/ =404;
    }

    # Published apps: <site>/<handle>/<name> (and /raw, the app itself).
    # Real files win: try_files only falls through to the service when no file matches.
    location ~ "^/[a-z0-9-]{3,30}/[A-Za-z0-9_-]{1,60}(/raw)?/?$" {
        try_files $uri @pages;
    }

    location @pages {
        limit_except GET HEAD { deny all; }
        limit_req zone=tk_pages burst=30 nodelay;
        # Any add_header here stops the server-level X-Frame-Options/CSP being
        # inherited; those would block the app's iframe and its inline runtime.
        add_header Strict-Transport-Security "max-age=63072000; includeSubDomains" always;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_pass http://127.0.0.1:8792;
        proxy_read_timeout 15s;
    }

    # A page's pictures, by the SHA-256 of their bytes: the service passes on the ones the page
    # lists, from the Tinker server. A gallery asks for many at once, so the burst is larger.
    location ~ "^/[a-z0-9-]{3,30}/[A-Za-z0-9_-]{1,60}/~f/[0-9a-f]{64}$" {
        limit_except GET HEAD { deny all; }
        limit_req zone=tk_pages burst=100 nodelay;
        add_header Strict-Transport-Security "max-age=63072000; includeSubDomains" always;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_pass http://127.0.0.1:8792;
        proxy_read_timeout 30s;
    }

    # A page's shared data (bookings, answers): GET reads, POST sends. Never cached.
    location ~ "^/[a-z0-9-]{3,30}/[A-Za-z0-9_-]{1,60}/shared/?$" {
        limit_except GET HEAD POST { deny all; }
        limit_req zone=tk_shared burst=20 nodelay;
        limit_req zone=tk_shared_send burst=10 nodelay;
        client_max_body_size 16k;
        add_header Strict-Transport-Security "max-age=63072000; includeSubDomains" always;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_pass http://127.0.0.1:8792;
        proxy_read_timeout 15s;
    }

    # The GUN super node's relay (a websocket). Its control API (127.0.0.1:8766) is never proxied.
    location = /gun {
        limit_req zone=gun burst=40 nodelay;
        proxy_pass http://127.0.0.1:8765/gun;
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_set_header Host $host;
        proxy_read_timeout 3600s;
        client_max_body_size 256k;
    }

    # The wrapper's script and style; no cookies, cache them.
    location /_tinker/ {
        add_header Strict-Transport-Security "max-age=63072000; includeSubDomains" always;
        add_header Cache-Control "public, max-age=3600";
        add_header X-Content-Type-Options nosniff;
    }
}
EOF

for s in tenkts tenkts-tinker tinker-site; do sudo ln -sf "/etc/nginx/sites-available/$s" "/etc/nginx/sites-enabled/$s"; done
sudo nginx -t -q || die "nginx -t failed; see the message above."
sudo systemctl enable nginx >/dev/null 2>&1
sudo systemctl reload nginx
note "tenkts, tenkts-tinker and tinker-site enabled."

# ---------------------------------------------------------------------------
step "Timers"
sudo systemctl enable --now tinker-deploy.timer certbot.timer >/dev/null 2>&1
note "tinker-deploy (every 2 min), tenkts-backup (nightly), certbot (twice daily)."

if [ -n "$OLD_HOST" ]; then
  step "Admin helpers in your home folder"
  for f in collect_logs.sh log_checking_instructions.txt; do
    if [ ! -e "$HOME/$f" ] && old "test -f ~/$f"; then
      scp -q -o BatchMode=yes "$OLD_HOST:~/$f" "$HOME/$f" && note "$f copied."
    fi
  done
fi

# ---------------------------------------------------------------------------
if [ -z "$OLD_HOST" ]; then
  step "Model login"
  if [ "$(as_tenkts tinker-cli model-logins list 2>/dev/null | python3 -c 'import json,sys; print(json.load(sys.stdin)["count"])' 2>/dev/null || echo 0)" = 0 ]; then
    if yes_no "Add the model login people will use (production: opencode-go, muse-spark-1.3-contributor)?" y; then
      ask_val ML_PROVIDER "Provider (anthropic, openai, opencode-go, mistral, openrouter, local, custom)" "opencode-go"
      ask_val ML_MODEL    "Model id" "muse-spark-1.3-contributor"
      ask_val ML_NAME     "Name of the login" "$ML_PROVIDER"
      read -r -s -p "API key (not shown): " ml_key; echo
      printf '%s' "$ml_key" | as_tenkts tinker-cli model-logins add "$ML_NAME" --provider "$ML_PROVIDER" --model "$ML_MODEL" --api-key - >/dev/null
      unset ml_key
      note "Added: $ML_NAME ($ML_PROVIDER, $ML_MODEL), the default."
    fi
  else
    note "A model login exists."
  fi
fi

# ---------------------------------------------------------------------------
# docs/PADDLE-SETUP.md: paddle-sync.py reads the Paddle account (catalog, webhook destination and
# its secret, client-side token, payment link) and saves it all here; it asks only for the API key.
step "Payments (Paddle)"
PADDLE_SYNC="$CHECKOUT/paddle-sync.py"
[ -f "$PADDLE_SYNC" ] || PADDLE_SYNC="$CHECKOUT/server/deploy/paddle-sync.py"
payments_ready() { as_tenkts tinker-cli --data "$DATA" billing paddle --json 2>/dev/null | python3 -c 'import json,sys; sys.exit(0 if json.load(sys.stdin)["ready"] else 1)'; }
if payments_ready; then
  note "Paddle is set up. To read the catalog from Paddle again: $PADDLE_SYNC"
elif [ "${PADDLE:-}" = skip ]; then
  note "Skipped (PADDLE=skip in $ANSWERS). Later: $PADDLE_SYNC"
else
  note "The Paddle account's API key (pdl_sdbx_apikey_... for the sandbox), or Enter to skip."
  note "Its permissions and the rest of the setup: docs/PADDLE-SETUP.md, sections 4 to 6."
  read -r -s -p "    Paddle API key (not shown): " paddle_key; echo
  if [ -n "$paddle_key" ]; then
    sync_args=(--public-url "https://$API_DOMAIN" --user tenkts --cli /usr/local/bin/tinker-cli --data "$DATA" --test)
    [ "${PADDLE:-}" = yes ] && sync_args+=(--yes)
    PADDLE_API_KEY="$paddle_key" python3 "$PADDLE_SYNC" "${sync_args[@]}" \
      || warn "Paddle is not set up; fix the above and run $PADDLE_SYNC"
  else
    note "Skipped. Later: $PADDLE_SYNC"
  fi
  unset paddle_key
fi

# ---------------------------------------------------------------------------
step "Checks"
fails=0
check() { if eval "$2" >/dev/null 2>&1; then printf '    \033[32mok\033[0m   %s\n' "$1"; else printf '    \033[31mFAIL\033[0m %s\n' "$1"; fails=$((fails+1)); fi; }
r() { echo "--resolve $1:443:127.0.0.1"; }   # test this machine even before DNS moves
check "services active"          "systemctl is-active tenkts-server tinker-pages tinker-subscribe tinker-gun nginx fail2ban"
check "timers enabled"           "systemctl is-enabled tinker-deploy.timer tenkts-backup.timer certbot.timer tinker-gun-compact.timer"
check "no failed units"          "[ -z \"\$(systemctl --failed --no-legend)\" ]"
check "app ports local only"     "! sudo ss -tlnH | awk '{print \$4}' | grep -E ':(8787|8791|8792|8765|8766)\$' | grep -v '^127.0.0.1:'"
check "tenkts-server reaches GUN" "curl -fsS http://127.0.0.1:8787/v1/health | grep -q '\"gun_arbiter\":\"'"
# GUN holds a plain GET on /gun open: a timeout (000) means nginx reached the relay.
gun_proxied() {
  local c
  c="$(curl -s --max-time 5 -o /dev/null -w '%{http_code}' $(r "$SITE_DOMAIN") "https://$SITE_DOMAIN/gun")"
  case "$c" in 502|503|504|404) return 1 ;; *) return 0 ;; esac
}
check "wss://$SITE_DOMAIN/gun proxied" gun_proxied
check "nginx -t"                 "sudo nginx -t -q"
check "https://$API_DOMAIN/v1/health" "curl -fsS $(r "$API_DOMAIN") https://$API_DOMAIN/v1/health"
[ -n "$API_DOMAIN_OLD" ] && check "https://$API_DOMAIN_OLD/v1/health" "curl -fsS $(r "$API_DOMAIN_OLD") https://$API_DOMAIN_OLD/v1/health"
check "https://$SITE_DOMAIN/"    "curl -fsS -o /dev/null $(r "$SITE_DOMAIN") https://$SITE_DOMAIN/"
check "www redirects to apex"    "curl -sI $(r "www.$SITE_DOMAIN") https://www.$SITE_DOMAIN/ | grep -qi '^location: https://$SITE_DOMAIN/'"
check "bare IP refused on 443"   "! curl -sk --max-time 5 https://127.0.0.1/"
check "database in WAL mode"     "[ \"\$(sudo -u tenkts sqlite3 -readonly $DATA/tinker.sqlite 'PRAGMA journal_mode;')\" = wal ]"
check "ufw active"               "sudo ufw status | grep -q 'Status: active'"
payments_ready && check "https://$API_DOMAIN/pay (payments)" "curl -fsS -o /dev/null $(r "$API_DOMAIN") https://$API_DOMAIN/pay"

echo
if [ "$fails" -gt 0 ]; then
  warn "$fails check(s) failed. Fix them and run ./server-install.sh again (it is safe to re-run)."
  exit 1
fi
echo "Installed. Notes:"
if [ -n "$PREBUILT" ]; then
  note "Logs: journalctl -u tenkts-server -f. Update later from the build machine: server/deploy/push.sh update $USER@$(hostname -I | awk '{print $1}')"
else
  note "Logs: journalctl -u tenkts-server -f. Update later with server/deploy/update.sh."
fi
if [ -n "$OLD_HOST" ]; then
  note "Cut-over: stop tenkts-server on $OLD_HOST, run this script again to take a last copy of the"
  note "database (answer y to replace it), then point the DNS records at $(hostname -I | awk '{print $1}')."
else
  note "The first account registered becomes an administrator: register yours now."
  note "Point the app at it: [storage] mode = \"api\", api_url = \"https://$API_DOMAIN\" in config.toml."
fi
note "Backups stay on this disk; copy /var/backups/tenkts and $DATA/model-logins.key elsewhere too."
