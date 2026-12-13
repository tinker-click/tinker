#!/usr/bin/env bash
# Tinker in a browser: `tenkts-server` serving the desktop host page (`ui/`), with the
# agent loop running in the server (`server/src/web/`). Everyone signs in for themselves,
# and creating an account needs an invite code (`tinker-cli invites new`). Still for
# internal use: no approvals, and generated apps share the server's origin. Never put this
# on a public address. See `docs/WEB-DESIGN.md`.
#
# The model is always a Tinker node's, never a provider key of its own:
# TENKTS_WEB_NODE_TOKEN is a session token for an account on TENKTS_WEB_NODE
# (https://app.tinker.click by default), and the node meters and charges every call.
#
#   TENKTS_WEB_NODE_TOKEN=tk_… ./run-web.sh          http://localhost:8799
#
# With no account on a node, `tools/web_stub_node.py` stands in for one.
set -euo pipefail
cd "$(dirname "$0")"

export TENKTS_WEB=1
# Its own data folder, so this never touches a real library.
export TENKTS_SERVER_DATA="${TENKTS_SERVER_DATA:-./web-demo-data}"
# An invite code admits an account whatever this says, so it only has to be loose enough
# for the addresses you want to let in without one.
export TENKTS_SERVER_ALLOW="${TENKTS_SERVER_ALLOW:-*}"
export TENKTS_SERVER_BIND="${TENKTS_SERVER_BIND:-127.0.0.1:8799}"

if [ -z "${TENKTS_WEB_NODE_TOKEN:-}" ]; then
  echo "run-web.sh: TENKTS_WEB_NODE_TOKEN is not set, so there is no model and no app" >&2
  echo "            can be built. Saved apps still open. Sign in to ${TENKTS_WEB_NODE:-https://app.tinker.click}" >&2
  echo "            in Tinker and use that session's token, or run tools/web_stub_node.py" >&2
  echo "            and point TENKTS_WEB_NODE at it." >&2
fi

mkdir -p "$TENKTS_SERVER_DATA"
exec cargo run -p tenkts-server --bin tenkts-server
