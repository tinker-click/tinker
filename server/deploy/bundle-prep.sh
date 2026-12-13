#!/usr/bin/env bash
# prep.sh (in the server bundle): get a brand new Ubuntu server ready for server-install.sh.
# Updates the system and installs the runtime packages only: no compiler, no Rust, no repo
# checkout (the binaries come built in this bundle). Then checks the binaries run here.
#
#   ./prep.sh
#
# Run it as your normal login user (e.g. ubuntu), from the unpacked bundle; it uses sudo.
# Asks nothing, and is safe to run again. server/deploy/push.sh runs it for you.

set -euo pipefail
cd "$(dirname "$0")"

step() { printf '\n\033[1m==> %s\033[0m\n' "$*"; }
warn() { printf '\033[33m!!  %s\033[0m\n' "$*" >&2; }
die()  { printf '\033[31mxx  %s\033[0m\n' "$*" >&2; exit 1; }

[ "$(id -u)" -ne 0 ] || die "Run this as your normal user, not root (it uses sudo where needed)."
grep -qi '^ID=ubuntu' /etc/os-release || die "This script is for Ubuntu."
[ -f BUILD-INFO ] && [ -x bin/tenkts-server ] || die "Run this from an unpacked server bundle (server/deploy/make-bundle.sh)."
. ./BUILD-INFO
# Not `sudo -v`: 26.04's sudo-rs asks for a password there even with NOPASSWD.
sudo true

step "System: $(. /etc/os-release; echo "$PRETTY_NAME"), $(uname -m), $(nproc) CPU, $(free -h | awk '/^Mem:/{print $2}') RAM"
case "$(. /etc/os-release; echo "$VERSION_ID")" in
  26.04) ;;
  *) warn "Made and tested for Ubuntu 26.04; this is $(. /etc/os-release; echo "$VERSION_ID")." ;;
esac

step "Bundle $VERSION (${COMMIT:0:12}), built $BUILT_AT on $BUILT_ON"
[ "$(uname -m)" = "$ARCH" ] || die "The bundle is for $ARCH, this machine is $(uname -m)."
here_glibc="$(getconf GNU_LIBC_VERSION | awk '{print $2}')"
if [ -n "$GLIBC_MIN" ] && [ "$(printf '%s\n%s\n' "$GLIBC_MIN" "$here_glibc" | sort -V | head -n1)" != "$GLIBC_MIN" ]; then
  die "The binaries need glibc $GLIBC_MIN, this machine has $here_glibc. Build on an older Ubuntu (or this one's release)."
fi
sha256sum --quiet -c SHA256SUMS || die "The bundle's files do not match SHA256SUMS: upload it again."
echo "glibc $here_glibc (needs ${GLIBC_MIN:-?}), checksums ok."

# ---------------------------------------------------------------------------
step "Updating the system"
# On first boot, cloud-init and unattended-upgrades may still be installing updates:
# wait for them instead of failing, and finish any half-configured packages first.
APT=(sudo DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=600
     -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold)
if command -v cloud-init >/dev/null; then
  echo "Waiting for cloud-init to finish..."
  sudo cloud-init status --wait >/dev/null || true
fi
while command -v fuser >/dev/null && sudo fuser /var/lib/dpkg/lock-frontend /var/lib/dpkg/lock >/dev/null 2>&1; do
  echo "Another package manager is running (probably unattended-upgrades); waiting..."
  sleep 10
done
sudo DEBIAN_FRONTEND=noninteractive dpkg --configure -a
"${APT[@]}" update
"${APT[@]}" -y full-upgrade

step "Installing packages"
# git: the site checkout (/srv/tinker/site). python3: tinker-pages and tinker-subscribe
# (standard library only). nodejs: the GUN super node (its modules come in the bundle; no npm).
# sqlite3: backups and checks. The rest: TLS, firewall, upkeep.
"${APT[@]}" install -y \
  nginx certbot fail2ban ufw sqlite3 git curl rsync openssl ca-certificates python3 nodejs \
  unattended-upgrades sysstat chrony psmisc
node_ver="$(node --version | sed 's/^v//')"
if [ -n "${GUN_NODE_MIN:-}" ] && [ "$(printf '%s\n%s\n' "$GUN_NODE_MIN" "$node_ver" | sort -V | head -n1)" != "$GUN_NODE_MIN" ]; then
  die "The super node needs Node $GUN_NODE_MIN or newer; this Ubuntu has $node_ver."
fi

# ---------------------------------------------------------------------------
step "Checking the binaries run here"
for b in tenkts-server tinker-cli tinker-tui; do
  missing="$(ldd "bin/$b" 2>&1 | grep -E 'not found|version .* not found' || true)"
  [ -z "$missing" ] || die "bin/$b cannot run here: $missing"
done
bin/tenkts-server --version
bin/tinker-cli --help >/dev/null 2>&1 || bin/tinker-cli help >/dev/null 2>&1 || warn "tinker-cli --help did not exit cleanly."
if [ -d gun/gun-node ]; then
  (cd gun/gun-node && node --input-type=module -e 'await import("./src/node.js")' >/dev/null) \
    || die "The bundled GUN super node does not load with Node $node_ver."
  echo "GUN super node loads with Node $node_ver."
fi

# ---------------------------------------------------------------------------
step "Done"
echo "Timezone: $(timedatectl show -p Timezone --value 2>/dev/null || echo '?')"
echo "nginx:    $(nginx -v 2>&1)"
echo "python:   $(python3 --version)"
echo "node:     $(node --version)"
echo "sqlite3:  $(sqlite3 --version | awk '{print $1}')"
if [ -f /var/run/reboot-required ]; then
  warn "The upgrade wants a reboot (new kernel). Reboot now or after server-install.sh: sudo reboot"
fi
echo
echo "Next: ./server-install.sh"
