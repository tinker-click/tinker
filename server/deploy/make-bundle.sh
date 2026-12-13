#!/usr/bin/env bash
# Build the server on THIS machine and pack it into a bundle for a server that does not compile:
#
#   server/deploy/make-bundle.sh                build, then pack dist/server/tinker-server-<version>-<commit>.tar.gz
#   server/deploy/make-bundle.sh --no-build     pack what is already in target/release
#
# The bundle holds the four binaries (tenkts-server, tinker-cli, tinker-tui, tinker-site-tui), the
# GUN super node (gun/: gun-node with its node_modules and the rules it imports), the files the
# installer needs (unit files, backup script), the scripts that run on the server (prep.sh,
# server-install.sh, update.sh, paddle-sync.py), the admin's launchers (run/: run-tui.sh, run-tui-admin.sh,
# run-site-tui.sh, which the installer puts in ~/tinker-server), BUILD-INFO and SHA256SUMS. Nothing else from the repo is needed
# there: the server's web assets are compiled into tenkts-server.
#
# The binaries link against this machine's glibc. Build on the same Ubuntu release as the server
# (or older): BUILD-INFO records the newest glibc symbol they need, and prep.sh / update.sh refuse
# to install on a server whose glibc is older.
#
# Usually run for you by server/deploy/push.sh; the path of the bundle is the last line printed.

set -euo pipefail

cd "$(dirname "$0")/../.."
ROOT="$(pwd)"
OUT="$ROOT/dist/server"
BINS=(tenkts-server tinker-cli tinker-tui tinker-site-tui)
# The admin's launchers, from the repo root; on the server they live in ~/tinker-server.
RUN_SCRIPTS=(run-tui.sh run-tui-admin.sh run-site-tui.sh)

build=1
for a in "$@"; do
  case "$a" in
    --no-build) build="" ;;
    -h|--help) sed -n '2,16p' "$0"; exit 0 ;;
    *) echo "unknown option: $a" >&2; exit 1 ;;
  esac
done

step() { printf '\n\033[1m==> %s\033[0m\n' "$*" >&2; }

[ "$(uname -s)" = Linux ] || { echo "Build the server bundle on Linux (the server runs Linux)." >&2; exit 1; }

commit="$(git rev-parse --short HEAD)"
dirty=""
if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
  dirty="-dirty"
  printf '\033[33m!!  The checkout has uncommitted changes; the bundle is marked %s.\033[0m\n' "$commit$dirty" >&2
fi

if [ -n "$build" ]; then
  step "Building ${BINS[*]} ($commit$dirty)"
  cargo build --release --locked -p tenkts-server -p tinker-tui -p tinker-site-tui >&2
fi
for b in "${BINS[@]}"; do
  [ -x "target/release/$b" ] || { echo "target/release/$b is missing: run without --no-build." >&2; exit 1; }
done

version="$(target/release/tenkts-server --version | awk '{print $2}')"
name="tinker-server-$version-$commit$dirty"
stage="$OUT/$name"

# The newest glibc symbol version any binary needs.
glibc_min=""
if command -v objdump >/dev/null; then
  glibc_min="$(for b in "${BINS[@]}"; do objdump -T "target/release/$b"; done \
    | grep -o 'GLIBC_[0-9][0-9.]*' | sed 's/GLIBC_//' | sort -Vu | tail -n1)"
else
  printf '\033[33m!!  objdump not found (apt install binutils); the glibc check on the server is skipped.\033[0m\n' >&2
fi

step "Packing $name"
rm -rf "$stage" "$OUT/$name.tar.gz"
install -d "$stage/bin" "$stage/server/deploy" "$stage/run"
for b in "${BINS[@]}"; do install -m 755 "target/release/$b" "$stage/bin/$b"; done
install -m 644 server/deploy/tenkts-server.service "$stage/server/deploy/"
install -m 755 server/deploy/tenkts-backup.sh      "$stage/server/deploy/"
install -m 755 server-install.sh                   "$stage/server-install.sh"
install -m 755 server/deploy/bundle-prep.sh        "$stage/prep.sh"
install -m 755 server/deploy/bundle-update.sh      "$stage/update.sh"
install -m 755 server/deploy/paddle-sync.py        "$stage/paddle-sync.py"
install -m 644 docs/SERVER-INSTALL-PREBUILT.md     "$stage/README.md"
for f in "${RUN_SCRIPTS[@]}"; do install -m 755 "$f" "$stage/run/$f"; done

# The GUN super node (gun-node/): plain JavaScript, laid out as /opt/tinker-gun wants it
# (gun-node/ beside ui/js/data/, whose rules it imports), with its production node_modules
# installed here so the server needs only the nodejs package.
step "Packing the GUN super node"
command -v npm >/dev/null || { echo "npm is missing: it installs gun-node's dependencies into the bundle." >&2; exit 1; }
gun="$stage/gun"
install -d "$gun/gun-node/src" "$gun/gun-node/deploy" "$gun/ui/js/data"
install -m 644 gun-node/package.json gun-node/package-lock.json "$gun/gun-node/"
install -m 644 gun-node/src/*.js "$gun/gun-node/src/"
install -m 644 gun-node/deploy/tinker-gun.service gun-node/deploy/tinker-gun-compact.service \
  gun-node/deploy/tinker-gun-compact.timer "$gun/gun-node/deploy/"
install -m 644 ui/js/data/shared-rules.js ui/js/data/gun-host.js "$gun/ui/js/data/"
# ui/ has no package.json; this one tells Node the two files are ES modules (no guessing).
printf '{ "type": "module" }\n' > "$gun/ui/js/data/package.json"
(cd "$gun/gun-node" && npm ci --omit=dev --ignore-scripts --no-audit --no-fund --loglevel=error) >&2
# It must load: every import resolves inside the bundle.
(cd "$gun/gun-node" && node --input-type=module -e 'await import("./src/node.js"); await import("./src/compact.js");') >&2 \
  || { echo "The bundled super node does not load." >&2; exit 1; }

cat > "$stage/BUILD-INFO" <<EOF
VERSION='$version'
COMMIT='$(git rev-parse HEAD)$dirty'
BUILT_AT='$(date -u +%FT%TZ)'
BUILT_ON='$(. /etc/os-release; echo "$PRETTY_NAME")'
ARCH='$(uname -m)'
GLIBC_MIN='$glibc_min'
RUSTC='$(rustc --version 2>/dev/null || true)'
GUN_NODE_MIN='$(sed -n 's/.*"node": *">=\([0-9.]*\)".*/\1/p' gun-node/package.json)'
EOF

(cd "$stage" && find . -type f ! -name SHA256SUMS -printf '%P\n' | sort | xargs sha256sum > SHA256SUMS)
tar -C "$OUT" --owner=0 --group=0 -czf "$OUT/$name.tar.gz" "$name"
rm -rf "$stage"

printf '    %s, %s, needs glibc >= %s\n' "$(du -h "$OUT/$name.tar.gz" | cut -f1)" "$(uname -m)" "${glibc_min:-?}" >&2
echo "$OUT/$name.tar.gz"
