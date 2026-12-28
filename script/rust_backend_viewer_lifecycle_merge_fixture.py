"""Synthetic lifecycle and merge states for the signed viewer write corpus."""

import json

import rust_backend_viewer_conversation_fixture as conversation


FIXTURES = conversation.FIXTURES.parent / "viewer_writes"
LIFECYCLE_QUERY = conversation.fixture("lifecycle.request.json")
LIFECYCLE_BASE = conversation.fixture("lifecycle.response.json")
SUMMARY_QUERY, SUMMARY_BASE = conversation.PREFLIGHT, conversation.SUMMARY[2]
ACTIONS = (
    "lifecycle-ready", "lifecycle-draft", "lifecycle-close", "lifecycle-reopen",
    "merge", "enable-auto-merge", "disable-auto-merge",
)
ROUTES = {
    LIFECYCLE_QUERY: "lifecycle",
    SUMMARY_QUERY: "merge-summary",
    conversation.SUMMARY[1]: "merge-summary",
    **{(FIXTURES / f"{operation}.request.json").read_bytes().removesuffix(b"\n"): operation for operation in ACTIONS},
}
MODES = {"deny-action", "moved-head", "moved-base", "omit-auto-merge", "wrong-auto-method"}
CONTROLS = {"limit-policy", "restore-policy", "reset-merge-state"}


class PullRequest:
    def __init__(self):
        self.state = "OPEN"
        self.draft = True
        self.auto_merge = None
        self.restricted = False

    def control(self, action):
        if action == "limit-policy":
            self.restricted = True
        elif action == "restore-policy":
            self.restricted = False
        elif action == "reset-merge-state":
            self.state, self.draft, self.auto_merge = "OPEN", False, None
            self.restricted = False

    def respond(self, operation, mode):
        """Return status, bytes and application for one exact recognized request."""
        if operation in ("lifecycle", "merge-summary"):
            base = LIFECYCLE_BASE if operation == "lifecycle" else SUMMARY_BASE
            node = json.loads(base)["data"]["repository"]["pullRequest"]
            self.update_fields(node)
            if operation == "merge-summary":
                if mode == "moved-head":
                    node["headRefOid"] = "moved-fixture-head"
                elif mode == "moved-base":
                    node["baseRefName"] = "release"
            return 200, conversation.encode(conversation.pull_request(**node)), False
        if mode == "deny-action":
            return 403, b'{"message":"Forbidden"}', False
        if mode == "lose-unapplied":
            return 0, b"", False
        self.apply(operation)
        if mode == "lose-applied":
            return 0, b"", True
        if operation.startswith("lifecycle-"):
            node = json.loads(LIFECYCLE_BASE)["data"]["repository"]["pullRequest"]
            self.update_fields(node)
        else:
            node = {"id": "PR_fixture", "state": self.state}
            if mode != "omit-auto-merge":
                node["autoMergeRequest"] = self.auto_merge_request()
                if mode == "wrong-auto-method":
                    node["autoMergeRequest"] = {"mergeMethod": "SQUASH"}
        return 200, conversation.encode({"data": {"action": {"pullRequest": node}}}), True

    def auto_merge_request(self):
        return {"mergeMethod": self.auto_merge} if self.auto_merge is not None else None

    def update_fields(self, node):
        node.update(
            state=self.state, isDraft=self.draft, isArchived=False,
            viewerCanClose=self.state == "OPEN" and not self.restricted,
            viewerCanReopen=self.state == "CLOSED" and not self.restricted,
            autoMergeRequest=self.auto_merge_request(),
        )
        node["repository"]["viewerPermission"] = "READ" if self.restricted else "MAINTAIN"
        if "viewerCanEnableAutoMerge" in node:
            node["viewerCanEnableAutoMerge"] = not self.restricted
            node["viewerCanDisableAutoMerge"] = not self.restricted

    def apply(self, operation):
        if operation in ("lifecycle-ready", "lifecycle-draft"):
            self.draft = operation == "lifecycle-draft"
        elif operation in ("lifecycle-close", "lifecycle-reopen"):
            self.state = "CLOSED" if operation == "lifecycle-close" else "OPEN"
        elif operation == "enable-auto-merge":
            self.auto_merge = "MERGE"
        elif operation == "disable-auto-merge":
            self.auto_merge = None
        elif operation == "merge":
            self.state = "MERGED"
            self.auto_merge = None
