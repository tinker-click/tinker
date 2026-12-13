#!/usr/bin/env bash
# Build the server here and install or update it on a remote Ubuntu machine over ssh.
# Nothing is compiled there. See docs/SERVER-INSTALL-PREBUILT.md.
#
#   server/deploy/push.sh install  ubuntu@203.0.113.10   new server: build, upload, prep.sh, server-install.sh
#   server/deploy/push.sh update   ubuntu@203.0.113.10   build, upload, update.sh (rolls back by itself on failure)
#   server/deploy/push.sh rollback ubuntu@203.0.113.10   put the previous binaries back
#   server/deploy/push.sh upload   ubuntu@203.0.113.10   build and upload only
#   server/deploy/push.sh status   ubuntu@203.0.113.10   versions and service state
#
# Options (before the command):
#   --bundle FILE    upload this bundle (from make-bundle.sh) instead of building one
#   --no-build       pack what is in target/release as it is
#   --no-upload      install/update: use the bundle already on the server (e.g. to run install
#                    again once DNS points at the machine)
#   --answers FILE   install: use FILE as the server's ~/.tinker-install.env, so the settings are
#                    not asked (see server/deploy/install.env.example)
#   -A               forward your ssh agent (to clone data from an old server)
#
# Extra ssh options go in TINKER_SSH_OPTS, e.g. TINKER_SSH_OPTS="-p 2222 -i ~/.ssh/vps".
# On the server, bundles are unpacked in ~/tinker-server/releases/ (the newest 5 are kept) and
# ~/tinker-server/current points at the one last uploaded.

set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
REMOTE_DIR=tinker-server       # relative to the login user's home on the server

usage() { sed -n '2,24p' "$0"; exit "${1:-0}"; }
die()  { printf '\033[31mxx  %s\033[0m\n' "$*" >&2; exit 1; }
step() { printf '\n\033[1m==> %s\033[0m\n' "$*"; }

bundle="" build_args=() upload=1 answers="" agent=()
while [ $# -gt 0 ]; do
  case "$1" in
    --bundle)    bundle="${2:?--bundle needs a file}"; shift 2 ;;
    --no-build)  build_args+=(--no-build); shift ;;
    --no-upload) upload=""; shift ;;
    --answers)   answers="${2:?--answers needs a file}"; shift 2 ;;
    -A)          agent=(-A); shift ;;
    -h|--help)   usage ;;
    -*)          die "unknown option: $1" ;;
    *)           break ;;
  esac
done
[ $# -eq 2 ] || usage 1
cmd="$1" host="$2"
case "$cmd" in install|update|rollback|upload|status) ;; *) usage 1 ;; esac
[ -z "$answers" ] || [ -f "$answers" ] || die "$answers not found."

# shellcheck disable=SC2206  # splitting TINKER_SSH_OPTS into words is the point
ssh_opts=(${TINKER_SSH_OPTS:-} "${agent[@]}" -o ServerAliveInterval=30)
remote()   { ssh "${ssh_opts[@]}" "$host" "$@"; }      # for piped input
remote_t() { ssh "${ssh_opts[@]}" -t "$host" "$@"; }   # interactive, with a terminal

# ---------------------------------------------------------------------------
case "$cmd" in
  status)
    remote 'bash -s' <<'EOF'
cur="$(readlink ~/tinker-server/current 2>/dev/null || echo none)"
echo "bundle:    ${cur##*/}"
echo "installed: $(/usr/local/bin/tenkts-server --version 2>/dev/null || echo none)"
echo "previous:  $(/usr/local/bin/tenkts-server.previous --version 2>/dev/null || echo none)"
for u in tenkts-server tinker-gun tinker-pages tinker-subscribe nginx; do printf '%-17s %s\n' "$u:" "$(systemctl is-active $u 2>/dev/null)"; done
printf 'health:    %s\n' "$(curl -fsS http://127.0.0.1:8787/v1/health 2>/dev/null || echo 'no answer')"
EOF
    exit 0 ;;
  rollback)
    remote_t "~/$REMOTE_DIR/current/update.sh --rollback"
    exit $? ;;
esac

# ---------------------------------------------------------------------------
if [ -n "$upload" ]; then
  if [ -z "$bundle" ]; then
    bundle="$("$HERE/make-bundle.sh" "${build_args[@]}" | tail -n1)"
  fi
  [ -f "$bundle" ] || die "Bundle $bundle not found."
  # The folder inside the archive names the bundle (the file may have been renamed).
  name="$(tar -tzf "$bundle" 2>/dev/null | awk -F/ 'NR==1{print $1}')" || name=""   # awk, not head: no SIGPIPE under pipefail
  [[ "$name" =~ ^tinker-server-[A-Za-z0-9._-]+$ ]] || die "$bundle is not a server bundle (make-bundle.sh)."

  step "Uploading $name to $host"
  remote "mkdir -p ~/$REMOTE_DIR/incoming && cat > ~/$REMOTE_DIR/incoming/$name.tar.gz" < "$bundle"
  remote 'bash -s' -- "$REMOTE_DIR" "$name" <<'EOF'
set -euo pipefail
cd ~/"$1"; name="$2"
rm -rf "releases/$name"; mkdir -p releases
tar -C releases -xzf "incoming/$name.tar.gz"
rm -f "incoming/$name.tar.gz"
(cd "releases/$name" && sha256sum --quiet -c SHA256SUMS)
ln -sfn "releases/$name" current
# Keep the newest five bundles (and always the current one).
ls -1t releases | tail -n +6 | while read -r old; do [ "$old" = "$name" ] || rm -rf "releases/$old"; done
echo "    unpacked in ~/$1/releases/$name, checksums ok; ~/$1/current points at it."
EOF
fi

if [ -n "$answers" ]; then
  [ "$cmd" = install ] || die "--answers is for install."
  remote 'umask 077; cat > ~/.tinker-install.env' < "$answers"
  echo "    $answers copied to ~/.tinker-install.env on $host."
fi

case "$cmd" in
  upload)
    exit 0 ;;
  update)
    step "Updating on $host"
    remote_t "~/$REMOTE_DIR/current/update.sh" ;;
  install)
    step "Preparing $host (packages, system update)"
    remote_t "~/$REMOTE_DIR/current/prep.sh"
    step "Installing on $host"
    set +e
    remote_t "~/$REMOTE_DIR/current/server-install.sh"
    rc=$?
    set -e
    if [ "$rc" = 2 ]; then
      echo
      echo "Waiting for DNS. Once the names point at the machine, finish with:"
      echo "  $0 --no-upload install $host"
    fi
    exit "$rc" ;;
esac
