"""Signed synthetic viewer reads based on the retained Swift Files fixtures."""

import hashlib
import json
import sys
from pathlib import Path

import rust_backend_large_reads_fixture as large_reads


ROOT = Path(__file__).resolve().parents[1]
REQUESTS = ROOT / "Packages/RustGitHubCore/tests/fixtures/viewer"
CATALOG = (REQUESTS / "catalog-first.request.json").read_bytes()
NEXT = (REQUESTS / "catalog-next.request.json").read_bytes()
REVISION = (REQUESTS / "revision.request.json").read_bytes()
PATCH_PATH = "/repos/fixture/project/pulls/1/files?per_page=100&page="
REVISION_FIELDS = {"baseRefOid": "fixture-base", "headRefOid": "fixture-head", "id": "fixture-pr"}
RENDERER_CURSOR_PREFIX = "renderer-files-"


def configure(server):
    server.viewer_mode = "standard"
    server.viewer_trace = []
    server.viewer_gate = None
    server.viewer_quota = {"graphql": 0, "core": 0}


def handles(target):
    return target.startswith("/viewer/") or target.startswith(PATCH_PATH)


def get(handler, gate_type):
    target = handler.path
    server = handler.server
    if target.startswith(PATCH_PATH):
        patch(handler)
    elif target == "/viewer/trace":
        with server.lock:
            data = encode(server.viewer_trace)
        handler.reply(200, data)
    elif target in ("/viewer/standard", "/viewer/late", "/viewer/moved-base", "/viewer/selected-line"):
        with server.lock:
            server.viewer_mode = target.rsplit("/", 1)[1]
            if server.viewer_mode == "selected-line":
                server.viewer_gate = None
        handler.reply(204)
    elif target == "/viewer/hold":
        with server.lock:
            server.viewer_gate = gate_type()
        handler.reply(204)
    elif target == "/viewer/arrived" and server.viewer_gate is not None:
        handler.reply(204 if server.viewer_gate.arrived.wait(10) else 408)
    elif target == "/viewer/release" and server.viewer_gate is not None:
        gate = server.viewer_gate
        gate.released.set()
        handler.reply(204 if gate.finished.wait(10) else 408)
    else:
        handler.reply(404)


def post(handler, request):
    with handler.server.lock:
        mode = handler.server.viewer_mode
    renderer_page = RENDERER_CATALOG_REQUESTS.get(request) if mode == "selected-line" else None
    if handler.headers.get("Authorization") != "Bearer fixture-token":
        reply(handler, "unauthorized", 401, b"", request)
    elif handler.headers.get("Content-Type") != "application/json" or handler.headers.get("Accept") != "application/json":
        reply(handler, "unexpected-headers", 400, b"", request)
    elif renderer_page is not None:
        start = (renderer_page - 1) * 100 + 1
        end = renderer_page * 100
        after = f"{RENDERER_CURSOR_PREFIX}{end}" if renderer_page < 21 else None
        reply(handler, "catalog", 200, encode(catalog(2100, range(start, end + 1), after)), request)
    elif request == CATALOG:
        late = mode != "standard"
        payload = catalog(2100, [2100]) if late else catalog(101, range(1, 101), "catalog-next")
        reply(handler, "catalog", 200, encode(payload), request)
    elif request == NEXT and mode == "standard":
        reply(handler, "catalog-next", 200, encode(catalog(101, [101])), request)
    elif request == REVISION:
        fields = dict(REVISION_FIELDS)
        if mode == "moved-base":
            fields["baseRefOid"] = "moved-base"
        reply(handler, "revision", 200, encode(envelope(fields)), request)
    else:
        reply(handler, "unexpected-request", 400, b"", request)


def patch(handler):
    page = handler.path.removeprefix(PATCH_PATH)
    with handler.server.lock:
        mode = handler.server.viewer_mode
        gate = handler.server.viewer_gate
        if gate is not None:
            if gate.claimed or (mode == "selected-line" and page != "21"):
                gate = None
            else:
                gate.claimed = True
    try:
        if gate is not None:
            gate.arrived.set()
            gate.released.wait(10)
        if handler.headers.get("Authorization") != "Bearer fixture-token":
            reply(handler, "unauthorized", 401, b"")
        elif handler.headers.get("Accept") != "application/json":
            reply(handler, "unexpected-headers", 400, b"")
        elif mode == "selected-line" and page in RENDERER_PATCH_PAGES:
            reply(handler, "patch", 200, selected_line_page(RENDERER_PATCH_PAGES[page]))
        elif mode == "standard" and page in ("1", "2"):
            numbers = range(1, 101) if page == "1" else [101]
            body = [{"filename": f"File{n}.swift", "sha": f"blob{n}", "patch": "@@ -1 +1 @@\n-old\n+new"} for n in numbers]
            reply(handler, "patch", 200, encode(body))
        elif mode != "standard" and page == "21":
            text = "@@ -1,6000 +1,6000 @@\n" + "".join(f" line {n} of the selected fixture file\n" for n in range(1, 6001))
            reply(handler, "patch", 200, encode([{"filename": "File2100.swift", "sha": "a" * 40, "patch": text}]))
        else:
            reply(handler, "unexpected-request", 400, b"")
    finally:
        if gate is not None:
            gate.finished.set()


def catalog(total, numbers, cursor=None):
    nodes = [
        {"path": f"File{number}.swift", "additions": 1, "deletions": 1,
         "changeType": "MODIFIED", "viewerViewedState": "UNVIEWED"}
        for number in numbers
    ]
    info = {"hasNextPage": cursor is not None}
    if cursor is not None:
        info["endCursor"] = cursor
    return envelope(dict(REVISION_FIELDS, changedFiles=total, files={"nodes": nodes, "pageInfo": info}))


def envelope(fields):
    return {"data": {"repository": {"pullRequest": fields}}}


def encode(body):
    return json.dumps(body, ensure_ascii=False, sort_keys=True, separators=(",", ":")).replace("/", r"\/").encode()


def renderer_catalog_requests():
    request = json.loads(CATALOG)
    requests = {CATALOG: 1}
    for page in range(2, 22):
        request["variables"]["after"] = f"{RENDERER_CURSOR_PREFIX}{(page - 1) * 100}"
        requests[encode(request)] = page
    return requests


RENDERER_CATALOG_REQUESTS = renderer_catalog_requests()
RENDERER_PATCH_PAGES = {str(page): page for page in range(1, 22)}


def selected_line_page(page):
    start = (page - 1) * 100 + 1
    rows = [{"filename": f"File{number}.swift", "sha": f"blob{number}"} for number in range(start, start + 100)]
    if page == 21:
        leading = "".join(f" line {number} of the selected fixture file\n" for number in range(1, 5500))
        tail = (REQUESTS / "selected-tail.diff").read_text(encoding="utf-8")
        rows[-1]["patch"] = f"@@ -1,5501 +1,5502 @@\n{leading}{tail}"
    return encode(rows)


def reply(handler, operation, status, body, request=b""):
    resource = "graphql" if handler.command == "POST" else "core"
    with handler.server.lock:
        body = large_reads.reply(handler.server.large_reads, operation, body)
        handler.server.viewer_quota[resource] += 1
        used = handler.server.viewer_quota[resource]
        quota = {"resource": resource, "used": used, "limit": 5000, "remaining": 5000 - used, "reset": 1791594000}
        call = {
            "method": handler.command, "target": handler.path, "operation": operation, "status": status, "bytes": len(body),
            "requestSHA256": hashlib.sha256(request).hexdigest(),
            "responseSHA256": hashlib.sha256(body).hexdigest(), "quota": quota,
        }
        handler.server.viewer_trace.append(call)
    print(json.dumps(call), file=sys.stderr, flush=True)
    handler.reply(status, body, {f"X-RateLimit-{name.title()}": str(value) for name, value in quota.items()})
