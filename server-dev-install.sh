#!/usr/bin/env bash
# Dev variant of server-install.sh for a machine on the internal network: plain HTTP on port 80,
# no TLS, no certbot, no firewall/fail2ban, no newsletter service, no GitHub deploy key.
# One nginx site answers on any host name / the LAN IP and serves:
#   /v1/*                  -> tenkts-server  127.0.0.1:8787
#   /<handle>/<name>[...]  -> tinker-pages   127.0.0.1:8792
#   everything else        -> /srv/tinker/site/public (copied from ~ubuntu/tinker.click.site)
# Run after building: cargo build --release -p tenkts-server -p tinker-tui
#   sudo ./server-dev-install.sh [host-or-ip]     (default: first address of hostname -I)
# Safe to re-run. Refresh the site later with: sudo tinker-dev-sync
set -euo pipefail

[ "$(id -u)" = 0 ] || { echo "run with sudo"; exit 1; }
REPO="$(cd "$(dirname "$0")" && pwd)"
SITE_SRC=/home/ubuntu/tinker.click.site
HOST="${1:-$(hostname -I | awk '{print $1}')}"
step() { printf '\n== %s\n' "$*"; }

for b in tenkts-server tinker-cli tinker-tui; do
  [ -x "$REPO/target/release/$b" ] || { echo "missing $REPO/target/release/$b: build first"; exit 1; }
done
[ -d "$SITE_SRC/public" ] || { echo "missing $SITE_SRC (clone tinker-click/tinker-click-site there)"; exit 1; }

step "Accounts and folders"
id tenkts    >/dev/null 2>&1 || useradd --system --home /var/lib/tenkts --shell /usr/sbin/nologin tenkts
id tinkerphp >/dev/null 2>&1 || useradd --system --no-create-home --home /nonexistent --shell /usr/sbin/nologin tinkerphp
install -d -o tenkts -g tenkts -m 750 /var/lib/tenkts
install -d -o root   -g tenkts -m 750 /etc/tenkts
install -d -o tenkts -g tenkts -m 700 /var/backups/tenkts
install -d -o root   -g root   -m 755 /srv/tinker /srv/tinker/site
install -d -o ubuntu -g ubuntu -m 755 /srv/tinker/media /srv/tinker/media/downloads /srv/tinker/media/videos

step "tenkts-server binaries"
for b in tenkts-server tinker-cli tinker-tui; do install -m 755 "$REPO/target/release/$b" /usr/local/bin/$b; done
tenkts-server --version

step "tenkts-server config and unit"
# No TENKTS_SERVER_PUBLIC_URL: it must be https:// and is only needed for Google/GitHub sign-in.
if [ ! -f /etc/tenkts/server.env ]; then
  cat >/etc/tenkts/server.env <<EOF
TENKTS_SERVER_ALLOW=*
TENKTS_SERVER_DEFAULT_ROLE=administrator
TENKTS_SERVER_SITE_URL=http://$HOST
TENKTS_SERVER_ERRORS_KEY=$(openssl rand -hex 32)
EOF
fi
sed -i "s|^TENKTS_SERVER_SITE_URL=.*|TENKTS_SERVER_SITE_URL=http://$HOST|" /etc/tenkts/server.env
chown root:tenkts /etc/tenkts/server.env && chmod 640 /etc/tenkts/server.env
install -m 644 "$REPO/server/deploy/tenkts-server.service" /etc/systemd/system/tenkts-server.service
install -d /etc/systemd/system/tenkts-server.service.d
cat >/etc/systemd/system/tenkts-server.service.d/hardening.conf <<'EOF'
[Service]
CapabilityBoundingSet=
AmbientCapabilities=
UMask=0077
ProtectKernelModules=true
ProtectKernelLogs=true
ProtectClock=true
ProtectHostname=true
ProtectProc=invisible
ProcSubset=pid
LockPersonality=true
MemoryDenyWriteExecute=true
RestrictNamespaces=true
RestrictRealtime=true
RestrictSUIDSGID=true
RemoveIPC=true
SystemCallArchitectures=native
SystemCallFilter=@system-service
SystemCallFilter=~@privileged @resources
PrivateUsers=true
EOF

step "Site files (from $SITE_SRC) and tinker-pages"
cat >/usr/local/sbin/tinker-dev-sync <<EOF
#!/bin/sh
# Copy the working tree of $SITE_SRC to /srv/tinker/site and install its services (dev server).
set -eu
rsync -a --delete --exclude .git --exclude '*.env' --exclude /service/subscribe_service.py --chown=root:root --chmod=D755,F644 $SITE_SRC/ /srv/tinker/site/
/usr/local/bin/tinker-install-services
EOF
chmod 755 /usr/local/sbin/tinker-dev-sync
install -m 755 "$SITE_SRC/deploy/tinker-install-services" /usr/local/bin/tinker-install-services
# The unit must exist before the sync, which try-restarts it when its files change.
install -m 644 "$SITE_SRC/service/tinker-pages.service" /etc/systemd/system/tinker-pages.service
systemctl daemon-reload
/usr/local/sbin/tinker-dev-sync
cat >/etc/tinker-pages.env <<'EOF'
TENKTS_API_URL=http://127.0.0.1:8787
PAGE_CACHE_SECONDS=30
REPORT_EMAIL=
TRUST_PROXY_HEADERS=1
PAGES_PORT=8792
EOF
chmod 644 /etc/tinker-pages.env

step "Backups (nightly 03:15 UTC)"
install -m 755 "$REPO/server/deploy/tenkts-backup.sh" /usr/local/sbin/tenkts-backup
cat >/etc/systemd/system/tenkts-backup.service <<'EOF'
[Unit]
Description=TenKts database backup
[Service]
Type=oneshot
User=tenkts
Group=tenkts
ExecStart=/usr/local/sbin/tenkts-backup
ProtectSystem=strict
ProtectHome=true
PrivateTmp=true
NoNewPrivileges=true
ReadWritePaths=/var/backups/tenkts /var/lib/tenkts
EOF
cat >/etc/systemd/system/tenkts-backup.timer <<'EOF'
[Unit]
Description=Nightly TenKts backup
[Timer]
OnCalendar=*-*-* 03:15:00
Persistent=true
RandomizedDelaySec=10m
[Install]
WantedBy=timers.target
EOF

step "Start services"
systemctl daemon-reload
systemctl enable tenkts-server tinker-pages tenkts-backup.timer >/dev/null
systemctl restart tenkts-server tinker-pages
systemctl start tenkts-backup.timer

step "nginx (HTTP only, port 80)"
rm -f /etc/nginx/sites-enabled/default
# Ubuntu 26.04 ships an active "server_tokens build;", older releases a commented "# server_tokens off;".
sed -i -E 's/^\s*#?\s*server_tokens\s+[a-z]+;.*/\tserver_tokens off;/' /etc/nginx/nginx.conf
cat >/etc/nginx/conf.d/00-hardening.conf <<'EOF'
limit_req_zone $binary_remote_addr zone=tk_auth:10m rate=10r/m;
limit_req_zone $binary_remote_addr zone=tk_api:10m rate=30r/s;
limit_conn_zone $binary_remote_addr zone=tk_conn:10m;
limit_req_zone $binary_remote_addr zone=tk_pages:10m rate=10r/s;
limit_req_zone $binary_remote_addr zone=tk_shared:10m rate=5r/s;
map $request_method $tk_shared_send_key { POST $binary_remote_addr; default ""; }
limit_req_zone $tk_shared_send_key zone=tk_shared_send:10m rate=20r/m;
limit_req_status 429;
EOF
cat >/etc/nginx/snippets/tenkts-proxy.conf <<'EOF'
proxy_pass http://127.0.0.1:8787;
proxy_http_version 1.1;
proxy_set_header Host $host;
proxy_set_header X-Real-IP $remote_addr;
proxy_set_header X-Forwarded-For $remote_addr;
proxy_set_header X-Forwarded-Proto $scheme;
proxy_read_timeout 120s;
EOF
cat >/etc/nginx/sites-available/tinker-dev <<'EOF'
server {
    listen 80 default_server; listen [::]:80 default_server;
    server_name _;
    access_log /var/log/nginx/tinker-dev.access.log;

    add_header X-Content-Type-Options nosniff always;
    add_header Referrer-Policy strict-origin-when-cross-origin always;

    root /srv/tinker/site/public;
    index index.html;
    autoindex off;
    client_max_body_size 64m;
    limit_conn tk_conn 40;

    # API (the app's api_url is http://<this host>)
    location ~ ^/v1/auth/(register|password|start|poll|confirm) {
        limit_req zone=tk_auth burst=10 nodelay;
        include /etc/nginx/snippets/tenkts-proxy.conf;
    }
    location /v1/ {
        limit_req zone=tk_api burst=60 nodelay;
        include /etc/nginx/snippets/tenkts-proxy.conf;
    }

    location ~* \.php$ { return 404; }
    location ~ /\. { deny all; }

    location /media/     { alias /srv/tinker/media/;           limit_except GET HEAD { deny all; } }
    location /downloads/ { alias /srv/tinker/media/downloads/; limit_except GET HEAD { deny all; } }
    location /videos/    { alias /srv/tinker/media/videos/;    limit_except GET HEAD { deny all; } }

    location / {
        limit_except GET HEAD { deny all; }
        try_files $uri $uri/ =404;
    }

    # Published apps: /<handle>/<name> (and /raw). Real files win.
    location ~ "^/[a-z0-9-]{3,30}/[A-Za-z0-9_-]{1,60}(/raw)?/?$" {
        try_files $uri @pages;
    }
    location @pages {
        limit_except GET HEAD { deny all; }
        limit_req zone=tk_pages burst=30 nodelay;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_pass http://127.0.0.1:8792;
        proxy_read_timeout 15s;
    }
    # A page's pictures, by SHA-256 (the service passes on the ones the page lists).
    location ~ "^/[a-z0-9-]{3,30}/[A-Za-z0-9_-]{1,60}/~f/[0-9a-f]{64}$" {
        limit_except GET HEAD { deny all; }
        limit_req zone=tk_pages burst=100 nodelay;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_pass http://127.0.0.1:8792;
        proxy_read_timeout 30s;
    }
    location ~ "^/[a-z0-9-]{3,30}/[A-Za-z0-9_-]{1,60}/shared/?$" {
        limit_except GET HEAD POST { deny all; }
        limit_req zone=tk_shared burst=20 nodelay;
        limit_req zone=tk_shared_send burst=10 nodelay;
        client_max_body_size 16k;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_pass http://127.0.0.1:8792;
        proxy_read_timeout 15s;
    }
    location /_tinker/ {
        add_header Cache-Control "public, max-age=3600";
        add_header X-Content-Type-Options nosniff;
    }
}
EOF
ln -sf /etc/nginx/sites-available/tinker-dev /etc/nginx/sites-enabled/tinker-dev
nginx -t && systemctl reload nginx

step "Checks"
# A reload returns before the new workers serve, so wait for nginx itself to answer.
for i in $(seq 1 20); do curl -fsS "http://$HOST/v1/health" >/dev/null 2>&1 && break; sleep 0.5; done
printf 'health via nginx: '; curl -fsS "http://$HOST/v1/health"; echo
printf 'site:             '; curl -s -o /dev/null -w '%{http_code}\n' "http://$HOST/"
systemctl is-active tenkts-server tinker-pages nginx | paste -sd' '
cat <<EOF

Done. Point the app at it in config.toml:
  [storage]
  mode = "api"
  api_url = "http://$HOST"
The first account registered becomes administrator. Add a model login with:
  sudo -u tenkts env TENKTS_SERVER_DATA=/var/lib/tenkts tinker-cli model-logins add <name> --provider <p> --model <m> --api-key -
EOF
