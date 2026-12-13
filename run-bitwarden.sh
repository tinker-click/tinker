#!/usr/bin/env bash
# Start TenKts with its secrets from Bitwarden instead of the OS keychain.
#   ./run-bitwarden.sh            debug build   (target/debug/tenkts)
#   ./run-bitwarden.sh release    release build (target/release/tenkts)
#
# The env file (tenkts.env, or TENKTS_ENV=<file>; see tenkts.env.example)
# names each secret as bw:ITEM. sage-secret resolves them into TenKts'
# environment only: nothing is written to disk or shown. TENKTS_NO_KEYCHAIN=1
# keeps TenKts away from the keychain altogether, so it never asks for it.
# Build first with rebuild.sh if the executable is missing.

cd "$(dirname "$0")" || exit 1

PROFILE=debug
[ "$(printf '%s' "$1" | tr '[:upper:]' '[:lower:]')" = "release" ] && PROFILE=release
ENV_FILE="${TENKTS_ENV:-tenkts.env}"

if [ ! -x "target/$PROFILE/tenkts" ]; then
  echo "target/$PROFILE/tenkts not found. Run ./rebuild.sh $PROFILE first."
  exit 1
fi
if ! command -v sage-secret >/dev/null 2>&1; then
  echo "sage-secret was not found on PATH. Install it (brew install sage-secret) and run 'sage-secret setup' once."
  exit 1
fi
if [ ! -f "$ENV_FILE" ]; then
  echo "$ENV_FILE not found. Copy tenkts.env.example to tenkts.env and name your Bitwarden items in it."
  exit 1
fi

exec sage-secret run --env "$ENV_FILE" -- env TENKTS_NO_KEYCHAIN=1 "target/$PROFILE/tenkts"
