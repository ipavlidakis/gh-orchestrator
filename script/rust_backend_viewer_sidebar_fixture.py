"""Synthetic assignees, labels, milestone, reviewers and projects for signed viewer reads and writes."""

import json

import rust_backend_viewer_conversation_fixture as conversation


MODES = {"no-project-scope"}
LABELS = {name: {"id": name, "name": name.lower(), "color": "d73a4a", "description": None} for name in ("L1", "L2")}
USERS = {name: {"__typename": "User", "id": name, "login": name.lower()} for name in ("U1", "U2")}
MILESTONE = {"id": "M2", "number": 5, "title": "Later", "url": "https://github.com/fixture/project/milestone/5",
             "dueOn": None, "progressPercentage": 0}
PROJECT = {"id": "P9", "title": "New", "url": "https://github.com/users/fixture/projects/9", "closed": False,
           "viewerCanUpdate": True, "field": {}}
TEAM = {"id": "T1", "name": "Core", "slug": "core", "avatarUrl": None, "url": None}
NO_SCOPE = conversation.encode({"errors": [{"type": "INSUFFICIENT_SCOPES", "message": "Synthetic missing scope"}]})


def fixture(name):
    return json.loads(conversation.fixture(f"{name}.response.json"))["data"]["repository"]["pullRequest"]


def candidates(field, node, owned=False):
    content = {field: conversation.page([node])}
    return conversation.encode({"data": {"repository": {"owner": content} if owned else content}})


SEARCHES = {conversation.fixture(f"search-{name}.request.json"): (f"search-{name}", body) for name, body in {
    "labels": candidates("labels", LABELS["L2"]),
    "milestones": candidates("milestones", MILESTONE),
    "projects": candidates("projectsV2", PROJECT),
    "ownerprojects": candidates("projectsV2", PROJECT, owned=True),
    "teams": candidates("teams", TEAM, owned=True),
}.items()}
RESULTS = dict(SEARCHES.values())


class Sidebar:
    def __init__(self):
        self.summary = fixture("summary")
        self.requests = {"id": self.summary["id"], "isArchived": False, "repository": self.summary["repository"],
                         "reviewRequests": fixture("review-requests")["reviewRequests"]}
        self.items = fixture("project-items")

    def route(self, body):
        if body in SEARCHES:
            return SEARCHES[body][0], None
        request = json.loads(body)
        query = request["query"]
        if query.startswith("mutation "):
            action = query.split("action: ", 1)[1].split("(", 1)[0]
            # The second value is a mutation UUID in the trace, and these mutations have none.
            self.input = request["variables"]["input"]
            return f"write-{action}", None
        for marker, operation in (("projectItems(", "projects"), ("viewerCanAssign", "metadata"), ("reviewRequests(", "requests")):
            if marker in query:
                return operation, None
        return None, None

    def respond(self, operation, mode, _):
        if operation.startswith("search-"):
            return 200, RESULTS[operation], False
        if operation == "projects" and mode == "no-project-scope":
            return 200, NO_SCOPE, False
        if not operation.startswith("write-"):
            node = {"metadata": self.summary, "requests": self.requests, "projects": self.items}[operation]
            return 200, conversation.encode({"data": {"repository": {"pullRequest": node}, "node": PROJECT}}), False
        action = self.apply(operation.removeprefix("write-"), self.input)
        if mode == "lose-applied":
            return 0, b"", True
        return 200, conversation.encode({"data": {"action": action}}), True

    def apply(self, field, value):
        items = self.items["projectItems"]["nodes"]
        if field == "addProjectV2ItemById":
            items.append({"id": "I9", "isArchived": False, "fieldValueByName": None, "project": PROJECT})
            return {"item": items[-1]}
        if field == "deleteProjectV2Item":
            items[:] = [item for item in items if item["id"] != value["itemId"]]
            return {"deletedItemId": value["itemId"]}
        if field in ("updateProjectV2ItemFieldValue", "clearProjectV2ItemFieldValue"):
            item = next(item for item in items if item["id"] == value["itemId"])
            item["fieldValueByName"] = {"optionId": value["value"]["singleSelectOptionId"]} if "value" in value else None
            return {"item": item}
        if field == "requestReviews":
            kept = self.requests["reviewRequests"]["nodes"]
            named = value["userIds"] + value["teamIds"] + value["botIds"]
            current = [node["requestedReviewer"]["id"] for node in kept]
            if not value["union"]:
                kept = [node for node in kept if node["requestedReviewer"]["id"] in named]
            kept = kept + [{"id": f"R-{name}", "asCodeOwner": False, "requestedReviewer": USERS[name]}
                           for name in named if name not in current]
            self.requests["reviewRequests"]["nodes"] = kept
            return {"pullRequest": self.requests}
        if "labelIds" in value:
            self.summary["labels"]["nodes"] = [LABELS[name] for name in value["labelIds"]]
        elif "milestoneId" in value:
            self.summary["milestone"] = MILESTONE if value["milestoneId"] else None
        else:
            self.summary["assignees"]["nodes"] = [USERS[name] for name in value["actorIds"]]
        return {"pullRequest": self.summary}
