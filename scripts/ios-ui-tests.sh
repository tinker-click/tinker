#!/usr/bin/env bash
# Run the iOS UI tests against a fresh local server and the stand-in model.
#
#   scripts/ios-ui-tests.sh [simulator name or id] [-only-testing:TinkerUITests/StageTests …]
#
# Builds tenkts-server, starts it on an empty data folder with two test
# accounts allowed, starts ios/TestSupport/stand_in_model.py, seeds the
# accounts (ios/TestSupport/seed.py), runs the TinkerUITests on the
# simulator (the first available iPad when none is named), and stops
# everything again. Used by .github/workflows/ios.yml.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="$(mktemp -d)"
SERVER_PORT=8787
MODEL_PORT=8799
TESTER=tester@example.test
SHARER=sharer@example.test
TESTER_PW="tester-$(uuidgen)"
SHARER_PW="sharer-$(uuidgen)"

DEVICE="${1:-}"
shift || true
if [ -z "$DEVICE" ]; then
  DEVICE="$(xcrun simctl list devices available -j | python3 -c '
import json, sys
d = json.load(sys.stdin)["devices"]
# An iPad: its layout covers the most (windows, the rail, layouts), and long runs on
# an iPhone simulator can trip a test-framework crash (see ios/README.md).
ids = [x["udid"] for r, xs in d.items() if "iOS" in r for x in xs if x["name"].startswith("iPad Pro")]
print(ids[-1] if ids else "")')"
fi
[ -n "$DEVICE" ] || { echo "no iPad Pro simulator available" >&2; exit 1; }
case "$DEVICE" in
  *-*-*-*-*) DEST="platform=iOS Simulator,id=$DEVICE" ;;
  *) DEST="platform=iOS Simulator,name=$DEVICE" ;;
esac

PIDS=()
cleanup() {
  for p in "${PIDS[@]}"; do kill "$p" 2>/dev/null || true; done
  rm -rf "$WORK"
}
trap cleanup EXIT

cargo build -p tenkts-server --manifest-path "$ROOT/Cargo.toml"
SERVER="$ROOT/target/debug/tenkts-server"

export TENKTS_SERVER_DATA="$WORK/data"
# newcomer@: AccountTests creates that account.
export TENKTS_SERVER_ALLOW="$TESTER,$SHARER,newcomer@example.test"
export TENKTS_SERVER_BIND="127.0.0.1:$SERVER_PORT"
export TENKTS_NO_ERROR_REPORTS=1
"$SERVER" > "$WORK/server.log" 2>&1 &
PIDS+=($!)
python3 -I "$ROOT/ios/TestSupport/stand_in_model.py" "$MODEL_PORT" > "$WORK/model.log" 2>&1 &
PIDS+=($!)

for _ in $(seq 1 60); do
  curl -fs "http://127.0.0.1:$SERVER_PORT/v1/health" > /dev/null && break
  sleep 1
done

SEED=("http://127.0.0.1:$SERVER_PORT" "$TESTER" "$TESTER_PW" "$SHARER" "$SHARER_PW")
python3 -I "$ROOT/ios/TestSupport/seed.py" accounts "${SEED[@]}"
"$SERVER" role "$TESTER" administrator
"$SERVER" role "$SHARER" power-user
python3 -I "$ROOT/ios/TestSupport/seed.py" apps "${SEED[@]}"

# Signed ad hoc ("-"), which needs no developer team: an app built without
# signing cannot use the keychain, so it would forget its session.
TEST_RUNNER_TINKER_EMAIL="$TESTER" TEST_RUNNER_TINKER_PASSWORD="$TESTER_PW" \
TEST_RUNNER_TINKER_SERVER="http://127.0.0.1:$SERVER_PORT" \
TEST_RUNNER_TINKER_MODEL_URL="http://127.0.0.1:$MODEL_PORT/v1" \
  xcodebuild test -project "$ROOT/ios/Tinker.xcodeproj" -scheme Tinker \
  -destination "$DEST" "${@:--only-testing:TinkerUITests}" \
  CODE_SIGN_IDENTITY=- CODE_SIGN_STYLE=Manual DEVELOPMENT_TEAM= PROVISIONING_PROFILE_SPECIFIER=
