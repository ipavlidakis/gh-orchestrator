#!/usr/bin/env python3
"""Serve the signed bridge's synthetic user and record credential-free HTTP observations."""

import argparse
import json
import secrets
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import rust_backend_actions_fixture as actions
import rust_backend_actions_log_fixture as actions_log
import rust_backend_actions_writes_fixture as actions_writes
import rust_backend_dashboard_fixture as dashboard
import rust_backend_dashboard_details_fixture as dashboard_details
import rust_backend_scheduler_fixture as scheduler
import rust_backend_settings_fixture as settings
import rust_backend_viewer_fixture as viewer
import rust_backend_viewer_actions_fixture as viewer_actions
import rust_backend_viewer_conversation_fixture as viewer_conversation
import rust_backend_viewer_fresh_reads_fixture as viewer_fresh_reads
import rust_backend_viewer_writes_fixture as viewer_writes

USER = b'{"login":"signed-rust-fixture"}'
ETAG = '"signed-fixture-v1"'


class Gate:
    def __init__(self):
        self.claimed = False
        self.arrived = threading.Event()
        self.released = threading.Event()
        self.finished = threading.Event()


class FixtureServer(ThreadingHTTPServer):
    def __init__(self, *, fresh_reads=False, actions_write_tests=False, viewer_write_tests=False, integrated_oauth=False):
        super().__init__(("127.0.0.1", 0), Handler)
        self.lock = threading.Lock()
        self.trace = []
        self.mode = "normal"
        self.gate = None
        self.oauth_trace = []
        self.oauth_code = None
        self.oauth_token = None
        self.oauth_polled = False
        self.oauth_gate = None
        self.integrated_oauth = integrated_oauth
        self.dashboard_trace = []
        self.dashboard_mode = "normal"
        self.dashboard_bulk_pages = 0
        self.dashboard_gate = None
        self.scheduler = None
        self.scheduler_traces = {}
        self.fresh_reads = fresh_reads
        self.actions_write_tests = actions_write_tests
        self.viewer_write_tests = viewer_write_tests
        settings.configure(self)
        viewer.configure(self)
        actions.configure(self)
        actions_log.configure(self)
        actions_writes.configure(self)
        dashboard_details.configure(self)
        viewer_actions.configure(self)
        viewer_conversation.configure(self)
        viewer_fresh_reads.configure(self)
        viewer_writes.configure(self)


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.server.viewer_write_tests and viewer_writes.control(self, Gate):
            return
        if self.server.actions_write_tests and (actions_writes.control(self, Gate) or actions_writes.respond(self, b"")):
            return
        if not self.server.fresh_reads and (scheduler.control(self, Gate) or scheduler.respond(self, b"")):
            return
        if dashboard_details.control(self, Gate) or dashboard_details.respond(self, b""):
            return
        if actions_log.handles(self.path):
            actions_log.get(self, Gate)
        elif self.path == viewer_actions.TRACE:
            viewer_actions.trace(self)
        elif self.server.fresh_reads and viewer_fresh_reads.handles(self.path):
            viewer_fresh_reads.get(self, Gate)
        elif viewer_conversation.handles(self.path):
            viewer_conversation.get(self, Gate)
        elif actions.handles(self.path):
            actions.get(self, Gate)
        elif viewer.handles(self.path):
            viewer.get(self, Gate)
        elif settings.handles(self.path):
            settings.get(self, Gate)
        elif self.path == "/user":
            with self.server.lock:
                token = self.server.oauth_token
            if token and self.headers.get("Authorization") == f"Bearer {token}":
                self.oauth_user()
            else:
                self.user()
        elif self.path == "/oauth/trace":
            with self.server.lock:
                trace = json.dumps(self.server.oauth_trace).encode()
            self.reply(200, trace)
        elif self.path == "/oauth/hold":
            with self.server.lock:
                self.server.oauth_gate = Gate()
            self.reply(204)
        elif self.path == "/oauth/arrived" and self.server.oauth_gate is not None:
            self.reply(204 if self.server.oauth_gate.arrived.wait(10) else 408)
        elif self.path == "/oauth/release" and self.server.oauth_gate is not None:
            gate = self.server.oauth_gate
            gate.released.set()
            self.reply(204 if gate.finished.wait(10) else 408)
        elif self.path == "/dashboard/trace":
            with self.server.lock:
                trace = json.dumps(self.server.dashboard_trace).encode()
            self.reply(200, trace)
        elif self.path == "/dashboard/hold":
            with self.server.lock:
                self.server.dashboard_gate = Gate()
            self.reply(204)
        elif self.path == "/dashboard/arrived" and self.server.dashboard_gate is not None:
            self.reply(204 if self.server.dashboard_gate.arrived.wait(10) else 408)
        elif self.path == "/dashboard/release" and self.server.dashboard_gate is not None:
            gate = self.server.dashboard_gate
            gate.released.set()
            self.reply(204 if gate.finished.wait(10) else 408)
        elif self.path in ("/dashboard/normal", "/dashboard/limit", "/dashboard/permission", "/dashboard/graphql-permission"):
            with self.server.lock:
                self.server.dashboard_mode = self.path.rsplit("/", 1)[1]
            self.reply(204)
        elif self.path == "/trace":
            with self.server.lock:
                trace = json.dumps(self.server.trace).encode()
            self.reply(200, trace)
        elif self.path == "/hold":
            with self.server.lock:
                self.server.gate = Gate()
            self.reply(204)
        elif self.path == "/arrived" and self.server.gate is not None:
            self.reply(204 if self.server.gate.arrived.wait(10) else 408)
        elif self.path == "/release" and self.server.gate is not None:
            gate = self.server.gate
            gate.released.set()
            self.reply(204 if gate.finished.wait(10) else 408)
        elif self.path in ("/normal", "/throttle", "/reject", "/redirect"):
            with self.server.lock:
                self.server.mode = self.path[1:]
            self.reply(204)
        else:
            self.reply(404)

    def do_POST(self):
        empty_mutation = self.server.actions_write_tests and self.path in (actions_writes.JOB_POST, actions_writes.FAILED_POST)
        length = self.headers.get("Content-Length", "0" if empty_mutation else "")
        maximum = 256 * 1024 if self.path == "/graphql" else 1024
        if not length.isascii() or not length.isdecimal() or int(length) > maximum:
            self.reply(400)
            return
        body = self.rfile.read(int(length))
        if self.server.viewer_write_tests and viewer_writes.respond(self, body):
            return
        if self.server.actions_write_tests and actions_writes.respond(self, body):
            return
        if not self.server.fresh_reads and scheduler.respond(self, body):
            return
        if self.path == "/graphql":
            if dashboard_details.respond(self, body):
                return
            if b"headRefOid repository { viewerPermission }" in body:
                actions.respond(self, body)
            elif b"headRefOid commits(last: 1) { totalCount nodes { commit { statusCheckRollup {" in body:
                viewer_actions.post(self, body)
            elif self.server.fresh_reads and viewer_fresh_reads.handles_post(self, body):
                viewer_fresh_reads.post(self, body)
            elif viewer_conversation.handles_post(body):
                viewer_conversation.post(self, body)
            elif b"query PRViewer(" in body:
                viewer.post(self, body)
            elif b"checkRuns(first: 100)" in body:
                settings.post(self, body)
            else:
                dashboard.handle(self, body)
            return
        if self.headers.get("Authorization") or not self.headers.get("Content-Type", "").startswith(
            "application/x-www-form-urlencoded"
        ):
            self.oauth_reply(400, "invalid-request", {})
        elif self.path == "/login/device/code" and body == b"client_id=rust-oauth-fixture&scope=repo":
            with self.server.lock:
                self.server.oauth_code = secrets.token_urlsafe(18)
                self.server.oauth_token = None
                self.server.oauth_polled = False
                code = self.server.oauth_code
            self.oauth_reply(200, "device-code", {
                "device_code": code,
                "user_code": "TEST-OAUTH",
                "verification_uri": f"http://127.0.0.1:{self.server.server_port}/activate",
                "expires_in": 15,
                "interval": 1,
            })
        elif self.path == "/login/oauth/access_token":
            self.oauth_poll(body)
        else:
            self.oauth_reply(400, "invalid-request", {})

    def oauth_poll(self, body):
        with self.server.lock:
            code = self.server.oauth_code
            expected = (
                f"client_id=rust-oauth-fixture&device_code={code}"
                "&grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code"
            ).encode()
            if not code or body != expected:
                status, phase, payload = 400, "invalid-request", {}
            elif not self.server.oauth_polled:
                self.server.oauth_polled = True
                status, phase, payload = 200, "pending", {"error": "authorization_pending"}
            else:
                self.server.oauth_token = "fixture-token" if self.server.integrated_oauth else secrets.token_urlsafe(24)
                status, phase, payload = 200, "token", {
                    "access_token": self.server.oauth_token, "token_type": "bearer", "scope": "repo"
                }
        self.oauth_reply(status, phase, payload)

    def oauth_user(self):
        with self.server.lock:
            if self.server.integrated_oauth:
                self.server.oauth_token = None
            gate = self.server.oauth_gate
            if gate is not None:
                if gate.claimed:
                    gate = None
                else:
                    gate.claimed = True
        if gate is not None:
            gate.arrived.set()
            gate.released.wait(10)
        try:
            login = "signed-rust-fixture" if self.server.integrated_oauth else "signed-oauth-fixture"
            self.oauth_reply(200, "account", {"login": login})
        finally:
            if gate is not None:
                gate.finished.set()

    def oauth_reply(self, status, phase, payload):
        call = {"method": self.command, "phase": phase, "status": status}
        with self.server.lock:
            self.server.oauth_trace.append(call)
        print(json.dumps(call), file=sys.stderr, flush=True)
        self.reply(status, json.dumps(payload).encode())

    def user(self):
        with self.server.lock:
            mode = self.server.mode
            gate = self.server.gate
            if gate is not None:
                if gate.claimed:
                    gate = None
                else:
                    gate.claimed = True
        if gate is not None:
            gate.arrived.set()
            gate.released.wait(10)
        validator = self.headers.get("If-None-Match")
        headers = {"Cache-Control": "private", "ETag": ETAG, "X-RateLimit-Resource": "core"}
        if self.headers.get("Authorization") != "Bearer fixture-token":
            status, body = 401, b""
        elif gate is not None:
            status, body = 200, b'{"login":"late-old-representation"}'
            headers["ETag"] = '"late-old-validator"'
        elif mode == "reject":
            status, body = 401, b""
        elif mode == "redirect":
            status, body = 302, b""
            headers["Location"] = "/user"
        elif mode == "throttle":
            status, body = 403, b""
            headers["X-RateLimit-Reset"] = str(int(time.time()) + 30)
            headers["X-RateLimit-Remaining"] = "0"
        elif validator == ETAG:
            status, body = 304, b""
        else:
            status, body = 200, USER
        call = {
            "method": "GET", "target": "/user", "validator": validator, "status": status, "bytes": len(body),
            "resource": headers["X-RateLimit-Resource"],
        }
        with self.server.lock:
            self.server.trace.append(call)
        print(json.dumps(call), file=sys.stderr, flush=True)
        try:
            self.reply(status, body, headers)
        finally:
            if gate is not None:
                gate.finished.set()

    def reply(self, status, body=b"", headers=None):
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        for key, value in (headers or {}).items():
            self.send_header(key, value)
        self.end_headers()
        try:
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def log_message(self, *_):
        pass


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    corpus = parser.add_mutually_exclusive_group()
    corpus.add_argument("--viewer-fresh-reads", action="store_true")
    corpus.add_argument("--actions-writes", action="store_true", help="Enable the isolated Actions write corpus")
    corpus.add_argument("--viewer-writes", action="store_true", help="Enable the isolated viewer write corpus")
    corpus.add_argument("--integrated-oauth", action="store_true", help="Offer the installed bridge's synthetic credential")
    args = parser.parse_args()
    with FixtureServer(
        fresh_reads=args.viewer_fresh_reads, actions_write_tests=args.actions_writes, viewer_write_tests=args.viewer_writes,
        integrated_oauth=args.integrated_oauth,
    ) as server:
        print(f"http://127.0.0.1:{server.server_port}", flush=True)
        server.serve_forever()
