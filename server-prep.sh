#!/usr/bin/env bash
# Prepare a brand new Ubuntu server for TenKts (see SERVER-SETUP.md, sections 3 to 5):
# install the packages, sign in to GitHub, and clone (or update) this repository.
#
#   bash server-prep.sh
#
# Run it as your normal login user (e.g. ubuntu), not root; it uses sudo where needed.
# Safe to run again: installed packages are skipped and an existing checkout is pulled.
# After it finishes, continue with SERVER-SETUP.md section 6.

set -euo pipefail

REPO_APP="tinker-click/tinker-click"
REPO_SITE="tinker-click/tinker-click-site"
DEST_APP="$HOME/tinker-click"
DEST_SITE="$HOME/tinker-click-site"
MIN_RUST="1.80"

step() { printf '\n\033[1m==> %s\033[0m\n' "$*"; }
ask()  { local a; read -r -p "$1 [y/N] " a; [[ "$a" =~ ^[Yy] ]]; }

if [ "$(id -u)" -eq 0 ]; then
  echo "Run this as your normal user, not root (it uses sudo where needed)." >&2
  exit 1
fi
if ! grep -qi ubuntu /etc/os-release; then
  echo "This script is for Ubuntu." >&2
  exit 1
fi
sudo true   # not `sudo -v`: 26.04's sudo-rs asks for a password there even with NOPASSWD

step "System: $(. /etc/os-release; echo "$PRETTY_NAME"), $(nproc) CPU, $(free -h | awk '/^Mem:/{print $2}') RAM"

# ---------------------------------------------------------------------------
# Small machines without swap can run out of memory, both during the upgrade
# (regenerating the initramfs) and in release builds of the server.
if ! swapon --show | grep -q . && [ "$(free -m | awk '/^Mem:/{print $2}')" -lt 6000 ]; then
  step "Swap"
  echo "This machine has no swap and under 6 GB of RAM; the upgrade or a release build may run out of memory."
  if ask "Create a 2 GB swap file at /swapfile?"; then
    sudo fallocate -l 2G /swapfile
    sudo chmod 600 /swapfile
    sudo mkswap /swapfile
    sudo swapon /swapfile
    grep -q '^/swapfile ' /etc/fstab || echo '/swapfile none swap sw 0 0' | sudo tee -a /etc/fstab >/dev/null
    free -h
  fi
fi

# ---------------------------------------------------------------------------
step "Updating the system"
# On first boot, cloud-init and unattended-upgrades may still be installing updates
# (or may have been cut off by a reboot): wait for the apt lock instead of failing,
# and finish any half-configured packages before upgrading.
APT=(sudo DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=600)
if command -v cloud-init >/dev/null; then
  echo "Waiting for cloud-init to finish..."
  sudo cloud-init status --wait >/dev/null || true
fi
while sudo fuser /var/lib/dpkg/lock-frontend /var/lib/dpkg/lock >/dev/null 2>&1; do
  echo "Another package manager is running (probably unattended-upgrades); waiting..."
  sleep 10
done
sudo DEBIAN_FRONTEND=noninteractive dpkg --configure -a
"${APT[@]}" update
"${APT[@]}" -y full-upgrade

step "Installing packages"
"${APT[@]}" install -y \
  build-essential pkg-config git curl cargo rustc nginx certbot python3-certbot-nginx \
  fail2ban ufw sqlite3 unattended-upgrades sysstat gh

# ---------------------------------------------------------------------------
# The distro Rust is enough on 26.04 (1.93); older releases may need rustup.
step "Checking Rust (needs $MIN_RUST or newer)"
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
rust_ver="$(rustc --version 2>/dev/null | awk '{print $2}')"
if [ -n "$rust_ver" ] && [ "$(printf '%s\n%s\n' "$MIN_RUST" "$rust_ver" | sort -V | head -n1)" = "$MIN_RUST" ]; then
  echo "rustc $rust_ver is fine."
else
  echo "rustc ${rust_ver:-missing} is too old; installing Rust with rustup."
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
  . "$HOME/.cargo/env"
  rustc --version
fi

# ---------------------------------------------------------------------------
step "GitHub sign-in"
if gh auth status >/dev/null 2>&1; then
  gh auth status
else
  echo "Choose GitHub.com, HTTPS, and 'Login with a web browser'."
  echo "gh shows a one-time code: open https://github.com/login/device on any computer and enter it."
  gh auth login --hostname github.com --git-protocol https
fi
# Let git use the gh login for https://github.com.
gh auth setup-git

if [ -z "$(git config --global user.name || true)" ]; then
  name="$(gh api user -q '.name // .login')"
  git config --global user.name "$name"
  echo "git user.name set to: $name"
fi
if [ -z "$(git config --global user.email || true)" ]; then
  read -r -p "Email for git commits (leave empty to skip): " email
  [ -n "$email" ] && git config --global user.email "$email"
fi

# ---------------------------------------------------------------------------
# clone_or_pull <owner/repo> <folder>
clone_or_pull() {
  if [ -d "$2/.git" ]; then
    echo "$2 exists; pulling."
    git -C "$2" pull --ff-only
  elif [ -e "$2" ]; then
    echo "$2 exists but is not a git checkout; leaving it alone." >&2
    return 1
  else
    git clone "https://github.com/$1.git" "$2"
  fi
  git -C "$2" log --oneline -1
}

step "Repository $REPO_APP -> $DEST_APP"
clone_or_pull "$REPO_APP" "$DEST_APP"

step "Site repository (optional)"
echo "Your own working copy of the site, at $DEST_SITE. The server's deployed copy in"
echo "/srv/tinker/site is set up separately (SERVER-SETUP.md section 9)."
if ask "Clone $REPO_SITE too?"; then
  clone_or_pull "$REPO_SITE" "$DEST_SITE"
fi

# ---------------------------------------------------------------------------
step "Done"
echo "rustc:  $(rustc --version)"
echo "nginx:  $(nginx -v 2>&1)"
echo "python: $(python3 --version)"
echo "Checkout: $DEST_APP"
echo
echo "Next: follow $DEST_APP/SERVER-SETUP.md from section 6 (service accounts and folders)."
