#!/bin/sh
# Builds Tinker's engine (the `tinker-ffi` crate) for the iOS app and refreshes
# what the app takes from the rest of the repository:
#
#   ios/build/core/<platform>/libtinker_ffi.a   the engine, linked into the app
#   ios/Tinker/Generated/tinker_ffi.swift       Swift bindings (UniFFI)
#   ios/TinkerCore/include/                     their C header and module map
#   ios/Tinker/Runtime/                         copies of src-tauri/src/widget_*.{js,css}, of
#                                               the OpenUI renderer (tools/openui), of
#                                               PptxGenJS and its prelude (create_presentation), of the
#                                               SoundFont synthesizer (tk.synth) and its audio worklet, and
#                                               themes.json (the desktop's themes; scripts/export-themes.py) and
#                                               commands.json (the slash commands' names; scripts/export-commands.py)
#   ios/Tinker/Runtime/three.min.js            copy of src-tauri/vendor/threejs (the tutorial's Solar System)
#   ios/Tinker/Runtime/highlight.js            copy of ui/js/core/highlight.js (View source's code colors)
#   ios/Tinker/Runtime/find.js                 copy of ui/js/core/find.js (View source's Find)
#   ios/Tinker/Runtime/publish_preview.js      copy of ui/js/publish-preview.js (Publish's Preview as a visitor)
#   ios/Tinker/Samples/                        copies of src-tauri/samples/*.html (the welcome tour)
#
# Xcode runs it as the first build phase of the Tinker target, for the platform
# and architectures being built. Run by hand, it builds every iOS slice and
# also packs them into ios/build/TinkerCore.xcframework:
#
#   scripts/build-ios-core.sh            debug
#   scripts/build-ios-core.sh --release  release
#
# Generated files are only rewritten when their content changes, so Xcode does
# not recompile Swift for nothing.
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IOS="$ROOT/ios"
OUT="$IOS/build/core"

# Xcode's environment does not include ~/.cargo/bin, nor Homebrew's rustup
# (keg-only, so its cargo is not in /opt/homebrew/bin).
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
export PATH="$HOME/.cargo/bin:/opt/homebrew/opt/rustup/bin:/usr/local/opt/rustup/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
command -v cargo >/dev/null || { echo "error: cargo not found; install Rust from https://rustup.rs" >&2; exit 1; }

# Copy $1 to $2 only if it differs.
put() {
    if ! cmp -s "$1" "$2"; then
        mkdir -p "$(dirname "$2")"
        cp "$1" "$2"
        echo "updated ${2#$ROOT/}"
    fi
}

for f in widget_runtime.js widget_runtime.css widget_kit.js widget_kit.css; do
    put "$ROOT/src-tauri/src/$f" "$IOS/Tinker/Runtime/$f"
done
put "$ROOT/src-tauri/src/openui_renderer.js" "$IOS/Tinker/Runtime/openui_renderer.js"
put "$ROOT/src-tauri/vendor/pptxgenjs/pptxgen.bundle.js" "$IOS/Tinker/Runtime/pptxgen.bundle.js"
put "$ROOT/src-tauri/src/tools/exec/pptx_prelude.js" "$IOS/Tinker/Runtime/pptx_prelude.js"
put "$ROOT/src-tauri/vendor/spessasynth/synth.js" "$IOS/Tinker/Runtime/spessasynth.js"
put "$ROOT/src-tauri/vendor/spessasynth/synth_worklet.js" "$IOS/Tinker/Runtime/spessasynth_worklet.js"
put "$ROOT/src-tauri/vendor/threejs/three.min.js" "$IOS/Tinker/Runtime/three.min.js" # the tutorial's Solar System, offline
put "$ROOT/ui/js/core/highlight.js" "$IOS/Tinker/Runtime/highlight.js" # View source's code colors (ViewSource.swift)
put "$ROOT/ui/js/core/find.js" "$IOS/Tinker/Runtime/find.js" # View source's Find (ViewSource.swift)
put "$ROOT/ui/js/publish-preview.js" "$IOS/Tinker/Runtime/publish_preview.js" # Preview as a visitor (VisitorPreview.swift)
# Shared data on GUN (DataHost.swift): GUN as the desktop pins it, the data host as one classic
# script, and the page a hidden web view loads them in.
for f in gun.js sea.js radix.js radisk.js store.js rindexed.js tinker-data-host.js; do
    put "$ROOT/ui/vendor/gun/$f" "$IOS/Tinker/Runtime/$f"
done
put "$ROOT/ui/js/data/datahost.html" "$IOS/Tinker/Runtime/datahost.html"
put "$ROOT/ui/js/data/datahost.js" "$IOS/Tinker/Runtime/datahost.js"
for f in "$ROOT"/src-tauri/samples/*.html; do
    put "$f" "$IOS/Tinker/Samples/$(basename "$f")"
done
# The themes and the slash commands' names, when python3 is there (the committed copy serves otherwise).
if command -v python3 >/dev/null; then
  python3 -I "$ROOT/scripts/export-themes.py"
  python3 -I "$ROOT/scripts/export-commands.py"
fi

if [ -n "${PLATFORM_NAME:-}" ]; then
    # Called from Xcode.
    PROFILE=debug
    [ "${CONFIGURATION:-Debug}" = "Release" ] && PROFILE=release
    PLATFORMS="$PLATFORM_NAME"
    XCFRAMEWORK=0
else
    PROFILE=debug
    [ "${1:-}" = "--release" ] && PROFILE=release
    PLATFORMS="iphoneos iphonesimulator"
    XCFRAMEWORK=1
fi
CARGO_FLAGS=""
[ "$PROFILE" = release ] && CARGO_FLAGS="--release"

# Rust target triples for a platform, from the architectures Xcode builds.
triples() {
    archs="${ARCHS:-arm64}"
    for arch in $archs; do
        case "$1/$arch" in
            iphoneos/arm64) echo aarch64-apple-ios ;;
            iphonesimulator/arm64) echo aarch64-apple-ios-sim ;;
            iphonesimulator/x86_64) echo x86_64-apple-ios ;;
            *) echo "error: unsupported platform/architecture $1/$arch" >&2; exit 1 ;;
        esac
    done
}

# Xcode's SDKROOT points at the iOS SDK; build scripts and proc macros are
# compiled for this Mac and must not see it. cc finds the iOS SDK on its own.
# The deployment target is the app's, so whisper.cpp (cmake, C++) is not built for the newest iOS.
#
# With SDKROOT gone, C code built for this Mac (aws-lc-sys under uniffi-bindgen, ...) needs the
# macOS SDK spelled out: inside Xcode, the `cc` on PATH is the toolchain's clang, which unlike the
# /usr/bin/cc shim has no default sysroot ("'assert.h' file not found" on a cold target/).
# So the host gets /usr/bin/cc and an explicit -isysroot, through the cc crate's per-target
# variables, which iOS targets do not read. bindgen (whisper-rs-sys) gets the same per target.
HOST="$(rustc -vV | sed -n 's/^host: //p')"
HOST_VAR="$(echo "$HOST" | tr - _)"
MACOS_SDK="$(xcrun --sdk macosx --show-sdk-path)"
cargo_ios() {
    env -u SDKROOT -u LIBRARY_PATH -u CPATH IPHONEOS_DEPLOYMENT_TARGET=17.0 \
        "CC_$HOST_VAR=/usr/bin/cc" "CXX_$HOST_VAR=/usr/bin/c++" \
        "CFLAGS_$HOST_VAR=-isysroot $MACOS_SDK" "CXXFLAGS_$HOST_VAR=-isysroot $MACOS_SDK" \
        "BINDGEN_EXTRA_CLANG_ARGS_$HOST_VAR=-isysroot $MACOS_SDK" \
        ${BINDGEN_TARGET_ARGS:+"$BINDGEN_TARGET_ARGS"} \
        cargo "$@"
}

# The SDK a Rust iOS triple is built against.
sdk_of() {
    case "$1" in
        aarch64-apple-ios) echo iphoneos ;;
        *) echo iphonesimulator ;;
    esac
}

cd "$ROOT"
LIB=""
for platform in $PLATFORMS; do
    libs=""
    for triple in $(triples "$platform"); do
        rustup target list --installed | grep -qx "$triple" || rustup target add "$triple"
        BINDGEN_TARGET_ARGS="BINDGEN_EXTRA_CLANG_ARGS_$(echo "$triple" | tr - _)=-isysroot $(xcrun --sdk "$(sdk_of "$triple")" --show-sdk-path)" \
            cargo_ios build -p tinker-ffi --lib --target "$triple" $CARGO_FLAGS
        libs="$libs $ROOT/target/$triple/$PROFILE/libtinker_ffi.a"
    done
    mkdir -p "$OUT/$platform"
    # One architecture: copy it; several: merge them.
    set -- $libs
    if [ $# -eq 1 ]; then
        put "$1" "$OUT/$platform/libtinker_ffi.a"
    else
        lipo -create $libs -output "$OUT/$platform/libtinker_ffi.a.new"
        put "$OUT/$platform/libtinker_ffi.a.new" "$OUT/$platform/libtinker_ffi.a"
        rm -f "$OUT/$platform/libtinker_ffi.a.new"
    fi
    LIB="$1"
done

# Swift bindings, generated from the library just built.
cargo_ios build -p tinker-ffi --features bindgen --bin uniffi-bindgen
GEN="$(mktemp -d)"
trap 'rm -rf "$GEN"' EXIT
"$ROOT/target/debug/uniffi-bindgen" generate --library "$LIB" --language swift --out-dir "$GEN" >/dev/null
put "$GEN/tinker_ffi.swift" "$IOS/Tinker/Generated/tinker_ffi.swift"
put "$GEN/tinker_ffiFFI.h" "$IOS/TinkerCore/include/tinker_ffiFFI.h"
# Swift finds the C module through SWIFT_INCLUDE_PATHS, which wants this name.
put "$GEN/tinker_ffiFFI.modulemap" "$IOS/TinkerCore/include/module.modulemap"

if [ "$XCFRAMEWORK" = 1 ]; then
    rm -rf "$IOS/build/TinkerCore.xcframework"
    xcodebuild -create-xcframework \
        -library "$OUT/iphoneos/libtinker_ffi.a" -headers "$IOS/TinkerCore/include" \
        -library "$OUT/iphonesimulator/libtinker_ffi.a" -headers "$IOS/TinkerCore/include" \
        -output "$IOS/build/TinkerCore.xcframework" >/dev/null
    echo "built ios/build/TinkerCore.xcframework ($PROFILE)"
fi
