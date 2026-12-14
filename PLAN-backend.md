# Swift backend, XPC cutover, and Rust dashboard pilot

## Decision Log

- 2026-12-14. For #45, the in-process backend owns the dashboard refresh and repository notification schedules. Each has one in-flight read for its current scope. Keep the existing request shapes, menu visibility behavior, continuous-clock cadence across sleep, and quiet in-memory notification baselines. Advance complete notification scopes even when macOS delivery is denied, and check session and subscription generations again after authorization and before each native post.
- 2026-12-14. For #44, compose typed dashboard detail, Actions and Settings services in the existing Swift backend. Resolve dashboard references from the listing scope and bind viewer Actions to the window's authenticated session. Keep the existing request policy and Settings mappings. Revalidate the displayed job, run attempt, PR head and repository permission before requesting a dashboard job rerun. Keep successful invalidation scoped to the affected Actions and check reads.
- 2026-12-14. For the #43 review, retain viewed-state confirmations that arrive while a same-revision replacement catalog is staged. Scope mutation and confirmation publication to the displayed base and head that initiated the action.
- 2026-12-14. For #43, give each PR window typed feature interfaces from the Swift backend. Bind the window's requests, targeted invalidations and confirmation reads to the authenticated generation that supplied its data. Validate patch pages against the displayed base and head in the backend. Keep independently loaded sections, window-local draft and navigation state, and the existing Actions details adapter for #44.
- 2026-12-14. For #42, compose one client in the in-process Swift backend. Commit Keychain changes through the existing authenticated read coordinator so the persisted session, read generation and pending reads change together. Keep anonymous releases in their existing read, cache and throttle partition. The app supplies OAuth configuration and presents the device code and verification URL.
- 2026-12-14. For the #42 diagnostics review, bind authenticated records to the issuing session at credential selection and check that session at display time. A late reply from an already-sent mutation can still confirm its outcome to the original caller.
- 2026-12-14. Independent dashboard backends can build listing values and issue revision references within their own scope. The Swift client resolves only references carrying its private service and credential stamp.
- 2026-12-14. For #27, expose the collapsed listing contract in GitHubCore using domain values. The app maps settings into a category and page size, then groups and sorts the returned rows. The Swift backend issues a revision reference carrying an address and head, scoped to the issuing service and authenticated generation. Lazy operations resolve it through the same client and retain their existing head checks. Keep page-local access errors tied to the affected search row or field.
- 2026-12-14. The milestone 1 decision to keep GitHub work in the app process applied to the 0.6.0 delivery. Milestone 2 first extracts the in-process Swift backend, then targets a bundled Swift XPC service after signed compatibility and cost gates pass. Keep one authenticated runtime per launch and direct GitHub HTTP. Trial Rust only for collapsed dashboard reads inside the Swift service, with Swift as the default. This plan records the target architecture. The pinned app still runs GitHub work in-process.
- 2026-12-14. For #28, share the existing 100-PR response pages with the macOS workload. Use versioned JSON scenarios, response bodies and independently specified expected results. Compare normalized domain values, HTTP shape and exact decoded body bytes. Report fixture quota and elapsed time separately. Use listed addresses to refer to revisions within a scenario and keep credentials and revision stamps local to each adapter.
- 2026-12-14. For #48, retain the deployed app-owned Keychain store. Give each verified connection one private session installation and retire that connection on account change. Seal the access token, authorization scheme and expiration to a single-use service key returned in a signing-gated reply. This protects the credential if a helper is replaced between the reply and the outgoing installation. Keep OAuth persistence and authorization generations in the app, and cancel service session work when the connection or credential expires.

## References and scope

GHOrchestrator's planning and test base is [upstream main `a326d61b1f59219835f94129edecf9e8fe5ed480`](https://github.com/ipavlidakis/gh-orchestrator/commit/a326d61b1f59219835f94129edecf9e8fe5ed480). The released upgrade source is [0.6.0 build 57](https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.6.0), tagged at `c17f067411ca22b766464d84afebc8c89342b93b`. [Issue #41](https://github.com/ipavlidakis/gh-orchestrator/issues/41) records the design and measurements. The other [milestone 2 issues](https://github.com/ipavlidakis/gh-orchestrator/milestone/2) own implementation.

At [T3 Code `bd13277b0b2dacdddbb87081c23216436e76da55`](https://github.com/pingdotgg/t3code/commit/bd13277b0b2dacdddbb87081c23216436e76da55), the RPC route checks protocol compatibility and authenticates a WebSocket upgrade. GitHub PR reads and commands are separate RPCs. The scoped subscription publishes refresh signals. A sliding buffer of 64 carries a stream UUID, increasing revision, and optional scope and reason. A new subscriber gets the latest signal if one exists. A gap strips the scope so the client can recover missed invalidations. The client's bounded log ignores an identical replay, widens invalidation on a gap, reset or new stream, and advances the queries that match the affected scope. [WebSocket handshake](https://github.com/pingdotgg/t3code/blob/bd13277b0b2dacdddbb87081c23216436e76da55/apps/server/src/ws.ts#L4827-L4868) · [PR RPCs](https://github.com/pingdotgg/t3code/blob/bd13277b0b2dacdddbb87081c23216436e76da55/apps/server/src/ws.ts#L3850-L3943) · [Refresh publisher](https://github.com/pingdotgg/t3code/blob/bd13277b0b2dacdddbb87081c23216436e76da55/apps/server/src/pullRequest/PullRequestService.ts#L830-L867) · [Client reconciliation](https://github.com/pingdotgg/t3code/blob/bd13277b0b2dacdddbb87081c23216436e76da55/packages/client-runtime/src/state/pullRequests.ts#L938-L1024)

GHOrchestrator adopts the state semantics over private native XPC. The app supplies settings and lifecycle signals. Keep direct GitHub REST and GraphQL, OAuth device flow, and existing dashboard and notification triggers and cadence. GitHub remains the authority for remote state. Reconnecting to the service and refreshing from GitHub are distinct operations.

## Compatibility and ownership

[SwiftGitHubBackend](App/Sources/Backend/SwiftGitHubBackend.swift) composes one `GitHubClient` and supplies the typed dashboard, Actions, Settings and PR viewer services to [AppController](App/Sources/AppController.swift). The backend composes the authenticated dashboard and notification schedulers. The public release adapter uses the independent anonymous request partition. After #49, that same authenticated runtime lives in the Swift service. The app chooses XPC or the in-process Swift rollback path once at launch. #31 adds a launch-time development opt-in that selects Rust for dashboard reads inside XPC. During this trial the Swift service remains the authenticated owner and all other feature calls still use Swift.

| Surface and current entry point | Backend responsibility | Frontend compatibility and evidence |
| --- | --- | --- |
| Collapsed dashboard via [DashboardDataSource](App/Sources/MenuBar/DashboardDataSource.swift) and [MenuBarDashboardModel](App/Sources/MenuBar/MenuBarDashboardModel.swift) | #27 introduces a transport-independent read with explicit category, relevant repository scope, and query limits. Reuse typed GitHubCore rows and warnings, retaining global authored and review-requested search with zero configured repositories, observed-repository scope and its empty short circuit, bounded pagination, deduplication, and check verdicts including missing or withheld fields. [DashboardRefreshScheduler](App/Sources/Backend/Dashboard/DashboardRefreshScheduler.swift) owns cadence, equivalent refreshes, and listing invalidation. #30–#31 may replace this read alone. | Keep app settings, local repository focus, sorting, grouping, progress and disclosure state. Verify partially denied rows and fields, stale warnings, pending/success/failure and external checks, cancellation, and changed heads. Opening the menu preserves running work and adds no fetch just for visibility. |
| Lazy dashboard details and Actions via [DashboardDetailLoading](App/Sources/Backend/Dashboard/DashboardDetailLoading.swift) and [ActionsCheckProviding](App/Sources/ActionsChecks/ActionsCheckProviding.swift) | #44 replaces the concrete client exposure with typed checks, unresolved comments, diagnostics, runs/jobs/steps, logs and reruns. Bind details and reruns to the resolved head, permissions and run attempt. Apply scoped invalidation and retain bounded logs and pagination. | Keep existing disclosure and diagnostics views, including external links and unavailable or delayed details. Test 31/100/101 jobs, check changes with an unchanged head, stale references and a single permitted rerun. No relist solely to resolve a row reference. |
| PR viewer via [PullRequestBackend](App/Sources/Backend/PullRequests/PullRequestBackend.swift), [PRViewerModel](App/Sources/PRViewer/PRViewerModel.swift) and [PRDiffModel](App/Sources/PRViewer/PRDiffModel.swift) | #43 owns summary, Conversation, Checks, Files, patches, permissions, cursor and base/head validity, and typed writes. Cover comment and review create/edit/delete where supported, reviewer requests, thread and reaction changes, ready/draft, close/reopen, merge, and file viewed state. Keep last confirmed content through a failed refresh. | Keep windows, selections, anchors, draft editing and the Pierre/WebKit renderer. Conversation issues zero patch requests on first open or after returning from Files. Preserve the one-click jump to file 2,100 at old line 5,500. Fixtures cover denied and uncertain writes, stale bases/heads, and duplicate prevention. |
| Repository discovery and Settings via [GitHubCoreSettingsService](App/Sources/Backend/Settings/GitHubCoreSettingsService.swift) | #44 shares authenticated repository discovery, Actions catalogs and Insights. #45 applies changes to observed repositories and poll configuration. Cancel or discard work superseded by a new account, selection or setting. | Keep persisted settings and editing, discover repositories independently of observation, and preserve local selection, removal/re-add and retry/error behavior. |
| Notifications via [RepositoryNotificationPoller](App/Sources/Backend/Notifications/RepositoryNotificationPoller.swift) and the existing evaluator | #45 owns one poller and in-memory completeness and baselines per repository and trigger. First load is quiet. An incomplete read retains its prior baseline. Same-head changes, permission recovery, wake and settings changes preserve existing triggers, filters and deduplication. | App owns authorization, native delivery and click routing. Recheck account and configuration after authorization suspends and before posting. Test partial failure across two repositories, remove/re-add, sign-out, and no duplicate alerts after reconnect. |
| OAuth and session via [GitHubAuthController](App/Sources/GitHubAuthController.swift) and [AppGitHubCredentials](App/Sources/Backend/AppGitHubCredentials.swift) | #42 owns device code request, polling, expiry/denial, cancellation, account validation, and generation changes in-process. Before XPC, the backend restores the app's Keychain session using the configured store and the existing item. #48 proves app-owned Keychain persistence with a verified ephemeral service session. | Keep browser opening, device-code presentation, account and error UX, and source-build missing-configuration behavior. Exercise restore and delete with injected credential stores, then upgrade and downgrade a signed installed app using an isolated session. |
| Diagnostics and public software releases via [GitHubRequestLogModel](App/Sources/GitHubRequestLogModel.swift) and [ReleaseUpdateChecker](App/Sources/Updates/ReleaseUpdateChecker.swift) | #42 and #44 retain a single authenticated metrics and read-policy source. Provide sanitized operation, status, quota and throttle information. Keep releases on an independent anonymous path with separate cache and quota so updates survive service or auth failure. | Render diagnostics and quota buckets, keeping anonymous reads from replacing authenticated status. App owns release schedule, checksum and signed installation, and native OS integration. Test conditional public reads and service outage independently. |

### Runtime and commands

- Preserve GitHubCore as a standalone package. Inject credentials, transport, endpoints and time at its boundary. Reuse its credential generation, single-flight policy (including subscriber cancellation), bounded REST revalidation (64 entries, 4 MiB, 10 minutes), invalidation, and at most one rate-limit read retry when the deadline is within two seconds. Keep permission, partial-result and REST/GraphQL throttling errors typed. Keep account identity, host, operation, representation and inputs in read scope. Invalidate old data and cancel work on sign-out, account change or relevant configuration change. [Read policy](Packages/GitHubCore/Sources/GitHubCore/Transport/Reads/GitHubReadPolicy.swift)
- Return a backend-resolved revision reference bound to account generation, service incarnation, PR address and head, with base or resource revision when required by the operation. `DashboardPullRequestRevision` currently carries a coordinator `ObjectIdentifier` local to its process. Keep that identity private. Issue and resolve stable-in-scope references in the Swift host for both implementations. Return typed expired/stale-reference or missing-head errors and require a current revision before sending a write. [Current revision type](Packages/GitHubCore/Sources/GitHubCore/PullRequests/Dashboard/DashboardPullRequestRevision.swift)
- Pin each command to the initiating account and resource revision. Correlate by command ID, suppress repeat delivery within the active generation, and preserve existing confirmation and draft behavior. A lost reply leaves the outcome uncertain. Reconcile through an authoritative targeted read where supported and retain the draft or uncertain state until resolved. Across disconnect, service restart, and fallback, never automatically replay or route a write to a second executor. A confirmed mutation invalidates only affected scopes and refreshes the selected dashboard implementation when relevant.

### State protocol and reconnect

#47 negotiates a version range and capabilities before feature exchange. Use typed value messages and allowlisted payload types, independent of process-local Swift identities and Rust ABI. Register the subscription and capture its initial collapsed snapshot atomically. Include service incarnation, account/config generation and a monotonic revision within each scope, or provide an equivalent checkpoint for a filtered stream so unrelated events do not look like gaps. Express empty, partial access, stale with last-good content, loading, throttled and signed-out states explicitly.

A resume cursor identifies the incarnation, generation and revision the client has applied. Ignore duplicate or old-generation messages. Recover a gap, overflow or restart with a fresh snapshot for the affected subscribed scopes, widening within those scopes if the lost scope is unknown. A quiet reconnect makes zero GitHub calls when the verified peer re-establishes the same current account and configuration generation and the service still holds a valid snapshot. Bound per-subscriber backlog and log retention. Coalesce invalidations or signal resync on overflow. Fetch high-cost details on demand via existing pagination or bounded chunks with cancellation and validation. Test late and slow subscribers, two identical subscribers, incompatible versions, forced refresh, quit, connection interruption, service death and completions racing settings or account changes.

### Signed service, saved sessions and rollback

- #46 starts with a synthetic signed round trip using a bundled private Swift XPC service in `Contents/XPCServices`. The candidate is the macOS 13+ `NSXPCConnection.setCodeSigningRequirement` API. Set the requirement on the client connection and on the service-side connection accepted by the `NSXPCListener.service()` delegate, before resuming either connection. The SDK restricts `NSXPCListener.setConnectionCodeSigningRequirement` to anonymous and named Mach-service listeners. Calling it on the bundled-service singleton triggers an assertion. Keep deployment at 15.0. On macOS 15, prove a signed round trip and rejection of differently signed peers before selecting the transport. Verify mutual peer validation before any credential or feature data, using the expected team and distinct app/service signing identifiers for the build channel. Record any alternate transport choice and its validation in #46 if the candidate fails. [Bundled service listener](https://developer.apple.com/documentation/foundation/nsxpclistener/service%28%29) · [Code signing requirements](https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements/) · [Bundle layout](https://developer.apple.com/documentation/bundleresources/placing-content-in-a-bundle)
- Verify Tuist generation, embedded archive layout, hardened runtime, entitlements and nested signatures, `arm64` and `x86_64` slices, Developer ID staging DMG, notarization and staple, plus Gatekeeper and first launch from a quarantined download. On macOS 15 and the current supported OS, exercise lazy launch, termination, reconnect, clean install, and replacement from 0.6.0, including an old service invalidating before the new client reconnects. Record actual OS and architecture per run. Slice inspection and Rosetta have separate evidence from native execution. [Distribution procedure](skills/release/references/delivery.md) · [Apple notarization](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution/)
- #48 starts by retaining app-owned persistence for the legacy generic-password item (`GHOrchestrator.github.com`, `oauth-session`). Its SecItem query sets neither data protection nor an access group. Sharing a signing team is insufficient evidence of compatible item access. Provision minimal session material to the verified service through a dedicated connection-scoped private control path. The service keeps it ephemeral and discards it on disconnect, sign-out, account change or replacement. Keep credential material out of ordinary protocol messages, fixtures, logs and persisted diagnostics. Any persistence redesign requires separate migration, deletion and downgrade proof without broadened access. [Keychain store](Packages/GHOrchestratorCore/Sources/GHOrchestratorCore/Auth/GitHubCredentialStore.swift) · [Apple TN3137](https://developer.apple.com/documentation/technotes/tn3137-on-mac-keychains)
- Use isolated signed app profiles for install/upgrade/rollback. Prove saved sign-in without a forced login or unexpected Keychain prompt, expiry/revocation, denied peer, cancellation, account switch, sign-out and deletion, service crash and relaunch, and downgrade reading the same item. Old connection or auth generations cannot resume. Keep a deliberate restart-only switch back to in-process Swift. Quiesce the service, polls and subscriptions before choosing the rollback path, and verify one account and one scheduler after restart. Service failure during a write enters the uncertain-result flow. Public releases remain available.

### Rust interop gate

#29 proves a narrow adapter in the Swift service with pinned toolchain and reproducible two-architecture builds. Record ownership of values, byte lifetimes, async calls, cancellation, typed errors and panic containment. The ordinary Swift-only build remains usable without the Rust toolchain. #30 uses the same offline parity fixtures as Swift and routes requests through injected host transport and the existing Swift read policy, with Swift resolving revisions. Keep credentials, scheduling, persistence, XPC and all writes in Swift. #31 switches dashboard implementations only after restart, sends each live refresh to one implementation, and reserves side-by-side runs for fixtures. #32 decides whether to retain, expand or stop based on measured parity, costs, rollback experience and maintenance burden. A later feature migration requires its own parity and rollback gate.

## Milestone issue map

The prerequisites below match GitHub's native blocked-by edges, read directly for all 15 open milestone issues. #28 can proceed alongside #42–#45 after #27. #47 and #48 can proceed after #46. #49 waits for both and #28. Each implementation issue claims its own files and reports the tested head, executed cases and retained evidence. File ownership here names the current seams and the expected new components. Update `AGENTS.md` and affected feature plans when implementation moves ownership.

| Issue | Phase and prerequisites | File ownership and required evidence |
| --- | --- | --- |
| [#41](https://github.com/ipavlidakis/gh-orchestrator/issues/41) | Plan · released 0.6.0 and pinned main | This plan and registry pointer. Pinned source review, native dependency graph, request script, fixture case counts and limits. |
| [#27](https://github.com/ipavlidakis/gh-orchestrator/issues/27) | In-process Swift · #41 | Dashboard contract and adapter at `DashboardDataSource` / `AppController`. Existing app entry point, focused dashboard and 100-PR app fixtures, signed app smoke. |
| [#28](https://github.com/ipavlidakis/gh-orchestrator/issues/28) | Shared parity · #27 | Extend synthetic baseline fixture and add reusable input/expected-output format and runner. Record one offline command and in-process Swift output for #49 and #30. Include pagination, duplicate rows/cursors, cap, scopes, verdicts, partial denial, throttles, revision resolution and cancellation. |
| [#42](https://github.com/ipavlidakis/gh-orchestrator/issues/42) | In-process Swift · #27 | Backend composition, auth controller and credentials adapters, GitHubCore read policy reuse. Package and app auth/read fixtures, signed app smoke. |
| [#43](https://github.com/ipavlidakis/gh-orchestrator/issues/43) | In-process Swift · #42 | `App/Sources/PRViewer/` feature adapters and GitHubCore operations. Viewer, diff, review and lifecycle fixtures, signed native Conversation/Checks/Files/review smoke. |
| [#44](https://github.com/ipavlidakis/gh-orchestrator/issues/44) | In-process Swift · #43 | Dashboard detail, `ActionsChecks/`, `Settings/` and diagnostics adapters. Package pagination/retry/quota tests and signed app detail/settings fixtures. |
| [#45](https://github.com/ipavlidakis/gh-orchestrator/issues/45) | In-process Swift · #44 | Backend scheduling and notification state, app lifecycle and delivery adapter. Notification and lifecycle fixtures, one-poller assertion and full composition audit. |
| [#46](https://github.com/ipavlidakis/gh-orchestrator/issues/46) | XPC proof · #45 | `Project.swift`, private bundled service target and packaging lane. Signed synthetic round trip and peer rejection, staged universal DMG and OS/upgrade evidence. |
| [#47](https://github.com/ipavlidakis/gh-orchestrator/issues/47) | XPC state · #46 | Shared versioned DTOs and app/service connection adapters. Fixture transport/protocol, snapshot, cancellation, reconnect and uncertain-write tests. |
| [#48](https://github.com/ipavlidakis/gh-orchestrator/issues/48) | XPC session · #46 | App Keychain broker and private service session control path. Signed installed upgrade/downgrade with saved test session, denied peer and generation-race evidence. |
| [#49](https://github.com/ipavlidakis/gh-orchestrator/issues/49) | Swift XPC cutover · #28, #47, #48 | `AppController` composition, backend service and rollback wiring. Entire compatibility matrix in fixtures and signed app/DMG lanes, paired cost measurements and release-path checks. |
| [#29](https://github.com/ipavlidakis/gh-orchestrator/issues/29) | Rust interop · #27, #49 | Swift service adapter, Rust build integration and fixture library. Both architectures, signed interop and Swift-only build, cancellation/stale/error/lifetime tests. |
| [#30](https://github.com/ipavlidakis/gh-orchestrator/issues/30) | Rust dashboard parity · #28, #29 | Rust listing and mapping behind injected Swift request policy. Shared offline parity, HTTP shape and byte checks, plus signed adapter integration and revision resolution with Swift details. |
| [#31](https://github.com/ipavlidakis/gh-orchestrator/issues/31) | Opt-in trial · #30 | Service startup selection and development build wiring. Signed Swift and Rust configurations, one executor per refresh, no write replay, account switch, sign-out and restart rollback. |
| [#32](https://github.com/ipavlidakis/gh-orchestrator/issues/32) | Decision · #31 | This plan and benchmark report. Matched fixture and authorized live read-only results, startup and resource costs, rollback, maintenance cost and next-slice decision. |

## Baseline and benchmark gates

### Reproduce the pinned fixture

Use an isolated checkout of `a326d61b1f59219835f94129edecf9e8fe5ed480` from its repo root. On this run the host was Mac17,16, arm64, 48 GiB RAM, macOS 27.2.1 (26B131), Xcode 27.2 (27B52), Apple Swift 6.4.2, Tuist 4.158.2 via mise, and xcsift 1.7.5. The script runs only `GitHubRequestBaselineTests/testFixtureWorkload` on native macOS with serial testing, generated Tuist workspace, isolated DerivedData and unique logs/result bundles.

```bash
set -euo pipefail
test "$(git rev-parse HEAD)" = a326d61b1f59219835f94129edecf9e8fe5ed480
artifact_hook="$(/opt/homebrew/bin/ai-butler artifact-hook other --cwd "$PWD" --session "$CODEX_SESSION_ID")"
source "$(jq -er .env_file <<< "$artifact_hook")"
for run in 1 2 3; do
    ./script/github_request_baseline.sh || exit
done
for bundle in "$AGENT_RESULTS_DIR"/github-request-baseline-*.xcresult; do
    xcrun xcresulttool get test-results summary --path "$bundle"
done
jq -r '[.scenario, .httpRequestCount, .decodedResponseBytes, (.contentReadyMs // .elapsedMs)] | @tsv' \
    "$AGENT_RUN_DIR"/github-request-baseline-*.jsonl
```

[Workload](Tests/GHOrchestratorTests/Performance/GitHubRequestBaselineTests.swift) and [transport](Tests/GHOrchestratorTests/Performance/GitHubRequestBaselineTransport.swift) use synthetic credentials, API clock epoch `1791590400`, one observed fixture repository and two listing pages of 50. Each pass starts a fresh client. Within the pass keep the warm cache, expand/re-expand Actions (31 jobs in the completed run) and open unresolved comments, seed the approval baseline, poll quietly and after a same-head approval, open Conversation, load another Checks page, open Files (101 files and patches), and return to Conversation. Seeding traffic is excluded from poll metrics. The stub supplies a 4 ms delay per request, synthetic status codes and quota. All workloads use local fixtures.

All three passes executed 1/1 test with zero skips and emitted 11 samples each. Per-scenario operation/status/byte multisets matched. Concurrent request ordering may vary. Decoded bytes count delivered HTTP payloads including zero bytes for 304s. Times below are medians and ranges in milliseconds for model readiness where emitted (including first selected Files patch), otherwise phase completion. They are descriptive fixture samples.

| Scenario | HTTP | Decoded bytes | ms median [min–max] |
| --- | ---: | ---: | ---: |
| `dashboardCold` | 2 | 49,863 | 85.77 [76.14–86.56] |
| `dashboardWarm` | 2 | 49,863 | 77.82 [70.97–84.31] |
| `actionsExpanded` | 7 | 7,721 | 29.18 [27.36–29.71] |
| `actionsReexpanded` | 7 | 6,789 | 28.83 [28.43–29.05] |
| `dashboardCommentsExpanded` | 1 | 465 | 5.66 [5.59–6.38] |
| `notificationsQuiet` | 1 | 13,097 | 5.93 [4.88–6.05] |
| `notificationsChanged` | 1 | 13,090 | 5.89 [4.89–5.92] |
| `conversationOpen` | 4 | 1,637 | 10.05 [9.36–10.88] |
| `viewerChecksNext` | 1 | 439 | 7.43 [6.04–7.48] |
| `filesAfterConversation` | 6 | 19,195 | 19.05 [16.68–19.78] |
| `conversationRefreshAfterFiles` | 5 | 2,076 | 12.87 [11.67–14.25] |

Both collapsed dashboard passes were listing-only. Each poll made one GraphQL request. Conversation open and refresh made zero patch reads. Actions re-expansion included four bodyless REST 304s. The JSONL retains per-call transport time and synthetic quota headers, with separate REST `core` request and GraphQL point counters. The fixture's final used counters were 10 REST requests and 28 GraphQL points, including the unmeasured seed in the cumulative sequence.

### Targeted compatibility checks on the same base

Run from the same artifact environment and fresh result paths. The baseline script has already generated the workspace. The initial focused result is authoritative for per-case counts. Use `xcresulttool` to count failed cases because a single failing case can emit multiple assertions.

```bash
set -o pipefail
for target in GitHubCore GHOrchestratorCore; do
    swift test --package-path "Packages/$target" \
        --scratch-path "$AGENT_SWIFTPM_DIR/issue-41-$target" \
        2>&1 | tee "$AGENT_LOG_DIR/issue-41-$target.log" | xcsift
done
tests=(
    AppControllerTests GitHubAuthControllerTests LiveDashboardDataSourceTests
    DashboardDetailIsolationTests PRViewerGitHubCoreTests PRDiffTests
    PRLifecycleEditingTests PRFormalReviewTests ActionsCheckDiagnosticsTests
    GitHubCoreSettingsServiceTests RepositoryNotificationMonitorTests
    ObservedRepositoryRemovalTests ReleaseUpdateCheckerTests GitHubRequestLogModelTests
)
selection=()
for suite in "${tests[@]}"; do
    selection+=("-only-testing:GHOrchestratorTests/$suite")
done
result="$AGENT_RESULTS_DIR/issue-41-focused-macos.xcresult"
xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator \
    -destination 'platform=macOS' -derivedDataPath "$AGENT_XCODE_DIR/issue-41-focused-macos" \
    -resultBundlePath "$result" -parallel-testing-enabled NO "${selection[@]}" \
    2>&1 | tee "$AGENT_LOG_DIR/issue-41-focused-macos.log" | xcsift || printf 'Inspect the test result below.\n'
xcrun xcresulttool get test-results summary --path "$result"
codesign --verify --strict --deep \
    "$AGENT_XCODE_DIR/github-baseline-macos/Build/Products/Debug/GHOrchestrator.app"
```

GitHubCore passed 148 tests (124 XCTest and 24 Swift Testing), and GHOrchestratorCore passed 130. The app result was 90 passed, 6 failed, and 0 skipped out of 96. All 78 cases outside `PRDiffTests` passed. The 12 passing cases in that suite included the delayed 2,100-file deep link and zero-patch Conversation check. All six failed again when selected together in a fresh test host, serially with `test-without-building`, the same DerivedData and a unique result bundle.

| `PRDiffTests` case | Failure on the pinned base |
| --- | --- |
| `testConversationFilenameOpensInlineReviewThread` | Missing WebKit view initially, then a renderer timeout on rerun |
| `testFilteringRemovesDirectoriesAndKeepsTreeRowsCompact` | Tree filter assertion |
| `testLargePRPublishesPagesAndAutomaticallyLoadsRemainingDiffs` | Diff readiness timeout |
| `testNavigationToolbarAndDiffChrome` | Missing toolbar object |
| `testOwnCommentDeletionFromNativeMenusInBothViews` | Missing native menu object |
| `testPierreRendersCodeOnlyAndVirtualizesLargeDiff` | Renderer assertion and timeout |

Tuist generation and strict signature verification of the signed Debug app passed. XCTest ran in the app host. The standalone launch helper would stop the user's running app, so standalone launch was deferred. Credential checks used injected stores. Signed Keychain upgrade, macOS 15 execution and XPC tests belong to #46–#49. Live quota, on-screen latency, IPC, startup, CPU/wakeups, memory and signed package costs remain unmeasured. Local fixture timings include normal host and build activity. The older broader capture/accessibility failures are documented separately in [T38](PLAN-menu-bar.md#t38-keep-native-test-windows-out-of-the-dock).

### Follow-on performance gates

- **Correctness and traffic.** Require the same semantic outputs, partial errors and stale-result handling on the shared fixtures, the same operation shape and no increase over the per-scenario request and decoded-byte counts above. Collapsed listing makes zero per-PR job, check-detail and comment-body requests. Two concurrent equivalent callers share one outbound read. Quiet XPC reconnect with a valid snapshot makes zero GitHub requests. For writes, inject an ambiguous reply and verify one attempted mutation and scoped read reconciliation. No extra steady-state pollers or authenticated traffic. Record any deliberate API shape change in the decision log with a remeasured workload before changing a budget.
- **Matched measurements.** #49 compares Swift in-process with Swift XPC. #32 compares Swift XPC with Rust dashboard over the same XPC path, preserving Swift in-process as a historical comparator. Use the same signed optimization mode, Mac, OS/build, architecture, toolchains, settings, release channel, delays and inputs. Pin commits, fixture digest, launch/config flags and commands alongside raw samples. Use fresh processes and empty in-memory caches for cold runs, the same pre-seeded cache and settings for warm runs, and the same timed quiet poll and reconnect windows. Use at least 30 interleaved pairs per scenario and per comparison, with a recorded run order. Record p50/p95 and range or IQR. Record build time and signed universal app and DMG sizes from the same packaging inputs.
- **Measure each layer.** Count REST and GraphQL HTTP requests, decoded payload bytes and observed quota deltas independently. Use a marker from user action to first useful view state (100 rows, Conversation content or first selected patch), plus full workload completion. Record cold and warm startup to useful content, reconnect time to valid state, bytes across XPC in both directions including snapshot and replay, combined app/service memory footprint (idle and peak), and CPU time and wakeups for the same idle/poll/expansion windows. Account for the whole process tree and label the measurement tools. Use the same instrumentation in both arms. In-process has no XPC traffic.
- **Freeze resource thresholds before candidate comparison.** First collect paired same-backend control runs on the target host at each gate. Record baseline p50/p95 and the upper bound of repeated control-to-control variation for each timing and resource metric. Record a numeric per-metric maximum and an evidence-based allowance for introducing one signed service, including its initial snapshot bytes and package overhead, before evaluating #49. #32 uses equivalent controls for Swift XPC and an explicit recorded allowance for the Rust build and adapter. The milestone lead signs off the budgets and any regressions before cutover or expanding Rust. The three fixture passes above establish traffic limits and show local timing spread. Native latency, size and resource budgets require the controlled measurements.
- **Live lane.** With an authorized isolated account, repeat the read-only scenarios with the same repository set, visibility, PR/head revisions and warm/cold order. Record REST bucket and GraphQL point deltas, throttle or permission events and any changes in inputs. Keep private data out of evidence. Fixture-only mutations remain the write evidence. Report missing live samples, missing macOS or architecture lanes, and any unstable metric as gaps. #49 requires signed compatibility and Swift feature parity before #29. #32 requires the controlled comparisons before changing the Rust scope.

## Task Board

### #45 Move authenticated refresh scheduling and notification state into the Swift backend

- status: `done`
- owner: `ipavlidakis/backend-refresh-notification-scheduling`
- base: `1cd8c8482641df2b0acd40dbd8866ff9b60b839d` is the app and package comparison tree. It matches the tested #55 head. The PR integrates on `b2f7599b5e00a3d7d2cf2ff4ff6dc94269681e55`, which also includes #56's benchmark preparation.
- verified source: `c305add40a2d731884a4ca5152b60aa4b28827eb` before this evidence entry.
- verification: Tuist generation, 159 GitHubCore cases, 130 GHOrchestratorCore cases and 134 focused signed macOS cases passed. Fixtures covered one timer per authenticated workload, equivalent dashboard refreshes, menu visibility, settings and rapid scope changes, same-head review, workflow and comment transitions, two repositories with partial signal coverage, remove/re-add, permission recovery, wake and relaunch, and sign-out while authorization and credential deletion were pending. Dashboard details, Actions diagnostics and reruns, Settings reads and native click routing passed.
- broader native suite: 211 of 231 cases passed. The same 20 capture, focus and WebKit cases failed in the retained #55 test of the app and package comparison tree. Both runs had zero skips. All seven added cases passed.
- signed verification: The Apple Development-signed Debug app passed strict deep signature verification and completed an isolated network-blocked AppKit launch on macOS 27.2.1 arm64. The existing app stayed running. The signed Keychain test restored and deleted a unique synthetic session. Wake used controlled timer resumption. Live GitHub, system sleep, native authorization prompts and macOS 15 were outside this run.
- workload: #28 parity passed 27 steps across 18 scenarios. All 11 phases matched request count, operation/status counts, decoded bytes and synthetic quota. Cold and warm collapse each used two requests and 49,863 bytes. Each approval poll used one request. Dashboard cold/warm readiness was 75.23/72.71 ms on the comparison tree and 75.20/72.29 ms on the candidate. Quiet/changed poll read and evaluation was 4.77/5.63 ms and 5.87/5.79 ms respectively. The single local fixture comparison excludes native notification authorization and delivery.
- composition audit: OAuth, dashboard listings and details, PR viewer reads and mutations, Actions checks and diagnostics, Settings and observed-repository notifications use the shared Swift backend client. Public releases retain the independent anonymous partition. Native presentation, permission, delivery, click routing and installation remain app-owned.
- evidence: AI Butler run `other-76bb797d625dfc96` retains `45-native-failure-comparison.txt`, `45-workload-comparison.tsv`, `45-composition-audit.txt`, parity JSONL, signed launch log and native result bundles.
- handoff: Ready for milestone lead review and merge. #46 owns XPC proof.

### #44 Route dashboard details, Actions, and repository discovery through the Swift backend

- owner: `ipavlidakis-bot`
- status: `done`
- base: `da84a5f81a66bb75cb2f646c8b795969802c0cfb`
- verification: Tuist generation, 159 GitHubCore cases, 130 GHOrchestratorCore cases and 94 signed native focused cases passed. Fixtures covered 31/100/101 jobs, same-head external checks, delayed and stale references, cancellation, bounded log reads, and targeted invalidation. Dashboard job rerun checks membership in the current attempt, the PR head, and write permission. A fixture dropped the POST reply and recorded one write attempt. The default app composition exercised dashboard disclosure, Actions diagnostics and reruns, Settings repository discovery, workflow and job catalogs, Insights, error recovery, and anonymous release quota isolation.
- signed verification: The Apple Development-signed Debug app passed strict deep signature verification and finished an isolated, network-blocked launch on macOS 27.2.1 arm64. The existing app stayed running. The native host restored, used and deleted a unique synthetic Keychain item. Live GitHub and macOS 15 were outside this run.
- workload: #28 parity passed 27 steps across 18 scenarios. All 11 phases matched the exact base in counts, operation/status/byte combinations and final synthetic quota per resource. Each collapsed dashboard pass made two listing requests for 49,863 bytes. Each detail disclosure resolved its existing reference directly. The new job-rerun preflight runs only on an explicit command and is covered separately from the read workload.
- broader native run: The exact base and candidate each passed 204 of 224 cases, with zero skips. The same 20 failures appeared on both revisions in capture, focus and WebKit rendering cases. The final focused run passed after correcting the synthetic comments fixture to include the review author.
- evidence: AI Butler run `other-59c5a78dca0931ca` retains `44-native-failure-comparison.txt`, `44-workload-comparison.tsv`, raw parity and workload JSONL, Swift package and signed launch logs, and Xcode result bundles.
- handoff: Ready for milestone lead review. #45 owns refresh scheduling and notification state.

### #43 Route the PR viewer through the Swift backend

- owner: `ipavlidakis-bot`
- status: `done`
- base: `0357dc9be9175fabf2e651245cef9217990a5bd4`
- verification: Tuist generation, 157 GitHubCore cases, 130 GHOrchestratorCore cases and 34 focused macOS cases passed. The fixtures covered the app's default viewer entry, shared transport, retired session isolation, independent checks, failed Files refresh, stale base/head rejection, zero Conversation patch traffic, and the one-click jump to file 2,100 at old line 5,500. Lost comment, review, lifecycle, merge and viewed-state outcomes use readback or preserve uncertainty. The review and merge fixtures verify one mutation attempt.
- signed verification: The Apple Development-signed Debug app passed strict deep verification and completed a network-blocked launch with isolated settings on macOS 27.2.1 arm64. The existing app stayed running. The signed native fixture exercised Conversation, Checks, Files and the review flow using synthetic credentials and responses. The four light and dark review sheet captures match the exact base byte for byte.
- workload: All 11 macOS request scenarios matched the exact base and all three #41 samples for request counts, operation and status counts, decoded bytes and synthetic quota. #28 parity passed 27 steps across 18 scenarios.
- broader native run: Fourteen capture, focus and rendering failures also occurred on the exact base. A reviewer-draft timeout passed on both revisions in focused reruns. The isolated-home Keychain run stalled in macOS authorization. A separate signed run restored, used and deleted a unique synthetic item in the login Keychain and reported the existing Security main-thread warning. Viewer credentials and mutations used injected fixtures.
- evidence: AI Butler run `other-cfb2eabd1699e3a0` retains the exact-base and candidate workload JSONL, comparison, package and signing logs, Xcode result bundles, and paired review captures.
- PR #54 review: Both new gated fixtures failed on `fab7d51cf9c75c132264a65eda7b9d7739243d03` and passed with the correction. A completed viewed write survives staged catalog publication with one mutation and one targeted confirmation read. A reply for a retired base/head clears pending state without changing the replacement catalog or requesting its file page. All 29 focused macOS cases passed, and the 11 traffic scenarios matched the prior PR head and exact base. The same AI Butler run retains the `43-viewed-race-*` evidence.
- handoff: Ready for milestone lead review. #44 owns the remaining concrete Actions client interfaces and the Actions and Settings migration.

### #42 Centralize the in-process Swift session and request policy

- owner: `ipavlidakis-bot`
- status: `done`
- base: `9d55dab8bffc92b7864c5fb524e715d90a30ac6b`
- verification: Tuist generation succeeded. All 153 GitHubCore tests, 130 GHOrchestratorCore tests and 106 focused macOS app cases passed with zero skips. Fixtures covered missing configuration, restored account, device-code and poll form shape, pending/slow-down behavior, success, typed denial and expiration, local timeout, cancelled and late OAuth account lookups, delayed authenticated reads across account switch and sign-out, failed persistence, anonymous revalidation, and quota isolation. An initial app run timed out waiting for the dashboard fixture. It passed after the fixture switched from a fixed yield count to an elapsed-time deadline.
- signed verification: The Apple Development-signed Debug app passed strict deep signature verification and finished an isolated, network-blocked launch on macOS 27.2.1 arm64 while the existing app stayed running. The signed test host restored, used and deleted a synthetic session in an isolated item using the existing Keychain store, then confirmed a fresh backend was signed out. macOS emitted a Security main-thread warning in the Keychain fixture. Live OAuth, the installed user's session and XPC upgrade or downgrade were outside this run.
- workload: All 11 synthetic scenarios matched the exact-base HTTP counts, operation/status counts, response bytes and quota usage. Cold and warm collapse each issued two requests and received 49,863 bytes. The feature fixture verified the authenticated dashboard and Settings requests and the anonymous release request through the default composition.
- evidence: AI Butler run `other-be8c1b4865732ff4` retains `42-final-app-summary.json`, `42-workload-comparison.tsv`, the exact-base and candidate JSONL, Swift package and signed smoke logs, and Xcode result bundles.
- PR #53 review: A delayed Actions POST reproduced the stale authenticated log and quota after sign-out. The fixed fixture confirms the POST once, keeps the public release record and leaves authenticated quota empty. Package fixtures verify that a direct write can finish after the replacement account's read and that only the retired session's diagnostics expire. Rechecked on `origin/main` at `01f88cbd0a0e9f9f234751aa8f1db3b0aa5ee2c1` including #52. All 155 GitHubCore, 130 GHOrchestratorCore and 107 focused app cases passed with zero skips. The signed launch passed, all 11 request scenarios matched this base, and the shared parity runner verified 27 steps across 18 scenarios. The same AI Butler run retains the `42-review-*` evidence.
- handoff: Ready for milestone lead review. #28 owns the shared parity runner and schema. #48 owns XPC session handoff and signed installed upgrade/downgrade.

### #41 Plan the Swift backend, XPC cutover, and Rust parity milestones

- owner: `ipavlidakis-bot`
- status: `done`
- verification: Pinned T3 Code source and all 15 native issue dependency lists checked. Three request fixture passes, 278 Swift package tests, and 96 focused app cases executed on the pinned GHOrchestrator base. The six native diff failures reproduced separately. Tuist generation and Debug signature verification passed.
- evidence: Retained the three sanitized JSONL files, package and app logs, signature log, and five Xcode result bundles in the AI Butler run `other-d497e96e922c61d6`. The per-scenario numbers and verification limits are above.
- handoff: Documentation candidate ready for milestone lead review. #27 follows #41 approval and integration. Each later issue retains its own gate in the issue map.

### #46 Prove a signed Swift XPC service on macOS 15 and later

- owner: `ipavlidakis-bot`
- status: `done`
- starting base: `da84a5f81a66bb75cb2f646c8b795969802c0cfb`
- implementation: `f1adc1ef16fd797eaa5b837b8353e194e2c867b2` embeds the private service through Tuist and adds a synthetic client to the real app target. `ccc6875c7b4d32edf5a590ff4681272824b74c23` incorporates #45 and benchmark prep from upstream `009a647999275b99906508572280a9c45aa7c3ea`. Final tested source `f3be3e5e2631884764274a24d253a4d366d42f4e` verifies the helper's executable file identity in the running, potentially translocated bundle. See the [proof procedure](Tests/XPCTransportProof/README.md).
- transport verification: Retained Developer ID build 58 passed the signed round trip, four signature rejection cases and same-client restart on macOS 15.7.7 build 24G720 in a native ARM64 Tart guest. The post-#45 build 61 repeated the matrix on both the guest and the macOS 27.2.1 build 26B131 ARM64 host. Guest service PID 802 changed to 805 after termination. The genuine service dropped wrong-client messages before echo dispatch. The genuine client rejected wrong-service replies with `NSXPCConnectionCodeSigningRequirementFailure` (4102). An altered service can receive the synthetic nonce. Future credential and feature requests must wait for a verified response.
- regression and archive verification: Tuist 4.158.2 generation, 52 focused signed native cases, 159 GitHubCore cases and 130 GHOrchestratorCore cases passed with Xcode 27.2 build 27B52. The Apple Development Debug round trip passed. Both build 61 archives use matching bundle and code-signing identities, distinct app and service identifiers, hardened runtime, empty entitlements and strict nested signatures. Both Mach-O slices deploy to macOS 15.0. Intel coverage is binary inspection.
- staging and install: Apple accepted build 61 submission `e98200c4-af52-4f5a-b0b7-c38ecb927697`. The stapled DMG SHA-256 is `cd9450fd598a52903ed9b49269ef22e05d1a9dbd0328a47579bd4e7344a29d69`. Gatekeeper and mounted round trips passed on both hosts. Replacing the verified 0.6.0 build 57 in task-owned install directories succeeded. On the guest, build 58 helper PID 850 exited before build 61 started helper 858 at the same bundle path. The equivalent host replacement advanced from helper 95300 to 95310. Earlier offline smoke launches of the 0.6.0 and default 0.7.0 apps blocked network, shared preferences and login Keychain.
- first open: The Sequoia template shipped with Gatekeeper assessments disabled. Assessment was enabled in the guest before the final matrix, replacement and first-open check. The notarized app with a synthetic quarantine attribute displayed Apple's normal Open prompt. After consent, the translocated client PID 887 received the build 61 reply from helper PID 888. Build 60 had received a reply after consent but its path-string comparison rejected the translocated helper. Build 61 passed using the running bundle's executable file identity.
- evidence: AI Butler run `other-52109d6997370d49` retains the original artifacts and `sequoia46/` with both source revisions, test logs, Xcode results, signed bundles, negative fixtures, the staging images and SHA-256 files, the first-open capture, process and code-signing logs, and the cleanup audit. The pinned Sequoia OCI digest is `sha256:9221c8e58f8c16d20571fd17ea6ede7655cfb0256a9a5efc947bf81280949738`. The dedicated guest and that cache entry were deleted after testing. Both entries have zero remaining allocated storage, and the existing `opengym` guest was preserved.
- handoff: Draft PR #57 is ready for milestone lead review. #47 owns the feature transport protocol and #48 owns saved-session compatibility across installed upgrades and downgrades.

### #48 Preserve saved sessions across the Swift XPC boundary

- owner: `ipavlidakis-bot`
- status: `in_progress`
- starting base: `a318af7636037fd43a380ca276d7acfa21ca96bc`
- verification: Run focused auth and lifecycle tests, the signed private-control proof, and an isolated installed 0.6.0 upgrade and downgrade with the deployed Keychain tuple. Leave production composition to #49.

### #28 Build a shared dashboard backend parity fixture suite

- owner: `ipavlidakis-bot`
- status: `done`
- base: `9d55dab8bffc92b7864c5fb524e715d90a30ac6b`
- verification: [`./script/verify_dashboard_parity.sh`](script/verify_dashboard_parity.sh) replayed 27 steps in 18 scenarios against in-process Swift. The independent comparator rejected changes to a verdict, HTTP count, aggregate and per-call decoded bytes, cursor, selection and synthetic quota. Cold and warm collapse each returned 100 rows over two GraphQL listing requests and 49,863 decoded bytes. Each listing used four synthetic GraphQL points and made zero per-PR detail requests.
- regression checks: Tuist generation and [`./script/github_request_baseline.sh`](script/github_request_baseline.sh) passed. All 11 macOS phases matched the three retained #41 samples for request counts, operation/status counts and decoded bytes. Strict signature verification passed for the Debug test host. The running app was preserved. Full `swift test --package-path Packages/GitHubCore --scratch-path "$AGENT_SWIFTPM_DIR/github-core"` and `swift test --package-path Packages/GHOrchestratorCore --scratch-path "$AGENT_SWIFTPM_DIR/issue-28-GHOrchestratorCore"` passed with 153 and 130 cases.
- evidence: AI Butler run `other-c415b2c80f8472d3` retains the sanitized JSONL, fixture digests, comparator checks, package logs and macOS result bundle. The fixture establishes offline semantic and traffic parity. Live quota, native latency, XPC and Rust comparisons remain outside this run.
- handoff: #49 and #30 can replay the [v1 fixture format](Packages/GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity/README.md) and pass their observations to `./script/verify_dashboard_parity.sh <adapter-output.jsonl>`.

### #27 Define and wire the in-process Swift dashboard backend boundary

- owner: `ipavlidakis-bot`
- status: `done`
- base: `e2c106d8808a489f9fab53144a98e50b91680794`
- verification: Tuist generation, 150 GitHubCore tests and 130 GHOrchestratorCore tests passed. The focused macOS cases exercised the default AppController composition, global discovery, lazy details, refresh and Actions retries. Package fixtures covered scoped warnings across pages, credential changes during a listing or job rerun, cancellation and another service rejecting a revision. The sort-label OCR failure also reproduced on the exact base.
- workload: All 11 scenarios matched the exact base and the three retained #41 samples for HTTP requests, operation/status counts and decoded bytes. Cold and warm collapse each returned 100 rows over two page requests and 49,863 bytes, with no detail requests. Expanded checks made seven requests and 7,721 bytes, re-expansion made seven and 6,789 bytes, and expanded comments made one and 465 bytes.
- evidence: AI Butler run `other-cccecf260a362c32` retains signed macOS 27.2.1 launch evidence, request JSONL, package logs and Xcode result bundles. The separate Debug process finished launch with isolated settings, no OAuth configuration and blocked network. The existing app stayed running. Fixture traffic excludes live GitHub quota and latency.
- PR #51 review: A separate Swift module with a normal `import GitHubCore` type-checks an independent backend that issues references and returns empty and populated results with typed warnings. The package fixtures check that the Swift client rejects independent references before accessing credentials or sending a request, including references with metadata matching a listed PR.
- handoff: Ready for milestone lead review. #28 owns shared parity fixtures, and #42 owns session and credential lifecycle changes.

### #49 Prepare the Swift backend comparison

- owner: `ipavlidakis`
- status: `done`
- base: `1cd8c8482641df2b0acd40dbd8866ff9b60b839d`
- scope: Offline benchmark preparation. The app cutover and controlled comparison follow #47 and #48.
- verification: The focused Swift fixture passed. Two interleaved pairs using the prebuilt Swift fixture yielded four verified runs of 27 steps across 18 scenarios. Each cold and warm listing returned 100 rows over two requests and 49,863 bytes. Replaying all three retained #41 samples matched their 11 traffic phases. The runner rejected changed parity bytes, missing model-readiness measurements, mismatched metrics coverage and a short control run. A synthetic metrics replay confirmed paired deltas and percentile calculations. Synthetic arm timeouts retained partial evidence, exercised wrapper cleanup and the direct-command kill fallback, and preserved an independent process.
- evidence: AI Butler run `other-0cb50e5a914f5beb` retains `results/backend-benchmark-pr-smoke/`, `logs/backend-benchmark-pr-contract.log` and `logs/backend-benchmark-pr-timeout.log`. The unchanged app and packages retain their #55 build and test evidence.

#### Replay and pairing

Source the AI Butler artifact environment from this checkout. Build and verify the in-process package fixture once, then launch it afresh for each sample. Both smoke arms use Swift in-process.

```bash
./script/verify_dashboard_parity.sh
fixture_cmd="env DASHBOARD_PARITY_REPORT=1 swift test --package-path Packages/GitHubCore --scratch-path \"$AGENT_SWIFTPM_DIR/github-core\" --filter DashboardParityTests --skip-build"
python3 script/benchmark_backends.py --a "$fixture_cmd" --b "$fixture_cmd" \
    --output "$AGENT_RESULTS_DIR/backend-benchmark-smoke"
```

Set `--b` to the prebuilt XPC adapter command when #47 and #48 are integrated. The runner parses each command as an argument list. A wrapper can select a fixture profile, own its child processes and write prefixed observations to standard output. Replay the same versioned input and transport behavior in both arms. In the default format, emit `DASHBOARD_PARITY ` followed by each #28 observation. The existing comparator checks every run against the fixture, including synthetic quota, and reports dashboard operation elapsed time from the adapter. Each listing should return 100 rows over two HTTP requests and 49,863 decoded bytes. The first listing starts with a fresh backend and the second reuses it.

For native model readiness and broader traffic, prebuild the hosted `GitHubRequestBaselineTests` from the [#41 runner](script/github_request_baseline.sh) with `build-for-testing` in each task-owned DerivedData path. Use the same signed optimization configuration, serial macOS destination and test selection for both arms. The wrapper runs `test-without-building` with a fresh result bundle and retains xcsift-filtered output and the full test log in the artifact run. Forward the `GITHUB_REQUEST_BASELINE ` lines to the benchmark command with `--format native --native-reference "$baseline_jsonl"`, where `baseline_jsonl` is one retained #41 sample. The test makes the workload assertions. The runner checks the 11 recorded traffic phases against the reference by scenario, operation, status, decoded bytes and synthetic quota. Concurrent replies can receive different cumulative quota readings. The cutover owner still needs to route that test's fixture transport and entry points through the selected backend.

For future app, process or package collectors, use `--format metrics`. Each `BACKEND_BENCHMARK ` line carries a `scenario`, optional `step` and numeric `metrics` object with units in the keys, for example `{"scenario":"quiet-poll","metrics":{"windowMs":10000,"combinedCpuMs":5}}`. Use identical measurement coverage in paired commands. Capture XPC-only timings in dedicated XPC controls. Record the in-process reconnect metric as inapplicable in the comparison report.

Each new output directory has `plan.json` with commands, host, revisions and fixture provenance, `order.jsonl` with actual run order, and a log and raw JSONL per arm per pair. `summary.json` reports each arm and the paired B−A differences with count, min, median p50, nearest-rank p95 and max. A command, parity, traffic or coverage failure ends the run with the partial artifacts available for diagnosis.

Each arm command has a 120-second default timeout. Set `--arm-timeout SECONDS` to suit the workload. On timeout, the runner retains the attempted pair and arm in the run order, saves the arm log and any emitted observation lines, and stops without a summary. It sends `SIGTERM` to the direct command and allows up to five seconds for cleanup before terminating that same command with `SIGKILL`. Wrappers must handle `SIGTERM` and clean up their own task-owned descendants within that window.

Run the formal `control` lane first with both arms on the same backend. Alternate A/B and B/A serially with at least 30 pairs per scenario on the quiet target host. Schedule the collection windows around other builds and profiling, and invalidate pairs affected by interruptions. Record adapter SHAs, signed build and toolchain details, OS and architecture, release channel, fixture delays, isolated settings, cache seed, window lengths and launch flags in `--context` or an artifact referenced there. Use a fresh process for each cold run, the same deterministic seed for each warm run, equal idle and poll windows, and the same instrumentation in both arms. Derive noise bounds from repeated control pairs and obtain the milestone lead's numeric budget sign-off before the `comparison` lane. The smoke lane validates execution and evidence format. Its timings have no role in setting budgets.

#### Collection boundaries

| Metric | Measurement and remaining work |
| --- | --- |
| Dashboard, useful content and completion | #28 reports operation elapsed time and exact offline traffic. #41 reports model readiness for 100 rows, Conversation and the first selected patch, plus scenario elapsed time. The hosted readiness marker includes fixture polling granularity. For on-screen latency, use the same action and first useful rendered-state markers on both signed app modes. |
| Cold and warm startup | From fixture-controlled launch to first useful rendered content, using a monotonic clock and fresh app and service PIDs. A warm launch pre-seeds the same settings and supported cache state before timing. The current #28 and #41 cold and warm listings time work after their respective test hosts have launched. |
| Reconnect | For interruption and for service death, time from the injected lifecycle event to first valid snapshot applied by the app. Preserve the service and valid snapshot in the quiet reconnect case and assert zero HTTP. Record the service incarnation and which path resumed, resnapshotted or refetched. |
| CPU and wakeups | For explicit task-owned app and service PIDs, collect start/end deltas with `proc_pid_rusage` for user and system CPU time, package idle wakeups and interrupt wakeups. Report the two wakeup counters separately. Sum app and service deltas for the same idle, poll and expansion windows, recording PID changes or missing samples. For windows with a restart, capture both service incarnations or mark the window incomplete. |
| Memory | Sample per-PID physical footprint with `proc_pid_rusage` on a fixed cadence across the same windows. Keep per-process readings and report the sum at aligned idle and peak sample times. Label the peak as sampled and retain the interval. Report helper footprints too when the scenario launches them. |
| IPC | Count messages and encoded envelope bytes by direction and phase at the app/service boundary, including the first snapshot and replay. Record the measurement boundary. NSXPC wire framing or out-of-line transport cost needs its own observation before it can be reported. In-process XPC traffic is zero. |
| Build and package | Time isolated matching Release builds with `/usr/bin/time -p`. Use matching signed universal archives and packaging inputs. Count logical regular-file bytes in the app, report the embedded service size separately, and use `stat -f %z` for the DMG file. Run this later alongside #49's signed packaging gate. |
