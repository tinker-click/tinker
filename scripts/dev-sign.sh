#!/usr/bin/env bash
# Sign a macOS build of TenKts with a stable identity, so the keychain's
# "Always Allow" survives rebuilds. An ad-hoc signature changes with every
# build, and macOS then treats it as a new app and asks for the keychain again.
#
#   scripts/dev-sign.sh <binary> [args...]   sign it if it is tinker, then run it
#                                            (Cargo's runner, see .cargo/config.toml)
#   scripts/dev-sign.sh --only <binary>      sign it, do not run it (rebuild.sh)
#
#   TENKTS_SIGN_IDENTITY  identity (name or SHA-1) to sign with; by default the
#                         first "Apple Development" or "Developer ID Application"
#                         identity in your keychain
#   TENKTS_SIGN=0         do not sign
#
# Other binaries (tests, tenkts-server) are run untouched. Signing never stops
# the app from running: without an identity, or if codesign fails, it says so
# and carries on with the ad-hoc signature.

only=
if [ "$1" = "--only" ]; then
  only=1
  shift
fi
bin="$1"

sign() {
  [ "$(uname)" = "Darwin" ] || return 0
  [ "${TENKTS_SIGN:-1}" = "0" ] && return 0
  case "$(basename "$bin")" in tinkerclick | tinker | tenkts) ;; *) return 0 ;; esac
  local id="$TENKTS_SIGN_IDENTITY"
  if [ -z "$id" ]; then
    id=$(security find-identity -v -p codesigning 2>/dev/null |
      awk '/"(Apple Development|Developer ID Application):/ { print $2; exit }')
  fi
  if [ -z "$id" ]; then
    echo "dev-sign: no code-signing identity found; the keychain will keep asking after each build." >&2
    echo "dev-sign: create one (Xcode > Settings > Accounts) or set TENKTS_SIGN_IDENTITY." >&2
    return 0
  fi
  codesign --force --sign "$id" --identifier com.gepsoft.tinker "$bin" 2>/dev/null ||
    echo "dev-sign: could not sign $bin with $id; running it as it is." >&2
}

sign
[ -n "$only" ] && exit 0
exec "$@"
