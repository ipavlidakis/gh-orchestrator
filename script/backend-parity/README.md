# Backend conformance fixtures

The first suites cover dashboard listing and lazy details, REST validation and cache retention, and shared throttle recovery. The [coverage map](coverage.md) links the remaining operations to their Swift reference fixtures and identifies gaps. This lane runs in process against Swift `7ad5ed264521433ec56fb53d48477adb92a89db4` (tree `5cbf315c1af8acf9f66be82f5f7051dedf866c5a`). The Swift XPC reference and signed runtime gates are in the [full migration plan](../../PLAN-rust-backend.md).

From the repository root, source the project artifact environment and run:

```sh
./script/backend-parity/verify_swift.sh
python3 -B script/backend-parity/test_verify.py -v
```

The first command requires macOS for the dashboard's CryptoKit wire hashes. It runs two SwiftPM tests with synthetic credentials, an injected HTTP transport and no live GitHub access. It emits one JSONL per suite. The Python 3.9+ verifier uses the standard library and runs independently of Swift or Rust:

```sh
python3 -B script/backend-parity/verify.py dashboard dashboard.jsonl
python3 -B script/backend-parity/verify.py read-policy read-policy.jsonl
```

For each run, retain the tested engine commit/tree, both fixture versions, raw reports and verifier output. Within a scenario emit every step once in declaration order. Different scenarios can be interleaved. The equality checks require the same typed result, actual HTTP count and decoded byte totals, quota, and scenario-specific observations.

## Dashboard

Replay the unchanged [#28 version 1 input and output](../../Packages/GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity/README.md). The verifier reuses the #28 comparator for semantic values, GraphQL shape and cursor order, and quota. For the cold and warm 100-row reads it additionally requires the exact ordered `requestSHA256` and `responseSHA256` pairs in [dashboard-wire.json](dashboard-wire.json). Compare both pages even when the row count, request count and total bytes agree. Record fixture latency separately in `elapsedMs`.

The [#41 workflow](../../PLAN-backend.md#reproduce-the-pinned-fixture) still uses the original synthetic dashboard pages and its own native phase report. This verifier accepts #28 adapter JSONL. Use the #41 runner for native phase traces.

## Read policy version 1

Use the [scenario file](../../Packages/GitHubCore/Tests/GitHubCoreTests/Fixtures/BackendReadPolicyParity/scenarios.json). Start each scenario with a fresh engine, the named policy and the supplied Unix clock epoch. Reuse its cache and throttle state across steps. Use one stable synthetic authenticated session and a separate public partition. A REST step uses GET and the supplied target, including any query string. A GraphQL step uses authenticated POST with the supplied query and variables. Apply optional `advanceSeconds` and `invalidateAuthenticated` before starting the step.

Supply the referenced responses in order as the engine attempts HTTP. Each response carries a status, optional HTTP headers and an exact UTF-8 body string. Report missing and unexpected attempts. Virtual recovery sleep advances the clock by the requested duration without wall-clock delay. The fixture's `result`, `sleepsMs`, `validators` and `afterMs` are independent expectations. Build the report from actual engine and transport observations.

A step report includes:

- `version`, `scenario` and `step`, plus `result` with its typed code and any relevant login, HTTP status, message, rate kind, resource or Unix-second retry deadline.
- `startedAtMs`, `finishedAtMs` and each requested virtual delay in `sleepsMs`. Timestamps use Unix milliseconds.
- `httpRequestCount`, `decodedResponseBytes` and ordered `calls`. Each call records `atMs`, `origin`, `scope`, uppercased `method`, `target`, and `validators` containing any actual `if-none-match` and `if-modified-since` headers. The `graphQL` object records the sent query and variables for POST steps.
- Each call records `status`, `decodedResponseBytes`, `responseBodyBase64` and `quota`. Use standard padded Base64 for the exact decoded HTTP response body. A bodyless 304 records an empty string and zero bytes even when the engine returns a cached representation. The `quota` object contains any received `resource`, `used`, `remaining`, `limit` and `reset` values. Omit absent entries. Keep all credential material outside the report.

## Rust ownership evidence

Run semantic and traffic comparison with a separate observer audit before accepting a Rust replay:

```sh
python3 -B script/backend-parity/verify.py read-policy rust-read-policy.jsonl --rust-ownership ownership.json
```

Instrument the executed Rust operation's entry and completion, and record each request decision from Rust's planning/attempt boundary before forwarding bytes to the injected transport. Include deferred and cancelled steps with zero attempts. In a standalone Rust-only fixture target, call Rust directly and retain the target/launch evidence with the audit. For a hosted fixture, install a fail-on-entry observer at the Swift fallback boundary and retain a negative control that exercises the guard. The observer derives the records from the actual calls. A selected-engine flag or a Swift shim that forwards some work into Rust cannot supply operation and attempt evidence.

The observer writes one audit object with `version: 1`, `reportSHA256` (SHA-256 of the exact JSONL bytes), `fallbackGuard` (`rustOnlyTarget` or `swiftFailOnEntry`), `swiftEntries` (actual entries seen at the fallback guard, expected empty), and `steps`. A no-HTTP observation in `steps` has the following shape:

```json
{
  "scenario": "secondary-cross-kind-deferral-and-resume",
  "step": "graphql-blocked-by-rest-secondary",
  "enteredOwners": ["rust"],
  "completedOwner": "rust",
  "attemptOwners": []
}
```

A step that issues HTTP includes one `attemptOwners` entry for each actual attempt in wire order, including retries. The verifier rejects missing, stale or Swift-attributed audit records. It relies on audit collection at the actual execution boundary, so retain that instrumented run alongside the reports. The existing Rust dashboard pilot can provide compatibility observations while Swift still owns request policy. Full Rust ownership needs an instrumented Rust replay from the implementing slice.
