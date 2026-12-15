#!/usr/bin/env python3
"""Drive or replay one signed, fixture-only native product arm."""

import argparse
from contextlib import suppress
import json
import os
from pathlib import Path
import plistlib
import signal
import subprocess
import sys
import tempfile
import time

from fixture_traffic import loopback_url, nonnegative, read_traffic, require
from process_samples import CLOCK, CPU_TIME_UNIT, Collector, Target, uptime_ns
from summarize import summarize, verify_guard


SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))
from benchmark_backends import PREFIX, digest, write_json  # noqa: E402
sys.path.insert(0, str(SCRIPTS / "backend-fixture"))
from run_arm import launch as launch_owned  # noqa: E402

LAUNCHER = SCRIPTS / "backend-fixture/run_arm.py"
HELPER = Path("Contents/XPCServices/GHOrchestratorXPC.xpc/Contents/MacOS/GHOrchestratorXPC")
COMMANDS = {
    "dashboard", "refresh", "conversation", "checks", "firstPatch", "firstPatchProfile", "cachedPatchProfile",
    "conversationRefresh", "actionsExpanded",
    "actionsReexpanded", "dashboardCommentsExpanded", "disconnect", "recover", "status",
}


def load_json(path):
    return json.loads(path.read_text(encoding="utf-8"))


def jsonl(path):
    if not path.exists():
        return []
    with path.open(encoding="utf-8") as source:
        return [json.loads(line) for line in source if line.endswith("\n")]


def append(path, row):
    with path.open("a", encoding="utf-8") as stream:
        stream.write(json.dumps(row, allow_nan=False) + "\n")


def inspect_profile(profile, mode):
    cadence = profile["cadenceMs"]
    timeout = profile["actionTimeoutMs"]
    require(nonnegative(cadence) and cadence >= 20 and nonnegative(timeout) and timeout > 0,
            "supply a cadence of at least 20 ms and a positive action timeout")
    require(profile["startupCondition"] in ("fresh", "fresh-after-warmup"), "unknown startup condition")
    steps = profile["steps"]
    require(steps and steps[0].get("scenario") == "startup", "profile must start with the automatic startup action")
    actions, windows = [], []
    for step in steps:
        if "name" in step:
            name, duration = step["name"], step["durationMs"]
            require(isinstance(name, str) and name.isascii() and all(c.isalnum() or c in "_-" for c in name) and name,
                    "invalid window name")
            require(nonnegative(duration) and duration >= 4 * cadence, "window needs at least four sample intervals")
            windows.append(step)
            actions.extend(step.get("actions", []))
        else:
            actions.append(step)
    names = [action["scenario"] for action in actions] + [window["name"] for window in windows]
    require(len(names) == len(set(names)), "action and window names must be distinct")
    for action in actions:
        scenario, command = action["scenario"], action.get("command")
        require((scenario == "startup" and command is None) or (scenario in COMMANDS and command == scenario),
                f"unsupported probe action {scenario!r} / {command!r}")
        if scenario in ("disconnect", "recover"):
            require(mode == "xpc", f"{scenario} applies only to XPC")
        if scenario == "startup":
            action["startup"] = True
        if scenario in ("disconnect", "recover"):
            action["recovery"] = "quiet" if scenario == "disconnect" else "restart"
    for step in actions + windows:
        if "httpRequests" in step:
            require(nonnegative(step["httpRequests"]), "expected request count must be a nonnegative integer")
    return {**profile, "actions": actions, "windows": windows}


def verify_pins(args):
    pin = load_json(args.pin)
    app = args.app.resolve(strict=True)
    executable_dir = app / "Contents/MacOS"
    with (app / "Contents/Info.plist").open("rb") as stream:
        info = plistlib.load(stream)
    executable = (executable_dir / info["CFBundleExecutable"]).resolve(strict=True)
    helper = (app / HELPER).resolve(strict=True)
    require(executable.parent == executable_dir and helper == app / HELPER, "probe executable escaped the signed bundle")
    for key, file in (("appSHA256", executable), ("serviceSHA256", helper), ("serverSHA256", args.server)):
        require(pin[key] == digest(file), f"prebuilt artifact digest mismatch for {file}")
    require(pin.get("probeSource") and pin.get("probeTree"), "pin the signed probe source and tree")
    return pin, executable, helper


class Arm:
    def __init__(self, directory, args, executable, helper, collector, profile):
        self.directory = directory
        self.raw = directory / "arm"
        self.args = args
        self.executable = executable
        self.helper = helper
        self.collector = collector
        self.profile = profile
        self.cadence = profile["cadenceMs"] * 1_000_000
        self.timeout = profile["actionTimeoutMs"] * 1_000_000
        self.events = []
        self.event_offset = 0
        self.targets = {}
        self.sequence = 0
        self.children = []
        self.process = None
        self.receipt = None

    def refresh_events(self):
        with (self.raw / "events.jsonl").open(encoding="utf-8") as source:
            source.seek(self.event_offset)
            while line := source.readline():
                if not line.endswith("\n"):
                    break
                event = json.loads(line)
                self.events.append(event)
                self.event_offset = source.tell()
                if event["event"] == "fixtureGuard":
                    verify_guard(event, self.receipt)
                if event["event"] == "error":
                    raise ValueError(f"probe reported an error in {event.get('scenario')}")
                if event["event"] == "peer":
                    self.bind_peer(event)

    def bind_peer(self, event):
        require(self.args.mode == event["mode"] == "xpc" and event["appPID"] == self.receipt["appPID"]
                and isinstance(event["incarnation"], str) and event["incarnation"]
                and isinstance(event["connectionID"], str) and event["connectionID"], "invalid signing-gated peer marker")
        target = self.targets.get("service")
        if target is None or (target.pid, target.incarnation) != (event["servicePID"], event["incarnation"]):
            target = Target(event["servicePID"], self.helper, self.receipt["launchMonotonicNs"], event["incarnation"])
        row = dict(target.sample(self.collector), peerMonotonicNs=event["monotonicNs"], connectionID=event["connectionID"])
        append(self.directory / "peer-samples.jsonl", row)
        require(row["status"] == "ok", f"unverified probe service PID {target.pid}: {row['status']}")
        self.targets["service"] = target

    def tick(self):
        now = uptime_ns()
        if now < self.next_tick:
            return
        self.sequence += (now - self.next_tick) // self.cadence + 1
        scheduled = self.next_tick + ((now - self.next_tick) // self.cadence) * self.cadence
        self.next_tick = scheduled + self.cadence
        row = {"sequence": self.sequence, "scheduledNs": scheduled, "beginNs": now}
        for role in ("app", "service"):
            target = self.targets.get(role)
            row[role] = target.sample(self.collector) if target else {
                "status": "unannounced" if self.args.mode == "xpc" else "inapplicable",
            }
        row["endNs"] = uptime_ns()
        append(self.directory / "samples.jsonl", row)
        require(row["app"]["status"] == "ok", f"could not validate app PID: {row['app']['status']}")

    def wait(self, condition, deadline, label):
        while True:
            self.refresh_events()
            self.tick()
            if condition():
                return
            if self.process.poll() is not None:
                raise ValueError(f"probe exited during {label}: {self.process.returncode}")
            now = uptime_ns()
            require(now < deadline, f"timeout waiting for {label}")
            time.sleep(max(0, min(10_000_000, self.next_tick - now, deadline - now)) / 1e9)

    def marker(self, kind, scenario, deadline):
        match = lambda: next((row for row in reversed(self.events)
                              if row["event"] == kind and row.get("scenario") == scenario), None)
        self.wait(match, deadline, f"{scenario}/{kind}")
        return match()["monotonicNs"]

    def send(self, command):
        append(self.directory / "commands.jsonl", {"command": command, "monotonicNs": uptime_ns()})
        self.process.stdin.write(command + "\n")
        self.process.stdin.flush()

    def signal_verified_peer(self, target, number, reason):
        require(target.start_ticks, "helper was never verified")
        row = target.sample(self.collector)
        require(row["status"] == "ok", f"refusing to signal unverified helper: {row['status']}")
        before = uptime_ns()
        os.kill(target.pid, number)
        evidence = {**reason, "signal": int(number), "signalName": number.name,
                    "pid": target.pid, "startTicks": target.start_ticks,
                    "incarnation": target.incarnation, "executable": str(target.path), "monotonicNs": before,
                    "signalReturnedNs": uptime_ns()}
        append(self.directory / "signals.jsonl", evidence)
        return evidence

    def restart(self, scenario):
        target = self.targets.get("service")
        require(target is not None, "no signing-gated helper is available to restart")
        evidence = self.signal_verified_peer(target, signal.SIGKILL, {"restart": scenario})
        try:
            self.wait(lambda: target.sample(self.collector)["status"] in ("missing", "pid-reused"),
                      uptime_ns() + self.timeout, "old helper exit")
            evidence.update(oldProcessExited=True, exitObservedNs=uptime_ns())
        finally:
            append(self.directory / "commands.jsonl", evidence)

    def action(self, step):
        scenario = step["scenario"]
        if scenario == "recover":
            self.restart(scenario)
        if step.get("command"):
            self.send(step["command"])
        self.marker("complete", scenario, uptime_ns() + self.timeout)

    def window(self, step):
        name = step["name"]
        self.send(f"windowBegin {name}")
        begin = self.marker("windowBegin", name, uptime_ns() + self.timeout)
        end = begin + step["durationMs"] * 1_000_000
        for action in step.get("actions", []):
            self.action(action)
        if step.get("actions"):
            require(uptime_ns() <= end, f"{name} action overran the configured window")
        self.wait(lambda: uptime_ns() >= end, end, f"{name} window duration")
        self.send(f"windowEnd {name}")
        self.marker("windowEnd", name, uptime_ns() + self.timeout)

    def run(self):
        try:
            with (self.directory / "launcher.log").open("w", encoding="utf-8") as output:
                launcher_started = uptime_ns()
                runtime = self.args.runtime
                self.process = launch_owned(self.children, [sys.executable, str(LAUNCHER), "--server", str(self.args.server),
                    "--app", str(self.args.app), "--mode", self.args.mode, "--runtime", runtime, "--output", str(self.raw)],
                    stdin=subprocess.PIPE, stdout=output, stderr=subprocess.STDOUT, text=True)
                deadline = uptime_ns() + max(self.timeout, 20_000_000_000)
                while self.receipt is None:
                    require(self.process.poll() is None and uptime_ns() < deadline, "launcher did not produce its receipt")
                    try:
                        self.receipt = load_json(self.raw / "launch.json")
                    except (FileNotFoundError, json.JSONDecodeError):
                        time.sleep(0.01)
                started = self.receipt["launchMonotonicNs"]
                require(self.receipt["mode"] == self.args.mode and self.receipt.get("runtime", "swift") == runtime
                        and self.receipt["clock"] == CLOCK, "unexpected launch mode, runtime or clock")
                loopback_url(self.receipt["fixtureURL"])
                self.targets["app"] = Target(self.receipt["appPID"], self.executable, started)
                fixture = Target(self.receipt["fixturePID"], self.args.server.resolve(), launcher_started)
                self.check_fixture(fixture)
                self.next_tick = started
                self.wait(lambda: any(row["event"] == "fixtureGuard" for row in self.events),
                          uptime_ns() + self.timeout, "isolated loopback guard")
                for step in self.profile["steps"]:
                    if "name" in step:
                        self.window(step)
                    else:
                        self.action(step)
                self.check_fixture(fixture)
                self.send("quit")
                require(self.process.wait(timeout=3) == 0, "probe or launcher returned failure")
                self.refresh_events()
        finally:
            self.stop()

    def check_fixture(self, fixture):
        row = fixture.sample(self.collector)
        append(self.directory / "fixture-identity.jsonl", row)
        require(row["status"] == "ok", f"fixture server identity lost: {row['status']}")

    def stop(self):
        for process in self.children:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
            process.stdin.close()
        helper = self.targets.get("service")
        if helper and helper.start_ticks and helper.sample(self.collector)["status"] == "ok":
            with suppress(ProcessLookupError):
                self.signal_verified_peer(helper, signal.SIGTERM, {"cleanup": True})
                deadline = uptime_ns() + 500_000_000
                while helper.sample(self.collector)["status"] == "ok":
                    if uptime_ns() >= deadline:
                        self.signal_verified_peer(helper, signal.SIGKILL, {"cleanup": True})
                        break
                    time.sleep(0.01)


def compare_traffic(result, reference):
    require(not reference["issues"], "traffic reference has failed validation")
    for section in ("actions", "windows"):
        require(result[section].keys() == reference[section].keys(), f"traffic phase coverage differs in {section}")
        for name, row in result[section].items():
            observed, expected = row["traffic"], reference[section][name]["traffic"]
            if observed != expected:
                result["issues"].append(f"fixture traffic differs from reference for {name}")


def summarize_arm(source, output, profile, reference=None, failure=None):
    try:
        launch = load_json(source / "arm/launch.json")
        profile = inspect_profile(profile, launch["mode"])
        requests, issues = read_traffic(source / "arm/fixture.log", launch)
        result = summarize(launch, jsonl(source / "arm/events.jsonl"), jsonl(source / "samples.jsonl"),
                           jsonl(source / "peer-samples.jsonl"), requests, issues, jsonl(source / "commands.jsonl"), profile)
        if reference:
            compare_traffic(result, load_json(reference))
    except (OSError, KeyError, TypeError, ValueError) as error:
        result = {"schemaVersion": 1, "issues": [str(error)], "metrics": []}
    if failure:
        result["issues"].append(failure)
    result["rawDirectory"] = str(source)
    result["startupCondition"] = profile["startupCondition"]
    write_json(output / "summary.json", result)
    return result


def run_live(args, profile):
    profile = inspect_profile(profile, args.mode)
    pin, executable, helper = verify_pins(args)
    collector = Collector(args.collector)
    write_json(args.output / "provenance.json", {
        "pin": pin, "app": str(args.app.resolve()), "server": str(args.server.resolve()),
        "collector": str(args.collector.resolve()), "collectorSHA256": digest(args.collector),
        "processCpuTimeUnit": CPU_TIME_UNIT,
        "launcherSHA256": digest(LAUNCHER), "command": sys.argv,
    })
    stages = []
    if profile["startupCondition"] == "fresh-after-warmup":
        warmup = args.output / "warmup"
        warmup.mkdir()
        stages.append((warmup, {**profile, "steps": profile["steps"][:1], "startupCondition": "fresh"}, None))
    stages.append((args.output, profile, args.traffic_reference))
    for directory, stage, reference in stages:
        failure = None
        interrupted = False
        try:
            Arm(directory, args, executable, helper, collector, stage).run()
        except KeyboardInterrupt:
            failure, interrupted = "arm interrupted", True
        except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
            failure = str(error)
        result = summarize_arm(directory, directory, stage, reference, failure)
        if interrupted:
            raise KeyboardInterrupt
        require(not result["issues"], "; ".join(result["issues"]))
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="verb", required=True)
    live = sub.add_parser("run")
    live.add_argument("--mode", choices=("in-process", "xpc"), required=True)
    live.add_argument("--runtime", choices=("swift", "rust"), default="swift")
    for name in ("app", "server", "collector", "pin"):
        live.add_argument(f"--{name}", type=Path, required=True)
    replay = sub.add_parser("replay")
    replay.add_argument("--input", type=Path, required=True)
    live_output = live.add_mutually_exclusive_group(required=True)
    live_output.add_argument("--output", type=Path)
    live_output.add_argument("--output-root", type=Path, help="existing artifact directory for repeated arms")
    replay.add_argument("--output", type=Path, required=True)
    for command in (live, replay):
        command.add_argument("--profile", type=Path, required=True)
        command.add_argument("--traffic-reference", type=Path)
    args = parser.parse_args()
    if args.verb == "run" and args.runtime == "rust" and args.mode != "xpc":
        parser.error("The Rust runtime requires XPC mode")

    def interrupt(*_):
        raise KeyboardInterrupt

    os.umask(0o077)
    signal.signal(signal.SIGTERM, interrupt)
    try:
        profile = load_json(args.profile)
        if args.verb == "run" and args.output_root:
            args.output = Path(tempfile.mkdtemp(prefix=f"{args.mode}-", dir=args.output_root.resolve(strict=True)))
        else:
            args.output = args.output.resolve()
            args.output.mkdir(mode=0o700)
        print(f"Native product evidence: {args.output}", flush=True)
        write_json(args.output / "profile.json", profile)
        if args.verb == "run":
            result = run_live(args, profile)
        else:
            result = summarize_arm(args.input.resolve(), args.output, profile, args.traffic_reference)
            require(not result["issues"], "; ".join(result["issues"]))
        for row in result["metrics"]:
            print(PREFIX["metrics"] + json.dumps(row, allow_nan=False), flush=True)
    except KeyboardInterrupt:
        parser.exit(143, f"Product arm interrupted: {args.output}\n")
    except (OSError, TypeError, ValueError, KeyError, subprocess.SubprocessError) as error:
        parser.exit(1, f"Product arm failed: {error}\nEvidence: {args.output}\n")


if __name__ == "__main__":
    main()
