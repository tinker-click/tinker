#!/usr/bin/env bash
# Build, sign, notarize and staple a universal Tinker.click DMG.
#
#   scripts/build-dmg.sh
#
# Optional environment:
#   APPLE_SIGNING_IDENTITY  "Developer ID Application: Name (TEAMID)"; detected from the
#                           keychain when there is exactly one
#   NOTARY_PROFILE          notarytool keychain profile (default: OneHundredTks), created with
#                           xcrun notarytool store-credentials OneHundredTks --apple-id ... --team-id ...
set -euo pipefail
cd "$(dirname "$0")/.."

export NOTARY_PROFILE="${NOTARY_PROFILE:-OneHundredTks}"

if [[ -z "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  IDS="$(security find-identity -v -p codesigning | sed -n 's/.*"\(Developer ID Application:.*\)"/\1/p')"
  if [[ -z "$IDS" ]]; then
    echo "No 'Developer ID Application' certificate found in your keychain." >&2; exit 1
  elif [[ "$(echo "$IDS" | wc -l)" -gt 1 ]]; then
    echo "Several identities found; set APPLE_SIGNING_IDENTITY to one of:" >&2; echo "$IDS" >&2; exit 1
  fi
  export APPLE_SIGNING_IDENTITY="$IDS"
fi
if ! security find-identity -v -p codesigning | grep -qF "\"$APPLE_SIGNING_IDENTITY\""; then
  echo "Signing identity not found in your keychain: $APPLE_SIGNING_IDENTITY" >&2
  echo "Available:" >&2
  security find-identity -v -p codesigning >&2
  echo "Fix with: unset APPLE_SIGNING_IDENTITY (to auto-detect) or export the exact name above." >&2
  exit 1
fi
echo "Signing as: $APPLE_SIGNING_IDENTITY"
echo "Notary profile: $NOTARY_PROFILE"

xcrun notarytool history --keychain-profile "$NOTARY_PROFILE" >/dev/null 2>&1 || {
  echo "Notary profile '$NOTARY_PROFILE' not found or invalid. Create it with:" >&2
  echo "  xcrun notarytool store-credentials $NOTARY_PROFILE --apple-id <id> --team-id <team>" >&2
  exit 1
}

exec scripts/build-macos.sh dmg
