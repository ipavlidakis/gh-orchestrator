"""Signed posting and explicit readback using the checked-in request bytes."""

import json
from datetime import datetime, timedelta, timezone
from uuid import UUID

import rust_backend_viewer_conversation_fixture as conversation
from rust_backend_viewer_fixture import REVISION_FIELDS
from rust_backend_viewer_metadata_conversation_fixture import DELETE_UUID as FIXTURE_UUID, request


ACTIVATIONS = {"enable-posting", "enable-lines", "enable-formal-review"}
MODES = {"deny-posting", "multiple-comments", "multiple-reviews", "missing-annotation", "review-closed", "review-owned", "wrong-review-echo"}
POSTS = ("add-comment", "reply-comment", "line-comment-single", "line-comment-range", "line-comment-cross-side")
REVIEWS = ("submit-review-approve", "submit-review-comment", "submit-review-request-changes")
READS = ("recent-comments", "recent-replies", "recent-line-comment-threads", "review-preflight", "confirm-review", "confirm-review-annotations")
ORIGINAL_HEAD = b"a" * 40
ORIGINAL_PATH = 'Sources\\/quoted \\"é\\".swift'.encode()
DRAFT = json.loads(request("add-comment"))["variables"]["body"]
STATES = {"APPROVE": "APPROVED", "COMMENT": "COMMENTED", "REQUEST_CHANGES": "CHANGES_REQUESTED"}


def signed_request(operation):
    return (request(operation).replace(ORIGINAL_HEAD, b"fixture-head").replace(ORIGINAL_PATH, b"File2.swift")
            .replace(b'"PR_fixture"', b'"fixture-pr"'))


POSTING_ROUTES = {
    **{signed_request(operation): operation for operation in POSTS + READS},
    conversation.SUMMARY[1]: "posting-summary",
    conversation.fixture("threads-first.request.json"): "posting-threads",
}
REVIEW_ROUTES = {operation: signed_request(operation).split(FIXTURE_UUID) for operation in REVIEWS}
READ_MODES = {
    "recent-comments": {"multiple-comments"},
    "recent-replies": {"multiple-comments"},
    "recent-line-comment-threads": {"multiple-comments"},
    "review-preflight": {"review-closed", "review-owned"},
    "confirm-review": {"multiple-reviews"},
    "confirm-review-annotations": {"missing-annotation"},
}


def pull_request(**fields):
    return conversation.encode(conversation.pull_request(**fields))


def data(**fields):
    return conversation.encode({"data": fields})


def comment(identity, *, body=DRAFT, time="2026-10-10T00:00:09.250Z", own=True, review=None):
    node = {
        "id": identity, "body": body, "bodyHTML": "<p>Saved draft</p>", "createdAt": time,
        "url": "https://github.com/fixture/project/pull/1#discussion_" + identity,
        "author": {"login": "fixture-user"}, "viewerDidAuthor": own, "viewerCanUpdate": own,
    }
    if review is not None:
        node["pullRequestReview"] = {"id": review}
    return node


def recent_comments(observed, mode):
    nodes = observed + [
        comment("other-author", own=False),
        comment("too-old", time="2026-10-10T00:00:09.000Z"),
        comment("normalization-only", body=DRAFT.replace("e\u0301", "é")),
        comment("known-é"),
    ]
    if observed and mode == "multiple-comments":
        nodes.append({**observed[-1], "id": "second-match"})
    return nodes


def review_node(identity, inputs):
    now = datetime.now(timezone.utc) + timedelta(seconds=2)
    date = now.isoformat(timespec="milliseconds").replace("+00:00", "Z")
    return {
        "__typename": "PullRequestReview", "id": identity, "state": STATES[inputs["event"]],
        "body": inputs.get("body", "").strip(" \t\r\n\u200b").replace("e\u0301", "é"),
        "bodyHTML": "<p>Submitted review</p>", "createdAt": date, "submittedAt": date,
        "url": "https://github.com/fixture/project/pull/1#pullrequestreview-" + identity,
        "author": {"login": "fixture-user"}, "viewerDidAuthor": True,
        "reviewedCommit": {"oid": inputs["commitOID"]}, "comments": {"totalCount": len(inputs.get("threads", []))},
    }


class Posting:
    def __init__(self):
        self.comments = []
        self.replies = []
        self.lines = []
        self.reviews = []
        self.tokens = set()

    @staticmethod
    def route(body):
        operation = POSTING_ROUTES.get(body)
        if operation is not None:
            return operation, None
        for operation, (prefix, suffix) in REVIEW_ROUTES.items():
            if len(body) != len(prefix) + 36 + len(suffix) or not body.startswith(prefix) or not body.endswith(suffix):
                continue
            try:
                token = body[len(prefix):len(prefix) + 36].decode("ascii")
                if str(UUID(token)).upper() == token:
                    return operation, token
            except (UnicodeDecodeError, ValueError):
                continue
        return None, None

    def respond(self, operation, mode, token):
        if operation == "posting-summary":
            body = conversation.SUMMARY[2].replace(b'"PR_fixture"', b'"fixture-pr"')
            return 200, body, False
        if operation == "posting-threads":
            return 200, conversation.THREADS_FIRST, False
        if operation == "recent-comments":
            return 200, pull_request(comments={"nodes": recent_comments(self.comments, mode)}), False
        if operation == "recent-replies":
            return 200, data(node={"comments": {"nodes": recent_comments(self.replies, mode)}}), False
        if operation == "recent-line-comment-threads":
            nodes = self.lines
            if nodes and mode == "multiple-comments":
                duplicate = {**nodes[-1], "id": "other-thread"}
                duplicate["comments"] = {"nodes": [{**nodes[-1]["comments"]["nodes"][0], "id": "another-line"}],
                                         "pageInfo": {"hasNextPage": False, "endCursor": None}}
                nodes = nodes + [duplicate]
            return 200, pull_request(reviewThreads={"nodes": nodes, "pageInfo": {"hasNextPage": False, "endCursor": None}}), False
        if operation == "review-preflight":
            return 200, pull_request(
                **REVISION_FIELDS, state="CLOSED" if mode == "review-closed" else "OPEN", isArchived=False,
                locked=False, viewerDidAuthor=mode == "review-owned", repository={"viewerPermission": "WRITE"},
                reviews={"nodes": [{"id": review["id"]} for review, _ in self.reviews]},
            ), False
        if operation == "confirm-review":
            nodes = [review for review, _ in self.reviews]
            if nodes and mode == "multiple-reviews":
                nodes.append({**nodes[-1], "id": "another-review"})
            return 200, pull_request(id=REVISION_FIELDS["id"], reviews={"nodes": nodes}), False
        if operation == "confirm-review-annotations":
            nodes = [
                {"path": thread["path"], "originalLine": thread["line"], "diffSide": thread["side"],
                 "originalStartLine": thread.get("startLine"), "startDiffSide": thread.get("startSide"),
                 "comments": {"nodes": [{"body": thread["body"], "pullRequestReview": {"id": review["id"]}}]}}
                for review, threads in self.reviews for thread in reversed(threads)
            ]
            if mode == "missing-annotation":
                nodes.pop()
            return 200, pull_request(reviewThreads={"nodes": nodes}), False
        if mode == "deny-posting":
            return 403, b'{"message":"Forbidden"}', False
        if mode == "lose-unapplied":
            return 0, b"", False
        if operation == "add-comment":
            node = comment(f"new-issue-{len(self.comments) + 1}")
            self.comments.append(node)
            response = data(addComment={"commentEdge": {"node": node}})
        elif operation == "reply-comment":
            node = comment(f"new-reply-{len(self.replies) + 1}", review="origin-review")
            self.replies.append(node)
            response = data(addPullRequestReviewThreadReply={"comment": node})
        elif operation.startswith("line-comment-"):
            thread = json.loads(signed_request(operation))["variables"]["input"]["threads"][0]
            node = comment(f"new-line-{len(self.lines) + 1}", review="line-review")
            self.lines.append({
                "id": f"thread-{node['id']}", "path": thread["path"], "line": thread["line"], "diffSide": thread["side"],
                "startLine": thread.get("startLine"), "startDiffSide": thread.get("startSide"), "isResolved": False,
                "isOutdated": False, "viewerCanReply": True,
                "comments": {"nodes": [node], "pageInfo": {"hasNextPage": False, "endCursor": None}},
            })
            response = data(addPullRequestReview={"pullRequestReview": {"state": "COMMENTED", "comments": {"nodes": [node]}}})
        else:
            if token in self.tokens:
                return 409, b'{"message":"Repeated mutation UUID"}', False
            self.tokens.add(token)
            inputs = json.loads(signed_request(operation))["variables"]["input"]
            node = review_node(f"new-review-{len(self.reviews) + 1}", inputs)
            self.reviews.append((node, inputs.get("threads", [])))
            response = data(addPullRequestReview={
                "clientMutationId": "wrong-echo" if mode == "wrong-review-echo" else token, "pullRequestReview": node,
            })
        return (0, b"", True) if mode == "lose-applied" else (200, response, True)
