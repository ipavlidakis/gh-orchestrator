"""Verify Rust collapsed listing requests against the #28 and pinned wire fixtures."""

import argparse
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


def replay(executable, case, responses):
    result = subprocess.run(
        [str(executable), case["category"], str(case["pageSize"]), *case["repositories"]],
        input="".join(map(page_metadata, responses)),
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


def verify(executable):
    cases = {case["id"]: case for case in dashboard.load("scenarios.json")["scenarios"]}
    traffic = dashboard.load("traffic.json")
    responses = dashboard.load("responses.json")
    wire = json.loads(Path(__file__).with_name("dashboard-wire.json").read_bytes())
    listing_cases = [
        wire["scenario"],
        "global-authored",
        "global-review-and-lazy-revisions",
        "observed-dedup-and-partial-denial",
        "observed-empty",
    ]
    verified_wire_steps = []
    for scenario in listing_cases:
        case = cases[scenario]
        for step in (step for step in case["steps"] if step["action"] == "list"):
            label = f"{scenario}/{step['id']}"
            replies = [responses[reply["body"]] for reply in step["replies"]]
            expected = traffic[scenario][step["id"]]
            calls = replay(executable, case, replies)
            dashboard.require_equal(f"{label} listing request count", expected["httpRequestCount"], len(calls))
            dashboard.require_equal(f"{label} fixture call count", len(expected["calls"]), len(calls))
            for index, (call, entry) in enumerate(zip(calls, expected["calls"])):
                fixture = dashboard.expected_call(entry)
                dashboard.require_equal(
                    f"{label} page {index + 1} request",
                    {field: fixture[field] for field in ("method", "target", "query", "variables")},
                    {field: value for field, value in call.items() if field != "body"},
                )
            if scenario == wire["scenario"] and step["id"] in wire["steps"]:
                bodies = [encode_response_fixture(reply) for reply in replies]
                dashboard.require_equal(
                    f"{label} fixture response bytes",
                    [entry["decodedResponseBytes"] for entry in expected["calls"]],
                    list(map(len, bodies)),
                )
                dashboard.require_equal(f"{label} pinned wire digests", wire["wireDigests"], [
                    {"requestSHA256": hashlib.sha256(call["body"]).hexdigest(),
                     "responseSHA256": hashlib.sha256(body).hexdigest()}
                    for call, body in zip(calls, bodies)
                ])
                verified_wire_steps.append(step["id"])
            print(f"{label}: {len(calls)} collapsed listing requests")
    dashboard.require_equal("pinned dashboard wire steps", wire["steps"], verified_wire_steps)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    verify(parser.parse_args().executable.resolve())
