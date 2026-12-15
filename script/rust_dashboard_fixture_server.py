#!/usr/bin/env python3
"""Loopback-only host read responses and a one-shot suspension for the signed pilot."""

import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


FIXTURES = Path(__file__).resolve().parents[1] / "Packages/GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity"
RESPONSES = json.loads((FIXTURES / "responses.json").read_text())
LISTING = RESPONSES["global-authored"]
COMMENTS = RESPONSES["comments-current"]
PULL_REQUEST = COMMENTS["data"]["repository"]["pullRequest"]
PULL_REQUEST["headRefOid"] = "a" * 40
PULL_REQUEST["reviewThreads"]["nodes"][0]["comments"]["nodes"][0]["url"] = (
    "https://github.com/fixture/project/pull/1#fixture-comment"
)


class FixtureServer(ThreadingHTTPServer):
    gate = None


class FixtureHandler(BaseHTTPRequestHandler):
    def reply(self, status, payload=None):
        body = json.dumps(payload).encode() if payload is not None else b""
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        try:
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def do_GET(self):
        if self.path == "/hold":
            self.server.gate = (threading.Event(), threading.Event())
            self.reply(204)
        elif self.path == "/arrived" and self.server.gate:
            arrived, _ = self.server.gate
            self.reply(204 if arrived.wait(10) else 408)
        elif self.path == "/release" and self.server.gate:
            _, release = self.server.gate
            self.server.gate = None
            release.set()
            self.reply(204)
        else:
            self.reply(404)

    def do_POST(self):
        if self.path != "/graphql" or self.headers.get("Authorization") != "Bearer fixture-token":
            self.reply(403)
            return
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        variables = request["variables"]
        if "author:@me" in variables.get("searchQuery", "") and "search(" in request["query"]:
            gate = self.server.gate
            if gate:
                arrived, release = gate
                arrived.set()
                if not release.wait(15):
                    self.reply(408)
                    return
            self.reply(200, LISTING)
        elif (
            (variables.get("owner"), variables.get("name"), variables.get("number")) == ("fixture", "project", 1)
            and "reviewThreads(" in request["query"]
        ):
            self.reply(200, COMMENTS)
        else:
            self.reply(404)


if __name__ == "__main__":
    with FixtureServer(("127.0.0.1", 0), FixtureHandler) as server:
        print(f"http://127.0.0.1:{server.server_port}", flush=True)
        server.serve_forever()
