#!/usr/bin/env python3
"""A loopback GitHub for the app check: one account and one synthetic dashboard page.

Usage: server.py <port file> [offline|missing|scope|writes|uncertain|own|mergeable|mergelost]. Prints one line for each request.
The second argument says how the reads of a pull request fail. With "uncertain",
a change gets no answer. With "own", the account wrote the pull request.
With "mergeable" it can be merged, and with "mergelost" the merge gets no answer.
"""

import json
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import viewer

CORPUS = Path(__file__).parents[3] / "Packages/GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity/responses.json"
PAGE = json.loads(CORPUS.read_text(encoding="utf-8"))["global-authored"]
FAILURE = sys.argv[2] if len(sys.argv) > 2 else None


def notification_page(decision):
    """One pull request of a watched repository, with a title that looks like markup."""
    row = {"number": 1, "title": "<b>& fixture", "url": "https://github.com/fixture/project/pull/1",
           "author": {"login": "fixture"}, "reviewDecision": decision}
    return {"data": {"repository": {"isArchived": False, "pullRequests": {
        "totalCount": 1, "pageInfo": {"hasNextPage": False, "endCursor": None}, "nodes": [row]}}}}


class Handler(BaseHTTPRequestHandler):
    def reply(self, value, headers=()):
        body = json.dumps(value).encode()
        self.send_response(200)
        for name, text in (("content-type", "application/json"), ("content-length", str(len(body))), *headers):
            self.send_header(name, text)
        self.end_headers()
        self.wfile.write(body)

    def authorized(self):
        # Only the fixture token may arrive here.
        if self.headers.get("authorization") == "Bearer fixture-token":
            return True
        self.send_error(401)
        return False

    def do_GET(self):
        path = self.path.split("?")[0]
        # The app reads its own releases without a token.
        if path == "/repos/ipavlidakis/gh-orchestrator/releases/latest":
            releases = "https://github.com/ipavlidakis/gh-orchestrator/releases"
            names = ["GHOrchestrator-99.0.0-linux-x86_64.tar.gz", "GHOrchestrator-99.0.0-windows-x86_64.zip"]
            self.reply(
                {
                    "tag_name": "99.0.0",
                    "name": "Fixture release",
                    "body": None,
                    "html_url": releases + "/tag/99.0.0",
                    "draft": False,
                    "prerelease": False,
                    "assets": [
                        {"name": name, "browser_download_url": releases + "/download/99.0.0/" + name, "size": 1}
                        for name in names
                    ],
                }
            )
        elif path.startswith("/avatars/"):
            # Profile pictures are read without a token.
            if self.headers.get("authorization"):
                self.send_error(400)
                return
            body = viewer.picture(path.removeprefix("/avatars/"))
            self.send_response(200)
            self.send_header("content-type", "image/png")
            self.send_header("content-length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        elif path.startswith("/images/"):
            # The pictures of bodies are read without a token too.
            if self.headers.get("authorization"):
                self.send_error(400)
                return
            kind, body = viewer.body_picture(path)
            self.send_response(200)
            self.send_header("content-type", kind)
            self.send_header("content-length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        elif not self.authorized():
            return
        elif path.endswith("/pulls/1/files"):
            self.reply(viewer.patches())
        elif path.endswith("/actions/workflows"):
            names = ["Build and test", "Publish artifacts"]
            self.reply({"total_count": 2, "workflows": [
                {"id": number, "name": name, "path": f".github/workflows/{number}.yml", "state": "active"}
                for number, name in enumerate(names, 101)]})
        elif path.endswith("/runs") and "/actions/workflows/" in path:
            self.reply({"total_count": 1, "workflow_runs": [{"id": 1}]})
        elif path.endswith("/actions/runs/1/jobs"):
            jobs = [{"id": 1, "name": "Compile", "status": "completed"},
                    {"id": 2, "name": "Unit tests", "status": "completed"}]
            self.reply({"total_count": 2, "jobs": jobs})
        elif path == "/user/repos":
            self.reply([{"full_name": "fixture/project"}, {"full_name": "fixture/tools"}])
        elif path.startswith("/repos/"):
            self.reply({"full_name": path.removeprefix("/repos/")})
        else:
            self.reply({"login": "fixture"})

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("content-length", 0)))
        request = json.loads(body)
        query = request.get("query", "")
        if self.authorized():
            quota = {"resource": "graphql", "limit": 5000, "used": 2, "remaining": 4998,
                     "reset": int(time.time()) + 3600}
            value = PAGE
            if query.startswith("query NotificationPullRequests("):
                # Approved from the second read of this server on.
                print("notification read", flush=True)
                value = notification_page("APPROVED" if self.server.reads else "REVIEW_REQUIRED")
                self.server.reads += 1
            elif query.startswith("mutation "):
                name = query.split()[1].split("(")[0]
                print(f"mutation: {name} {FAILURE}", flush=True)
                if name == "SubmitPullRequestReview":
                    review = request["variables"]["input"]
                    print(f"review: {review['event']} {review['commitOID']}", flush=True)
                if name == "PRMerge":
                    print(f"merge: {request['variables']['input'].get('expectedHeadOid')}", flush=True)
                if FAILURE in ("uncertain", "mergelost"):
                    self.close_connection = True
                    return
                value = viewer.mutation(name, request["variables"])
            elif query.startswith("query PRLabels("):
                value = viewer.label_choices()
            elif query.startswith("query PRViewer("):
                if FAILURE == "offline":
                    # No answer at all, as on a network that is down.
                    self.close_connection = True
                    return
                if FAILURE == "missing":
                    self.send_error(404)
                    return
                value = viewer.reply(query, FAILURE)
                if FAILURE == "scope":
                    value = viewer.missing_scope(query) or value
            self.reply(value, [(f"x-ratelimit-{name}", str(value)) for name, value in quota.items()])

    def log_message(self, _format, *_args):
        print(f"request: {self.command} {self.path}", flush=True)


server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
server.reads = 0
Path(sys.argv[1]).write_text(str(server.server_port), encoding="ascii")
server.serve_forever()
