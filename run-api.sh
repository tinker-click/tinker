#!/usr/bin/env bash
# Start tinker with the library on the API server set in config.toml ([storage]).
#   ./run-api.sh            debug build   (target/debug/tinkerclick)
#   ./run-api.sh release    release build (target/release/tinkerclick)
# Build first with rebuild.sh if the executable is missing.

cd "$(dirname "$0")" || exit 1

PROFILE=debug
[ "$(printf '%s' "$1" | tr '[:upper:]' '[:lower:]')" = "release" ] && PROFILE=release

if [ ! -x "target/$PROFILE/tinkerclick" ]; then
  echo "target/$PROFILE/tinkerclick not found. Run ./rebuild.sh $PROFILE first."
  exit 1
fi

nohup "target/$PROFILE/tinkerclick" --host-api >/dev/null 2>&1 &
exit 0
