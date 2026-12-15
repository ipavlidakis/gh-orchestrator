"""Regression controls for the conformance verifier, independent of an adapter."""

import base64
from contextlib import redirect_stdout
from copy import deepcopy
import hashlib
import io
import json
import unittest

import verify


def dashboard_samples():
    fixture = verify.dashboard.load("scenarios.json")
    results = verify.dashboard.load("results.json")
    traffic = verify.dashboard.load("traffic.json")
    wire = verify.parse((verify.DIRECTORY / "dashboard-wire.json").read_text(encoding="utf-8"))
    samples = {}
    for case in fixture["scenarios"]:
        for step in case["steps"]:
            label = (case["id"], step["id"])
            expected = traffic[label[0]][label[1]]
            sample = {
                "scenario": label[0],
                "step": label[1],
                "version": fixture["version"],
                "result": results[expected["result"]],
                "httpRequestCount": expected["httpRequestCount"],
                "decodedResponseBytes": expected["decodedResponseBytes"],
                "elapsedMs": 1,
                "calls": [verify.dashboard.expected_call(call) for call in expected["calls"]],
            }
            if label[0] == wire["scenario"] and label[1] in wire["steps"]:
                sample["wireDigests"] = deepcopy(wire["wireDigests"])
            samples[label] = sample
    return samples


class BackendParityVerifierTests(unittest.TestCase):
    def assert_rejects_changes(self, check, samples, changes):
        for label, path, replacement, reason in changes:
            with self.subTest(label=label, path=path, reason=reason):
                changed = deepcopy(samples)
                value = changed[label]
                for part in path[:-1]:
                    value = value[part]
                value[path[-1]] = replacement
                with self.assertRaisesRegex(ValueError, reason):
                    check(changed)

    def test_dashboard_catches_false_success_and_traffic_parity(self):
        samples = dashboard_samples()
        cold = ("observed-100-cold-warm", "cold")
        replacement = samples["account-switch-in-flight", "reload"]["result"]
        with redirect_stdout(io.StringIO()):
            verify.verify_dashboard(samples)
        self.assert_rejects_changes(verify.verify_dashboard, samples, [
            (cold, ("result", "rows", 0, "title"), "Different title", "semantic result"),
            (cold, ("calls", 1, "variables", "cursor"), "wrong-page", "HTTP shape"),
            (cold, ("calls", 0, "quota", "used"), 99, "synthetic quota"),
            (cold, ("wireDigests", 1, "requestSHA256"), "0" * 64, "exact ordered wire digests"),
            (cold, ("wireDigests", 0, "responseSHA256"), "0" * 64, "exact ordered wire digests"),
            (("cancel-in-flight", "list"), ("result",), replacement, "cancel-in-flight/list semantic result"),
            (("account-switch-in-flight", "list"), ("result",), replacement, "account-switch-in-flight/list semantic result"),
            (("global-review-and-lazy-revisions", "changed-session"), ("result",), replacement, "changed-session semantic result"),
        ])

    def test_read_policy_catches_identical_result_with_changed_behavior(self):
        fixture = verify.parse(verify.READ_POLICY_FIXTURE.read_text(encoding="utf-8"))
        samples = dict(verify.expected_policy_samples(fixture))
        retry = ("short-graphql-primary-retry", "http-200-throttle-recovers-at-reset")
        deferred = ("secondary-cross-kind-deferral-and-resume", "graphql-blocked-by-rest-secondary")
        revalidated = ("validator-selection-and-304-refresh", "revalidate-with-last-modified")
        resumed = ("secondary-cross-kind-deferral-and-resume", "graphql-resumes-at-deadline")
        anonymous = ("authenticated-and-public-cache-partitions", "seed-public")
        with redirect_stdout(io.StringIO()):
            verify.verify_read_policy(samples)
        self.assert_rejects_changes(verify.verify_read_policy, samples, [
            (revalidated, ("calls", 0, "validators"), {}, "validators"),
            (revalidated, ("calls", 0, "quota", "remaining"), 42, "remaining"),
            (anonymous, ("calls", 0, "scope"), "authenticated", "scope"),
            (anonymous, ("calls", 0, "responseBodyBase64"),
             base64.b64encode(b'{"login":"intruder!"}').decode("ascii"), "responseBodyBase64"),
            (retry, ("calls", 1, "atMs"), 1001000, "atMs"),
            (retry, ("sleepsMs",), [1000], "sleepsMs"),
            (deferred, ("result", "retryAt"), 1059, "retryAt"),
            (deferred, ("calls",), [samples[resumed]["calls"][0]], "calls"),
        ])

    def test_missing_and_reordered_stateful_steps_fail(self):
        samples = dashboard_samples()
        cold_label = ("observed-100-cold-warm", "cold")
        cold = samples.pop(cold_label)
        with self.assertRaisesRegex(ValueError, "observation manifest"):
            verify.verify_dashboard(samples)
        samples[cold_label] = cold
        with self.assertRaisesRegex(ValueError, "step order"):
            verify.verify_dashboard(samples)

    def test_parser_rejects_ambiguous_evidence(self):
        valid = b'{"scenario":"test","step":"first"}\n'
        defects = [
            (valid * 2, "duplicate observation"),
            (b'{"scenario":"test","step":"first","step":"second"}', "duplicate JSON key"),
            (b'{"scenario":"test","step":"first","elapsedMs":NaN}', "non-finite JSON value"),
        ]
        for raw, reason in defects:
            with self.subTest(reason=reason), self.assertRaisesRegex(ValueError, reason):
                verify.observations(raw, "test.jsonl")

    def test_rust_ownership_requires_bound_evidence_for_no_http_and_wire_steps(self):
        raw = (
            b'{"scenario":"test","step":"deferred","calls":[]}\n'
            b'{"scenario":"test","step":"resumed","calls":[{}]}\n'
        )
        samples = verify.observations(raw, "test.jsonl")
        audit = {
            "version": 1,
            "reportSHA256": hashlib.sha256(raw).hexdigest(),
            "fallbackGuard": "rustOnlyTarget",
            "swiftEntries": [],
            "steps": [
                {"scenario": "test", "step": "deferred", "enteredOwners": ["rust"],
                 "completedOwner": "rust", "attemptOwners": []},
                {"scenario": "test", "step": "resumed", "enteredOwners": ["rust"],
                 "completedOwner": "rust", "attemptOwners": ["rust"]},
            ],
        }
        verify.verify_rust_ownership(raw, samples, audit)
        changes = [
            (("fallbackGuard",), "configuredRust", "fallback guard"),
            (("swiftEntries",), ["SwiftReadCoordinator"], "Swift fallback entries"),
            (("steps",), audit["steps"][1:], "observation manifest"),
            (("steps", 0, "enteredOwners"), ["swift"], "deferred Rust ownership"),
            (("steps", 0, "completedOwner"), "swift", "deferred Rust ownership"),
            (("steps", 1, "attemptOwners"), ["swift"], "resumed Rust ownership"),
            (("reportSHA256",), "0" * 64, "ownership report hash"),
        ]
        self.assert_rejects_changes(
            lambda reports: verify.verify_rust_ownership(raw, samples, reports["audit"]),
            {"audit": audit},
            [("audit", path, value, reason) for path, value, reason in changes],
        )


if __name__ == "__main__":
    unittest.main()
