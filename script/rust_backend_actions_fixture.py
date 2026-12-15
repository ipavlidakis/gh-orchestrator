"""Synthetic request and response observations for signed dashboard Actions details."""

import hashlib
import json
import sys

PREFIX = "/repos/fixture/project/actions/"
CONTROL = "/actions-fixture/"
HEAD = "a" * 40
QUERY = (
    "query PRViewer($owner: String!, $name: String!, $number: Int!) {\n"
    "  repository(owner: $owner, name: $name) { pullRequest(number: $number) { "
    "headRefOid repository { viewerPermission } } }\n}"
)
ACCESS = {"query": QUERY, "variables": {"name": "project", "number": 1, "owner": "fixture"}}
ACCESS_BYTES = json.dumps(ACCESS, sort_keys=True, separators=(",", ":")).encode()


def handles(target):
    if target.startswith(CONTROL):
        return True
    if not target.startswith(PREFIX):
        return False
    parts = target.removeprefix(PREFIX).split("/")
    return len(parts) == 2 and parts[0] in ("jobs", "runs") and parts[1].isdigit()


def configure(server):
    server.actions_trace = []
    server.actions_mode = "read"
    server.actions_gate = None


def get(handler, gate_type):
    if handler.path.startswith(PREFIX):
        respond(handler, b"")
        return
    server = handler.server
    action = handler.path.removeprefix(CONTROL)
    if action == "trace":
        with server.lock:
            data = json.dumps(server.actions_trace).encode()
        handler.reply(200, data)
    elif action == "hold":
        with server.lock:
            server.actions_gate = gate_type()
        handler.reply(204)
    elif action in ("arrived", "release") and server.actions_gate is not None:
        gate = server.actions_gate
        if action == "release":
            gate.released.set()
        event = gate.arrived if action == "arrived" else gate.finished
        handler.reply(204 if event.wait(10) else 408)
    elif action in ("read", "write", "changed-head"):
        with server.lock:
            server.actions_mode = action
        handler.reply(204)
    else:
        handler.reply(404)


def respond(handler, request):
    server = handler.server
    with server.lock:
        mode = server.actions_mode
        gate = server.actions_gate
        if gate is not None and not gate.claimed:
            gate.claimed = True
        else:
            gate = None
    valid_headers = (
        handler.headers.get("Authorization") == "Bearer fixture-token"
        and handler.headers.get("Accept") == "application/json"
        and handler.headers.get("Cookie") is None
        and handler.headers.get("X-GitHub-Api-Version") is None
    )
    operation, status, payload = "invalid", 400, {}
    if valid_headers and handler.command == "POST" and handler.path == "/graphql":
        if request == ACCESS_BYTES and handler.headers.get("Content-Type") == "application/json":
            operation, status = "actionsCheckAccess", 200
            payload = {"data": {"repository": {"pullRequest": {
                "headRefOid": ("b" * 40 if mode == "changed-head" else HEAD),
                "repository": {"viewerPermission": "WRITE" if mode == "write" else "READ"},
            }}}}
    elif valid_headers and handler.command == "GET" and not request and handler.path.startswith(PREFIX):
        target = handler.path.removeprefix(PREFIX)
        if target == "jobs/50":
            operation, status = "actionsCheckJob", 200
            payload = {
                "id": 50, "run_id": 99, "run_attempt": 2, "head_sha": HEAD, "status": "completed",
                "conclusion": "failure", "html_url": "https://github.com/fixture/project/actions/runs/99/job/50",
            }
        elif target == "runs/99":
            operation, status = "actionsCheckRun", 200
            payload = {
                "id": 99, "run_attempt": 3 if mode == "read" else 4, "head_sha": HEAD.upper(),
                "created_at": "2026-10-10T00:00:00.123Z", "status": "completed", "conclusion": "failure",
                "html_url": "https://github.com/fixture/project/actions/runs/99",
            }
        elif target in ("jobs/51", "jobs/52"):
            operation, status = "actionsCheckJob", 403 if target.endswith("51") else 410
            payload = {"message": "Synthetic Actions status"}
    body = json.dumps(payload, sort_keys=True, separators=(",", ":")).encode()
    call = {
        "operation": operation, "method": handler.command, "target": handler.path, "status": status,
        "requestSHA256": hashlib.sha256(request).hexdigest(),
        "responseSHA256": hashlib.sha256(body).hexdigest(), "bytes": len(body),
    }
    with server.lock:
        server.actions_trace.append(call)
    print(json.dumps(call), file=sys.stderr, flush=True)
    if gate is not None:
        gate.arrived.set()
        gate.released.wait(10)
    try:
        handler.reply(status, body, {"X-RateLimit-Resource": "graphql" if handler.command == "POST" else "core"})
    finally:
        if gate is not None:
            gate.finished.set()
