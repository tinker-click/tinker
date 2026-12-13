#!/bin/sh
# Keep /srv/tinker/site equal to origin/main of the site repo (the container side of
# tinker-deploy). The deploy key is mounted read-only at /root/.ssh/id_ed25519.
set -u
export GIT_SSH_COMMAND="ssh -i /root/.ssh/id_ed25519 -o IdentitiesOnly=yes -o StrictHostKeyChecking=accept-new"
dir=/srv/tinker/site
while :; do
  if [ ! -d "$dir/.git" ]; then
    git clone --depth 1 --branch main "$SITE_REPO" "$dir.tmp" \
      && cp -a "$dir.tmp/." "$dir/" && rm -rf "$dir.tmp" \
      && echo "site: cloned $(git -C "$dir" rev-parse --short HEAD)"
  else
    before=$(git -C "$dir" rev-parse HEAD)
    if git -C "$dir" fetch --depth 1 origin main && git -C "$dir" reset --hard FETCH_HEAD >/dev/null; then
      after=$(git -C "$dir" rev-parse HEAD)
      [ "$before" = "$after" ] || echo "site: $(git -C "$dir" rev-parse --short HEAD)"
    fi
  fi
  sleep 120
done
