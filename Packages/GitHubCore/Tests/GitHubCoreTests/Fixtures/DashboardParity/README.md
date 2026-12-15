# Dashboard backend parity fixtures

From the repository root, source the project artifact environment and run:

```sh
./script/verify_dashboard_parity.sh
```

The command runs the standalone Swift package fixture with injected HTTP and credentials. It writes JSONL observations to `AGENT_RESULTS_DIR` and compares them with checked-in expectations using Python 3.9+ and its standard library. The Swift command uses the installed toolchain and xcsift. It needs no GitHub account or network. The macOS request baseline at `script/github_request_baseline.sh` uses the same two 50-row responses and also checks Actions, notifications, Conversation, Checks and Files.

An adapter for #49 or #30 can replay the same inputs and submit its own observations:

```sh
./script/verify_dashboard_parity.sh /path/to/adapter-output.jsonl
```

## Inputs

- `scenarios.json` specifies version 1, the fixture clock in UNIX seconds, detail limits and ordered scenarios. Start each scenario with a fresh backend. Reuse it for that scenario's steps. Categories are `authored`, `reviewRequested` and `observed`. The latter uses the supplied repositories. A scenario can start without credentials.
- `list` uses the scenario's category and page size. `comments` and `checks` use the row and its backend-issued revision from the most recent successful listing, selected by the normalized `address` in the step.
- Match replies by HTTP method and path plus query string. The defaults are `POST /graphql`. Consume matching replies in declaration order. Serve named objects from `responses.json` as compact UTF-8 JSON with sorted keys, slash escaping (`\/`) and no trailing newline. Construct the HTTP status, rate-limit headers and optional `Retry-After` from the reply. Reject requests beyond the specified replies.
- `before: switchAccount` changes the synthetic credential source before the operation. For a `during` event, hold the reply until the request reaches the transport, cancel the caller or switch its synthetic credentials, then release the reply. Delivering the scheduled reply lets the fixture test suppression of late results. The reply counts toward the injected HTTP traffic and decoded response bytes.
- Keep all credential material, revision stamps and opaque service identifiers local to the adapter. The shared corpus uses synthetic repository names, URLs, heads and bodies. Lazy calls use real references returned by the adapter within the scenario.

## Observations

Emit one JSON object per step with `version`, `scenario`, `step`, `result`, `httpRequestCount`, `decodedResponseBytes`, `elapsedMs` and `calls`. The checked-in `results.json` defines the semantic result objects, including their property names, order-sensitive row and warning arrays and typed failure payloads. Revision metadata is represented by the lowercased `owner/repo#number` address and the normalized head when available. Encode dates as integral UNIX seconds. Omit absent optional properties.

Each call describes the observed HTTP method and target (path and query), status code, decoded body byte count and synthetic quota headers. A GraphQL call also records its query and variables from the outgoing request. The comparator accepts whitespace and comma differences between GraphQL tokens. It checks selections, limits and variables, including cursor omission versus presence. It preserves order for calls to the same endpoint, and allows the two concurrent REST calls to arrive in either order. The expected documents and `traffic.json` specify the permitted exchanges independently of the Swift harness.

Report wall-clock fixture latency separately in milliseconds. There is no latency budget for these scenarios. Quota contains the cumulative synthetic `used`, `remaining`, `limit`, `reset` and `resource` per reply. `graphql` counts fixture points and `core` counts fixture REST requests. Decoded byte counts cover the HTTP bodies supplied by the transport, before decoding into models. The fixture measures neither compressed network traffic nor live GitHub usage.

On macOS, the cold and warm 100-row observations also include `wireDigests`, the per-page SHA-256 digests of the serialized GraphQL request body and decoded HTTP response body. Compare these across adapters to verify byte identity alongside the shared shape and byte-count checks.

## Coverage

| Case | Expected behavior |
| --- | --- |
| Observed cold and warm workload | 100 rows over 2 pages, 49,863 bytes per listing, zero detail calls |
| Global authored and requested review | Global queries with no observed repositories, rows across repositories |
| Observed scope | Multiple repository qualifiers, case-insensitive row deduplication retaining the first row, empty scope with zero traffic |
| Pagination and limits | Cursor propagation, repeated and missing cursors, page-size clamp, reported counts at 1,000 and over the cap |
| Verdicts and partial access | Pending, passing, failing, absent and omitted rollups, withheld verdict and head, scoped row errors, rejected inconsistent null and denied rows |
| Revisions | Matching and changed heads, unusable heads, external checks and comments on demand, old reference rejected after switching accounts |
| In-flight changes | Cancelled caller and superseded account publish no listing, replacement account can load |
| API failures | HTTP and GraphQL permissions, primary and secondary throttle, deferred reads with zero extra HTTP |
