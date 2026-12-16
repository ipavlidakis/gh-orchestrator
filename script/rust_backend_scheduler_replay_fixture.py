#!/usr/bin/env python3
"""Standalone loopback traffic for the signed scheduler replay tests."""

import argparse
import hashlib
import json
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Lock

from rust_backend_dashboard_fixture import TRAFFIC as DASHBOARD_TRAFFIC, fixture_bytes
from rust_backend_scheduler_fixture import REQUESTS, encode, quota_headers


REVIEW_REQUEST = json.loads(REQUESTS["dashboard"])
ROSTER_REQUEST = REQUESTS["notifications"]
ROSTER_LIMIT = 65
NORMAL = "REVIEW_REQUIRED"
APPROVED = "APPROVED"
ALL_SIGNALS_REQUEST = (
    Path(__file__).resolve().parents[1] / "Packages/RustGitHubCore/tests/fixtures/notification_reads/swift_requests.jsonl"
).read_bytes().splitlines()[4]
REST_PATHS = {
    "workflow-run": "/repos/Example/Project/actions/runs/10",
    "workflow-jobs": "/repos/Example/Project/actions/runs/10/attempts/2/jobs",
}


def dashboard_request(fixture, page, count):
    request = DASHBOARD_TRAFFIC[fixture]["list"]["calls"][page]
    return encode({
        "query": REVIEW_REQUEST["query"].replace("first: 8, after:", f"first: {count}, after:"),
        "variables": request["variables"],
    })


REQUEST_BYTES = {
    "authored": dashboard_request("global-authored", 0, 2),
    "observed-first": dashboard_request("observed-dedup-and-partial-denial", 0, 3),
    "observed-last": dashboard_request("observed-dedup-and-partial-denial", 1, 3),
    "dashboard": REQUESTS["dashboard"],
    "notifications": ROSTER_REQUEST,
    "all-signals": ALL_SIGNALS_REQUEST,
}


def roster(size, approved):
    return encode({
        "data": {"repository": {
            "isArchived": False,
            "pullRequests": {
                "pageInfo": {"hasNextPage": False, "endCursor": None},
                "totalCount": size,
                "nodes": [
                    {
                        "number": number,
                        "title": f"Replay fixture PR {number}",
                        "url": f"https://github.com/Example/Project/pull/{number}",
                        "author": {"login": "fixture"},
                        "reviewDecision": APPROVED if number <= approved else NORMAL,
                    }
                    for number in range(1, size + 1)
                ],
            },
        }},
    })


def connection(nodes):
    return {"totalCount": len(nodes), "pageInfo": {"hasNextPage": False, "endCursor": None}, "nodes": nodes}


def all_signals(phase):
    response = json.loads(roster(2 if phase == 0 else 3, 0))
    for row in response["data"]["repository"]["pullRequests"]["nodes"]:
        number = row["number"]
        row["headRefOid"] = "same-head"
        suites = []
        if number == 1:
            for run, title in ((10, "Build"), (11, "Release")):
                suites.append({"id": f"suite-{run}", "workflowRun": {
                    "resourcePath": f"/Example/Project/actions/runs/{run}", "workflow": {"name": title},
                }})
        row["commits"] = {"nodes": [{"commit": {"oid": "same-head", "checkSuites": connection(suites)}}]}
        threads = []
        if phase and number == 1:
            row["reviewDecision"] = APPROVED
            threads.append({"id": "thread-1", "path": "Sources/Fixture.swift", "isResolved": False, "isOutdated": False,
                            "comments": connection([{"url": row["url"] + "#discussion_r11", "bodyText": "Check the guard",
                                "createdAt": "2026-12-01T10:00:00Z", "author": {"login": "reviewer"}}])})
        elif phase and number == 2:
            row["reviewDecision"] = "CHANGES_REQUESTED"
        row["reviewThreads"] = connection(threads)
    return encode(response)


# Each phase lists the actual feature requests allowed before the next test barrier.
SCENARIOS = {
    "authored": (("authored",), ()),
    "observed": (("observed-first", "observed-last"), ()),
    "overflow": (
        ("dashboard", "notifications"),
        ("dashboard", "notifications"),
        ("dashboard", "notifications"),
        (),
    ),
    "epoch": (
        ("dashboard", "notifications"),
        ("dashboard", "notifications"),
        ("notifications",),
        ("notifications",),
        ("dashboard", "notifications"),
        (),
    ),
    "isolation": (
        ("dashboard", "notifications"),
        ("dashboard", "notifications"),
        (),
        ("dashboard", "notifications"),
        ("dashboard", "notifications"),
        (),
    ),
    "restart": (
        ("dashboard", "notifications"),
        ("dashboard", "notifications"),
        ("dashboard", "notifications"),
        ("dashboard", "notifications"),
        (),
    ),
    "signals": (("dashboard", "all-signals", "workflow-run", "workflow-jobs"),) * 2,
}


def representation(scenario, phase, kind):
    if kind == "all-signals":
        return all_signals(phase)
    if kind in REST_PATHS:
        status = "completed" if phase else "in_progress"
        conclusion = "success" if phase else None
        if kind == "workflow-run":
            return encode({"id": 10, "run_attempt": 2, "status": status, "conclusion": conclusion,
                           "html_url": "https://github.com/Example/Project/actions/runs/10"})
        return encode({"total_count": 2, "jobs": [
            {"id": 55, "name": "Te\u0301sts", "status": status, "conclusion": conclusion,
             "html_url": "https://github.com/Example/Project/actions/runs/10/job/55"},
            {"id": 56, "name": "Lint", "status": status, "conclusion": conclusion},
        ]})
    if kind == "notifications":
        size, approvals = {
            "overflow": (ROSTER_LIMIT, (0, 1, ROSTER_LIMIT)),
            "epoch": (4, (0, 1, 2, 3, 4)),
            "isolation": (4, (0, 1, 0, 1, 2)),
            "restart": (4, (0, 1, 2, 3)),
        }[scenario]
        return roster(size, approvals[phase])
    return fixture_bytes({"authored": "global-authored", "dashboard": "review-checks"}.get(kind, kind))


class ReplayScript:
    def __init__(self, scenario):
        self.scenario = scenario
        self.phase = 0
        self.traces = [[] for _ in SCENARIOS[scenario]]
        self.seen = []

    def advance(self, index):
        self.verify_phase()
        if index != self.phase + 1 or index >= len(self.traces):
            raise ValueError(f"{self.scenario}: invalid phase {index}")
        self.phase = index
        self.seen.clear()

    def verify_phase(self):
        expected = SCENARIOS[self.scenario][self.phase]
        if sorted(expected) != sorted(self.seen):
            raise ValueError(f"{self.scenario} phase {self.phase}: expected {expected}, observed {self.seen}")

    def serve(self, method, target, headers, body):
        if method == "POST":
            kind = next((name for name, request in REQUEST_BYTES.items() if request == body), None)
            route = target == "/graphql" and headers.get("Content-Type") == "application/json"
        else:
            kind = next((name for name, path in REST_PATHS.items() if path == target), None)
            route = method == "GET" and not body and headers.get("Accept") == "application/json"
        remaining = list(SCENARIOS[self.scenario][self.phase])
        for seen in self.seen:
            if seen in remaining:
                remaining.remove(seen)
        valid = (
            route
            and headers.get("Authorization") == "Bearer fixture-token"
            and headers.get("Cookie") is None
            and kind in remaining
            and (kind != "observed-last" or self.seen == ["observed-first"])
            and (kind != "workflow-run" or "all-signals" in self.seen)
            and (kind != "workflow-jobs" or "workflow-run" in self.seen)
        )
        self.seen.append(kind if valid else "unexpected")
        status = 200 if valid else 400
        response = representation(self.scenario, self.phase, kind) if valid else b"{}"
        quota = quota_headers(1 + sum(row["method"] == method for trace in self.traces for row in trace))
        if method == "GET":
            quota["X-RateLimit-Resource"] = "core"
        self.traces[self.phase].append({
            "method": method,
            "target": target,
            "kind": kind,
            "status": status,
            "requestSHA256": hashlib.sha256(body).hexdigest(),
            "responseSHA256": hashlib.sha256(response).hexdigest(),
            "bytes": len(response),
            "quota": quota,
        })
        return status, response, quota


class ReplayServer(ThreadingHTTPServer):
    def __init__(self):
        super().__init__(("127.0.0.1", 0), ReplayHandler)
        self.lock = Lock()
        self.script = None


class ReplayHandler(BaseHTTPRequestHandler):
    def do_GET(self):
        parts = self.path.split("/")
        try:
            with self.server.lock:
                script = self.server.script
                if len(parts) == 4 and parts[1:3] == ["replay", "reset"]:
                    scenario = parts[3]
                    if scenario not in SCENARIOS:
                        raise ValueError("unknown scheduler replay scenario")
                    self.server.script = ReplayScript(scenario)
                elif script is not None and len(parts) == 4 and parts[1:3] == ["replay", "phase"]:
                    script.advance(int(parts[3]))
                elif script is not None and self.path == "/replay/trace":
                    self.reply(200, encode(script.traces))
                    return
                elif script is not None and self.path == "/replay/finish":
                    script.verify_phase()
                    if script.phase + 1 != len(script.traces):
                        raise ValueError("scheduler replay ended before the final phase")
                elif script is not None:
                    status, response, quota = script.serve(self.command, self.path, self.headers, b"")
                    self.reply(status, response, quota)
                    return
                else:
                    self.reply(404)
                    return
            self.reply(204)
        except ValueError as error:
            self.reply(400, encode({"error": str(error)}))

    def do_POST(self):
        length = self.headers.get("Content-Length", "")
        if not length.isascii() or not length.isdecimal() or len(length) > 5 or int(length) > 16_384:
            self.reply(400)
            return
        body = self.rfile.read(int(length))
        with self.server.lock:
            script = self.server.script
            if script is None:
                self.reply(409)
                return
            status, response, quota = script.serve(self.command, self.path, self.headers, body)
        self.reply(status, response, quota)

    def reply(self, status, body=b"", headers=None):
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        for key, value in (headers or {}).items():
            self.send_header(key, value)
        self.end_headers()
        try:
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def log_message(self, *_):
        pass


def self_check():
    fixture = Path(__file__).with_name("rust_backend_scheduler_replay_traffic.json")
    pins = json.loads(fixture.read_text())
    rust_dashboard = (
        Path(__file__).resolve().parents[1] / "Packages/RustGitHubCore/src/dashboard/listing.graphql"
    ).read_text().rstrip()
    for name, body in REQUEST_BYTES.items():
        assert hashlib.sha256(body).hexdigest() == pins["requestSHA256"][name], name
        if name not in ("notifications", "all-signals"):
            value = json.loads(body)
            count = {"authored": "2", "observed-first": "3", "observed-last": "3", "dashboard": "8"}[name]
            assert value["query"] == rust_dashboard.replace("PAGE_SIZE", count)
    headers = {"Authorization": "Bearer fixture-token", "Content-Type": "application/json"}
    for scenario, phases in SCENARIOS.items():
        script = ReplayScript(scenario)
        for index, phase in enumerate(phases):
            if index:
                script.advance(index)
            for kind in phase:
                if kind in REST_PATHS:
                    status, response, _ = script.serve("GET", REST_PATHS[kind], {
                        "Authorization": "Bearer fixture-token", "Accept": "application/json",
                    }, b"")
                else:
                    status, response, _ = script.serve("POST", "/graphql", headers, REQUEST_BYTES[kind])
                assert status == 200 and response, (scenario, index, kind)
        script.verify_phase()
        calls = [row for trace in script.traces for row in trace]
        for resource in ("graphql", "core"):
            observed_quota = [int(row["quota"]["X-RateLimit-Used"]) for row in calls
                              if row["quota"]["X-RateLimit-Resource"] == resource]
            assert observed_quota == list(range(2, len(observed_quota) + 2))
        observed = [
            [(row["kind"], row["bytes"], row["responseSHA256"]) for row in trace]
            for trace in script.traces
        ]
        expected = [[tuple(row) for row in trace] for trace in pins["scenarios"][scenario]]
        assert observed == expected, scenario
    script = ReplayScript("authored")
    assert script.serve("POST", "/graphql", headers, REQUEST_BYTES["dashboard"])[0] == 400
    script = ReplayScript("observed")
    script.serve("POST", "/graphql", headers, REQUEST_BYTES["observed-first"])
    try:
        script.advance(1)
    except ValueError:
        pass
    else:
        raise AssertionError("an incomplete listing advanced the phase")
    print("Signed scheduler replay pins matched", ", ".join(SCENARIOS))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="verify the pinned traffic without starting a server")
    args = parser.parse_args()
    if args.check:
        self_check()
        sys.exit(0)
    with ReplayServer() as server:
        print(f"http://127.0.0.1:{server.server_port}", flush=True)
        server.serve_forever()
