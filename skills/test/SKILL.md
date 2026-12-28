---
name: test
description: Verify GHOrchestrator behavior with Rust, Swift or macOS fixture checks, diagnose a test failure, or collect UI evidence.
---

# Test

Read the [shared workflow](../common.md) and select the lane in [macOS checks](references/macos-checks.md).

1. Map each acceptance condition to the smallest check that can fail if behavior regresses. Check the plan for required commands and use the exact candidate checkout.
2. Use package fixtures and injected dependencies in the owning Rust or Swift graph to exercise GitHub responses, credentials, pagination, rate limiting, and timing. Use the app lane for UI, window lifecycle, signing or entitlements, and package integration.
3. For visible changes, exercise the affected state and collect [UI evidence](references/macos-checks.md#render-fixture). Compare equivalent scenarios with matching fixture data, appearance, and window dimensions.
4. Inspect the executed case count, failures, and skipped tests. For intermittent failures, record the original result, isolate the failure, and report any rerun separately.

Use isolated settings and GitHub fixtures for mutation paths such as merges, comments, and Actions reruns. Check for explicit scope before using a live account. Keep private repository details, and tokens out of captures and logs.
