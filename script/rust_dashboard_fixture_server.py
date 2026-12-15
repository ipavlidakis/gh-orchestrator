#!/usr/bin/env python3
"""Loopback-only signed dashboard fixture with the shared listing and detail bodies."""

import hashlib
import json
import sys
import threading
import time
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit


FIXTURES = Path(__file__).resolve().parents[1] / "Packages/GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity"
RESPONSES = json.loads((FIXTURES / "responses.json").read_text())
RESPONSES["global-authored"]["data"]["search"]["nodes"][0]["title"] = "Fixture PR 1 — café"
COMMENTS = RESPONSES["comments-current"]
HEAD = "a" * 40
PULL_REQUEST = COMMENTS["data"]["repository"]["pullRequest"]
PULL_REQUEST["headRefOid"] = HEAD
PULL_REQUEST["reviewThreads"]["nodes"][0]["comments"]["nodes"][0]["url"] = (
    "https://github.com/fixture/project/pull/1#fixture-comment"
)
BULK_CURSOR = RESPONSES["bulk-first"]["data"]["search"]["pageInfo"]["endCursor"]


def wire(payload):
    return json.dumps(payload, ensure_ascii=False, sort_keys=True, separators=(",", ":")).replace("/", r"\/").encode()


class FixtureServer(ThreadingHTTPServer):
    gate = None
    rerun_gate = None
    authored = "global-authored"
    trace = None

    def __init__(self, address, handler):
        super().__init__(address, handler)
        self.trace = []
        self.trace_lock = threading.Lock()


class FixtureHandler(BaseHTTPRequestHandler):
    def reply(self, status, payload=None, *, fixture=None, request=None, headers=None, record=False):
        body = wire(payload) if payload is not None else b""
        if record or fixture is not None:
            call = {"method": self.command, "target": self.path, "status": status, "bytes": len(body), "fixture": fixture}
            if request is not None:
                call.update(request)
                call["requestSHA256"] = self.request_sha256
                call["responseSHA256"] = hashlib.sha256(body).hexdigest()
            with self.server.trace_lock:
                self.server.trace.append(call)
            print(json.dumps(call), file=sys.stderr, flush=True)
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        for key, value in (headers or {}).items():
            self.send_header(key, str(value))
        self.end_headers()
        try:
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def do_GET(self):
        if self.path == "/reset":
            self.server.authored = "global-authored"
            with self.server.trace_lock:
                self.server.trace.clear()
            self.reply(204)
        elif self.path == "/hold":
            self.server.gate = (threading.Event(), threading.Event(), threading.Event())
            self.reply(204)
        elif self.path == "/hold-rerun":
            self.server.rerun_gate = (threading.Event(), threading.Event(), threading.Event())
            self.reply(204)
        elif self.path == "/rerun-arrived" and self.server.rerun_gate:
            arrived, _, _ = self.server.rerun_gate
            self.reply(204 if arrived.wait(10) else 408)
        elif self.path == "/rerun-release" and self.server.rerun_gate:
            _, release, completed = self.server.rerun_gate
            self.server.rerun_gate = None
            release.set()
            self.reply(204 if completed.wait(10) else 408)
        elif self.path == "/arrived" and self.server.gate:
            arrived, _, _ = self.server.gate
            self.reply(204 if arrived.wait(10) else 408)
        elif self.path == "/release" and self.server.gate:
            _, release, completed = self.server.gate
            self.server.gate = None
            release.set()
            self.reply(204 if completed.wait(10) else 408)
        elif self.path in ("/replacement-account", "/primary-limit"):
            self.server.authored = self.path[1:]
            self.reply(204)
        elif self.path == "/trace":
            with self.server.trace_lock:
                calls = list(self.server.trace)
            self.reply(200, calls)
        elif self.headers.get("Authorization") == "Bearer fixture-token":
            self.get_feature()
        else:
            self.reply(404)

    def get_feature(self):
        path = urlsplit(self.path).path
        if path == "/repos/fixture/project/actions/runs/10":
            self.reply(200, {
                "id": 10, "run_attempt": 2, "head_sha": HEAD, "status": "completed", "conclusion": "failure",
                "created_at": datetime.now(timezone.utc).isoformat(timespec="seconds")
            }, record=True)
        elif path == "/repos/fixture/project/actions/runs/10/attempts/2/jobs":
            self.reply(200, {"total_count": 1, "jobs": [{
                "id": 1, "name": "Fixture job", "status": "completed", "conclusion": "failure",
                "html_url": "https://github.com/fixture/project/actions/runs/10/job/1"
            }]}, record=True)
        else:
            self.reply(404, record=True)

    def do_POST(self):
        if self.headers.get("Authorization") != "Bearer fixture-token":
            self.reply(403, record=True)
            return
        if self.path == "/repos/fixture/project/actions/jobs/1/rerun":
            if gate := self.server.rerun_gate:
                arrived, release, completed = gate
                arrived.set()
                try:
                    self.reply(201 if release.wait(15) else 408, record=True)
                finally:
                    completed.set()
                return
            self.reply(201, record=True)
            return
        if self.path != "/graphql":
            self.reply(404, record=True)
            return
        request_body = self.rfile.read(int(self.headers["Content-Length"]))
        self.request_sha256 = hashlib.sha256(request_body).hexdigest()
        request = json.loads(request_body)
        variables = request["variables"]
        search = variables.get("searchQuery", "")
        if "author:@me" in search and "search(" in request["query"]:
            fixture = self.server.authored
            gate = self.server.gate
            if gate:
                arrived, release, completed = gate
                arrived.set()
                if not release.wait(15):
                    self.reply(408, record=True)
                    completed.set()
                    return
            headers = None
            if fixture == "primary-limit":
                headers = {
                    "X-RateLimit-Reset": int(time.time()) + 600,
                    "X-RateLimit-Remaining": 0,
                    "X-RateLimit-Limit": 5000,
                    "X-RateLimit-Used": 5000,
                    "X-RateLimit-Resource": "graphql",
                }
            try:
                self.reply(200, RESPONSES[fixture], fixture=fixture, request=request, headers=headers)
            finally:
                if gate:
                    completed.set()
        elif "review-requested:@me" in search and "search(" in request["query"]:
            self.reply(200, RESPONSES["review-checks"], fixture="review-checks", request=request)
        elif search == "is:pr is:open repo:fixture/project archived:false sort:updated-desc":
            cursor = variables.get("cursor")
            fixture = {None: "bulk-first", BULK_CURSOR: "bulk-last"}.get(cursor)
            if fixture is None:
                self.reply(404, record=True)
                return
            self.reply(200, RESPONSES[fixture], fixture=fixture, request=request)
        elif (variables.get("owner"), variables.get("name"), variables.get("number")) == ("fixture", "project", 1):
            if "reviewThreads(" in request["query"]:
                self.reply(200, COMMENTS, fixture="comments-current", request=request)
            elif "viewerPermission" in request["query"]:
                self.reply(200, {"data": {"repository": {"pullRequest": {
                    "headRefOid": HEAD, "repository": {"viewerPermission": "WRITE"}
                }}}}, record=True, request=request)
            else:
                self.reply(404, record=True)
        else:
            self.reply(404, record=True)


if __name__ == "__main__":
    with FixtureServer(("127.0.0.1", 0), FixtureHandler) as server:
        print(f"http://127.0.0.1:{server.server_port}", flush=True)
        server.serve_forever()
