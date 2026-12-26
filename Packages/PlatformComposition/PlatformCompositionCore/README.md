# Rust frontend

This crate owns the toolkit-independent root reducer and effect vocabulary. [PlatformCompositionUI](../PlatformCompositionUI) wires the feature views and effects to GPUI and the platform services. The [macOS host](../../../Applications/macOS/GHOrchestrator) starts GPUI and supplies the backend, platform and storage adapters. Its static library exports `gh_macos_frontend_run` for the Swift entry point.

The frontend uses Rust 1.100.0 and GPUI 0.3.0 at `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`, with default features disabled for both GPUI crates and macOS `font-kit` and `runtime_shaders` enabled. The backend archive keeps its separate Rust 1.91.1 toolchain.

## macOS app and rendering fixture

The regular Tuist app target runs the GPUI shell with the native signed-v2 host. Generate with the backend archive for a production-shaped build. The Xcode build phase builds the Rust frontend for its requested `ARCHS` with the pinned compiler. To supply an already built frontend archive, set `TUIST_RUST_FRONTEND_DIR` to its absolute directory before generating. Signed backend reference and admission test profiles keep their own app entry.

```sh
script/build_rust_frontend.sh "$AGENT_WORKSPACE_ARTIFACTS/build/frontend-archive" Release arm64 x86_64
TUIST_RUST_FRONTEND_DIR="$AGENT_WORKSPACE_ARTIFACTS/build/frontend-archive" \
  TUIST_RUST_BACKEND_RELEASE_DIR="$AGENT_WORKSPACE_ARTIFACTS/build/rust-backend" \
  tuist generate --no-open
```

The separate `render-fixture` feature supports synthetic window captures. Build the macOS crate with that feature, set `TUIST_RUST_FRONTEND_DIR` to the resulting archive directory and generate with `TUIST_RUST_FRONTEND_RENDER_FIXTURE=1`. This profile uses a distinct bundle identifier and requires `GHO_FRONTEND_FIXTURE_DIRECTORY` for its settings and readbacks. It uses the same Rust views with synthetic reducer events and logs outbound browser actions. Use the regular app and signed helper for transport and private session evidence.

## Shell contract

- Open the stock Application Support path in `settings::SETTINGS_PATH`, decode its bytes with `SettingsDocument::decode`, and give the document to `Frontend::new`. Use `SettingsDocument::new` only for an absent file. Surface file read or decode errors and keep the original file available for recovery.
- Deliver `Event`s and dispatch the returned `Effect`s in order on one frontend executor. Use the exposed backend and dashboard states, last-good flag, filtered repository sections, available repositories, expanded checks and settings to render. Send visibility changes from actual platform events. Dashboard visibility only affects lazy checks. The backend owns cadence, including polling while the panel is hidden.
- Keep one writer for the file. On `SaveSettings`, atomically replace the file with the exact bytes supplied. Report `SettingsSaved` with the same request ID once the replacement succeeds or fails. The reducer coalesces later edits while a save is in flight. Failed writes leave the latest state dirty and visible and can be retried with `RetrySave`. Use the platform's filesystem primitives for replacement. Apply launch-at-login and updater preferences through their owning services.
- Apply `DismissDashboard` before `ShowSettings`, and report the count of actual visible Settings and viewer windows to update Dock visibility. Use the saved preference for opening listed PRs. `OpenViewer` uses the direct address and original URL. The shell validates browser targets at the host boundary. `OpenGitHub` is for explicit actions with the exact target supplied by the owning presentation. #185 owns classification of arbitrary permalinks and scoped viewer state. #187 owns the final checks presenter and mapping.

## Signed backend mapping for #184

| Portable side | #182 native C ABI v1 and typed v2 mapping |
| --- | --- |
| `BackendChanged` | Publish `Ready` only after admission of the required production signed Rust capability. Map not-configured, signed-out, prompt, failure and reconnect separately. The trusted session adapter owns start/cancel/sign-out and late-token fencing. The only displayed OAuth payload is the user code and verification URL. |
| `Authority` | The opaque 16 UUID bytes in canonical order from capability admission. Keep the UUID on quiet same-helper reconnect. Rotate it when the session or helper is replaced and discard callbacks from retired authority. The native adapter owns signing, provisioning, native handle lifetimes, connection and generation fences, replay and replacement decisions. |
| `WatchDashboard` | Open the authored or review-requested dashboard scope, configure the global category, search limit and cadence, then synchronize its feed. Capture the typed saved repositories and notification rules from `Frontend::settings()` when dispatching configuration. Preserve those values and the native notification lifecycle. `FeedId` identifies the frontend subscription incarnation. Associate the backend handle and assign increasing frontend feed sequences after native cursor validation. Never relabel an old callback with the latest feed ID or authority. |
| `DashboardUpdate` | Convert empty/ready/partial into `Ready` with the scoped rows and warnings. Loading, stale and throttled carry same-scope last-good rows, and throttling maps the quota bucket and retry time to `BackendFailure::RateLimited`. The frontend can seed from a valid last-good baseline and preserves its current usable rows during loading and failure. Send `DashboardEnded` for a terminal feed failure. A quiet successful replay produces no extra refresh. |
| `RefreshDashboard` and `ReadChecks` | Echo the monotonic `RequestId` in exactly one terminal completion per admitted operation. Refresh applies to the matching feed. Lazy checks use the issuing scope, authority and opaque 16 row-reference UUID bytes plus the saved check limit. Resolve the original v2 reference and verdict in the bridge. Return presentation-safe typed errors and times in Unix milliseconds. |
| `Cancel` and `StopDashboard` | Cancel a request by ID or close the corresponding scope and retire its scoped references. Already queued callbacks may still arrive. The reducer checks the original operation and scope before applying them. The host still releases every operation and callback. Keep direct viewer addresses separate and retain original v2 command identity for uncertain writes. |

`FeedId` and `RequestId` come from one monotonic reducer sequence. The executor retains the association to native handles. Sort and repository focus are local presentation changes. They produce no backend search or configuration. Changing category clears the visible snapshot and issues a new scope even when returning to the same category later.

The portable name comparator orders ASCII digit runs numerically and lowercases text for comparison. The macOS shell supplies Foundation's `localizedStandardCompare` for its name sorts. Equal titles use descending PR number, and equal repository or team sort keys use ascending normalized repository ID.

## Scoped read-only PR viewer

The saved Browser/In App preference applies to PR links. Browser is the fresh default. In App reuses one resizable window per normalized GitHub repository and PR number. It can bind a direct PR scope without a dashboard row or handle.

| HTTPS GitHub route | In-app destination |
| --- | --- |
| `/{owner}/{repository}/pull/{number}` | Conversation |
| PR root with `#issuecomment-<id>`, `#discussion_r<id>` or `#pullrequestreview-<id>` | The comment or review and its containing conversation |
| PR root plus `/checks` | Checks slot |
| PR root plus `/files` | Files |
| `/files#diff-<SHA-256 of UTF-8 path>` | Selected file header |
| File digest with `L<line>`, `R<line>` or a same-side range such as `R2-R5` | Confirmed patch location on that side |

Opaque queries and the original path, casing and fragment are retained for browser fallback. Unsupported subpages, unsupported anchor formats and exhausted or unavailable targets use that original URL. Explicit browser actions use their specific GitHub destination. New comments use the PR root, viewed state uses the Files destination with the selected file anchor, and conflicts use the PR conflicts page.

The window owns its direct signed v2 scope. Conversation, Checks and Files page independently. Refresh keeps the last successful loaded prefix until its replacement arrives. Conversation open and refresh issue zero patch reads. Files load the bounded catalog and demand patch pages. The patch cap is 30 REST pages and 16 MiB of retained data. Signed patch chunks carry their page, revision and offset. A changed base or head retires the patch data, inline File threads and old document generation. Closing the window or changing account authority retires the scope.

Files use the existing virtualized Pierre document and its visible annotation slots. The native host supplies a read-only card with the loaded thread and paged replies. Outdated or unavailable line locations use file-level slots. Conversation uses the separate bundled virtualized document. Both WebKit hosts are nonpersistent, render credential-free payloads, and admit callbacks only for the current document generation. The Rust viewer owns open and paging actions. VoiceOver qualification uses the actual running app.

Files search and extension filters apply locally to the loaded catalog and the same ordered file list in Pierre. The sidebar compacts single-child folder chains and lists directories before files. Filtering preserves the selected path, file and directory disclosure, and confirmed viewed state. A resolved exact link reveals its ancestors and clears filters if they would hide its target. The footer keeps the native search field and extension menu outside the scroll viewport.

The dashboard Review comments action enters Conversation through the same viewer route without fetching dashboard PR details. The dashboard supplies the canonical PR URL when it has no exact thread permalink. Notification activation can pass its original URL to the same entry point.

### Viewer writes handoff for #186

Use the direct PR window's `ViewerScope` and authority with the existing signed ABI. Add the write dispatch beside `read_viewer` in the macOS backend adapter. The host already accepts `RustFrontendBackendRequest.write(.viewer(BackendXPCViewerWrite), command: UUID)` and returns `written(.viewer(BackendXPCViewerWriteResult))`. The admitted operations are `reply(threadID:body:)`, `setResolved(threadID:resolved:)`, `addLineComment(selection:body:expected:)` and `submitReview(PRReviewSubmission)`. Bind line selections and review annotations to the displayed PR ID and base/head OIDs. The window owns the command ID, draft, focus, pending or uncertain outcome, and acceptance fence for the window, authority and revision. Use the existing read-only `confirmComment`, `confirmLineComment` and `confirmReview` operations and scoped thread/reply reads to reconcile results. Keep ambiguous writes uncertain and preserve the original command identity.

#186 owns the draft and command state, the native composer, and admitting the bundled Pierre selection callbacks in `ViewerWebHost.swift` for current documents. Conversation and Files already have independently scoped thread and reply reads. The browser continues to handle advanced actions listed in the frontend plan.

### Shared Checks handoff for #187

Mount the common presenter in `Viewer::checks_panel`. The viewer supplies `CheckSlot` with head OID, scope-issued `ActionsReference`, check rows and paging. The owning state exposes `Resource::Checks` loading and retry errors. For supported GitHub Actions checks, use `BackendXPCRead.actionsFeature(.details(.viewer(reference), target: ActionsCheckTarget))` on that window's scope and fence results by head, reference and window. The dashboard has its own Actions origin. Preserve exact provider URLs, loaded-row disclosure and independent server paging. #187 owns this panel and its details adapter. Coordinate shared `viewer/view.rs` and `backend.rs` edits with #186.

The Conversation inspector lists pending reviewers, the latest loaded review per author, and each loaded thread. Selecting a review or thread focuses its existing Conversation document row. The Files sidebar follows the first visible file in the diff and opens its ancestors. Reading position is separate from explicit file selection, so scroll tracking issues no reads and does not change the active route or diff disclosure.

## Live notification settings handoff for #188

#188 owns dispatching each effective repository or watch-rule change to the signed runtime in reducer event order. Compare the effective repository membership and normalized rules before and after each accepted settings edit, and capture the resulting configuration for that transition. Use a separate typed backend configuration dispatch from the asynchronous settings writer. `WatchDashboard` supplies subscription configuration, while repository and rule edits can leave that feed running. A `SaveSettings` effect or `SettingsSaved` acknowledgement can represent several edits. For example, removing and immediately re-adding a repository must deliver the removal and then the re-add so the runtime retires the old watch and establishes a fresh baseline.

## Stock settings format

Input and output are UTF-8 JSON objects at `GHOrchestrator/settings.json`, with the 0.7.0 camel-case keys and raw enum strings. The document validates active preferences, normalizes repository identity and notification filters, migrates `all` to `reviewRequested`, and clamps polling to 15–900 seconds and Diagnostics values to 1–100 (1–20 for comments per thread). Missing values use 0.7.0 defaults, including Browser. Empty repository configuration and discovered focus are independent. Saving overlays owned edits and the category migration on the loaded object. Unknown values and deferred Insights survive unrelated writes semantically, including opaque number literals and nested fields. Object order and whitespace may change. The stock `GitHubBackend` selector lives separately in UserDefaults, outside the settings writer's input.

## Fixture verification on macOS

Use task-owned Cargo and SwiftPM output directories. With Rust 1.100.0 on `PATH` and the artifact environment loaded, run the suite from the repository root. The Cargo workspace, its lock file and the toolchain pin are at the repository root.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
python3 script/architecture_check.py
./Packages/Cores/Settings/tests/verify_stock_settings.sh
```

The last command builds the exact stock `GHOrchestratorCore` from tag 0.7.0 (`ad2170f499fcd23a7313a3c1f333291bb5c0f1e8`) in isolated SwiftPM scratch. Its oracle reads synthetic JSON on stdin and returns stock-coded JSON on stdout. It checks defaults, discovery, and a configured stock → Rust edit → stock round trip. The Rust fixtures separately verify opaque fields survive edits. Installed rollback and native shell behavior are verified by the later signed work orders.

## Windows and Linux seams

A port supplies a tray and window/lifecycle host, focus and appearance events, native browser launch and login registration. It also supplies a backend host and IPC, private credential storage (Windows Credential Manager or a Linux Secret Service provider), bounded HTTP for the owning runtimes, notifications with activation, and a separately qualified isolated webview/document host. Settings path resolution and replacement are host responsibilities. The same reducer, settings document and typed effects cross those boundaries.
