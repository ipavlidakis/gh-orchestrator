#!/usr/bin/env python3
import hashlib
import json
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Lock


ASSET = b"fixture-dmg-bytes"
CHECKSUM = hashlib.sha256(ASSET).hexdigest().encode() + b"  Fixture.dmg\n"
RELEASE = "/repos/fixture/project/releases/latest"
APPLE_DISK_IMAGE = "/assets/Fixture.dmg"
CHECKSUM_PATH = APPLE_DISK_IMAGE + ".sha256.txt"
TRACE = []
LOCK = Lock()


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        bearer = self.headers.get("Authorization")
        cookie = self.headers.get("Cookie")
        if self.path == "/trace" and bearer is None and cookie is None:
            with LOCK:
                body = json.dumps(TRACE).encode()
            return self.reply(200, body)

        headers = {}
        if self.path == "/user" and bearer == "Bearer fixture-token" and cookie is None:
            status, body = 429, b'{"message":"fixture exhausted the authenticated quota"}'
            headers = {"Retry-After": "60", "X-RateLimit-Limit": "5000", "X-RateLimit-Remaining": "0",
                       "X-RateLimit-Used": "5000", "X-RateLimit-Reset": str(int(time.time()) + 60),
                       "X-RateLimit-Resource": "core"}
        elif bearer is not None or cookie is not None:
            status, body = 403, b"credentials are forbidden on public requests"
        elif self.path == RELEASE:
            endpoint = f"http://127.0.0.1:{self.server.server_port}"
            with LOCK:
                used = 1 + sum(call["target"] == RELEASE for call in TRACE)
            body = json.dumps({
                "tag_name": "v999.0.1",
                "html_url": f"{endpoint}/release-info",
                "assets": [
                    {"name": "Fixture.dmg", "browser_download_url": endpoint + APPLE_DISK_IMAGE, "size": len(ASSET)},
                    {"name": "Fixture.dmg.sha256.txt", "browser_download_url": endpoint + CHECKSUM_PATH, "size": len(CHECKSUM)},
                ],
            }, separators=(",", ":")).encode()
            status = 200
            headers = {"X-RateLimit-Limit": "60", "X-RateLimit-Remaining": str(60 - used),
                       "X-RateLimit-Used": str(used), "X-RateLimit-Reset": str(int(time.time()) + 60),
                       "X-RateLimit-Resource": "core"}
        elif self.path == APPLE_DISK_IMAGE:
            status, body = 200, ASSET
            headers["Set-Cookie"] = "fixture=untrusted; Path=/"
        elif self.path == CHECKSUM_PATH:
            status, body = 200, CHECKSUM
        elif self.path == "/assets/wrong.sha256.txt":
            status, body = 200, b"0" * 64 + b"\n"
        else:
            status, body = 404, b"unexpected path"
        with LOCK:
            TRACE.append({"target": self.path, "method": "GET", "status": status, "bytes": len(body),
                          "authenticated": bearer is not None, "cookie": cookie is not None,
                          "quota": headers.get("X-RateLimit-Limit")})
        self.reply(status, body, headers)

    def reply(self, status, body, headers=None):
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        for name, value in (headers or {}).items():
            self.send_header(name, value)
        self.end_headers()
        self.wfile.write(body)


if __name__ == "__main__":
    with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
        print(f"http://127.0.0.1:{server.server_port}", flush=True)
        server.serve_forever()
