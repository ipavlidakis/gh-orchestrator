"""Exact file-viewed and comment mutation traffic for the signed viewer fixture."""

import json
import socket
import sys

import rust_backend_viewer_conversation_fixture as conversation
import rust_backend_viewer_fresh_reads_fixture as fresh
import rust_backend_viewer_lifecycle_merge_fixture as lifecycle_merge
import rust_backend_viewer_metadata_conversation_fixture as detail
import rust_backend_viewer_comment_review_fixture as posting
import rust_backend_viewer_sidebar_fixture as sidebar
from rust_backend_viewer_fixture import REVISION_FIELDS


PREFIX = "/viewer-writes/"
FIXTURES = conversation.FIXTURES.parent / "viewer_writes"
REVISION = conversation.fixture("revision.request.json")

def write_request(name):
    return (FIXTURES / name).read_bytes().removesuffix(b"\n")


MARK = write_request("mark.request.json").replace('Sources\\/quoted \\"é\\".swift'.encode(), b"File2.swift")
UNMARK = write_request("unmark.request.json").replace('Sources\\/quoted \\"é\\".swift'.encode(), b"File2.swift")
ISSUE_EDIT = write_request("issue-edit.request.json")
REVIEW_EDIT = write_request("review-edit.request.json")
DRAFT = json.loads(ISSUE_EDIT)["variables"]["body"]
SUMMARY = conversation.SUMMARY[1]
SUMMARY_BODY = conversation.SUMMARY[2].replace(b'"PR_fixture"', b'"fixture-pr"')
ACK = conversation.encode({"data": {"action": {"pullRequest": REVISION_FIELDS}}})

REQUEST_ID = "C0DE:1A2B:3C4D5E:6F7A8B:65A1B2C3"


def viewed_denial(message="Resource not accessible by integration", **flags):
    # GitHub's observed 200 response, with a synthetic organization name.
    return conversation.encode({"data": {"action": None}, "errors": [{
        "type": "FORBIDDEN", "path": ["action"], "locations": [{"line": 2, "column": 3}],
        "extensions": {"saml_failure": False, "ip_allow_list_failure": False, **flags}, "message": message,
    }]})


VIEWED_DENIALS = {
    "deny-viewed-oauth": viewed_denial(
        "Although you appear to have the correct authorization credentials, the `fixture` organization has enabled "
        "OAuth App access restrictions, meaning that data access to third-parties is limited. For more information "
        "on these restrictions, including how to enable this app, visit "
        "https://docs.github.com/articles/restricting-access-to-your-organization-s-data/"
    ),
    "deny-viewed-saml": viewed_denial(saml_failure=True),
    "deny-viewed-ip": viewed_denial(ip_allow_list_failure=True),
    "deny-viewed": viewed_denial(),
}

ROUTES = {
    REVISION: "revision",
    MARK: "mark",
    UNMARK: "unmark",
    fresh.ISSUE: "issue",
    fresh.REVIEW: "review",
    ISSUE_EDIT: "issue-edit",
    REVIEW_EDIT: "review-edit",
    fresh.CATALOG_FIRST: "file-first",
    fresh.CATALOG_NEXT: "file-next",
    SUMMARY: "summary",
}
HOLDS = {"hold-preflight": "revision", "hold-post": "mark", "hold-merge": "merge", "hold-resolution": "resolve-thread",
         "hold-review": "submit-review-comment"}
COMMANDS = {"wrong-revision", "lose-applied", "lose-unapplied", "deny-edit", "reset-comments"} | VIEWED_DENIALS.keys() | lifecycle_merge.MODES | detail.MODES | posting.MODES | sidebar.MODES


def configure(server):
    server.viewer_writes_trace = []
    server.viewer_writes_control = None
    server.viewer_writes_hold = None
    server.viewer_writes_viewed = False
    server.viewer_writes_edited = set()
    server.viewer_lifecycle_merge = None
    server.viewer_detail_write = None
    server.viewer_posting = None


def control(handler, gate_type):
    if not handler.path.startswith(PREFIX):
        return False
    server = handler.server
    action = handler.path.removeprefix(PREFIX)
    with server.lock:
        held = server.viewer_writes_hold
        gate = held[1] if held else None
        if action == "trace":
            data = conversation.encode(server.viewer_writes_trace)
        elif action == "enable-lifecycle-merge":
            server.viewer_lifecycle_merge = lifecycle_merge.PullRequest()
        elif action in lifecycle_merge.CONTROLS and server.viewer_lifecycle_merge is not None:
            server.viewer_lifecycle_merge.control(action)
        elif action == "enable-metadata":
            server.viewer_detail_write = detail.Metadata()
        elif action == "enable-conversation":
            server.viewer_detail_write = detail.Conversation()
        elif action == "enable-sidebar":
            server.viewer_detail_write = sidebar.Sidebar()
        elif action in posting.ACTIVATIONS:
            server.viewer_posting = posting.Posting()
            server.viewer_writes_control = None
        elif action in detail.CONTROLS and isinstance(server.viewer_detail_write, detail.Metadata):
            server.viewer_detail_write.control(action)
        elif action == "reset-comments":
            server.viewer_writes_edited.clear()
        elif action in COMMANDS:
            server.viewer_writes_control = action
        elif action in HOLDS:
            server.viewer_writes_hold = (HOLDS[action], gate_type())
    if action == "trace":
        handler.reply(200, data)
    elif action in COMMANDS | HOLDS.keys() | lifecycle_merge.CONTROLS | detail.CONTROLS | detail.ACTIVATIONS | posting.ACTIVATIONS | {"enable-lifecycle-merge", "enable-sidebar"}:
        handler.reply(204)
    elif action == "arrived" and gate is not None:
        handler.reply(204 if gate.arrived.wait(10) else 408)
    elif action == "release" and gate is not None:
        gate.released.set()
        handler.reply(204 if gate.finished.wait(10) else 408)
    else:
        handler.reply(404)
    return True


def respond(handler, request):
    if handler.path != "/graphql":
        return False
    lifecycle = handler.server.viewer_lifecycle_merge
    policy_route = lifecycle_merge.ROUTES.get(request) if lifecycle is not None else None
    detail_fixture = handler.server.viewer_detail_write
    detail_route, token = detail_fixture.route(request) if detail_fixture is not None else (None, None)
    posting_fixture = handler.server.viewer_posting
    posting_route, review_token = posting_fixture.route(request) if posting_fixture is not None else (None, None)
    route = posting_route or detail_route or policy_route or ROUTES.get(request)
    # The dashboard is still issued by the shared dashboard fixture. Any other
    # viewer operation gets a visible rejection in this fixture's own trace.
    if route is None and not any(marker in request for marker in (b"query PRViewer(", b"PREditableComment(", b'"mutation ')):
        return False
    valid = (
        handler.headers.get("Authorization") == "Bearer fixture-token"
        and handler.headers.get("Accept") == "application/json"
        and handler.headers.get("Content-Type") == "application/json"
        and handler.headers.get("Cookie") is None
    )
    server = handler.server
    gate = None
    with server.lock:
        mode = server.viewer_writes_control
        operation = route if valid and route else "unexpected-request"
        status, body, applied = 200, b"", False
        if operation == "unexpected-request":
            status = 400
        elif posting_route is not None:
            token = review_token
            status, body, applied = posting_fixture.respond(posting_route, mode, token)
            if posting_route in posting.POSTS + posting.REVIEWS or mode in posting.READ_MODES.get(posting_route, ()):
                server.viewer_writes_control = None
        elif detail_route is not None:
            status, body, applied = detail_fixture.respond(detail_route, mode, token)
            if detail_route in detail.DIRECT + detail.DELETES + detail.METADATA or (detail_route in detail.PERMISSIONS and mode == "deny-delete") or detail_route.startswith("write-") or mode in sidebar.MODES:
                server.viewer_writes_control = None
        elif policy_route is not None:
            status, body, applied = lifecycle.respond(policy_route, mode)
            if policy_route == "merge-summary" and mode in ("moved-head", "moved-base"):
                operation = "merge-summary-" + mode
                server.viewer_writes_control = None
            elif policy_route in lifecycle_merge.ACTIONS:
                server.viewer_writes_control = None
        elif route == "revision":
            fields = REVISION_FIELDS
            if mode == "wrong-revision":
                fields = {**fields, "baseRefOid": "moved-fixture-base"}
                operation = "revision-moved"
                server.viewer_writes_control = None
            body = conversation.encode(conversation.pull_request(**fields))
        elif route in ("mark", "unmark") and mode in VIEWED_DENIALS:
            body = VIEWED_DENIALS[mode]
            server.viewer_writes_control = None
        elif route in ("mark", "unmark"):
            server.viewer_writes_viewed = route == "mark"
            body, applied = ACK, True
        elif route in ("issue", "review"):
            body = conversation.encode({"data": {"node": comment(route, route in server.viewer_writes_edited)}})
        elif route in ("issue-edit", "review-edit"):
            kind = route.removesuffix("-edit")
            server.viewer_writes_control = None
            if mode == "deny-edit":
                status, body = 403, b'{"message":"Forbidden"}'
            else:
                applied = mode != "lose-unapplied"
                if applied:
                    server.viewer_writes_edited.add(kind)
                if mode in ("lose-applied", "lose-unapplied"):
                    status = 0
                else:
                    body = conversation.encode({"data": {"action": {"comment": comment(kind, True)}}})
        elif route == "summary":
            body = SUMMARY_BODY
        elif route == "file-first":
            body = fresh.FIRST
        elif route == "file-next":
            body = fresh.VIEWED if server.viewer_writes_viewed else fresh.SECOND
        held = server.viewer_writes_hold
        if held is not None and route == held[0] and not held[1].claimed:
            gate = held[1]
            gate.claimed = True
            operation += "-held"
        entry = {**conversation.call(operation, request, body, status), "applied": applied}
        if token is not None:
            entry["mutationID"] = token
        server.viewer_writes_trace.append(entry)
    print(json.dumps(entry), file=sys.stderr, flush=True)
    try:
        if gate is not None:
            gate.arrived.set()
            if not gate.released.wait(10):
                handler.reply(408, b"")
                return True
        if status == 0:
            # Lose the connection before sending any HTTP status or headers.
            handler.close_connection = True
            handler.connection.shutdown(socket.SHUT_WR)
        else:
            handler.reply(status, body, {"X-RateLimit-Resource": "graphql", "X-GitHub-Request-Id": REQUEST_ID})
    finally:
        if gate is not None:
            gate.finished.set()
    return True


def comment(kind, edited):
    source = fresh.ISSUE_BODY if kind == "issue" else fresh.REVIEW_BODY
    node = json.loads(source)["data"]["node"]
    node["pullRequest"] = {"id": "fixture-pr"}
    node["viewerCanUpdate"] = True
    if edited:
        node.update(body=DRAFT, bodyHTML="<p>Edited Markdown</p>", lastEditedAt="2026-10-10T00:00:09.250Z")
    return node
