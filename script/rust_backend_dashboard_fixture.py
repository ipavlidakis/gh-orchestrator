"""Loopback HTTP fixture using the pinned Swift dashboard response corpus."""

import hashlib
import json
import re
import sys
import time
from email.utils import formatdate
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
CORPUS = ROOT / "Packages/GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity"
RESPONSES = json.loads((CORPUS / "responses.json").read_text())
TRAFFIC = json.loads((CORPUS / "traffic.json").read_text())
BULK_PAGES = [
    call for run in ("cold", "warm")
    for call in TRAFFIC["observed-100-cold-warm"][run]["calls"]
]
AUTHORED = TRAFFIC["global-authored"]["list"]["calls"][0]
REVIEW = TRAFFIC["global-review-and-lazy-revisions"]["list"]["calls"][0]
PERMISSION = TRAFFIC["http-permission"]["list"]["calls"][0]
QUOTA_FIELDS = ("resource", "used", "remaining", "limit", "reset")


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
    retry_at = None
    status, body = 400, b""
    try:
        operation = json.loads(request)
        variables = operation["variables"]
        size = int(re.search(r"first: (\d+), after:", operation["query"])[1])
        if handler.headers.get("Authorization") != "Bearer fixture-token":
            status = 401
        elif handler.headers.get("Content-Type") == "application/json":
            status, page, quota = select_page(server, gate, mode, size, variables)
            headers.update({f"X-RateLimit-{key.title()}": str(value) for key, value in quota.items()})
            if page == "primary-limit":
                retry_at = quota["reset"] + 2
                headers["Retry-After"] = formatdate(retry_at, usegmt=True)
            body = fixture_bytes(page)
    except (ValueError, KeyError, TypeError, IndexError):
        pass
    call = {
        "method": "POST", "target": "/graphql", "status": status, "bytes": len(body),
        "requestSHA256": hashlib.sha256(request).hexdigest(),
        "responseSHA256": hashlib.sha256(body).hexdigest(),
        "reset": int(headers["X-RateLimit-Reset"]) if "X-RateLimit-Reset" in headers else None,
    }
    if all(f"X-RateLimit-{key.title()}" in headers for key in QUOTA_FIELDS):
        call["quota"] = {
            key: headers[f"X-RateLimit-{key.title()}"] if key == "resource" else int(headers[f"X-RateLimit-{key.title()}"])
            for key in QUOTA_FIELDS
        }
    if retry_at is not None:
        call["retryAt"] = retry_at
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


def select_page(server, gate, mode, size, variables):
    if gate is not None:
        # This page could replace last good if an old completion escaped its lease.
        return 200, "empty", {}
    if mode == "limit":
        return 200, "primary-limit", {"remaining": 0, "reset": int(time.time()) + 6}
    if size == 8 and variables == REVIEW["variables"]:
        if mode == "graphql-permission":
            return 200, "graphql-permission", REVIEW["quota"]
        if mode == "normal":
            return REVIEW["status"], "review-checks", REVIEW["quota"]
    if size == 2 and variables == AUTHORED["variables"]:
        if mode == "permission":
            # Keep exhaustion active on today's clock so a misclassified denial
            # would install a throttle rather than expire before the next request.
            quota = dict(PERMISSION["quota"], reset=int(time.time()) + 60)
            return PERMISSION["status"], "permission", quota
        return AUTHORED["status"], "global-authored", AUTHORED["quota"]
    if mode == "normal" and size == 50:
        with server.lock:
            response = BULK_PAGES[server.dashboard_bulk_pages]
            if variables != response["variables"]:
                raise ValueError("unexpected bulk variables")
            server.dashboard_bulk_pages += 1
        return response["status"], "bulk-last" if "cursor" in variables else "bulk-first", response["quota"]
    if mode == "normal" and size == 3:
        page = {None: "observed-first", "observed-next": "observed-last"}[variables.get("cursor")]
        return 200, page, {}
    raise ValueError("unexpected listing")
