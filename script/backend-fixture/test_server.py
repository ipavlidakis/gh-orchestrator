"""Exercise the local fixture without launching the app."""

import argparse
import http.client
import json
from pathlib import Path
import selectors
import subprocess
import unittest
from urllib.parse import urlsplit


class FixtureServerTests(unittest.TestCase):
    def setUp(self):
        self.server = subprocess.Popen([str(self.binary)], stdout=subprocess.PIPE, text=True)
        self.addCleanup(self.stop_server)
        with selectors.DefaultSelector() as selector:
            selector.register(self.server.stdout, selectors.EVENT_READ)
            self.assertTrue(selector.select(timeout=10), "Fixture server did not announce readiness")
        marker, url = self.server.stdout.readline().strip().split()
        self.assertEqual(marker, "GH_BACKEND_FIXTURE_READY")
        address = urlsplit(url)
        self.assertEqual((address.scheme, address.hostname), ("http", "127.0.0.1"))
        self.assertIsNotNone(address.port)
        self.port = address.port

    def stop_server(self):
        self.server.terminate()
        try:
            self.server.wait(timeout=3)
        except subprocess.TimeoutExpired:
            self.server.kill()
            self.server.wait()
        self.server.stdout.close()

    def send(self, method, path, *, body=None, etag=None, authenticated=True):
        headers = {"Authorization": "Bearer fixture-token"} if authenticated else {}
        if etag:
            headers["If-None-Match"] = etag
        if body is not None:
            headers["Content-Type"] = "application/json"
        connection = http.client.HTTPConnection("127.0.0.1", self.port, timeout=3)
        try:
            connection.request(method, path, body=body, headers=headers)
            response = connection.getresponse()
            return response.status, {key.lower(): value for key, value in response.getheaders()}, response.read()
        finally:
            connection.close()

    def graph_ql(self, query, **variables):
        return self.send("POST", "/graphql", body=json.dumps({"query": query, "variables": variables}))

    def test_dashboard_pages_match_reference_bytes_and_quota(self):
        query = 'query Dashboard { search(query: "repo:fixture/project", first: 50, type: ISSUE) { commits(last: 1) } }'
        first_status, first_headers, first_body = self.graph_ql(query)
        last_status, last_headers, last_body = self.graph_ql(query, cursor="search-next")
        self.assertEqual([first_status, last_status], [200, 200])
        self.assertEqual([len(json.loads(body)["data"]["search"]["nodes"]) for body in (first_body, last_body)], [50, 50])
        self.assertEqual(len(first_body) + len(last_body), 49_863)
        self.assertEqual(first_headers["x-ratelimit-resource"], "graphql")
        self.assertEqual([first_headers["x-ratelimit-used"], last_headers["x-ratelimit-used"]], ["2", "4"])

    def test_conditional_rest_and_approval_preserve_the_fixture_counters(self):
        path = "/repos/fixture/project/actions/runs/20/jobs"
        status, headers, body = self.send("GET", path)
        self.assertEqual(status, 200)
        self.assertEqual(headers["x-ratelimit-used"], "1")
        self.assertNotIn("cache-control", headers)
        self.assertEqual(json.loads(body)["jobs"][0]["id"], 32)
        status, cached_headers, body = self.send("GET", path, etag=headers["etag"])
        self.assertEqual((status, body), (304, b""))
        self.assertEqual(cached_headers["x-ratelimit-used"], "1")
        self.assertNotIn("cache-control", cached_headers)

        query = "query NotificationPullRequests($owner: String!) { repository(owner: $owner) { reviewDecision } }"
        status, quiet_headers, quiet = self.graph_ql(query, owner="fixture")
        self.assertEqual(status, 200)
        control = "/__fixture/approve-first-pr"
        self.assertEqual(self.send("POST", control, authenticated=False)[0], 401)
        self.assertEqual(self.send("GET", control)[0], 400)
        control_status, control_headers, control_body = self.send("POST", control)
        self.assertEqual((control_status, control_body), (204, b""))
        self.assertEqual(control_headers["cache-control"], "no-store")
        status, changed_headers, changed = self.graph_ql(query, owner="fixture")
        self.assertEqual(status, 200)
        self.assertNotEqual(quiet, changed)
        self.assertIn(b'"reviewDecision":"APPROVED"', changed)
        self.assertEqual([quiet_headers["x-ratelimit-used"], changed_headers["x-ratelimit-used"]], ["1", "2"])

    def test_unmatched_and_absolute_routes_are_rejected(self):
        status, headers, _ = self.send("GET", "/unmatched")
        self.assertEqual(status, 404)
        self.assertEqual(headers["cache-control"], "no-store")
        self.assertEqual(self.send("GET", "http://api.example.test/unmatched")[0], 400)
        self.assertEqual(self.send("GET", "/repos/fixture/project/actions/runs/20/jobs")[1]["x-ratelimit-used"], "1")

    def test_public_release_rejects_account_auth_and_uses_separate_quota(self):
        release = "/repos/ipavlidakis/gh-orchestrator/releases/latest"
        jobs = "/repos/fixture/project/actions/runs/20/jobs"
        self.assertEqual(self.send("GET", release)[0], 400)
        self.assertEqual(self.send("POST", release, authenticated=False)[0], 400)
        for used in range(1, 4):
            status, headers, body = self.send("GET", release, authenticated=False)
            self.assertEqual(status, 200)
            self.assertEqual(headers["x-ratelimit-limit"], "60")
            self.assertEqual(headers["x-ratelimit-used"], str(used))
            self.assertEqual(json.loads(body)["tag_name"], "v999.0.0")
        status, headers, _ = self.send("GET", release, authenticated=False)
        self.assertEqual(status, 429)
        self.assertEqual((headers["x-ratelimit-remaining"], headers["retry-after"]), ("0", "60"))
        status, headers, _ = self.send("GET", jobs)
        self.assertEqual(status, 200)
        self.assertEqual((headers["x-ratelimit-limit"], headers["x-ratelimit-used"]), ("5000", "1"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    FixtureServerTests.binary = args.binary.resolve()
    unittest.main(argv=[__file__, "-v"])
