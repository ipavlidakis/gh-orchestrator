# GH Orchestrator Plan

## Purpose
- This file is the shared execution plan and registry for building `GHOrchestrator`.
- Agents should claim one task at a time by setting its `owner` and moving `status` to `in_progress`.
- When a task is finished, the agent must update `status`, `verification`, and any follow-on notes before handing off.
- Do not change product decisions in this file silently. Add changes to the decision log first.

## Product Summary
- Build a Tuist-managed macOS app named `GHOrchestrator`.
- Use Swift and Rust with Tuist, SwiftPM, Cargo, Apple frameworks and direct GitHub HTTP APIs. The installed `gh` CLI supplies the credential and nothing else.
- Ship a menu-bar-first app with a status-item dashboard and a dedicated Settings window. The [Rust frontend milestone](PLAN-rust-frontend.md) records the shipping frontend and runtime cutover.
- Authenticate as the github.com account that the user's installed `gh` CLI is signed in to.
- Discover the logged-in user's authored PRs and requested reviews globally. Discover repositories in Settings for notification configuration. The Swift reference also uses the catalogue for Actions Insights.
- Group PRs by repository, sort repository sections by their most recent PR update, and sort PRs within each repository by the saved title or creation-date preference.
- Show PR review state, checks state and unresolved review-thread information. The Rust dashboard shows failed-job summaries and links to the relevant GitHub Actions pages.
- Keep dashboard polling on the configured interval whether the menu window is hidden or visible; opening or closing the menu must not force an immediate refresh.

## Fixed Decisions
- Platform target: macOS 15+.
- Authentication source: the github.com login of the installed `gh` CLI. There is no other sign-in.
- The `gh` token stays in memory and is never stored.
- GitHub scope for v1: `repo`.
- Persistence: app settings live in an Application Support file (`plist` or `json`), not `UserDefaults`; no database or disk cache.
- Repository registration is not required. Notifications remain opt-in per repository; the global PR dashboard works with no configured repositories.
- Polling interval is configurable, defaults to `60` seconds, and must be clamped to `15...900`.
- Step links use `job.html_url#step:<stepNumber>:1` and fall back to `job.html_url`.
- Dependency scope is defined in [AGENTS.md](AGENTS.md#purpose). Keep the `rune-highlights` exception for Files changed, and keep the Rust frontend toolkit within the approved [Rune-first qualification](PLAN-rust-frontend.md#toolkit-proof-and-dependency-exception).

## Architecture Outline

- The shipping application is a thin macOS host over the [layered Rust frontend](ARCHITECTURE.md#frontend-layers). GPUI owns the dashboard, Settings and PR windows with native macOS adapters.
- The [signed Rust GitHub runtime](ARCHITECTURE.md#signed-github-runtime) owns authenticated operations through the typed XPC v2 boundary. GitHub CLI supplies the private credential and a separate anonymous request path handles public updates.
- The 0.7.0 release and its Swift fallback graphs remain recorded in the [Rust backend plan](PLAN-rust-backend.md#decision-log). Use [BUILDING.md](BUILDING.md) to select the production or reference verification lane.

## Active Feature Plans
- Target-branch conflict badges in the dashboard and conflict details in the viewer's Merge status sidebar are tracked in `PLAN-pr-viewer.md` (PV11); conflict-free status is required for the dashboard's ready count.
- [PLAN-pr-viewer.md](PLAN-pr-viewer.md): native in-app PR summary and conversation viewer, including the current Settings surface/chrome polish increment.
- [PLAN-menu-bar.md](PLAN-menu-bar.md): settings-window app menu commands and top-level menu pruning.
- [PLAN-notifications.md](PLAN-notifications.md): per-repository local notification triggers for PR and workflow events.
- [PLAN-actions-insights.md](PLAN-actions-insights.md): Settings dashboard for GitHub Actions workflow success and duration trends.
- [PLAN-github-integration.md](PLAN-github-integration.md): GitHubCore app adoption and follow-on work for refresh, PRs, Actions, notifications, diffs, and releases.
- [PLAN-backend.md](PLAN-backend.md): milestone 2 Swift backend extraction, signed XPC cutover, and opt-in Rust dashboard trial.
- [PLAN-rust-backend.md](PLAN-rust-backend.md): full Rust backend parity, signed acceptance, and restart rollback.
- [PLAN-rust-frontend.md](PLAN-rust-frontend.md): milestone 3 work orders, toolkit proof, Swift frontend and backend retirement, and exact signed qualification through public verification.
- [PLAN-gpui-redesign.md](PLAN-gpui-redesign.md): milestone 4 Rust package structure, native-pattern redesign and [shipping documentation follow-up](PLAN-gpui-redesign.md#shipping-documentation-follow-up).
- [PLAN-linux-windows.md](PLAN-linux-windows.md): Linux and Windows versions, starting with portable crate tests and a GPUI window proof on hosted runners.
- Add future independent feature tracks as `PLAN-<feature>.md` files and list them here.

## Task Board

### T01: Repo Contract And Execution Bootstrap
- status: `done`
- owner: `codex-main`
- depends_on: `none`
- goal: create the repo-level collaboration and local run foundations so every later task has a stable workflow.
- scope:
  - create `AGENTS.md` with repo rules, architecture boundaries, validation expectations, and task-claim/progress workflow.
  - scaffold Tuist workspace manifests for a macOS app target, a unit-test target, and one local package dependency.
  - add `script/build_and_run.sh` for kill/build/run with optional `--debug`, `--logs`, `--telemetry`, and `--verify`.
  - add `.codex/environments/environment.toml` wired to `./script/build_and_run.sh`.
- implementation notes:
  - app name is `GHOrchestrator`.
  - keep the local package separate from the app target from the first commit.
  - do not add any dependency managers other than Tuist + SwiftPM.
- deliverables:
  - bootstrapped project structure
  - run script
  - environment config
  - `AGENTS.md`
- verification:
  - 2026-04-14: `tuist generate --no-open` succeeded.
  - 2026-04-14: `./script/build_and_run.sh --verify` succeeded.
  - 2026-04-14: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData` succeeded.
- notes:
  - Generated workspace and project files are intentionally gitignored; rerun `tuist generate --no-open` after manifest changes.

### T02: Core Domain Models And Settings Schema
- status: `done`
- owner: `codex-main`
- depends_on: `T01`
- goal: define stable data types used across parsing, aggregation, persistence, and UI.
- scope:
  - add models for `ObservedRepository`, `AppSettings`, `GitHubCLIHealth`, `RepositorySection`, `PullRequestItem`, `ReviewStatus`, `CheckRollupState`, `ExternalCheckItem`, `WorkflowRunItem`, `ActionJobItem`, and `ActionStepItem`.
  - add parsing and validation helpers for repository input and polling interval clamping.
  - keep model types value-based and `Sendable` where appropriate.
- implementation notes:
  - `ObservedRepository` should normalize whitespace and expose `owner`, `name`, and `fullName`.
  - `AppSettings` should be serializable to a file-backed settings store in Application Support without database infrastructure.
  - `GitHubCLIHealth` should model at least: `missing`, `loggedOut`, `authenticated(username:)`, and `commandFailure(message:)`.
- deliverables:
  - core model files in the local package
  - settings validation helpers
- verification:
  - 2026-04-14: `swift test --package-path Packages/GHOrchestratorCore` succeeded.
  - 2026-04-14: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData` succeeded after integrating the package models.
- notes:
  - Duplicate repositories are collapsed case-insensitively while preserving the first user-entered spelling.

### T03: Process Runner And GH CLI Health Checks
- status: `done`
- owner: `codex-main`
- depends_on: `T01`, `T02`
- goal: provide the low-level process execution surface and CLI availability/authentication checks.
- scope:
  - implement `ProcessRunner` abstraction and production `Process`-based runner.
  - implement `GHCLIClient` / `ProcessGHCLIClient` command execution utilities.
  - add CLI health checks using `gh --version` and `gh auth status`.
  - parse active username from authenticated status output.
- implementation notes:
  - process execution must capture exit code, stdout, and stderr.
  - missing binary should map to `GitHubCLIHealth.missing`, not a generic failure.
  - non-zero `gh auth status` with recognizable “not logged in” output should map to `loggedOut`.
- deliverables:
  - process-running service code
  - health-check service code
- verification:
  - 2026-04-14: `swift test --package-path Packages/GHOrchestratorCore` succeeded with mocked coverage for missing binary, logged out, authenticated, and generic command failure.
  - 2026-04-14: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData` succeeded after integrating the process and `gh` health services.
- notes:
  - `gh auth status` is scoped to `--hostname github.com` so health mapping matches the fixed authentication decision.
  - This task is retained as historical `gh`-based implementation work and is superseded for future auth and transport work by `T14` and `T15`.

### T04: GraphQL PR Fetch And Snapshot Mapping
- status: `done`
- owner: `codex-main`
- depends_on: `T02`, `T03`
- goal: fetch the logged-in user's open PRs for configured repositories and map them into view-ready snapshot inputs.
- scope:
  - for each configured repository, call `gh api graphql` with `repo:<owner/repo> is:pr is:open author:@me archived:false`.
  - request PR title, number, URL, draft state, `updatedAt`, `reviewDecision`, `reviewThreads`, and `statusCheckRollup`.
  - count unresolved review threads where `isResolved == false` and `isOutdated == false`.
  - capture unresolved review comment details needed by the UI, including comment text, author, file path, and comment URL.
  - normalize GraphQL payloads into intermediate core models.
- implementation notes:
  - aggregate results across repositories concurrently with Swift concurrency.
  - repository-level failures should surface enough context to debug which repo failed.
  - keep raw DTOs separate from final domain models.
- deliverables:
  - GraphQL query builder or query constant
  - DTO decoding
  - snapshot mapper for PR basics, review state, unresolved comments, and check rollup
- verification:
  - 2026-04-14: `swift test --package-path Packages/GHOrchestratorCore` succeeded with fixture-driven coverage for no PRs, approved PR, review-required PR, draft PR, repository-scoped query construction, and unresolved-thread counting.
  - 2026-04-14: `tuist generate --no-open` succeeded after adding the GraphQL snapshot layer.
  - 2026-04-14: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData` succeeded after integrating the fetch layer.
- notes:
  - Snapshot inputs now preserve raw `CheckRun` and `StatusContext` data so T05 can enrich Actions jobs without re-fetching PR basics.
  - Unresolved review comment details are now captured from GraphQL with a bounded nested comment query to stay under GitHub's node-limit constraints.
  - This task is retained as historical `gh`-based implementation work and is superseded for future GraphQL transport work by `T16`.

### T05: Actions Jobs And Step Expansion Pipeline
- status: `done`
- owner: `codex-main`
- depends_on: `T04`
- goal: enrich PR check data with GitHub Actions jobs and steps while preserving non-Actions checks.
- scope:
  - detect Actions-backed checks from `statusCheckRollup` check runs.
  - collect unique workflow run identifiers per PR.
  - call `gh api repos/{owner}/{repo}/actions/runs/{runID}/jobs`.
  - decode jobs, steps, URLs, statuses, conclusions, and timestamps.
  - merge Actions jobs into `WorkflowRunItem` / `ActionJobItem` / `ActionStepItem`.
  - keep non-Actions checks as `ExternalCheckItem`.
- implementation notes:
  - if multiple check runs point to the same workflow run, fetch the jobs once.
  - queued jobs may have no steps; that is valid and should still render.
  - the UI contract is “show all checks; only Actions checks gain nested jobs/steps.”
- deliverables:
  - REST DTO decoding and merging logic
  - step-link helper
- verification:
  - 2026-04-14: `swift test --package-path Packages/GHOrchestratorCore` succeeded with coverage for completed jobs with steps, queued jobs without steps, mixed external checks, per-run fetch deduplication, and correct step URL generation.
  - 2026-04-14: `tuist generate --no-open` succeeded after adding the Actions jobs enrichment layer.
  - 2026-04-14: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData` succeeded after integrating the enrichment layer.
- notes:
  - Actions-backed checks are grouped by workflow run using `checkSuite.workflowRun`, while non-Actions check runs and status contexts remain flat external checks.
  - This task is retained as historical `gh`-based implementation work and is superseded for future REST transport work by `T16`.

### T06: Repository Section Aggregation And Sorting
- status: `done`
- owner: `codex-main`
- depends_on: `T04`, `T05`
- goal: produce the exact grouped and sorted structure consumed by the UI.
- scope:
  - group PRs into `RepositorySection`.
  - sort PRs descending by `updatedAt`.
  - sort repository sections descending by the newest PR in each section.
  - expose a final snapshot shape ready for the dashboard model.
- implementation notes:
  - sorting rules should be deterministic for ties; use repository name and PR number as secondary keys.
  - repository sections with zero PRs should not be emitted.
- deliverables:
  - aggregation service or mapper
- verification:
  - 2026-04-14: `swift test --package-path Packages/GHOrchestratorCore` succeeded with coverage for multi-repo ordering, same-timestamp tie behavior, and hidden empty observed repositories.
- notes:
  - Aggregation now accepts the observed repository list plus flat pull request items so empty configured repositories can be dropped explicitly.

### T07: Settings Persistence And Settings Model
- status: `done`
- owner: `codex-main`
- depends_on: `T02`, `T03`
- goal: persist app configuration and expose settings editing state to the SwiftUI settings scene.
- scope:
  - implement `SettingsStore` backed by an Application Support settings file (`plist` or `json`).
  - implement `SettingsModel` for repository editing, polling interval editing, validation messages, and live persistence.
  - wire CLI health into the settings state.
- implementation notes:
  - repository editing UX can use a multiline text field with one `owner/repo` per line.
  - invalid repository entries should be surfaced in settings instead of silently discarded.
  - settings writes should immediately update observers.
  - prefer the easiest reliable file format to work with (`plist` or `json`) under the app’s Application Support directory.
- deliverables:
  - settings store
  - settings model
- verification:
  - 2026-04-14: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData -only-testing:GHOrchestratorTests/SettingsStoreTests -only-testing:GHOrchestratorTests/SettingsModelTests` succeeded after migrating to an Application Support JSON store.
- notes:
  - Reopened on 2026-04-14 after the persistence decision changed from `UserDefaults` to an Application Support file-backed store.
  - Settings persistence now writes `settings.json` under the app’s Application Support directory.

### T08: Menu Bar Dashboard Model And Polling Lifecycle
- status: `done`
- owner: `codex-main`
- depends_on: `T03`, `T06`, `T07`
- goal: build the single observable owner for dashboard state, refresh logic, menu visibility handling, and expansion state.
- scope:
  - implement `MenuBarDashboardModel`.
  - add loading, empty, `gh missing`, `not logged in`, `no repositories configured`, and command-failure states.
  - do not auto-refresh on menu open.
  - poll only while the menu window is hidden using the configured interval.
  - cancel stale in-flight refreshes when a newer refresh starts.
  - preserve an in-flight hidden-window refresh when the menu opens so the first visible load can complete.
  - restart hidden-window polling immediately when settings change.
- implementation notes:
  - expansion state should be keyed by PR identity and preserved across refreshes where possible.
  - avoid overlapping refreshes.
  - inject clock/sleeper behavior if needed to make polling testable.
- deliverables:
  - dashboard observable model
  - refresh coordinator logic
- verification:
  - 2026-04-14: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData -only-testing:GHOrchestratorTests/MenuBarDashboardModelTests -only-testing:GHOrchestratorTests/SettingsModelTests -only-testing:GHOrchestratorTests/SettingsStoreTests` succeeded with coverage for initial load, configurable interval, cancellation on hide, restart on settings change, and error-state transitions.
- notes:
  - The app now has a shared `AppController` that keeps the settings store, dashboard model, and settings model on the same state graph.
  - Opening the menu originally stopped future background polling but did not cancel an already-running hidden refresh; `T48` supersedes that hidden-window-only polling behavior.

### T09: Menu Bar UI
- status: `done`
- owner: `codex-main`
- depends_on: `T08`
- goal: implement the menu bar dashboard experience.
- scope:
  - add the `MenuBarExtra` scene.
  - render a scrollable dashboard with repository sections and PR rows.
  - show title, number, draft state, relative last-updated text, review state, checks state, and unresolved-thread count.
  - implement split-action PR headers: title/open control opens the PR URL, checks badge toggles checks expansion, and unresolved-comments badge toggles unresolved comment expansion.
  - expanded content renders Actions workflow/job/step rows plus flat external check rows.
  - unresolved comment expansion renders comment rows with author, file path, and comment text, plus a trailing chevron to indicate browser navigation to the comment URL.
  - keep loading feedback in the header action area instead of replacing visible list content.
  - add top-level actions for opening Settings, manual refresh, and quitting the app.
- implementation notes:
  - keep the menu layout compact enough for menu-bar use, but allow richer detail in the expanded rows.
  - use native SwiftUI and AppKit URL opening only; no embedded web views.
- deliverables:
  - app scene and dashboard views
- verification:
  - 2026-04-14: `tuist generate --no-open` succeeded after the menu-bar dashboard view was extended to render Actions step rows.
  - 2026-04-14: `swift test --package-path Packages/GHOrchestratorCore` succeeded after the menu-bar step-row changes.
  - 2026-04-14: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData -only-testing:GHOrchestratorTests/AppControllerTests -only-testing:GHOrchestratorTests/MenuBarDashboardModelTests -only-testing:GHOrchestratorTests/SettingsModelTests -only-testing:GHOrchestratorTests/SettingsStoreTests` succeeded.
  - 2026-04-14: `./script/build_and_run.sh --verify` succeeded.
  - 2026-04-14: user manually confirmed the menu-bar presentation, disclosure affordances, and collapsed-by-default Actions step behavior after reviewing screenshots.
- notes:
  - The placeholder menu content has been replaced with a real repository/PR dashboard view on top of `MenuBarDashboardModel`.
  - Metadata bubbles are rendered horizontally.
  - The checks and unresolved-comment bubbles own their own expansion states and show an expanded/collapsed indicator.
  - Refresh shows a header `ProgressView` in place of the refresh button; the list keeps its previous content while loading.
  - Expanded Actions content now renders workflow rows, job rows, and nested step rows with browser links derived from the job step URLs.
  - Manual visual verification was completed by the user because this session does not have macOS assistive access to open and inspect the popup automatically.

### T10: Settings Window UI
- status: `done`
- owner: `codex-t10`
- depends_on: `T07`
- goal: implement a dedicated Settings window with health and configuration controls.
- scope:
  - add a `Settings` scene.
  - show `gh` CLI installation/authentication status.
  - show setup instructions when `gh` is missing or logged out.
  - expose repository allowlist editing, polling interval controls, and a manual refresh action.
  - include any additional clearly useful v1 settings discovered during implementation, but keep scope tight.
- implementation notes:
  - settings copy should be operational and concise.
  - instructions should include the actual commands users need, for example `brew install gh` and `gh auth login`.
  - the manual refresh action should trigger the dashboard model, not duplicate fetch logic.
- deliverables:
  - settings views and supporting state wiring
- verification:
  - 2026-04-14: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData` succeeded with the updated settings-window UI and `SettingsModelTests`.
- notes:
  - The settings window UI is implemented and verified against the Application Support-backed settings model/store layer.
  - The manual refresh hook and CLI health display are now wired through the shared app controller/dashboard model.
  - This task is retained as historical `gh`-centric settings work and is superseded for future auth UI work by `T18`.

### T11: Fixtures, Tests, And Verification Pass
- status: `done`
- owner: `codex-main`
- depends_on: `T04`, `T05`, `T06`, `T07`, `T08`
- goal: finish test coverage and end-to-end verification for the v1 scope.
- scope:
  - add checked-in GraphQL and Actions jobs fixtures.
  - complete all unit tests described in earlier tasks.
  - run `tuist generate`, build, and tests through the chosen local workflow.
  - capture any known limitations that remain acceptable for v1.
- implementation notes:
  - fixtures should be stable and minimal, not copied wholesale from large live payloads when a reduced sample is enough.
  - if one subsystem remains manually verified only, document exactly why.
- deliverables:
  - fixture files
  - test suite
  - verification notes
- verification:
  - 2026-04-14: checked-in minimal fixtures verified under `Packages/GHOrchestratorCore/Tests/GHOrchestratorCoreTests/Fixtures/PullRequestSearch` and `Packages/GHOrchestratorCore/Tests/GHOrchestratorCoreTests/Fixtures/ActionsJobs`.
  - 2026-04-14: `swift test --package-path Packages/GHOrchestratorCore` succeeded.
  - 2026-04-14: `tuist generate --no-open` succeeded.
  - 2026-04-14: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData` succeeded.
  - 2026-04-14: `./script/build_and_run.sh --verify` succeeded.
- notes:
  - Core GraphQL and Actions jobs fixtures are checked in as reduced, stable payloads that back the package-level snapshot and enrichment tests.
  - Remaining acceptable v1 limitation: menu-bar popup presentation and Dock icon visibility changes still rely on manual visual verification because this session does not have a reliable desktop automation path for those macOS surfaces.

### T12: Settings Window Enhancements
- status: `done`
- owner: `codex-main`
- depends_on: `T10`
- goal: add the requested settings-window controls and align the preferences UI more closely with macOS settings conventions.
- scope:
  - add a persisted setting that lets people hide or show the Dock icon while the app is running.
  - apply the Dock icon preference at launch and when the setting changes.
  - add a Quit action to the Settings window.
  - update the Settings UI to use more native macOS settings patterns and components where practical.
- implementation notes:
  - use AppKit activation policy changes from the app target, not the local package.
  - keep the Dock icon preference clearly explained because hiding the Dock icon changes how people reopen Settings and access the app menu.
  - prefer `Form`, `Section`, `LabeledContent`, and standard controls over custom card-like settings layout.
- deliverables:
  - persisted Dock icon preference
  - runtime Dock icon visibility controller
  - updated Settings window UI
- verification:
  - 2026-04-14: `swift test --package-path Packages/GHOrchestratorCore` succeeded after adding the persisted Dock icon preference to `AppSettings`.
  - 2026-04-14: `tuist generate --no-open` succeeded after adding the Dock icon visibility controller and settings-window updates.
  - 2026-04-14: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData -only-testing:GHOrchestratorTests/AppControllerTests -only-testing:GHOrchestratorTests/MenuBarDashboardModelTests -only-testing:GHOrchestratorTests/SettingsModelTests -only-testing:GHOrchestratorTests/SettingsStoreTests` succeeded.
  - 2026-04-14: `./script/build_and_run.sh --verify` succeeded.
  - 2026-04-14: user manually validated the revised settings window structure and menu-bar controls during iterative UI review.
- notes:
  - The settings window now uses a sidebar/detail preferences layout with grouped settings content and a list-style repository editor.
  - Dock icon visibility is applied from the app target through `NSApplication.setActivationPolicy(_:)`, with changes triggered from persisted settings.
  - Changing the Dock icon preference no longer triggers an unnecessary dashboard refresh.
  - Repository addition now uses a native `NSAlert` with a single-line `owner/name` text field instead of a delayed SwiftUI sheet presentation.

### T13: OAuth Pivot And Repo Contract Alignment
- status: `todo`
- owner: `unassigned`
- depends_on: `none`
- goal: align plan, repo contract, and top-level architecture with the OAuth direction.
- scope:
  - update `PLAN.md` fixed decisions and decision log.
  - update `AGENTS.md` to remove `gh` CLI as a repo requirement and replace it with OAuth/direct API guidance.
  - mark old `gh`-specific tasks as superseded in notes where helpful, without deleting completion history.
- deliverables:
  - updated planning docs only
- verification:
  - pending
- notes:
  - This task is documentation-only and should not claim implementation work for the runtime OAuth migration.

### T14: Core OAuth And Credential Storage
- status: `done`
- owner: `codex-main`
- depends_on: `T13`
- goal: add the auth primitives needed for browser login.
- scope:
  - add `OAuthAppConfiguration`, PKCE helpers, callback parsing, token exchange DTOs, session models, and a `GitHubCredentialStore` abstraction with Keychain implementation.
  - add auth state modeling to replace `GitHubCLIHealth`.
- implementation notes:
  - access tokens and resolved user identity live in Keychain.
  - no tokens in `settings.json`.
- deliverables:
  - core OAuth models and helpers
  - credential storage abstraction and Keychain-backed implementation
- verification:
  - 2026-04-14: `swift test --package-path Packages/GHOrchestratorCore` succeeded after adding the core OAuth configuration, PKCE/callback helpers, session models, and Keychain-backed credential store.
- notes:
  - Added a package-local `Auth/` area with `OAuthAppConfiguration`, `OAuthCodeVerifier`, `OAuthCodeChallenge`, `OAuthState`, `OAuthCallback`, `GitHubTokenExchangeRequest`, `GitHubTokenExchangeResponse`, `GitHubSession`, `GitHubAuthenticationState`, and `KeychainGitHubCredentialStore`.
  - `GitHubCLIHealth` and the current app/UI consumers were left in place intentionally; `T15` should build direct `URLSession` transport on top of `GitHubTokenExchangeRequest` / `GitHubTokenExchangeResponse` and resolve `/user` into `GitHubSession.username`, while `T17`/`T18` should migrate app state and views to `GitHubAuthenticationState`.

### T15: Direct GitHub API Transport
- status: `done`
- owner: `codex-main`
- depends_on: `T14`
- goal: replace the CLI transport abstraction with authenticated HTTP transport.
- scope:
  - replace `GHCLIClient` with a GitHub API transport abstraction backed by `URLSession`.
  - add GraphQL and REST request helpers, bearer auth headers, and normalized HTTP/API error formatting.
  - support `GET /user` for connected-account resolution.
- deliverables:
  - authenticated API transport layer
  - direct GitHub GraphQL and REST request helpers
- verification:
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded after adding the direct `URLSession`-backed GitHub API client, OAuth token exchange flow, `/user` resolution, and transport-level tests.
- notes:
  - Added `URLSessionGitHubAPIClient`, `GitHubAPIClient`, `GitHubHTTPTransport`, `URLSessionGitHubHTTPTransport`, `GitHubAuthenticatedUser`, shared GitHub JSON coders, and request/error handling for REST, GraphQL, and OAuth token exchange.
  - `GitHubTokenExchangeRequest` now produces a URL-encoded POST body for the OAuth access-token exchange, and successful exchange resolves `/user` before persisting the enriched `GitHubSession` to the credential store.
  - Legacy `GHCLIClient`, `GHPullRequestSnapshotService`, and `ActionsJobsEnrichmentService` still exist for compatibility; `T16` should switch those services to `URLSessionGitHubAPIClient` and remove `gh`-specific request execution afterward.

### T16: Snapshot And Actions Pipeline Migration
- status: `done`
- owner: `codex-main`
- depends_on: `T15`
- goal: preserve existing dashboard data behavior while removing `gh`.
- scope:
  - migrate `PullRequestSnapshotService` to `https://api.github.com/graphql`.
  - migrate `ActionsJobsEnrichmentService` to direct REST calls for workflow jobs.
  - keep repository grouping, sorting, unresolved-comment mapping, and Actions enrichment behavior unchanged.
- deliverables:
  - migrated snapshot and Actions enrichment services
- verification:
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded after migrating the snapshot and Actions enrichment services from `gh` subprocess execution to the direct GitHub API client.
- notes:
  - `GHPullRequestSnapshotService` now posts the existing GraphQL query through `URLSessionGitHubAPIClient`, and `ActionsJobsEnrichmentService` now fetches workflow jobs from `/repos/{owner}/{repo}/actions/runs/{runID}/jobs` via authenticated REST.
  - Fixture-backed service tests were converted to transport-backed tests so request bodies, endpoints, and preserved error messages are verified at the HTTP seam.
  - App-side dashboard/auth coordination still lags behind the package migration: `DashboardDataSource` and UI health/state remain `gh`-oriented until `T17` and `T18` migrate them to `GitHubAuthenticationState` and the OAuth session flow.

### T17: App OAuth Flow And Shared State
- status: `done`
- owner: `codex-main`
- depends_on: `T14`, `T15`
- goal: wire browser login into the app target.
- scope:
  - register the custom URL scheme.
  - add callback handling in the app scene.
  - add an app-owned auth coordinator that starts sign-in, validates callback `state`, exchanges the code, persists the session, and updates dashboard/settings state.
  - add sign-out support.
- deliverables:
  - app-target OAuth coordination and callback wiring
  - shared authenticated app state updates
- verification:
  - 2026-04-15: `tuist generate --no-open` succeeded after registering the OAuth callback URL scheme and wiring the app-side auth flow.
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded with the app-compatible auth/transport layer in place.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData` succeeded after adding the app-owned auth coordinator, callback URL handling, and auth-state propagation tests.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after the app OAuth wiring changes.
- notes:
  - Added an app-owned `GitHubAuthController` that reads source-build OAuth configuration, launches browser sign-in, validates callback state, exchanges the code through the core client, and supports sign-out.
  - Callback delivery uses a macOS Apple-event URL handler plus app-local notification bridging instead of SwiftUI scene-level `onOpenURL`, which kept the menu-bar app compatible with hosted unit tests.
  - `AppController` now shares auth state into both the dashboard and settings models and forwards callback URLs to the auth controller.

### T18: Settings And Menu-Bar UI Migration
- status: `done`
- owner: `codex-main`
- depends_on: `T17`
- goal: replace all `gh`-centric UI states and copy.
- scope:
  - rename the Settings `GitHub CLI` section to `GitHub`.
  - replace install/login command instructions with `Sign in with GitHub`, connected account, sign-out, and not-configured/auth-failed messaging.
  - update menu-bar loading/error states to use auth-oriented states instead of `ghMissing` and `loggedOut`.
- deliverables:
  - migrated settings and menu-bar auth UI
- verification:
  - 2026-04-15: `tuist generate --no-open` succeeded after the app manifest and SwiftUI settings/menu scenes were updated for OAuth auth states.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData` succeeded with updated dashboard, settings, and auth-controller tests.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after the auth-oriented settings and menu-bar UI migration.
- notes:
  - The Settings `GitHub` pane now shows sign-in/sign-out actions, connected-account state, source-build not-configured messaging, and auth-failure messaging without any `gh` CLI instructions.
  - The menu-bar dashboard now uses `GitHubAuthenticationState`-driven empty/error states (`notConfigured`, `signedOut`, `authorizing`, `authFailure`) instead of `ghMissing` / `loggedOut`.
  - `T19` should treat the new app-side auth and UI tests as the baseline and only add extra fixtures or mocks where coverage is still missing, rather than reworking the migrated state model again.

### T19: Verification And Fixture Refresh
- status: `done`
- owner: `codex-main`
- depends_on: `T16`, `T17`, `T18`
- goal: re-establish package/app verification under the new auth and transport model.
- scope:
  - add OAuth, token, and user fixtures plus HTTP transport mocks.
  - update snapshot and enrichment tests to use mocked HTTP responses instead of mocked `gh` output.
  - rerun the standard verification commands.
- deliverables:
  - refreshed fixtures and tests
  - verification notes for the OAuth migration phase
- verification:
  - 2026-04-15: `tuist generate --no-open` succeeded after refreshing the package fixtures and transport-backed test coverage.
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded with the refreshed OAuth/token/user fixtures and shared HTTP transport mocks.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData` succeeded after the app-side OAuth migration and fixture refresh.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after the end-to-end OAuth migration verification pass.
- notes:
  - Added `Fixtures/GitHubAPI` payloads for authenticated user lookup, GraphQL viewer success/error, token exchange success, and REST auth failure coverage.
  - `GitHubAPIClientTests` now use the shared `StubGitHubHTTPTransport`, `StubGitHubCredentialStore`, and fixture loader from `GitHubTestSupport.swift` instead of inline JSON payloads.
  - Snapshot and Actions enrichment tests remain transport-backed from `T16`; `T19` keeps that seam and extends the fixture set instead of introducing another mock layer.

### T20: OAuth App Setup Link
- status: `done`
- owner: `codex-main`
- depends_on: `T17`, `T18`, `T19`
- goal: help source builders register the required GitHub OAuth app from Settings.
- scope:
  - add a Settings action that opens the browser to the GitHub OAuth app registration or setup docs flow.
  - keep the existing OAuth architecture unchanged; this is guidance and UX, not a transport/auth redesign.
- deliverables:
  - settings link(s) for OAuth app registration/setup
  - verification notes
- verification:
  - 2026-04-15: `tuist generate --no-open` succeeded after adding direct OAuth app registration/docs URLs to the app metadata and settings UI.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData` succeeded after adding the Settings browser links and metadata assertions.
- notes:
  - The Settings `GitHub` pane now links directly to the GitHub OAuth app registration page and the GitHub OAuth app setup docs when the build is not configured.
  - This is source-builder guidance only; it does not change the app’s OAuth architecture or runtime transport behavior.

### T21: Build-Time OAuth Client ID Injection
- status: `done`
- owner: `codex-main`
- depends_on: `T17`, `T20`
- goal: ensure shipped builds can sign in with one button and no runtime env var.
- scope:
  - inject `GitHubOAuthClientID` into the app Info.plist from the build/generation environment.
  - keep source builds without the env var in the existing not-configured state.
- deliverables:
  - build-time client ID injection
  - verification notes
- verification:
  - 2026-04-15: `tuist generate --no-open` succeeded after wiring `GitHubOAuthClientID` to the generation/build environment in `Project.swift`.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData` succeeded after the build-time client ID injection change and Settings setup-link follow-up.
- notes:
  - Shipped builds can now include the public OAuth client ID in the app Info.plist by generating/building with `GH_ORCHESTRATOR_GITHUB_CLIENT_ID` set once; end users do not need to provide the env var at runtime.
  - Source builds without the env var still surface the existing not-configured state and Settings registration/docs links.

### T22: Local OAuth Config File
- status: `done`
- owner: `codex-main`
- depends_on: `T21`
- goal: support a repo-local, untracked OAuth client ID config file instead of requiring env vars.
- scope:
  - add a local config file format and committed example.
  - have `Project.swift` prefer the local config file, then env vars, then empty/not-configured.
  - update builder-facing Settings copy to mention the local config file path.
- deliverables:
  - local OAuth config file support
  - verification notes
- verification:
  - 2026-04-15: `tuist generate --no-open` succeeded after adding `Config/GitHubOAuth.local.json` support to `Project.swift`.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData` succeeded after the local config-file fallback and Settings copy update.
- notes:
  - `Project.swift` now prefers `Config/GitHubOAuth.local.json`, then falls back to `GH_ORCHESTRATOR_GITHUB_CLIENT_ID`, then empty/not-configured.
  - `Config/GitHubOAuth.local.example.json` is committed as the template and `Config/GitHubOAuth.local.json` is gitignored.
  - Builder-facing Settings copy now points to the local config file first, with env vars only mentioned as an optional fallback.

### T23: OAuth Client Secret Support
- status: `blocked`
- owner: `codex-main`
- depends_on: `T21`, `T22`
- goal: complete the GitHub OAuth code exchange with the app credentials GitHub currently requires.
- scope:
  - add `clientSecret` support to the local config/build injection path.
  - require both client ID and client secret for the OAuth app configured state.
  - send `client_secret` during the OAuth token exchange and update tests accordingly.
- deliverables:
  - working OAuth token exchange with client secret
  - verification notes
- verification:
  - pending
- notes:
  - Blocked on 2026-04-15 because a downloadable public app cannot safely ship the GitHub OAuth client secret in its bundle. `T24` replaces this direction with device flow.

### T24: Public Build Auth Pivot To Device Flow
- status: `done`
- owner: `codex-main`
- depends_on: `T17`, `T18`, `T19`, `T22`
- goal: make downloadable public builds authenticate without shipping an OAuth client secret.
- scope:
  - replace the browser redirect plus code-exchange flow with GitHub OAuth device flow.
  - require only the OAuth client ID in app configuration.
  - add device-code request and polling models/transport, including GitHub’s polling and backoff rules.
  - update app auth state, settings/menu-bar UX, and builder-facing copy for device flow and device-flow enablement.
  - remove callback-specific app wiring that is no longer needed.
- deliverables:
  - device-flow auth implementation across the package and app targets
  - updated plan/contract notes for public-build-safe auth
  - verification notes
- verification:
  - 2026-04-15: `tuist generate --no-open` succeeded after switching the shipped auth path to GitHub device flow and removing callback-specific app wiring.
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded after adding device-code request and polling coverage.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData` succeeded after migrating the app auth controller, settings/menu-bar UI, and tests to device flow.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after removing the bundled OAuth client secret and custom callback URL dependency from the app target.
- notes:
  - This task supersedes the public-binary direction implied by `T23`, because embedding a GitHub OAuth client secret in a downloadable app bundle is not acceptable for release distribution.
  - Public builds now require only `GitHubOAuthClientID`; builders must enable device flow for the corresponding GitHub OAuth app in GitHub settings before distributing the app.

### T25: Observed Repository Removal Fix
- status: `done`
- owner: `codex-main`
- depends_on: `T10`, `T12`
- goal: make repository removal from the Settings window behave reliably.
- scope:
  - tighten the repository-list selection wiring used by the plus/minus controls.
  - make the removal path tolerant of normalized versus display-cased repository IDs.
  - add or update focused tests for the removal behavior.
- deliverables:
  - settings removal bug fix
  - verification notes
- verification:
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData -only-testing:GHOrchestratorTests/SettingsModelTests` succeeded after tightening the removal path and adding mixed-case ID coverage.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData` succeeded after the settings list selection wiring change.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after the observed-repository removal fix.

### T26: GitHub Release DMG Automation
- status: `done`
- owner: `codex-main`
- depends_on: `T24`
- goal: produce a repeatable direct-distribution release workflow for a signed, notarized `.dmg` that can be attached to a GitHub Release.
- scope:
  - enable Hardened Runtime for Release builds.
  - add repo-owned release tooling to archive the app, create a DMG, notarize/staple it, and compute checksums.
  - add an optional GitHub Releases upload path using the GitHub REST API.
  - document the required local Apple signing and notary prerequisites for maintainers.
- deliverables:
  - release automation script(s)
  - release workflow documentation
  - verification notes
- verification:
  - 2026-04-15: `bash -n script/release_dmg.sh` succeeded after adding config-file loading and GitHub upload/notarization preflight support.
  - 2026-04-15: `./script/release_dmg.sh --dry-run --allow-dirty` succeeded using the default `Config/Release.local.json` file with no release flags.
  - 2026-04-15: `tuist generate --no-open` succeeded after adding the Release Hardened Runtime manifest settings.
  - 2026-04-15: `xcodebuild -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -configuration Release -destination 'platform=macOS' -showBuildSettings` reported `ENABLE_HARDENED_RUNTIME = YES`.
- notes:
  - Added `Config/Release.local.example.json` and a gitignored `Config/Release.local.json` starter file so maintainers can drive releases from local JSON instead of long environment-variable command lines.
  - `script/release_dmg.sh` now auto-loads `Config/Release.local.json` by default; a clean release run can be triggered with `./script/release_dmg.sh` once the local file contains real signing, notary, OAuth, and GitHub token values.

### T27: Actions Failed-Step Retry
- status: `done`
- owner: `codex-main`
- depends_on: `T16`, `T18`, `T19`
- goal: let the menu-bar dashboard request a GitHub Actions retry from failed step rows when GitHub permits it.
- scope:
  - add core transport support for GitHub's "re-run a job from a workflow run" endpoint.
  - keep retry requests out of SwiftUI views by routing them through app/model/data-source seams.
  - show a retry affordance next to failed Actions step rows and disable it while the request is in flight.
  - surface permission or API failures inline without replacing the rest of the dashboard content.
- deliverables:
  - Actions job retry transport and model wiring
  - menu-bar failed-step retry affordance
  - verification notes
- verification:
  - 2026-04-15: `tuist generate --no-open` succeeded after adding the Actions job-rerun transport and failed-step retry UI wiring.
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded after adding the GitHub job-rerun client coverage.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData-T27` stalled twice in this session after target-graph construction and never launched an `xctest` child process, so no app-target XCTest result was emitted.
  - 2026-04-15: `./script/build_and_run.sh --verify` stalled on the underlying `xcodebuild ... build` step in the same environment after target-graph construction, so app launch verification did not complete here.
- notes:
  - Failed Actions step rows now show a `Retry job` control when the step conclusion is not successful, and the control reruns the containing GitHub Actions job rather than the individual step because GitHub does not expose a step-level rerun endpoint.
  - Retry requests flow through the app dashboard model and data-source seam into a core `ActionsJobRetryService`, preserving the app/package boundary and keeping GitHub HTTP calls out of SwiftUI views.
  - Inline retry failures stay attached to the affected job row, and successful retry requests trigger a dashboard refresh without clearing the current visible content first.

### T28: Verification Runner Stall Triage
- status: `done`
- owner: `codex-main`
- depends_on: `T27`
- goal: identify and reduce the `xcodebuild`/verify stalls seen during local repo verification.
- scope:
  - reproduce the stall in the smallest meaningful build and test commands.
  - determine whether the blocker is in the repo configuration, generated project, or stale local Xcode helper processes.
  - add a focused repo-side mitigation if one is justified by the findings.
- deliverables:
  - root-cause notes
  - any targeted verification helper/script fix if needed
  - updated verification notes
- verification:
  - 2026-04-15: direct toolchain probe `/Applications/Xcode-26.4.0.app/.../clang -v -E -dM ... -c /dev/null` succeeded outside `xcodebuild`, confirming the compiler itself was healthy.
  - 2026-04-15: after killing stale `xcodebuild` process trees tied to `GHOrchestrator.xcworkspace`, `xcodebuild -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -configuration Debug -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-build build` succeeded.
  - 2026-04-15: after the same cleanup, `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-test` succeeded.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after adding stale-workspace-`xcodebuild` cleanup to the script.
- notes:
  - The apparent stall was not a project-graph or compiler crash. Stale `xcodebuild`/`SWBBuildService` process trees for this workspace were leaving child `clang -v -E -dM ...` probes blocked, which made later verification commands look hung before compilation started.
  - `script/build_and_run.sh` now resolves the workspace/project and proactively kills stale `xcodebuild` trees for the same workspace before starting a new build.
  - Once the runner stall was removed, the remaining real failure was a normal compile-time regression: two app-target test doubles were missing the new retry methods introduced by `T27`; those conformances are now updated.

### T29: App Icon Integration
- status: `done`
- owner: `codex-main`
- depends_on: `T01`
- goal: add a real macOS app icon asset so built binaries and release artifacts use the provided branding.
- scope:
  - add an asset catalog under the app target resources.
  - generate the required `AppIcon.appiconset` PNG sizes from the provided source image.
  - wire the app target build settings to compile the `AppIcon` asset for macOS.
- deliverables:
  - asset catalog resources
  - app target resource/build-setting update
  - verification notes
- verification:
  - 2026-04-15: `tuist generate --no-open` succeeded after adding the asset catalog resources and `AppIcon` build setting.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after generating the `AppIcon.appiconset` PNGs from `/Users/ipavlidakis/Downloads/icon.png`.
- notes:
  - Added `App/Resources/Assets.xcassets/AppIcon.appiconset` with generated macOS icon sizes from the provided source image.
  - Added a matching `AccentColor.colorset` so the new asset catalog does not emit an extra missing-accent warning during normal builds.

### T30: Codex Release Action
- status: `done`
- owner: `codex-main`
- depends_on: `T26`
- goal: expose the release workflow through the Codex environment actions UI.
- scope:
  - add a small release wrapper script that prompts for `version` and `build`.
  - wire `.codex/environments/environment.toml` to expose a dedicated Release action.
  - keep the action pointed at the existing release script rather than duplicating release logic.
- deliverables:
  - interactive release wrapper script
  - environment action entry
  - verification notes
- verification:
  - 2026-04-15: `bash -n script/release_prompt.sh` and `bash -n script/release_dmg.sh` both succeeded.
  - 2026-04-15: `printf '1.0.2\n102\n' | ./script/release_prompt.sh --dry-run --allow-dirty` succeeded, confirming the wrapper prompts for `version` / `build` and forwards the release flags correctly.
- notes:
  - Added a new Codex environment `Release` action in `.codex/environments/environment.toml` that points at `./script/release_prompt.sh`.
  - The wrapper keeps `version` and `build` as prompt-time inputs while reusing the existing release pipeline and local JSON configuration.

### T31: Release target_commitish Fix
- status: `done`
- owner: `codex-main`
- depends_on: `T26`, `T30`
- goal: make GitHub release creation resilient when the local branch is ahead of origin.
- scope:
  - stop defaulting `target_commitish` to a local-only `HEAD` SHA.
  - prefer the current branch name for release creation, with detached-head fallback to the commit SHA.
  - verify the release preflight path after the change.
- deliverables:
  - release script fix
  - verification notes
- verification:
  - 2026-04-15: confirmed `script/release_dmg.sh` defaults `target_commitish` to the current branch name with a detached-head SHA fallback.
  - 2026-04-15: `bash -n script/release_dmg.sh` succeeded.
  - 2026-04-15: `./script/release_dmg.sh --version 0.2.0 --build 20 --release-name '0.2.0 (Build 20)' --release-notes-file CHANGELOG.md --dry-run --allow-dirty` succeeded, confirming the release preflight path uses the branch target and the new changelog file.
- notes:
  - The current release script already prefers the branch name for release creation and only falls back to a commit SHA when detached, so no script edit was needed for this closeout.

### T32: Repository Documentation
- status: `done`
- owner: `codex-main`
- depends_on: `T24`, `T26`, `T30`
- goal: add top-level docs that explain what the repo builds and how to build and run it from source.
- scope:
  - create `README.md` with the product summary, architecture split, repo layout, and primary workflows.
  - create a separate source-build guide covering prerequisites, local OAuth config, generation, build/run, verification, and troubleshooting entry points.
  - link the new docs to the existing release documentation without duplicating the release workflow.
- deliverables:
  - `README.md`
  - source-build instructions document
  - verification notes
- verification:
  - 2026-04-15: `tuist generate --no-open` succeeded after adding `README.md` and `BUILDING.md`.
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded after the new documentation files were added.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -derivedDataPath DerivedData` succeeded after the repo docs were added.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after documenting the source-build workflow.
- notes:
  - Added `README.md` for repo orientation and `BUILDING.md` for source-build setup, local OAuth config, verification, and troubleshooting.
  - The new docs intentionally link to `RELEASING.md` instead of duplicating the release pipeline.

### T33: Dashboard PR Scope And Repository Focus
- status: `done`
- owner: `codex-main`
- depends_on: `T16`, `T18`, `T27`
- goal: let the menu-bar dashboard switch between the signed-in user's PRs and all PRs across configured repositories, focus a single configured repository, and manage expanded dashboard detail predictably.
- scope:
  - add a dashboard control for `My PRs` versus `All PRs`.
  - add a dashboard repository focus control with `All repositories` and each configured repository.
  - keep GitHub query construction and repository filtering out of SwiftUI views.
  - let repository sections collapse and expand without removing them from the loaded data.
  - make opening a PR detail bubble collapse other expanded checks/comment bubbles first.
- deliverables:
  - core query-scope support
  - app dashboard filter state and controls
  - repository section collapse state
  - focused tests and verification notes
- verification:
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded after adding query-scope support for `My PRs` versus `All PRs`.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-T33 -only-testing:GHOrchestratorTests/MenuBarDashboardModelTests -only-testing:GHOrchestratorTests/AppControllerTests` succeeded after adding dashboard filter and expansion-state coverage.
  - 2026-04-15: `tuist generate --no-open` succeeded.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-T33-full` succeeded.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded.
- notes:
  - This task keeps the configured repository allowlist as the source of truth. `All repositories` means all configured repositories, not every repository the GitHub account can access.
  - Dashboard filters are app-state controls, not persisted settings: the current session can switch PR scope and focus a configured repository without changing the repository allowlist.
  - Opening a checks or unresolved-comments detail bubble now collapses all other checks/comments detail bubbles; repository section collapse state is independent.

### T34: Dashboard Filter Header And PR Author Display
- status: `done`
- owner: `codex-main`
- depends_on: `T33`
- goal: tighten the menu-bar filter placement and show pull request authors when viewing all PRs.
- scope:
  - move the PR scope and repository focus controls into the header row before refresh/settings actions.
  - carry PR author login from GraphQL snapshots into dashboard rows.
  - show the PR author's username in `All PRs` mode without adding noise to `My PRs` mode.
- deliverables:
  - updated menu-bar header layout
  - author-login mapping through core and app models
  - focused tests and verification notes
- verification:
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded after adding PR author mapping through snapshot and enrichment models.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-T33 -only-testing:GHOrchestratorTests/MenuBarDashboardModelTests -only-testing:GHOrchestratorTests/AppControllerTests` succeeded after moving filters into the menu header row.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after the header and author-display changes.
- notes:
  - The author display is scoped to `All PRs` because `My PRs` is already implied by the selected query scope.
  - Filters are hidden until the dashboard is authenticated and repositories are configured, then render inline before the refresh and settings actions.

### T35: Dashboard Rate-Limit Failure Handling
- status: `done`
- owner: `codex-main`
- depends_on: `T08`, `T10`, `T33`
- goal: keep the dashboard useful when GitHub rate limits or other refresh failures occur after data has already loaded.
- scope:
  - preserve the last loaded dashboard content when a later refresh fails.
  - show a warning-style dashboard message for stale content and initial-load refresh failures.
  - disable dashboard filter controls while a refresh failure is visible.
  - surface Settings guidance when short polling intervals may increase GitHub API rate-limit failures.
  - avoid starting a new background polling refresh when the previous refresh is still in flight.
- deliverables:
  - dashboard model refresh-failure handling
  - menu-bar stale-data warning banner
  - polling interval guidance in Settings
  - focused tests and verification notes
- verification:
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-T35 -only-testing:GHOrchestratorTests/MenuBarDashboardModelTests -only-testing:GHOrchestratorTests/SettingsModelTests` succeeded after adding stale-content refresh-failure coverage, polling overlap coverage, and polling interval advisory coverage.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-T35b -only-testing:GHOrchestratorTests/MenuBarDashboardModelTests -only-testing:GHOrchestratorTests/SettingsModelTests` succeeded after extending initial-load failures to use warning styling and disable filters.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after the menu-bar warning banner and settings advisory changes.
- notes:
  - Initial-load failures cannot show a preserved PR list because no prior content exists in memory yet, but they now use the same warning visual treatment and disable filters.
  - Rate-limit-style failures also stop the current dashboard polling task so the app does not keep retrying while GitHub is already rejecting requests.

### T36: Settings GitHub Request Quota View
- status: `done`
- owner: `codex-main`
- depends_on: `T15`, `T18`, `T35`
- goal: make GitHub request usage visible from Settings so users can understand how app traffic maps to GitHub quota.
- scope:
  - record app-originated GitHub HTTP requests at the core API client boundary.
  - capture GitHub `x-ratelimit-*` response headers when present.
  - expose an in-memory current-run request log and latest quota snapshot to the app target.
  - add a Settings pane for latest quota and recent requests.
  - keep tokens, request bodies, and other credentials out of the log.
- deliverables:
  - core request metrics types and recording hook
  - app request log model
  - Settings request/quota view
  - focused tests and verification notes
- verification:
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded after adding core request metrics types, response-header parsing, and API-client recording coverage.
  - 2026-04-15: `tuist generate --no-open` succeeded after adding the app request log model and Settings requests pane.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-T36 -only-testing:GHOrchestratorTests/AppControllerTests -only-testing:GHOrchestratorTests/GitHubRequestLogModelTests -only-testing:GHOrchestratorTests/SettingsModelTests -only-testing:GHOrchestratorTests/MenuBarDashboardModelTests` succeeded.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after wiring the request log into the launched app.
- notes:
  - This view is intentionally current-run only and does not persist request history because the fixed persistence decision still says no disk cache.
  - The request log records sanitized method/endpoint/status metadata plus quota headers, never request bodies or tokens.

### T37: Settings Quota Resource Buckets
- status: `done`
- owner: `codex-main`
- depends_on: `T36`
- goal: show GitHub quota resources side by side so GraphQL and REST/core limits do not overwrite each other in Settings.
- scope:
  - derive the latest quota header snapshot per `x-ratelimit-resource`.
  - update the Settings requests pane to show all observed quota resources.
  - clarify that GraphQL and REST/core are separate GitHub quota buckets.
  - add focused request-log tests for multi-resource quota snapshots.
- deliverables:
  - request log resource-bucket summary
  - Settings quota UI update
  - focused tests and verification notes
- verification:
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-T37 -only-testing:GHOrchestratorTests/GitHubRequestLogModelTests -only-testing:GHOrchestratorTests/SettingsModelTests` succeeded after adding multi-resource quota aggregation and Settings UI coverage through compilation.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after updating the Settings requests pane to show all quota resources.
- notes:
  - GitHub documents separate rate-limit resources for REST and GraphQL; the app should not collapse them into one global remaining value.

### T38: GraphQL Dashboard Query Cost Reduction
- status: `done`
- owner: `codex-main`
- depends_on: `T16`, `T36`, `T37`
- goal: reduce per-refresh GraphQL point consumption while preserving the dashboard's primary PR, review, and checks signals.
- scope:
  - lower high-cardinality GraphQL connection limits used by the menu-bar dashboard query.
  - keep enough PR, review-thread, comment, and check context for the compact menu-bar UI.
  - add focused tests that lock the reduced query limits.
  - document the tradeoff that very large repositories may need pagination or lazy detail loading later.
- deliverables:
  - reduced-cost GraphQL query limits
  - focused query-shape tests
  - verification notes
- verification:
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded after reducing GraphQL dashboard query limits and adding bounded-query coverage.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after rebuilding and relaunching the app with the lower-cost query.
- notes:
  - The previous query requested up to 100 PRs, 100 review threads per PR, 20 comments per thread, and 100 check contexts per PR per repository. That can multiply into hundreds of GraphQL points for one refresh.
  - Initially reduced to 25 PRs, 20 review threads per PR, 3 comments per thread, and 50 check contexts per PR; `T39` supersedes the fixed values with persisted configurable limits.

### T39: Configurable GraphQL Dashboard Limits
- status: `done`
- owner: `codex-main`
- depends_on: `T38`
- goal: let users tune dashboard GraphQL limits from Settings with conservative defaults.
- scope:
  - add persisted settings for PR search results, review threads, review comments per thread, and check contexts per PR.
  - default those limits to 10 PRs, 10 review threads, 5 comments per thread, and 15 check contexts per PR.
  - clamp user-entered limits to documented GitHub GraphQL connection bounds.
  - pass the configured limits from the app settings into the snapshot GraphQL query builder.
  - expose the controls in Settings near the polling/rate-limit guidance.
- deliverables:
  - persisted limit settings
  - query builder limit injection
  - Settings controls and tests
- verification:
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded after adding persisted GraphQL dashboard limits, backward-compatible decoding, and custom query-limit coverage.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-T39 -only-testing:GHOrchestratorTests/SettingsModelTests -only-testing:GHOrchestratorTests/SettingsStoreTests -only-testing:GHOrchestratorTests/AppControllerTests` succeeded after adding Settings model persistence coverage for the new limits.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after adding the Settings query-limit controls and relaunching the app.
- notes:
  - Raising these limits increases GraphQL cost; the Settings UI should make that tradeoff clear.
  - Defaults are 10 PRs, 10 review threads per PR, 5 comments per thread, and 15 check contexts per PR.

### T40: Menu-Bar Overflow Actions
- status: `done`
- owner: `codex-main`
- depends_on: `T09`, `T12`
- goal: consolidate menu-bar popup actions behind one overflow menu and remove duplicate General settings actions.
- scope:
  - replace the separate menu-bar popup refresh and settings buttons with an ellipsis/more menu.
  - include Refresh, Settings, and Quit in the overflow menu.
  - remove the Actions section from Settings > General.
- deliverables:
  - updated menu-bar popup header actions
  - updated General settings pane
  - focused verification notes
- verification:
  - 2026-04-15: `tuist generate --no-open` succeeded after replacing the menu-bar popup action buttons with an overflow menu.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-T40 -only-testing:GHOrchestratorTests/AppControllerTests -only-testing:GHOrchestratorTests/SettingsModelTests -only-testing:GHOrchestratorTests/MenuBarDashboardModelTests` succeeded.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after rebuilding and launching the app.
- notes:
  - Requested during UI review on 2026-04-15.
  - Refresh, Settings, and Quit now live in the menu-bar popup overflow menu; Settings > General no longer shows a separate Actions section.

### T41: Actions Duration Display
- status: `done`
- owner: `codex-main`
- depends_on: `T09`, `T27`
- goal: show how long GitHub Actions workflows and jobs have been queued, running, or completed in the menu-bar dashboard.
- scope:
  - derive elapsed durations from existing GitHub Actions timestamps without adding extra GitHub requests.
  - show compact duration metadata for expanded workflow and job rows.
  - keep timestamp parsing and duration derivation out of SwiftUI views where possible.
- deliverables:
  - Actions duration model/formatting support
  - menu-bar workflow/job duration labels
  - focused tests and verification notes
- verification:
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded after mapping Actions job `created_at` and step timestamps.
  - 2026-04-15: `tuist generate --no-open` succeeded after adding the app-side Actions duration formatter.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-T41 -only-testing:GHOrchestratorTests/ActionsDurationLabelFormatterTests -only-testing:GHOrchestratorTests/MenuBarDashboardModelTests` succeeded.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after rebuilding and launching the app.
- notes:
  - Requested during UI review on 2026-04-15.
  - Expanded Actions workflow and job rows now show compact elapsed labels such as `queued for 5m`, `running for 2m`, and `completed in 2m`; labels refresh on a one-minute UI timeline while the menu is visible without issuing additional GitHub requests.

### T42: Start At Login
- status: `done`
- owner: `codex-main`
- depends_on: `T12`
- goal: let users launch GHOrchestrator automatically when they sign in to macOS.
- scope:
  - add a persisted start-at-login preference to app settings.
  - manage the main app login item from the app target using Apple ServiceManagement APIs.
  - expose a General settings toggle with user-visible registration status and approval guidance.
  - add focused persistence and app-controller tests.
- deliverables:
  - persisted start-at-login preference
  - app-target login item controller seam
  - Settings toggle and status messaging
  - verification notes
- verification:
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded after adding the backward-compatible `startAtLogin` setting.
  - 2026-04-15: `tuist generate --no-open` succeeded after adding the app-target login item controller and Settings UI.
  - 2026-04-15: `xcodebuild test -quiet -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-start-login -only-testing:GHOrchestratorTests/AppControllerTests -only-testing:GHOrchestratorTests/SettingsModelTests -only-testing:GHOrchestratorTests/SettingsStoreTests` succeeded.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after rebuilding and launching the app with the start-at-login feature wired in.
- notes:
  - Use `SMAppService.mainApp`; do not add a helper app or third-party login item dependency.
  - Settings now surfaces ServiceManagement registration status, including the macOS approval-required state with a button that opens Login Items settings.
  - Launch-time reconciliation registers the app when the persisted preference is on; disabling is applied immediately when the user turns the setting off.

### T43: App Icon Refresh
- status: `done`
- owner: `codex-main`
- depends_on: `T29`
- goal: replace the current app icon with the newly provided GHOrchestrator branding asset.
- scope:
  - generate the macOS `AppIcon.appiconset` PNG sizes from the provided source image.
  - keep the existing app target resource wiring intact.
  - verify the updated asset catalog builds.
- deliverables:
  - refreshed `AppIcon.appiconset` PNGs
  - verification notes
- verification:
  - 2026-04-15: `python3 -m json.tool App/Resources/Assets.xcassets/AppIcon.appiconset/Contents.json` succeeded after restoring the standard macOS icon filename matrix.
  - 2026-04-15: `tuist generate --no-open` succeeded after regenerating the icon PNG sizes from the provided source image.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded, including asset catalog compilation to `AppIcon.icns` and app launch.
- notes:
  - Source image: `/Users/ipavlidakis/Downloads/ghorchestrator-icon Exports 2/ghorchestrator-icon-watchOS-Default-1088x1088@1x.png`.
  - Regenerated the standard macOS `AppIcon.appiconset` sizes from 16px through 1024px.

### T44: Menu Bar Monochrome Icon Refresh
- status: `done`
- owner: `codex-main`
- depends_on: `T43`
- goal: update the menu-bar status item icon to match the refreshed app icon using monochrome light/dark assets.
- scope:
  - verify macOS app icon appearance variants are not usable for the compiled app icon.
  - add a monochrome menu-bar icon asset from the provided black-and-white exports.
  - wire the `MenuBarExtra` label to use the monochrome asset.
  - verify the app builds and launches.
- deliverables:
  - menu-bar monochrome icon asset
  - menu-bar label wiring
  - verification notes
- verification:
  - 2026-04-15: scratch `xcrun actool` compilation of a macOS `AppIcon.appiconset` with dark appearance children warned that the dark entries were unassigned, confirming the compiled macOS app icon should remain single-variant.
  - 2026-04-15: `python3 -m json.tool App/Resources/Assets.xcassets/MenuBarIcon.imageset/Contents.json` succeeded after adding light/dark monochrome image variants.
  - 2026-04-15: `tuist generate --no-open` succeeded after adding the menu-bar image set and SwiftUI label wiring.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded, including asset catalog compilation and app launch.
- notes:
  - Xcode `actool` accepted a scratch macOS app-icon catalog with dark appearances but warned those entries were unassigned, so the app icon stays single-variant for macOS.
  - `MenuBarIcon.imageset` uses the `ClearLight` export for the default appearance and the `ClearDark` export for dark appearance at 18pt and 2x.

### T45: Invert Menu Bar Icon
- status: `done`
- owner: `codex-main`
- depends_on: `T44`
- goal: invert the monochrome menu-bar icon so it reads correctly against the menu bar background.
- scope:
  - regenerate the menu-bar image-set PNGs with inverted RGB channels.
  - keep the existing `MenuBarExtra` asset wiring intact.
  - verify the asset catalog builds and the app launches.
- deliverables:
  - inverted menu-bar PNGs
  - verification notes
- verification:
  - 2026-04-15: `python3 -m json.tool App/Resources/Assets.xcassets/MenuBarIcon.imageset/Contents.json` succeeded after regenerating the inverted menu-bar PNGs.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded, including asset catalog compilation and app launch.
- notes:
  - Requested after visual review of the menu-bar status item on 2026-04-15.
  - Regenerated all four `MenuBarIcon.imageset` PNGs with RGB inversion while preserving alpha.

### T46: Unified macOS Icon Redesign
- status: `done`
- owner: `codex-main`
- depends_on: `T43`, `T44`
- goal: replace the exported icon crops with a purpose-built macOS icon system that works for Dock, Finder, and menu-bar use.
- scope:
  - create original vector source artwork for the full-color app icon.
  - create original vector source artwork for a transparent monochrome menu-bar glyph.
  - regenerate the macOS `AppIcon.appiconset` PNG matrix from the new app icon artwork.
  - regenerate `MenuBarIcon.imageset` from the menu-bar glyph and make it template-rendered.
  - verify asset catalog compilation and app launch.
- deliverables:
  - icon source artwork
  - regenerated app icon PNGs
  - regenerated template menu-bar PNGs
  - verification notes
- verification:
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after removing the rejected scratch icon assets and restoring the native menu-bar symbol.
  - 2026-04-15: Image API generation was attempted with `gpt-image-1.5`, but the API returned `billing_hard_limit_reached` before any image was produced.
  - 2026-04-17: `swift script/generate_icon_assets.swift` succeeded, regenerating the full-color `AppIcon.appiconset` PNG matrix plus `DockIconLight.imageset`, `DockIconDark.imageset`, and `MenuBarIcon.imageset`.
  - 2026-04-17: `python3 -m json.tool` succeeded for `AppIcon.appiconset/Contents.json`, `DockIconLight.imageset/Contents.json`, `DockIconDark.imageset/Contents.json`, and `MenuBarIcon.imageset/Contents.json`.
  - 2026-04-17: `tuist generate --no-open` succeeded after wiring the new icon assets and appearance-aware menu-bar label.
  - 2026-04-17: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -only-testing:GHOrchestratorTests/ApplicationIconControllerTests` succeeded.
  - 2026-04-17: `./script/build_and_run.sh --verify` succeeded, including asset catalog compilation to `AppIcon.icns` and app launch.
  - 2026-04-17: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS' -only-testing:GHOrchestratorTests/AppControllerTests -only-testing:GHOrchestratorTests/ApplicationIconControllerTests` succeeded after reapplying the custom Dock icon when the Settings window forces the app back to `.regular`.
  - 2026-04-17: `./script/build_and_run.sh --verify` succeeded again after the Settings-window Dock-icon reapply fix.
- notes:
  - Requested after visual review showed full-square menu-bar icon crops were not legible at status-item size.
  - Blocked on 2026-04-15 because `OPENAI_API_KEY` is not set, so the live Image API generator cannot run. The attempted local vector direction was abandoned after visual review and removed from the working tree.
  - Current fallback keeps the refreshed app icon and restores the menu-bar item to the native `arrow.triangle.branch` SF Symbol until a stronger generated/designed source is available.
  - Reopened after `OPENAI_API_KEY` was added to `~/.zshrc` and a throwaway image-generation virtualenv was prepared under `/tmp/ghorchestrator-imagegen-venv`.
  - Blocked again on 2026-04-15 because the OpenAI account has reached its billing hard limit.
  - Resumed on 2026-04-17 for a purpose-built macOS icon pass: the Dock icon must be full-bleed instead of a centered badge on gray, and the menu-bar icon must be monochrome and appearance-adaptive like Codex.
  - `script/generate_icon_assets.swift` is now the source of truth for the icon system; it writes the dock/menu-bar vector assets and the derived macOS app-icon PNG matrix.
  - The compiled bundle `AppIcon.appiconset` stays on the dark base artwork, while the running Dock icon swaps light/dark variants through `ApplicationIconController` and the menu-bar item uses a template `NSImage`.
  - Follow-up fix on 2026-04-17: opening Settings temporarily restores `.regular` activation policy, so `AppController` now reapplies the custom Dock icon after Dock-visibility transitions to avoid falling back to the bundle/default tile.

### T47: Direct DMG Software Updates
- status: `done`
- owner: `codex-main`
- depends_on: `T26`, `T30`
- goal: let GHOrchestrator check GitHub Releases for newer signed DMG builds, surface available updates in Settings, and install downloaded updates without adding third-party updater dependencies.
- scope:
  - add a core release-update checker that reads the latest GitHub Release over direct HTTP, compares release versions, and selects the DMG plus checksum assets.
  - add app-owned update state, Settings controls, an app-menu check action, and automatic background checks.
  - add an app-owned DMG installer that downloads assets, validates the SHA-256 checksum, mounts the DMG, and hands replacement/relaunch to a short helper script after GHOrchestrator exits.
  - persist an automatic update-check preference in `AppSettings`.
- deliverables:
  - core update-check service and tests
  - app update model/installer and Settings/menu wiring
  - verification notes
- verification:
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded after adding the release-update checker, version comparison, checksum-asset enforcement, and update preference persistence.
  - 2026-04-15: `tuist generate --no-open` succeeded after adding app update files and switching the generated app Info.plist to a SwiftUI-compatible explicit dictionary.
  - 2026-04-15: `xcodebuild build-for-testing -quiet -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-T47-build-for-testing` succeeded.
  - 2026-04-15: `xcodebuild test-without-building -quiet -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-T47-build-for-testing -only-testing:GHOrchestratorTests/SoftwareUpdateModelTests -only-testing:GHOrchestratorTests/SettingsModelTests/testAutomaticUpdateCheckPreferencePersists -only-testing:GHOrchestratorTests/SettingsWindowCommandsTests` succeeded.
  - 2026-04-15: `xcodebuild test -quiet -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-T47-full` succeeded after final installer-script hardening.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after final installer-script hardening, rebuilding, and launching the app with updater wiring.
- notes:
  - Keep this direct-distribution updater scoped to the existing signed/notarized DMG release pipeline. Do not add Sparkle or another third-party dependency.
  - The app target now uses an explicit Info.plist dictionary without `NSMainStoryboardFile`; the previous generated default pointed at a missing `Main.storyboard` and prevented hosted XCTest/app launch.

### T48: Visible Menu Dashboard Polling
- status: `done`
- owner: `codex-main`
- depends_on: `T08`, `T35`
- goal: keep automatic dashboard refreshes running on the configured interval while the menu-bar window is visible.
- scope:
  - remove menu visibility as a dashboard polling gate.
  - keep opening and closing the menu from forcing an immediate refresh.
  - update Settings/docs copy that describes the polling interval.
  - refresh tests that previously encoded hidden-window-only polling.
- deliverables:
  - dashboard polling lifecycle update
  - updated UI/docs copy
  - verification notes
- verification:
  - 2026-04-15: `xcodebuild test -quiet -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-T48 -only-testing:GHOrchestratorTests/MenuBarDashboardModelTests -only-testing:GHOrchestratorTests/RepositoryNotificationMonitorTests -only-testing:GHOrchestratorTests/AppControllerTests` succeeded after removing the menu-visible polling pause.
- notes:
  - Requested on 2026-04-15 to supersede the earlier hidden-window-only dashboard polling behavior.
  - Menu visibility is still tracked for dashboard state, but it no longer cancels, blocks, or restarts polling by itself.

### T49: Actions Step Duration Display
- status: `done`
- owner: `codex-main`
- depends_on: `T41`
- goal: show compact elapsed duration metadata for each expanded GitHub Actions step row.
- scope:
  - derive step durations from the existing `startedAt` and `completedAt` timestamps already mapped from GitHub Actions job steps.
  - show completed and running step durations in the expanded step metadata text without adding GitHub requests.
  - keep duration formatting in the existing app-side Actions duration formatter instead of SwiftUI view logic.
- deliverables:
  - step-duration formatter support
  - menu-bar step duration labels
  - focused tests and verification notes
- verification:
  - 2026-04-15: `xcodebuild test -quiet -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-T49 -only-testing:GHOrchestratorTests/ActionsDurationLabelFormatterTests` succeeded after adding step-duration formatting and menu-bar step labels.
  - 2026-04-15: `tuist generate --no-open` succeeded.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after rebuilding and launching the app with step-duration labels.
- notes:
  - Requested on 2026-04-15 as a follow-up to `T41`, which already added workflow and job duration labels.

### T50: README Feature And Screenshot Refresh
- status: `done`
- owner: `codex-main`
- depends_on: `T32`, `T33`, `T36`, `T42`, `T47`, `T49`
- goal: refresh the top-level README so it better explains the shipped product surface and defines the screenshot set needed for a polished repo page.
- scope:
  - replace the minimal highlights section with a fuller feature list that reflects the current menu-bar dashboard, auth, settings, notifications, request-quota, updates, and insights surfaces.
  - add a screenshot planning section with recommended filenames and the exact UI states to capture.
  - keep source-build and release guidance linked out to the existing docs instead of duplicating them in the README.
- deliverables:
  - updated `README.md`
  - verification notes
- verification:
  - 2026-04-16: `tuist generate --no-open` succeeded after the README feature/screenshot refresh.
  - 2026-04-16: `swift test --package-path Packages/GHOrchestratorCore` succeeded after the README feature/screenshot refresh.
  - 2026-04-16: `xcodebuild test -quiet -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-T50` succeeded after the README feature/screenshot refresh.
  - 2026-04-16: `./script/build_and_run.sh --verify` succeeded after the README feature/screenshot refresh.
- notes:
  - Prefer stable, non-sensitive screenshot states; use demo repositories/accounts or redact private names before committing images.
  - `README.md` now includes a product-facing feature list plus an embedded screenshot gallery sourced from `docs/screenshots/`.

### T51: Release 0.3.0 Build 30
- status: `done`
- owner: `codex-main`
- depends_on: `T50`
- goal: publish GHOrchestrator `0.3.0` as build `30` using the notarized DMG release workflow.
- scope:
  - update the changelog for `0.3.0`.
  - commit and push the release-preparation docs changes needed for the release notes.
  - run the release DMG workflow to create or update the GitHub Release and upload assets.
- deliverables:
  - updated `CHANGELOG.md`
  - pushed release-preparation commit
  - GitHub Release `0.3.0` assets
- verification:
  - 2026-04-16: `git push origin main` pushed release-preparation commit `46ff5d9` (`Prepare 0.3.0 release`) before cutting the release.
  - 2026-04-16: `./script/release_dmg.sh --version 0.3.0 --build 30 --release-name '0.3.0 (Build 30)' --release-notes-file /tmp/GHOrchestrator-0.3.0-release-notes.md` succeeded, including archive, DMG signing, notarization acceptance (`ea77ec08-b697-4ea0-9906-7ae8713172df`), stapling, checksum generation, and GitHub asset upload.
  - 2026-04-16: the created draft release was published through the GitHub API, resulting in GitHub Release `0.3.0` at `https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.3.0`.
  - 2026-04-16: `git ls-remote --tags origin 0.3.0` confirmed remote tag `0.3.0` points to `46ff5d9dcddd9e1b36137f950a742522be67943a`.
- notes:
  - `0.2.0..HEAD` currently contains only the README/gallery refresh commit, so this release is documentation-focused unless additional changes are introduced before the release cut.
  - Published assets:
    - `GHOrchestrator-0.3.0.dmg`
    - `GHOrchestrator-0.3.0.dmg.sha256.txt`

### T52: Release 0.3.1 Build 31
- status: `done`
- owner: `codex-main`
- depends_on: `T51`, `PLAN-notifications.md:N07`
- goal: publish GHOrchestrator `0.3.1` as build `31` using the notarized DMG release workflow.
- scope:
  - update the changelog for `0.3.1`.
  - commit and push the release-preparation changes needed for the release notes.
  - run the release DMG workflow to create or update the GitHub Release and upload assets.
- deliverables:
  - updated `CHANGELOG.md`
  - pushed release-preparation commit
  - GitHub Release `0.3.1` assets
- verification:
  - 2026-04-17: `git push origin main` pushed release-preparation commit `d664d3f` (`Prepare 0.3.1 release`) before cutting the release.
  - 2026-04-17: `./script/release_dmg.sh --version 0.3.1 --build 31 --release-name '0.3.1 (Build 31)' --release-notes-file /tmp/GHOrchestrator-0.3.1-release-notes.md` succeeded, including archive, DMG signing, notarization acceptance (`73349625-b296-42d9-86e2-9dfff8036043`), stapling, checksum generation, and GitHub asset upload.
  - 2026-04-17: `curl -X PATCH https://api.github.com/repos/ipavlidakis/gh-orchestrator/releases/310088884 -d '{"draft":false}'` published the draft release, resulting in GitHub Release `0.3.1` at `https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.3.1`.
  - 2026-04-17: `git ls-remote --tags origin 0.3.1` confirmed remote tag `0.3.1` points to `d664d3fcd4281eed723e507b5443df70f1b7523a`.
- notes:
  - `0.3.0..HEAD` currently contains the workflow-job notification body update that adds the PR title to local notifications.
  - Published assets:
    - `GHOrchestrator-0.3.1.dmg`
    - `GHOrchestrator-0.3.1.dmg.sha256.txt`
  - The local release config still defaults new releases to `draft`, so this release required a follow-up publish call after the asset upload completed.

### T53: Release 0.4.0 Build 40
- status: `done`
- owner: `codex-main`
- depends_on: `T52`, `T46`, `PLAN-notifications.md:N08`
- goal: publish GHOrchestrator `0.4.0` as build `40` using the notarized DMG release workflow.
- scope:
  - update the changelog for `0.4.0`.
  - commit and push the release-preparation changes needed for the release notes.
  - run the release DMG workflow to create or update the GitHub Release and upload assets.
- deliverables:
  - updated `CHANGELOG.md`
  - pushed release-preparation commit
  - GitHub Release `0.4.0` assets
- verification:
  - 2026-04-17: `git push origin main` pushed release-preparation commit `df0f1e4` (`Prepare 0.4.0 release`) before cutting the release.
  - 2026-04-17: `./script/release_dmg.sh --version 0.4.0 --build 40 --release-name '0.4.0 (Build 40)' --release-notes-file /tmp/GHOrchestrator-0.4.0-release-notes.md` succeeded, including archive, DMG signing, notarization acceptance (`d5910798-bc69-4603-bc39-db3356f4f14e`), stapling, checksum generation, and GitHub asset upload.
  - 2026-04-17: `PATCH /repos/ipavlidakis/gh-orchestrator/releases/310312960` published the draft release, resulting in GitHub Release `0.4.0` at `https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.4.0`.
  - 2026-04-17: `git ls-remote --tags origin 0.4.0` confirmed remote tag `0.4.0` points to `df0f1e4cc7baf762ed98c067af417b7a52a026b3`.
- notes:
  - `0.3.1..HEAD` currently contains the debug notification preview tooling plus the macOS icon-system refresh; the post-release bookkeeping commit from `0.3.1` should not be reflected as a user-facing changelog item.
  - Published assets:
    - `GHOrchestrator-0.4.0.dmg`
    - `GHOrchestrator-0.4.0.dmg.sha256.txt`
  - The local release config still defaults new releases to `draft`, so this release required a follow-up publish call after the asset upload completed.

### T54: Release 0.4.1 Build 41
- status: `done`
- owner: `codex-main`
- depends_on: `T53`, `PLAN-menu-bar.md:T15`
- goal: publish GHOrchestrator `0.4.1` as build `41` using the notarized DMG release workflow.
- scope:
  - update the changelog for `0.4.1`.
  - commit and push the release-preparation changes needed for the release notes.
  - run the release DMG workflow to create or update the GitHub Release and upload assets.
- deliverables:
  - updated `CHANGELOG.md`
  - pushed release-preparation commit
  - GitHub Release `0.4.1` assets
- verification:
  - 2026-04-17: `git push origin main` pushed release-preparation commit `8d325c4` (`Prepare 0.4.1 release`) before cutting the release.
  - 2026-04-17: `./script/release_dmg.sh --version 0.4.1 --build 41 --release-name '0.4.1 (Build 41)' --release-notes-file /tmp/GHOrchestrator-0.4.1-release-notes.md` succeeded, including archive, DMG signing, notarization acceptance (`3d02291d-35d3-4dfd-8a4c-363882c97644`), stapling, checksum generation, and GitHub asset upload.
  - 2026-04-17: `PATCH /repos/ipavlidakis/gh-orchestrator/releases/310317501` published the draft release, resulting in GitHub Release `0.4.1` at `https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.4.1`.
  - 2026-04-17: `git ls-remote --tags origin 0.4.1` confirmed remote tag `0.4.1` points to `8d325c434cabc623b1560ab290435013da7c518b`.
- notes:
  - `0.4.0..HEAD` currently contains the menu-bar More-menu update action plus the `0.4.0` release-bookkeeping commit; the bookkeeping commit should not be reflected as a user-facing changelog item.
  - Published assets:
    - `GHOrchestrator-0.4.1.dmg`
    - `GHOrchestrator-0.4.1.dmg.sha256.txt`
  - The local release config still defaults new releases to `draft`, so this release required a follow-up publish call after the asset upload completed.

### T55: Release 0.4.5 Build 45
- status: `done`
- owner: `codex-main`
- depends_on: `PLAN-menu-bar.md:T19`
- goal: publish GHOrchestrator `0.4.5` as build `45` using the notarized DMG release workflow.
- scope:
  - update the changelog for `0.4.5`.
  - commit and push the Dock-policy fix and release notes.
  - run the release DMG workflow to create the GitHub Release and upload assets.
  - publish and verify the release and remote tag.
- deliverables:
  - updated `CHANGELOG.md`
  - pushed release commit
  - GitHub Release `0.4.5` assets
- verification:
  - 2026-07-16: focused app tests and the Debug build succeeded before release preparation, including regression coverage for restoring the hidden Dock policy after dashboard browser links.
  - 2026-07-16: `git push origin main` pushed release commit `f069921` (`[Fix] Restore Dock policy after browser links`) before cutting the release.
  - 2026-07-16: `./script/release_dmg.sh --version 0.4.5 --build 45 --release-name '0.4.5 (Build 45)' --release-notes-file /tmp/GHOrchestrator-0.4.5-release-notes.md --allow-dirty` succeeded, including the universal Release archive, Developer ID signing, notarization acceptance (`c610eeb8-8ad5-4190-b065-833170a37d68`), stapling, checksum generation, and GitHub asset upload.
  - 2026-07-16: `gh release edit 0.4.5 --draft=false` published GitHub Release `0.4.5` at `https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.4.5`.
  - 2026-07-16: `git ls-remote --tags origin 0.4.5` confirmed remote tag `0.4.5` points to `f06992109a3d3d94dec9e673c00b17c73c7a7599`.
  - 2026-07-16: the archived app reports version `0.4.5`, build `45`, bundle identifier `com.ipavlidakis.GHOrchestrator`, and Developer Team `UBW6JB7T2F`.
  - 2026-07-16: local and GitHub-reported DMG SHA-256 values match: `817d5f2b21396a96d7368dd443a03351f56f1b57573eb495a1d0abb7117ff9a2`.
- notes:
  - The user-facing change is the dashboard-link Dock-policy restoration tracked by `PLAN-menu-bar.md:T19`.
  - Published assets:
    - `GHOrchestrator-0.4.5.dmg`
    - `GHOrchestrator-0.4.5.dmg.sha256.txt`
  - Local Gatekeeper assessment of the DMG path returned `Insufficient Context`; the release script continued because Apple notarization was accepted and stapler validation succeeded.

### T56: Release 0.4.6 Build 46
- status: `done`
- owner: `codex-main`
- depends_on: `PLAN-menu-bar.md:T28`
- goal: publish the merged dashboard, Settings, sorting, and signing feedback fixes.
- verification:
  - 2026-10-01: published https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.4.6 as the latest release. Tag source is PR #2 merge commit `753f0d93a431c0f4c7c34d66204766a9757a834d`.
  - 2026-10-01: universal Release archive reports 0.4.6/build 46. Developer ID signatures, Apple notarization (`069c5f80-119b-4877-af5e-e093a09d1da9`), stapling, and Gatekeeper app/DMG assessments passed.
  - 2026-10-01: DMG and checksum assets uploaded; local and GitHub SHA-256 match `988878944be4afef0d6dfdfa9ecb8d9ccee23912aa29585f8eb1451663ab2ff8`. Full verification and the resolved notary-profile blocker are in `PLAN-menu-bar.md:T28`.

### T57: Release 0.5.0 Build 47
- status: `done`
- owner: `claude-main`
- depends_on: `PLAN-menu-bar.md:T29`
- goal: publish the merged design refresh: popover, Settings, icons, repository sorting, and retry gating.
- verification:
  - 2026-10-01: published https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.5.0 as the latest release. Tag source is PR #3 merge commit `34b8621eb5ab6dc5ecfc250d689677d31458811d`.
  - 2026-10-01: Release archive reports 0.5.0/build 47. Developer ID signing, Apple notarization, stapling, and `spctl` primary-signature assessment (Notarized Developer ID) passed for the DMG.
  - 2026-10-01: DMG and checksum assets uploaded; local SHA-256 `07561473023aea1e0c945132034d95bc97ad7157f4baf553a96ae9af47b97305`.
- notes:
  - The release script created the release as a draft; it was published with `gh release edit 0.5.0 --draft=false --latest`.
  - The script's local Gatekeeper check returned `Insufficient Context` and continued, as in earlier releases.

### T58: Release 0.5.1 Build 48
- status: `done`
- owner: `claude-main`
- depends_on: `PLAN-actions-insights.md:A03`
- goal: publish the faster refresh/Insights loading and progressive Insights filters.
- verification:
  - 2026-10-01: published https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.5.1 (not draft, not prerelease). Tag source is `main` at `d067fefc53a3c3c9f21c4b6202b6c39c5ccb67fe`; `git` and the GitHub tag ref agree.
  - 2026-10-01: Release archive reports 0.5.1/build 48. Developer ID signing, Apple notarization (`40ec0a22-5638-4e9c-aca0-110971b8defc`, Accepted), and stapler validation passed for the DMG.
  - 2026-10-01: DMG and checksum assets uploaded; local and GitHub-downloaded DMG SHA-256 agree: `bb86a35e9a4a8da7079c02c6de696b706289187e90958b04a4b20c1ac1e743ea`.
- notes:
  - Published directly with a temporary config copy (draft=false) because `Config/Release.local.json` defaults to draft; the copy was deleted afterwards.
  - The worktree was made clean by ignoring `.DS_Store` and `.codex/config.toml` instead of passing `--allow-dirty`.
  - The script's local Gatekeeper check returned `Insufficient Context` and continued, as in earlier releases.

### T59: Homebrew Cask Distribution
- status: `done`
- owner: `codex-main`
- depends_on: `T58`
- goal: install the existing signed, notarized release through Homebrew using this repository as the tap.
- scope:
  - add `Casks/gh-orchestrator.rb` with a pinned release and checksum.
  - document installation, upgrades, and release maintenance.
  - refresh the README screenshots from the current app views and publish 0.5.2/build 49.
- verification:
  - 2026-10-02: `brew style --cask`, `brew audit --cask --online`, `brew fetch --cask`, and `brew livecheck --cask` passed for `ipavlidakis/gh-orchestrator/gh-orchestrator`. Livecheck agrees with the latest stable release, 0.5.1; Homebrew resolves the minimum OS to macOS >= 15.
  - 2026-10-02: installed through Homebrew into a temporary Applications directory, verified version 0.5.1, minimum macOS 15.0, Intel/Apple Silicon architectures, strict Developer ID signature validation, and Gatekeeper acceptance (`Notarized Developer ID`). Uninstall removed only the test app; the existing `/Applications/GHOrchestrator.app` was preserved and restored after the baseline launch check.
  - 2026-10-02: `tuist generate --no-open`, all 97 core package tests, and `./script/build_and_run.sh --verify` passed, with no build warnings or errors. `git diff --check` passed.
  - 2026-10-02: OCR delegation preview/rules and host review completed against the working tree based on `7b8626fd87b31bf5658c10f242201dd3390851ff`: 1/1 selected file reviewed (`Casks/gh-orchestrator.rb`), 100% selected-file coverage, no findings. OCR excluded the three Markdown files as `unsupported_ext`; all three documentation diffs were manually reviewed.
  - 2026-10-02: final screenshot/documentation host review found no issues. OCR selected the cask (1/1 reviewed), excluded four Markdown files (`unsupported_ext`), the rendering helper (`default_path`), and five images (`binary`). All excluded diffs were manually reviewed, including visual inspection of all five renders. The render helper uses current views with demo data and the supported flat Settings appearance, disclosed in the README.
  - 2026-10-02: all 99 app tests passed on macOS arm64 with version 0.5.2/build 49, including both rendering tests; zero errors or failures. The existing offscreen-render SceneStorage diagnostic remains. `git diff --check` passed.
  - 2026-10-02: published stable release `0.5.2`/build `49` from `562759575137d324f87d5ec592e726ed392612c5`. Universal Release archive succeeded; Apple notarization `59e84963-192a-4447-bd61-fbfc6a0bbfff` was accepted, and DMG stapling/validation passed. Existing archive warnings concern skipped App Intents metadata and missing app category. Local DMG assessment returned `Insufficient Context`; both the archived app and the app installed from the public DMG passed Gatekeeper as `Notarized Developer ID`.
  - 2026-10-02: pushed the final 0.5.2 cask in `82e91126892f2abb27a5db5b2924a21febeb54cc`. A clean GitHub tap checkout passed cask style, online audit, fetch, and livecheck (`0.5.2 ==> 0.5.2`). GitHub's latest stable release, uploaded DMG digest, and cask agree on SHA-256 `f7888604e435d2befad76dc233fe0b9c10a54bb280e91786a26f76e351bdef3c`.
  - 2026-10-02: installed 0.5.2/build 49 through the public tap into a temporary Applications directory; verified minimum macOS 15, Intel/Apple Silicon architectures, strict signature validity, and Gatekeeper acceptance. Test uninstall succeeded with autoremove/cleanup disabled; the original installed 0.5.1 app was preserved, temporary tap removed, and Homebrew developer mode restored to off.
- notes:
  - User chose to keep the tap in this repository rather than create a dedicated tap.
  - 2026-10-02: user-authorized commit/push to `main`, README and screenshot refresh, stable 0.5.2/build 49 release, and public Homebrew verification are complete. Installation: `brew tap ipavlidakis/gh-orchestrator https://github.com/ipavlidakis/gh-orchestrator.git`, then `brew install --cask ipavlidakis/gh-orchestrator/gh-orchestrator`. For future stable releases, follow `RELEASING.md` to update the cask version/checksum.
  - During test uninstall, Homebrew automatically removed six unrelated formulae. All six were restored to their original versions, and the three dependencies upgraded during restoration were restored to their previous versions. Gradle 9.7.1 runs with JDK 25.0.4.1. Future isolated Homebrew verification should set `HOMEBREW_NO_AUTO_UPDATE=1`, `HOMEBREW_NO_AUTOREMOVE=1`, and `HOMEBREW_NO_INSTALL_CLEANUP=1` to avoid changing unrelated tools.

### T60: Automatic Homebrew Release Updates
- status: `done`
- owner: `codex-main`
- depends_on: `T59`
- goal: publishing a stable GitHub release automatically verifies its DMG checksum and commits the cask version/checksum to the default branch.
- scope:
  - add a release-published workflow and a small release-to-cask updater.
  - publish script-created releases only after both assets upload, so the workflow sees complete assets.
  - document automatic updates and workflow retries.
- verification:
  - 2026-10-02: focused stdlib tests passed: two test groups, 16 scenarios covering verified updates, idempotence, drafts/prereleases, older and superseded releases, malformed tags/casks, bad/empty checksums, missing assets, upload failure, and publication failure. The shell entry-point regression failed on the previous implementation (three public-release scenarios) because it published before assets were uploaded; all scenarios pass after the fix.
  - 2026-10-02: live updater verified the actual 0.5.2 DMG/checksum without changing the already-current cask. Bash syntax, workflow YAML parsing, and whitespace checks passed. OCR delegation preview/rules and host review covered all three selected files (release script, workflow, updater), with no unresolved findings; both Markdown diffs and the excluded test helper were reviewed manually. Existing app source is unchanged; prior app/package/build verification remains applicable.
  - 2026-10-02: committed/pushed automation at `b736753352c9814054c71b1924eba7087e6ecad6`. Hosted workflow run `37027611034` succeeded against 0.5.2: both test groups passed on Ubuntu, the real DMG matched SHA-256 `f7888604e435d2befad76dc233fe0b9c10a54bb280e91786a26f76e351bdef3c`, and the commit step correctly made no duplicate commit for the unchanged cask. No new release was created for this verification. Run: https://github.com/ipavlidakis/gh-orchestrator/actions/runs/37027611034
- notes:
  - User requested automation of the manual Homebrew release step; existing authorization to commit/push `main` persists.

### T61: GHOrchestrator Introduction Video
- status: `done`
- owner: `codex-main`
- depends_on: `T60`
- goal: create a short, polished FFrames introduction video featuring the actual app design with fictional data.
- scope:
  - silent landscape 16:9 video, approximately 20–25 seconds, focused on motion and typography.
  - no Homebrew command; fictional repository names, PR titles, accounts, and review comments.
  - reuse native view rendering for demo assets; keep the Rust/FFrames video project separate from app dependencies.
  - render and visually inspect the final MP4 and scene frames, and leave editable video source locally.
- verification:
  - Native `DesignParityRenderingTests`: 2 passed; four app captures use fictional demo data.
  - FFrames 1.1.0 Skia Metal rendered 720 frames; inspection reports no findings. Six reviewed snapshot comparisons and the all-frame test passed.
  - Reviewed full-size frames, the complete scene strip, transition frames, and a frame decoded from the final MP4.
  - FFprobe confirms H.264, 1920×1080, 30 fps, exactly 24 seconds / 720 frames, one video stream and no audio stream. Full FFmpeg decode completed without errors.
- notes:
  - Video source and exports are local deliverables; no upload or new app release was requested.
  - MP4: `marketing/intro/gh-orchestrator-intro.mp4`; editable source and repeatable export instructions: `marketing/intro/README.md`.

### T62: Product Landing Page on GitHub Pages
- status: `done`
- owner: `codex-main`
- depends_on: `T61`
- goal: publish a focused product landing page with the intro video, Homebrew installation, fictional-data screenshots and a short description.
- scope:
  - static HTML/CSS with a small clipboard enhancement; no frontend framework or app dependency changes.
  - responsive layout and accessible native video controls; link to the repository and https://ipavlidakis.dev.
  - put all page files in `website/` with a GitHub Pages Actions workflow; document local preview and future updates.
- verification:
  - 2026-10-02: real Chrome/OmOWright captures at 375, 768 and 1280 px show no horizontal overflow; all media load. Tablet hero spacing was corrected and the complete page recaptured.
  - Installation commands match README and the public tap; clipboard success and denied-access selection fallback passed. Install anchor navigation and the creator link passed.
  - Native video playback passed: 24 seconds, 1920×1080, user-controlled playback without autoplay. The website MP4 matches the approved T61 export byte-for-byte.
  - Real Chrome controlled by Playwright with the Lighthouse Node API: three mobile and three desktop runs each scored 100 in performance, accessibility, best practices and SEO. Poster sizing/preloading and embedded CSS removed the initial mobile loading bottleneck.
  - JavaScript syntax and whitespace checks passed. Main-session source/design/security review found no blockers. Browser evidence: `/tmp/gho-landing-qa/`; publishing setup: `website/README.md`.
- notes:
  - User requested the creator website link in the footer. Video and screenshots use fictional app data. User will configure the Pages publishing source on GitHub.
  - At handoff, GitHub Pages was configured for branch `main` / root. Select GitHub Actions instead, then run `Deploy product website` to publish `website/`; automatic deployments follow subsequent website pushes. Hosted-page verification awaits that user configuration.

### T63: Branch-Based Pages Publishing from Docs
- status: `done`
- owner: `codex-main`
- depends_on: `T62`
- goal: move the product landing page to `docs/` so GitHub Pages can publish it directly from `main` / `/docs`.
- scope:
  - preserve existing `docs/screenshots/` and move the landing page and media into `docs/`.
  - remove the competing custom Pages workflow and update preview/publishing instructions.
  - verify moved assets, commit and push to main; the user owns the Pages source selection.
- verification:
  - 2026-10-02: `docs/index.html` and `docs/install.js` match the approved landing page byte-for-byte. Existing `docs/screenshots/` files are unchanged. The custom deployment workflow is removed and `docs/.nojekyll` exists.
  - Real Chrome checks against the `docs/` preview passed at 375, 768 and 1280 px: no horizontal overflow, all media loaded, clipboard success and denied-access fallback passed, and native 24-second 1080p playback passed. JavaScript syntax and whitespace checks passed. T62's Lighthouse results remain applicable to the unchanged page and media.
  - Publishing instructions now use Deploy from a branch → main → /docs. GitHub's live source was still main/root during the move; the user owns selecting /docs before hosted verification.

### T64: Workflow Notifications in Product Marketing
- status: `done`
- owner: `codex-main`
- depends_on: `T63`
- goal: show success/failure workflow-job alerts and notification customization in the introduction video, website and native screenshots.
- scope:
  - add a dedicated notification scene to the silent 16:9 fictional-data video.
  - capture native notification settings with selected workflow/job filters; publish the screenshot and concise product copy in `docs/`.
  - verify native captures, video frames and browser playback/layout, then commit and push to main.
- verification:
  - 2026-10-02: two native rendering tests passed with fictional data and selected workflow/job filters. The existing offscreen SceneStorage warning remains; app runtime behavior is unchanged.
  - FFrames Skia Metal export is H.264, 1920×1080, 30 fps, 25 seconds / 750 frames with no audio stream. All-frame inspection found no warnings; full encoded-video decoding passed. Seven visually reviewed snapshot comparisons and the all-frame test passed.
  - Real Chrome checks at 375, 768 and 1280 px passed: no horizontal overflow, all five screenshots loaded, notification copy and customization were visible, native playback and seeking to the notification scene passed, and clipboard success/fallback and creator link remained correct. Captures: `/tmp/gho-notifications-qa/`.
  - Three mobile and three desktop Lighthouse runs each scored 100 in performance, accessibility, best practices and SEO. JavaScript syntax, whitespace and main-session source/design review passed.
- notes:
  - Editable FFrames source, pinned Cargo dependencies, fictional native media and seven snapshot baselines are included under `marketing/intro/`; generated video and temporary previews are ignored there. Pages hosts the final export from `docs/assets/intro.mp4`.

### T65: Refresh Actions Jobs Until The Whole Workflow Completes
- status: `done`
- owner: `codex-main`
- goal: fix completed PR checks remaining queued after an early workflow job completes.
- verification:
  - 2026-10-04: reproduced the cache freeze and sibling-rerun invalidation failure on the original implementation; both regressions passed after the fix.
  - 2026-10-04: all 98 core tests and 99 app tests passed. Tuist generation, `./script/build_and_run.sh --verify` (exit 0), and diff whitespace checks passed. App tests retain the unrelated unused-variable warning in `PopoverPerformanceTests.swift:49`.
  - 2026-10-04: GitHub GraphQL checks and REST jobs for GetStream/stream-video-swift#1346 agree that all ten Smoke Checks jobs completed, with the E2E job failing. Native automation could not resolve the running menu-bar app, so the live popup remains visually unverified.
- notes:
  - Cache only nonempty, completed job lists when every associated check is completed and has a completion timestamp. Compare all sibling check snapshots to invalidate reruns; derive workflow summaries from the returned jobs.
  - Changes are local; no release was published.

### T66: Release 0.5.3 (Build 50)
- status: `done`
- owner: `codex-main`
- depends_on: `T65`
- goal: commit and push the Actions cache fix to main, publish a signed and notarized GitHub release, and verify Homebrew and website distribution.
- verification:
  - 2026-10-04: OCR delegation reviewed the one selected production file against Swift rules (1/1, 100% coverage), with no blocking findings. Tests excluded by OCR defaults and plan/changelog prose were reviewed manually. The 98 core and 99 app tests passed during T65 validation.
  - 2026-10-04: main matches origin/main before the release commit. Live website download points to GitHub's latest-release URL and has no pinned version, so no website source update is needed.
  - 2026-10-04: fix and changelog committed/pushed to main as `cc498ff2ec161aadf4acbe541c4023216b638c92`; release tag `0.5.3` resolves to that commit. Universal Release archive contains x86_64 and arm64, version 0.5.3/build 50, with Developer ID signing and Hardened Runtime. Strict signature verification passed.
  - 2026-10-04: Apple accepted notarization submission `d4e8a0bf-a48e-4f46-adb6-8f0ce0cfa405`; DMG stapling and ticket validation passed, and Gatekeeper accepted the app as Notarized Developer ID. The local DMG-path assessment returned Insufficient Context, handled by the existing release script after ticket validation. Archive retains the existing unset-app-category and App Intents metadata warnings.
  - 2026-10-04: published https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.5.3 as the latest stable release with DMG and checksum assets. GitHub's DMG digest matches the local checksum: `ce8c3a13a82d91de75bb36e70f1cbff4ae87d115ca41f9110586a17652161edf`.
  - 2026-10-04: Homebrew workflow `37230499549` succeeded and pushed cask update `58f22e1b7f1cbdeb9c4c6c9765c1650ebd56b179`. A fresh public tap reports 0.5.3 with the matching SHA-256; cask style, online audit, and public download/checksum verification passed.
  - 2026-10-04: https://ipavlidakis.github.io/gh-orchestrator/ returns HTTP 200, and its Download for Mac link resolves to the 0.5.3 release with HTTP 200. No website source change or separate deployment is needed.
- notes:
  - 2026-10-04: user explicitly authorized committing, pushing main, and publishing the release across GitHub, Homebrew, and the website where needed.

### T67: Release 0.5.4 (Build 51)
- status: `done`
- owner: `codex-main`
- depends_on: `PLAN-menu-bar.md:T30`, `T31`, `T32`, `T33`, `T34`
- goal: push the completed comment, Dock lifecycle, and header changes to main, publish a signed and notarized stable release, and verify the automatic Homebrew update.
- verification:
  - 2026-10-07: main and origin/main agree before the release commit. Latest public release is 0.5.3/build 50.
  - 2026-10-07: all 100 app tests and Tuist/build/launch verification passed on the final source before release preparation. Three existing SceneStorage fixture warnings remain.
  - 2026-10-07: OCR delegation reviewed all seven selected production files against Swift rules (7/7, 100% coverage), with no blocking findings. Excluded tests, JSON fixture, design and feature-plan changes, and release prose were reviewed manually.
  - 2026-10-07: release checks exposed two existing FIFO mock assumptions in concurrent repository tests. Reused the routing transport to associate responses with each repository query, keeping both behavioral assertions. All 11 snapshot service tests and all 98 core tests passed after the fixture repair, without warnings.
  - 2026-10-07: committed/pushed the changes and changelog as `d4fc1b85d046f9217ae8c665bbbfccff942aca7d`; release tag 0.5.4 resolves to that exact commit. Release archive has version 0.5.4/build 51, macOS 15 minimum, x86_64 and arm64, Developer ID signing, and Hardened Runtime.
  - 2026-10-07: Apple accepted notarization submission `09c94471-a422-4e81-8e49-9840ac1131df`; DMG stapling and ticket validation passed. The script handled the existing local DMG-path Insufficient Context result after validation. Gatekeeper accepted the archived and public-download apps as Notarized Developer ID. Existing category and App Intents archive warnings remain.
  - 2026-10-07: published https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.5.4 as the latest stable release after verifying both uploaded assets. The local checksum, GitHub DMG digest, and publicly downloaded DMG agree: `656aa3c4e9135bd23c376cf3b3e4dc9dd00ca5841151bcb352a9d850c11b26e8`.
  - 2026-10-07: Homebrew workflow `37635746349` succeeded and committed cask update `223911a`. The refreshed public tap reports 0.5.4 with the matching SHA-256; cask style, online audit, and Homebrew fetch passed. The public DMG's mounted app passed strict signature and Gatekeeper checks, and its version/build, deployment minimum, and both architectures match the archive.
- notes:
  - The user explicitly authorized pushing everything to main and making a new Homebrew release. Keep release secrets in the ignored local config; use the existing same-repository tap and publication workflow.

### T68: Recover Pages Deployment After Release
- status: `done`
- owner: `codex-main`
- depends_on: `T63`, `T67`
- goal: diagnose the failed Pages run, recover publishing from main /docs, and verify the deployed site.
- verification:
  - 2026-10-07: run `37636686560` failed for `afbd847e16164bd030e312ca85dc0c89b6224cfb`. Its build job remained queued without steps, logs or error annotations; deploy was skipped. Only PLAN.md changed from the preceding successful Pages revision `223911a`.
  - 2026-10-07: live Pages configuration remains branch publishing from main /docs. The two preceding deployments succeeded; retry the same failed revision before changing website source or publishing configuration.
  - 2026-10-07: reran `37636686560` on the identical `afbd847e16164bd030e312ca85dc0c89b6224cfb` revision. Attempt 2 completed successfully: build 6 seconds, status reporting 4 seconds, deploy 22 seconds. The Pages API now reports that revision built without an error.
  - 2026-10-07: the hosted landing page loads in a real browser with the expected GHOrchestrator title, product heading and latest-release download link. No website source or publishing configuration change was needed. The original failure occurred before build execution; GitHub exposes no precise cause, so recovery is verified without claiming a confirmed root cause.
- notes:
  - User reported the Pages deployment failure after the 0.5.4 release. Preserve the chosen branch-based publishing setup.

### T69: Release Notification Dock Fix
- status: `done`
- owner: `codex-main`
- depends_on: `PLAN-notifications.md:N09`, `T67`
- goal: commit and push the notification-click Dock fix, then publish version 0.5.5/build 52 and verify the automatic Homebrew update.
- verification:
  - 2026-10-08: OCR delegation reviewed both selected production files against the Swift rules (2/2, 100% coverage), with no blocking findings. The excluded regression and three Markdown files were reviewed manually.
  - 2026-10-08: all 101 app tests and 98 core tests passed. Three existing rendering-fixture warnings remain; the core run and preceding build/launch verification had no warnings. Whitespace validation passed, and the configured Developer ID identity and notary authentication were verified.
  - 2026-10-08: committed and pushed the fix as `983477ecaf0de9880723c4712900e26d0ba0eebe`; tag 0.5.5 resolves to that exact commit. The archive and public-download app contain version 0.5.5/build 52, macOS 15 minimum, `LSUIElement=true`, x86_64 and arm64, Developer ID signing, and Hardened Runtime.
  - 2026-10-08: Apple accepted notarization submission `fb1d44de-b84b-4b95-9dee-56065c00e467`; DMG stapling and validation passed. Gatekeeper accepted both the archive and publicly downloaded app as Notarized Developer ID. Existing missing-category and local-DMG Insufficient Context warnings remain; the latter is handled after successful notarization and staple validation.
  - 2026-10-08: published https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.5.5 as the latest stable release after verifying both uploaded asset digests. The local checksum, GitHub digest, publicly downloaded DMG, and cask agree: `e0afe39d89ff26347d3b129023248edba4533fd3a42d189132d589629d4375c5`.
  - 2026-10-08: Homebrew publication workflow `37693927278` succeeded and pushed cask commit `bbccd09`. The refreshed tap reports 0.5.5 with the matching checksum; cask style, online audit, and Homebrew fetch passed. Integrated the automated cask commit with a fast-forward and detached the public verification DMG.
- notes:
  - The user accepted the local fix and authorized commit, push, and a new release. Reuse the existing release config and same-repository Homebrew publication workflow.

### T70: Release In-App PR Conversations and Settings Polish
- status: `done`
- owner: `codex-main`
- depends_on: `PLAN-pr-viewer.md:PV01` through `PV10`, `T69`
- goal: Commit and push the accepted PR viewer/content/actions and Settings improvements, then publish version 0.5.6/build 53 and verify its signed notarized assets and automatic Homebrew publication.
- verification: Open Code Review delegated review covered all 10 selected production files with no blocking findings; excluded tests and design/plan files were checked manually. Final full app suite passed 115 tests and core suite passed 105 tests. The 2,004-row conversation and 1,000-thread fixtures measured p95 viewport update/forced layout of 4 ms and 3 ms, with at most 7 and 12 mounted rows. Tuist generation and build/launch verification passed. Source/tag `4e7655d3510d4868b33d987590dae3c967d2e132` was pushed to main and published as latest stable [0.5.6 (Build 53)](https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.5.6). The universal macOS 15+ DMG was Developer ID signed, notarized (accepted submission `7947251c-24f3-4ad9-bedd-29faf45986ad`), stapled and validated. Archive and downloaded apps passed strict codesign and Gatekeeper checks, with both x86_64/arm64, version 0.5.6/build 53, LSUIElement=true, and the HTML renderer bundled. Local checksum, uploaded asset digest, downloaded artifact and cask agree: `7ef79b203f7b550a91ea17dda1ce8fe55aa3ddded8b5878987159b1b4f81fdb0`. [Homebrew workflow 37776298258](https://github.com/ipavlidakis/gh-orchestrator/actions/runs/37776298258) passed and pushed cask commit `8565489`; local main fast-forwarded it. The refreshed public tap reports 0.5.6; cask style, online audit and fetch passed.
- notes: The user accepted the local UI and explicitly authorized commit, push and a new release. Reused the existing local release configuration and repository release/Homebrew scripts; Browser remains the default destination and code diffs remain deferred. Final combined validation exposed UI-harness visibility/timing failures: benchmark windows now stay unoccluded, frame scheduling has a timer fallback, synthetic clicks enter the application event queue, and foreground Settings captures wait for activation to settle. Existing SceneStorage and archive category warnings, plus handled local-DMG Insufficient Context output, remain; older macOS appearance is not visually verified. During publication a draft metadata PATCH lacking tag_name selected a temporary draft tag. The published release was corrected to 0.5.6 with the exact source SHA, the unused empty draft and temporary tag were removed, and the existing Homebrew workflow was dispatched for 0.5.6 after the original temporary-tag run failed. Future draft metadata PATCH requests should retain the intended tag_name explicitly. The source development app was launched locally; the installed app was not upgraded.

### T71: Release Merge Conflicts And Dashboard Persistence
- status: `done`
- owner: `codex-main`
- depends_on: `PLAN-pr-viewer.md:PV11`, `PLAN-menu-bar.md:T35`, `T70`
- goal: Commit and push the merge-conflict indicators and additional dashboard-persistence fix, then publish 0.5.7/build 54 with verified signed/notarized universal DMG and automatic Homebrew update.
- verification: Source/tag `ca51301c8af960755fdc4b71d3de5d20ff60448d` was committed and pushed, then published as latest stable [0.5.7 (Build 54)](https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.5.7). All 106 core tests and 47 focused dashboard/Settings/design-render tests passed; Tuist generation, build/launch verification and diff checks passed. The universal arm64/x86_64 macOS 15+ app has version 0.5.7/build 54 and LSUIElement=true. Strict signing and Gatekeeper checks passed. Apple accepted notarization submission `0e07978a-aa83-44c3-8d63-7ca356506fc4`; stapling and validation passed. Local DMG, uploaded GitHub asset digest, public downloaded DMG and published cask match SHA-256 `b94a29c934557f1393168f26c8369995aaa74104b2c4abecd6c890c39d624856`. The public downloaded DMG staple also validated. [Homebrew workflow 37788229142](https://github.com/ipavlidakis/gh-orchestrator/actions/runs/37788229142) succeeded and pushed cask commit `8ff82ca`; both repository and public tap fast-forwarded it. Homebrew cask style, online audit and fetch passed.
- notes: The user authorized commit, push and release, then requested the dashboard-persistence fix before those steps. Both increments are included. The release metadata PATCH explicitly retained tag_name=0.5.7 and used the exact candidate SHA; the public tag resolves to that SHA. Full app-suite UI-harness limitations remain recorded in T35 and PV11: 117/119 passed, with an intermittent key-window assertion and a Settings capture failure that also reproduced before the persistence fix; the final focused design-rendering run passed. Two existing archive metadata/category warnings remain. Live pointer/relaunch automation timed out; the development app was launched, and the installed app was not upgraded.

### T72: Discover Repositories Within Notifications And Insights
- status: `done`
- owner: `codex-main`
- depends_on: `PLAN-menu-bar.md:T36`
- goal: remove the Repositories Settings pane and let users search GitHub repositories directly in Notifications and Actions Insights, while keeping configured repositories visible without search.
- scope:
  - paginated authenticated repository discovery in the core package, using the existing GitHub API client.
  - shared searchable selection UI with on-demand workflow details and explicit loading/error states.
  - preserve existing repository notification preferences and Insights selection in the local settings file; discovery refreshes never replace saved configuration.
- verification:
  - 2026-10-08: all 18 focused core settings/repository-discovery tests and all 62 focused app Settings, persistence, notification-monitor, dashboard and rendering tests passed. Regressions for switching Insights repositories, forgetting the selected repository and adding an unwatched repository to an active notification monitor were demonstrated failing before their fixes. Legacy settings migrate, discovery never replaces configured repositories, notification enablement stays opt-in, and Insights filters restore per repository after switching/relaunch.
  - 2026-10-08: foreground light/dark native split-view captures verified trailing toolbar search and refresh, system glass, configured repository visibility without searching, and readable filter controls. Tuist generation, final `./script/build_and_run.sh --verify`, and whitespace checks passed.
  - 2026-10-08: Open Code Review delegate preview/rules covered all 9 selected production files against the Swift rules, with no remaining actionable findings: AppController.swift, RepositoryNotificationMonitor.swift, ActionsInsightsSettingsPane.swift, SettingsModel.swift, SettingsPlaceholderView.swift, AppSettings.swift, RepositorySearchSettingsGroup.swift, SettingsRepositoryListState.swift and RepositoryListService.swift. DESIGN.md and PLAN.md were excluded as unsupported extensions; six changed test files were excluded by default path rules. All eight exclusions were inspected manually.
- notes:
  - Local implementation only; no app-repository commit, push, PR, or release requested.
  - Full core suite passed 116/117; the unchanged `ActionsWorkflowJobListServiceTests.testListJobNamesAggregatesRecentWorkflowRunJobs` request-order assertion also failed in 3/5 repetitions at the unchanged baseline HEAD. Its baseline worktree was archived after verification. The full app suite was not run. Two existing SceneStorage rendering-harness warnings remain. One intermediate rendering run exited its test runner early with code 0; subsequent focused and final 62-test runs passed.
  - Native computer control timed out selecting the running debug app, including an absolute-path retry. Actual foreground test-window visuals and debug app build/launch passed; live pointer search/selection with the app's OAuth token and private organization visibility remain unverified. Older macOS appearance was not visually verified.

### T73: Release Repository Discovery And Global PR Categories
- status: `done`
- owner: `codex-main`
- depends_on: `T72`, `PLAN-menu-bar.md:T36`
- goal: commit and push the accepted repository Settings changes, then publish 0.5.8/build 55 and verify the signed/notarized universal DMG, public download and automatic Homebrew update.
- verification: Committed and pushed source `11f9c8c1649330ac9340970f52b87eddf58db8f7`; tag 0.5.8 resolves to that exact SHA. Published latest stable [0.5.8 (Build 55)](https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.5.8). The universal x86_64/arm64 macOS 15+ archive and publicly downloaded app report version 0.5.8/build 55, LSUIElement=true, Developer ID signing and Hardened Runtime; strict codesign and Gatekeeper checks passed. Apple accepted notarization submission `95c4ebbf-f495-4331-bed2-741cfc3971a1`; local and public DMG staple validation passed. Local hash, uploaded asset digest, public downloaded DMG, public checksum and both casks match SHA-256 `fb07f271e745a9c6318e64e6eb6b887f509471607015a3a5c89263ccc5d5d4e5`. [Homebrew workflow 37822463499](https://github.com/ipavlidakis/gh-orchestrator/actions/runs/37822463499) succeeded and pushed cask commit `5482c44`; the source checkout and public tap fast-forwarded it. Cask style, online audit and Homebrew fetch passed. The verification DMG was detached. T72 records the 62 focused app tests, 18 focused core tests, visual captures, build/launch and source review.
- notes: The user accepted the screenshots and explicitly authorized commit, push and release. Reused the existing release config and same-repository Homebrew workflow. Draft readback used the release ID; publication explicitly retained tag_name=0.5.8 and pinned target_commitish to the source SHA. Existing archive category/metadata warnings and handled local-DMG Insufficient Context output remain. The previously disclosed core request-order test flake, full-app-suite and live OAuth interaction limits remain unchanged. The installed app was not upgraded.

### T74: Refresh Website Screenshots And Intro Video
- status: `done`
- owner: `codex-main`
- depends_on: `T73`
- goal: update the website screenshots and intro video to show the global PR categories and the Notifications/Insights repository search structure, then verify the published site media.
- verification: Tuist generation passed. All three DesignParityRenderingTests passed; the final resized Settings capture rerun passed. Foreground native pane captures include the five-section sidebar, toolbar search/refresh and configured repository preferences; Notifications omits the Debug previews section by using a shorter window. Refreshed all five PNG sources/README screenshots and WebP website copies, preserving the new dimensions. Rebuilt the FFrames video and poster: H.264/yuv420p, 1920x1080, 30 fps, 750 frames/25 seconds, no audio stream, fast-start MP4. Both Rust tests passed after deliberate snapshot updates and manual inspection of all seven scene frames; every frame passed diagnostics. Settings scenes keep search visible throughout. Browser checks at 375, 768 and 1280 px passed without horizontal overflow; all screenshot images loaded with matching intrinsic dimensions. Native browser video playback reached 25 seconds with no error. Committed/pushed media as `d0ce24a364132c09da02e827046a2de22a34fd61`; [Pages deployment 37826057934](https://github.com/ipavlidakis/gh-orchestrator/actions/runs/37826057934) succeeded. The public HTML, five WebPs, poster and video returned HTTP 200 with matching SHA-256 hashes and correct content types. Public video SHA-256 is `e68c8da089766136019fc83da0ffd90d32523d2cd756e1e87dbfa9916470a32a`. The live page's gallery loaded all five updated screenshots without overflow; published browser evidence is `/tmp/gh-orchestrator-website-published.png`. Restored normal browser sizing and left the public site open.
- notes: The user requested this follow-up during release verification. Preserved the existing website/video styling and renderer; media changes require no additional app release. Updated setup/caption/README copy to replace repository registration and legacy scope labels. Media URL version queries invalidate returning visitors' cached captures. Main-session OCR review covered both selected files, plus the excluded Swift capture fixture and Markdown manually; binaries were visually reviewed and source/display copies verified. No actionable findings. Existing Xcode metadata extraction and Rust QTKit/future-compatibility warnings remain. The standalone screenshot harness does not host SceneStorage; its demo sidebar mirrors production and hosts the production pane components without adding a production test seam.

### T75: Showcase The Native PR Viewer On The Website
- status: `done`
- owner: `codex-main`
- depends_on: `T74`, `PLAN-pr-viewer.md:PV17`
- goal: capture Conversation and Files changed with fictional data, feature both on the website and in the silent introduction, and verify the published media.
- verification: Tuist generation and the app verification build passed. PRViewerMarketingRenderingTests passed with both foreground window captures, including a visible native inline review card. The video is H.264/yuv420p, 1920x1080, 30 fps, 1,020 frames/34 seconds, 6.97 MB and no audio stream. Both Rust tests passed with nine snapshot comparisons and all-frame diagnostics; all scenes were visually inspected. Browser checks at 375, 768 and 1280 px fit without horizontal overflow; all seven gallery images loaded with matching intrinsic dimensions, and playback reached 34 seconds with no error. Full encoded-video decoding passed. Commit `05f20837c821b718b53507865e5924aa0a700ffb` was pushed to main; [Pages deployment 38177771241](https://github.com/ipavlidakis/gh-orchestrator/actions/runs/38177771241) succeeded. The public HTML, new screenshots, video and poster returned HTTP 200 with correct content types and matching SHA-256 hashes. Public browser readback confirmed the new viewer gallery and 0.5.9 video. Video SHA-256: `cd764afd21f0b3063fd3b7e62594dc21394d933f8b55a5e5cf6ddc359d7f9f7c`.
- review: OCR delegation selected the HTML and two Rust files; all three source files and diffs were inspected against their rules. The excluded Swift capture fixture and Markdown were reviewed manually, and binary media were visually inspected. No actionable findings. Existing Rust QTKit linker and block dependency future-compatibility warnings remain.
- notes: Reuse the existing static site, native capture harness and FFrames renderer. No app behavior changes or additional app release.

### T76: Review T3 Code GitHub Integration
- status: `done`
- owner: `codex-main`
- goal: compare the two GitHub integrations and propose a migration plan that reduces avoidable work while retaining app features.
- verification: Reviewed public T3 Code `1d667c9095e4` and this repo at `35db93ae2dd4`. Astra 6.3 Medium completed an independent review. All 131 baseline Swift core tests passed. Checked source links, Markdown whitespace, and plan wording.
- notes: Extract the standalone Swift package first. The revised plan defines caller-supplied dependencies and a standalone CLI acceptance check. Measure requests before changing polling. Live network performance and the installed T3 release remain unmeasured.

### T77: Release GHOrchestrator 0.6.0 (Build 57)

- status: `done`
- owner: `release-0.6.0`
- depends_on: `PLAN-github-integration.md:GC15`, `PLAN-github-integration.md:GC17`, `PLAN-notifications.md:N11`, `PLAN-pr-viewer.md:PV32`
- goal: publish 0.6.0 build 57 as a universal Developer ID release for macOS 15+ and verify the public DMG, checksum, and automatic Homebrew update.
- source: tag `0.6.0` resolves to the exact archived source `c17f067411ca22b766464d84afebc8c89342b93b`.
- verification:
  - All 11 milestone issues were closed. The archived source shares exact tree `a728752e368ddd504956028a3f6c39b78055c09b` with verified #39 head `e491b5c149412f73f58e43cf8039de71d4e04420`. Reviewed the 40 native-host integration results and the serial focus test. Tuist generation, Xcode 27.2 Release archive, packaging dry run, and both Homebrew automation test groups passed.
  - The archive and mounted app passed strict Developer ID signature checks. Both slices used Hardened Runtime, and the bundled renderer matched source. Apple accepted notarization submission `6503c30d-2bcc-48e0-8a7f-086ea3c3e36e`. The release lead independently verified the public download's checksum, staple, strict codesign, and Gatekeeper acceptance as Notarized Developer ID. The downloaded app reported 0.6.0 build 57, macOS 15.0 minimum, and arm64 plus x86_64.
  - GitHub published release ID `481933479` as latest stable. Public DMG asset `880547657` has SHA-256 `da349be96269066c4c033f1efa2893ac9c3666f884bbc22d34406cb7c0775ee7`, and checksum asset `880547893` has SHA-256 `5883217d84c657b332ce58e17aca809f48f3c1eec4652fcdd7cd97b0f932642b`. Both match the authenticated draft downloads and final local files. [GHOrchestrator 0.6.0](https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.6.0)
  - The release-triggered Homebrew workflow succeeded. Cask commit `a3bf8b86de900b3720ea26d0955f31dedb6967ba` records version 0.6.0 and the published DMG digest. [Homebrew workflow 49332965328](https://github.com/ipavlidakis/gh-orchestrator/actions/runs/49332965328)
- notes: The first package had a blank OAuth setting in the generated plist and was discarded before upload. The runner supplied the configured value through that plist, checked the rebuilt archive before notarization, then verified the same value in the mounted DMG. Packaging output redacted the value. The running app stayed active during packaging and public verification.

## Suggested Parallel Pickup Order
### Historical v1 phase
- Agent 1: `T01`
- Agent 2: `T02` after `T01` lands, then `T07`
- Agent 3: `T03` after `T01` and `T02`
- Agent 4: `T04` after `T02` and `T03`
- Agent 5: `T05` after `T04`
- Agent 6: `T06` after `T04` and `T05`
- Agent 7: `T08` after `T06` and `T07`
- Agent 8: `T09` after `T08`
- Agent 9: `T10` after `T07`
- Agent 10: `T11` after the core data and state tasks land

### OAuth migration phase
- Agent 1: `PLAN.md:T13`
- Agent 2: `PLAN.md:T14` after `PLAN.md:T13`
- Agent 3: `PLAN.md:T15` after `PLAN.md:T14`
- Agent 4: `PLAN.md:T16` after `PLAN.md:T15`
- Agent 5: `PLAN.md:T17` after `PLAN.md:T14` and `PLAN.md:T15`
- Agent 6: `PLAN.md:T18` after `PLAN.md:T17`
- Agent 7: `PLAN.md:T19` after `PLAN.md:T16`, `PLAN.md:T17`, and `PLAN.md:T18`

## Cross-Task Rules
- Keep the app target thin. Process execution and payload parsing belong in the local package.
- Keep OAuth token exchange and GitHub HTTP calls out of presentation code.
- Follow the dependency scope in [AGENTS.md](AGENTS.md#purpose) and the [Rust frontend plan](PLAN-rust-frontend.md#toolkit-proof-and-dependency-exception).
- Favor `Codable`, value types, and explicit mappers over loosely typed dictionaries.
- Keep failures user-visible and actionable, especially around GitHub login, missing OAuth configuration, and API or auth errors.

## Decision Log
- 2026-12-30: The owner chose to support Linux and Windows, with a shared Rust host that macOS adopts after parity, giving up the separate XPC process. [Decisions](PLAN-linux-windows.md#decision-log)
- 2026-12-28: The owner replaced the bundled @pierre/diffs renderer with a native diff in Files changed. This ends the 2026-10-10 exception for @pierre/diffs. `rune-highlights`, `procwatch` and `rune-unicode` at one pinned revision are approved for the app. [Task](PLAN-gpui-redesign.md#native-diff-in-files-changed)
- 2026-12-27: The owner decided that the installed GitHub CLI is the only credential source, after confirming that `gh` sign-in works in 0.9.8. The app reads the github.com token at launch without a choice or an opt-in. OAuth sign-in, its client ID and its stored session leave the shipping graph. This supersedes the 2026-04-14 and 2026-04-15 OAuth decisions and the 2026-12-27 decision that made `gh` an optional source. API calls remain direct HTTP. [Task and upgrade behavior](PLAN-rust-frontend.md#github-cli-as-the-only-sign-in)
- 2026-12-27: The owner approved the GitHub CLI login as an optional credential source beside the OAuth app, because organizations with OAuth App restrictions reject writes made with the app's token. This narrows the 2026-04-14 decision that moved authentication from `gh` to OAuth: OAuth stays, existing sessions stay on OAuth until the user switches, `gh` supplies only the token, and every API call remains direct HTTP. [Credential boundary](PLAN-rust-frontend.md#github-cli-sign-in)
- 2026-12-16: The owner approved the Rust frontend cutover in the next stable release, retirement of both Swift authenticated backends and selectors, and thin native adapters. Preserve stock settings and Keychain identity and recover by reinstalling signed 0.7.0. Qualify Rune first within the approved dependency exception. Ship macOS 15+ on Apple Silicon and Intel, with a documented Windows/Linux path. The milestone ends after public verification of the exact signed candidate. [Milestone decisions](PLAN-rust-frontend.md#decision-log)
- 2026-12-16: The owner approved the Rust default and publication of 0.7.0. [Release task](PLAN-rust-backend.md#ship-rust-as-the-default-in-070)
- 2026-12-14: The milestone 1 decision to run without a companion service applied through 0.6.0. Milestone 2 targets one bundled Swift XPC backend after signed macOS 15+ upgrade, rollback, and parity checks. Swift stays the default. The Rust trial is limited to collapsed dashboard reads inside that Swift service. The current wiring is still in-process. [Backend decisions and gates](PLAN-backend.md)
- 2026-12-14: The GitHub rewrite starts with a standalone SwiftPM library product and target named `GitHubCore`. The app and future CLIs supply dependencies and configuration explicitly. Clients use typed GitHub operations through the package's public interface. [Package boundary](PLAN-github-integration.md#package-boundary)
- 2026-10-12: T75 adds the native PR viewer's Conversation and Files changed to the website, README screenshots and silent video. Use fictional review data and full-width viewer captures; keep the existing menu-bar and Settings scenes.
- 2026-10-10: The user selected diffs.com for PR code viewing. Permit a pinned, locally bundled @pierre/diffs renderer and build tooling for that resource only; all GitHub transport stays in Swift. Implementation and validation are tracked in PLAN-pr-viewer.md:PV17.
- 2026-10-08: T72 removes manual repository registration and its Settings pane. Notifications and Actions Insights search an authenticated GitHub repository catalogue, keep saved repositories visible without searching, and retain existing local preferences independently of discovery. Newly discovered repositories are not automatically watched; workflow details load only after configuring/selecting a repository. Search and refresh belong in the native window toolbar, adopting system search behavior and Liquid Glass on macOS 26.
- 2026-10-08: PLAN-menu-bar.md:T36 replaces repository-scoped Mine/All discovery with global Authored by me / Needs my review categories and a native category menu. Configured repositories remain available for repository-specific settings; global discovery, grouping, sorting and local repository filtering include newly discovered repositories.
- 2026-10-08: the menu-bar dashboard scope and repository filter join its sorting preferences in the existing Application Support settings file. PLAN-menu-bar.md:T35 owns restoration before the first fetch, persistence across app/popover sessions, and clearing a removed repository filter.
- 2026-10-08: Settings uses a native NavigationSplitView/sidebar List, with system glass and corner geometry instead of custom rail drawing or repeated AppKit chrome overrides. Hide the sidebar toggle/title bubble; preserve native window-control integration with scene styles and a standard macOS 26 toolbar spacer. PLAN-pr-viewer.md:PV09 owns this visual-polish increment.
- 2026-10-08: The optional In App PR destination opens a native summary/conversation window; Browser remains the default. PLAN-pr-viewer.md owns the paginated viewer and scrolling-performance validation. Code diffs are deferred.
- 2026-10-07: PLAN-notifications.md:N09 declares `LSUIElement` for the menu-bar app and routes notification links through AppController's existing Dock-policy restoration. Visible Settings and the explicit Dock preference continue to control temporary regular-app activation.
- 2026-10-02: T64 gives workflow-job notifications a dedicated marketing scene and screenshot. Alerts cover successful and failed PR-attached jobs; customization is by repository, trigger, workflow and job. Keep fictional data, silent playback and installation commands only on the website. Rebalance the introduction to 25 seconds.
- 2026-10-02: T63 supersedes T62's `website/` Actions deployment. The user chose branch-based Pages publishing from `main` / `/docs`; landing files move into `docs/` alongside preserved README screenshots, and the custom deployment workflow is removed to prevent competing publications.
- 2026-10-02: T62 adds a static product site in `website/`, with deployment from `main` through GitHub Pages Actions after the user enables that source. The web presentation extends the existing indigo app identity, uses the T61 silent intro and fictional native captures, and includes Homebrew installation plus a creator website link.
- 2026-10-02: T60 supersedes T59's manual cask maintenance: a GitHub `release.published` workflow verifies the final DMG against its checksum asset and commits the cask update to the default branch. Drafts, prereleases, and older releases cannot advance or roll back the cask. Release uploads create a draft first and publish after both assets upload when a public release was requested.
- 2026-10-02: Homebrew distribution uses `Casks/gh-orchestrator.rb` in this repository, with an explicit Git URL in `brew tap`. The cask installs the existing signed, notarized universal DMG and pins its version and SHA-256; release maintainers update both after publishing each stable release.
- 2026-10-01: the dashboard and General Settings expose persisted PR ordering: title A-Z (default), creation newest first, or creation oldest first. T25 supersedes the fixed-title-only decision.
- 2026-10-01: Debug builds use stable Apple Development signing with the existing personal team UBW6JB7T2F certificate, preserving the Keychain designated requirement across rebuilds. Dashboard chrome and controls follow native macOS defaults; see `PLAN-menu-bar.md:T22` and `T23`.
- 2026-10-01: PR rows use stable natural title A-Z ordering rather than update time; repository sections retain latest-activity ordering. Implementation is tracked in `PLAN-menu-bar.md:T21`.
- 2026-04-14: v1 scope updated from “all open PRs for the user” to “open PRs for a user-configured repository allowlist”.
- 2026-04-14: polling changed from fixed cadence to a user-configurable interval with a Settings surface.
- 2026-04-14: dedicated Settings window added to show `gh` CLI health, connected account, and app configuration.
- 2026-04-14: app settings persistence changed from `UserDefaults` to a file-backed store in Application Support (`plist` or `json`).
- 2026-04-14: automatic refresh while the menu window is visible was disabled; polling now runs only while the window is hidden, and opening the menu must not trigger a reload.
- 2026-04-14: tapping the unresolved-comments badge should expand a list of unresolved review comments showing author, file path, and comment text, with comment rows linking to the browser.
- 2026-04-14: opening the menu must preserve an already-running hidden refresh rather than cancelling it, and loading feedback belongs in the header instead of replacing list content.
- 2026-04-14: the Settings window now needs a persisted Dock icon visibility preference, a Quit action, and more native macOS settings presentation.
- 2026-04-14: authentication and transport pivoted from the local `gh` CLI to GitHub OAuth App login with PKCE, Keychain-backed token storage, and direct GitHub GraphQL and REST requests because the app must work without per-repository GitHub App installation.
- 2026-04-15: downloadable public builds must not embed a GitHub OAuth client secret; GHOrchestrator will use GitHub OAuth device flow with a client ID only, and the OAuth app must have device flow enabled in GitHub settings.
- 2026-04-15: direct distribution will use a stapled Developer ID-signed `.dmg` attached to a GitHub Release, with release uploads performed through the GitHub REST API.
- 2026-04-15: failed GitHub Actions steps in the menu-bar dashboard should expose a retry affordance that reruns the containing job when GitHub allows it; step-level rerun is not available, so permission or API failures must stay inline with the existing dashboard content.
- 2026-04-15: the menu-bar dashboard can switch between the signed-in user's PRs and all open PRs in configured repositories, can focus one configured repository, and should collapse other expanded PR detail bubbles when a new checks/comments bubble opens.
- 2026-04-15: refresh failures after successful dashboard loads should preserve the last visible content, show a warning banner for stale data, and disable dashboard filter controls until a refresh succeeds.
- 2026-04-15: local macOS notifications are configured per observed repository, evaluate all open PRs independent of dashboard filters, and use first-load baselines to avoid notifying old events.
- 2026-04-15: the persisted Dock icon preference is overridden while the Settings window is open so the window remains reachable from the Dock after it loses focus.
- 2026-04-15: menu-bar popup actions should use one ellipsis/more menu containing Refresh, Settings, and Quit; duplicate Refresh/Quit actions should be removed from Settings > General.
- 2026-04-15: start-at-login is an app-owned preference backed by `SMAppService.mainApp`, with the desired state persisted in `AppSettings` and system registration status surfaced in Settings.
- 2026-04-15: software updates will use the existing GitHub Release DMG artifacts directly: core code checks release metadata and checksum assets, while the app target owns automatic checks, downloads, DMG mounting, replacement, and relaunch.
- 2026-04-15: dashboard polling should continue at the configured interval while the menu-bar window is visible; opening or closing the menu should not itself force a refresh.
- 2026-04-15: the Actions insights Settings dashboard will fetch selected-period GitHub Actions data live, aggregate it in memory, persist only selection preferences in the existing Application Support settings file, and avoid adding a metrics database or disk cache for the first implementation.
- 2026-04-17: the menu-bar icon will be a template-rendered monochrome glyph, while the running Dock icon will swap between light and dark artwork to match system appearance because the bundled macOS `AppIcon.appiconset` itself does not support appearance-specific variants.
