# Deployment in containers

Status: design, with the files for stages 0 and 1 in `deploy/containers/` (2026-11-24). Tested
on one computer with a self-signed certificate: both images build, and through nginx the API, the
site, published apps, the sign-up form and the `/gun` WebSocket answer; the API reaches the super
node's control API; and sign-in attempts are counted per visitor when nginx forwards them, per
container otherwise. Not tried yet: behind Cloudflare, `site-sync` with the deploy key, Litestream
with R2.

This is `DEPLOYMENT-SCALING.md` packaged in containers: the same goals (keep costs down, scale out
quickly), the same three stages, and the same reasons for them, which that document explains. What
changes is how each machine is set up: Docker Compose on one machine for stages 0 and 1, Docker
Swarm across a few for stage 2, the same compose file throughout. No Kubernetes, for the reasons in
`DEPLOYMENT-SCALING.md`, section 6.

What containers give us: a machine is set up by copying a folder and running one command, an update
is a new image (and a rollback the previous tag), every service runs with only its own files, and
stage 2 needs no new tools.

## 1. The files

| File in `deploy/containers/` | What it is |
|---|---|
| `tenkts-server.Dockerfile` | `tenkts-server`, `tinker-cli` and `tinker-tui`, built from the workspace; Debian slim, user `tenkts`, data in `/var/lib/tenkts` |
| `gun-node.Dockerfile` | The super node, with the two files it shares with the apps (`ui/js/data/`) |
| `compose.yaml` | Every service of today's machine, and two optional profiles: `site` (the website checkout) and `backup` (Litestream) |
| `nginx/` | The nginx of `SERVER-SETUP.md` 11, for containers: Cloudflare's addresses trusted for the visitor's address, an origin certificate, upstreams by service name |
| `site-sync.sh` | What `tinker-deploy` does: the site checkout kept equal to `origin/main`, every two minutes |
| `site-service.sh` | Runs `pages` and `subscribe` from the site checkout, and starts each again when the checkout's service code changes (what `tinker-install-services` does after a pull) |
| `litestream.yml` | Every change to `tinker.sqlite` streamed to R2 |
| `*.env.example` | One per service; copied to `*.env` and filled in on the machine (never committed) |
| `refresh-cloudflare-ips.sh` | Rewrites the list of Cloudflare's addresses nginx trusts |

Two changes in the code make this work:

- **`TENKTS_SERVER_TRUSTED_PROXIES`** (`server/src/lib.rs`): networks whose connections may say who
  they forward (`X-Forwarded-For`). Before, only a proxy on the same machine (loopback) was trusted;
  in containers nginx connects from another address, and every visitor would have counted as nginx.
  Compose sets it to nginx's fixed address on the compose network.
- **`TINKER_GUN_HOST` and `TINKER_GUN_CONTROL_HOST`** (`gun-node/src/main.js`): the addresses the
  relay and its control API listen on, 127.0.0.1 unless set. The image sets both to every address of
  the container; only the relay is reached from outside, through nginx, and the control API keeps
  its token.

`tinker-pages` and `tinker-subscribe` need no image of their own: they are stdlib Python, so they run
from the site checkout in the stock `python` image. They share nginx's network (`network_mode:
service:nginx`), so they listen on 127.0.0.1 as they do today and nginx reaches them there.

## 2. Stage 0: do now

```mermaid
flowchart TB
    clients["Apps and browsers"] --> cf["Cloudflare (free plan)<br/>DNS, TLS, site and page cache, limits"]
    cf -->|downloads| r2["Cloudflare R2<br/>downloads, backups"]
    cf --> nginx
    subgraph vps["One VPS: Docker Compose"]
        nginx["nginx container<br/>origin certificate"]
        nginx --> api["api<br/>tenkts-server"]
        nginx --> gun["gun<br/>super node"]
        nginx --> py["pages, subscribe<br/>share nginx's network"]
        sync["site-sync"] -.->|site volume| nginx
        api --- vol[("tenkts volume<br/>tinker.sqlite")]
        lite["litestream"] --- vol
    end
    lite -->|every change| r2
    api -->|hard spend caps| models["Model providers"]
```

Everything in `DEPLOYMENT-SCALING.md` stage 0 still applies (R2 for downloads, limits on model
spend, alerts); in containers it is:

1. **Install Docker** on the VPS (Docker's apt repository, with the Compose plugin), and copy
   `deploy/containers/` there, or check out the repository.
2. **TLS**: a Cloudflare origin certificate (SSL/TLS > Origin Server) in `tls/origin.pem` and
   `tls/origin.key`, with Cloudflare's mode set to Full (strict). certbot is no longer needed.
3. **Settings**: copy each `*.env.example` to `*.env` and fill it in from `/etc/tenkts/server.env`,
   `/etc/tinker-gun.env`, `/etc/tinker-pages.env` and `/etc/tinker-subscribe.env`. On a new host
   there are no such files: each example says what its settings mean. The site's deploy key goes in
   `secrets/site-deploy-key`.
4. **Data**: stop the services, then copy the database (with `sqlite3 .backup`), `model-logins.key`,
   the super node's folder and the media into the volumes (section 5).
5. **Start**: `docker compose --profile site --profile backup up -d --build`.
6. **Firewall**: only 22, 80 and 443 open, as now. Once Cloudflare is in front, 80 and 443 can be
   limited to Cloudflare's addresses.

At start the API warns that it listens on `0.0.0.0` without HTTPS. Here that address is the
compose network, which only the other containers are on (its port is not published), and TLS is
nginx's: the warning can be ignored.

Day to day:

```sh
docker compose ps                                   # what runs, and its health
docker compose logs -f api                          # the server's log
docker compose exec api tinker-cli errors summary   # the admin CLI, as the tenkts user
docker compose exec api tinker-tui                  # the terminal UI
docker compose up -d --build api                    # update the server from this checkout
docker compose logs pages subscribe                 # the site's services; they restart on new code by themselves
```

The images can also be built elsewhere and pushed to a registry (GitHub's: `REGISTRY=ghcr.io/tinker-click`,
`TAG=<version>`), so the VPS never compiles: `docker compose pull && docker compose up -d`.

## 3. Stage 1: a spike

```mermaid
flowchart TB
    clients["Apps and browsers"] --> cf["Cloudflare<br/>DNS switch to the new machine"]
    cf --> nginx
    cf -->|gun.tinker.click| gnginx
    subgraph big["Larger VPS: the same compose file"]
        nginx["nginx"]
        nginx --> api["api<br/>restored from R2"]
        nginx --> py["pages, subscribe"]
        sync["site-sync"]
    end
    subgraph gunvm["GUN VM: Compose, gun only"]
        gnginx["nginx"] --> relays["Read-only relays<br/>(to be written)"]
        relays --> super["gun<br/>super node"]
    end
    api -->|private network, :8766| super
```

1. **Scale up**: a larger VPS, Docker installed, the same folder and `*.env` files; restore the
   database from R2 (`litestream.yml` says how) and start. Then switch DNS. Nothing in the files
   changes.
2. **The super node on its own VM**: the same compose file with only `gun` and `nginx` started
   (`docker compose up -d gun nginx`), and nginx answering for a hostname of its own,
   `gun.tinker.click`, instead of `/gun` on `tinker.click`: Cloudflare cannot send one path of a
   hostname to another machine on the free plan. Then on the main machine:
   - `TENKTS_GUN_RELAY=wss://gun.tinker.click/gun` (clients get it from `/v1/health`; the apps need
     no change);
   - `TENKTS_GUN_CONTROL=http://<GUN VM's private address>:8766`, with the control port published on
     the private network only (`ports: ["10.0.0.2:8766:8766"]` on the GUN VM);
   - the `gun` service and the `/gun` location removed.
3. **Read-only relays**: more relay containers in front of the super node. GUN can peer them, but
   the super node has no mode for this yet: it is the mirror node of `GUN-SHARED-DATA-DESIGN.md`,
   still to be written.

## 4. Stage 2: several machines, with Swarm

```mermaid
flowchart TB
    clients["Apps and browsers"] --> lb["Cloudflare with load balancer<br/>health checks, sticky /web, site cache"]
    subgraph swarm["Docker Swarm: one stack"]
        lb --> edge["nginx, one per node<br/>routing mesh"]
        edge --> api["api service<br/>N replicas"]
        site["Site node<br/>site, pages, subscribe"]
        gun["gun node<br/>super node, relays"]
    end
    lb -->|tinker.click| site
    lb -->|gun.tinker.click| gun
    api --> db[("Managed Postgres<br/>libraries, accounts, holds, sign-ins, leases")]
    api --> gun
    site -->|/v1/site through the balancer| lb
```

Swarm reads the same compose format and adds what several machines need: services with replicas
spread over the nodes, rolling updates (`update_config`), a routing mesh so any node answers on the
published ports, an encrypted overlay network between nodes, and secrets kept by the cluster. Three
small VPSes as managers (which also run work) are enough for a long time.

**Before it can run several `api` replicas**, the server database of `DEPLOYMENT-SCALING.md` 5.2 must
exist: SQLite lives on one machine, and an `api` replica on another node cannot open it. Until then a
Swarm can run one `api` replica pinned to the node that holds its volume, which gains nothing over
Compose. What several processes must agree on is already in the database (that document, 5.1).

The stack differs from `compose.yaml` in a few places:

```yaml
services:
  api:
    image: ghcr.io/tinker-click/tenkts-server:${TAG}   # Swarm does not build: images come from a registry
    environment:
      TENKTS_SERVER_TRUSTED_PROXIES: 10.0.9.0/24        # the overlay network nginx is on
      TENKTS_DATABASE_URL_FILE: /run/secrets/database_url   # DATABASE-BACKENDS-DESIGN.md, once it exists
    secrets: [database_url, server_secret]
    deploy:
      replicas: 3
      update_config: { parallelism: 1, order: start-first, failure_action: rollback }
      resources: { limits: { memory: 1g } }
  nginx:
    deploy:
      mode: global                                      # one per node, behind the routing mesh
  site:                                                 # nginx, pages, subscribe, site-sync
    deploy:
      placement: { constraints: [node.labels.role == site] }
  gun:
    deploy:
      placement: { constraints: [node.labels.role == gun] }   # its volume is on that node
networks:
  tinker:
    driver: overlay
    attachable: true
    ipam: { config: [{ subnet: 10.0.9.0/24 }] }
```

- `network_mode: service:nginx` is not available in Swarm, so on the site node `pages` and
  `subscribe` listen on the overlay network instead (`LISTEN_HOST=0.0.0.0`, which both already
  read), and nginx reaches them by name.
- `tinker-pages` reads published pages through the load balancer (`TENKTS_API_URL=https://app.tinker.click`),
  so the site node's address must be in `TENKTS_SERVER_TRUSTED_PROXIES` too, or its visitors share
  one per-address limit.
- Tinker for the web keeps its sessions in the replica that started them: the load balancer keeps a
  visitor on one replica for `/web` (`DEPLOYMENT-SCALING.md` 5.3).
- The background jobs need no placement: each takes its lease in the database.

## 5. Moving today's machine into containers

On the current VPS, with a maintenance window of a few minutes:

```sh
cd /opt/tinker/deploy/containers               # wherever the folder is
docker compose create                           # makes the volumes
sudo systemctl stop tenkts-server tinker-gun tinker-pages tinker-subscribe
sudo -u tenkts sqlite3 /var/lib/tenkts/tinker.sqlite ".backup /tmp/tinker.sqlite"
v=$(docker volume inspect -f '{{.Mountpoint}}' tinker_tenkts)
sudo install -o 10001 -g 10001 -m 600 /tmp/tinker.sqlite /var/lib/tenkts/model-logins.key "$v"/
g=$(docker volume inspect -f '{{.Mountpoint}}' tinker_gun)
sudo cp -a /var/lib/tinker-gun/. "$g"/ && sudo chown -R 1000:1000 "$g"   # the image's node user
m=$(docker volume inspect -f '{{.Mountpoint}}' tinker_media)
sudo cp -a /srv/tinker/media/. "$m"/
sudo systemctl stop nginx && sudo systemctl disable nginx tenkts-server tinker-gun tinker-pages tinker-subscribe tinker-deploy.timer
docker compose --profile site --profile backup up -d
curl -fsS https://app.tinker.click/v1/health
```

To go back: `docker compose down`, then start the systemd services again; their data was not
touched (the copies went into the volumes).

## 6. Costs

Containers cost nothing in themselves: the same VPS, the same Cloudflare and R2 as
`DEPLOYMENT-SCALING.md`. What is new:

- Docker uses a few hundred MB of memory and disk on each machine.
- A registry for the images: GitHub's, within the storage of the GitHub plan; or none, building on
  the machine as today.
- Stage 2 is three small VPSes for the Swarm instead of one large one, plus the managed database.

## 7. Open items

- The read-only GUN relays (stage 1, step 3) are not written yet.
- The weekly compaction of the super node's store (`tinker-gun-compact.timer`) becomes a cron job on
  the host: `docker compose stop gun`, `docker compose run --rm --entrypoint node gun src/compact.js`,
  `docker compose start gun`.
- The super node's folder is not backed up continuously: Litestream covers the database only. A
  nightly copy of the `gun` volume to R2 (with `rclone`) closes it.
- `tinker-cli` and `tinker-tui` open the same database as the server inside its container; that is
  safe (5.1 of `DEPLOYMENT-SCALING.md`), but they must run with `docker compose exec api`, not from
  the host.
