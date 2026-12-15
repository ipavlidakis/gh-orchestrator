#!/usr/bin/env python3
"""Replay the shared read-policy fixture against the Rust-only Cargo example."""
import argparse
import base64
import hashlib
import json
import subprocess
from email.utils import parsedate_to_datetime
from pathlib import Path
from urllib.parse import urlsplit


FIXTURE = (
    Path(__file__).resolve().parents[2]
    / "Packages/GitHubCore/Tests/GitHubCoreTests/Fixtures/BackendReadPolicyParity/scenarios.json"
)
CACHE_FIELDS = ("etag", "last-modified", "cache-control", "vary")
QUOTA_FIELDS = ("resource", "used", "remaining", "limit", "reset")


def hex_text(value):
    return "-" if value is None else value.encode("utf-8").hex()


def text(encoded):
    return None if encoded == "-" else bytes.fromhex(encoded).decode("utf-8")


def classify_fixture_limit(method, status, document, headers, at_ms):
    """Translate synthetic wire inputs into typed Rust transport metadata."""
    graph_errors = (document.get("errors") or []) if method == "POST" and status == 200 else []
    if not graph_errors and status not in (403, 429):
        return None
    message = " ".join(error["message"] for error in graph_errors if error.get("message"))
    if not graph_errors:
        message = document.get("message", "")
    codes = set()
    for error in graph_errors:
        extensions = error.get("extensions") or {}
        codes.update(
            code.upper()
            for code in (error.get("type"), extensions.get("type"), extensions.get("code"))
            if code
        )

    wording = message.lower()
    exhausted = headers.get("x-ratelimit-remaining") == "0"
    retry = headers.get("retry-after")
    if retry is not None:
        retry = (
            at_ms + int(retry) * 1000
            if retry.isdecimal()
            else int(parsedate_to_datetime(retry).timestamp() * 1000)
        )
    secondary = (
        "SECONDARY_RATE_LIMITED" in codes
        or "secondary rate limit" in wording
        or "abuse detection" in wording
    )
    permission_terms = ("permission", "resource not accessible", "forbidden", "allow list", "allowlist")
    if secondary:
        kind = "secondary"
    elif codes & {"RATE_LIMITED", "RATE_LIMIT_EXCEEDED"} or "rate limit exceeded" in wording:
        kind = "primary"
    elif graph_errors:
        return None
    elif status == 429:
        kind = "primary" if exhausted else "secondary"
    elif any(term in wording for term in permission_terms):
        return None
    elif exhausted:
        kind = "primary"
    elif retry is not None:
        kind = "secondary"
    else:
        return None

    reset = headers.get("x-ratelimit-reset") if exhausted or kind == "primary" else None
    reset_ms = int(reset) * 1000 if reset else None
    deadlines = [deadline for deadline in (retry, reset_ms) if deadline is not None]
    deadline = max(at_ms, max(deadlines, default=at_ms + 60_000))
    message = message or "GitHub temporarily rate limited this request."
    return kind, headers.get("x-ratelimit-resource"), deadline, message


class FixtureTransport:
    def __init__(self, process, fixture):
        self.process = process
        self.fixture = fixture
        self.limit_messages = {}

    def command(self, *fields):
        self.process.stdin.write("\t".join(map(str, fields)) + "\n")
        self.process.stdin.flush()

    def event(self):
        line = self.process.stdout.readline()
        if not line:
            raise ValueError("Rust fixture executable ended before reporting an outcome")
        return line.rstrip("\n").split("\t")

    def reply(self, call, response_id):
        response = self.fixture["responses"][response_id]
        status = response["status"]
        wire = response["body"].encode("utf-8")
        document = json.loads(wire) if wire else {}
        headers = {name.lower(): value.strip() for name, value in response.get("headers", {}).items()}
        quota = {
            field: value if field == "resource" else int(value)
            for field in QUOTA_FIELDS
            if (value := headers.get("x-ratelimit-" + field)) is not None
        }
        limit = classify_fixture_limit(call["method"], status, document, headers, call["atMs"])
        if limit:
            kind, resource, deadline, message = limit
            key = self.limit_key(call["scope"], call["origin"], call["method"], kind, status, resource, deadline)
            self.limit_messages[key] = message
        else:
            kind, resource, deadline = "-", None, "-"
        self.command(
            "reply", status, wire.hex(),
            *(hex_text(headers.get(field)) for field in CACHE_FIELDS),
            kind, hex_text(resource), deadline,
        )
        call.update(
            status=status,
            decodedResponseBytes=len(wire),
            responseBodyBase64=base64.b64encode(wire).decode("ascii"),
            quota=quota,
        )
        return document

    @staticmethod
    def limit_key(scope, origin, method, kind, status, resource, deadline):
        return scope, origin, method if kind == "primary" else None, kind, status, resource, deadline

    def result(self, step, method, fields, last_document):
        code, *values = fields
        if code == "ok":
            document = json.loads(bytes.fromhex(values[0]))
            user = document["data"]["viewer"] if method == "POST" else document
            return {"code": "user", "login": user["login"]}
        if code == "invalidResponse":
            return {"code": code, "message": "GitHub returned 304 without a cached representation."}
        if code == "httpFailure":
            return {"code": code, "status": int(values[0]), "message": last_document["message"]}
        if code == "rateLimited":
            kind, status, encoded, deadline = values
            status, resource, deadline = int(status), text(encoded), int(deadline)
            key = self.limit_key(step["scope"], self.fixture["origin"], method, kind, status, resource, deadline)
            result = {
                "code": code, "status": status, "message": self.limit_messages[key],
                "rateKind": kind, "retryAt": deadline // 1000,
            }
            if resource is not None:
                result["resource"] = resource
            return result
        return {"code": code}


def run_step(transport, scenario, step, at_ms, transcript):
    graph = step["kind"] == "graphQL"
    method = "POST" if graph else "GET"
    body = json.dumps(transport.fixture["graphQL"]) if graph else None
    transport.command(
        "step", at_ms, step["scope"], method, hex_text(step["target"]),
        hex_text(body), int(step.get("invalidateAuthenticated", False)),
    )
    report = {"version": 1, "scenario": scenario, "step": step["id"], "sleepsMs": [], "calls": []}
    audit = {"scenario": scenario, "step": step["id"], "enteredOwners": [], "attemptOwners": []}
    response_inputs = iter(step["replies"])
    last_document = {}
    while True:
        event = transport.event()
        transcript.write(json.dumps({"scenario": scenario, "step": step["id"], "event": event}) + "\n")
        event_kind, *fields = event
        if event_kind == "enter":
            owner, clock = fields
            audit["enteredOwners"].append(owner)
            report["startedAtMs"] = int(clock)
        elif event_kind == "attempt":
            owner, clock, scope, sent_method, origin, target, header, validator, body = fields
            audit["attemptOwners"].append(owner)
            call = {
                "atMs": int(clock), "origin": text(origin), "scope": scope, "method": sent_method,
                "target": text(target), "validators": {} if header == "-" else {header: text(validator)},
            }
            if body != "-":
                call["graphQL"] = json.loads(text(body))
            reply = next(response_inputs, None)
            if reply is None:
                raise ValueError(f"{scenario}/{step['id']} sent unexpected HTTP work")
            last_document = transport.reply(call, reply["response"])
            report["calls"].append(call)
        elif event_kind == "sleep":
            deadline = int(fields[0])
            report["sleepsMs"].append(deadline - at_ms)
            at_ms = deadline
            transport.command("wake", at_ms)
        elif event_kind == "result":
            if next(response_inputs, None) is not None:
                raise ValueError(f"{scenario}/{step['id']} omitted an HTTP attempt")
            owner, clock, *outcome = fields
            audit["completedOwner"] = owner
            report["finishedAtMs"] = int(clock)
            report["result"] = transport.result(step, method, outcome, last_document)
            report["httpRequestCount"] = len(report["calls"])
            report["decodedResponseBytes"] = sum(call["decodedResponseBytes"] for call in report["calls"])
            return report, audit
        else:
            raise ValueError(f"unknown Rust observation {event_kind}")


def run(binary, output):
    fixture = json.loads(FIXTURE.read_bytes())
    if fixture["version"] != 1:
        raise ValueError("Rust replay expects read-policy fixture version 1")
    origin = urlsplit(fixture["origin"])
    audit_steps = []
    output.mkdir(parents=True, exist_ok=True)
    report_path = output / "rust-read-policy.jsonl"
    transcript_path = output / "rust-events.jsonl"
    with report_path.open("w", encoding="utf-8") as report, transcript_path.open("w", encoding="utf-8") as transcript:
        for scenario in fixture["scenarios"]:
            clock = fixture["clockEpoch"] * 1000
            policy = fixture["policies"][scenario["policy"]]
            command = [
                binary, origin.scheme, origin.hostname, "-" if origin.port is None else str(origin.port),
                str(policy["maximumCachedResponses"]), str(policy["maximumCachedBytes"]),
                str(policy["cacheLifetime"]),
                "-" if policy["maximumRetryDelay"] is None else str(policy["maximumRetryDelay"]),
            ]
            with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as process:
                transport = FixtureTransport(process, fixture)
                try:
                    for step in scenario["steps"]:
                        clock += step.get("advanceSeconds", 0) * 1000
                        observation, audit = run_step(transport, scenario["id"], step, clock, transcript)
                        clock = observation["finishedAtMs"]
                        audit_steps.append(audit)
                        report.write(json.dumps(observation, sort_keys=True) + "\n")
                finally:
                    process.stdin.close()
            if process.returncode:
                raise ValueError(f"Rust fixture executable failed for {scenario['id']}")

    audit = {
        "version": 1,
        "reportSHA256": hashlib.sha256(report_path.read_bytes()).hexdigest(),
        "fallbackGuard": "rustOnlyTarget",
        "swiftEntries": [],
        "steps": audit_steps,
    }
    (output / "ownership.json").write_text(json.dumps(audit, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixture_binary", type=Path)
    parser.add_argument("output_directory", type=Path)
    args = parser.parse_args()
    run(args.fixture_binary.resolve(), args.output_directory)
