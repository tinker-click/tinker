#!/usr/bin/env bash
# Upload the Mac App Store build to App Store Connect, for TestFlight and review.
#
#   scripts/upload-macos.sh              the newest .pkg made by `scripts/build-macos.sh appstore`
#   scripts/upload-macos.sh path/to.pkg  that one
#
# Signs in with an App Store Connect API key, so no password is needed
# (docs/MACOS_APPSTORE.md, "Uploading"). In .env.macos (gitignored):
#   APPSTORE_API_KEY_ID      the key's ID, e.g. ABC123DEFG
#   APPSTORE_API_ISSUER      the issuer ID shown above the keys list
# and the key itself saved as ~/.appstoreconnect/private_keys/AuthKey_<KEY_ID>.p8
# (or set APPSTORE_API_KEY_PATH to where it is).
#
# Without a key, APPLE_ID + APPLE_PASSWORD (an app-specific password) work too.
set -euo pipefail

cd "$(dirname "$0")/.."
[[ "$(uname)" == "Darwin" ]] || { echo "This script must run on macOS." >&2; exit 1; }
[[ -f .env.macos ]] && { set -a; . ./.env.macos; set +a; }

PKG="${1:-}"
if [[ -z "$PKG" ]]; then
  PKG="$(ls -t target/universal-apple-darwin/release/bundle/Tinker.click_*_appstore.pkg 2>/dev/null | head -1 || true)"
  [[ -n "$PKG" ]] || { echo "No App Store package found. Run: scripts/build-macos.sh appstore" >&2; exit 1; }
fi
[[ -f "$PKG" ]] || { echo "No such file: $PKG" >&2; exit 1; }
pkgutil --check-signature "$PKG" | grep -q "3rd Party Mac Developer Installer\|Mac Installer Distribution" \
  || { echo "$PKG is not signed for the Mac App Store." >&2; exit 1; }

if [[ -n "${APPSTORE_API_KEY_ID:-}" ]]; then
  : "${APPSTORE_API_ISSUER:?Set APPSTORE_API_ISSUER to the issuer ID from App Store Connect > Users and Access > Integrations}"
  KEY="${APPSTORE_API_KEY_PATH:-}"
  if [[ -n "$KEY" ]]; then
    # altool looks for AuthKey_<ID>.p8 in a few folders; point it at this one.
    [[ -f "$KEY" ]] || { echo "No such file: $KEY" >&2; exit 1; }
    export API_PRIVATE_KEYS_DIR="$(cd "$(dirname "$KEY")" && pwd)"
  else
    KEY="$HOME/.appstoreconnect/private_keys/AuthKey_${APPSTORE_API_KEY_ID}.p8"
    [[ -f "$KEY" ]] || { echo "Put the key at $KEY (or set APPSTORE_API_KEY_PATH)." >&2; exit 1; }
  fi
  AUTH=(--apiKey "$APPSTORE_API_KEY_ID" --apiIssuer "$APPSTORE_API_ISSUER")
elif [[ -n "${APPLE_ID:-}" && -n "${APPLE_PASSWORD:-}" ]]; then
  AUTH=(--username "$APPLE_ID" --password "$APPLE_PASSWORD")
else
  echo "Set APPSTORE_API_KEY_ID + APPSTORE_API_ISSUER (or APPLE_ID + APPLE_PASSWORD) in .env.macos." >&2
  exit 1
fi

echo "Validating $PKG..."
xcrun altool --validate-app --type macos --file "$PKG" "${AUTH[@]}"
echo "Uploading..."
xcrun altool --upload-app --type macos --file "$PKG" "${AUTH[@]}"
echo "Uploaded. It shows in App Store Connect > TestFlight once Apple has processed it (usually 10-30 minutes)."
