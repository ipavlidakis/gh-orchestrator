"""Compare an adapter's JSONL observations with the versioned dashboard fixtures."""

import difflib
import json
import math
from pathlib import Path
import re
import sys

FIXTURE = (
    Path(__file__).resolve().parents[1]
    / "Packages/GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity"
)
GRAPHQL_TOKENS = re.compile(r"\.\.\.|[A-Za-z_][A-Za-z_0-9]*|-?[0-9]+|[^\s,]")


def load(name):
    return json.loads((FIXTURE / name).read_bytes())


def require_equal(label, expected, actual):
    expected_lines = json.dumps(expected, indent=2, sort_keys=True).splitlines()
    actual_lines = json.dumps(actual, indent=2, sort_keys=True).splitlines()
    if expected_lines != actual_lines:
        diff = difflib.unified_diff(expected_lines, actual_lines, fromfile="expected", tofile="actual")
        raise ValueError(f"{label}\n" + "\n".join(list(diff)[:40]))


def expected_call(entry):
    call = entry.copy()
    if "query" in call:
        name = call["query"]
        if name.startswith("listing-"):
            size = name.removeprefix("listing-")
            query = (FIXTURE / "listing.graphql").read_text().replace("PAGE_SIZE", size)
        else:
            query = (FIXTURE / f"{name}.graphql").read_text()
        call["query"] = graphql_shape(query)
    return call


def graphql_shape(query):
    # For these documents, whitespace and commas between GraphQL tokens are insignificant.
    return " ".join(GRAPHQL_TOKENS.findall(query))


def actual_call(entry):
    call = entry.copy()
    if "query" in call:
        call["query"] = graphql_shape(call["query"])
    return call


def by_endpoint(call):
    return call["method"], call["target"]


def check_step(label, sample, expected, result):
    require_equal(f"{label} semantic result", result, sample["result"])
    for key in ("httpRequestCount", "decodedResponseBytes"):
        require_equal(f"{label} {key}", expected[key], sample[key])

    # The two REST reads for external checks may start in either order. The stable
    # sort still compares each GraphQL call to its expected page or detail call.
    want = sorted((expected_call(call) for call in expected["calls"]), key=by_endpoint)
    seen = sorted((actual_call(call) for call in sample["calls"]), key=by_endpoint)
    require_equal(
        f"{label} HTTP shape, status and per-call decoded bytes",
        [{key: value for key, value in call.items() if key != "quota"} for call in want],
        [{key: value for key, value in call.items() if key != "quota"} for call in seen],
    )
    require_equal(
        f"{label} reported synthetic quota",
        [call["quota"] for call in want],
        [call["quota"] for call in seen],
    )
    elapsed = sample["elapsedMs"]
    if type(elapsed) not in (int, float) or not math.isfinite(elapsed) or elapsed < 0:
        raise ValueError(f"{label} has an invalid elapsed time")
    quota = ", ".join(
        f"{call['quota']['resource']} used={call['quota']['used']}" for call in seen
    ) or "none"
    return (
        f"{label:<50} {sample['httpRequestCount']:>4} {sample['decodedResponseBytes']:>8}"
        f" {elapsed:>10.2f}   {quota}"
    )


def verify(path):
    fixture = load("scenarios.json")
    results = load("results.json")
    traffic = load("traffic.json")
    require_equal("fixture version", 1, fixture["version"])
    scenario_ids = [case["id"] for case in fixture["scenarios"]]
    require_equal("traffic scenarios", sorted(scenario_ids), sorted(traffic))

    samples = {}
    with path.open(encoding="utf-8") as source:
        for line in source:
            sample = json.loads(line)
            label = (sample["scenario"], sample["step"])
            require_equal(f"{label} report version", fixture["version"], sample["version"])
            if label in samples:
                raise ValueError(f"Duplicate observation for {label}")
            samples[label] = sample

    expected_steps = []
    summaries = []
    for case in fixture["scenarios"]:
        scenario = case["id"]
        require_equal(f"{scenario} traffic steps", sorted(step["id"] for step in case["steps"]), sorted(traffic[scenario]))
        for step in case["steps"]:
            key = (scenario, step["id"])
            expected_steps.append(key)
            if key not in samples:
                raise ValueError(f"Missing observation for {key}")
            expected = traffic[scenario][step["id"]]
            summaries.append(check_step("/".join(key), samples[key], expected, results[expected["result"]]))
    require_equal("reported steps", sorted(expected_steps), sorted(samples))
    print(f"Verified {len(expected_steps)} steps in {len(scenario_ids)} scenarios")
    print(f"{'Scenario/step':50} {'HTTP':>4} {'Bytes':>8} {'Elapsed ms':>10}   Synthetic quota (cumulative)")
    print("\n".join(summaries))


if __name__ == "__main__":
    try:
        verify(Path(sys.argv[1]))
    except (OSError, ValueError, KeyError, TypeError, IndexError) as error:
        sys.exit(f"Dashboard parity failed: {error}")
