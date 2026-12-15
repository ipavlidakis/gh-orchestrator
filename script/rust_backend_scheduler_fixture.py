"""Pinned Swift-reference routes for the signed scheduler fixture."""

import hashlib
import json
import re
import textwrap
from pathlib import Path

from rust_backend_dashboard_fixture import RESPONSES, REVIEW, fixture_bytes


ROOT = Path(__file__).resolve().parents[1]
TRAFFIC = json.loads(Path(__file__).with_name("rust_backend_scheduler_traffic.json").read_text())


def encode(body):
    return json.dumps(body, ensure_ascii=False, sort_keys=True, separators=(",", ":")).replace("/", r"\/").encode()


def swift_dashboard_request():
    source = (
        ROOT / "Packages/GitHubCore/Sources/GitHubCore/PullRequests/Snapshots/PullRequestSearchQuery.swift"
    ).read_text()
    document = re.search(r'var document: String \{\n\s*"""\n(.*?)\n\s*"""', source, re.S)[1]
    detail = re.search(r'if includesDashboardVerdict \{\n\s*return "([^"]+)"', source)[1]
    query = textwrap.dedent(document).replace(r"\(limits.searchResultLimit)", "8").replace(r"\(detailFields)", detail)
    return encode({"query": query, "variables": REVIEW["variables"]})


REQUESTS = {
    "dashboard": swift_dashboard_request(),
    "notifications": (
        ROOT / "Packages/RustGitHubCore/tests/fixtures/notification_reads/swift_requests.jsonl"
    ).read_bytes().splitlines()[2],
}


def route(method, target, headers, body):
    if method != TRAFFIC["method"] or target != TRAFFIC["target"]:
        raise ValueError("unexpected scheduler fixture route")
    if (headers.get("Authorization") != "Bearer fixture-token"
            or headers.get("Content-Type") != "application/json"
            or headers.get("Cookie") is not None):
        raise ValueError("unexpected scheduler fixture headers")
    for kind, expected in REQUESTS.items():
        if body == expected:
            return kind
    raise ValueError("unexpected scheduler fixture body")


def dashboard_response(title=None, held_page=False):
    if title is None and not held_page:
        return fixture_bytes("review-checks")
    # Keep the corpus rows and partial-access warnings for both reference arms.
    body = json.loads(fixture_bytes("review-checks"))
    search = body["data"]["search"]
    if title is not None:
        next(row for row in search["nodes"] if row is not None)["title"] = title
    if held_page:
        # A retired completion must never send a request for this continuation.
        search["pageInfo"] = {"hasNextPage": True, "endCursor": "retired-scheduler-next"}
    return encode(body)


def notification_response(decisions=("REVIEW_REQUIRED",) * 4):
    if len(decisions) != 4 or any(
        decision not in ("REVIEW_REQUIRED", "APPROVED", "CHANGES_REQUESTED") for decision in decisions
    ):
        raise ValueError("unexpected scheduler review fixture")
    rows = [
        {
            "number": number,
            "title": f"Scheduler fixture PR {number}",
            "url": f"https://github.com/Example/Project/pull/{number}",
            "author": {"login": "fixture"},
            "reviewDecision": decision,
        }
        for number, decision in enumerate(decisions, start=1)
    ]
    return encode({
        "data": {"repository": {
            "isArchived": False,
            "pullRequests": {
                "totalCount": len(rows),
                "pageInfo": {"hasNextPage": False, "endCursor": None},
                "nodes": rows,
            },
        }},
    })


def quota_headers(sequence):
    """Return one deterministic GraphQL quota step for a one-based request sequence."""
    used = sequence + TRAFFIC["quota"]["usedBeforeFirstRequest"]
    limit = TRAFFIC["quota"]["limit"]
    return {
        "X-RateLimit-Resource": TRAFFIC["quota"]["resource"],
        "X-RateLimit-Limit": str(limit),
        "X-RateLimit-Used": str(used),
        "X-RateLimit-Remaining": str(limit - used),
        "X-RateLimit-Reset": str(TRAFFIC["quota"]["reset"]),
    }


def compare_traces(scenario, swift_phases, rust_phases):
    """Compare actual feature traces from two fresh instances of the same script."""
    phases = TRAFFIC["scenarios"][scenario]
    if len(swift_phases) != len(phases) or len(rust_phases) != len(phases):
        raise ValueError(f"{scenario}: unexpected number of trace phases")
    sequence = 0
    fields = ("method", "target", "status", "bytes", "requestSHA256", "responseSHA256")
    for phase, swift, rust in zip(phases, swift_phases, rust_phases):
        requests = sorted(TRAFFIC["requestSHA256"][kind] for kind in phase["requests"])
        for calls in (swift, rust):
            if sorted(call["requestSHA256"] for call in calls) != requests:
                raise ValueError(f"{scenario}: unexpected requests at {phase['phase']}")
            for index, call in enumerate(calls, start=sequence + 1):
                headers = quota_headers(index)
                expected_quota = {
                    "resource": headers["X-RateLimit-Resource"],
                    **{field: int(headers[f"X-RateLimit-{field.title()}"])
                       for field in ("used", "remaining", "limit", "reset")},
                }
                if (call["method"], call["target"], call["status"], call["quota"]) != (
                    TRAFFIC["method"], TRAFFIC["target"], 200, expected_quota,
                ):
                    raise ValueError(f"{scenario}: unexpected HTTP result at {phase['phase']}")
        if sorted(tuple(call[key] for key in fields) for call in swift) != sorted(
            tuple(call[key] for key in fields) for call in rust
        ):
            raise ValueError(f"{scenario}: response bytes differ at {phase['phase']}")
        sequence += len(requests)


if __name__ == "__main__":
    for kind, request in REQUESTS.items():
        assert hashlib.sha256(request).hexdigest() == TRAFFIC["requestSHA256"][kind]
        assert route("POST", "/graphql", {
            "Authorization": "Bearer fixture-token",
            "Content-Type": "application/json",
        }, request) == kind
    rust_dashboard = (ROOT / "Packages/RustGitHubCore/src/dashboard/listing.graphql").read_text().rstrip()
    assert encode({"query": rust_dashboard.replace("PAGE_SIZE", "8"), "variables": REVIEW["variables"]}) == REQUESTS["dashboard"]
    assert json.loads(dashboard_response()) == RESPONSES["review-checks"]
    assert hashlib.sha256(dashboard_response()).hexdigest() == TRAFFIC["dashboardResponseSHA256"]
    assert len(dashboard_response()) == REVIEW["decodedResponseBytes"]
    assert json.loads(dashboard_response("Held old listing", held_page=True))["data"]["search"]["pageInfo"]["hasNextPage"]
    assert len(json.loads(notification_response())["data"]["repository"]["pullRequests"]["nodes"]) == 4
    assert quota_headers(1)["X-RateLimit-Used"] == str(REVIEW["quota"]["used"])
    for phases in TRAFFIC["scenarios"].values():
        assert set(kind for phase in phases for kind in phase["requests"]) <= set(REQUESTS)


class Scenario:
    """A phase can advance only across the caller's observed synchronization barriers."""

    def __init__(self, scenario, gate_type):
        self.scenario = scenario
        self.index = 0
        self.phases = [[] for _ in TRAFFIC["scenarios"][scenario]]
        self.gate_type = gate_type
        self.gate = None
        self.recovery_gate = None
        self.requests = 0

    def phase(self, index):
        if index != self.index + 1 or index >= len(self.phases):
            raise ValueError("unexpected scheduler phase transition")
        self.index = index

    def response(self, kind):
        if kind == "dashboard":
            if self.scenario == "interruption" and self.index == 1:
                return dashboard_response("Retired scheduler listing", held_page=True)
            if self.scenario == "interruption" and self.index == 4:
                return dashboard_response("Recovered scheduler listing")
            if self.scenario == "postMutation" and self.index == 1:
                return dashboard_response("Superseded scheduler listing")
            if self.scenario == "postMutation" and self.index == 3:
                return dashboard_response("Current scheduler listing")
            return dashboard_response()
        decisions = ("REVIEW_REQUIRED",) * 4
        if self.scenario == "authorization" and self.index == 1:
            decisions = ("APPROVED", *decisions[1:])
        if self.scenario == "authorization" and self.index == 4:
            decisions = ("APPROVED", "CHANGES_REQUESTED", *decisions[2:])
        if self.scenario == "notificationReplay" and self.index == 1:
            decisions = ("APPROVED",) * 4
        return notification_response(decisions)

    def serve(self, method, target, request_headers, body):
        self.requests += 1
        gate = None
        try:
            kind = route(method, target, request_headers, body)
            response = self.response(kind)
            status = 200
            if (self.index == 1 and kind == "dashboard" and self.scenario in ("interruption", "postMutation")
                    and self.gate is None):
                gate = self.gate = self.gate_type()
            if self.scenario == "interruption" and self.index == 4 and kind == "dashboard":
                if self.recovery_gate is None:
                    gate = self.recovery_gate = self.gate_type()
        except ValueError:
            response = b"{}"
            status = 400
        headers = quota_headers(self.requests)
        limits = TRAFFIC["quota"]
        self.phases[self.index].append({
            "method": method,
            "target": target,
            "status": status,
            "bytes": len(response),
            "requestSHA256": hashlib.sha256(body).hexdigest(),
            "responseSHA256": hashlib.sha256(response).hexdigest(),
            "quota": {
                "resource": limits["resource"], "used": int(headers["X-RateLimit-Used"]),
                "remaining": int(headers["X-RateLimit-Remaining"]), "limit": limits["limit"],
                "reset": limits["reset"],
            },
        })
        return status, response, headers, gate


def control(handler, gate_type):
    parts = handler.path.split("/")
    if len(parts) < 3 or parts[1] != "scheduler":
        return False
    command = parts[2]
    server = handler.server
    try:
        if command in ("arrived", "release", "recovered-arrived", "recovered-release") and len(parts) == 3:
            with server.lock:
                script = server.scheduler
                gate = (script.recovery_gate if command.startswith("recovered-") else script.gate) if script else None
            if gate is None:
                raise ValueError("scheduler gate is missing")
            if command.endswith("arrived"):
                handler.reply(204 if gate.arrived.wait(10) else 408)
            else:
                gate.released.set()
                handler.reply(204 if gate.finished.wait(10) else 408)
            return True
        with server.lock:
            if command == "reset" and len(parts) == 5:
                _, _, _, arm, scenario = parts
                if arm not in ("swift", "rust") or scenario not in TRAFFIC["scenarios"]:
                    raise ValueError("unexpected scheduler fixture scenario")
                server.scheduler = Scenario(scenario, gate_type)
                server.scheduler_traces[scenario, arm] = server.scheduler.phases
            elif command == "phase" and len(parts) == 4 and server.scheduler:
                server.scheduler.phase(int(parts[3]))
            elif command == "trace" and len(parts) == 3 and server.scheduler:
                handler.reply(200, encode(server.scheduler.phases))
                return True
            elif command == "compare" and len(parts) == 4:
                scenario = parts[3]
                compare_traces(scenario, server.scheduler_traces[scenario, "swift"], server.scheduler_traces[scenario, "rust"])
            elif command == "stop" and len(parts) == 3:
                if server.scheduler:
                    for gate in (server.scheduler.gate, server.scheduler.recovery_gate):
                        if gate:
                            gate.released.set()
                server.scheduler = None
            else:
                raise ValueError("unknown scheduler fixture control")
        handler.reply(204)
    except (KeyError, ValueError) as error:
        handler.reply(400, encode({"error": str(error)}))
    return True


def respond(handler, body):
    with handler.server.lock:
        if handler.server.scheduler is None:
            return False
        status, response, headers, gate = handler.server.scheduler.serve(
            handler.command, handler.path, handler.headers, body
        )
    if gate is not None:
        gate.arrived.set()
    try:
        if gate is not None and not gate.released.wait(15):
            handler.reply(408)
        else:
            handler.reply(status, response, headers)
    finally:
        if gate is not None:
            gate.finished.set()
    return True
