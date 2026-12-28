"""Exact Swift viewer Conversation requests and synthetic signed responses."""

import hashlib
import json
import sys
from pathlib import Path

import rust_backend_large_reads_fixture as large_reads


ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "Packages/RustGitHubCore/tests/fixtures/viewer"
PREFIX = "/viewer-conversation/"


def fixture(name):
    return (FIXTURES / name).read_bytes()


def encode(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()


def pull_request(**fields):
    return {"data": {"repository": {"pullRequest": fields}}}


def page(nodes, next_cursor=None):
    return {
        "nodes": nodes,
        "pageInfo": {"hasNextPage": next_cursor is not None, "endCursor": next_cursor},
    }


ACTIVITY_FIRST = fixture("activity-first.response.json")
THREADS_FIRST = fixture("threads-first.response.json")
REVIEWERS_FIRST = fixture("reviewers.response.json")
LIFECYCLE_OPEN = fixture("lifecycle.response.json")
LIFECYCLE_CLOSED = LIFECYCLE_OPEN.replace(b'"state": "OPEN"', b'"state": "CLOSED"').replace(
    b'"viewerCanClose": true, "viewerCanReopen": false',
    b'"viewerCanClose": false, "viewerCanReopen": true',
)
ACTIVITY_NEXT = encode(pull_request(timelineItems=page([
    {"__typename": "ReopenedEvent", "id": "E2", "createdAt": "2026-10-10T00:00:01Z"},
    {"__typename": "ReadyForReviewEvent", "id": "E1", "createdAt": "2026-10-10T00:00:05Z"},
])))
THREADS_NEXT = encode(pull_request(reviewThreads=page([{
    "id": "PRRT_fixture_3", "path": "Docs/new.md", "originalLine": 31,
    "isResolved": True, "isOutdated": True, "comments": page([]),
}])))
INLINE_COMMENTS = json.loads(THREADS_FIRST)["data"]["repository"]["pullRequest"]["reviewThreads"]["nodes"][0]["comments"]
REVIEWERS_NEXT = encode({"data": {"repository": {"assignableUsers": page([
    {"id": "U4", "login": "tail", "url": "https://github.com/tail"},
])}}})
def partial(body, message):
    return encode({**json.loads(body), "errors": [{"message": message}]})


PARTIAL_ACTIVITY = partial(ACTIVITY_FIRST, "Synthetic timeline field denied")
PARTIAL_LIFECYCLE = partial(LIFECYCLE_CLOSED, "Synthetic lifecycle field denied")


def route(operation, request_name, response):
    return operation, fixture(f"{request_name}.request.json"), response


SUMMARY = route("summary", "summary-read", fixture("summary.response.json"))
# Writes check the pull request with a smaller query than the read.
PREFLIGHT = fixture("summary.request.json")
ACTIVITY = route("activity-first", "activity-first", ACTIVITY_FIRST)
LIFECYCLE = route("lifecycle-open", "lifecycle", LIFECYCLE_OPEN)
STANDARD = (
    SUMMARY,
    ACTIVITY,
    route("activity-next", "activity-next", ACTIVITY_NEXT),
    route("threads-first", "threads-first", THREADS_FIRST),
    route("threads-next", "threads-next", THREADS_NEXT),
    route("replies-first", "replies-first", encode({"data": {"node": {"comments": INLINE_COMMENTS}}})),
    route("replies-next", "replies-next", fixture("replies.response.json")),
    route("reviewers-blank", "reviewers-blank", REVIEWERS_FIRST),
    route("reviewers-first", "reviewers-first", REVIEWERS_FIRST),
    route("reviewers-next", "reviewers-next", REVIEWERS_NEXT),
    LIFECYCLE,
)
# The Rust app also reads these for the Conversation sidebar.
SIDEBAR = tuple(route(name, name, fixture(f"{name}.response.json")) for name in ("review-requests", "project-items"))
BY_REQUEST = {request: (operation, body) for operation, request, body in STANDARD + SIDEBAR}
AFTER_STANDARD = (
    ("lifecycle-closed", LIFECYCLE[1], LIFECYCLE_CLOSED),
    ("lifecycle-superseded", LIFECYCLE[1], LIFECYCLE_CLOSED),
    ("lifecycle-partial", LIFECYCLE[1], PARTIAL_LIFECYCLE),
    ("activity-partial", ACTIVITY[1], PARTIAL_ACTIVITY),
    ("activity-retired", ACTIVITY[1], ACTIVITY_FIRST),
    SUMMARY,
)


def configure(server):
    server.viewer_conversation_trace = []
    server.viewer_conversation_gate = None
    server.viewer_conversation_partial = None
    server.viewer_conversation_held = None
    server.viewer_conversation_lifecycle_reads = 0


def handles(target):
    return target.startswith(PREFIX)


def handles_post(request):
    if request in BY_REQUEST:
        return True
    if b"query PRReplies(" in request or b"query PRReviewers(" in request:
        return True
    return b"query PRViewer(" in request and any(part in request for part in (
        b"locked isArchived viewerCanUpdate", b"timelineItems(", b"reviewThreads(",
        b"id state isDraft isArchived viewerDidAuthor",
    ))


def get(handler, gate_type):
    server = handler.server
    action = handler.path.removeprefix(PREFIX)
    with server.lock:
        gate = server.viewer_conversation_gate
        if action == "trace":
            data = encode(server.viewer_conversation_trace)
        elif action in ("partial-activity", "partial-lifecycle"):
            server.viewer_conversation_partial = action.removeprefix("partial-")
        elif action in ("hold-activity", "hold-lifecycle"):
            server.viewer_conversation_held = action.removeprefix("hold-")
            server.viewer_conversation_gate = gate_type()

    if action == "trace":
        handler.reply(200, data)
    elif action in ("partial-activity", "partial-lifecycle", "hold-activity", "hold-lifecycle"):
        handler.reply(204)
    elif action == "arrived" and gate is not None:
        handler.reply(204 if gate.arrived.wait(10) else 408)
    elif action == "release" and gate is not None:
        gate.released.set()
        handler.reply(204 if gate.finished.wait(10) else 408)
    else:
        handler.reply(404)


def call(operation, request, body, status=200):
    return {
        "operation": operation, "method": "POST", "target": "/graphql", "status": status, "bytes": len(body),
        "requestSHA256": hashlib.sha256(request).hexdigest(),
        "responseSHA256": hashlib.sha256(body).hexdigest(),
    }


def post(handler, request):
    valid = (
        handler.headers.get("Authorization") == "Bearer fixture-token"
        and handler.headers.get("Accept") == "application/json"
        and handler.headers.get("Content-Type") == "application/json"
        and handler.headers.get("Cookie") is None
    )
    server = handler.server
    gate = None
    with server.lock:
        response = BY_REQUEST.get(request) if valid else None
        if response is None:
            operation, status, body = "unexpected-request", 400, b""
        else:
            operation, body = response
            status = 200
            if request == LIFECYCLE[1]:
                if server.viewer_conversation_lifecycle_reads:
                    operation, body = "lifecycle-closed", LIFECYCLE_CLOSED
                server.viewer_conversation_lifecycle_reads += 1
            selected = {
                ACTIVITY[1]: ("activity", "activity-retired", PARTIAL_ACTIVITY),
                LIFECYCLE[1]: ("lifecycle", "lifecycle-superseded", PARTIAL_LIFECYCLE),
            }.get(request)
            if selected is not None:
                resource, held_operation, partial_body = selected
                candidate = server.viewer_conversation_gate
                if server.viewer_conversation_partial == resource:
                    operation, body = f"{resource}-partial", partial_body
                    server.viewer_conversation_partial = None
                elif server.viewer_conversation_held == resource and not candidate.claimed:
                    candidate.claimed = True
                    gate = candidate
                    operation = held_operation
        body = large_reads.reply(server.large_reads, operation, body)
        entry = call(operation, request, body, status)
        server.viewer_conversation_trace.append(entry)
    print(json.dumps(entry), file=sys.stderr, flush=True)
    try:
        if gate is not None:
            gate.arrived.set()
            if not gate.released.wait(10):
                handler.reply(408, b"")
                return
        handler.reply(status, body, {"X-RateLimit-Resource": "graphql"})
    finally:
        if gate is not None:
            gate.finished.set()


if __name__ == "__main__":
    print(json.dumps([call(*case) for case in STANDARD + AFTER_STANDARD], indent=2))
