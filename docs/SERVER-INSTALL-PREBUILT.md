# Installing the server from prebuilt binaries

How to put the Tinker server on a brand new Ubuntu 26.04 machine **without compiling anything there**.
The binaries are built on your own machine, packed into a bundle, uploaded over ssh and installed.
One command does each job:

```bash
server/deploy/push.sh install  ubuntu@SERVER     # first time: build, upload, prepare, install
server/deploy/push.sh update   ubuntu@SERVER     # later: build, upload, swap the binaries, health check
```

What gets installed is the same as production (`SERVER-SETUP.md` describes it in full): `tenkts-server`
behind nginx with Let's Encrypt, `tinker-cli`, `tinker-tui` and `tinker-site-tui` (with their
launchers in `~/tinker-server`), the GUN super node (`tinker-gun`,
for shared page data and group chats, at `wss://<site>/gun`), the tinker.click site with its
auto-deploy, the two Python services (`tinker-pages`, `tinker-subscribe`), ufw, fail2ban, automatic
updates and nightly backups. Only the way the binaries arrive is different.

---

## 1. Before you start

**The server**

- A fresh **Ubuntu 26.04** (x86_64) VPS. 2 vCPU and 4 GB RAM is plenty; without compiling, no swap is
  needed.
- A login user with sudo (the cloud image's `ubuntu` with passwordless sudo is ideal) that your ssh key
  opens: `ssh ubuntu@SERVER true` must work without a password.
- The provider's firewall (in its control panel) lets in TCP **22, 80 and 443**.
- **DNS**: A records for the API hostname (e.g. `app.tinker.click`), the site (`tinker.click`) and
  `www.` of the site, pointing at the server's IP. If DNS is not ready, you can still run the install:
  it stops before the certificates and you run it again later (section 4).

**This machine (the build machine)**

- This repository, with Rust (`cargo`), Node.js with `npm` (to fetch gun-node's modules), and `binutils` (for the glibc check: `sudo apt install binutils`).
- The **same Ubuntu release as the server or older**. The binaries link against the build machine's
  glibc; a binary built on a newer system does not start on an older one. The bundle records the glibc
  it needs, and the server refuses a bundle it cannot run, before installing anything. Building on
  26.04 for a 26.04 server is fine. For an older server, build in a container of its release
  (`docs/Build_for_Ubuntu_22.04.txt` shows the distrobox way; build with
  `cargo build --release --locked -p tenkts-server -p tinker-tui -p tinker-site-tui`, then
  `server/deploy/make-bundle.sh --no-build`).
- To set up a **new site deploy key** without signing in to GitHub on the server, `gh` signed in here.

**Decide first:** is this a **new, empty instance**, or a **clone** of an existing server (copies its
database, keys, site media and optionally certificates)? See `SERVER-SETUP.md`, section 0.

---

## 2. Install

From the repository on this machine:

```bash
server/deploy/push.sh install ubuntu@SERVER
```

It does, in order:

1. **Builds** `tenkts-server`, `tinker-cli`, `tinker-tui` and `tinker-site-tui` in release mode and packs them
   (`server/deploy/make-bundle.sh`) into `dist/server/tinker-server-<version>-<commit>.tar.gz`, with
   the GUN super node (`gun-node/` and the rules it imports from `ui/js/data/`, its production
   `node_modules` installed here by `npm ci`), the unit files, the backup script, the server-side
   scripts, the TUI launchers (`run-tui.sh`, `run-tui-admin.sh`, `run-site-tui.sh`), `BUILD-INFO` and
   `SHA256SUMS`.
2. **Uploads** it to `~/tinker-server/releases/<bundle>/` on the server, checks the checksums and
   points `~/tinker-server/current` at it.
3. Runs **`prep.sh`** there (asks nothing): waits for cloud-init, upgrades the system, installs the
   runtime packages (nginx, certbot, fail2ban, ufw, sqlite3, git, python3, nodejs, chrony, ...: no
   compiler, no Rust, no npm), and checks that the binaries and the super node run on this machine.
4. Runs **`server-install.sh`** there: accounts and folders, the binaries in `/usr/local/bin`,
   `/etc/tenkts/server.env`, the hardened systemd service, the GUN super node (code in
   `/opt/tinker-gun`, store in `/var/lib/tinker-gun`, a new control token shared with tenkts-server,
   weekly compaction), the site checkout and auto-deploy, the Python services, backups, firewall,
   fail2ban, certificates, nginx (with `/gun` on the site), and a final round of checks.

### What it asks

`server-install.sh` asks these the first time, and keeps the answers in `~/.tinker-install.env` on the
server (no secrets in it):

| Question | New instance | Clone |
|---|---|---|
| ssh address of the server to clone | `-` | e.g. `ubuntu@OLD_IP` |
| Main API hostname | yours | same as the old one |
| Second API hostname | `-` | `tenkts.gepsoft.com` on production |
| Website hostname | yours | same |
| Let's Encrypt email | yours | same |
| Who may sign up (`TENKTS_SERVER_ALLOW`) | `*`, a list of emails, or `@domain` | same |
| Role of new accounts | `user` (see the warning it prints) | same |

To answer in advance, copy `server/deploy/install.env.example`, fill it in and pass it:

```bash
cp server/deploy/install.env.example ~/tinker-new-server.env    # edit it
server/deploy/push.sh --answers ~/tinker-new-server.env install ubuntu@SERVER
```

Later it may also ask you to:

- **Add the site deploy key** (new instance): the server makes a key that GitHub must accept, read-only,
  on `tinker-click/tinker-click-site`. It prints the key and the command that adds it from **this** machine
  with your `gh` login. Run that in another terminal (or paste the key in the repo's Settings →
  Deploy keys), then press Enter.
- **Add a model login** (new instance): the provider, model and API key people's apps will use. The key
  is typed without being shown and stored encrypted in the database. You can skip this and add it later
  (section 6).
- **Set up payments**: the Paddle account's API key, typed without being shown. With it, `paddle-sync.py`
  reads the catalog, the webhook and its secret, the checkout token and the payment link from Paddle,
  fixes in Paddle what points elsewhere (asking first; `PADDLE='yes'` in the answers file doesn't ask),
  saves it all and sends a test webhook. Only the catalog and the key are made in Paddle beforehand
  (`docs/PADDLE-SETUP.md`, section 5). Enter skips it; later, on the server:
  `~/tinker-server/current/paddle-sync.py`.

### Cloning an existing server

Forward your ssh agent so the new server can reach the old one with your key:

```bash
server/deploy/push.sh -A install ubuntu@NEW_SERVER
```

and give the old server's address at the first question. The old server keeps running. If it runs a
super node, its `/etc/tinker-gun.env` and store (`/var/lib/tinker-gun`, with the arbiter key) come
too. For the final
cut-over, stop `tenkts-server` on the old one, run the install again (section 4) and answer **y** to
replacing the database, then move DNS. `SERVER-SETUP.md`, section 14, has the full procedure.

---

## 3. When it finishes

The last screen lists checks (`ok` / `FAIL`). All `ok` means it is installed and answering on HTTPS.
Then:

1. **Register your account** in the app, pointed at the new server (step 2). The first account
   becomes an administrator.
2. **Point the app at it** if it is not the default `https://app.tinker.click`: in `config.toml`,
   `[storage] mode = "api"` and `api_url = "https://YOUR_API_HOST"`.
3. **Upload the site media** (installers, videos) that a new instance does not have:
   ```bash
   rsync -a --info=progress2 ./downloads/ ubuntu@SERVER:/srv/tinker/media/downloads/
   rsync -a --info=progress2 ./videos/    ubuntu@SERVER:/srv/tinker/media/videos/
   ```
4. **Copy backups off the machine.** The nightly ones stay on the same disk:
   `/var/backups/tenkts/` and, once, `/var/lib/tenkts/model-logins.key` (without it the stored API keys
   cannot be read), and `/var/lib/tinker-gun` (the super node's store and arbiter key).
5. If `prep.sh` said the upgrade **wants a reboot**, reboot now: `ssh ubuntu@SERVER sudo reboot`.
   Everything starts again on its own.

---

## 4. Running it again

Every step is safe to repeat: what is already in place is skipped, and nothing that exists is
overwritten without asking. To run the installer again with the bundle already on the server (no
build, no upload):

```bash
server/deploy/push.sh --no-upload install ubuntu@SERVER
```

That is the usual way to finish when DNS was not ready the first time. The installer then stops with
"No certificate yet for: ..." and exit code 2, and push.sh prints this command. To change an answer,
delete `~/.tinker-install.env` on the server (or upload a new one with `--answers`) and run it again.

---

## 5. Updating

```bash
server/deploy/push.sh update ubuntu@SERVER
```

This builds, uploads, and runs `update.sh` from the new bundle on the server, which:

- checks the bundle (architecture, glibc, checksums) and warns if it is older than what runs,
- makes a database backup first (`tenkts-backup`) and stops if that fails,
- keeps the running binaries as `/usr/local/bin/*.previous` and installs the new ones,
- refreshes the unit file and the backup script if they changed,
- updates the GUN super node in `/opt/tinker-gun` if its code changed (the old code is kept in
  `/opt/tinker-gun.previous` and put back if the new one does not answer),
- restarts `tenkts-server` and waits for `/v1/health`. **If it does not answer, the previous binaries
  are put back and restarted by themselves.**

Other commands:

```bash
server/deploy/push.sh status   ubuntu@SERVER     # bundle, installed and previous versions, services, health
server/deploy/push.sh rollback ubuntu@SERVER     # put the *.previous binaries back by hand
server/deploy/push.sh upload   ubuntu@SERVER     # build and upload only; run ~/tinker-server/current/update.sh there later
server/deploy/push.sh --bundle dist/server/tinker-server-0.9.1-abc1234.tar.gz update ubuntu@SERVER   # a bundle made earlier
```

Extra ssh options (another port, another key) go in `TINKER_SSH_OPTS`:
`TINKER_SSH_OPTS="-p 2222 -i ~/.ssh/vps" server/deploy/push.sh update ubuntu@SERVER`.

The website itself (`/srv/tinker/site`) is not part of the bundle: it updates itself from GitHub
within about 2 minutes of a push to `main` (the `tinker-deploy` timer).

### Updates that need a step by hand

`update.sh` never changes nginx. Running the installer again does, but it writes each nginx site
file anew, so anything changed there by hand since is lost. When a release changes nginx, the
change is listed here and is done by hand on each server installed before it. Newer installs
already have it.

#### 2026-11-18: pictures of published pages (`/~f/`)

From this release the server keeps a published page's pictures apart from its HTML, named by the
SHA-256 of their bytes (`server/src/auth/site_files.rs`), and the site serves them at
`https://<site>/<handle>/<name>/~f/<sha256>` through `tinker-pages` (the site repo's
`service/nginx-pages.conf`). Without the location below, those addresses fall through to the
site's static files and answer 404, so the pictures on new pages are broken.

Nothing changes on the API host: its `location /v1/` already passes the new upload routes on
(`POST /v1/site/files/missing`, `PUT /v1/site/files/<sha256>`, at most 10 MB each, within its
`client_max_body_size 64m`).

1. Save the location to a file (it goes in the site's `server { listen 443 ... }` block):

   ```bash
   cat > /tmp/tinker-pictures.conf <<'EOF'
       # A page's pictures, by the SHA-256 of their bytes: the service passes on the ones the page
       # lists, from the Tinker server. A gallery asks for many at once, so the burst is larger.
       location ~ "^/[a-z0-9-]{3,30}/[A-Za-z0-9_-]{1,60}/~f/[0-9a-f]{64}$" {
           limit_except GET HEAD { deny all; }
           limit_req zone=tk_pages burst=100 nodelay;
           add_header Strict-Transport-Security "max-age=63072000; includeSubDomains" always;
           proxy_set_header X-Real-IP $remote_addr;
           proxy_pass http://127.0.0.1:8792;
           proxy_read_timeout 30s;
       }

   EOF
   ```

2. Back up the site file and put the location in front of the shared-data one, if it is not there yet:

   ```bash
   F=/etc/nginx/sites-available/tinker-site
   B=$F.bak-$(date +%Y%m%d%H%M%S)
   if grep -q '/~f/' "$F"; then echo "already there"; else
     sudo cp -p "$F" "$B" &&
     sudo awk -v f=/tmp/tinker-pictures.conf \
       '/# A page.s shared data \(bookings/ && !d {while ((getline l < f) > 0) print l; d=1} {print}' \
       "$B" | sudo tee "$F" >/dev/null &&
     grep -c '/~f/' "$F"     # 1; 0 means the anchor comment was not found: edit the file by hand
   fi
   ```

   If the file has no `# A page's shared data (bookings ...` comment, paste the block by hand before
   `location ~ "^/[a-z0-9-]{3,30}/[A-Za-z0-9_-]{1,60}/shared/?$"`. It does not need to come first: no
   other location matches `/~f/`.

3. Test and reload, or put the backup back:

   ```bash
   sudo nginx -t && sudo systemctl reload nginx || { sudo cp -p "$B" "$F"; echo "restored"; }
   ```

4. **Verify:** a picture no page lists is now answered by `tinker-pages`, which sends `no-store`
   (nginx's own 404 sends no `Cache-Control`); anything but GET and HEAD is refused:

   ```bash
   Z=$(printf '0%.0s' {1..64})
   curl -s -D - -o /dev/null https://<site>/nobody/nothing/~f/$Z | grep -i '^HTTP\|^cache-control'   # 404, no-store
   curl -s -o /dev/null -w '%{http_code}\n' -X POST https://<site>/nobody/nothing/~f/$Z              # 403
   ```

5. The site checkout must be at tinker-click-site `930e874` or later (`tinker-deploy` brings it within
   2 minutes of a push), and `tenkts-server` must be this release (`push.sh update`). The order does not
   matter: until both are in place, apps put pictures inside the page as before, and a server that
   answers 404 or 405 to `/v1/site/files/missing` (an older one) is treated that way by the apps.
   Pages published earlier keep their pictures inside them and need nothing.

Rollback: `sudo cp -p "$B" /etc/nginx/sites-available/tinker-site && sudo nginx -t && sudo systemctl reload nginx`.

---

## 6. On the server afterwards

```bash
systemctl status tenkts-server tinker-gun tinker-pages tinker-subscribe nginx
journalctl -u tenkts-server -f
journalctl -u tinker-gun -f
curl -s http://127.0.0.1:8787/v1/health          # gun_arbiter set: tenkts-server reaches the super node
sudo sh -c '. /etc/tinker-gun.env; curl -s -H "Authorization: Bearer $TINKER_GUN_CONTROL_TOKEN" http://127.0.0.1:8766/stats'

export A='sudo -u tenkts env TENKTS_SERVER_DATA=/var/lib/tenkts'
$A tinker-cli users
$A tinker-cli model-logins list
printf '%s' "$KEY" | $A tinker-cli model-logins add NAME --provider anthropic --model MODEL --api-key -
~/tinker-server/run-tui-admin.sh                 # the server's terminal UI, as you (journal, services)
~/tinker-server/run-tui.sh                       # the same, all of it as tenkts
~/tinker-server/run-site-tui.sh                  # the site: nginx, services, pulls, errors, visitors
sudo systemctl start tenkts-backup.service       # a backup now
```

More in `SERVER-SETUP.md`, section 15, and `docs/SERVER.md` (sign-in with Google, GitHub and Apple,
email, payments, every `TENKTS_SERVER_*` setting in `/etc/tenkts/server.env`; restart
`tenkts-server` after editing it).

### Where things are

| What | Where |
|---|---|
| Uploaded bundles (newest 5) | `~/tinker-server/releases/`, `~/tinker-server/current` |
| Binaries | `/usr/local/bin/tenkts-server`, `tinker-cli`, `tinker-tui`, `tinker-site-tui` (+ `.previous`) |
| TUI launchers | `~/tinker-server/run-tui.sh`, `run-tui-admin.sh`, `run-site-tui.sh` (refreshed by every update) |
| Settings | `/etc/tenkts/server.env` (`root:tenkts 640`), `/etc/tinker-gun.env` (`root:tinkergun 640`) |
| GUN super node | code `/opt/tinker-gun`, store `/var/lib/tinker-gun` (back it up too: it holds the arbiter key) |
| Data | `/var/lib/tenkts/tinker.sqlite`, `/var/lib/tenkts/model-logins.key` |
| Backups | `/var/backups/tenkts/<date>/tinker.sqlite` (14 days) |
| Site | `/srv/tinker/site` (git, auto-pulled), media in `/srv/tinker/media` |
| nginx sites | `/etc/nginx/sites-available/{tenkts,tenkts-tinker,tinker-site}` |

---

## 7. Troubleshooting

- **"The binaries need glibc X, this machine has Y"**: the build machine is newer than the server.
  Build on the server's release (section 1).
- **"do not match SHA256SUMS"**: the upload was cut off. Run the same push.sh command again.
- **The installer stops at the certificates**: a name does not resolve to the server yet, or the
  provider's firewall blocks port 80. Check with `getent hosts app.example.com` on the server, then
  section 4.
- **tenkts-server does not start**: `journalctl -u tenkts-server -n 50`. A wrong line in
  `/etc/tenkts/server.env` is the usual cause.
- **tinker-gun does not start**: `journalctl -u tinker-gun -n 30`. The token in `/etc/tinker-gun.env`
  must equal `TENKTS_GUN_CONTROL_TOKEN` in `/etc/tenkts/server.env` (the installer warns if not).
- **Published pages show no shared data**: the site on `main` must be the release that serves pages
  from GUN (`public/_tinker/gun-visitor.js`); the installer warns when it is missing.
- **tinker-deploy fails**: the deploy key is not on GitHub, or not on the right repository:
  `journalctl -u tinker-deploy -n 30`.

## 8. Not covered here

- `tinker-site-tui` (`run-site-tui.sh`).
- Off-machine backups (section 3, step 4).
