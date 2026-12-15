#!/usr/bin/env python3
"""Serve the signed bridge's synthetic user and record credential-free HTTP observations."""

import json
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

USER = b'{"login":"signed-rust-fixture"}'
ETAG = '"signed-fixture-v1"'


class Gate:
    def __init__(self):
        self.claimed = False
        self.arrived = threading.Event()
        self.released = threading.Event()
        self.finished = threading.Event()


class FixtureServer(ThreadingHTTPServer):
    def __init__(self):
        super().__init__(("127.0.0.1", 0), Handler)
        self.lock = threading.Lock()
        self.trace = []
        self.mode = "normal"
        self.gate = None


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/user":
            self.user()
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
    with FixtureServer() as server:
        print(f"http://127.0.0.1:{server.server_port}", flush=True)
        server.serve_forever()
