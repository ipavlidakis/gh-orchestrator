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
