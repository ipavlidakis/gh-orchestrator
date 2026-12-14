# GitHub integration plan

## Milestone 1 delivery plan

### GC08: Review and sequence the GitHub integration milestone

- status: `done`
- owner: `project-lead`
- Scope: review the current app and T3 Code, agree on measurable acceptance checks, file milestone issues, and assign the first independent tasks.
- Verification: Reviewed `f9792bb18ee3` against pinned T3 Code source and incorporated an independent plan review. All 83 GitHubCore and 127 GHOrchestratorCore tests passed. Filed ten issues with explicit dependencies in milestone 1 and delegated #9 and #10 in separate checkouts at the same base. Performance measurement starts in #9.

The app already uses a single Swift `GitHubClient`. PRs #5 and #6 established the standalone package, #7 added the project skills, and #8 moved the app onto the package and preserved accessible PRs when GitHub denies some search rows. This review starts from GH Orchestrator `f9792bb18ee3` and [T3 Code `a580c0957805`](https://github.com/pingdotgg/t3code/commit/a580c0957805a138ad32e9e5d55495ed72406770). The comparison covers repository source. Live app latency and API cost still need measurement.

### Decision log

- 2026-12-14. Keep one direct Swift client, the current device flow and Keychain selection, and the existing dashboard and notification schedules. Apply T3 Code's narrow reads, resource-specific freshness, and write reconciliation within those boundaries. The production app continues to run locally without a companion service.
- 2026-12-14. Treat request count, response payload bytes, GraphQL points, and time to useful content as separate measures. Capture the existing workload before changing production behavior. Use deterministic request and correctness checks for CI and repeat latency comparisons on the same host and workload.
- 2026-12-14. Publish milestone PRs as `ipavlidakis-bot`. The project lead reviews the actual PR diff and approves the verified head as `ipavlidakis`. Each issue has one owner and a separate checkout. The lead schedules overlapping changes and records the verified base, head, and results before approval.

### Findings at the current base

| Surface | GH Orchestrator | Behavior to adopt |
| --- | --- | --- |
| Dashboard | Global search includes nested comments and check contexts. `LiveDashboardDataSource` waits for job enrichment before returning rows. Existing disclosure controls infer availability from loaded detail arrays. | Use narrow search rows and a check verdict. Represent available, loading, and empty detail explicitly. Load selected details on demand. Preserve partial-access warnings, filters, ordering and the visible review and merge states. [T3 listing query](https://github.com/pingdotgg/t3code/blob/a580c0957805a138ad32e9e5d55495ed72406770/packages/source-control-github/src/server/pullRequestListings.graphql) |
| Read policy | GitHubCore has credential-scoped Actions caches and advances job pages using the total count or page size. The common executor treats 304 as a failure and drops retry headers before operation-level policy can use them. | Share identical in-flight reads. Add conditional REST reads for supported resources and isolate results by host, credentials, representation, and inputs. Back off when GitHub asks. [T3 conditional checks](https://github.com/pingdotgg/t3code/blob/a580c0957805a138ad32e9e5d55495ed72406770/packages/source-control-github/src/server/gitHubConditionalChecks.ts) |
| Notifications | The monitor polls enabled repositories with the rich dashboard loader and uses a single refresh result. A failed fetch keeps the full previous baseline. Delivery authorization can suspend after the generation check. | Fetch only enabled signals, batch within limits, and advance complete baselines per repository and signal. Recheck account and settings before delivery. Refresh same-head changes and periodically reconcile signals that abbreviated reads can miss. [T3 watch planning](https://github.com/pingdotgg/t3code/blob/a580c0957805a138ad32e9e5d55495ed72406770/apps/server/src/orchestration-v2/PullRequestWatchReactor.ts) |
| PR viewer | Opening Conversation starts the file and patch pipeline. Refresh can restart it after a visit to Files changed. Check pagination can request the whole summary again. | Load patch data on demand and preserve deep links and last-good Conversation. Share bounded reads by revision. Load checks independently. [T3 PR API](https://github.com/pingdotgg/t3code/blob/a580c0957805a138ad32e9e5d55495ed72406770/packages/source-control-github/src/server/GitHubPullRequestApi.ts) |
| PR and Actions writes | The app supports edits, discussion actions, reviewer requests, line comments, viewed state, merges, and job reruns. Its per-action refresh behavior varies. Formal PR review submission, ready/draft and close/reopen, editable comments, and native check logs remain parity gaps. | Reconcile only the views affected by a write. Bind reviews to the displayed head and preserve drafts on rejection. Add native actions where GitHub reports permission. [T3 PR service](https://github.com/pingdotgg/t3code/blob/a580c0957805a138ad32e9e5d55495ed72406770/apps/server/src/pullRequest/PullRequestService.ts) |

### Delivery order and ownership

| Work | Depends on | Acceptance |
| --- | --- | --- |
| [Request metrics and repeatable baseline](https://github.com/ipavlidakis/gh-orchestrator/issues/9) | Current main | Name operations and measure transport duration, decoded payload bytes and quota independently. Measure cold and warm dashboard, quiet and changed notification polls, Conversation and expanded Files and Actions. Cover 100 PRs and a long job collection. Fixture results are repeatable and scrubbed. Report live observations separately. |
| [Shared reads and rate-limit policy](https://github.com/ipavlidakis/gh-orchestrator/issues/11) | #9 | At most one outbound read per identical in-flight key. Cancellation of one subscriber preserves another. Exercise account changes, late responses, forced refresh, bounded cache, authorized 200/304, missing validators, forbidden 403, quota 403/429, and GraphQL rate-limit responses. Never automatically replay writes. |
| [Lightweight dashboard and expanded details](https://github.com/ipavlidakis/gh-orchestrator/issues/12) | #9, #11 | Zero job or review-comment-body reads with rows collapsed. First rows appear while a detail response is blocked. Aim for at least 50% fewer response payload bytes on the fixed 100-PR workload. Report GraphQL points and first-content latency independently. Preserve row status, disclosure, filters, warnings, and 31/100/101-job expansion. |
| [Trigger-specific notification reads](https://github.com/ipavlidakis/gh-orchestrator/issues/13) | #9, #11 | Creation-only makes zero comment or job reads. Use authoritative run state for workflow-only alerts. Cover every saved trigger and filter, unchanged head with changed review/check/comment, missing search coverage, two-repository partial failure and recovery, account switches, duplicates, and settings changes during authorization. |
| [On-demand viewer diffs](https://github.com/ipavlidakis/gh-orchestrator/issues/10) | Current main | Conversation makes zero patch requests on first open and on refresh after visiting Files changed. Preserve the one-click jump to file 2,100 at old line 5,500. Cover base-only changes, force-push, stale completions, renames, file and memory caps, visible fallback, and drafts. |
| [Viewer refresh and write reconciliation](https://github.com/ipavlidakis/gh-orchestrator/issues/14) | #10, #11 | Keep last-good Conversation on refresh. Page checks independently. A targeted write updates only affected resources and invalidates matching cache entries. Exercise writes racing stale reads, ambiguous write responses and explicit recovery. Preserve permissions, cursors, selections and drafts where valid. |
| [Formal PR reviews](https://github.com/ipavlidakis/gh-orchestrator/issues/15) | #14 | Submit Comment, Approve and Request changes through the native viewer, with optional line comments where supported. Pass the reviewed commit ID. Test stale heads, moved bases, permissions, partial failure, and duplicate prevention. Account for the race between the freshness check and GitHub's review write. |
| [PR lifecycle and comment editing](https://github.com/ipavlidakis/gh-orchestrator/issues/16) | #15 | Add draft/ready, close/reopen and editing of permitted comments. Preserve merge controls and drafts. Verify denied, stale and successful transitions with typed errors and affected-view refresh. |
| [Actions diagnostics](https://github.com/ipavlidakis/gh-orchestrator/issues/17) | #12, #14 | Open bounded logs on demand for supported GitHub Actions checks. Reuse the existing job retry and add failed-run retry only where supported. Keep external check links, terminal outcomes, current rerun attempts and explicit permissions visible. |
| [Release metadata refresh](https://github.com/ipavlidakis/gh-orchestrator/issues/18) | #11 | Share equivalent startup/manual reads, honor wake freshness, and reuse public 304 payloads. Keep public quota separate from authenticated quota. Preserve current release selection and installer policy. |

### GC17: Actions check diagnostics and failed-run retry

- status: `done`
- owner: `github-actions-diagnostics`
- scope: [Issue #17](https://github.com/ipavlidakis/gh-orchestrator/issues/17), based on `0d612aa7d6c8381f68128a94220a4ef29f03b0d1`.
- decision: Keep job and workflow links in place and use a native detail popover. Read only the requested job log as bounded plain text. Retain the job's own attempt when known. A failed-run retry requires a completed failed run, a verified current attempt and head, and repository write access. GitHub makes the final authorization decision.
- verification: Tuist generation and signed app verification passed on Xcode 27.2. GitHubCore passed 135 tests, including the production URLSession loopback fixtures, and GHOrchestratorCore passed 130. The macOS test host passed all four Actions diagnostics cases and 60 cases in the focused run. The seven other Viewer cases failed on both the candidate and the exact parent. Reviewed light, dark, and expired-log fixture captures. GitHub retries and log bodies were exercised with fixtures. The existing app stayed running, so the launch check used the signed XCTest host.

Begin metrics and diff work in parallel. Compare the retained baseline before landing consumer optimizations. Dashboard and notification teams own separate app paths. Coordinate shared transport changes by interface and integrate viewer changes in order because their models and tests overlap. Keep broader PR creation, merge queue and stacks, GitHub Issues UI, and other forges as product decisions after the desktop workflows above. The existing GitHub links remain usable for these operations.

Each implementation lead applies the repo's team, development, test, and review skills. Use GitHubCore and affected app tests, unique result bundles, Tuist generation, and signed native launch verification when app behavior changes. For user-facing changes, check the affected native surface and the states in its feature plan. Run authenticated reads with the app session where available. Exercise writes with fixtures and report the scope of any live verification, the exact candidate SHA, and existing failures separately. The existing [milestone](https://github.com/ipavlidakis/gh-orchestrator/milestone/1) lists the work and its due date.

### GC15 — Submit formal PR reviews

- status: `done`
- owner: `github-formal-pr-reviews`
- scope: [Issue #15](https://github.com/ipavlidakis/gh-orchestrator/issues/15) on `0d612aa7d6c8381f68128a94220a4ef29f03b0d1`.
- decision: Keep a local draft bound to the displayed base and head. Use the existing native comment sheet as the visual reference and allow a diff comment to join the draft. Submit the outcome and annotations together with GitHub's reviewed commit OID. Recheck current authorship, PR state, lock and revisions with the write's credentials. GitHub evaluates any additional account and repository restrictions on submission.
- decision: Treat a lost or partial response as potentially posted. Preserve the draft, block another submission, and allow a read-only check for the posted review. A stale draft keeps its annotations until the reviewer removes or reselects them against the refreshed diff.
- verification: 126 GitHubCore tests and 18 focused macOS tests passed, including the native sheet, all three outcomes, self-review and server denials, invalid lines, stale refs, an accepted older commit, uncertain-response recovery, duplicate prevention, and the one-off line comment regression. Tuist generation and strict Debug signature verification passed. Standalone launch was deferred while the existing app was running.
- GitHub contract: Read-only GraphQL checks validated the mutation document, the permission and revision fields, and historical line coordinates. GitHub has accepted approvals on draft pull requests. The schema exposes no per-outcome viewer permission or atomic expected base/head constraint. A base or head can move after preflight while GitHub accepts the named commit. The viewer applies the confirmed review and displays the reviewed commit when its revalidated revision differs. [GraphQL review fields](https://docs.github.com/en/graphql/reference/pulls#addpullrequestreviewinput) · [REST review commit behavior](https://docs.github.com/en/rest/pulls/reviews#create-a-review-for-a-pull-request)
- reconciliation: The confirmation read requires one new review from the same credentials matching the outcome, commit, body, and annotation count. Annotated reviews must also match original line coordinates and sides. The check covers the latest 20 reviews and up to 100 thread starts. Inconclusive results retain the window-local draft and keep submission disabled.

## Original architecture review

Start the Swift rewrite with an independent `GitHubCore` package. Measure one dashboard refresh before changing fetch behavior. Then defer job and comment reads until a feature needs them. Keep direct GitHub HTTP, OAuth device flow, and Keychain in the app's production configuration.

This plan reviews public T3 Code main at [`1d667c9095e4`](https://github.com/pingdotgg/t3code/commit/1d667c9095e421fbc8e15194af528968ebe3c325) and GH Orchestrator at `35db93ae2dd4`. Public main can differ from an installed T3 release. The review traces source. The performance targets below set goals for the first implementation.

## Package boundary

Ship one SwiftPM library product and target named `GitHubCore` under `Packages/GitHubCore`. Give it its own manifest, tests, and fixtures. The package builds without Tuist or any sibling target. The app imports it directly. A CLI can use the same public interface with its own inputs.

| GitHubCore owns | The client owns |
|---|---|
| OAuth requests, responses, and token polling rules. | The OAuth client ID and scopes. Opening the browser, sign-in lifecycle, and selection of the credential store. |
| REST and GraphQL, pagination, request limits, caching, shared reads, and diagnostics. | The API and OAuth endpoints, HTTP transport, and credential source. Supply policy for any cache or retry behavior the caller enables. |
| Repositories, pull requests, comments, reviews, mutations, checks, Actions, and typed change signals. | Repository selection, display settings, when to refresh, notification rules, and notification delivery. |
| Diff reads, patch parsing, navigation data, and revision checks. GitHub Release metadata and asset retrieval. | Renderers, window state, release repository and selection policy, and native macOS installation. |

Build the client once in the app's startup wiring. Inject it into app features. Supply the transport and credential source at construction. Pass operation-specific values with each call. Make required values explicit in the API and return typed errors for invalid inputs. Keep credentials, configuration paths, and host selection under caller control. The app keeps its existing Keychain service and account identifiers. The package calls the injected credential interface.

Expose typed asynchronous operations and value types. Keep request paths, queries, wire types, and caches internal. Reuse existing types and interfaces where they fit. Add a protocol only when the caller must supply a dependency or replace an implementation for tests. Use ordinary initialization. Supply a clock where refresh or retry behavior needs it. Keep SwiftUI, AppKit, Keychain access, and app settings out of the package.

The current transport can create a default Keychain store and assume public GitHub endpoints. Move those choices to the app's startup wiring. Move pure GitHub models and services to `GitHubCore`. Move app-specific models and settings to their consuming feature. This keeps the package usable by a CLI with no app configuration. [Transport defaults](Packages/GHOrchestratorCore/Sources/GHOrchestratorCore/GitHub/GitHubAPIClient.swift#L30), [Keychain identifiers](Packages/GHOrchestratorCore/Sources/GHOrchestratorCore/Auth/GitHubCredentialStore.swift#L10), [app wiring](App/Sources/AppController.swift#L59)

## Where GH Orchestrator spends work

1. **Every dashboard page contains details.** Global search already discovers authored PRs and requested reviews across repositories. Each page also reads review threads, comment bodies, and check contexts. [Snapshot queries](Packages/GHOrchestratorCore/Sources/GHOrchestratorCore/GitHub/PullRequestSnapshotService.swift#L127)
2. **Dashboard rows wait for Actions jobs.** The data source waits for the jobs of every distinct workflow run. The job cache already reuses terminal results when all sibling checks agree. Active runs and cache misses still enter the critical path. A job fetch failure can block the whole refresh. [Dashboard data source](App/Sources/MenuBar/DashboardDataSource.swift#L48), [job enrichment](Packages/GHOrchestratorCore/Sources/GHOrchestratorCore/GitHub/ActionsJobsEnrichmentService.swift#L34)
3. **Notifications use the same rich loader.** The notification monitor has its own timer and broader watched-repository scope. It runs the same enrichment even when a repository only requests PR creation alerts. The two features share a data source, but can issue overlapping work. [Notification poll](App/Sources/Notifications/RepositoryNotificationMonitor.swift#L82), [trigger evaluation](Packages/GHOrchestratorCore/Sources/GHOrchestratorCore/Notifications/RepositoryNotificationEventEvaluator.swift#L223)
4. **Conversation open also starts the diff.** The viewer starts summary, activity, and thread reads. Window presentation also starts the file catalog and patch loaders. Those loaders can fetch all available pages while Conversation is visible. This preserves delayed filename links today. [Window presentation](App/Sources/PRViewer/PRViewerWindow.swift#L30), [patch loop](App/Sources/PRViewer/PRDiffModel.swift#L86), [PV27 acceptance](PLAN-pr-viewer.md#L58)

## Feature comparison

### Accounts, repositories, and PR lists

T3 combines direct GraphQL and REST with credentials from its GitHub App, saved settings, the environment, or `gh`. It can route requests through a CLI-configured socket. Its provider searches multiple repositories per host. It checks search coverage and can use a repository's own PR list. The listing asks for one check verdict. It fetches line counts and unresolved mergeability separately. It also seeds previews from rows already read. [Credential policy](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/packages/source-control-github/src/server/GitHubRequestPolicy.ts#L317-L383), [HTTP transport](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/packages/source-control-github/src/server/GitHubHttpClient.ts#L12-L37), [listing query](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/packages/source-control-github/src/server/pullRequestListings.graphql#L1-L78), [provider coverage](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/packages/source-control-github/src/server/GitHubPullRequestProvider.ts#L270-L360), [preview seeding](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/apps/server/src/pullRequest/PullRequestService.ts#L1989-L1998)

Keep the app's global categories and repository catalogue. Copy the smaller query and delayed detail reads. Retain search pagination, deduplication, and visible limit errors. Test a repository-list fallback for watched repositories when search omits them. Repository listing alone cannot replace the global categories. Count a PR as ready only when GitHub reports that it has no conflicts. [Current search scopes](Packages/GHOrchestratorCore/Sources/GHOrchestratorCore/GitHub/PullRequestSnapshotService.swift#L85), [repository catalogue](Packages/GHOrchestratorCore/Sources/GHOrchestratorCore/GitHub/RepositoryListService.swift)

T3's GitHub App sign-in requires a configured client ID. Its mobile push clients use a relay, whose production delivery behavior this review did not test. The reviewed PR read and write paths call GitHub's APIs directly. [GitHub App configuration](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/packages/shared/src/FeatureFlags.ts#L9-L20), [relay contracts](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/packages/contracts/src/relay.ts#L1090-L1139)

### Refresh, checks, Actions, and notifications

T3 uses separate cache lifetimes for listings, details, checks, and diffs. It batches summary and watch queries with GraphQL aliases. For checks, it can revalidate REST resources with ETags and fall back to GraphQL. After GitHub accepts a write, T3 invalidates the affected reads and signals its clients. For watched PRs, its reactor groups targets, checks small change snapshots, and still rereads periodically to catch comment edits. These are app and server signals. GitHub changes can still require polling. [Cache lifetimes](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/apps/server/src/pullRequest/PullRequestService.ts#L136-L151), [GraphQL batches](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/packages/source-control-github/src/server/GitHubPullRequestApi.ts#L2020-L2084), [conditional checks](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/packages/source-control-github/src/server/gitHubConditionalChecks.ts#L54-L173), [invalidation](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/apps/server/src/pullRequest/PullRequestService.ts#L4357), [watch reactor](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/apps/server/src/orchestration-v2/PullRequestWatchReactor.ts#L198-L232)

T3 exposes check logs, workflow approval, and check reruns. Its rerun logic can choose a job or a failed workflow run. GH Orchestrator also tracks historical workflow success and duration, step links, and local alerts per repository. Keep these paths. Start each read only when a view or an enabled trigger needs it. Follow the jobs endpoint's pagination links. The current enrichment loader reads only the first page. [T3 Actions operations](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/packages/source-control-github/src/server/GitHubPullRequestApi.ts#L3262-L3388), [workflow approval](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/packages/source-control-github/src/server/GitHubPullRequestApi.ts#L3035-L3065), [current jobs read](Packages/GHOrchestratorCore/Sources/GHOrchestratorCore/GitHub/ActionsJobsEnrichmentService.swift#L207), [Actions Insights](PLAN-actions-insights.md), [notification settings](PLAN-notifications.md)

### PR details, comments, and writes

T3 uses separate GraphQL operations for details, activity, review threads, and replies. It creates PRs and submits formal reviews through REST. It also supports title and description edits, draft and ready states, close and reopen, and reviewer, label, and comment changes. The same provider handles merges and merge queues. Its review path checks the expected head before submission. [Activity reader](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/packages/source-control-github/src/server/GitHubPullRequestApi.ts#L2429-L2491), [review queries](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/packages/source-control-github/src/server/pullRequestReviews.graphql#L91-L258), [mutations](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/packages/source-control-github/src/server/pullRequestMutations.graphql#L76-L249), [review submission](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/packages/source-control-github/src/server/GitHubPullRequestApi.ts#L3391-L3575), [PR creation](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/packages/source-control-github/src/server/GitHubSourceControlProvider.ts#L1214-L1247)

GH Orchestrator supports text edits, description tasks, comments, replies, comment deletion, reactions, and thread resolution. It also supports reviewer requests, line comments, viewed files, merge, and auto-merge. Keep the existing payloads and permissions. Update the changed fields from GitHub's response. Then revalidate the affected sections. Consider comment editing and review drafts with Approve or Request changes in the parity phase. Consider state changes such as draft, ready, close, and reopen in that phase. Use GitHub links for local checkout, stack, and queue workflows where the app lacks native support. [Current write interface](Packages/GHOrchestratorCore/Sources/GHOrchestratorCore/GitHub/PullRequestDetailService.swift#L3)

### PR diffs and file state

T3 tries a bounded full diff for ordinary PRs. It falls back to paged REST file patches when GitHub refuses or truncates that response. It can extract an omitted file from a larger full diff within a separate byte limit. Commit diffs start with the paged path. T3 uses the same `@pierre/diffs` library family as GH Orchestrator. Neither path requires cloning the remote PR to display its patch. [T3 diff reads](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/packages/source-control-github/src/server/GitHubPullRequestApi.ts#L2495-L2575), [T3 renderer](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/apps/web/src/components/pullRequest/PullRequestCodeTab.tsx#L2148), [GitHub file limits](https://docs.github.com/en/rest/pulls/pulls#list-pull-requests-files)

Keep the local renderer. Move diff scheduling and patch assembly into Swift. Consider the full-diff path for measured small PRs. Preserve a distinct Swift path for GitHub viewer state and exact revision checks. GitHub's file list stops at 3,000 files. Test missing patches, renames, deleted lines, binary files, and navigation to a file late in the catalog.

### App releases and installation

T3's desktop updater uses GitHub or a managed feed through Electron. It checks after startup and wake, polls hourly, and retries a failed background check after a delay. It supports stable and nightly channels, staged downloads, and explicit installation. GH Orchestrator checks the latest stable GitHub Release at startup and every 24 hours when enabled. Its installer downloads a DMG and its SHA-256 file. Homebrew has a separate distribution path. [T3 schedule](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/apps/desktop/src/updates/DesktopUpdates.ts#L1194-L1239), [T3 feed selection](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/apps/desktop/src/updates/DesktopUpdates.ts#L1472-L1490), [GH Orchestrator release lookup](Packages/GHOrchestratorCore/Sources/GHOrchestratorCore/Updates/GitHubReleaseUpdateChecker.swift#L79), [DMG installation](App/Sources/Updates/SoftwareUpdateInstaller.swift#L36)

Copy the startup delay, wake freshness check, coalescing, and bounded retry as Swift behaviors. Keep the stable channel and current cadence initially. Use conditional release reads when GitHub supplies a validator. Preserve the current offer if a background request fails. Check the mounted bundle's expected signing identity before handing it to the installer. Preserve checksum checks, explicit install, and Homebrew distribution. The current helper deletes the installed bundle before it moves the staged copy. Use a Swift replacement step that retains a recovery copy until installation succeeds. Keep release requests in a separate public cache. [App replacement helper](App/Sources/Updates/SoftwareUpdateInstaller.swift#L217), [Apple distribution and Gatekeeper](https://developer.apple.com/macos/distribution/)

## Implementation order

Each estimate is for one engineer. Land each phase after its acceptance checks pass.

### GC01: Build and verify the standalone library

- status: `done`
- owner: `codex-main`
- scope: Add the typed GitHub operations beside the existing package. Verify the library and a separate CLI. The app migration is a later task.
- verification: The foundation passed 16 tests. The complete package passed 77 tests. A CLI built against a standalone copy and read `cli/cli#13152` through the public API with a fixture transport. Tuist generation and the existing app build passed. The existing core passed 131 tests.
- review: The extraction scopes Actions caches to the supplied credentials, preserves typed request errors and cancellation, and reads all pages of workflow jobs. Existing app wiring still uses `GHOrchestratorCore`.

### GC02: Document and organize GitHubCore

- status: `done`
- owner: `codex-main`
- scope: Document the public interface with DocC. Group files by feature and give each top-level definition its own file. Prefer focused components and instance methods while preserving package behavior.
- verification: DocC built with warnings treated as errors. All 77 GitHubCore tests and 131 existing core tests passed. A standalone CLI built against a copy of GitHubCore and read `cli/cli#13152` with a fixture transport. Tuist generation and the macOS app build passed. Swift symbol graphs confirmed the same 645 public declarations.
- review: The review confirmed public compatibility. The package now documents which Actions reads use the caller's page limits. Pull request models live with the pull request operations. The two public static helpers retain their existing call syntax.

### GC03: Make GitHubClient the public facade

- status: `done`
- owner: `codex-main`
- scope: Put GitHub operations directly on `GitHubClient`. Keep request, response, and dependency types public. Keep services and caches inside the package and preserve operation behavior.
- verification: All 80 GitHubCore tests and 131 existing core tests passed. DocC built with warnings treated as errors. A separate CLI built against a copy of the package and used one client to read pull requests, workflows, and a public release with fixture responses. Tuist generation and the macOS app build passed.
- review: Verified that the client exposes the existing operations directly. The Actions tests cover account switches, different page limits on the same client, and a retry after an incomplete GraphQL job response.

### GC04: Document package setup and usage

- status: `done`
- owner: `codex-main`
- scope: Document how a separate Swift package can import GitHubCore and use the public facade.
- verification: The README's manifest and CLI source built verbatim against a separate copy of the package. All 80 GitHubCore tests passed.

### GC05: Adopt GitHubCore in the macOS app

- status: `done`
- owner: `codex-migration`
- scope: Route the app's GitHub operations through one GitHubClient. Preserve app policy, the existing refresh schedule, and the UI.
- verification: Tuist generation and `./script/build_and_run.sh --verify` passed with Xcode 27.2. GitHubCore passed 80 tests. GHOrchestratorCore passed 127 tests.
- app verification: All 142 tests in the final run passed. The run excluded 23 screenshot and accessibility failures that also failed on `main` at `9162ebf` on this Mac.
- fixtures: Tested OAuth polling and late sign-out, dashboard, notification delivery, job retry, repository discovery, Actions Insights, PR reads and writes, delayed diff navigation, and release lookup. Writes used mock responses. This Mac had no saved app OAuth session for a live authenticated check.
- review: The review identified public release quota replacing signed-in quota. The app now uses authenticated request metrics for quota summaries. The request log still displays public release requests.

| Production entry point | Previous path | GitHubCore path |
|---|---|---|
| Settings sign-in and sign-out | `GitHubAuthController` and legacy device flow | `SwiftGitHubBackend` calls `startDeviceAuthorization` and `pollDeviceAuthorization`. It restores, saves and deletes the session through the existing Keychain store. The app presents the code and opens the browser. |
| Dashboard refresh, disclosures, and job reruns | Snapshot, enrichment, and retry services | The Swift backend supplies `loadDashboard`, `loadDashboardChecks`, `loadDashboardReviewComments`, and `rerunDashboardWorkflowJob` using scoped dashboard references. |
| Repository alerts | Snapshot and enrichment services | The notification adapter uses the shared client's notification operations. |
| Settings repository picker, workflow filters, and Actions Insights | Repository, workflow, job, and Insights services | The Swift backend supplies `listRepositories`, `listWorkflows`, `listWorkflowJobNames`, and `loadActionsInsights`. |
| PR window summary, checks, activity, review threads, and replies | `PullRequestDetailService` | `pullRequest`, `pullRequestActivity`, `pullRequestReviewThreads`, and `reviewThreadReplies`. |
| PR edits, task toggles, comments, reactions, thread resolution, reviewers, and merge | `PullRequestDetailService` | The typed text, conversation, reviewer, and merge methods on `GitHubClient`. |
| File catalog, patch pages, revision reads, line comments, and viewed state | `PullRequestDetailService` | The typed diff, line comment, and viewed-state methods on `GitHubClient`. |
| Startup and manual release checks | `GitHubReleaseUpdateChecker` | `latestPublicRelease`. The app selects the DMG and checksum. The installer downloads both assets. |

### GC06: Handle inaccessible pull requests in dashboard results

- status: `done`
- owner: `codex-migration`
- scope: Show accessible PRs when GitHub denies access to individual search results. Explain the missing results in the dashboard.
- verification: A live refresh returned one accessible PR and five forbidden search rows. The fixed dashboard data source returned the accessible PR and the GitHub access warning.
- tests: All 83 GitHubCore tests and 143 app tests in the final run passed. The app run excluded the 23 GC05 baseline failures. Tuist generation and signed build and launch passed.

### GC07: Move the dashboard access warning into the header

- status: `done`
- owner: `codex-migration`
- scope: Show the access warning at the trailing edge of the dashboard header. Show the full GitHub message on hover.
- verification: All 143 app tests in the final run passed with the GC05 baseline exclusions. Tuist generation and signed build and launch passed.

### GC09: Measure GitHub request cost and establish a repeatable performance baseline

- status: `done`
- owner: `github-core-request-baseline`
- scope: Add operation-aware GitHubCore diagnostics and record the pre-optimization fixture workload for [issue #9](https://github.com/ipavlidakis/gh-orchestrator/issues/9) from `f9792bb18ee348f40942a073ba5e03529251ae21`.
- repeat: Source the host artifact environment and run [`./script/github_request_baseline.sh`](script/github_request_baseline.sh). The script runs the macOS fixture and writes sanitized request metrics to the host artifacts.
- baseline: Across three runs, the cold and warm 100-PR dashboard loads made 5 and 3 requests. Quiet and changed notification polls each made 3. Opening Conversation made 8, including eager Files reads. Switching to Files after those reads settled and expanding Actions after the dashboard loaded each made 0. The completed Actions workflow returned 31 jobs over 2 pages during the cold dashboard load.
- verification: 84 GitHubCore tests, 40 focused macOS integration tests, Tuist generation, and a signed Debug build passed. The report and per-run metrics are in the host artifacts. The fixture measures model readiness and decoded payloads. Live quota, wire bytes, and on-screen rendering remain unmeasured. Standalone app launch was deferred because another checkout's app was running.

### GC11: Share credential-scoped reads and honor GitHub rate limits

- status: `done`
- owner: `github-core-shared-reads`
- scope: Implement the shared read contract and verification for [issue #11](https://github.com/ipavlidakis/gh-orchestrator/issues/11) on the approved GC09 head `f6a0d8500482f9c2d0875d82f9218e0261b733c6`.
- contract: Reuse the client to share matching reads. Use `withAuthenticatedReads` across caller-managed read sequences and `invalidateReads` before an unconditional refresh. Production opts into conditional REST reads with 64 entries, a 4 MiB body budget, and a 10-minute lifetime. Rate-limit recovery makes at most one retry with a wait of up to two seconds. Longer throttles surface a typed error and defer further reads in the affected quota scope until its deadline.
- verification: 101 GitHubCore tests and 30 focused macOS integration tests passed. Tuist generation and signed Debug build verification passed. Standalone launch was deferred while another checkout's app was running.
- workload: GC09's before/after HTTP counts were 5/5 for the cold dashboard, 3/3 for the warm dashboard, 3/3 for each notification poll, 8/8 for Conversation, and 0/0 for both Files and Actions expansion. The warm dashboard and each poll revalidated one fixture REST response with a bodyless 304. A separate gated fixture verified that two overlapping search consumers shared one HTTP request. Live quota and latency were outside these checks.
- integration: Integrated with the on-demand viewer on `0752c7527e80`. All 101 GitHubCore and 32 focused macOS tests passed, including the shared workload and native diff opening and deep-link regressions. The integrated fixture retained one bodyless 304 per warm dashboard or notification poll. Conversation made three requests and no patch reads. Tuist generation and signature verification passed.

### GC18: Reduce GitHub release metadata traffic

- status: `done`
- owner: `github-release-conditional-reads`
- scope: Implement [issue #18](https://github.com/ipavlidakis/gh-orchestrator/issues/18) on the merged GC11 base.
- verification: 101 GitHubCore tests, 127 GHOrchestratorCore tests, and 48 focused macOS tests passed. Fixtures verify a single read for overlapping startup, manual, and wake triggers, zero additional reads on a fresh wake, and one conditional read on a stale wake with a bodyless 304. Coverage includes missing validators, bounded retry, saved settings, release assets, and anonymous quota isolation.
- build: Tuist generation and signed Debug build verification passed. Standalone launch was deferred to preserve the running app.

### Decision Log

- The dashboard can display partial results when GitHub marks individual PR search rows as forbidden. It displays the access error. Notification reads require complete results to keep their baselines accurate.
- The dashboard header shows a warning icon for partial access. The icon exposes the full GitHub message through its tooltip.
- GC18 keeps the latest stable release endpoint and the enabled 24-hour schedule. The first automatic check waits five seconds. Startup, scheduled checks, and wake skip reads within five minutes of a completed attempt and share any active check with a manual request. Manual checks revalidate immediately when idle. A transient automatic failure gets one retry after a minute. GitHubCore owns HTTP validators and quota recovery. Installer changes remain outside GC18.

### Roadmap

1. **Build GitHubCore independently.** Add GitHub behavior and its tests to the new package. Leave the app on its current implementation. Prove the package builds outside this repository. Update the repo contract to document both packages during the transition.

2. **Adopt GitHubCore, then lighten refresh (3–6 days).** Record duration, response bytes, operation, and quota for representative refreshes before changing the app. Inject GitHubCore into the app and preserve existing behavior. Use bounded memory scoped by host and credential session. Share matching reads and cancel old reads at sign-out. Revalidate REST reads where GitHub supports it. Respect `Retry-After` and quota reset, including GraphQL rate-limit errors in HTTP 200 responses. Publish PR rows from the global search and its check verdict. Read jobs and steps only for consumers that need them. Invalidate job responses after reruns. Read thread resolution state in bounded batches. Defer comment bodies until the viewer or an enabled alert needs them. Preserve the configured polling cadence. Keep the previous badge and baseline when a detail request fails. Refresh check, review, and comment signals independently of the PR head SHA. [GitHub REST guidance](https://docs.github.com/en/rest/using-the-rest-api/best-practices-for-using-the-rest-api), [GraphQL limits](https://docs.github.com/en/graphql/overview/rate-limits-and-query-limits-for-the-graphql-api)

3. **Reuse PR details and load diffs on demand (3–5 days).** Keep the last good Conversation while its sections refresh. Separate full detail from checks. Refresh the affected sections after writes. Keep draft text, pagination cursors, and selected rows where valid. Cache diff pages by PR and exact base/head revision. Start the file catalog or a small fetch if the existing window behavior needs a preview, but stop the eager full patch drain. Prioritize a selected file or comment link. Reuse an in-flight read when the user opens Files changed. If two views share a read, closing one view must leave the other's read active. Preserve progress and browser fallback when GitHub withholds data.

4. **Close action parity gaps (3–6 days for the first set).** Compare visible actions against the existing Swift permissions and mutations. Start with comment editing, review submission, and PR state changes if supported by the current account and scope. Check current revisions where actions target lines, files, or a head commit. Use the result GitHub returns. Invalidate the affected PR and list scopes. Reconcile ambiguous write failures before the user retries. Preserve current merge modes, reviewer permissions, and Actions retry outcomes. Assess PR creation, queues, stacks, logs, branch operations, and cross-provider support by product value and required dependencies. T3 also has GitHub Issues and authenticated media providers. Treat those as additional parity work. [Issues provider](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/packages/source-control-github/src/server/GitHubIssueTracker.ts#L142), [media provider](https://github.com/pingdotgg/t3code/blob/1d667c9095e421fbc8e15194af528968ebe3c325/packages/source-control-github/src/server/gitHubMediaFetch.ts#L147)

5. **Improve release refresh and installation (2–3 days).** Add a startup delay, wake freshness check, and bounded retry. Share identical manual and background reads. Use conditional release reads. Check the installed and offered versions before replacement. Check the signed bundle identity and exercise recovery with a test bundle. Record any channel or installer policy change before implementation.

## Acceptance checks

| Scenario | Proposed gate |
|---|---|
| Package extraction and reuse | Copy only `Packages/GitHubCore` to a separate directory and run its tests. Build a minimal SwiftPM CLI against that copy. Exercise a typed PR read against a test transport using caller-supplied endpoints and credentials. Check that the library does not read app configuration and that missing inputs produce clear errors. Build the app against the same interface. |
| Default dashboard with 100 PRs and mixed checks | First rows do not wait for workflow jobs. Default refresh makes zero Actions job requests. Reduce response bytes by at least 50% against the same recorded workload. Record GraphQL points separately from HTTP requests. |
| Quiet poll, overlapping observers, and expanded Actions | At most one outbound read per matching key in flight. A cached REST 304 reuses its valid representation. Active checks, sibling jobs, and reruns still progress. Check complete results with 31, 100, and 101 jobs. A blocked request cannot hide unrelated cached PR rows. |
| Notification scope and partial failures | A creation-only repository makes zero job and comment reads. Preserve approval, changes requested, unresolved comment, workflow, and job events with the saved filters. Keep the previous baseline for a failed signal. Test pagination, missing index coverage, and account switches. |
| Viewer, comments, and large diff | Opening Conversation does not drain patch pages. The existing delayed fixture still reaches file 2,100 at old line 5,500 with one click. Test force-push and base changes, writes racing refresh, reply/edit/delete permissions, deep links, and draft retention. Compare time to first useful content and peak memory. |
| Auth, limits, and software update | Test private repositories, sign-out during an in-flight read, permission 403, quota 403/429, GraphQL rate-limit responses, and release 200/304. Test wake and retry, bad checksum, wrong signer, and rollback. Use mocked writes and a disposable bundle. |

Use the existing Swift package and app tests for each implementation phase. Run Tuist generation and the app build-and-run verification when implementation changes land. Use the large diff and virtualized Conversation fixtures for viewer changes. Check read queries against GitHub with the app OAuth session before retiring an older path.
