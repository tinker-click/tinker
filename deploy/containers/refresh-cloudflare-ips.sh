#!/bin/sh
# Rewrite nginx/snippets/cloudflare-real-ip.conf from Cloudflare's published ranges, then
# reload nginx. Refuses to write a file without ranges (a failed download).
set -eu
cd "$(dirname "$0")"
out=nginx/snippets/cloudflare-real-ip.conf
tmp=$(mktemp)
v4=$(curl -fsS https://www.cloudflare.com/ips-v4)
v6=$(curl -fsS https://www.cloudflare.com/ips-v6)
[ -n "$v4" ] && [ -n "$v6" ] || { echo "no ranges downloaded" >&2; exit 1; }
{
  echo "# Behind Cloudflare, every connection comes from one of its addresses: take the visitor's"
  echo "# from CF-Connecting-IP, but only from those addresses (anyone else could send the header)."
  echo "# Cloudflare's ranges as of $(date -u +%Y-%m); refresh with ../refresh-cloudflare-ips.sh"
  echo "# (https://www.cloudflare.com/ips/), then: docker compose exec nginx nginx -s reload"
  for r in $v4 $v6; do echo "set_real_ip_from $r;"; done
  echo "real_ip_header CF-Connecting-IP;"
} > "$tmp"
mv "$tmp" "$out"
docker compose exec nginx nginx -s reload 2>/dev/null || echo "nginx not running: the new ranges apply when it starts"
