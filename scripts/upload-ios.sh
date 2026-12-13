#!/usr/bin/env bash
# Archive the iOS app, sign it for the App Store and upload it to App Store Connect
# (TestFlight, then review), without Xcode's Organizer.
#
#   scripts/upload-ios.sh               archive, export and upload
#   scripts/upload-ios.sh --no-upload   archive and export only (ios/build/upload/Tinker.ipa)
#
# The version people see is MARKETING_VERSION in the Xcode project; every upload needs a
# new build number: CURRENT_PROJECT_VERSION in the project, or BUILD_NUMBER=11 to set it
# for this run only.
#
# Signing uses the Apple Distribution certificate in this Mac's keychain and an iOS App
# Store provisioning profile made with it, installed in ~/Library/MobileDevice/Provisioning
# Profiles (ios/README.md, "Uploading to the App Store"). Xcode's own automatic store
# profile does not do: it is for Apple's cloud signing, which an API key with Developer
# access may not use. In .env.macos (gitignored), as for scripts/upload-macos.sh:
#   APPSTORE_API_KEY_ID      the key's ID
#   APPSTORE_API_ISSUER      the issuer ID shown above the keys list
#   IOS_APPSTORE_PROFILE     the profile's name (default "Tinker iOS App Store")
# and the key saved as ~/.appstoreconnect/private_keys/AuthKey_<KEY_ID>.p8.
set -euo pipefail

cd "$(dirname "$0")/.."
[[ "$(uname)" == "Darwin" ]] || { echo "This script must run on macOS." >&2; exit 1; }
[[ -f .env.macos ]] && { set -a; . ./.env.macos; set +a; }

UPLOAD=1
[[ "${1:-}" == "--no-upload" ]] && UPLOAD=0

: "${APPSTORE_API_KEY_ID:?Set APPSTORE_API_KEY_ID in .env.macos (docs/MACOS_APPSTORE.md, API key for uploads)}"
: "${APPSTORE_API_ISSUER:?Set APPSTORE_API_ISSUER in .env.macos}"
KEY="${APPSTORE_API_KEY_PATH:-$HOME/.appstoreconnect/private_keys/AuthKey_${APPSTORE_API_KEY_ID}.p8}"
[[ -f "$KEY" ]] || { echo "Put the key at $KEY (or set APPSTORE_API_KEY_PATH)." >&2; exit 1; }
export API_PRIVATE_KEYS_DIR="$(cd "$(dirname "$KEY")" && pwd)"

TEAM=TEAMID0000
BUNDLE=com.gepsoft.tinker
PROFILE="${IOS_APPSTORE_PROFILE:-Tinker iOS App Store}"

# The profile: installed, for this app, made with a distribution certificate this keychain has the key of.
FOUND=""
for f in "$HOME/Library/MobileDevice/Provisioning Profiles"/*.mobileprovision; do
  [[ -f "$f" ]] || continue
  plist="$(security cms -D -i "$f" 2>/dev/null)" || continue
  [[ "$(plutil -extract Name raw - <<<"$plist" 2>/dev/null)" == "$PROFILE" ]] || continue
  [[ "$(plutil -extract Entitlements.application-identifier raw - <<<"$plist")" == "$TEAM.$BUNDLE" ]] || continue
  plutil -extract ProvisionedDevices raw - <<<"$plist" >/dev/null 2>&1 && continue # a development or ad hoc one
  expires="$(plutil -extract ExpirationDate raw - <<<"$plist")"
  [[ "$(date -u +%Y-%m-%dT%H:%M:%SZ)" < "$expires" ]] || continue
  FOUND="$f"
done
[[ -n "$FOUND" ]] || {
  echo "No iOS App Store profile named \"$PROFILE\" for $BUNDLE is installed. Make one (ios/README.md, Uploading to the App Store)," >&2
  echo "double-click the downloaded .mobileprovision, or set IOS_APPSTORE_PROFILE to the name of yours." >&2
  exit 1
}
security find-identity -v -p codesigning | grep -q "Apple Distribution: .*($TEAM)" \
  || { echo "No valid Apple Distribution certificate for team $TEAM in the keychain." >&2; exit 1; }

OUT=ios/build/upload
rm -rf "$OUT"
mkdir -p "$OUT"
EXTRA=()
[[ -n "${BUILD_NUMBER:-}" ]] && EXTRA+=("CURRENT_PROJECT_VERSION=$BUILD_NUMBER")
AUTH=(-allowProvisioningUpdates -authenticationKeyPath "$KEY" -authenticationKeyID "$APPSTORE_API_KEY_ID" -authenticationKeyIssuerID "$APPSTORE_API_ISSUER")

echo "Archiving (Release; the engine is built with --release, which takes a while)..."
xcodebuild -project ios/Tinker.xcodeproj -scheme Tinker -configuration Release -destination 'generic/platform=iOS' \
  -archivePath "$OUT/Tinker.xcarchive" archive "${AUTH[@]}" ${EXTRA[@]+"${EXTRA[@]}"} -quiet

INFO="$OUT/Tinker.xcarchive/Products/Applications/Tinker.app/Info.plist"
VERSION="$(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$INFO")"
BUILD="$(/usr/libexec/PlistBuddy -c 'Print CFBundleVersion' "$INFO")"
echo "Archived Tinker $VERSION ($BUILD)."

cat > "$OUT/ExportOptions.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>method</key><string>app-store-connect</string>
  <key>destination</key><string>export</string>
  <key>teamID</key><string>$TEAM</string>
  <key>signingStyle</key><string>manual</string>
  <key>signingCertificate</key><string>Apple Distribution</string>
  <key>provisioningProfiles</key><dict><key>$BUNDLE</key><string>$PROFILE</string></dict>
  <key>uploadSymbols</key><true/>
  <key>manageAppVersionAndBuildNumber</key><false/>
</dict>
</plist>
EOF
echo "Signing for the App Store with \"$PROFILE\"..."
xcodebuild -exportArchive -archivePath "$OUT/Tinker.xcarchive" -exportPath "$OUT" -exportOptionsPlist "$OUT/ExportOptions.plist" -quiet
IPA="$OUT/Tinker.ipa"
[[ -f "$IPA" ]] || { echo "The export made no $IPA." >&2; exit 1; }
echo "Made $IPA."

if [[ "$UPLOAD" == 0 ]]; then
  echo "Not uploaded (--no-upload)."
  exit 0
fi
ALT=(--apiKey "$APPSTORE_API_KEY_ID" --apiIssuer "$APPSTORE_API_ISSUER")
echo "Validating..."
xcrun altool --validate-app --type ios --file "$IPA" "${ALT[@]}"
echo "Uploading..."
xcrun altool --upload-app --type ios --file "$IPA" "${ALT[@]}"
echo "Uploaded Tinker $VERSION ($BUILD). It shows in App Store Connect > TestFlight once Apple has processed it (usually 10-30 minutes)."
