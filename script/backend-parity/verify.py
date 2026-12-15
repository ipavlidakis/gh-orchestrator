"""Verify language-neutral observations against the frozen Swift conformance fixtures."""

import argparse
import base64
import hashlib
import io
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import dashboard_parity as dashboard

DIRECTORY = Path(__file__).resolve().parent
READ_POLICY_FIXTURE = dashboard.FIXTURE.parent / "BackendReadPolicyParity" / "scenarios.json"
QUOTA_FIELDS = ("resource", "used", "remaining", "limit", "reset")


def reject_duplicate_keys(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate JSON key {key!r}")
        result[key] = value
    return result


def reject_nonfinite(value):
    raise ValueError(f"non-finite JSON value {value}")


def parse(text):
    return json.loads(text, object_pairs_hook=reject_duplicate_keys, parse_constant=reject_nonfinite)


def observations(raw, name):
    samples = {}
    for index, line in enumerate(io.StringIO(raw.decode("utf-8")), start=1):
        try:
            sample = parse(line)
            label = (sample["scenario"], sample["step"])
            if any(type(part) is not str or not part for part in label):
                raise ValueError("scenario and step must be nonempty strings")
            if label in samples:
                raise ValueError(f"duplicate observation for {'/'.join(label)}")
            samples[label] = sample
        except (ValueError, KeyError, TypeError) as error:
            raise ValueError(f"{name}:{index}: {error}") from error
    return samples


def verify_step_manifest(expected_labels, samples):
    if len(set(expected_labels)) != len(expected_labels):
        raise ValueError("duplicate scenario/step labels in fixture")
    dashboard.require_equal("observation manifest", sorted(expected_labels), sorted(samples))
    for scenario in dict.fromkeys(scenario for scenario, _ in expected_labels):
        expected = [step for name, step in expected_labels if name == scenario]
        seen = [step for name, step in samples if name == scenario]
        dashboard.require_equal(f"{scenario} step order", expected, seen)


def verify_dashboard(samples):
    fixture = dashboard.load("scenarios.json")
    results = dashboard.load("results.json")
    traffic = dashboard.load("traffic.json")
    wire = parse((DIRECTORY / "dashboard-wire.json").read_text(encoding="utf-8"))
    wire_labels = {(wire["scenario"], step) for step in wire["steps"]}
    dashboard.require_equal("dashboard fixture version", 1, fixture["version"])
    scenario_ids = [case["id"] for case in fixture["scenarios"]]
    dashboard.require_equal("dashboard traffic scenarios", sorted(scenario_ids), sorted(traffic))
    labels = [(case["id"], step["id"]) for case in fixture["scenarios"] for step in case["steps"]]
    verify_step_manifest(labels, samples)
    if not wire_labels or not wire_labels.issubset(samples):
        raise ValueError("missing pinned dashboard wire steps")

    summaries = []
    for case in fixture["scenarios"]:
        scenario = case["id"]
        dashboard.require_equal(
            f"{scenario} dashboard traffic steps",
            sorted(step["id"] for step in case["steps"]), sorted(traffic[scenario]),
        )
        for step in case["steps"]:
            key = (scenario, step["id"])
            label = "/".join(key)
            sample = samples[key]
            expected = traffic[scenario][step["id"]]
            dashboard.require_equal(f"{label} report version", fixture["version"], sample["version"])
            summaries.append(dashboard.check_step(label, sample, expected, results[expected["result"]]))
            if key in wire_labels:
                dashboard.require_equal(f"{label} exact ordered wire digests", wire["wireDigests"], sample.get("wireDigests"))
    print(f"Verified {len(labels)} dashboard steps in {len(scenario_ids)} scenarios")
    print(f"{'Scenario/step':50} {'HTTP':>4} {'Bytes':>8} {'Elapsed ms':>10}   Synthetic quota (cumulative)")
    print("\n".join(summaries))


def expected_policy_call(fixture, step, reply, started_at):
    response = fixture["responses"][reply["response"]]
    body = response["body"].encode("utf-8")
    headers = {name.lower(): value for name, value in response.get("headers", {}).items()}
    quota = {}
    for name in QUOTA_FIELDS:
        if (value := headers.get(f"x-ratelimit-{name}")) is not None:
            quota[name] = value if name == "resource" else int(value)
    graph_ql = step["kind"] == "graphQL"
    call = {
        "atMs": started_at + reply.get("afterMs", 0),
        "origin": fixture["origin"],
        "scope": step["scope"],
        "method": "POST" if graph_ql else "GET",
        "target": step["target"],
        "validators": reply.get("validators", {}),
        "status": response["status"],
        "decodedResponseBytes": len(body),
        "responseBodyBase64": base64.b64encode(body).decode("ascii"),
        "quota": quota,
    }
    if graph_ql:
        call["graphQL"] = fixture["graphQL"]
    return call


def expected_policy_samples(fixture):
    dashboard.require_equal("read policy fixture version", 1, fixture["version"])
    for case in fixture["scenarios"]:
        virtual_ms = fixture["clockEpoch"] * 1000
        for step in case["steps"]:
            virtual_ms += step.get("advanceSeconds", 0) * 1000
            started_at = virtual_ms
            sleeps = step.get("sleepsMs", [])
            virtual_ms += sum(sleeps)
            calls = [expected_policy_call(fixture, step, reply, started_at) for reply in step["replies"]]
            label = (case["id"], step["id"])
            yield label, {
                "version": fixture["version"],
                "scenario": label[0],
                "step": label[1],
                "result": step["result"],
                "startedAtMs": started_at,
                "finishedAtMs": virtual_ms,
                "sleepsMs": sleeps,
                "calls": calls,
                "httpRequestCount": len(calls),
                "decodedResponseBytes": sum(call["decodedResponseBytes"] for call in calls),
            }


def verify_read_policy(samples):
    fixture = parse(READ_POLICY_FIXTURE.read_text(encoding="utf-8"))
    expected = list(expected_policy_samples(fixture))
    verify_step_manifest([label for label, _ in expected], samples)
    for label, want in expected:
        dashboard.require_equal("/".join(label), want, samples[label])
    print(f"Verified {len(expected)} read-policy steps in {len(fixture['scenarios'])} scenarios")


def verify_rust_ownership(raw_report, samples, audit):
    dashboard.require_equal("ownership version", 1, audit["version"])
    dashboard.require_equal("ownership report hash", hashlib.sha256(raw_report).hexdigest(), audit["reportSHA256"])
    if audit["fallbackGuard"] not in ("rustOnlyTarget", "swiftFailOnEntry"):
        raise ValueError("ownership evidence requires an active Swift fallback guard")
    dashboard.require_equal("Swift fallback entries", [], audit["swiftEntries"])

    steps = {}
    for step in audit["steps"]:
        label = (step["scenario"], step["step"])
        if label in steps:
            raise ValueError(f"duplicate ownership observation for {'/'.join(label)}")
        steps[label] = step
    verify_step_manifest(list(samples), steps)
    for label, sample in samples.items():
        dashboard.require_equal("/".join(label) + " Rust ownership", {
            "scenario": label[0],
            "step": label[1],
            "enteredOwners": ["rust"],
            "completedOwner": "rust",
            "attemptOwners": ["rust"] * len(sample["calls"]),
        }, steps[label])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("suite", choices=["dashboard", "read-policy"])
    parser.add_argument("report", type=Path, help="JSONL observations emitted by the adapter")
    parser.add_argument("--rust-ownership", type=Path, help="require Rust operation and attempt evidence from this audit")
    options = parser.parse_args()
    verify = verify_dashboard if options.suite == "dashboard" else verify_read_policy
    try:
        raw = options.report.read_bytes()
        samples = observations(raw, options.report.name)
        if options.rust_ownership is not None:
            audit = parse(options.rust_ownership.read_text(encoding="utf-8"))
            verify_rust_ownership(raw, samples, audit)
        verify(samples)
        if options.rust_ownership is not None:
            print(f"Verified Rust ownership for {len(samples)} steps")
    except (OSError, ValueError, KeyError, TypeError) as error:
        parser.exit(1, f"Backend parity failed: {error}\n")


if __name__ == "__main__":
    main()
