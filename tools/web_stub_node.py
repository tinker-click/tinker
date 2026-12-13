#!/usr/bin/env python3
"""Stand in for a Tinker node, so the web demo can be exercised without one.

Tinker for the web takes its model from a node and nothing else (`server/src/web/host.rs`):
it asks `GET /v1/model-login` for a login and then streams every model call to the address
that login names. Both halves need an account on a real node, which makes the demo awkward
to try, to test after a change, and to show on a machine with no credentials.

This answers both. `/v1/model-login` replies the way `tenkts-server` does, and the address
it names is this script as well, which replies with a canned Anthropic stream calling
`render_ui` with a small clock. Odd-numbered calls build the app, even-numbered ones end
the turn, so one request is one app and a follow-up builds it again.

It is a test fixture, not a model: it answers every request with the same page, whatever
was asked. Use it to check that the demo's plumbing works end to end -- the node handshake,
the agent loop, the `agent://` events, the generated page on its own origin, and the app
reaching the library -- not to see what the product actually makes.

Usage:
    python tools/web_stub_node.py [port]            # 8801 by default
    TENKTS_WEB_NODE=http://127.0.0.1:8801 \\
        TENKTS_WEB_NODE_TOKEN=anything ./run-web.sh

The token is not checked: anything non-empty will do, since `run-web.sh` needs one set
before it asks for a login at all.
"""

import json
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer

DEFAULT_PORT = 8801

# What `render_ui` is made to build. Small on purpose: the point is that a page arrives,
# runs its own script and keeps running, not what it looks like.
APP = (
    "<!doctype html><html><head><title>Stub clock</title></head><body>"
    "<main class='tk-card'><h1 id='now'>--:--:--</h1></main>"
    "<script>const n=document.getElementById('now');"
    "setInterval(()=>n.textContent=new Date().toLocaleTimeString(),200);</script>"
    "</body></html>"
)


def login(port):
    """The answer of `GET /v1/model-login` (`ModelLogin` in `store/src/api.rs`).

    `base_url` points back here, as a real node points at its own `/v1/llm` proxy, and
    `api_key` stands in for the session token the node hands out.
    """
    return {
        "name": "Stub node",
        "provider": "anthropic",
        "api_key": "tk_stub_session_token",
        "base_url": f"http://127.0.0.1:{port}/v1/llm",
        "model": "claude-opus-5-5",
        "context_window": 0,
    }


def sse(event, data):
    return f"event: {event}\ndata: {json.dumps(data)}\n\n".encode()


def opening(model):
    return sse(
        "message_start",
        {
            "type": "message_start",
            "message": {
                "id": "msg_stub",
                "type": "message",
                "role": "assistant",
                "model": model,
                "content": [],
                "stop_reason": None,
                "usage": {"input_tokens": 10, "output_tokens": 0},
            },
        },
    )


def text_block(text, index=0):
    return b"".join(
        [
            sse(
                "content_block_start",
                {
                    "type": "content_block_start",
                    "index": index,
                    "content_block": {"type": "text", "text": ""},
                },
            ),
            sse(
                "content_block_delta",
                {
                    "type": "content_block_delta",
                    "index": index,
                    "delta": {"type": "text_delta", "text": text},
                },
            ),
            sse("content_block_stop", {"type": "content_block_stop", "index": index}),
        ]
    )


def closing(stop_reason):
    return b"".join(
        [
            sse(
                "message_delta",
                {
                    "type": "message_delta",
                    "delta": {"stop_reason": stop_reason, "stop_sequence": None},
                    "usage": {"output_tokens": 120},
                },
            ),
            sse("message_stop", {"type": "message_stop"}),
        ]
    )


def builds_the_app(model):
    """One message that calls `render_ui`, with the arguments arriving in pieces."""
    args = json.dumps({"title": "Stub clock", "html": APP})
    out = [
        opening(model),
        text_block("Here is a clock."),
        sse(
            "content_block_start",
            {
                "type": "content_block_start",
                "index": 1,
                "content_block": {
                    "type": "tool_use",
                    "id": "toolu_stub",
                    "name": "render_ui",
                    "input": {},
                },
            },
        ),
    ]
    for at in range(0, len(args), 400):
        out.append(
            sse(
                "content_block_delta",
                {
                    "type": "content_block_delta",
                    "index": 1,
                    "delta": {
                        "type": "input_json_delta",
                        "partial_json": args[at : at + 400],
                    },
                },
            )
        )
    out.append(sse("content_block_stop", {"type": "content_block_stop", "index": 1}))
    out.append(closing("tool_use"))
    return b"".join(out)


def ends_the_turn(model):
    """The call after the tool result: a line of text and no tool call."""
    return b"".join([opening(model), text_block("A clock."), closing("end_turn")])


class Node(BaseHTTPRequestHandler):
    port = DEFAULT_PORT
    calls = 0

    def log_message(self, fmt, *args):
        sys.stderr.write("stub node: " + fmt % args + "\n")

    def send(self, body, content_type):
        self.send_response(200)
        self.send_header("content-type", content_type)
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path.startswith("/v1/model-login"):
            self.send(json.dumps(login(Node.port)).encode(), "application/json")
        else:
            self.send_error(404)

    def do_POST(self):
        self.rfile.read(int(self.headers.get("content-length") or 0))
        if "/v1/llm" not in self.path:
            return self.send_error(404)
        Node.calls += 1
        model = login(Node.port)["model"]
        body = builds_the_app(model) if Node.calls % 2 else ends_the_turn(model)
        self.send(body, "text/event-stream")


def main():
    Node.port = int(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT_PORT
    where = f"http://127.0.0.1:{Node.port}"
    print(f"stub node on {where}", file=sys.stderr)
    print(
        f"  TENKTS_WEB_NODE={where} TENKTS_WEB_NODE_TOKEN=anything ./run-web.sh",
        file=sys.stderr,
    )
    HTTPServer(("127.0.0.1", Node.port), Node).serve_forever()


if __name__ == "__main__":
    main()
