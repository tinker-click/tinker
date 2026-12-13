#!/usr/bin/env bash
# Build the iOS app and upload it to TestFlight in one step: raise the build number, then
# archive, sign and upload with scripts/upload-ios.sh (its header has the signing setup).
#
#   scripts/build-ios-testflight.sh             next build number (the project's + 1), then upload
#   scripts/build-ios-testflight.sh 15          build number 15, then upload
#   scripts/build-ios-testflight.sh --no-upload next build number, archive and export only
#
# The new build number is written to CURRENT_PROJECT_VERSION in the Xcode project and left
# there for you to commit; if the build or upload fails, the project goes back as it was.
set -euo pipefail

cd "$(dirname "$0")/.."
PROJECT=ios/Tinker.xcodeproj/project.pbxproj

ARGS=()
NEXT=""
for a in "$@"; do
  case "$a" in
    --no-upload) ARGS+=("$a") ;;
    ''|*[!0-9]*) echo "Usage: scripts/build-ios-testflight.sh [build-number] [--no-upload]" >&2; exit 2 ;;
    *) NEXT="$a" ;;
  esac
done

CURRENT="$(grep -m1 -oE 'CURRENT_PROJECT_VERSION = [0-9]+;' "$PROJECT" | grep -oE '[0-9]+')"
[[ -n "$CURRENT" ]] || { echo "No CURRENT_PROJECT_VERSION in $PROJECT." >&2; exit 1; }
NEXT="${NEXT:-$((CURRENT + 1))}"
(( NEXT > CURRENT )) || { echo "The build number must be higher than $CURRENT." >&2; exit 1; }
VERSION="$(grep -m1 -oE 'MARKETING_VERSION = [^;]+;' "$PROJECT" | sed -E 's/MARKETING_VERSION = (.*);/\1/')"

cp "$PROJECT" "$PROJECT.bak"
restore() { mv "$PROJECT.bak" "$PROJECT"; echo "Failed; the build number is back at $CURRENT." >&2; }
trap restore ERR

sed -i '' "s/CURRENT_PROJECT_VERSION = $CURRENT;/CURRENT_PROJECT_VERSION = $NEXT;/g" "$PROJECT"
echo "Tinker $VERSION: build $CURRENT -> $NEXT."

scripts/upload-ios.sh ${ARGS[@]+"${ARGS[@]}"}

trap - ERR
rm -f "$PROJECT.bak"
echo "Done. Commit the new build number: git commit -m \"iOS: build $NEXT\" $PROJECT"
