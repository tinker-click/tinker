"""Set up a fresh tenkts-server for the iOS UI tests (ios/README.md, "UI tests").

    python3 seed.py accounts|apps <server url> <tester email> <tester password> <sharer email> <sharer password>

`accounts` registers both accounts (new ones may not make apps until
`tenkts-server role` gives them a role); `apps` then gives the tester the
apps the tests open (from apps/) and a stored file, and has the sharer make "Shared Timer"
public, and sends the tester two private apps (their inbox). Both can run again.
"""
import base64
import json
import pathlib
import sys
import urllib.error
import urllib.request

HERE = pathlib.Path(__file__).resolve().parent

# file in apps/ → (title, the request it was built from)
TESTER_APPS = {
    "counter.html": ("Counter", "a counter"),
    "broken-counter.html": ("Broken counter", "a broken thing with an error"),
    "tall-layout.html": ("Tall layout", "a tall layout test"),
    "locked-layout.html": ("Locked layout", "a locked layout test"),
    "locked-root.html": ("Locked root", "a locked root test"),
    "bridge-check.html": ("Bridge check", "a bridge check"),
    "theme-check.html": ("Theme check", "a theme check"),
    "synth-check.html": ("Synth check", "a synth check"),
}


def post(base, path, body, token=None, method=None):
    headers = {"Content-Type": "application/json"}
    if token:
        headers["Authorization"] = "Bearer " + token
    req = urllib.request.Request(base + path, data=json.dumps(body).encode(), headers=headers, method=method)
    try:
        with urllib.request.urlopen(req) as r:
            body = r.read()
            return json.loads(body) if body else None
    except urllib.error.HTTPError as e:
        e.msg = f"{path}: {e.read().decode(errors='replace')[:300]}"
        raise


def account(base, email, password, name):
    """A session token: registering the account, or signing in when it exists."""
    try:
        return post(base, "auth/register", {"email": email, "password": password, "name": name})["token"]
    except urllib.error.HTTPError:
        return post(base, "auth/password", {"email": email, "password": password})["token"]


def rpc(base, token, method, *args):
    out = post(base, "rpc/" + method, list(args), token)
    if out.get("error"):
        raise SystemExit(f"{method}: {out['error']}")
    return out.get("ok")


def main():
    step, url, tester, tester_pw, sharer, sharer_pw = sys.argv[1:7]
    base = url.rstrip("/") + "/v1/"
    tok = tester_tok = account(base, tester, tester_pw, "tester")
    sharer_tok = account(base, sharer, sharer_pw, "sharer")
    if step == "accounts":
        return print("accounts ready")
    have = {a["title"] for a in rpc(base, tok, "list_apps")}
    for file, (title, prompt) in TESTER_APPS.items():
        if title not in have:
            html = (HERE / "apps" / file).read_text()
            id = rpc(base, tok, "insert_app", prompt, title, html, "test", "", "en")
            if title == "Counter":
                # A second version, for the versions screen.
                bigger = html.replace("font-size:64px", "font-size:120px")
                rpc(base, tok, "update_app", id, "make it bigger", bigger, "test", "")
    files = rpc(base, tok, "vfile_list", "notes", "", "", 10) or []
    if not any(f["name"] == "notes.txt" for f in files):
        meta = {"name": "notes.txt", "mime": "text/plain", "description": "", "tags": [], "source": "seed",
                "source_path": None, "original_modified_at": None}
        req = urllib.request.Request(base + "files", data=b"Remember the milk.\n", headers={
            "Content-Type": "application/octet-stream", "Authorization": "Bearer " + tok,
            "X-TenKts-File": base64.b64encode(json.dumps(meta).encode()).decode()})
        urllib.request.urlopen(req).read()
    tok = sharer_tok
    mine = {a["title"]: a["id"] for a in rpc(base, tok, "list_apps")}
    if "Shared Timer" not in mine:
        html = (HERE / "apps" / "shared-timer.html").read_text()
        mine["Shared Timer"] = rpc(base, tok, "insert_app", "a simple timer", "Shared Timer", html, "test", "", "en")
    rpc(base, tok, "set_app_public", mine["Shared Timer"], True)
    # The tester's comment on it, for the gallery's comments button (SharingTests).
    listed = urllib.request.Request(base + "public/apps", headers={"Authorization": "Bearer " + sharer_tok})
    owner = next(a["owner"] for a in json.load(urllib.request.urlopen(listed)) if a["title"] == "Shared Timer")
    post(base, f"public/apps/{owner}/{mine['Shared Timer']}/ratings", {"stars": 5, "comment": "A handy little timer"}, tester_tok, "PUT")
    # Two private apps the sharer sends to the tester: one to accept, one to decline (SharingTests).
    for file, title in (("inbox-gift.html", "Inbox Gift"), ("inbox-decline.html", "Inbox Decline Me")):
        if title not in mine:
            mine[title] = rpc(base, tok, "insert_app", "a gift", title, (HERE / "apps" / file).read_text(), "test", "", "en")
        post(base, "inbox/send", {"to": tester, "app": mine[title], "note": "Try " + title}, tok)
    print("seeded", url)


if __name__ == "__main__":
    main()
