#!/usr/bin/env python3
"""Measure the shared fixture's warm panel key and first useful Pierre line markers."""

import argparse
import json
import math
import os
from pathlib import Path
import queue
import statistics
import subprocess
import threading
import time


class Fixture:
    def __init__(self, binary, output):
        self.events = queue.Queue()
        self.output = output
        self.environment = {
            "PATH": "/usr/bin:/bin",
            "HOME": str(output.parent / (output.stem + "-home")),
            "GHO_PROOF_APPEARANCE": "light",
            "GHO_PROOF_DRIVER": "1",
        }
        home = Path(self.environment["HOME"])
        (home / "Library" / "Preferences").mkdir(parents=True)
        self.environment["CFFIXED_USER_HOME"] = str(home)
        self.process = subprocess.Popen(
            [binary], env=self.environment, stdin=subprocess.PIPE, stderr=subprocess.PIPE,
            stdout=subprocess.DEVNULL, text=True, bufsize=1,
        )
        self.reader = threading.Thread(target=self.read, daemon=True)
        self.reader.start()

    def read(self):
        with self.output.open("x", encoding="utf-8") as log:
            for line in self.process.stderr:
                log.write(line)
                log.flush()
                timestamp, _, details = line.strip().partition(" ")
                if timestamp.isdecimal():
                    self.events.put((int(timestamp), details))
        self.events.put((0, "process-exited"))

    def wait(self, marker, seconds=12):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            try:
                timestamp, event = self.events.get(timeout=deadline - time.monotonic())
            except queue.Empty:
                break
            if event == marker or event.startswith(marker + " "):
                return timestamp
            if event in ("process-exited", "document-error"):
                raise RuntimeError(f"Fixture stopped at {event}. See {self.output}")
        raise TimeoutError(f"Missing {marker}. See {self.output}")

    def command(self, name):
        self.process.stdin.write(name + "\n")
        self.process.stdin.flush()

    def stop(self):
        if self.process.poll() is None:
            try:
                self.command("quit")
                self.process.wait(timeout=5)
            except (BrokenPipeError, subprocess.TimeoutExpired):
                self.process.terminate()
                self.process.wait(timeout=5)
        self.reader.join(timeout=2)


def useful_latency(fixture, workload):
    if workload == "reopen":
        fixture.command("open")
        start = fixture.wait("dashboard-requested")
        end = fixture.wait("dashboard-key")
        fixture.command("dismiss")
        fixture.wait("dashboard-dismissed")
    else:
        fixture.command("files")
        start = fixture.wait("viewer-requested")
        end = fixture.wait("useful-diff")
        fixture.command("close")
        fixture.wait("viewer-closed")
    return (end - start) / 1e6


def metrics(values):
    ordered = sorted(values)
    return {
        "p50_ms": statistics.median(values),
        "p95_ms": ordered[math.ceil(0.95 * len(values)) - 1],
        "min_ms": ordered[0],
        "max_ms": ordered[-1],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--a", type=Path, required=True, help="first app bundle")
    parser.add_argument("--b", type=Path, required=True, help="second app bundle or same app for A/A")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--pairs", type=int, default=30)
    parser.add_argument("--workload", choices=("reopen", "diff"), required=True)
    parser.add_argument("--source", required=True, help="verified source SHA")
    args = parser.parse_args()
    if args.pairs < 1:
        parser.error("--pairs must be positive")
    args.out.mkdir()
    rows = []
    for index in range(args.pairs):
        row = {}
        order = ("a", "b") if index % 2 == 0 else ("b", "a")
        for arm in order:
            bundle = getattr(args, arm)
            fixture = Fixture(bundle / "Contents" / "MacOS" / "ToolkitProof",
                              args.out / f"{index:02d}-{arm}.log")
            try:
                fixture.wait("dashboard-prewarmed")
                # Warm only the panel. Diff is measured in each fresh process and viewer.
                if args.workload == "reopen":
                    useful_latency(fixture, "reopen")
                time.sleep(0.2)
                row[arm] = useful_latency(fixture, args.workload)
            finally:
                fixture.stop()
        rows.append(row)
        with (args.out / "pairs.jsonl").open("a", encoding="utf-8") as stream:
            stream.write(json.dumps(row) + "\n")
    delta = [row["b"] - row["a"] for row in rows]
    outcome = {
        "source": args.source,
        "workload": args.workload,
        "pairs": len(rows),
        "a": metrics([row["a"] for row in rows]),
        "b": metrics([row["b"] for row in rows]),
        "paired_b_minus_a": metrics(delta),
        "max_absolute_paired_delta_ms": max(map(abs, delta)),
    }
    (args.out / "summary.json").write_text(json.dumps(outcome, indent=2) + "\n")
    print(json.dumps(outcome, indent=2))


if __name__ == "__main__":
    main()
