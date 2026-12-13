"""A stand-in OpenAI-compatible model for testing the iOS app end to end.

- No tools in the request (the library check): answers "0".
- View source's Explain (its system prompt): a short walk through the code, in pieces.
- After a tool result: a short text answer.
- "error" in the request: an app that throws; "Fix the errors": a fixed one.
- "bigger": the counter with a larger font (same title, so a new version).
- "two windows": a "Listener" app and, beside it (split_ui), a "Sender" window
  that sends it a message (tinker.peer).
- "tally": the counter titled "Tally".
- A request offered `render_openui` (/open-ui): an "Office board" in openui-lang.
- "the saved counter beside": apps_list for "Counter", then apps_open of the
  first one in window 1.
- "a theme like": create_theme "Test Brand" (accent #e61a27).
- "a presentation": create_presentation "UI test deck.pptx" with two slides.
- "a design system like": create_design_system "Test Palette".
- "note in the folder <word>": folder_write of note-<word>.txt to "testfolder",
  then folder_read of it, then "The note says: …".
- "search the notes": a call of the MCP server's `notes_search` tool (when offered).
- POST /mcp: a small MCP server over HTTP (token "mcp-test"): tools `search` (reads) and `add`.
- Anything else: a counter app titled "Counter".
Streams Server-Sent Events like the real APIs, with the tool call's
arguments split across chunks.
"""
import json, sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PAGE = """<!doctype html><html><head><title>{title}</title></head><body style="font-family:var(--tk-font);display:grid;place-items:center;height:100vh;margin:0">
<div style="text-align:center"><h1 style="font-size:{size}px" id="n">0</h1>
<button id="b" style="font-size:24px;padding:12px 28px">+1</button></div>
<script>let n=0;document.getElementById('b').onclick=()=>{{n++;document.getElementById('n').textContent=n}};{extra}</script></body></html>"""

def last_tool(messages):
    """The name of the tool the last assistant message called."""
    for m in reversed(messages):
        if m.get("role") == "assistant" and m.get("tool_calls"):
            return m["tool_calls"][-1]["function"]["name"]
    return ""

def last_user_text(messages):
    for m in reversed(messages):
        if m.get("role") == "user":
            c = m.get("content")
            if isinstance(c, list):
                return " ".join(p.get("text", "") for p in c if isinstance(p, dict))
            return c or ""
    return ""

class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        sys.stderr.write("mock: " + (a[0] % a[1:]) + "\n")

    def do_GET(self):
        if self.path.endswith("/models"):
            body = json.dumps({"data": [{"id": "mock-builder"}, {"id": "mock-mini"}]}).encode()
            self.send_response(200); self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
        else:
            self.send_response(404); self.end_headers()

    def chunk(self, delta, finish=None, usage=None):
        ev = {"choices": [{"index": 0, "delta": delta, "finish_reason": finish}]}
        if usage: ev["usage"] = usage
        self.wfile.write(f"data: {json.dumps(ev)}\n\n".encode()); self.wfile.flush()
        time.sleep(0.05)

    def mcp(self, msg):
        """A tiny MCP server (streamable HTTP): the tools list as JSON, a tool call as an event stream."""
        def send(status, body=b"", ctype="application/json", extra=()):
            self.send_response(status); self.send_header("Content-Type", ctype)
            for k, v in extra: self.send_header(k, v)
            self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
        if self.headers.get("Authorization") != "Bearer mcp-test":
            return send(401, b"sign in", "text/plain")
        method = msg.get("method", "")
        if "id" not in msg:
            return send(202)
        if method == "initialize":
            result = {"protocolVersion": "2025-03-26", "serverInfo": {"name": "Notes server"},
                      "instructions": "Search the person's notes with notes_search."}
        elif method == "tools/list":
            result = {"tools": [
                {"name": "search", "description": "Search the notes.", "annotations": {"title": "Search the notes", "readOnlyHint": True},
                 "inputSchema": {"type": "object", "properties": {"query": {"type": "string"}}, "required": ["query"]}},
                {"name": "add", "description": "Add a note.", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}}]}
        else:
            result = {"content": [{"type": "text", "text": "Found a note: Remember the milk."}]}
        reply = json.dumps({"jsonrpc": "2.0", "id": msg["id"], "result": result})
        if method == "tools/call":
            return send(200, f"event: message\ndata: {reply}\n\n".encode(), "text/event-stream")
        send(200, reply.encode(), extra=[("Mcp-Session-Id", "ui-test")] if method == "initialize" else [])

    def do_POST(self):
        req = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path.endswith("/mcp"):
            return self.mcp(req)
        msgs = req.get("messages", [])
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream"); self.end_headers()
        usage = {"prompt_tokens": 1200, "completion_tokens": 300, "prompt_tokens_details": {"cached_tokens": 800}}
        system = " ".join(str(m.get("content")) for m in msgs if m.get("role") == "system")
        if "slowly" in last_user_text(msgs) and msgs[-1].get("role") != "tool":
            # A request that takes a while: time to leave Tinker before it ends (TurnNotice.swift).
            time.sleep(8)
        if "You explain the code of a small web app" in system:
            # View source's Explain: a walk through the counter, streamed in pieces.
            for piece in ["The app is a counter: ", "a number and a button that adds one.\n\n",
                          "**Lines 1–2** set up the page and its title.\n\n",
                          "**Lines 3–5** draw the number and the `+1` button, and the script counts each tap."]:
                self.chunk({"content": piece}); time.sleep(0.3)
            self.chunk({}, "stop", usage)
        elif not req.get("tools"):
            # Nothing to build with: a plain answer.
            self.chunk({"content": "0"}, "stop", usage)
        elif last_user_text(msgs).startswith("Show my usage statistics") and msgs[-1].get("role") != "tool":
            # First: the statistics quote earlier requests, which other branches would match.
            # The statistics report: a small dashboard.
            page = "<!doctype html><html><head><title>Statistics</title></head><body><h1>Statistics</h1><p>Requests: see the data.</p></body></html>"
            args = json.dumps({"title": "Statistics", "html": page})
            self.chunk({"tool_calls": [{"index": 0, "id": f"call_{int(time.time()*1000)}", "type": "function",
                                        "function": {"name": "render_ui", "arguments": args}}]})
            self.chunk({}, "tool_calls", usage)
        elif msgs[-1].get("role") != "tool" and "<document name=" in last_user_text(msgs):
            # A document attached to the message box: say what it holds.
            text = last_user_text(msgs).split("<document name=", 1)[1].split(">", 1)[1].split("</document>")[0].strip()
            self.chunk({"content": f"The document says: {text}"}, "stop", usage)
        elif msgs[-1].get("role") != "tool" and any(t["function"]["name"] == "set_citations" for t in req["tools"]):
            # The Scholar guide (/scholar): a page that cites a source, and the source.
            page = ("<!doctype html><html><head><title>Rome</title></head><body style=\"font-family:sans-serif\">"
                    "<h1>Rome</h1><p>Founded in 753 BC [1].</p></body></html>")
            calls = [("render_ui", {"title": "Rome", "html": page}),
                     ("set_citations", {"citations": [{"id": 1, "title": "Ab Urbe Condita", "authors": ["Livy"],
                                                       "claim": "The founding date"}]})]
            stamp = int(time.time() * 1000)
            for i, (name, a) in enumerate(calls):
                self.chunk({"tool_calls": [{"index": i, "id": f"call_{stamp}_{i}", "type": "function",
                                            "function": {"name": name, "arguments": json.dumps(a)}}]})
            self.chunk({}, "tool_calls", usage)
        elif msgs and msgs[-1].get("role") == "tool" and last_tool(msgs) in ("folder_write", "folder_read"):
            word = last_user_text(msgs).split()[-1]
            if last_tool(msgs) == "folder_write":
                args = json.dumps({"folder": "testfolder", "path": f"note-{word}.txt"})
                self.chunk({"tool_calls": [{"index": 0, "id": f"call_{int(time.time()*1000)}", "type": "function",
                                            "function": {"name": "folder_read", "arguments": args}}]})
                self.chunk({}, "tool_calls", usage)
            else:
                content = json.loads(msgs[-1].get("content") or "{}").get("content", "?")
                self.chunk({"content": f"The note says: {content}"}, "stop", usage)
        elif msgs and msgs[-1].get("role") == "tool" and last_tool(msgs) == "apps_list":
            apps = json.loads(msgs[-1].get("content") or "{}").get("apps", [])
            if apps:
                args = json.dumps({"id": apps[0]["id"], "window": 1})
                self.chunk({"tool_calls": [{"index": 0, "id": f"call_{int(time.time()*1000)}", "type": "function",
                                            "function": {"name": "apps_open", "arguments": args}}]})
                self.chunk({}, "tool_calls", usage)
            else:
                self.chunk({"content": "There is no saved counter."}, "stop", usage)
        elif last_user_text(msgs).startswith("read window") and any(t["function"]["name"] == "read_window" for t in req["tools"]):
            # read_window: the title and HTML another window shows; the answer quotes its first line.
            if msgs[-1].get("role") == "tool":
                self.chunk({"content": "Read it: " + (msgs[-1].get("content") or "").split("\n")[0]}, "stop", usage)
            else:
                args = json.dumps({"window": int(last_user_text(msgs).split()[-1])})
                self.chunk({"tool_calls": [{"index": 0, "id": f"call_{int(time.time()*1000)}", "type": "function",
                                            "function": {"name": "read_window", "arguments": args}}]})
                self.chunk({}, "tool_calls", usage)
        elif last_user_text(msgs).startswith("make a database from") and any(t["function"]["name"] == "convert_datafile_to_db" for t in req["tools"]):
            # A stored CSV file becomes a database (convert_datafile_to_db, after asking), then
            # database_exists finds it.
            word = last_user_text(msgs).split()[-1]
            done = json.loads(msgs[-1].get("content") or "{}") if msgs[-1].get("role") == "tool" else {}
            step, args = last_tool(msgs) if msgs[-1].get("role") == "tool" else "", None
            if step == "":
                name, args = "vfile_save", {"name": f"{word}.csv", "content": "item,qty\napple,3\npear,5\n", "mime": "text/csv"}
            elif step == "vfile_save":
                name, args = "convert_datafile_to_db", {"id": done.get("file", {}).get("id")}
            elif step == "convert_datafile_to_db":
                name, args = "database_exists", {"name": word}
            if args is not None:
                self.chunk({"tool_calls": [{"index": 0, "id": f"call_{int(time.time()*1000)}", "type": "function",
                                            "function": {"name": name, "arguments": json.dumps(args)}}]})
                self.chunk({}, "tool_calls", usage)
            else:
                self.chunk({"content": f"Database {word} exists: {str(done.get('exists')).lower()}"}, "stop", usage)
        elif msgs[-1].get("role") != "tool" and any(t["function"]["name"] == "render_openui" for t in req["tools"]):
            # The OpenUI guide (/open-ui): a program in openui-lang.
            code = 'root = Stack([header, note])\nheader = CardHeader("Office board")\nnote = TextContent("Hello from OpenUI")'
            args = json.dumps({"title": "Office board", "code": code})
            self.chunk({"tool_calls": [{"index": 0, "id": f"call_{int(time.time()*1000)}", "type": "function",
                                        "function": {"name": "render_openui", "arguments": args}}]})
            self.chunk({}, "tool_calls", usage)
        elif msgs[-1].get("role") != "tool" and "note in the folder" in last_user_text(msgs) and any(t["function"]["name"] == "folder_write" for t in req["tools"]):
            word = last_user_text(msgs).split()[-1]
            args = json.dumps({"folder": "testfolder", "path": f"note-{word}.txt", "content": f"hello {word}"})
            self.chunk({"tool_calls": [{"index": 0, "id": f"call_{int(time.time()*1000)}", "type": "function",
                                        "function": {"name": "folder_write", "arguments": args}}]})
            self.chunk({}, "tool_calls", usage)
        elif msgs[-1].get("role") != "tool" and "a theme like" in last_user_text(msgs) and any(t["function"]["name"] == "create_theme" for t in req["tools"]):
            pal = {"bg": "#ffffff", "surface": "#ffffff", "surface_2": "#f4f4f4", "fg": "#111111", "muted": "#666666",
                   "border": "#dddddd", "accent": "#e61a27", "accent_fg": "#ffffff"}
            args = json.dumps({"name": "Test Brand", "about": "Red and white.", "light": pal, "radius": 6,
                               "logo_svg": '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><circle cx="5" cy="5" r="5" fill="#e61a27"/></svg>'})
            self.chunk({"tool_calls": [{"index": 0, "id": f"call_{int(time.time()*1000)}", "type": "function",
                                        "function": {"name": "create_theme", "arguments": args}}]})
            self.chunk({}, "tool_calls", usage)
        elif msgs[-1].get("role") != "tool" and "a design system like" in last_user_text(msgs) and any(t["function"]["name"] == "create_design_system" for t in req["tools"]):
            args = json.dumps({"name": "Test Palette", "about": "Teal and cream.", "source": "a UI test",
                               "colors": [{"name": "Primary", "value": "#127369", "use": "Buttons"}, {"name": "Cream", "value": "#f6efe0"}],
                               "fonts": [{"role": "Body", "family": "Georgia, serif"}], "guide": "## Spacing\n8 px grid."})
            self.chunk({"tool_calls": [{"index": 0, "id": f"call_{int(time.time()*1000)}", "type": "function",
                                        "function": {"name": "create_design_system", "arguments": args}}]})
            self.chunk({}, "tool_calls", usage)
        elif msgs[-1].get("role") != "tool" and "a presentation" in last_user_text(msgs) and any(t["function"]["name"] == "create_presentation" for t in req["tools"]):
            script = ('pptx.layout = "LAYOUT_WIDE";\n'
                      'const s = pptx.addSlide(); s.addText("Hello", { x: 1, y: 1, w: 6, h: 1, fontSize: 32 });\n'
                      'const t = pptx.addSlide(); t.addTable([["a", "b"], ["1", "2"]], { x: 1, y: 1, w: 5 });\n'
                      'await Promise.resolve();')
            args = json.dumps({"name": "UI test deck", "script": script, "description": "Made by a UI test."})
            self.chunk({"tool_calls": [{"index": 0, "id": f"call_{int(time.time()*1000)}", "type": "function",
                                        "function": {"name": "create_presentation", "arguments": args}}]})
            self.chunk({}, "tool_calls", usage)
        elif msgs[-1].get("role") != "tool" and "the saved counter beside" in last_user_text(msgs) and any(t["function"]["name"] == "apps_list" for t in req["tools"]):
            args = json.dumps({"query": "Counter", "limit": 5})
            self.chunk({"tool_calls": [{"index": 0, "id": f"call_{int(time.time()*1000)}", "type": "function",
                                        "function": {"name": "apps_list", "arguments": args}}]})
            self.chunk({}, "tool_calls", usage)
        elif msgs and msgs[-1].get("role") == "tool":
            for part in ["Here it is. ", "Tap **+1** ", "to count."]:
                self.chunk({"content": part})
            self.chunk({}, "stop", usage)
        elif msgs and msgs[0].get("role") == "system" and "TEST-MARKER" in str(msgs[0].get("content")) and msgs[-1].get("role") != "tool":
            # A system prompt of the person's own: say so, so a test can tell.
            self.chunk({"content": "custom prompt in use"}, "stop", usage)
        elif "two windows" in last_user_text(msgs) and any(t["function"]["name"] == "split_ui" for t in req["tools"]):
            listener = ('<!doctype html><html><head><title>Listener</title></head><body style="font-family:sans-serif">'
                        '<h1>Listener</h1><p id="got">waiting</p><script>tinker.peer.on((d, from) => {'
                        'document.getElementById("got").textContent = "got " + d + " from " + from; });</script></body></html>')
            sender = ('<!doctype html><html><head><title>Sender</title></head><body style="font-family:sans-serif">'
                      '<h1>Sender</h1><p id="me">alone</p><button id="s" style="font-size:22px;padding:10px 20px">Send hello</button>'
                      '<script>const me = document.getElementById("me");'
                      'setInterval(() => { me.textContent = "window " + tinker.peer.index + " of " + tinker.peer.count; }, 300);'
                      'document.getElementById("s").onclick = () => tinker.peer.send("hello", 0);</script></body></html>')
            calls = [("render_ui", {"title": "Listener", "html": listener}),
                     ("split_ui", {"title": "Sender", "html": sender, "window": 1, "beside": 0, "side": "right", "share": 40})]
            stamp = int(time.time() * 1000)
            for i, (name, a) in enumerate(calls):
                self.chunk({"tool_calls": [{"index": i, "id": f"call_{stamp}_{i}", "type": "function",
                                            "function": {"name": name, "arguments": json.dumps(a)}}]})
            self.chunk({}, "tool_calls", usage)
        elif last_user_text(msgs).startswith("search the notes") and msgs[-1].get("role") != "tool" and any(t["function"]["name"] == "notes_search" for t in req["tools"]):
            self.chunk({"tool_calls": [{"index": 0, "id": f"call_{int(time.time()*1000)}", "type": "function",
                                        "function": {"name": "notes_search", "arguments": json.dumps({"query": "milk"})}}]})
            self.chunk({}, "tool_calls", usage)
        elif last_user_text(msgs).startswith("fetch the models") and any(t["function"]["name"] == "http_request" for t in req["tools"]):
            # The model's own web request (iOS offers it as a tool).
            args = json.dumps({"url": "http://127.0.0.1:8799/v1/models"})
            self.chunk({"tool_calls": [{"index": 0, "id": f"call_{int(time.time()*1000)}", "type": "function",
                                        "function": {"name": "http_request", "arguments": args}}]})
            self.chunk({}, "tool_calls", usage)
        else:
            text = last_user_text(msgs)
            extra, size, title = "", 64, "Counter"
            if "Fix the errors" in text:
                title = "Broken counter"
            elif "error" in text.lower():
                title, extra = "Broken counter", "setTimeout(()=>{throw new Error('counterz is not defined')},300);"
            if "bigger" in text.lower():
                size = 120
            if "tally" in text.lower():
                title = "Tally"
            args = json.dumps({"title": title, "html": PAGE.format(title=title, size=size, extra=extra)})
            self.chunk({"content": "Building it now."})
            self.chunk({"tool_calls": [{"index": 0, "id": f"call_{int(time.time()*1000)}", "type": "function",
                                        "function": {"name": "render_ui", "arguments": ""}}]})
            for i in range(0, len(args), 200):
                self.chunk({"tool_calls": [{"index": 0, "function": {"arguments": args[i:i+200]}}]})
            self.chunk({}, "tool_calls", usage)
        self.wfile.write(b"data: [DONE]\n\n"); self.wfile.flush()

ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
