#!/usr/bin/env bash
# Build a Tinker installer for Linux.
#
#   scripts/build-linux.sh                Arch/Omarchy package (pacman .pkg.tar.zst)
#   scripts/build-linux.sh arch --install   same, then install it with pacman
#   scripts/build-linux.sh deb|rpm|appimage   Tauri bundle for other distributions
#   scripts/build-linux.sh flatpak [--install]  Flatpak bundle (.flatpak), built in the GNOME SDK
#
# Output: dist/linux/ (the Tauri bundles are also left in target/release/bundle/). The .deb,
# .rpm, .AppImage and .flatpak are also put in dist/updates/ under their download names and,
# but for the Flatpak, signed for self-update (scripts/sign-update.py; UPDATE_NOTES: what is new).
# Needs Rust and, for the Arch package, makepkg (base-devel) plus the Tauri build deps and
# CMake and clang (they build whisper.cpp, the speech-to-text engine):
#   sudo pacman -S --needed webkit2gtk-4.1 gtk3 base-devel librsvg libsecret cmake clang
# The Flatpak needs only flatpak and flatpak-builder; it fetches the SDK and Rust itself.
set -euo pipefail

cd "$(dirname "$0")/.."
MODE="${1:-arch}"
INSTALL=0
[[ "${2:-}" == "--install" ]] && INSTALL=1

[[ "$(uname)" == "Linux" ]] || { echo "This script must run on Linux." >&2; exit 1; }
export PATH="$HOME/.cargo/bin:$PATH"
if [[ "$MODE" != flatpak ]]; then
  command -v cargo >/dev/null || { echo "Rust not found. Install it from https://rustup.rs" >&2; exit 1; }
  if cargo tauri --version >/dev/null 2>&1; then
    TAURI=(cargo tauri)
  else
    command -v npx >/dev/null || { echo "Need Node.js (npx) or 'cargo install tauri-cli --version ^2 --locked'." >&2; exit 1; }
    TAURI=(npx --yes @tauri-apps/cli@2)
  fi
fi

OUT="$PWD/dist/linux"
mkdir -p "$OUT"
VERSION="$(sed -n 's/^version *= *"\(.*\)"/\1/p' src-tauri/tauri.conf.json | head -1)"
[[ -n "$VERSION" ]] || VERSION="$(sed -n 's/.*"version": *"\(.*\)".*/\1/p' src-tauri/tauri.conf.json | head -1)"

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
  deb|rpm|appimage)
    # AppImage bundling fails on some rolling distros unless stripping is off.
    NO_STRIP=true "${TAURI[@]}" build --bundles "$MODE"
    EXT="$([[ $MODE == appimage ]] && echo AppImage || echo "$MODE")"
    # Only this version's: older bundles may still be in the folder.
    BUILT=(target/release/bundle/*/*"$VERSION"*."$EXT")
    [[ -f "${BUILT[0]}" ]] || { echo "No $EXT for version $VERSION in target/release/bundle." >&2; exit 1; }
    cp -v "${BUILT[@]}" "$OUT"/
    stage_for_downloads "${BUILT[@]}"
    ;;

  arch)
    command -v makepkg >/dev/null || { echo "makepkg not found (install base-devel)." >&2; exit 1; }
    # --no-bundle builds the release binary with the UI embedded; we package it ourselves.
    "${TAURI[@]}" build --no-bundle

    STAGE="$(mktemp -d)"
    trap 'rm -rf "$STAGE"' EXIT
    install -m755 target/release/tinkerclick "$STAGE/tinkerclick"
    install -m644 src-tauri/icons/128x128.png "$STAGE/icon-128.png"
    install -m644 src-tauri/icons/128x128@2x.png "$STAGE/icon-256.png"
    install -m644 src-tauri/icons/icon.png "$STAGE/icon-512.png"
    install -m644 LICENSE "$STAGE/LICENSE"
    cat > "$STAGE/tinker.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Tinker.click
Comment=Ask for a tool, get a tool.
Exec=tinkerclick
Icon=tinker
Terminal=false
Categories=Utility;Productivity;
DESKTOP
    cat > "$STAGE/PKGBUILD" <<PKG
pkgname=tinker
pkgver=${VERSION}
pkgrel=1
pkgdesc='Ask for a tool, get a tool.'
arch=('x86_64')
license=('AGPL-3.0-only')
depends=('webkit2gtk-4.1' 'gtk3' 'libsecret')
options=('!strip' '!debug')
source=()

package() {
  cd "\$startdir"
  install -Dm755 tinkerclick "\$pkgdir/usr/bin/tinkerclick"
  install -Dm644 tinker.desktop "\$pkgdir/usr/share/applications/tinker.desktop"
  install -Dm644 icon-128.png "\$pkgdir/usr/share/icons/hicolor/128x128/apps/tinker.png"
  install -Dm644 icon-256.png "\$pkgdir/usr/share/icons/hicolor/256x256/apps/tinker.png"
  install -Dm644 icon-512.png "\$pkgdir/usr/share/icons/hicolor/512x512/apps/tinker.png"
  install -Dm644 LICENSE "\$pkgdir/usr/share/licenses/tinker/LICENSE"
}
PKG
    (cd "$STAGE" && PKGDEST="$OUT" makepkg -f --nodeps)
    PKGFILE="$(ls -t "$OUT"/tinker-*.pkg.tar.zst | head -1)"
    echo "Built $PKGFILE"
    if [[ $INSTALL -eq 1 ]]; then
      sudo pacman -U --noconfirm "$PKGFILE"
    else
      echo "Install with: sudo pacman -U $PKGFILE  (or re-run with --install)"
    fi
    ;;

  flatpak)
    APP_ID=com.gepsoft.tinker
    MANIFEST="flatpak/$APP_ID.yml"
    WORK="$PWD/target/flatpak"
    flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
    # flatpak-builder before 1.3 runs appstream-compose, which current SDKs no longer ship;
    # Flathub's packaged builder (flatpak install --user flathub org.flatpak.Builder) is newer.
    if flatpak info --user org.flatpak.Builder >/dev/null 2>&1; then
      # Its sandbox can't mount FUSE on some hosts (WSL), and the rofiles-fuse view is only a
      # safety check, so work on the build directory directly.
      BUILDER=(flatpak run org.flatpak.Builder --disable-rofiles-fuse)
      # From its sandbox it runs flatpak on the host through the session bus; WSL and SSH
      # sessions may have none (or a stale address), so start one.
      BUS="${DBUS_SESSION_BUS_ADDRESS:-}"
      if [[ -z "$BUS" || ( "$BUS" == unix:path=* && ! -S "${BUS#unix:path=}" ) ]]; then
        command -v dbus-run-session >/dev/null || { echo "No session bus and no dbus-run-session." >&2; exit 1; }
        BUILDER=(dbus-run-session -- "${BUILDER[@]}")
      fi
    else
      command -v flatpak-builder >/dev/null || { echo "flatpak-builder not found (install flatpak and flatpak-builder)." >&2; exit 1; }
      BUILDER=(flatpak-builder)
    fi
    # Builds from source in the SDK (see $MANIFEST); the runtime, SDK and its extensions
    # (Rust, LLVM) are installed from Flathub on first use.
    "${BUILDER[@]}" --user --force-clean --install-deps-from=flathub \
      --state-dir="$WORK/state" --repo="$WORK/repo" \
      "$WORK/build" "$MANIFEST"
    BUNDLE="$OUT/tinker-$VERSION-$(uname -m).flatpak"
    flatpak build-bundle --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
      "$WORK/repo" "$BUNDLE" "$APP_ID"
    echo "Built $BUNDLE"
    stage_for_downloads "$BUNDLE"
    if [[ $INSTALL -eq 1 ]]; then
      flatpak install --user --noninteractive --reinstall "$BUNDLE"
      # Catch libraries the runtime lacks (e.g. webkit2gtk-4.1 dropped from a newer GNOME).
      if flatpak run --command=ldd "$APP_ID" /app/bin/tinkerclick | grep 'not found'; then
        echo "The runtime is missing the libraries above." >&2; exit 1
      fi
      echo "Run with: flatpak run $APP_ID"
    else
      echo "Install with: flatpak install --user $BUNDLE  (or re-run with --install)"
    fi
    ;;

  *) echo "Usage: $0 [arch [--install] | deb | rpm | appimage | flatpak [--install]]" >&2; exit 1 ;;
esac
