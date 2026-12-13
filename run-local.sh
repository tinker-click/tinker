#!/usr/bin/env bash
# Start TenKts with the library in the local SQLite file.
#   ./run-local.sh            debug build   (target/debug/tinkerclick)
#   ./run-local.sh release    release build (target/release/tinkerclick)
# Build first with rebuild.sh if the executable is missing.

cd "$(dirname "$0")" || exit 1

PROFILE=debug
[ "$(printf '%s' "$1" | tr '[:upper:]' '[:lower:]')" = "release" ] && PROFILE=release

if [ ! -x "target/$PROFILE/tinkerclick" ]; then
  echo "target/$PROFILE/tinkerclick not found. Run ./rebuild.sh $PROFILE first."
  exit 1
fi

nohup "target/$PROFILE/tinkerclick" --host-local >/dev/null 2>&1 &
exit 0
