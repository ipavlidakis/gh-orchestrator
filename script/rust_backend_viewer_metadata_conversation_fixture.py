"""Synthetic PR metadata and issued conversation states for signed viewer writes."""

import json
from uuid import UUID

import rust_backend_viewer_conversation_fixture as conversation


FIXTURES = conversation.FIXTURES.parent / "viewer_writes"
DELETE_UUID = b"70D2A0DD-8BCD-4F9B-8F39-AABBCCDDEEFF"
METADATA = ("description-task", "update-text", "request-reviewers")
DIRECT = ("resolve-thread", "unresolve-thread", "add-reaction", "remove-reaction")
PERMISSIONS = ("delete-permission-issue", "delete-permission-review")
DELETES = ("delete-issue", "delete-review")
MODES = {"deny-delete", "wrong-delete-echo", "wrong-reaction-node", "wrong-reviewers-node"}
CONTROLS = {"limit-metadata", "restore-metadata", "reset-text", "reset-reviewers"}
ACTIVATIONS = {"enable-metadata", "enable-conversation"}


def request(operation):
    return (FIXTURES / f"{operation}.request.json").read_bytes().removesuffix(b"\n")


METADATA_ROUTES = {
    conversation.SUMMARY[1]: "metadata-summary",
    conversation.PREFLIGHT: "metadata-summary",
    **{request(operation): operation for operation in METADATA},
}
CONVERSATION_ROUTES = {
    conversation.SUMMARY[1]: "conversation-summary",
    conversation.ACTIVITY[1]: "conversation-activity",
    conversation.fixture("threads-first.request.json"): "conversation-threads",
    **{request(operation): operation for operation in DIRECT + PERMISSIONS},
}
DELETE_ROUTES = {operation: request(operation).split(DELETE_UUID) for operation in DELETES}
DESCRIPTION = json.loads(request("description-task"))["variables"]["body"]
NEW_TEXT = json.loads(request("update-text"))["variables"]
HTML = "<p>Saved by GitHub</p>"


class Metadata:
    def __init__(self):
        self.summary = json.loads(conversation.SUMMARY[2])["data"]["repository"]["pullRequest"]
        self.summary.update(body=DESCRIPTION.replace("[x]", "[ ]", 1), bodyHTML=HTML)

    def control(self, action):
        if action in ("limit-metadata", "restore-metadata"):
            self.summary["viewerCanUpdate"] = action == "restore-metadata"
            self.summary["repository"]["viewerPermission"] = "MAINTAIN" if action == "restore-metadata" else "READ"
        elif action == "reset-text":
            original = json.loads(conversation.SUMMARY[2])["data"]["repository"]["pullRequest"]
            self.summary.update(title=original["title"], body=DESCRIPTION, bodyHTML=HTML)
        elif action == "reset-reviewers":
            original = json.loads(conversation.SUMMARY[2])["data"]["repository"]["pullRequest"]
            self.summary["reviewRequests"] = original["reviewRequests"]

    @staticmethod
    def route(body):
        return METADATA_ROUTES.get(body), None

    def respond(self, operation, mode, _):
        if operation == "metadata-summary":
            return 200, conversation.encode(conversation.pull_request(**self.summary)), False
        if mode == "lose-unapplied":
            return 0, b"", False
        if operation == "request-reviewers":
            envelope = json.loads((FIXTURES / "request-reviewers.response.json").read_bytes())
            node = envelope["data"]["requestReviews"]["pullRequest"]
            self.summary["reviewRequests"] = node["reviewRequests"]
            if mode == "wrong-reviewers-node":
                node["id"] = "other-pr"
        else:
            body = DESCRIPTION if operation == "description-task" else NEW_TEXT["body"]
            self.summary.update(body=body, bodyHTML=HTML)
            node = {"id": self.summary["id"], "body": body, "bodyHTML": HTML}
            if operation == "update-text":
                node["title"] = self.summary["title"] = NEW_TEXT["title"]
            envelope = {"data": {"updatePullRequest": {"pullRequest": node}}}
        return (0, b"", True) if mode == "lose-applied" else (200, conversation.encode(envelope), True)


class Conversation:
    def __init__(self):
        self.resolved = False
        self.deleted = set()
        self.tokens = set()

    @staticmethod
    def route(body):
        operation = CONVERSATION_ROUTES.get(body)
        if operation is not None:
            return operation, None
        for operation, (prefix, suffix) in DELETE_ROUTES.items():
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
        if operation == "conversation-summary":
            return 200, conversation.SUMMARY[2], False
        if operation == "conversation-activity":
            return 200, conversation.ACTIVITY[2], False
        if operation == "conversation-threads":
            node = json.loads(conversation.THREADS_FIRST)["data"]["repository"]["pullRequest"]
            thread = node["reviewThreads"]["nodes"][0]
            thread.update(isResolved=self.resolved, viewerCanResolve=not self.resolved, viewerCanUnresolve=self.resolved)
            thread["comments"]["nodes"][0]["id"] = "RC1"
            return 200, conversation.encode(conversation.pull_request(**node)), False
        if operation in PERMISSIONS:
            review = operation.endswith("-review")
            identity = "RC1" if review else "C1"
            allowed = mode != "deny-delete" and identity not in self.deleted
            node = {
                "id": identity, "__typename": "PullRequestReviewComment" if review else "IssueComment",
                "viewerDidAuthor": allowed, "viewerCanDelete": allowed,
            }
            return 200, conversation.encode({"data": {"node": node}}), False
        if operation in DELETES:
            if token in self.tokens:
                return 409, b'{"message":"Repeated mutation UUID"}', False
            self.tokens.add(token)
            self.deleted.add("RC1" if operation.endswith("-review") else "C1")
            action = {"clientMutationId": "other-token" if mode == "wrong-delete-echo" else token}
        elif operation in ("resolve-thread", "unresolve-thread"):
            self.resolved = operation == "resolve-thread"
            action = {"thread": {
                "id": "PRRT_fixture_1", "isResolved": self.resolved,
                "viewerCanResolve": not self.resolved, "viewerCanUnresolve": self.resolved,
            }}
        else:
            added = operation == "add-reaction"
            identity = "R1" if added else "PR_fixture"
            group = {"content": "HEART" if added else "EYES", "viewerHasReacted": added, "reactors": {"totalCount": 7 if added else 2}}
            action = {"subject": {
                "id": "wrong-subject" if mode == "wrong-reaction-node" else identity,
                "viewerCanReact": True, "reactionGroups": [group],
            }}
        return (0, b"", True) if mode == "lose-applied" else (200, conversation.encode({"data": {"action": action}}), True)
