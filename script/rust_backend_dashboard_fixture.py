"""Loopback HTTP fixture using the pinned Swift dashboard response corpus."""

import hashlib
import json
import re
import sys
import time
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
RESPONSES = json.loads((
    ROOT / "Packages/GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity/responses.json"
).read_text())


def fixture_bytes(name):
    return json.dumps(RESPONSES[name], ensure_ascii=False, sort_keys=True, separators=(",", ":")).replace("/", r"\/").encode()


def handle(handler, request):
    server = handler.server
    with server.lock:
        mode = server.dashboard_mode
        gate = server.dashboard_gate
        if gate is not None:
            if gate.claimed:
                gate = None
            else:
                gate.claimed = True
    headers = {"X-RateLimit-Resource": "graphql"}
    status, body = 400, b""
    try:
        operation = json.loads(request)
        variables = operation["variables"]
        size = int(re.search(r"first: (\d+), after:", operation["query"])[1])
        page = {
            (50, None): "bulk-first",
            (50, "search-next"): "bulk-last",
            (3, None): "observed-first",
            (3, "observed-next"): "observed-last",
        }[(size, variables.get("cursor"))]
        if handler.headers.get("Authorization") != "Bearer fixture-token":
            status = 401
        elif handler.headers.get("Content-Type") == "application/json":
            status = 200
            if mode == "limit":
                headers["X-RateLimit-Remaining"] = "0"
                headers["X-RateLimit-Reset"] = str(int(time.time()) + 6)
                page = "primary-limit"
            if gate is not None:
                # This page could replace last good if an old completion escaped its lease.
                page = "empty"
            body = fixture_bytes(page)
    except (ValueError, KeyError, TypeError, IndexError):
        pass
    call = {
        "method": "POST", "target": "/graphql", "status": status, "bytes": len(body),
        "requestSHA256": hashlib.sha256(request).hexdigest(),
        "responseSHA256": hashlib.sha256(body).hexdigest(),
        "reset": int(headers["X-RateLimit-Reset"]) if "X-RateLimit-Reset" in headers else None,
    }
    with server.lock:
        server.dashboard_trace.append(call)
    print(json.dumps(call), file=sys.stderr, flush=True)
    if gate is not None:
        gate.arrived.set()
        gate.released.wait(10)
    try:
        handler.reply(status, body, headers)
    finally:
        if gate is not None:
            gate.finished.set()
