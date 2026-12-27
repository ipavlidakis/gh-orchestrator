#!/usr/bin/env python3
"""Drive the signed, credential-free GHOrchestrator app and its bundled helper."""

import argparse
import ctypes
from dataclasses import replace
import hashlib
from http.client import HTTPConnection
import json
import os
from pathlib import Path
import plistlib
import re
import signal
import subprocess
import sys
import threading
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "script"))
from rust_backend_fixture_server import FixtureServer, dashboard, dashboard_details
from github_cli import FAKE_GH, Journey

IDENTIFIER = "com.ipavlidakis.GHOrchestrator.FrontendLoopbackFixture"
APP = "Contents/MacOS/GHOrchestrator"
HELPER = "Contents/XPCServices/GHOrchestratorXPC.xpc"
ROUTE = "https://github.com/elsewhere/library/actions/runs/99/attempts/2#step:2:1"
TEAM = "UBW6JB7T2F"
FIRST_ROW = "click settings 754 345"


def check(ok, description):
    if not ok:
        raise RuntimeError(description)


def bundle_info(bundle):
    with (bundle / "Contents/Info.plist").open("rb") as stream:
        return plistlib.load(stream)


def preflight(bundle, artifact_root, require_signature=True):
    check(bundle.is_relative_to(artifact_root), "Use a task-owned bundle under AgentArtifacts")
    for item, name, peer in (
        (bundle, IDENTIFIER, IDENTIFIER + ".Backend"),
        (bundle / HELPER, IDENTIFIER + ".Backend", IDENTIFIER),
    ):
        info = bundle_info(item)
        check(info["CFBundleIdentifier"] == name, f"Unexpected identifier for {item}")
        check(info["XPCPeerBundleIdentifier"] == peer, f"Unexpected peer identifier for {item}")
        check(info["XPCSigningTeamIdentifier"] == TEAM, f"Unexpected team for {item}")
        if require_signature:
            subprocess.run(
                ["codesign", "--verify", "--strict", "-R",
                 f'=anchor apple generic and identifier "{name}" and certificate leaf[subject.OU] = "{TEAM}"',
                 str(item)], check=True,
            )
    check("GitHubOAuthClientID" not in bundle_info(bundle), "The app still has an OAuth client ID key")


def configure_corpus():
    # Keep the parity case's page size through both categories so changing the
    # category is the only settings edit. Serve a synthetic exact link from
    # the external check to exercise its route across the native bridge.
    original = dashboard.select_page

    def select(server, gate, mode, size, variables):
        if size == 8 and variables == dashboard.AUTHORED["variables"]:
            size = 2
        return original(server, gate, mode, size, variables)

    dashboard.select_page = select
    statuses = json.loads(dashboard_details.STATUSES.response)
    statuses["statuses"][0]["target_url"] = ROUTE
    exchange = replace(dashboard_details.STATUSES, response=dashboard_details.json_bytes(statuses))
    dashboard_details.CASES["external"] = (
        (dashboard_details.CHECK_RUNS, exchange), (dashboard_details.CONFIRM,),
    )


class Scenario:
    def __init__(self, path, bundle, server, direct=False):
        self.path = path
        self.bundle = bundle
        self.server = server
        self.direct = direct
        self.process = None
        self.log = path / "app.stderr.log"
        self.log.touch()
        self.input = path / "input"
        os.mkfifo(self.input, 0o600)
        self.fd = os.open(self.input, os.O_RDWR | os.O_NONBLOCK)

    def launch(self, gh, extra=None, scope="reviewRequested"):
        endpoint = f"http://127.0.0.1:{self.server.server_port}"
        settings = {
            "dashboardPullRequestScope": scope,
            "graphQLSearchResultLimit": 8, "graphQLCheckContextLimit": 9,
            "pollingIntervalSeconds": 60, "hideDockIcon": True,
            "pullRequestOpenDestination": "inApp", "automaticallyCheckForUpdates": False,
        }
        (self.path / "settings.json").write_text(json.dumps(settings))
        argv = ["/usr/bin/open", "-n", "-a", str(self.bundle), "--stdin", str(self.input),
                "--stderr", str(self.log), "--stdout", str(self.path / "app.stdout.log")]
        environment = {
            "GHO_FRONTEND_FIXTURE_DIRECTORY": str(self.path),
            "GHO_FRONTEND_LOOPBACK_URL": endpoint,
            "GHO_FRONTEND_LOOPBACK_GH": str(gh),
            **(extra or {}),
        }
        for key in ("CFFIXED_USER_HOME", "TMPDIR"):
            if key in os.environ:
                environment[key] = os.environ[key]
        print("Fixture launch requested", flush=True)
        if self.direct:
            with self.input.open("rb") as stdin, self.log.open("ab") as stderr, (
                self.path / "app.stdout.log"
            ).open("wb") as stdout:
                self.process = subprocess.Popen(
                    [str(self.bundle / APP)], stdin=stdin, stderr=stderr, stdout=stdout,
                    env={**os.environ, **environment},
                )
            return
        for key, value in environment.items():
            argv += ["--env", f"{key}={value}"]
        subprocess.run(argv, check=True, timeout=15)

    def send(self, command):
        os.write(self.fd, (command + "\n").encode())

    def request(self, target):
        conn = HTTPConnection("127.0.0.1", self.server.server_port, timeout=4)
        try:
            conn.request("GET", "/" + target)
            response = conn.getresponse()
            check(response.status in (200, 204), f"Fixture endpoint returned {response.status}: {target}")
            body = response.read()
            return json.loads(body) if body else None
        finally:
            conn.close()

    def find(self, prefix, start=0, predicate=lambda _: True, command=None, timeout=12):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if command:
                self.send(command)
            for line in self.lines()[start:]:
                if line.startswith(prefix):
                    value = line[len(prefix):]
                    if predicate(value):
                        return value
            time.sleep(0.18)
        raise TimeoutError(f"Timed out waiting for {prefix.strip()}; see {self.log}")

    def lines(self):
        return self.log.read_text(errors="replace").split("\n")[:-1]

    def mark(self):
        return len(self.lines())

    def state(self, **expected):
        def matches(line):
            state = json.loads(line)
            return all(state[key] == value for key, value in expected.items())

        value = self.find("loopback state ", self.mark(), matches, "report")
        return json.loads(value)

    def audit(self, **expected):
        def fields(line):
            return dict(field.split("=", 1) for field in line.split())

        def matches(line):
            return all(fields(line)[key] == str(value) for key, value in expected.items())

        mark = self.mark()
        self.send("audit")
        return fields(self.find("loopback audit ", mark, matches))

    def close(self):
        if self.log.stat().st_size:
            try:
                self.send("quit")
                time.sleep(0.8)
            finally:
                # Match the full on-disk executable before signalling any PID.
                for match in re.finditer(r"^loopback (audit|started) pid=(\d+)", self.log.read_text(), re.M):
                    expected = self.bundle / (APP if match[1] == "started" else HELPER + "/Contents/MacOS/GHOrchestratorXPC")
                    path = ctypes.create_string_buffer(4096)
                    pid = int(match[2])
                    if ctypes.CDLL("/usr/lib/libproc.dylib").proc_pidpath(pid, path, len(path)) > 0:
                        if Path(os.fsdecode(path.value)).resolve() == expected.resolve():
                            try:
                                os.kill(pid, signal.SIGKILL)
                            except ProcessLookupError:
                                pass
        if self.process is not None:
            try:
                self.process.wait(timeout=2)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
        os.close(self.fd)


def run(scenario, mode):
    scenario.request("dashboard-details-fixture/external")
    gh = scenario.path / "gh"
    gh.write_text(FAKE_GH)
    gh.chmod(0o755)
    (scenario.path / "mode").write_text("ok")
    scenario.launch(gh)
    if not scenario.state()["visible"]:
        scenario.send("status")
    scenario.state(visible=True)
    before = scenario.state(backend="ready", listing="partial", category="reviewRequested", checks="collapsed")
    check(before["rows"][0] == "elsewhere/library#2", "Expected exact review check subject")
    first_refresh = before["dashboardRefreshedAtMs"]
    check(isinstance(first_refresh, int) and abs(time.time() * 1_000 - first_refresh) < 60_000,
          "The initial partial listing needs a refresh time from the signed helper")
    check(scenario.request("dashboard-details-fixture/trace") == [], "Checks fetched before expansion")
    scenario.send("checks")
    scenario.state(checks="ready")
    scenario.send("open-check")
    scenario.find("browser target ", predicate=lambda target: target == ROUTE)
    details = scenario.request("dashboard-details-fixture/trace")
    check({d["operation"] for d in details} == {
        "dashboardCheckRuns", "dashboardCommitStatuses", "dashboardConfirmHead",
    } and all(d["status"] == 200 for d in details), "Unexpected lazy checks traffic")

    before_refresh = len(scenario.request("dashboard/trace"))
    scenario.send("refresh")
    deadline = time.monotonic() + 12
    while True:
        refreshed = scenario.request("dashboard/trace")[before_refresh:]
        if any(event["status"] == 200 for event in refreshed):
            break
        check(time.monotonic() < deadline, "Manual refresh did not fetch the dashboard")
        time.sleep(0.25)
    def newer_listing(line):
        state = json.loads(line)
        refreshed_at = state["dashboardRefreshedAtMs"]
        return state["listing"] == "partial" and refreshed_at is not None and refreshed_at > first_refresh

    scenario.find("loopback state ", scenario.mark(), newer_listing, "report")

    scenario.send("click dashboard 105 27")
    time.sleep(0.35)
    scenario.send("click dashboard 76 72")
    authored = scenario.state(category="authored", listing="fresh", checks="collapsed")
    check(set(authored["rows"]) == {"elsewhere/library#1", "fixture/project#1"}, "Wrong authored dashboard rows")
    traffic = scenario.request("dashboard/trace")
    scenario.send("focus-repo")
    focused = scenario.state(focus="elsewhere/library")
    check(focused["rows"] == ["elsewhere/library#1"] and focused["savedRepositories"] == 0,
          "The filter must be local and leave observed repositories alone")
    check(scenario.request("dashboard/trace") == traffic, "Local filter fetched the provider")
    scenario.send("clear-filter")
    scenario.state(focus=None)

    audit = scenario.audit(swift=0)
    check(int(audit["attempts"]) > 0, "Expected Rust dashboard activity")
    mark = scenario.mark()
    scenario.send("disconnect")
    scenario.find("loopback disconnected ", mark)
    quiet = scenario.state(backend="ready", authority=authored["authority"], listing="fresh")
    check(quiet["rows"] == authored["rows"], "Quiet reconnect lost the last dashboard")
    check(quiet["dashboardRefreshedAtMs"] == authored["dashboardRefreshedAtMs"],
          "Quiet reconnect changed the last refresh time")
    replay = scenario.audit(pid=audit["pid"], incarnation=audit["incarnation"], attempts=audit["attempts"], swift=0)
    check(replay["connection"] != audit["connection"], "Physical XPC receipt did not rotate")
    check(scenario.request("dashboard/trace") == traffic, "Quiet reconnect fetched the provider")

    mark = scenario.mark()
    scenario.send("replace-helper")
    scenario.find("loopback retired ", mark)
    end = time.monotonic() + 15
    while True:
        restored = scenario.state(backend="ready", listing="fresh")
        if restored["authority"] != before["authority"]:
            break
        check(time.monotonic() < end, "Helper replacement kept the old authority")
    fresh = scenario.audit(swift=0)
    check(restored["rows"] == authored["rows"] and fresh["pid"] != audit["pid"]
          and fresh["incarnation"] != audit["incarnation"], "Replacement did not rebuild the Rust feed")

    if not restored["visible"]:
        scenario.send("status")
    scenario.state(visible=True)
    scenario.send("escape")
    scenario.state(visible=False, settingsVisible=False, dockVisible=False)
    scenario.send("short-poll")
    time.sleep(2)
    offscreen_count = len(scenario.request("dashboard/trace"))
    deadline = time.monotonic() + 20
    while len(scenario.request("dashboard/trace")) <= offscreen_count:
        check(time.monotonic() < deadline, "Dashboard polling stopped when offscreen")
        time.sleep(0.25)
    scenario.state(visible=False)
    scenario.send("status")
    scenario.state(visible=True)
    scenario.send("settings-shortcut")
    scenario.state(visible=False, settingsVisible=True, dockVisible=True)
    scenario.send("order-out")
    scenario.state(settingsVisible=False, dockVisible=False)

    check(scenario.request("viewer/trace") == [], "Viewer fetched before opening")
    scenario.send("open-viewer")
    deadline = time.monotonic() + 12
    while True:
        viewer = scenario.request("viewer/trace")
        successful = {event["operation"] for event in viewer if event["status"] == 200}
        if {"catalog", "patch"} <= successful:
            break
        missing = ", ".join(sorted({"catalog", "patch"} - successful))
        check(time.monotonic() < deadline, f"Viewer did not fetch successful responses for {missing}")
        time.sleep(0.25)
    print(f"PASS {mode}: dashboard refresh, checks, viewer read, exact route, scoped reconnect/replacement, hidden polling, and window lifecycle")


def open_notifications(scenario, dark):
    gh = scenario.path / "gh"
    gh.write_text(FAKE_GH)
    gh.chmod(0o755)
    (scenario.path / "mode").write_text("ok")
    scenario.launch(gh, {"GHO_FRONTEND_FIXTURE_APPEARANCE": "dark" if dark else "light"})
    if not scenario.state(backend="ready")["visible"]:
        scenario.send("status")
    scenario.state(visible=True)
    scenario.send("settings-shortcut")
    scenario.state(settingsVisible=True)
    scenario.send("notifications-pane")


def dashboard_footer(scenario, dark):
    gh = scenario.path / "gh"
    gh.write_text(FAKE_GH)
    gh.chmod(0o755)
    (scenario.path / "mode").write_text("ok")
    appearance = "dark" if dark else "light"
    scenario.launch(gh, {"GHO_FRONTEND_FIXTURE_APPEARANCE": appearance})
    first = scenario.state(backend="ready", listing="partial")
    first_refresh = first["dashboardRefreshedAtMs"]
    check(isinstance(first_refresh, int) and abs(time.time() * 1_000 - first_refresh) < 60_000,
          "The initial listing needs a refresh time from the signed helper")
    check(len(first["rows"]) == 8, "Expected eight fixture pull requests")

    scenario.request("dashboard/graphql-permission")
    scenario.send("refresh")
    stale = scenario.state(listing="failed")
    check(stale["rows"] == first["rows"] and stale["dashboardRefreshedAtMs"] == first_refresh,
          "A rejected refresh must retain the previous rows and time")

    scenario.request("dashboard/normal")
    scenario.send("refresh")
    recovered = scenario.state(listing="partial")
    refreshed_at = recovered["dashboardRefreshedAtMs"]
    check(refreshed_at > first_refresh and recovered["rows"] == first["rows"],
          "An identical successful listing must advance the refresh time")

    scenario.send("focus-repo")
    filtered = scenario.state(focus="elsewhere/library")
    check(filtered["rows"] == first["rows"] and filtered["dashboardRefreshedAtMs"] == refreshed_at,
          "Filtering must retain the refresh time")
    traffic = scenario.request("dashboard/trace")
    audit = scenario.audit(swift=0)
    mark = scenario.mark()
    scenario.send("disconnect")
    scenario.find("loopback disconnected ", mark)
    quiet = scenario.state(backend="ready", authority=first["authority"], listing="partial")
    replay = scenario.audit(pid=audit["pid"], incarnation=audit["incarnation"], attempts=audit["attempts"], swift=0)
    check(replay["connection"] != audit["connection"], "Physical XPC receipt did not rotate")
    check(quiet["dashboardRefreshedAtMs"] == refreshed_at and scenario.request("dashboard/trace") == traffic,
          "Quiet reconnect must retain the refresh time without a provider read")
    print("PASS dashboard-footer: signed refresh, stale rows and time, successful retry, local filter and quiet replay")


def dashboard_partial_access(scenario, dark):
    authored = dashboard.AUTHORED["variables"]
    original_rows = dashboard.RESPONSES["global-authored"]["data"]["search"]["nodes"]
    denied = {**original_rows[0], "repository": None, "number": 99}
    dashboard.RESPONSES["partial-access-first"] = {
        "data": {"search": {"issueCount": 3, "nodes": [original_rows[0], denied],
                            "pageInfo": {"hasNextPage": True, "endCursor": "partial-next"}}},
        "errors": [{"type": "FORBIDDEN", "path": ["search", "nodes", 1, "repository"],
                    "message": "The example organization restricts access using its IP allow list."}],
    }
    dashboard.RESPONSES["partial-access-second"] = {
        "data": {"search": {"issueCount": 3, "nodes": [original_rows[1]],
                            "pageInfo": {"hasNextPage": False}}},
    }
    original = dashboard.select_page

    def select(server, gate, mode, size, variables):
        quota = dashboard.AUTHORED["quota"]
        if variables == authored:
            return 200, "partial-access-first", quota
        if variables == {"cursor": "partial-next", **authored}:
            return 200, "partial-access-second", quota
        return original(server, gate, mode, size, variables)

    dashboard.select_page = select
    gh = scenario.path / "gh"
    gh.write_text(FAKE_GH)
    gh.chmod(0o755)
    (scenario.path / "mode").write_text("ok")
    appearance = "dark" if dark else "light"
    scenario.launch(gh, {"GHO_FRONTEND_FIXTURE_APPEARANCE": appearance}, scope="authored")
    state = scenario.state(backend="ready", category="authored", listing="partial")
    check(set(state["rows"]) == {"fixture/project#1", "elsewhere/library#1"},
          "The signed authored listing must retain both accessible rows across pages")
    trace = scenario.request("dashboard/trace")
    check(len(trace) == 2 and all(call["status"] == 200 for call in trace), "Expected both dashboard pages")
    scenario.send("focus-repo")
    filtered = scenario.state(focus="elsewhere/library", listing="partial")
    check(filtered["rows"] == ["elsewhere/library#1"] and scenario.request("dashboard/trace") == trace,
          "Repository filtering must remain local on a partial listing")
    print("PASS dashboard-partial-access: two accessible authored pull requests across pages and local filter")


def capture_settings(scenario, name):
    time.sleep(0.6)
    mark = scenario.mark()
    scenario.send("capture")
    scenario.find("frame captured ", mark)
    time.sleep(0.4)
    (scenario.path / "settings.png").rename(scenario.path / f"{name}.png")


def search_state(scenario, **expected):
    def matches(line):
        search = json.loads(line)["repositorySearch"]
        return expected.items() <= search.items()
    scenario.find("loopback state ", scenario.mark(), matches, "report")


def repository_search(scenario, dark):
    """Search an account whose discovery pages are above the ordinary 256 KiB response bound."""
    open_notifications(scenario, dark)
    scenario.request("settings/oversized")
    scenario.send("notification-search webrtc")
    message = "The GitHub response exceeded the size limit."
    search_state(scenario, status="failed", message=message)
    capture_settings(scenario, "1-too-large")
    scenario.request("settings/large")
    scenario.send(FIRST_ROW)
    search_state(scenario, status="loaded", count=162, matches=["fixture/webrtc", "fixture/webrtc-samples"])
    capture_settings(scenario, "2-results")
    pages = [call["bytes"] for call in scenario.request("settings/trace") if call["target"].startswith("/user/repos?")]
    check(len(pages) == 4 and pages[1] > 4 * 1024 * 1024 and min(pages[2:]) > 256 * 1024,
          f"Unexpected discovery traffic: {pages}")
    print("PASS repository-search: an oversized page fails with its message, Retry finds a repository on the second large page")


def repository_by_name(scenario, dark):
    """Add a repository outside the account's list by entering its owner and name."""
    open_notifications(scenario, dark)
    offer = lambda name, check="offered": {"name": name, "check": check}
    scenario.request("settings/oversized")
    scenario.send("notification-search orbit/held")
    search_state(scenario, status="failed", offered=offer("orbit/held"))
    capture_settings(scenario, "1-offered-without-list")
    scenario.request("settings/large")
    scenario.send(FIRST_ROW)
    search_state(scenario, status="loaded", matches=[], offered=offer("orbit/held"))
    capture_settings(scenario, "2-offered")

    scenario.request("settings/hold")
    scenario.send(FIRST_ROW)
    scenario.request("settings/arrived")
    scenario.send(FIRST_ROW)
    search_state(scenario, offered=offer("orbit/held", "checking"), configured=[])
    capture_settings(scenario, "3-checking")
    scenario.send("notification-search orbit/missing")
    search_state(scenario, offered=offer("orbit/missing"))
    scenario.request("settings/release")

    scenario.send(FIRST_ROW)
    missing = "GitHub could not find this repository, or your account cannot access it. Check the owner and name."
    search_state(scenario, offered=offer("orbit/missing", missing), configured=[])
    capture_settings(scenario, "4-not-found")
    scenario.send("notification-search orbit/saml")
    search_state(scenario, offered=offer("orbit/saml"))
    scenario.send(FIRST_ROW)
    sso = ("This organization requires SAML single sign-on. Run “gh auth refresh” in Terminal and authorize GitHub CLI "
           "for the organization, then choose Reconnect in Settings → GitHub.")
    search_state(scenario, offered=offer("orbit/saml", sso), configured=[])
    capture_settings(scenario, "5-sso-required")

    scenario.send("notification-search orbit/PUBLIC")
    search_state(scenario, offered=offer("orbit/PUBLIC"))
    scenario.send(FIRST_ROW)
    search_state(scenario, offered=None, configured=["Orbit/Public"], selected="Orbit/Public")
    capture_settings(scenario, "6-added")
    scenario.send("notification-search orbit/public")
    search_state(scenario, offered=None, configured=["Orbit/Public"])
    checks = [call["target"] for call in scenario.request("settings/trace") if call["target"].count("/") == 3 and "?" not in call["target"]]
    check(checks == ["/repos/orbit/held", "/repos/orbit/missing", "/repos/orbit/saml", "/repos/orbit/PUBLIC"], f"Unexpected checks: {checks}")
    print("PASS repository-by-name: one check per activation, a late reply and a missing repository add nothing, and success saves the canonical name")


def large_reads(scenario, dark):
    """Load check details and a viewer whose pages are above the ordinary 256 KiB response bound."""
    gh = scenario.path / "gh"
    gh.write_text(FAKE_GH)
    gh.chmod(0o755)
    (scenario.path / "mode").write_text("ok")
    appearance = {"GHO_FRONTEND_FIXTURE_APPEARANCE": "dark" if dark else "light"}

    def capture(name):
        # The dashboard hides when another app takes the focus.
        if not scenario.state()["visible"]:
            scenario.send("status")
        scenario.state(visible=True)
        time.sleep(0.6)
        mark = scenario.mark()
        scenario.send("capture")
        scenario.find("frame captured ", mark)
        time.sleep(0.4)
        (scenario.path / "dashboard.png").rename(scenario.path / f"{name}.png")

    scenario.request("dashboard-details-fixture/enriched")
    scenario.request("large-reads/oversized")
    scenario.launch(gh, appearance)
    if not scenario.state(backend="ready", listing="partial")["visible"]:
        scenario.send("status")
    scenario.state(visible=True)
    scenario.send("checks")
    scenario.state(checks="failed")
    capture("1-checks-too-large")
    scenario.request("large-reads/large")
    scenario.send("checks")
    scenario.state(checks="collapsed")
    scenario.send("checks")
    scenario.state(checks="ready")
    capture("2-checks")

    folder = scenario.path / "viewer"
    folder.mkdir()
    viewer = Scenario(folder, scenario.bundle, scenario.server, direct=scenario.direct)
    try:
        viewer.launch(gh, {**appearance, "GHO_FRONTEND_FIXTURE_DIRECTORY": str(folder)}, scope="mine")
        large_viewer_reads(viewer)
    finally:
        viewer.close()


def large_viewer_reads(scenario):
    pull = "viewer-open https://github.com/fixture/project/pull/1"
    message = "The GitHub response exceeded the size limit."

    def state(*fields):
        return scenario.find("viewer state ", scenario.mark(), lambda line: all(field in line for field in fields),
                             "viewer-report")

    def capture(name):
        mark = scenario.mark()
        scenario.send("viewer-capture")
        scenario.find("frame captured ", mark)
        time.sleep(0.4)
        (scenario.path / "viewer-checks.png").rename(scenario.path / f"{name}.png")

    scenario.state(backend="ready", category="authored")
    scenario.request("large-reads/oversized")
    scenario.send(pull + "/files")
    state("section=Files", "files=0", f'Files: "{message}"')
    capture("1-too-large")
    scenario.request("large-reads/large")
    scenario.send("viewer-refresh")
    state("section=Files", 'file=Some("File1.swift")', "files=100", "errors={}")
    # The last file is alone on the second catalog page and the second patch page.
    scenario.send(f"{pull}/files#diff-{hashlib.sha256(b'File101.swift').hexdigest()}")
    state('file=Some("File101.swift")', "files=101", "errors={}")

    def loaded(operation):
        sizes = [call["bytes"] for call in scenario.request("viewer/trace")
                 if call["operation"] == operation and call["status"] == 200]
        return [size for size in sizes if 256 * 1024 < size <= 8 * 1024 * 1024]
    deadline = time.monotonic() + 12
    while len(set(loaded("patch"))) < 2:
        check(time.monotonic() < deadline, "The second patch page did not load")
        time.sleep(0.25)
    state('file=Some("File101.swift")', "errors={}", "renderer=None")
    capture("2-files")
    scenario.send(pull + "/checks")
    state("section=Checks", "checks=3", "errors={}")
    scenario.send(pull)
    state("section=Conversation", "activity=5", "errors={}")
    capture("3-conversation")
    check(max(loaded("patch")) > 1024 * 1024, "The first patch page must be above the host's 1 MiB result buffer")
    print("PASS large-reads: oversized pages fail with their message, then checks, a two-page diff and the conversation load")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, required=True)
    parser.add_argument("--artifacts", type=Path, required=True, help="A new scenario output directory")
    parser.add_argument("--mode", choices=("restore", "dashboard-footer", "dashboard-partial-access", "github-cli", "repository-search",
                                           "repository-by-name", "large-reads"), default="restore")
    parser.add_argument("--direct", action="store_true", help="Launch the verified bundle executable directly")
    parser.add_argument("--dark", action="store_true", help="Capture in dark mode")
    parser.add_argument("--inspect-unsigned", action="store_true", help="Inspect metadata and HTTP only")
    args = parser.parse_args()
    root = Path(os.environ.get(
        "AGENT_ARTIFACTS_ROOT", Path.home() / "Library/Developer/AgentArtifacts",
    )).resolve()
    bundle, path = args.bundle.resolve(), args.artifacts.resolve()
    check(path.is_relative_to(root) and path != root, "Use a new scenario path under AgentArtifacts")
    preflight(bundle, root, require_signature=not args.inspect_unsigned)
    configure_corpus()
    with FixtureServer() as server:
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            if args.inspect_unsigned:
                conn = HTTPConnection("127.0.0.1", server.server_port, timeout=4)
                try:
                    conn.request("GET", "/dashboard/trace")
                    response = conn.getresponse()
                    check(response.status == 200 and json.load(response) == [], "Fixture trace unavailable")
                finally:
                    conn.close()
                print("PASS unsigned inspection: distinct bundle IDs, expected team metadata and loopback corpus")
                return
            path.mkdir(mode=0o700)
            if args.mode == "github-cli":
                def launch(name, gh, extra):
                    folder = path / name
                    folder.mkdir()
                    scenario = Scenario(folder, bundle, server, direct=args.direct)
                    scenario.launch(gh, extra)
                    return scenario

                Journey(path, launch, check, IDENTIFIER, args.dark).run()
                return
            scenario = Scenario(path, bundle, server, direct=args.direct)
            try:
                journeys = {"dashboard-footer": dashboard_footer, "dashboard-partial-access": dashboard_partial_access,
                            "repository-search": repository_search, "repository-by-name": repository_by_name,
                            "large-reads": large_reads}
                if args.mode in journeys:
                    journeys[args.mode](scenario, args.dark)
                else:
                    run(scenario, args.mode)
            finally:
                scenario.close()
                for target in ("dashboard/trace", "dashboard-details-fixture/trace", "viewer/trace"):
                    (path / (target.replace("/", "-") + ".json")).write_text(json.dumps(scenario.request(target), indent=2))
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    main()
