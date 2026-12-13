#!/usr/bin/env bash
# Rebuild Tinker.
#   ./rebuild.sh            debug build   -> target/debug/tinkerclick
#   ./rebuild.sh release    release build -> target/release/tinkerclick
#   add "run" to start the app after a successful build, e.g. "./rebuild.sh release run"

cd "$(dirname "$0")" || exit 1

PROFILE=debug
CARGO_ARGS=()
RUN=
for arg in "$@"; do
  case "$(printf '%s' "$arg" | tr '[:upper:]' '[:lower:]')" in
    release) PROFILE=release; CARGO_ARGS=(--release) ;;
    run) RUN=1 ;;
  esac
done

# Cargo may not be on PATH in a fresh shell right after installing rustup.
if ! command -v cargo >/dev/null 2>&1; then
  export PATH="$HOME/.cargo/bin:$PATH"
fi
if ! command -v cargo >/dev/null 2>&1; then
  echo "Cargo was not found. Install Rust from https://rustup.rs and try again."
  exit 1
fi

# whisper.cpp (the speech-to-text engine) is built with CMake.
if ! command -v cmake >/dev/null 2>&1; then
  echo "CMake was not found; it builds the speech engine (whisper.cpp)."
  echo "Install it with 'brew install cmake' (macOS), 'sudo apt install cmake libclang-dev' (Debian/Ubuntu)"
  echo "or from https://cmake.org/download/ and try again."
  exit 1
fi

# Close a running copy so the binary can be replaced cleanly.
if pgrep -x tinkerclick >/dev/null 2>&1; then
  echo "Closing the running Tinker..."
  pkill -x tinkerclick
  sleep 1
fi

echo "Building Tinker ($PROFILE)..."
if ! cargo build "${CARGO_ARGS[@]}"; then
  echo
  echo "Build FAILED."
  exit 1
fi

# macOS: a stable signature keeps the keychain's "Always Allow" across builds.
scripts/dev-sign.sh --only "target/$PROFILE/tinkerclick"

echo
echo "Built target/$PROFILE/tinkerclick"
if [ -n "$RUN" ]; then
  nohup "target/$PROFILE/tinkerclick" >/dev/null 2>&1 &
fi
exit 0
