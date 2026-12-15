"""Verify Rust collapsed listing requests against the #28 and pinned wire fixtures."""

import argparse
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import dashboard_parity as dashboard


def page_metadata(response):
    search = response["data"]["search"]
    info = search["pageInfo"]
    fields = [str(search["issueCount"]), str(info["hasNextPage"]).lower()]
    if (cursor := info.get("endCursor")) is not None:
        fields.append(cursor)
    return "\t".join(fields) + "\n"


def replay(executable, case, responses, expected=None, retire_account=False):
    source = (
        "".join(map(page_metadata, responses)) if expected is None
        else raw_input(expected, responses, retire_account)
    )
    result = subprocess.run(
        [str(executable), case["category"], str(case["pageSize"]), *case["repositories"]],
        input=source,
        encoding="utf-8",
        check=True,
        stdout=subprocess.PIPE,
    )
    calls = []
    lines = result.stdout.removesuffix("\n").split("\n") if result.stdout else []
    for line in lines:
        method, target, body = line.split(" ", 2)
        payload = json.loads(body)
        calls.append({
            "method": method,
            "target": target,
            "query": dashboard.graphql_shape(payload["query"]),
            "variables": payload["variables"],
            "body": body.encode("utf-8"),
        })
    return calls


def encode_response_fixture(response):
    # #28 encodes fixture response objects with Swift's sorted-key serialization.
    text = json.dumps(response, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    return text.replace("/", r"\/").encode("utf-8")


def raw_input(expected, responses, retire_account):
    # Rust retains the validated wire date spelling. The corpus stores seconds,
    # and its date values use whole-second UTC on the wire.
    if "rows" in expected:
        expected = dict(expected, rows=[row.copy() for row in expected["rows"]])
        for row in expected["rows"]:
            for key in ("createdAt", "updatedAt"):
                if key in row:
                    row[key] = datetime.fromtimestamp(row[key], timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    fixture = {"result": expected, "retireAccount": retire_account}
    bodies = [encode_response_fixture(item).decode("utf-8") for item in (fixture, *responses)]
    return "\n".join(bodies) + "\n"


def verify(executable, raw=False):
    cases = {case["id"]: case for case in dashboard.load("scenarios.json")["scenarios"]}
    traffic = dashboard.load("traffic.json")
    responses = dashboard.load("responses.json")
    results = dashboard.load("results.json")
    wire = json.loads(Path(__file__).with_name("dashboard-wire.json").read_bytes())
    listing_cases = list(cases) if raw else [
        wire["scenario"],
        "global-authored",
        "global-review-and-lazy-revisions",
        "observed-dedup-and-partial-denial",
        "observed-empty",
    ]
    verified_wire_steps = []
    checked = 0
    skipped = []
    for scenario in listing_cases:
        case = cases[scenario]
        for step in (step for step in case["steps"] if step["action"] == "list"):
            label = f"{scenario}/{step['id']}"
            replies = [responses[reply["body"]] for reply in step["replies"]]
            expected = traffic[scenario][step["id"]]
            typed = results[expected["result"]] if raw else None
            retire_account = step.get("during") == "switchAccount"
            # HTTP/throttle classification and in-flight cancellation are
            # upstream. Simulate logical retirement at the raw catalog boundary.
            if typed is not None and (
                typed.get("error", {}).get("code") in {"httpFailure", "rateLimited"}
                or step.get("during") == "cancel"
            ):
                skipped.append(label)
                continue
            calls = replay(executable, case, replies, typed, retire_account)
            dashboard.require_equal(f"{label} listing request count", expected["httpRequestCount"], len(calls))
            dashboard.require_equal(f"{label} fixture call count", len(expected["calls"]), len(calls))
            for index, (call, entry) in enumerate(zip(calls, expected["calls"])):
                fixture = dashboard.expected_call(entry)
                dashboard.require_equal(
                    f"{label} page {index + 1} request",
                    {field: fixture[field] for field in ("method", "target", "query", "variables")},
                    {field: value for field, value in call.items() if field != "body"},
                )
            pinned = scenario == wire["scenario"] and step["id"] in wire["steps"]
            if raw or pinned:
                bodies = [encode_response_fixture(reply) for reply in replies]
                dashboard.require_equal(
                    f"{label} fixture response bytes",
                    [entry["decodedResponseBytes"] for entry in expected["calls"]],
                    list(map(len, bodies)),
                )
            if pinned:
                dashboard.require_equal(f"{label} pinned wire digests", wire["wireDigests"], [
                    {"requestSHA256": hashlib.sha256(call["body"]).hexdigest(),
                     "responseSHA256": hashlib.sha256(body).hexdigest()}
                    for call, body in zip(calls, bodies)
                ])
                verified_wire_steps.append(step["id"])
            print(f"{label}: {len(calls)} collapsed listing requests")
            checked += 1
    dashboard.require_equal("pinned dashboard wire steps", wire["steps"], verified_wire_steps)
    if raw:
        print(f"Verified {checked} raw dashboard listing steps with exact typed results")
        print(f"Upstream read admission ({len(skipped)} steps): {', '.join(skipped)}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--raw", action="store_true", help="Replay raw response bytes and verify typed results")
    options = parser.parse_args()
    verify(options.executable.resolve(), options.raw)
