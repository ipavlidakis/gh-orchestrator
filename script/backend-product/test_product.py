"""Exercise the driver with owned synthetic processes and real fixture diagnostics."""

import argparse
import copy
import ctypes
import http.client
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
from types import SimpleNamespace
import unittest
from urllib.parse import urlsplit

import run_product as product
from fixture_traffic import PREFIX, read_traffic
from process_samples import CLOCK, COUNTERS, CPU_COUNTERS, CPU_TIME_UNIT, Collector, Target, uptime_ns
from summarize import LEGACY_CPU_COUNTERS, cpu_format, resources
from run_arm import fixture_url, launch, stop


SELF = Path(__file__).resolve()
SLEEP = Path("/bin/sleep")
STEPS = [{"scenario": "startup", "httpRequests": 2}, {"name": "idle", "durationMs": 320, "httpRequests": 0},
         {"scenario": "status", "command": "status", "httpRequests": 0}]


def mock_launcher():
    parser = argparse.ArgumentParser()
    for key in ("app", "server", "mode", "runtime", "output"):
        parser.add_argument(f"--{key}", required=True)
    args = parser.parse_args()
    output = Path(args.output)
    output.mkdir()
    events = output / "events.jsonl"
    events.touch()
    children = []
    def interrupt(*_):
        raise KeyboardInterrupt
    signal.signal(signal.SIGTERM, interrupt)
    try:
        with (output / "fixture.log").open("w") as log:
            server = launch(children, [args.server], stdout=subprocess.PIPE, stderr=log, text=True)
            url = fixture_url(server)
            started = uptime_ns()
            app = launch(children, [args.app, str(SELF), "--mock", args.mode, str(events), url], stdin=sys.stdin)
            product.write_json(output / "launch.json", {"mode": args.mode, "appPID": app.pid, "fixturePID": server.pid,
                "fixtureURL": url, "clock": CLOCK, "launchMonotonicNs": started, "events": str(events)})
            return app.wait()
    finally:
        stop(children)


def mock_app(mode, log, url):
    signal.signal(signal.SIGCHLD, signal.SIG_IGN)
    helper = None
    generation = 1
    connection = 1

    def emit(event, **details):
        product.append(Path(log), dict(event=event, mode=mode, appPID=os.getpid(), monotonicNs=uptime_ns(), **details))

    def peer(scenario):
        emit("peer", scenario=scenario, servicePID=helper.pid, incarnation=f"service-{generation}",
             connectionID=f"connection-{connection}")
        emit("ipc", scenario=scenario, direction="appToService", bytes=16, operation="hello")
        emit("ipc", scenario=scenario, direction="serviceToApp", bytes=64, operation="subscribe.dashboard")

    def listing():
        address = urlsplit(url)
        for cursor in (None, "search-next"):
            connection = http.client.HTTPConnection(address.hostname, address.port, timeout=1)
            query = 'query Dashboard { search(query: "repo:fixture/project", first: 50, type: ISSUE) { commits(last: 1) } }'
            connection.request("POST", "/graphql", json.dumps({"query": query, "variables": {"cursor": cursor}}),
                               {"Authorization": "Bearer fixture-token"})
            response = connection.getresponse()
            if response.status != 200:
                raise RuntimeError(f"fixture HTTP {response.status}")
            response.read()
            connection.close()

    emit("fixtureGuard", details={"endpoint": url, "redirects": False, "profilePath": str(Path(log).parent / "home"),
                                  "pollIntervalSeconds": 15})
    emit("actionStart", scenario="startup")
    if mode == "xpc":
        helper = subprocess.Popen([str(SLEEP), "10"])
        peer("startup")
    listing()
    emit("useful", scenario="startup", rows=100)
    emit("complete", scenario="startup")
    for line in sys.stdin:
        command, _, name = line.strip().partition(" ")
        if command == "quit":
            break
        if command in ("windowBegin", "windowEnd"):
            emit(command, scenario=name)
            continue
        emit("actionStart", scenario=command)
        if command in ("disconnect", "recover"):
            connection += 1
            if command == "recover":
                generation += 1
                helper = subprocess.Popen([str(SLEEP), "10"])
                listing()
            peer(command)
        if command != "status":
            emit("useful", scenario=command)
        emit("complete", scenario=command)
    return 0


class ProductTests(unittest.TestCase):
    def test_collector_checks_start_path_and_exit(self):
        collector = Collector(self.library)
        before = uptime_ns()
        with subprocess.Popen([str(SLEEP), "10"]) as child:
            try:
                target = Target(child.pid, SLEEP, before)
                measured = target.sample(collector)
                self.assertEqual(measured["status"], "ok")
                self.assertGreater(measured["physicalFootprintBytes"], 0)
                self.assertEqual(collector.read(child.pid, Path("/bin/echo"))["status"], "executable-mismatch")
                self.assertEqual(collector.read(child.pid, SLEEP, target.start_ticks + 1)["status"], "pid-reused")
            finally:
                child.terminate()
            child.wait(timeout=2)
            self.assertEqual(target.sample(collector)["status"], "missing")

    def test_resource_alignment_rejects_missing_tick_and_restart(self):
        def process(pid, footprint):
            return {"pid": pid, "startTicks": pid, "incarnation": str(pid), "status": "ok",
                    "physicalFootprintBytes": footprint, **dict.fromkeys(COUNTERS, 0)}

        ticks = [{"sequence": index, "beginNs": index * 10, "endNs": index * 10 + 3,
                  "app": {**process(1, app), "sampleBeginNs": index * 10, "sampleEndNs": index * 10 + 1},
                  "service": {**process(2, service), "sampleBeginNs": index * 10 + 2, "sampleEndNs": index * 10 + 3}}
                 for index, (app, service) in enumerate([(10, 70), (80, 5), (30, 40)], 1)]
        measured = resources(ticks, [], 0, 40, 10, "xpc", COUNTERS)
        self.assertEqual(measured["aligned"]["sampledPeakFootprintBytes"], 85)
        self.assertEqual(measured["aligned"]["peakTick"], 2)
        self.assertEqual(resources(ticks[::2], [], 0, 40, 10, "xpc", COUNTERS)["status"], "incomplete")
        ticks[1]["service"].update(status="missing")
        ticks[2]["service"].update(pid=3, startTicks=3, incarnation="3")
        measured = resources(ticks, [], 0, 40, 10, "xpc", COUNTERS)
        self.assertEqual(measured["status"], "incomplete")
        self.assertEqual(len(measured["processes"]["service"]["identities"]), 2)
        self.assertNotIn("aligned", measured)

    def test_cpu_format_preserves_legacy_replay_and_rejects_mixed_samples(self):
        legacy = dict(status="ok", **dict.fromkeys(LEGACY_CPU_COUNTERS, 7))
        corrected = dict(status="ok", **dict.fromkeys(CPU_COUNTERS, 292))
        self.assertEqual(cpu_format([legacy]), (LEGACY_CPU_COUNTERS, "legacy-mach-ticks"))
        self.assertEqual(cpu_format([corrected]), (CPU_COUNTERS, CPU_TIME_UNIT))
        with self.assertRaisesRegex(ValueError, "mixed or missing process CPU counter fields"):
            cpu_format([legacy, corrected])
        with self.assertRaisesRegex(ValueError, "mixed or missing process CPU counter fields"):
            cpu_format([{**legacy, **corrected}])

    def run_mock(self, mode):
        directory = self.output / mode
        directory.mkdir()
        steps = copy.deepcopy(STEPS)
        if mode == "xpc":
            steps += [{"scenario": "disconnect", "command": "disconnect", "httpRequests": 0},
                      {"scenario": "recover", "command": "recover", "httpRequests": 2}]
        spec = {"cadenceMs": 40, "actionTimeoutMs": 5_000, "startupCondition": "fresh", "steps": steps}
        product.write_json(directory / "profile.json", spec)
        profile = product.inspect_profile(spec, mode)
        product.LAUNCHER = SELF
        # Xcode's Python launcher execs the copy in Python.app. Query only our
        # own process to obtain the executable the mock will run.
        path = ctypes.create_string_buffer(4096)
        self.assertGreater(ctypes.CDLL("/usr/lib/libproc.dylib").proc_pidpath(os.getpid(), path, len(path)), 0)
        executable = Path(os.fsdecode(path.value))
        args = SimpleNamespace(mode=mode, runtime="swift", server=self.server, app=executable)
        arm = product.Arm(directory, args, executable, SLEEP, Collector(self.library), profile)
        with subprocess.Popen([str(SLEEP), "10"]) as unrelated:
            try:
                arm.run()
                self.assertIsNone(unrelated.poll())
            finally:
                unrelated.terminate()
        result = product.summarize_arm(directory, directory, profile)
        self.assertEqual(result["issues"], [])
        self.assertEqual(result["actions"]["startup"]["traffic"]["decodedResponseBytes"], 49_863)
        self.assertEqual(result["windows"]["idle"]["traffic"]["httpRequestCount"], 0)
        self.assertEqual(result["windows"]["idle"]["status"], "measured")
        self.assertEqual(result["processCpuTimeUnit"], CPU_TIME_UNIT)
        aligned = result["windows"]["idle"]["aligned"]
        self.assertTrue(set(COUNTERS) <= aligned.keys())
        self.assertTrue(aligned.keys().isdisjoint(LEGACY_CPU_COUNTERS))
        self.assertIsNone(result["actions"]["status"]["usefulNs"])
        replay = directory / "replay"
        replay.mkdir()
        replayed = product.summarize_arm(directory, replay, spec, directory / "summary.json")
        self.assertEqual(result, replayed)
        return result

    def test_drives_and_replays_both_modes(self):
        initial = self.run_mock("in-process")
        self.assertEqual(initial["ipc"]["status"], "inapplicable")
        self.assertEqual(initial["windows"]["idle"]["processes"]["service"]["status"], "inapplicable")
        xpc = self.run_mock("xpc")
        quiet, restart = (xpc["actions"][name]["recovery"] for name in ("disconnect", "recover"))
        self.assertEqual(quiet["oldPeer"]["servicePID"], quiet["newPeer"]["servicePID"])
        self.assertNotEqual(quiet["oldPeer"]["connectionID"], quiet["newPeer"]["connectionID"])
        self.assertNotEqual(restart["oldPeer"]["servicePID"], restart["newPeer"]["servicePID"])
        self.assertEqual(xpc["ipc"]["phases"]["recover"]["serviceToApp"]["encodedBytes"], 64)

    def test_traffic_rejects_missing_denied_and_incomplete_records(self):
        path = self.output / "incomplete.log"
        path.touch()
        receipt = {"fixtureURL": "http://127.0.0.1:1234", "clock": CLOCK, "launchMonotonicNs": 100}
        with self.assertRaisesRegex(ValueError, "missing or mismatched fixture diagnostics"):
            read_traffic(path, receipt)
        records = [
            {"kind": "ready", "schemaVersion": 1, "clock": CLOCK, "baseURL": receipt["fixtureURL"], "monotonicNs": 10},
            {"kind": "start", "id": "1", "method": "POST", "operation": "unclassified", "page": "first",
             "shapeSHA256": "", "monotonicNs": 101, "peerIsLoopback": True},
            {"kind": "response", "id": "1", "monotonicNs": 103, "statusCode": 401, "decodedResponseBytes": 0},
            {"kind": "start", "id": "2", "method": "GET", "operation": "synthetic", "page": "first",
             "shapeSHA256": "52", "monotonicNs": 104, "peerIsLoopback": True},
        ]
        path.write_text("".join(PREFIX + json.dumps(row) + "\n" for row in records), encoding="utf-8")
        _, issues = read_traffic(path, receipt)
        self.assertIn("status 401", issues[0])
        self.assertIn("without a response: 2", issues[1])


if __name__ == "__main__":
    if "--mock" in sys.argv:
        sys.exit(mock_app(*sys.argv[2:]))
    if "--app" in sys.argv:
        sys.exit(mock_launcher())
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("collector", "server", "output"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    args = parser.parse_args()
    ProductTests.library, ProductTests.server, ProductTests.output = args.collector, args.server, args.output
    ProductTests.output.mkdir()
    unittest.main(argv=[__file__, "-v"])
