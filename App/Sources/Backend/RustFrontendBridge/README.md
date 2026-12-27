# Signed frontend backend bridge

`FrontendBackend.h` and [`abi.rs`](../../../../Packages/Cores/Backend-macOS/src/abi.rs) define the app-local ABI v1. The macOS composition creates one `RustFrontendBackendHost.production` with the bundled peer identity and resolved OAuth configuration. Supply `AppGitHubCredentials` with the existing `LegacyOAuthCredentialStore` over the stock Keychain store so the broker can stage and publish credentials. Register the host with `RustFrontendBackendABI.register` and give Rust the returned integer. The native host negotiates signed v2 and requires the production Rust and ordinary typed capabilities before private HPKE provisioning. Device sign-in negotiates its own Rust OAuth capability and publishes through the same broker. The host supplies the saved account name after a verified install. The credential, publication receipt and connection material stay in the native session path.

## Lifecycle

- Use every entry point on the macOS main thread. The app supplies the host handle. Opening a scope returns an integer valid only in that host. Use scope zero for status, configuration and session commands. Each direct viewer uses its own scope, even when two windows show the same address.
- Keep request IDs strictly increasing within a host. A synchronous `ACCEPTED` transfers one completion obligation. The callback receives zero or more device prompts and exactly one terminal success or failure. Any other synchronous status leaves the callback with the caller. Control calls are synchronous and carry no callback. Ordinary operations are bounded separately from the available session-control slots.
- Pass borrowed request bytes. The bridge copies them before returning. Callback bytes are borrowed for that invocation. Rust copies what it retains and frees its callback context after the terminal callback. Rust can call the ABI again from a callback. Keep its callback code and context alive until outstanding terminal callbacks finish after shutdown.
- Cancel by request ID. Cancellation of a read or a wait retires its callback, and the task propagates cancellation to the sealed channel. An admitted write can return a definite rejection or an uncertain result carrying its original command UUID. Confirm uncertainty through the matching read operation and the original command. A new command UUID describes a new write. The session broker decides whether cancellation won before publication.
- Close a scope when its window or owning frontend revision retires. Closing removes the scope before completing its pending requests and retires the native feed and direct viewer binding. A pending write handed to the native transport may return its original uncertain command after closure. Use a fresh scope for subsequent effects. A dashboard feed that issues a different set of references or a viewer invalidation also fences operations using its prior revision.
- Before dispatching configuration, refresh, lazy reads or writes, pass the authority UUID from the current status or feed. Interpret it as opaque 16 UUID bytes in canonical order if the portable layer stores binary UUIDs. The app-local JSON representation is the hyphenated UUID. Same-account, same-helper reconnect preserves the authority and the feed checkpoint. Helper replacement changes the authority, clears issued references and obtains a fresh snapshot through the existing subscription. Only acknowledged configuration is retained for reconnect to the same account. Session replacement retires the old account scopes and requires the new account's settings. Readiness failures are terminal and carry the typed reason.

## Messages

Use UTF-8 JSON with the Swift `Codable` shapes in `RustFrontendBackendMessage.swift`, including the existing typed v2 feature payloads. Enum objects carry one case key. Unlabeled payloads use `_0`, `_1`, and so on. Dates use Foundation's default Codable representation and `Data` uses base64. Use the symbol suffix to select the ABI version. The v2 sealed Mach protocol and its frame bounds remain independent of this app-local encoding.

| Entry | Example or result |
| --- | --- |
| Open a dashboard scope | `{"dashboard":{"_0":"reviewRequested"}}` |
| Open a direct viewer scope | `{"pullRequest":{"_0":{"owner":"fixture","repository":"project","number":1}}}` |
| Connect and restore | Submit `{"request":{"status":{}}}` on scope zero and read the `ready` result and authority |
| Configure the scheduler | Submit `configure` and the current authority on scope zero with a `BackendXPCConfigurationChange`. The Rust caller supplies the product settings snapshot and preserves the identifier across a retry of the same change. |
| Watch the dashboard | Open the matching category and submit `{"request":{"synchronize":{"wait":true}}}`. Initial and replacement deliveries carry a snapshot. A quiet reconnect returns the retained state with `changed=false`. |
| Read lazy checks | Submit `{"authority":"<epoch UUID>","request":{"dashboardChecks":{"reference":"<frontend handle UUID>","limit":9}}}` on the issuing feed. Find that handle in the feed's `dashboardReferences` by row address. Native code uses the row's displayed verdict to construct the typed checks read. |
| Read or write a feature | Submit `read` with a `BackendXPCRead`, or `write` with a `BackendXPCWrite` and the command UUID. Include the current authority. |
| Sign in or out | Submit `{"request":{"authorize":{}}}` or `{"request":{"signOut":{}}}` on scope zero. The only intermediate event is a display code and verification URL. |
| Check GitHub CLI | Submit `{"request":{"checkGitHubCLI":{}}}` on scope zero. The `gitHubCLI` reply has the typed failure, if any, and whether the CLI is the selected source. |
| Use or reconnect GitHub CLI | Submit `{"request":{"connectGitHubCLI":{}}}` on scope zero, then read `status`. The `ready` reply names the current `source`. No message carries the token. |

Frontend dashboard handles are unique to the issuing scope and helper incarnation, including when a replacement helper reuses a v2 reference number. The handle table retains at most one handle per referenced row in the latest bounded snapshot. Snapshot updates retire removed or superseded references, and closing the scope discards its table. A full v2 reference carried by an advanced operation must match a value issued in that scope. Actions selections are also restricted to their issuing scope. A direct viewer accepts operations for its own address. The body and receipt fields in the typed v2 write models carry their existing identity and preconditions.

## Signed fixture lane

Run locally on an authorized macOS signing host. Use the task artifact environment and build the frozen universal helper archive with Rust 1.91.1 via `script/build_rust_backend_bridge.sh`. Generate the fixture graph with `TUIST_RUST_BACKEND_FIXTURE_DIR=<absolute archive directory>`, `TUIST_RUST_BACKEND_RUNTIME=1`, and an empty OAuth client ID. Build for testing in task-owned DerivedData with a unique result bundle and the project's signed test settings. For a Developer ID Release fixture use `ENABLE_TESTABILITY=YES`, `EXCLUDED_SOURCE_FILE_NAMES="SettingsRenderingTests.swift DesignParityRenderingTests.swift"`, and `LD_RUNPATH_SEARCH_PATHS='$(inherited) @executable_path/../Frameworks'`.

Run the existing verifier in frontend bridge mode against that `xctestrun` and DerivedData:

```bash
GH_VERIFY_RUST_FRONTEND_BRIDGE=1 script/verify_rust_backend_bridge.sh \
  "$fixture_xctestrun" "$fixture_derived_data" "$developer_id_identity"
```

This opt-in lane selects an accessory-free XCTest app host before product startup, with in-memory credential stores and task-owned loopback dashboard, OAuth and write fixtures. The verifier retains the result bundle, test summary and fixture traffic. The helper replacement test confirms the verified process is the helper embedded in this specific test app before termination. The production capability smoke performs private restore and offline direct-viewer binding. The feature and OAuth traffic cases negotiate the explicit signed loopback fixtures. Existing signed peer-denial variants remain available in the verifier's original modes. Remote Actions runners need no signing key or credentials for this lane.

## Rust-only production graph

The default Tuist profile and the archive-backed profile use one app-owned broker and the same Rust-only app/helper graph. Generate with `TUIST_RUST_BACKEND_RELEASE_DIR` pointing to the universal archive. The app registers the one native host and exposes its handle for #184. The existing macOS shell uses that host’s connection during the integration handoff. The signed helper admits the complete authenticated v2 capability group or the dedicated Rust OAuth capability. A source build without the archive declines both capabilities. App restore and reconnect verify the full production group before reading the saved credential or opening a private session.

The helper uses the original bundle identifiers, signing requirements, HPKE installation and fenced HTTP task admission. The app keeps the stock Keychain service and account, restores through the existing file-Keychain codec with Bearer normalization for the wire, and commits Rust device authorization through the stock publication receipt. The settings file and saved `GitHubBackend` value remain in place. The candidate ignores `GitHubBackend`, `GH_ORCHESTRATOR_BACKEND` and `GH_ORCHESTRATOR_DASHBOARD_ENGINE`. Reinstalling signed stock 0.7.0 restores its restart-time selector behavior, including the saved `in-process` or `xpc` override when no recognized environment override is present. #189/#190 own the installed stock/candidate round trip.

`GitHubCoreModels` supplies DTOs and bounded HTTP adapter types to the app and service. The app’s existing public update checker uses the dedicated `GitHubPublicReleases` module with an anonymous URL session, independent cache and throttle, and no backend credential source. #189 owns the Rust updater migration.

### Verification lanes

- Generate the archive-backed production graph without test or reference inputs. Build Release for `arm64 x86_64` with `LD_GENERATE_MAP_FILE=YES`, hardened Developer ID signing, and the configured original signing team. Inspect the app and embedded helper link inputs, symbols and deployment target per slice. The production helper has no Swift feature runtime, fixture transport, or public updater dependency. Keep the link maps and strict nested signature evidence.
- Set `TUIST_RUST_BACKEND_ADMISSION_TESTS=1` alongside the production archive and build for testing with `ENABLE_TESTABILITY=YES`. Sign for the same team. The test target substitutes an accessory-free hosted app entry and keeps the helper’s production source membership and admission policy. Use the resulting `.xctestrun` for `RustAdmissionTests`. The test uses an isolated defaults suite, process environment values and synthetic credentials. It verifies private restore, offline Rust direct-viewer dispatch, denied offers without private provisioning, typed failures and replacement of the task-owned signed helper. Use the production Release build for shipping link and signature claims.
- Set `TUIST_LEGACY_BACKEND_REFERENCE=1` for the Swift reference app and its tests. The historical Rust fixture inputs still select their respective reference profiles. Keep replay corpora and fixture resources tied to those lanes. The signed fixture procedure above remains available for loopback traffic, device-flow publication, command receipts and quiet replay.

#184 maps the portable Rust effects and settings snapshot to the registered host. #190 owns native Intel and macOS 15 execution and final production qualification.
