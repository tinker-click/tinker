#!/bin/sh
# Copy GUN's browser files from gun-node's pinned install into ui/vendor/gun/, for the
# host pages (the desktop and, through the site repo, tinker.click). Run after changing
# the version in gun-node/package.json, then run gun-node's tests.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
src="$here/gun-node/node_modules/gun"
dst="$here/ui/vendor/gun"
[ -d "$src" ] || { echo "run 'npm ci' in gun-node first" >&2; exit 1; }
mkdir -p "$dst"
for f in gun.js sea.js lib/radix.js lib/radisk.js lib/store.js lib/rindexed.js LICENSE.md; do
  cp "$src/$f" "$dst/$(basename "$f")"
done
version=$(cd "$src" && node -p "require('./package.json').version")
printf 'gun %s, copied by scripts/vendor-gun.sh from gun-node/node_modules/gun\n' "$version" > "$dst/VERSION"
echo "ui/vendor/gun: gun $version"
# The data host as one classic script, for the mobile apps (their pages cannot load modules).
(cd "$here" && node scripts/bundle-data-host.mjs)
