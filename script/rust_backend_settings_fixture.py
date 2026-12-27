"""Synthetic Settings responses and credential-free wire observations."""

import hashlib
import json
import re
import sys
import time
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "Packages/RustGitHubCore/tests/fixtures/settings"
RUNS = (FIXTURES / "driver_runs.json").read_bytes()
CHECKS = (FIXTURES / "driver_check_runs.json").read_bytes()
CHECK_REQUEST = (FIXTURES / "check_run_post.json").read_bytes()
DISCOVERY = "/user/repos?affiliation=owner,collaborator,organization_member&sort=full_name&per_page=100&page="
WORKFLOWS = "/repos/fixture/project/actions/workflows"
# One page above the 256 KiB bound of other reads, and one above the 4 MiB Settings bound.
LARGE_ROW = 5_500
OVERSIZED_ROW = 45_000
HELD_REPOSITORY = "/repos/orbit/held"
DENIED = "Although you appear to have the correct authorization credentials, the `orbit` organization has "
# Repositories outside the account's list, keyed by the lowercase name that a check requests.
REPOSITORIES = {
    "/repos/orbit/public": (200, {"full_name": "Orbit/Public"}, {}),
    HELD_REPOSITORY: (200, {"full_name": "Orbit/Held"}, {}),
    "/repos/orbit/missing": (404, {"message": "Not Found"}, {}),
    "/repos/orbit/renamed": (301, {"message": "Moved Permanently"}, {"Location": "/repositories/1"}),
    "/repos/orbit/denied": (403, {"message": "Forbidden"}, {}),
    "/repos/orbit/saml": (403, {"message": "Forbidden"}, {"X-GitHub-SSO": "required; url=https://github.test/orgs/orbit/sso"}),
    "/repos/orbit/network": (403, {"message": DENIED + "an IP allow list enabled, and your IP address is not permitted."}, {}),
    "/repos/orbit/oauth": (403, {"message": DENIED + "enabled OAuth App access restrictions."}, {}),
}
JOB_PATH = "/repos/fixture/project/actions/runs/121/jobs"


def configure(server):
    server.settings_trace = []
    server.settings_used = {"core": 0, "graphql": 0}
    server.settings_mode = "normal"
    server.settings_gate = None


def handles(target):
    return target.startswith(("/settings/", "/user/repos?", "/repos/"))


def get(handler, gate_type):
    server = handler.server
    target = handler.path
    if target == "/settings/trace":
        with server.lock:
            trace = json.dumps(server.settings_trace).encode()
        return handler.reply(200, trace)
    if target == "/settings/hold":
        with server.lock:
            server.settings_gate = gate_type()
        return handler.reply(204)
    if target in ("/settings/arrived", "/settings/release"):
        with server.lock:
            gate = server.settings_gate
        if gate is None:
            return handler.reply(404)
        if target.endswith("arrived"):
            return handler.reply(204 if gate.arrived.wait(10) else 408)
        gate.released.set()
        return handler.reply(204 if gate.finished.wait(10) else 408)
    if target in ("/settings/normal", "/settings/large", "/settings/oversized", "/settings/permission", "/settings/throttle", "/settings/redirect"):
        with server.lock:
            server.settings_mode = target.rsplit("/", 1)[1]
        return handler.reply(204)

    with server.lock:
        mode = server.settings_mode
        gate = server.settings_gate if target == WORKFLOWS or target.lower() == HELD_REPOSITORY else None
        if gate is not None:
            if gate.claimed:
                gate = None
            else:
                gate.claimed = True

    status, payload, headers = rest(target, mode, gate is not None)
    if status == 404 and target.lower() not in REPOSITORIES:
        return handler.reply(404)
    respond(handler, "core", status, payload, headers, gate=gate)


def rest(target, mode, held):
    headers = {}
    if target.lower() in REPOSITORIES:
        return REPOSITORIES[target.lower()]
    if mode in ("large", "oversized") and target in (DISCOVERY + "1", DISCOVERY + "2"):
        first = target.endswith("1")
        names = [f"fixture/first-{n:03}" for n in range(100)] if first else (
            [f"fixture/second-{n:03}" for n in range(60)] + ["fixture/webrtc", "fixture/webrtc-samples"])
        padding = "x" * (OVERSIZED_ROW if mode == "oversized" and not first else LARGE_ROW)
        if mode == "oversized" and not first:
            names += [f"fixture/third-{n:03}" for n in range(38)]
        return 200, [{"full_name": name, "description": padding} for name in names], headers
    if mode == "large" and target == WORKFLOWS + "/42/runs":
        return 200, {"workflow_runs": [{"id": 121, "repository": "x" * 300_000}]}, headers
    if target == DISCOVERY + "1":
        return 200, [
            {"full_name": name} for name in
            ["fixture/Repo10", "fixture/repo2"] + [f"fixture/z{n:03}" for n in range(98)]
        ], headers
    if target == DISCOVERY + "2":
        return 200, [{"full_name": "fixture/project"}, {"full_name": "FIXTURE/REPO2"}], headers
    if target == WORKFLOWS:
        if held:
            return 200, {"workflows": []}, headers
        if mode == "permission":
            return 403, {"message": "Resource not accessible by integration"}, exhausted(60)
        if mode == "throttle":
            return 403, {"message": "API rate limit exceeded"}, exhausted(15)
        if mode == "redirect":
            return 302, {}, {"Location": "/user"}
        return 200, {"workflows": [
            {"id": 80, "name": "Café", "state": "active", "path": "cafe.yml"},
            {"id": 81, "name": "Cafe\u0301", "state": "active", "path": "duplicate.yml"},
            {"id": 42, "name": " Build ", "path": ".github/build.yml", "state": "active",
             "html_url": "actions/workflow a.yml", "badge_url": None},
        ]}, headers
    if target == WORKFLOWS + "/42/runs":
        return 200, {"workflow_runs": [{"id": 121}]}, headers
    if target == JOB_PATH:
        return 200, {"total_count": 2, "jobs": [{"id": 1, "name": " Build ", "status": "queued"}]}, headers
    if target == JOB_PATH + "?page=2":
        return 200, {"total_count": 2, "jobs": [{"id": 2, "name": "Test", "status": "completed"}]}, headers
    run_query = WORKFLOWS + "/42/runs?per_page=100&page=1&created="
    if target.startswith(run_query):
        date_range = target[len(run_query):]
        if re.fullmatch(r"2026-(?:03-16|04-08)T[0-9]{2}:00:00Z\.\.2026-04-15T12:00:00Z", date_range):
            return 200, RUNS, headers
    if target == "/repos/fixture/project/actions/runs/3/jobs?per_page=100&page=1":
        return 200, {"total_count": 2, "jobs": [{
            "id": 3, "name": "build", "status": "completed", "conclusion": "failure",
            "started_at": "2026-04-15T12:00:00Z", "completed_at": "2026-04-15T12:00:04Z",
        }]}, headers
    return 404, {"message": "Unknown Settings scenario"}, headers


def exhausted(seconds):
    return {"X-RateLimit-Used": "5000", "X-RateLimit-Remaining": "0", "X-RateLimit-Reset": str(int(time.time()) + seconds)}


def post(handler, request):
    status, payload = (200, CHECKS) if request == CHECK_REQUEST else (400, {})
    if handler.headers.get("Content-Type") != "application/json":
        status, payload = 400, {}
    respond(handler, "graphql", status, payload, {}, request=request)


def respond(handler, resource, status, payload, headers, request=b"", gate=None):
    server = handler.server
    if handler.headers.get("Authorization") != "Bearer fixture-token":
        status, payload = 401, {}
    elif handler.headers.get("Accept") != "application/json":
        status, payload = 400, {}
    if not isinstance(payload, bytes):
        payload = json.dumps(payload, ensure_ascii=False, separators=(",", ":")).encode()
    with server.lock:
        server.settings_used[resource] += 1
        used = server.settings_used[resource]
        limits = {"X-RateLimit-Resource": resource, "X-RateLimit-Used": str(used), "X-RateLimit-Limit": "5000",
                  "X-RateLimit-Remaining": str(5000 - used), "X-RateLimit-Reset": str(int(time.time()) + 3600)}
        limits.update(headers)
        call = {
            "method": handler.command, "target": handler.path, "status": status, "bytes": len(payload),
            "requestSHA256": hashlib.sha256(request).hexdigest(), "responseSHA256": hashlib.sha256(payload).hexdigest(),
            "quota": {"resource": resource, **{
                key: int(limits[f"X-RateLimit-{key.title()}"]) for key in ("used", "remaining", "limit", "reset")
            }},
        }
        server.settings_trace.append(call)
    print(json.dumps(call), file=sys.stderr, flush=True)
    if gate is not None:
        gate.arrived.set()
        gate.released.wait(10)
    try:
        handler.reply(status, payload, limits)
    finally:
        if gate is not None:
            gate.finished.set()
