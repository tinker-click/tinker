#!/bin/sh
# Run one of the site's Python services (pages_service.py, subscribe_service.py) from the site
# checkout, and start it again when site-sync brings in new code for the services: what
# tinker-install-services does on a server after each pull.
#
# compose.yaml runs it with `init: true`, so the service is not PID 1 and a TERM stops it.
set -u
dir=/srv/tinker/site/service
code() { cat "$dir"/*.py 2>/dev/null | sha256sum; }
was=$(code)
# When the code is no longer what the service started with, stop the service: the container
# exits, and Docker (restart: unless-stopped) starts it again on the new code.
(
  while sleep 30; do
    if [ "$(code)" != "$was" ]; then
      echo "site-service: new code in service/, starting $1 again"
      kill $$
      exit
    fi
  done
) &
exec python3 -I "$dir/$1"
