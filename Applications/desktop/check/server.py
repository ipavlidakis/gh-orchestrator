#!/usr/bin/env python3
"""A loopback GitHub for the app check: one account and one synthetic dashboard page.

Usage: server.py <port file>. Prints one line for each request.
"""

import json
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

CORPUS = Path(__file__).parents[3] / "Packages/GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity/responses.json"
PAGE = json.loads(CORPUS.read_text(encoding="utf-8"))["global-authored"]


class Handler(BaseHTTPRequestHandler):
    def reply(self, value, headers=()):
        body = json.dumps(value).encode()
        self.send_response(200)
        for name, text in (("content-type", "application/json"), ("content-length", str(len(body))), *headers):
            self.send_header(name, text)
        self.end_headers()
        self.wfile.write(body)

    def authorized(self):
        # Only the fixture token may arrive here.
        if self.headers.get("authorization") == "Bearer fixture-token":
            return True
        self.send_error(401)
        return False

    def do_GET(self):
        if not self.authorized():
            return
        path = self.path.split("?")[0]
        if path == "/user/repos":
            self.reply([{"full_name": "fixture/project"}, {"full_name": "fixture/tools"}])
        elif path.startswith("/repos/"):
            self.reply({"full_name": path.removeprefix("/repos/")})
        else:
            self.reply({"login": "fixture"})

    def do_POST(self):
        self.rfile.read(int(self.headers.get("content-length", 0)))
        if self.authorized():
            quota = {"resource": "graphql", "limit": 5000, "used": 2, "remaining": 4998,
                     "reset": int(time.time()) + 3600}
            self.reply(PAGE, [(f"x-ratelimit-{name}", str(value)) for name, value in quota.items()])

    def log_message(self, _format, *_args):
        print(f"request: {self.command} {self.path}", flush=True)


server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
Path(sys.argv[1]).write_text(str(server.server_port), encoding="ascii")
server.serve_forever()
