#!/usr/bin/env python3
"""Run paired offline backend commands and summarize their reported measurements."""

import argparse
from collections import defaultdict
from datetime import datetime, timezone
import hashlib
import json
import math
from pathlib import Path
import platform
import shlex
import statistics
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "Packages/GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity"
TERMINATION_GRACE_SECONDS = 5
PREFIX = {
    "parity": "DASHBOARD_PARITY ",
    "native": "GITHUB_REQUEST_BASELINE ",
    "metrics": "BACKEND_BENCHMARK ",
}
FIXTURE_METRICS = ("elapsedMs", "contentReadyMs", "httpRequestCount", "decodedResponseBytes")


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2, allow_nan=False) + "\n", encoding="utf-8")


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def native_traffic(rows):
    return {
        row["scenario"]: (
            row["httpRequestCount"], row["decodedResponseBytes"],
            sorted((call["operation"], call["statusCode"], call["decodedResponseBytes"], call["quota"]["resource"])
                   for call in row["requests"]),
            native_quota_at_phase_end(row["requests"]),
        )
        for row in rows
    }


def native_quota_at_phase_end(requests):
    # A conditional 304 observes the cumulative counter at completion without
    # advancing it. Its position among concurrent reads can change the multiset
    # of intermediate observations even when both arms use the same quota.
    ending_usage = {}
    for call in requests:
        quota = call["quota"]
        limit, used, remaining = quota["limit"], quota["used"], quota["remaining"]
        if not all(type(count) is int and count >= 0 for count in (limit, used, remaining)) or used + remaining != limit:
            raise ValueError(f"inconsistent fixture quota for {quota['resource']}")
        bucket = (quota["resource"], quota["unit"], limit, quota["resetEpochSeconds"])
        ending_usage[bucket] = max(ending_usage.get(bucket, 0), used)
    return ending_usage


def save_observations(log, raw, sample_format):
    prefix = PREFIX[sample_format]
    with log.open(encoding="utf-8", errors="replace") as source, raw.open("w", encoding="utf-8") as target:
        for line in source:
            if line.startswith(prefix):
                target.write(line[len(prefix):])


def run_command(command, log, timeout):
    with log.open("w", encoding="utf-8") as stream, subprocess.Popen(
        command, cwd=ROOT, stdout=stream, stderr=subprocess.STDOUT,
    ) as process:
        try:
            return process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            # Give the wrapper time to clean up its own app or service before
            # escalating. Both signals target only the direct command.
            process.terminate()
            try:
                process.wait(timeout=TERMINATION_GRACE_SECONDS)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
            raise


def measures(rows, sample_format):
    seen = set()
    measured = {}
    for row in rows:
        label = (row["scenario"], row.get("step", ""))
        if not label[0] or not all(isinstance(part, str) for part in label):
            raise ValueError(f"invalid scenario or step: {label!r}")
        if label in seen:
            raise ValueError(f"duplicate observation for {label}")
        seen.add(label)
        metrics = row["metrics"] if sample_format == "metrics" else {
            key: row[key] for key in FIXTURE_METRICS if key in row
        }
        if not isinstance(metrics, dict) or not metrics or (
            sample_format != "metrics" and "elapsedMs" not in metrics
        ):
            raise ValueError(f"missing measurements for {label}")
        for name, value in metrics.items():
            if type(value) not in (int, float) or not math.isfinite(value) or value < 0:
                raise ValueError(f"invalid measurement for {label}: {name}={value!r}")
            measured[(*label, name)] = value
    if not measured:
        raise ValueError("command produced no observations")
    return measured


def stats(values):
    ordered = sorted(values)
    return {
        "count": len(ordered),
        "min": ordered[0],
        "p50": statistics.median(ordered),
        "p95": ordered[math.ceil(0.95 * len(ordered)) - 1],
        "max": ordered[-1],
    }


def run(args):
    commands = {"a": shlex.split(args.a), "b": shlex.split(args.b)}
    if not all(commands.values()):
        raise ValueError("supply a command for each arm")
    expected_traffic = None
    coverage = None
    if args.native_reference:
        reference = [
            json.loads(line) for line in args.native_reference.read_text(encoding="utf-8").splitlines()
        ]
        coverage = set(measures(reference, args.format))
        expected_traffic = native_traffic(reference)

    output = args.output.resolve()
    output.mkdir()
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    write_json(output / "plan.json", {
        "version": 2,
        "lane": args.lane,
        "format": args.format,
        "pairs": args.pairs,
        "armTimeoutSeconds": args.arm_timeout,
        "commands": commands,
        "checkout": str(ROOT),
        "harnessRevision": revision,
        "harnessSHA256": digest(Path(__file__)),
        "host": {"machine": platform.machine(), "os": platform.platform()},
        "fixtureSHA256": {
            path.name: digest(path) for path in sorted(FIXTURE.iterdir()) if path.suffix in {".graphql", ".json"}
        },
        "nativeReference": {
            "path": str(args.native_reference.resolve()), "sha256": digest(args.native_reference),
        } if args.native_reference else None,
        "context": args.context,
    })

    samples = {"a": defaultdict(list), "b": defaultdict(list)}
    with (output / "order.jsonl").open("w", encoding="utf-8") as order:
        for pair in range(1, args.pairs + 1):
            for arm in ("ab" if pair % 2 else "ba"):
                stem = f"{pair:03d}-{arm}"
                log = output / f"{stem}.log"
                raw = output / f"{stem}.jsonl"
                print(f"Pair {pair}/{args.pairs}, arm {arm}: {log}", flush=True)
                order.write(json.dumps({
                    "pair": pair, "arm": arm, "startedUTC": datetime.now(timezone.utc).isoformat(),
                    "log": log.name, "observations": raw.name,
                }) + "\n")
                order.flush()
                try:
                    returncode = run_command(commands[arm], log, args.arm_timeout)
                except subprocess.TimeoutExpired as error:
                    raise ValueError(f"pair {pair}, arm {arm} timed out after {args.arm_timeout:g}s: {log}") from error
                finally:
                    save_observations(log, raw, args.format)
                if returncode:
                    raise ValueError(f"pair {pair}, arm {arm} failed with exit {returncode}: {log}")
                rows = [json.loads(line) for line in raw.read_text(encoding="utf-8").splitlines()]
                if args.format == "parity":
                    verification = output / f"{stem}-parity.log"
                    with verification.open("w", encoding="utf-8") as stream:
                        comparator = subprocess.run(
                            [sys.executable, str(ROOT / "script/dashboard_parity.py"), str(raw)],
                            stdout=stream, stderr=subprocess.STDOUT,
                        )
                    if comparator.returncode:
                        raise ValueError(f"dashboard parity failed: {verification}")
                if args.format == "native" and native_traffic(rows) != expected_traffic:
                    raise ValueError(f"native traffic differs from the reference: {raw}")
                measured = measures(rows, args.format)
                if coverage is None:
                    coverage = set(measured)
                if set(measured) != coverage:
                    raise ValueError(f"measurement coverage changed: {raw}")
                for key, value in measured.items():
                    samples[arm][key].append(value)

    summary = []
    for scenario, step, metric in sorted(coverage):
        key = (scenario, step, metric)
        a, b = samples["a"][key], samples["b"][key]
        differences = [y - x for x, y in zip(a, b)]
        summary.append({
            "scenario": scenario, "step": step, "metric": metric,
            "a": stats(a), "b": stats(b), "pairedBMinusA": stats(differences),
            "pairedAbsoluteDifference": stats([abs(difference) for difference in differences]),
        })
    write_json(output / "summary.json", {"lane": args.lane, "measurements": summary})
    print(f"Saved {args.lane} summary to {output / 'summary.json'}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--a", required=True, help="quoted argv for the first local adapter")
    parser.add_argument("--b", required=True, help="quoted argv for the second local adapter")
    parser.add_argument("--output", type=Path, required=True, help="new directory inside the artifact run")
    parser.add_argument("--lane", choices=("smoke", "control", "comparison"), default="smoke")
    parser.add_argument("--pairs", type=int, help="defaults to 2 for smoke and 30 otherwise")
    parser.add_argument("--arm-timeout", type=float, default=120, metavar="SECONDS",
                        help="timeout for each arm command (default: 120 seconds)")
    parser.add_argument("--format", choices=tuple(PREFIX), default="parity")
    parser.add_argument("--native-reference", type=Path, help="trusted #41 request JSONL for native traffic checks")
    parser.add_argument("--context", help="record adapter revisions, toolchain, signing, settings and measurement conditions")
    args = parser.parse_args()
    if not math.isfinite(args.arm_timeout) or args.arm_timeout <= 0:
        parser.error("--arm-timeout must be a positive finite number of seconds")
    minimum = 1 if args.lane == "smoke" else 30
    if args.pairs is None:
        args.pairs = 2 if args.lane == "smoke" else 30
    if args.pairs < minimum:
        parser.error(f"{args.lane} requires at least {minimum} pairs")
    if args.lane != "smoke" and not args.context:
        parser.error("record the measurement conditions with --context")
    if (args.format == "native") != (args.native_reference is not None):
        parser.error("--native-reference is required for native format only")
    try:
        run(args)
    except (OSError, ValueError, TypeError, KeyError, subprocess.SubprocessError) as error:
        parser.exit(1, f"Backend benchmark failed: {error}\n")


if __name__ == "__main__":
    main()
