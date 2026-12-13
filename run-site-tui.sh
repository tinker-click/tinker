#!/usr/bin/env bash
# Run tinker-site-tui, the screen for looking after https://tinker.click: the
# state of nginx, tinker-subscribe, tinker-pages and the pull timer, the errors,
# a bit of the visitors' log, and a key to pull from GitHub (p). ? inside shows
# the keys.
#   ./run-site-tui.sh
#
# It runs as yourself (an administrator with sudo rights). Reading the logs needs
# the adm group; the pull and the certificate check use "sudo -n". Without
# NOPASSWD rules sudo asks for your password once, here, and the TUI keeps it
# fresh while it is open.
#
# The site's hostname is read from its nginx config (stage.example.com on a
# stage server); TINKER_SITE_DOMAIN=<name> ./run-site-tui.sh overrides it.
# On a server installed from a bundle this script is in ~/tinker-server and runs
# the installed /usr/local/bin/tinker-site-tui.

cd "$(dirname "$0")" || exit 1

if ! command -v cargo >/dev/null 2>&1 && [ -f "$HOME/.cargo/env" ]; then
  . "$HOME/.cargo/env"
fi

BIN=""
for c in /usr/local/bin/tinker-site-tui target/release/tinker-site-tui; do
  [ -x "$c" ] && { BIN="$c"; break; }
done
if [ -z "$BIN" ]; then
  command -v cargo >/dev/null 2>&1 || { echo "tinker-site-tui is not installed: from the build machine, server/deploy/push.sh update <host> (in a checkout, install cargo)" >&2; exit 1; }
  cargo build --release -q -p tinker-site-tui || exit 1
  BIN=target/release/tinker-site-tui
fi

if [ "$(id -u)" -eq 0 ]; then
  echo "Run this as your own account, not root." >&2
  exit 1
fi
sudo -n true 2>/dev/null || sudo true || exit 1

exec "$BIN" "$@"
