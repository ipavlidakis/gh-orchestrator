"""Strict, opt-in loopback corpus for signed Actions retry ownership."""

from __future__ import annotations

from dataclasses import dataclass
import hashlib
import json
import sys
import threading

from rust_backend_actions_fixture import ACCESS_BYTES, HEAD

CONTROL = "/actions-writes-fixture/"
RUN = "/repos/fixture/project/actions/runs/99"
JOB_DETAILS = "/repos/fixture/project/actions/jobs/50"
JOB_POST = JOB_DETAILS + "/rerun"
FAILED_POST = RUN + "/rerun-failed-jobs"
JOBS = RUN + "/attempts/3/jobs"
ETAG = '"retry-fixture-v1"'
AUTH = "Bearer fixture-token"


def packed(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":")).encode()


def run(attempt=3):
    return packed({
        "id": 99, "run_attempt": attempt, "head_sha": HEAD.upper(),
        "created_at": "2026-12-15T00:00:00Z", "status": "completed", "conclusion": "failure",
    })


def access(permission):
    return packed({"data": {"repository": {"pullRequest": {
        "headRefOid": HEAD, "repository": {"viewerPermission": permission},
    }}}})


def page(ids):
    return packed({"total_count": 31, "jobs": [
        {"id": job, "name": f"Fixture job {job}", "status": "completed", "conclusion": "failure"}
        for job in ids
    ]})


@dataclass(frozen=True)
class Step:
    operation: str
    method: str
    target: str
    response: bytes = b""
    request: bytes = b""
    status: int = 200
    validator: str | None = None
    etag: str | None = None
    hold: bool = False
    drop_response: bool = False

    @property
    def accept(self):
        return "application/vnd.github+json" if self.target == JOB_POST else "application/json"

    def matches(self, handler, body):
        headers = handler.headers
        return (
            (handler.command, handler.path, body) == (self.method, self.target, self.request)
            and headers.get("Authorization") == AUTH
            and headers.get("Accept") == self.accept
            and headers.get("If-None-Match") == self.validator
            and headers.get("If-Modified-Since") is None
            and headers.get("Cookie") is None
            and (self.target != "/graphql" or headers.get("Content-Type") == "application/json")
        )


def run_read(operation, *, attempt=3, validator=None, etag=None, hold=False):
    return Step(operation, "GET", RUN, run(attempt), validator=validator, etag=etag, hold=hold)


def permission(operation="fresh-permission", value="WRITE"):
    return Step(operation, "POST", "/graphql", access(value), ACCESS_BYTES)


DISPLAY = (run_read("display-run"), permission("display-permission"))
PREFLIGHT = (
    run_read("initial-run"),
    Step("jobs-page-1", "GET", JOBS, page(range(100, 130))),
    Step("jobs-page-2", "GET", JOBS + "?page=2", page([50])),
)
CURRENT = run_read("current-run")
JOB = Step("rerun-job", "POST", JOB_POST, status=201)
FAILED = Step("rerun-failed-jobs", "POST", FAILED_POST, status=201)

SCENARIOS = {
    "accepted-job": PREFLIGHT + (permission(), CURRENT, JOB),
    "fresh-permission-denied": DISPLAY + (permission(value="READ"),),
    "cancelled-before-start": DISPLAY + (permission(), run_read("current-run", hold=True)),
    "retired-before-start": DISPLAY + (permission(), run_read("current-run", hold=True)),
    "retired-after-start": DISPLAY + (permission(), CURRENT, Step(
        "rerun-failed-jobs", "POST", FAILED_POST, status=201, hold=True,
    ), run_read("confirmation-run", attempt=4)),
    "accepted-lost-ipc": DISPLAY + (permission(), CURRENT, FAILED),
    "uncertain-upstream": (
        run_read("display-run", etag=ETAG), permission("display-permission"), permission(), CURRENT,
        Step("rerun-failed-jobs", "POST", FAILED_POST, status=201, drop_response=True),
        run_read("confirmation-run", attempt=4),
    ),
    "uncertain-throttled-confirmation": (
        # The previous uncertainty left this stale validator in the coordinated display cache.
        run_read("display-run", validator=ETAG), permission("display-permission"), permission(), CURRENT,
        Step("rerun-failed-jobs", "POST", FAILED_POST, status=503, response=packed({"message": "fixture"})),
        Step("confirmation-throttled", "GET", RUN, status=429, response=packed({"message": "secondary rate limit"})),
    ),
    "swift-rollback": DISPLAY + PREFLIGHT + (permission(), CURRENT, JOB),
    "viewer-origin": (Step("display-job", "GET", JOB_DETAILS, packed({
        "id": 50, "run_id": 99, "run_attempt": 3, "head_sha": HEAD, "status": "completed", "conclusion": "failure",
    })),) + DISPLAY + (permission(), CURRENT, FAILED),
}


def configure(server):
    server.actions_writes_scenario = None
    server.actions_writes_trace = []
    server.actions_writes_gate = None
    server.actions_writes_index = 0


def control(handler, gate_type):
    if not handler.path.startswith(CONTROL):
        return False
    server = handler.server
    action = handler.path.removeprefix(CONTROL)
    if action.startswith("begin/") and (scenario := action.removeprefix("begin/")) in SCENARIOS:
        with server.lock:
            server.actions_writes_scenario = scenario
            server.actions_writes_index = 0
            server.actions_writes_trace = []
            server.actions_writes_gate = gate_type() if any(step.hold for step in SCENARIOS[scenario]) else None
        handler.reply(204)
    elif action == "trace":
        with server.lock:
            trace = list(server.actions_writes_trace)
        handler.reply(200, packed(trace))
    elif action in ("arrived", "release") and (gate := server.actions_writes_gate) is not None:
        if action == "release":
            gate.released.set()
        wait = gate.arrived if action == "arrived" else gate.finished
        handler.reply(204 if wait.wait(10) else 408)
    else:
        handler.reply(404)
    return True


def respond(handler, body):
    server = handler.server
    if handler.path == "/graphql":
        if b"headRefOid repository { viewerPermission }" not in body:
            return False
    elif handler.path != RUN and handler.path not in (JOB_DETAILS, JOB_POST, FAILED_POST) and not handler.path.startswith(RUN + "/attempts/"):
        return False
    with server.lock:
        if server.actions_writes_scenario is None:
            return False
        steps = SCENARIOS[server.actions_writes_scenario]
        index = server.actions_writes_index
        step = steps[index] if index < len(steps) else None
        valid = step is not None and step.matches(handler, body)
        if valid:
            server.actions_writes_index += 1
        status = step.status if valid else 400
        drop_response = valid and step.drop_response
        mutation_applied = valid and handler.path in (JOB_POST, FAILED_POST) and status == 201
        response = step.response if valid else b""
        trace = {
            "operation": step.operation if valid else "unexpected",
            "method": handler.command, "target": handler.path, "status": None if drop_response else status,
            "requestSHA256": hashlib.sha256(body).hexdigest(),
            "responseSHA256": hashlib.sha256(response).hexdigest(), "bytes": len(response),
            "validator": handler.headers.get("If-None-Match") or handler.headers.get("If-Modified-Since"),
            "accept": handler.headers.get("Accept"),
            "mutationApplied": mutation_applied,
        }
        server.actions_writes_trace.append(trace)
        gate = server.actions_writes_gate if valid and step.hold else None
    print(json.dumps(trace, sort_keys=True), file=sys.stderr, flush=True)
    try:
        if gate is not None:
            gate.arrived.set()
            if not gate.released.wait(10):
                handler.reply(408)
                return True
        if drop_response:
            # The synthetic upstream applied the fully read POST and lost its reply.
            handler.close_connection = True
        else:
            headers = {"Cache-Control": "no-store"}
            if valid and step.etag is not None:
                headers = {"Cache-Control": "max-age=0", "ETag": step.etag}
            if status == 429:
                headers["Retry-After"] = "0"
            handler.reply(status, response, headers)
    finally:
        if gate is not None:
            gate.finished.set()
    return True


def self_test():
    from types import SimpleNamespace
    from unittest.mock import Mock, patch

    total = 0
    for name, steps in SCENARIOS.items():
        server = SimpleNamespace(lock=threading.Lock())
        configure(server)

        def gate():
            return SimpleNamespace(arrived=threading.Event(), released=threading.Event(), finished=threading.Event())

        handler = SimpleNamespace(path=CONTROL + "begin/" + name, server=server, reply=Mock(),
                                  send_response=Mock(), send_header=Mock(), end_headers=Mock())
        assert control(handler, gate)
        for step in steps:
            handler.command, handler.path = step.method, step.target
            handler.headers = {
                "Accept": step.accept, "Authorization": AUTH, "Content-Type": "application/json",
            }
            if step.hold:
                server.actions_writes_gate.released.set()
            with patch("builtins.print"):
                for bad in ("If-None-Match", "If-Modified-Since", "Cookie"):
                    handler.headers[bad] = "invalid"
                    assert respond(handler, step.request)
                    assert server.actions_writes_trace.pop()["status"] == 400
                    del handler.headers[bad]
                handler.headers["Authorization"] = "Bearer rejected-fixture-token"
                assert respond(handler, step.request)
                assert server.actions_writes_trace.pop()["status"] == 400
                handler.headers["Authorization"] = AUTH
                if step.validator is not None:
                    handler.headers["If-None-Match"] = step.validator
                if step.request:
                    assert respond(handler, step.request + b" ")
                    assert server.actions_writes_trace.pop()["status"] == 400
                handler.reply.reset_mock()
                assert respond(handler, step.request)
            assert server.actions_writes_trace[-1]["status"] == (None if step.drop_response else step.status)
            assert server.actions_writes_trace[-1]["responseSHA256"] == hashlib.sha256(step.response).hexdigest()
            if step.drop_response:
                assert server.actions_writes_trace[-1]["mutationApplied"] is True
                assert handler.close_connection is True
                handler.reply.assert_not_called()
                handler.send_response.assert_not_called()
                handler.send_header.assert_not_called()
                handler.end_headers.assert_not_called()
            total += 1
        handler.path, handler.command = "/repos/fixture/project/actions/jobs/52/logs", "GET"
        assert not respond(handler, b"")
        assert server.actions_writes_index == len(steps)
        assert len(server.actions_writes_trace) == len(steps)
    print(f"{len(SCENARIOS)} Actions write scenarios, {total} wire observations and header controls passed")


if __name__ == "__main__":
    self_test()
