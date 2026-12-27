"""Wire cases for the signed Rust dashboard-details fixture.

The router can match a request against an explicit scenario. This module owns
synthetic wire data only. GETs in the first checks phase may arrive in either
order. A later phase must wait for the preceding phase to finish.
"""

import hashlib
import json
import sys
from dataclasses import dataclass, replace

import rust_backend_large_reads_fixture as large_reads
from rust_backend_dashboard_fixture import ROOT, TRAFFIC, fixture_bytes


SCENARIO = "global-review-and-lazy-revisions"
GOLDENS = ROOT / "Packages/RustGitHubCore/tests/fixtures/dashboard_details"
COMMIT = "/repos/elsewhere/library/commits/" + "b" * 40
API = "/repos/elsewhere/library/actions/runs"
RUN_URL = "https://github.com/elsewhere/library/actions/runs/99"
CONTROL = "/dashboard-details-fixture/"


@dataclass(frozen=True)
class Exchange:
    operation: str
    method: str
    target: str
    response: bytes
    request: bytes = b""
    status: int = 200


def graph(operation, query, response):
    return Exchange(operation, "POST", "/graphql", fixture_bytes(response), (GOLDENS / query).read_bytes())


def json_bytes(value):
    return json.dumps(value, separators=(",", ":"), sort_keys=True).encode()


CHECK_RUNS = Exchange("dashboardCheckRuns", "GET", f"{COMMIT}/check-runs?per_page=9", fixture_bytes("external-check-runs"))
STATUSES = Exchange("dashboardCommitStatuses", "GET", f"{COMMIT}/status?per_page=9", fixture_bytes("external-status"))
CONFIRM = graph("dashboardConfirmHead", "confirm-head.json", "confirm-external-head")
COMMENTS = graph("dashboardReviewComments", "comments.json", "comments-current")

ACTION_CHECKS = replace(CHECK_RUNS, response=json_bytes({"check_runs": [
    {
        "name": name, "app": {"slug": "github-actions"}, "status": "completed", "conclusion": "success",
        "head_sha": "b" * 40, "details_url": RUN_URL,
    }
    for name in ("Build", "Test")
]}))
METADATA = Exchange("dashboardWorkflowRuns", "GET", f"{API}?head_sha={'b' * 40}&per_page=100", json_bytes({
    "workflow_runs": [{
        "id": 99, "name": "CI", "head_sha": "b" * 40, "status": "completed", "conclusion": "success",
        "html_url": RUN_URL,
    }],
}))
JOBS = Exchange("listWorkflowRunJobs", "GET", f"{API}/99/jobs", json_bytes({
    "total_count": 1,
    "jobs": [{
        "id": 50, "name": "Build", "status": "completed", "conclusion": "success",
        "created_at": "2026-10-10T00:00:00Z", "html_url": f"{RUN_URL}/job/50",
        "steps": [{"number": 2, "name": "Compile", "status": "completed", "conclusion": "success"}],
    }],
}))
JOBS_DENIED = replace(JOBS, status=403, response=b'{"message":"Resource not accessible"}')

CASES = {
    "external": ((CHECK_RUNS, STATUSES), (CONFIRM,)),
    "external-changed-head": (
        (CHECK_RUNS, STATUSES),
        (replace(CONFIRM, response=json_bytes({"data": {"repository": {"pullRequest": {"headRefOid": "c" * 40}}}})),),
    ),
    "enriched": ((ACTION_CHECKS, STATUSES), (METADATA,), (JOBS,), (CONFIRM,)),
    "enriched-denied-jobs": ((ACTION_CHECKS, STATUSES), (METADATA,), (JOBS_DENIED,)),
    "comments": ((COMMENTS,),),
    "comments-changed-head": ((replace(COMMENTS, response=fixture_bytes("comments-changed")),),),
    "comments-denied": ((replace(COMMENTS, status=403, response=b'{"message":"Resource not accessible"}'),),),
}


def match(mode, method, target, headers, body):
    """Return only the exact synthetic read for this scenario and credential."""
    if (
        headers.get("Authorization") != "Bearer fixture-token"
        or headers.get("Accept") != "application/json"
        or headers.get("Cookie") is not None
        or headers.get("Content-Type") != ("application/json" if method == "POST" else None)
    ):
        return None
    for phase in CASES.get(mode, ()):
        for exchange in phase:
            if (exchange.method, exchange.target, exchange.request) == (method, target, body):
                return exchange
    return None


def configure(server):
    server.dashboard_details_mode = None
    server.dashboard_details_trace = []
    server.dashboard_details_gate = None


def control(handler, gate_type):
    if not handler.path.startswith(CONTROL):
        return False
    server = handler.server
    action = handler.path.removeprefix(CONTROL)
    if action == "trace":
        with server.lock:
            data = json_bytes(server.dashboard_details_trace)
        handler.reply(200, data)
    elif action == "hold-comments":
        with server.lock:
            server.dashboard_details_mode = "comments"
            server.dashboard_details_gate = gate_type()
        handler.reply(204)
    elif action in CASES:
        with server.lock:
            server.dashboard_details_mode = action
        handler.reply(204)
    elif action in ("arrived", "release") and server.dashboard_details_gate is not None:
        gate = server.dashboard_details_gate
        if action == "release":
            gate.released.set()
        event = gate.arrived if action == "arrived" else gate.finished
        handler.reply(204 if event.wait(10) else 408)
    else:
        handler.reply(404)
    return True


def respond(handler, body):
    server = handler.server
    with server.lock:
        mode = server.dashboard_details_mode
        if mode is None:
            return False
        if handler.command == "POST":
            if handler.path != "/graphql" or body not in (CONFIRM.request, COMMENTS.request):
                return False
        elif not handler.path.startswith((COMMIT + "/", API)):
            return False
        exchange = match(mode, handler.command, handler.path, handler.headers, body)
        gate = server.dashboard_details_gate
        if exchange is None or exchange.operation != COMMENTS.operation or gate is None or gate.claimed:
            gate = None
        else:
            gate.claimed = True
        status = exchange.status if exchange else 400
        response = exchange.response if exchange else b"{}"
        if status == 200:
            response = large_reads.reply(server.large_reads, exchange.operation, response)
        observation = {
            "operation": exchange.operation if exchange else "invalid",
            "method": handler.command, "status": status, "bytes": len(response),
            "requestSHA256": hashlib.sha256(body).hexdigest(),
        }
        server.dashboard_details_trace.append(observation)
    print(json.dumps(observation), file=sys.stderr, flush=True)
    if gate is not None:
        gate.arrived.set()
        gate.released.wait(10)
    try:
        handler.reply(status, response)
    finally:
        if gate is not None:
            gate.finished.set()
    return True


def validate():
    """Check all scenario routes and their shared Swift corpus pins without a listener."""
    for scenario, corpus_step in (
        ("external", "external"), ("comments", "comments"), ("comments-changed-head", "changed-head"),
    ):
        expected = TRAFFIC[SCENARIO][corpus_step]
        exchanges = [exchange for phase in CASES[scenario] for exchange in phase]
        assert len(exchanges) == len(expected["calls"]) == expected["httpRequestCount"]
        assert sum(len(exchange.response) for exchange in exchanges) == expected["decodedResponseBytes"]
        for exchange, call in zip(exchanges, expected["calls"]):
            assert (exchange.method, exchange.target, exchange.status) == (call["method"], call["target"], call["status"])
            assert len(exchange.response) == call["decodedResponseBytes"]
            if exchange.request:
                assert json.loads(exchange.request)["variables"] == call["variables"]

    for scenario, phases in CASES.items():
        exchanges = [exchange for phase in phases for exchange in phase]
        assert len({(exchange.method, exchange.target, exchange.request) for exchange in exchanges}) == len(exchanges)
        for exchange in exchanges:
            headers = {"Authorization": "Bearer fixture-token", "Accept": "application/json"}
            if exchange.method == "POST":
                headers["Content-Type"] = "application/json"
            args = (scenario, exchange.method, exchange.target)
            assert match(*args, headers, exchange.request) == exchange
            assert match(*args, headers, exchange.request + b" ") is None
            assert match(*args, {**headers, "Authorization": "Bearer other"}, exchange.request) is None
            assert match(*args, {**headers, "Cookie": "fixture"}, exchange.request) is None
            assert match(scenario, "DELETE", exchange.target, headers, exchange.request) is None
            assert match(scenario, exchange.method, exchange.target + "/", headers, exchange.request) is None

    checks = json.loads(ACTION_CHECKS.response)["check_runs"]
    run, = json.loads(METADATA.response)["workflow_runs"]
    jobs = json.loads(JOBS.response)
    assert len(checks) == 2 and all(check["details_url"] == run["html_url"] for check in checks)
    assert all(check["head_sha"] == run["head_sha"] for check in checks)
    assert jobs["total_count"] == len(jobs["jobs"]) == 1
    job, = jobs["jobs"]
    assert job["html_url"] == f'{run["html_url"]}/job/{job["id"]}'
    assert job["steps"][0]["number"] == 2
    assert CASES["enriched-denied-jobs"][-1] == (JOBS_DENIED,)
    print(f"Validated {len(CASES)} dashboard-detail scenarios and three Swift corpus traffic pins")


if __name__ == "__main__":
    validate()
