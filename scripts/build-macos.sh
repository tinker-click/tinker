#!/usr/bin/env bash
# Build Tinker for macOS.
#
#   scripts/build-macos.sh app        Tinker.click.app for this Mac, ad-hoc signed (no Apple account needed)
#   scripts/build-macos.sh app --install   same, then copy it to /Applications
#   scripts/build-macos.sh dmg        universal (Intel + Apple silicon) Tinker.app and a signed,
#                                     notarized, stapled DMG for distribution; both are then put
#                                     in dist/updates/ under their download names and signed for
#                                     self-update (scripts/sign-update.py; UPDATE_NOTES: what is new)
#   scripts/build-macos.sh appstore   universal, sandboxed Tinker.app packed as a signed .pkg for
#                                     the Mac App Store (add --upload to send it to App Store Connect)
#
# `dmg` needs a "Developer ID Application" certificate in your keychain and notarization
# credentials (see docs/MACOS_BUILD.md):
#   APPLE_SIGNING_IDENTITY   e.g. "Developer ID Application: Your Name (TEAMID)"
#   NOTARY_PROFILE           keychain profile made with `xcrun notarytool store-credentials`
#     or APPLE_ID + APPLE_PASSWORD (app-specific password) + APPLE_TEAM_ID
#
# `appstore` needs (see docs/MACOS_APPSTORE.md):
#   APPSTORE_APP_IDENTITY        "Apple Distribution: Your Name (TEAMID)"
#   APPSTORE_INSTALLER_IDENTITY  "3rd Party Mac Developer Installer: Your Name (TEAMID)"
#   APPSTORE_PROFILE             path to the Mac App Store .provisionprofile
#   BUILD_NUMBER                 optional; every upload needs a new one (default: the time)
#   --upload runs scripts/upload-macos.sh, which needs an App Store Connect API key
set -euo pipefail

cd "$(dirname "$0")/.."
MODE="${1:-app}"
INSTALL=0
UPLOAD=0
[[ "${2:-}" == "--install" ]] && INSTALL=1
[[ "${2:-}" == "--upload" ]] && UPLOAD=1

[[ "$(uname)" == "Darwin" ]] || { echo "This script must run on macOS." >&2; exit 1; }
export PATH="$HOME/.cargo/bin:$PATH"
if ! command -v cargo >/dev/null && command -v rustup >/dev/null; then
  export PATH="$(dirname "$(rustup which cargo)"):$PATH"
fi
command -v cargo >/dev/null || { echo "Rust not found. Install it from https://rustup.rs" >&2; exit 1; }
if command -v cargo-tauri >/dev/null; then
  TAURI=(cargo tauri)
else
  command -v npx >/dev/null || { echo "Need Node.js (npx) or 'cargo install tauri-cli --version ^2'." >&2; exit 1; }
  TAURI=(npx --yes @tauri-apps/cli@2)
fi

# Optional local settings (gitignored): NOTARY_PROFILE, APPLE_SIGNING_IDENTITY, ...
[[ -f .env.macos ]] && { set -a; . ./.env.macos; set +a; }

# Tauri notarizes by itself when these are set; we notarize explicitly below instead.
N_ID="${APPLE_ID:-}"; N_PW="${APPLE_PASSWORD:-}"; N_TEAM="${APPLE_TEAM_ID:-}"
unset APPLE_ID APPLE_PASSWORD APPLE_TEAM_ID APPLE_API_KEY APPLE_API_ISSUER APPLE_API_KEY_PATH

notary_args() {
  if [[ -n "${NOTARY_PROFILE:-}" ]]; then
    echo "--keychain-profile" "$NOTARY_PROFILE"
  else
    echo "--apple-id" "$N_ID" "--password" "$N_PW" "--team-id" "$N_TEAM"
  fi
}

# Copy finished installers into dist/updates/ under their fixed download names, sign them
# for the app's self-update and add them to dist/updates/latest.json (scripts/sign-update.py).
stage_for_downloads() {
  local key="${TINKER_UPDATER_KEY:-$HOME/.tauri/tinker-updater.key}"
  if [[ ! -f "$key" ]]; then
    echo "No updater key at $key: not signed for self-update. Copy it here, or run" >&2
    echo "  python3 scripts/sign-update.py $*" >&2
    echo "on a computer that has it." >&2
    return 0
  fi
  python3 scripts/sign-update.py ${UPDATE_NOTES:+--notes "$UPDATE_NOTES"} "$@"
}

case "$MODE" in
  app)
    export APPLE_SIGNING_IDENTITY="-"
    "${TAURI[@]}" build --bundles app
    APP="target/release/bundle/macos/Tinker.click.app"
    echo "Built $APP (ad-hoc signed)"
    if [[ $INSTALL -eq 1 ]]; then
      pkill -x tinkerclick 2>/dev/null || true
      rm -rf /Applications/Tinker.click.app
      ditto "$APP" /Applications/Tinker.click.app
      echo "Installed /Applications/Tinker.click.app"
    else
      echo "Drag it to /Applications, or re-run with --install."
    fi
    ;;

  dmg)
    if [[ -z "${APPLE_SIGNING_IDENTITY:-}" ]]; then
      IDS="$(security find-identity -v -p codesigning | sed -n 's/.*"\(Developer ID Application:[^"]*\)".*/\1/p')"
      if [[ -n "$IDS" && "$(echo "$IDS" | wc -l)" -eq 1 ]]; then
        APPLE_SIGNING_IDENTITY="$IDS"; export APPLE_SIGNING_IDENTITY
        echo "Using signing identity: $APPLE_SIGNING_IDENTITY"
      fi
    fi
    : "${APPLE_SIGNING_IDENTITY:?Set APPLE_SIGNING_IDENTITY to your Developer ID Application identity}"
    if [[ -z "${NOTARY_PROFILE:-}" && ( -z "$N_ID" || -z "$N_PW" || -z "$N_TEAM" ) ]]; then
      echo "Set NOTARY_PROFILE, or APPLE_ID + APPLE_PASSWORD + APPLE_TEAM_ID." >&2; exit 1
    fi
    NOTARY=($(notary_args))

    rustup target add aarch64-apple-darwin x86_64-apple-darwin
    # Tauri signs the app with the hardened runtime and the entitlements in tauri.conf.json.
    "${TAURI[@]}" build --target universal-apple-darwin --bundles app
    OUT="target/universal-apple-darwin/release/bundle"
    APP="$OUT/macos/Tinker.click.app"
    VERSION="$(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$APP/Contents/Info.plist")"
    DMG="$OUT/Tinker.click_${VERSION}_universal.dmg"

    echo "Verifying signature..."
    codesign --verify --deep --strict --verbose=2 "$APP"

    echo "Notarizing the app..."
    ZIP="$(mktemp -d)/Tinker.zip"
    ditto -c -k --keepParent "$APP" "$ZIP"
    xcrun notarytool submit "$ZIP" "${NOTARY[@]}" --wait
    xcrun stapler staple "$APP"

    # For the app's self-update (the updater cannot install a DMG): signed below, from the
    # stapled app, and published as Tinker-click.app.tar.gz.
    COPYFILE_DISABLE=1 tar -czf "$OUT/Tinker.click_${VERSION}_universal.app.tar.gz" -C "$OUT/macos" Tinker.click.app

    echo "Creating the DMG..."
    STAGE="$(mktemp -d)"
    ditto "$APP" "$STAGE/Tinker.click.app"
    ln -s /Applications "$STAGE/Applications"
    # Branded window background: a multi-resolution TIFF so it is sharp on Retina displays.
    mkdir "$STAGE/.background"
    tiffutil -cathidpicheck src-tauri/installer/dmg-background.png src-tauri/installer/dmg-background@2x.png \
      -out "$STAGE/.background/background.tiff"
    rm -f "$DMG"
    RW="$(mktemp -d)/Tinker.click-rw.dmg"
    hdiutil create -volname "Tinker.click" -srcfolder "$STAGE" -ov -format UDRW "$RW"
    MNT="$(hdiutil attach "$RW" -readwrite -noverify -noautoopen | sed -n 's#.*\(/Volumes/.*\)$#\1#p' | head -1)"
    VOL="$(basename "$MNT")"   # "Tinker 1" etc. if another Tinker volume is already mounted
    # Content area 660x400 (matches the background) plus 28pt title bar. Finder lays icons out
    # 45pt lower than the coordinates it is given here, so y=170 puts the icon centres at y=215.
    osascript <<OSA
tell application "Finder"
  tell disk "$VOL"
    open
    set current view of container window to icon view
    set toolbar visible of container window to false
    set statusbar visible of container window to false
    set the bounds of container window to {200, 120, 860, 548}
    set opts to the icon view options of container window
    set arrangement of opts to not arranged
    set icon size of opts to 128
    set text size of opts to 13
    set background picture of opts to file ".background:background.tiff"
    set position of item "Tinker.click.app" of container window to {165, 170}
    set position of item "Applications" of container window to {495, 170}
    close
    open
    update without registering applications
    delay 2
    close
  end tell
end tell
OSA
    sync
    hdiutil detach "$MNT" -quiet || { sleep 3; hdiutil detach "$MNT" -force -quiet; }
    hdiutil convert "$RW" -format UDZO -imagekey zlib-level=9 -o "$DMG"
    codesign --force --sign "$APPLE_SIGNING_IDENTITY" --timestamp "$DMG"

    echo "Notarizing the DMG..."
    xcrun notarytool submit "$DMG" "${NOTARY[@]}" --wait
    xcrun stapler staple "$DMG"

    echo "Checking Gatekeeper..."
    xcrun stapler validate "$DMG"
    spctl --assess --type open --context context:primary-signature -v "$DMG"
    spctl --assess --type execute -v "$APP"
    echo "Done: $DMG"

    # Last, after notarizing and stapling: the downloads folder's fixed names and latest.json.
    stage_for_downloads "$OUT/Tinker.click_${VERSION}_universal.app.tar.gz" "$DMG"
    ;;

  appstore)
    pick_identity() { # the only identity in the keychain whose name starts with $1
      local ids
      ids="$(security find-identity -v -p "$2" | sed -n "s/.*\"\($1[^\"]*\)\".*/\1/p" | sort -u)"
      [[ -n "$ids" && "$(echo "$ids" | wc -l)" -eq 1 ]] && echo "$ids"
    }
    APP_ID="${APPSTORE_APP_IDENTITY:-$(pick_identity "Apple Distribution:" codesigning || true)}"
    PKG_ID="${APPSTORE_INSTALLER_IDENTITY:-$(pick_identity "3rd Party Mac Developer Installer:" basic || true)}"
    : "${APP_ID:?Set APPSTORE_APP_IDENTITY to your Apple Distribution identity}"
    : "${PKG_ID:?Set APPSTORE_INSTALLER_IDENTITY to your 3rd Party Mac Developer Installer identity}"
    : "${APPSTORE_PROFILE:?Set APPSTORE_PROFILE to the Mac App Store provisioning profile}"
    [[ -f "$APPSTORE_PROFILE" ]] || { echo "No such file: $APPSTORE_PROFILE" >&2; exit 1; }
    BUILD="${BUILD_NUMBER:-$(date +%y%m%d%H%M)}"
    echo "App identity:       $APP_ID"
    echo "Installer identity: $PKG_ID"
    echo "Build number:       $BUILD"

    # tauri.appstore.conf.json puts it in the bundle as Contents/embedded.provisionprofile.
    cp "$APPSTORE_PROFILE" src-tauri/embedded.provisionprofile
    export APPLE_SIGNING_IDENTITY="$APP_ID"
    rustup target add aarch64-apple-darwin x86_64-apple-darwin
    "${TAURI[@]}" build --target universal-apple-darwin --bundles app --features appstore \
      --config src-tauri/tauri.appstore.conf.json \
      --config "{\"bundle\":{\"macOS\":{\"bundleVersion\":\"$BUILD\"}}}"
    OUT="target/universal-apple-darwin/release/bundle"
    APP="$OUT/macos/Tinker.click.app"
    VERSION="$(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$APP/Contents/Info.plist")"
    PKG="$OUT/Tinker.click_${VERSION}_${BUILD}_appstore.pkg"

    echo "Verifying signature and sandbox..."
    codesign --verify --deep --strict --verbose=2 "$APP"
    codesign -d --entitlements - --xml "$APP" 2>/dev/null | grep -q "com.apple.security.app-sandbox" \
      || { echo "The app is not sandboxed: check src-tauri/Entitlements.appstore.plist." >&2; exit 1; }
    [[ -f "$APP/Contents/embedded.provisionprofile" ]] \
      || { echo "The provisioning profile is missing from the bundle." >&2; exit 1; }
    BUNDLE_ID="$(/usr/libexec/PlistBuddy -c 'Print CFBundleIdentifier' "$APP/Contents/Info.plist")"
    PROFILE_PLIST="$(mktemp)"
    security cms -D -i "$APPSTORE_PROFILE" > "$PROFILE_PLIST"
    PROFILE_APP_ID="$(/usr/libexec/PlistBuddy -c 'Print :Entitlements:com.apple.application-identifier' "$PROFILE_PLIST" 2>/dev/null \
      || /usr/libexec/PlistBuddy -c 'Print :Entitlements:application-identifier' "$PROFILE_PLIST")"
    [[ "$PROFILE_APP_ID" == *".$BUNDLE_ID" ]] \
      || { echo "The profile is for $PROFILE_APP_ID, the app is $BUNDLE_ID." >&2; exit 1; }

    echo "Packing the installer..."
    rm -f "$PKG"
    productbuild --component "$APP" /Applications --sign "$PKG_ID" "$PKG"
    pkgutil --check-signature "$PKG"

    echo "Done: $PKG"
    if [[ $UPLOAD -eq 1 ]]; then
      # Sign-in comes from .env.macos (API key, or APPLE_ID + APPLE_PASSWORD).
      APPLE_ID="$N_ID" APPLE_PASSWORD="$N_PW" scripts/upload-macos.sh "$PKG"
    else
      echo "Upload it with scripts/upload-macos.sh (or the Transporter app)."
    fi
    ;;

  *)
    echo "Usage: $0 app [--install] | dmg | appstore [--upload]" >&2; exit 1 ;;
esac
