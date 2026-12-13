#!/usr/bin/env bash
# Copy the widget runtime into the tinker.click site repo, so published apps run on the
# same runtime as in the desktop app. Usage: scripts/sync-site-runtime.sh [path to tinker.click.site]
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
site="${1:-$here/../tinker.click.site}"
mkdir -p "$site/service/runtime"
for f in widget_runtime.js widget_runtime.css widget_kit.js widget_kit.css openui_renderer.js; do
  cp "$here/src-tauri/src/$f" "$site/service/runtime/$f"
done
echo "runtime copied to $site/service/runtime"
