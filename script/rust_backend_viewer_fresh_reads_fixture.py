"""Exact Swift file-viewed and comment reads for the private signed viewer fixture."""

import json
import sys

from rust_backend_viewer_conversation_fixture import call, encode, fixture
from rust_backend_viewer_fixture import catalog


PREFIX = "/viewer-fresh/"
CURSOR = 'a/b"é\\\t'
CATALOG_FIRST = fixture("catalog-first.request.json")
CATALOG_NEXT = fixture("catalog-opaque-cursor.request.json")
ISSUE = fixture("comment-issue.request.json")
REVIEW = fixture("comment-review.request.json")
ISSUE_BODY = fixture("editable-comment.response.json")


def file_page(number, after=None, viewed=False, base=None):
    value = catalog(2, [number], after)
    fields = value["data"]["repository"]["pullRequest"]
    if viewed:
        fields["files"]["nodes"][0]["viewerViewedState"] = "VIEWED"
    if base is not None:
        fields["baseRefOid"] = base
    return encode(value)


def comment_body(**change):
    node = json.loads(ISSUE_BODY)["data"]["node"]
    return encode({"data": {"node": {**node, **change}}})


FIRST = file_page(1, after=CURSOR)
SECOND = file_page(2)
VIEWED = file_page(2, viewed=True)
BAD_BASE = file_page(2, viewed=True, base="moved-fixture-base")
REVIEW_BODY = comment_body(
    id="PRRC_fixture_2", body="Inline review draft", viewerDidAuthor=True,
    viewerCanUpdate=True, pullRequestReview={"id": "PRR_fixture"},
)
WRONG_KIND = comment_body(__typename="PullRequestReviewComment")
WRONG_PARENT = comment_body(pullRequest={"id": "other-pr"})
NEW_ISSUE = comment_body(body="Fresh issue body", lastEditedAt="2026-10-10T00:00:06Z")

ROUTES = {
    CATALOG_FIRST: ("catalog-first", FIRST),
    CATALOG_NEXT: ("file-viewed", VIEWED),
    ISSUE: ("issue", ISSUE_BODY),
    REVIEW: ("review", REVIEW_BODY),
}
OVERRIDES = {
    "wrong-base": (CATALOG_NEXT, "file-wrong-base", BAD_BASE),
    "unviewed": (CATALOG_NEXT, "file-unviewed", SECOND),
    "wrong-kind": (ISSUE, "issue-wrong-kind", WRONG_KIND),
    "wrong-parent": (ISSUE, "issue-wrong-parent", WRONG_PARENT),
    "new-issue": (ISSUE, "issue-current", NEW_ISSUE),
}
HOLDS = {
    "hold-file": (CATALOG_NEXT, "file-held"),
    "hold-issue": (ISSUE, "issue-held"),
    "hold-review": (REVIEW, "review-retired"),
}

EXPECTED = (
    ("catalog-first", CATALOG_FIRST, FIRST),
    ("catalog-next", CATALOG_NEXT, SECOND),
    ("file-viewed", CATALOG_NEXT, VIEWED),
    ("file-wrong-base", CATALOG_NEXT, BAD_BASE),
    ("file-held", CATALOG_NEXT, VIEWED),
    ("file-first-page", CATALOG_FIRST, FIRST),
    ("file-unviewed", CATALOG_NEXT, SECOND),
    ("issue", ISSUE, ISSUE_BODY),
    ("review", REVIEW, REVIEW_BODY),
    ("issue-wrong-kind", ISSUE, WRONG_KIND),
    ("issue-wrong-parent", ISSUE, WRONG_PARENT),
    ("issue-held", ISSUE, ISSUE_BODY),
    ("review", REVIEW, REVIEW_BODY),
    ("issue-current", ISSUE, NEW_ISSUE),
    ("review-retired", REVIEW, REVIEW_BODY),
    ("review", REVIEW, REVIEW_BODY),
)


def configure(server):
    server.viewer_fresh_enabled = False
    server.viewer_fresh_trace = []
    server.viewer_fresh_catalog_pages = set()
    server.viewer_fresh_override = None
    server.viewer_fresh_held = None


def handles(target):
    return target.startswith(PREFIX)


def handles_post(handler, request):
    with handler.server.lock:
        enabled = handler.server.viewer_fresh_enabled
    return enabled and (
        request in ROUTES
        or b"query PREditableComment(" in request
        or (b"query PRViewer(" in request and b"viewerViewedState" in request)
    )


def get(handler, gate_type):
    server = handler.server
    action = handler.path.removeprefix(PREFIX)
    with server.lock:
        held = server.viewer_fresh_held
        gate = held[2] if held else None
        if action == "trace":
            data = encode(server.viewer_fresh_trace)
        elif action == "enable":
            server.viewer_fresh_enabled = True
        elif action in OVERRIDES:
            server.viewer_fresh_override = OVERRIDES[action]
        elif action in HOLDS:
            server.viewer_fresh_held = (*HOLDS[action], gate_type())

    if action == "trace":
        handler.reply(200, data)
    elif action == "enable" or action in OVERRIDES or action in HOLDS:
        handler.reply(204)
    elif action == "arrived" and gate is not None:
        handler.reply(204 if gate.arrived.wait(10) else 408)
    elif action == "release" and gate is not None:
        gate.released.set()
        handler.reply(204 if gate.finished.wait(10) else 408)
    else:
        handler.reply(404)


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
        outcome = ROUTES.get(request) if valid and server.viewer_fresh_enabled else None
        if outcome is None:
            operation, status, body = "unexpected-request", 400, b""
        else:
            operation, body = outcome
            status = 200
            if CATALOG_FIRST == request and request in server.viewer_fresh_catalog_pages:
                operation = "file-first-page"
            if CATALOG_NEXT == request and request not in server.viewer_fresh_catalog_pages:
                operation, body = "catalog-next", SECOND
            if request in (CATALOG_FIRST, CATALOG_NEXT):
                server.viewer_fresh_catalog_pages.add(request)

            override = server.viewer_fresh_override
            held = server.viewer_fresh_held
            if override is not None and request == override[0]:
                _, operation, body = override
                server.viewer_fresh_override = None
            elif held is not None and request == held[0] and not held[2].claimed:
                _, operation, gate = held
                gate.claimed = True
        entry = call(operation, request, body, status)
        server.viewer_fresh_trace.append(entry)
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
    print(json.dumps([call(*case) for case in EXPECTED], indent=2))
