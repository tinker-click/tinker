#!/usr/bin/env python3
"""Set a tenkts-server's payments up from its Paddle account (docs/PADDLE-SETUP.md).

server-install.sh runs it at the end of an install. It is in the server bundle, so on
the server it is ~/tinker-server/current/paddle-sync.py. Run it as a user that can sudo:

    ./paddle-sync.py                  # read Paddle, show the changes, ask, save
    ./paddle-sync.py --dry-run        # only show what it would change
    ./paddle-sync.py --test           # then send a signed test webhook

It asks for one thing, the Paddle API key, at a hidden prompt (or reads
$PADDLE_API_KEY). Everything else comes from the account:

  plans        each active monthly USD price of an active product named "Tinker ..."
               ("Tinker Pro" -> key pro, name Pro, credit = the price)
  packs        each active one-time USD price of those products
               ($12 -> key usd-12, name $12, credit $12)
  webhook      the notification destination for <public url>/v1/paddle/webhook, and
               its secret; made, or given the events it lacks, if need be
  token        the client-side token: the one the server has, else one named
               "Tinker ...", else a new one
  payment link the account's default payment link, set to <public url>/pay

A price's or product's custom_data can override the derived values:
{"tinker_key": "...", "tinker_name": "...", "tinker_credit": "12.50"}, or
{"tinker": "skip"} to leave it out.

Changes to Paddle are asked about one by one (--yes says yes to all). The server
side is saved in one `tinker-cli billing setup`, all or nothing; it replaces the
plans and packs on sale with the ones found, and keeps each plan's model login.

The API key needs, to run this: product.read, price.read, notification_setting.read
and client_token.read and checkout_settings.read (and their .write to fix things),
notification_simulation.read/.write for --test. The server itself needs customer,
transaction and subscription read/write and customer_portal_session.write. With
--keep-server-key the key is only used to read Paddle and the server keeps its own,
so a broader setup key never ends up on the server.
"""

import argparse
import getpass
import json
import os
import re
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

EVENTS = [
    "transaction.completed",
    "subscription.created", "subscription.updated", "subscription.activated",
    "subscription.canceled", "subscription.past_due", "subscription.paused",
    "subscription.resumed", "subscription.trialing",
    "adjustment.created", "adjustment.updated",
]
API = {"sandbox": "https://sandbox-api.paddle.com", "live": "https://api.paddle.com"}


def die(msg):
    print(f"paddle-sync: {msg}", file=sys.stderr)
    sys.exit(1)


def say(msg=""):
    print(msg, flush=True)


# --- Paddle ------------------------------------------------------------------

class Paddle:
    def __init__(self, env, key):
        self.base, self.key = API[env], key

    def call(self, method, path, body=None, query=None):
        url = path if path.startswith("http") else self.base + path
        if query:
            url += "?" + urllib.parse.urlencode(query)
        req = urllib.request.Request(url, method=method, data=None if body is None else json.dumps(body).encode())
        req.add_header("Authorization", f"Bearer {self.key}")
        req.add_header("Content-Type", "application/json")
        req.add_header("User-Agent", "tinker-paddle-sync")
        try:
            with urllib.request.urlopen(req, timeout=30) as r:
                return json.load(r)
        except urllib.error.HTTPError as e:
            try:
                err = json.load(e).get("error", {})
            except Exception:
                err = {}
            code, detail = err.get("code", ""), err.get("detail", e.reason)
            hint = ""
            if e.code == 403:
                hint = " (the API key lacks a permission for this; see --help)"
            elif e.code == 401:
                hint = " (the API key is wrong, revoked or expired)"
            raise PaddleError(f"{method} {path}: {e.code} {code}: {detail}{hint}") from None
        except urllib.error.URLError as e:
            raise PaddleError(f"{method} {path}: {e.reason}") from None

    def list(self, path, query=None):
        out, page = [], self.call("GET", path, query=dict(query or {}, per_page=200))
        while True:
            out += page["data"]
            pg = page.get("meta", {}).get("pagination", {})
            if not pg.get("has_more") or not pg.get("next"):
                return out
            page = self.call("GET", pg["next"])


class PaddleError(Exception):
    pass


# --- the server --------------------------------------------------------------

class Server:
    def __init__(self, user, cli, data):
        self.base = ["sudo", "-u", user, cli, "--data", data]

    def run(self, *args, stdin=None):
        r = subprocess.run(self.base + list(args) + ["--json"], input=stdin, capture_output=True, text=True)
        if r.returncode:
            die(f"tinker-cli {' '.join(args)}: {(r.stderr or r.stdout).strip()}")
        return json.loads(r.stdout) if r.stdout.strip() else {}


def public_url_from_env_file():
    r = subprocess.run(["sudo", "cat", "/etc/tenkts/server.env"], capture_output=True, text=True)
    m = re.search(r"^TENKTS_SERVER_PUBLIC_URL=\"?([^\"\n]+)", r.stdout, re.M)
    return m.group(1) if m else None


def cents(text):
    """'$12.50', '12.5', '1250' (Paddle, cents) are read by the caller; this reads dollars."""
    t = str(text).strip().lstrip("$")
    d, _, c = t.partition(".")
    return int(d or 0) * 100 + int((c + "00")[:2] or 0)


def dollars(c):
    return f"{c // 100}" if c % 100 == 0 else f"{c // 100}.{c % 100:02d}"


# --- reading the catalog -----------------------------------------------------

def slug(text):
    return re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")


def read_catalog(paddle, prefix):
    plans, packs, skipped = [], [], []
    for prod in paddle.list("/products", {"status": "active", "include": "prices"}):
        if not prod["name"].startswith(prefix):
            continue
        pcd = prod.get("custom_data") or {}
        if pcd.get("tinker") == "skip":
            continue
        base = prod["name"][len(prefix):].strip() or prod["name"]
        for pr in prod.get("prices") or []:
            if pr["status"] != "active":
                continue
            cd = dict(pcd, **(pr.get("custom_data") or {}))
            what = f'{prod["name"]} / {pr.get("name") or pr["description"]} ({pr["id"]})'
            if cd.get("tinker") == "skip":
                continue
            up = pr["unit_price"]
            if up["currency_code"] != "USD":
                skipped.append(f"{what}: priced in {up['currency_code']}, the server counts credit in USD")
                continue
            amount = int(up["amount"])
            credit = cents(cd["tinker_credit"]) if "tinker_credit" in cd else amount
            q = pr.get("quantity") or {}
            if q.get("maximum", 1) != 1:
                skipped.append(f"{what}: quantity up to {q.get('maximum')}; the server buys one")
            cycle = pr.get("billing_cycle")
            if cycle is None:
                packs.append({"key": cd.get("tinker_key") or f"usd-{slug(dollars(amount))}",
                              "name": cd.get("tinker_name") or f"${dollars(amount)}",
                              "price_id": pr["id"], "credit": credit})
            elif cycle == {"interval": "month", "frequency": 1}:
                if pr.get("trial_period"):
                    skipped.append(f"{what}: has a trial; the server gives credit from the first payment")
                plans.append({"key": cd.get("tinker_key") or slug(base),
                              "name": cd.get("tinker_name") or base,
                              "price_id": pr["id"], "monthly_credit": credit})
            else:
                skipped.append(f"{what}: billed every {cycle['frequency']} {cycle['interval']}; plans are monthly")
    plans.sort(key=lambda p: p["monthly_credit"])
    packs.sort(key=lambda p: p["credit"])
    for kind, items in (("plan", plans), ("pack", packs)):
        seen = {}
        for it in items:
            if it["key"] in seen:
                die(f"two {kind}s have the key {it['key']} ({seen[it['key']]} and {it['price_id']}); "
                    f'give one a custom_data {{"tinker_key": "..."}}')
            seen[it["key"]] = it["price_id"]
    return plans, packs, skipped


# --- main --------------------------------------------------------------------

def ask(question, args):
    if args.dry_run:
        say(f"   would: {question}")
        return False
    if args.yes:
        say(f"   {question}: yes (--yes)")
        return True
    return input(f"   {question}? [y/N] ").strip().lower() in ("y", "yes")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--public-url", help="the server's address (default: TENKTS_SERVER_PUBLIC_URL in /etc/tenkts/server.env)")
    ap.add_argument("--user", default="tenkts", help="the service user (tenkts)")
    ap.add_argument("--cli", default="/usr/local/bin/tinker-cli")
    ap.add_argument("--data", default="/var/lib/tenkts", help="the service's data folder")
    ap.add_argument("--prefix", default="Tinker ", help='products whose name starts with this are sold ("Tinker ")')
    ap.add_argument("--model-login", help="the model login of every plan (default: keep each plan's, else the server's default)")
    ap.add_argument("--keep-server-key", action="store_true", help="use the key only to read Paddle; the server keeps its own")
    ap.add_argument("--dry-run", action="store_true", help="change nothing, in Paddle or on the server")
    ap.add_argument("--yes", action="store_true", help="make the Paddle changes without asking")
    ap.add_argument("--test", action="store_true", help="after saving, send a transaction.completed simulation and check the server took it")
    args = ap.parse_args()

    public = (args.public_url or public_url_from_env_file() or die("no --public-url, and none in /etc/tenkts/server.env")).rstrip("/")
    if not public.startswith("https://"):
        die(f"{public}: Paddle needs an https address")
    hook_url, pay_url = f"{public}/v1/paddle/webhook", f"{public}/pay"
    host = urllib.parse.urlparse(public).hostname
    server = Server(args.user, args.cli, args.data)
    if not os.access(args.cli, os.X_OK):
        die(f"no tinker-cli at {args.cli} (--cli)")

    key = os.environ.get("PADDLE_API_KEY") or getpass.getpass("Paddle API key (pdl_sdbx_apikey_... or pdl_live_apikey_...): ")
    key = key.strip()
    env = "sandbox" if key.startswith("pdl_sdbx_") else "live" if key.startswith("pdl_live_") else None
    if not env:
        die("that is not a Paddle API key (pdl_sdbx_... or pdl_live_...)" +
            (": it is a webhook secret" if key.startswith("pdl_ntfset_") else ""))
    paddle = Paddle(env, key)

    now = server.run("billing", "paddle")
    have = {s["setting"]: s["value"] for s in now.get("settings", [])}
    have_plans = {p["key"]: p for p in server.run("billing", "plans").get("plans", [])}
    have_packs = {p["key"]: p for p in server.run("billing", "packs").get("packs", [])}

    say(f"== {public}: Paddle {env}, {args.data} as {args.user}")
    try:
        # --- catalog
        say("\n== catalog")
        plans, packs, skipped = read_catalog(paddle, args.prefix)
        for p in plans:
            login = args.model_login if args.model_login is not None else have_plans.get(p["key"], {}).get("model_login") or ""
            p["model_login"] = login
            say(f"   plan {p['key']:<8} {p['name']:<10} ${dollars(p['monthly_credit'])}/month  {p['price_id']}"
                + (f"  login {login}" if login else ""))
        for p in packs:
            say(f"   pack {p['key']:<8} {p['name']:<10} ${dollars(p['credit'])}         {p['price_id']}")
        for s in skipped:
            say(f"   left out: {s}")
        if not plans and not packs:
            die(f'no active USD prices on products named "{args.prefix}..."; see --prefix')

        # --- notification destination
        say("\n== webhook")
        dests = paddle.list("/notification-settings")
        ours = [d for d in dests if d["type"] == "url" and d["destination"].rstrip("/") == hook_url]
        for d in dests:
            if d["type"] == "url" and d["active"] and d not in ours:
                say(f"   note: {d['id']} also gets this account's events, at {d['destination']}")
        dest = next((d for d in ours if d["active"]), ours[0] if ours else None)
        if dest is None:
            say(f"   no destination for {hook_url}")
            if ask(f"make one, with the {len(EVENTS)} events", args):
                dest = paddle.call("POST", "/notification-settings", {
                    "description": f"Tinker {host}", "type": "url", "destination": hook_url,
                    "subscribed_events": EVENTS, "traffic_source": "all"})["data"]
                say(f"   made {dest['id']}")
        else:
            subscribed = [e["name"] for e in dest.get("subscribed_events", [])]
            missing = [e for e in EVENTS if e not in subscribed]
            change = {}
            if not dest["active"]:
                change["active"] = True
            if missing:
                change["subscribed_events"] = subscribed + missing
            if dest.get("traffic_source") != "all":
                change["traffic_source"] = "all"
            say(f"   {dest['id']} \"{dest['description']}\": {len(subscribed)} events, traffic {dest.get('traffic_source')}"
                + ("" if dest["active"] else ", INACTIVE"))
            if missing:
                say(f"   missing: {', '.join(missing)}")
            if change and ask(f"update it ({', '.join(change)})", args):
                dest = paddle.call("PATCH", f"/notification-settings/{dest['id']}", change)["data"]
                say("   updated")
            elif not change:
                say("   all set")
        secret = (dest or {}).get("endpoint_secret_key") or ""

        # --- client-side token
        say("\n== client-side token")
        tokens = paddle.list("/client-tokens", {"status": "active"})
        token = (next((t for t in tokens if t["token"] == have.get("client-token")), None)
                 or next((t for t in tokens if t["name"].startswith(args.prefix.strip())), None))
        if token:
            say(f"   {token['id']} \"{token['name']}\"")
        else:
            say("   none for Tinker" + (f" ({len(tokens)} others)" if tokens else ""))
            if ask(f'make "Tinker {host} checkout"', args):
                token = paddle.call("POST", "/client-tokens", {"name": f"Tinker {host} checkout"})["data"]
                say(f"   made {token['id']}")

        # --- default payment link
        say("\n== default payment link")
        link = paddle.call("GET", "/settings/checkout-url")["data"].get("default_url")
        say(f"   {link or '(not set)'}")
        if link != pay_url:
            others = " (every checkout of this account opens it: one server per account)" if link else ""
            if ask(f"set it to {pay_url}{others}", args):
                paddle.call("PATCH", "/settings/checkout-url", {"default_url": pay_url})
                say("   set")
                link = pay_url
    except PaddleError as e:
        die(str(e))

    # --- what changes on the server
    setup = {"environment": env, "checkout_url": pay_url,
             "plans": [dict(p, monthly_credit=dollars(p["monthly_credit"])) for p in plans],
             "packs": [dict(p, credit=dollars(p["credit"])) for p in packs]}
    if token:
        setup["client_token"] = token["token"]
    if secret:
        setup["webhook_secret"] = secret
    if not args.keep_server_key:
        setup["api_key"] = key

    say("\n== the server")
    def tail(v):
        return f"…{v[-4:]}" if v else "(not set)"
    rows = [("environment", have.get("environment"), env),
            ("checkout-url", have.get("checkout-url"), pay_url),
            ("client-token", have.get("client-token"), setup.get("client_token", have.get("client-token"))),
            ("webhook-secret", have.get("webhook-secret"), tail(secret) if secret else have.get("webhook-secret")),
            ("api-key", have.get("api-key"), have.get("api-key") if args.keep_server_key else tail(key))]
    for name, old, new in rows:
        old = old or "(not set)"
        new = new or "(not set)"
        say(f"   {name:<15} {old}" + ("" if old == new else f"  ->  {new}"))
    for kind, old, new, credit in (("plan", have_plans, plans, "monthly_credit"), ("pack", have_packs, packs, "credit")):
        newk = {p["key"]: p for p in new}
        for k in sorted(set(old) | set(newk)):
            o, n = old.get(k), newk.get(k)
            if o and not n:
                say(f"   {kind} {k}: taken off sale")
            elif n and not o:
                say(f"   {kind} {k}: put on sale")
            elif o["price_id"] != n["price_id"] or cents(o[credit]) != n[credit] or o["name"] != n["name"] \
                    or (kind == "plan" and (o.get("model_login") or "") != n["model_login"]):
                say(f"   {kind} {k}: changed")
    if not secret:
        say("   note: no webhook secret from Paddle; the server can't take webhooks without one")
    if args.dry_run:
        say("\n(dry run: nothing saved)")
        return

    say("\n== saving")
    done = server.run("billing", "setup", "-", stdin=json.dumps(setup))
    del setup, key
    say(f"   {done.get('settings')} settings, {done.get('plans')} plans, {done.get('packs')} packs")
    if done.get("ready"):
        say("   ready: the server can take payments")
    else:
        say("   NOT ready: " + "; ".join(done.get("problems", [])))

    # --- checks
    say("\n== routes")
    def code(url, data=None):
        try:
            with urllib.request.urlopen(urllib.request.Request(url, data=data, method="POST" if data else "GET"), timeout=15) as r:
                return r.status
        except urllib.error.HTTPError as e:
            return e.code
        except urllib.error.URLError as e:
            return f"unreachable: {e.reason}"
    for path, want, data in (("/v1/health", 200, None), ("/pay", 200, None), ("/v1/paddle/webhook", 401, b"{}")):
        got = code(public + path, data)
        hint = ""
        if path == "/pay" and got == 404:
            hint = "  nginx doesn't pass /pay and /billing to the server (run server-install.sh again)"
        if path.endswith("webhook") and got == 503:
            hint = "  no webhook secret in this database: is --data the service's folder?"
        say(f"   {path:<20} {got} (want {want}){'' if got == want else ' <- ' + hint.strip() if hint else ''}")

    if args.test and dest:
        say("\n== test webhook")
        try:
            sim = next((s for s in paddle.list("/simulations")
                        if s.get("notification_setting_id") == dest["id"] and s.get("type") == "transaction.completed"
                        and s.get("name") == "Tinker sync check" and s.get("status") == "active"), None)
            if sim is None:
                sim = paddle.call("POST", "/simulations", {"notification_setting_id": dest["id"],
                                                          "name": "Tinker sync check",
                                                          "type": "transaction.completed"})["data"]
            run = paddle.call("POST", f"/simulations/{sim['id']}/runs")["data"]
            for _ in range(20):
                time.sleep(2)
                events = paddle.list(f"/simulations/{sim['id']}/runs/{run['id']}/events")
                if events and all(e["status"] != "pending" for e in events):
                    break
            for e in events:
                status = (e.get("response") or {}).get("status_code")
                say(f"   {e['event_type']}: {e['status']}, the server answered {status} (want 200)")
            if not events:
                say("   no event delivered yet; see Events > Notifications in the dashboard")
            say(f"   /v1/health afterwards: {code(public + '/v1/health')}")
        except PaddleError as e:
            say(f"   could not run the simulation: {e}")


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        sys.exit(130)
