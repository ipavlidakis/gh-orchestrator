# Golden replies of the Swift host

`session_replies.json` holds the bytes that the Swift host gave to Rust for the session commands.
No reply was written by hand.

- Captured on 2026-12-30, macOS arm64, at `a18479e`.
- App: the unchanged signed [loopback fixture](../../../../../Tests/RustFrontendLoopback), Release, its own bundle ID, quiet mode.
- Inputs: the fake `gh` of that lane, its synthetic token and the synthetic loopback server.
- Method: `lldb` launched the app, with a breakpoint on `gh_backend_macos::receive`. No source, entitlement or signing setting changed.
- Keys name the case. A failure is the whole reply. A success has `reply` and, for `ready`, `authority`.

[`golden.rs`](../golden.rs) normalizes only the authority UUID and the engine capability name.
There is no `cancelled` session reply: the app has no control that cancels a session command.

## Dashboard replies

`dashboard_replies.json` holds the replies for configure, synchronize, refresh and their errors.

- Captured on 2026-12-30 with the same app and method. The reply bytes are unchanged.
- To reach error cases, `lldb` also rewrote request bytes in the memory of the fixture process
  (scope, authority, command) before `gh_frontend_backend_v1_submit` read them, and called the cancel entry point.
- Breakpoints need `-K false`: a skipped prologue overwrites the reply ID.
- GitHub data: the `review-checks` page of the [dashboard parity corpus](../../../../GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity/responses.json).

The test normalizes UUIDs, the refresh and retry instants and the engine capability name.

## Check detail replies

`checks_replies.json` holds the replies for `dashboardChecks`.

- Same app and method, on 2026-12-30. The row is `elsewhere/library#2`.
- GitHub data: the scenarios of the
  [dashboard details fixture](../../../../../script/rust_backend_dashboard_details_fixture.py).
  `unmatched` is a request that the scenario does not serve, so the fixture answers 400.
## Foundation text conversions

`foundation_text.json` holds hostile URL and date strings, each with the output of `URL(string:)`,
`URLComponents` or `ISO8601DateFormatter` on macOS 27. The slice 2b review printed them.
The expected values in the other [`platform.rs`](../../src/platform.rs) tests have the same source.

## Settings replies

`settings_replies.json` holds the replies for the settings reads and their errors.

- Captured on 2026-12-30 with the same app and method. The reply bytes are unchanged.
- `lldb` opened a repositories scope in the fixture process and rewrote `refresh` requests to the reads.
- GitHub data: the [settings fixture](../../../../../script/rust_backend_settings_fixture.py).
- The test removes the decomposed "Café" row, which the Swift host drops and this host keeps.

`repository_order.txt` holds 520 random repository names, sorted by `localizedStandardCompare` on macOS 27.
