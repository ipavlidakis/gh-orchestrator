"""Exact Swift Checks requests with one synthetic continuation head change."""

import hashlib
import json
import sys
from pathlib import Path

import rust_backend_large_reads_fixture as large_reads

FIXTURES = Path(__file__).resolve().parents[1] / "Packages/RustGitHubCore/tests/fixtures/viewer"
FIRST = (FIXTURES / "checks-first.request.json").read_bytes()
NEXT = (FIXTURES / "checks-next.request.json").read_bytes()
RESPONSE = (FIXTURES / "checks-first.response.json").read_bytes()
TRACE = "/viewer-actions-fixture/trace"


def configure(server):
    server.viewer_actions_trace = []


def trace(handler):
    with handler.server.lock:
        data = json.dumps(handler.server.viewer_actions_trace).encode()
    handler.reply(200, data)


def post(handler, request):
    valid = (
        handler.headers.get("Authorization") == "Bearer fixture-token"
        and handler.headers.get("Accept") == "application/json"
        and handler.headers.get("Content-Type") == "application/json"
        and handler.headers.get("Cookie") is None
    )
    operation, status, body = "invalid", 400, b""
    # Rust also asks for the combined verdict.
    query = request.replace(rb"statusCheckRollup {\n  state\n", rb"statusCheckRollup {\n")
    if valid and query == FIRST:
        operation, status, body = "checks-first", 200, RESPONSE
    elif valid and query == NEXT:
        operation, status, body = "checks-changed-head", 200, RESPONSE.replace(b"A" * 40, b"b" * 40, 1)
    body = large_reads.reply(handler.server.large_reads, operation, body)
    call = {
        "operation": operation, "method": "POST", "target": "/graphql", "status": status, "bytes": len(body),
        "requestSHA256": hashlib.sha256(request).hexdigest(),
        "responseSHA256": hashlib.sha256(body).hexdigest(),
    }
    with handler.server.lock:
        handler.server.viewer_actions_trace.append(call)
    print(json.dumps(call), file=sys.stderr, flush=True)
    handler.reply(status, body, {"X-RateLimit-Resource": "graphql"})
