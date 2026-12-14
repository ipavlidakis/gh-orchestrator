# GH Orchestrator Notifications Plan

## Purpose
- Track implementation of local macOS notification triggers for configured repositories.
- The Swift backend owns repository polling and per-trigger baselines. It uses the event evaluator in the core package. The app supplies settings and session signals and handles macOS authorization, delivery and click routing. [Backend scheduling](PLAN-backend.md#45-move-authenticated-refresh-scheduling-and-notification-state-into-the-swift-backend)
- Follow the repo-wide rules in `PLAN.md` and `AGENTS.md`.

## Decision Log
- 2026-10-07: Notification clicks reuse AppController's browser-opening and Dock-policy restoration path. Declare the menu-bar app as a Launch Services agent so system activation starts without a Dock icon; the existing Settings and explicit Dock preference overrides remain authoritative.
- 2026-04-17: Notification preview tooling lives in the Notifications settings pane as a Debug-only section and sends synthetic events through the app-owned local notification delivery seam instead of mutating live repository state.

## Task Board

### N11: Remove an Observed Repository from Notifications
- status: `done`
- owner: `ipavlidakis/remove-observed-repository`
- depends_on: `N10`, `PLAN.md:T72`
- scope: [Issue #37](https://github.com/ipavlidakis/gh-orchestrator/issues/37). Use Backspace in the focused repository list and Remove in an observed row's context menu. Share the existing local confirmation and reconciliation, including late results. Preserve independent global authored and review-requested discovery.
- verification:
  - All 15 focused GHOrchestratorCore tests, 28 GitHubCore discovery and snapshot tests, and 40 macOS integration tests passed. Fixture reads verified that removal stops polling the repository and discards late notifications, workflow lists, job lists and Insights results. A matching PR from the removed repository remained in both global search categories.
  - The native Settings fixture passed three serial runs on macOS 27.2.1 using an accessory test host. It right-clicked an alternate row, removed the selected and final rows using Backspace, edited the toolbar search, and reopened the temporary settings file. Earlier event timing failures were resolved by waiting for the menu to close and the toolbar and list focus to settle.
  - Tuist generation, the signed Debug build, strict signature verification and `git diff --check` passed.
- notes: Both entry points show the same native alert with the existing local deletion copy. Actions Insights retains its Forget saved repository settings context action. Verification used local fixtures with no live writes. The user's running app stayed active during the signed test host runs.

### N10: Trigger-Specific Repository Notification Polling
- status: `done`
- owner: `github-notification-signals`
- depends_on: `PLAN-github-integration.md:GC09`, `PLAN-github-integration.md:GC11`
- scope: [Issue #13](https://github.com/ipavlidakis/gh-orchestrator/issues/13). Read enabled signals through the application GitHub client, reconcile complete repository coverage, and preserve failed signal baselines and configured notification cadence.
- implementation: Page the repository's open PR connection so search index omissions cannot hide PRs. If a nested GraphQL error removes a PR row, retry the compact connection and retain the incomplete details. Use Actions run state and fetch filtered jobs by run attempt. Keep account and settings invalidation active while awaiting notification authorization and delivery.
- verification:
  - All 109 GitHubCore tests, 130 GHOrchestratorCore tests, and 58 focused macOS integration tests passed. Tuist generation, the signed Debug build, and strict signature verification passed.
  - The fixed 100-PR approval workload dropped from three HTTP reads to one on both quiet and changed polls compared with `1cbc61692ef3`. Decoded bytes fell from 69,010 to 13,097 on the quiet poll and from 69,003 to 13,090 on the changed poll. Fixture counters and local timings do not measure live GitHub quota or latency.
  - The broad macOS run passed 152 of 172 tests. Eight of the 20 failing native UI or rendering cases were replayed and also failed on the starting revision. The other 12 were outside the focused verification.
- notes: Mocked GitHub and notification delivery throughout the notification scenarios. A different checkout's running app prevented the standalone launch helper from being used safely.

### N09: Notification Click Dock Visibility
- status: `done`
- owner: `codex-main`
- depends_on: `N01`, `PLAN-menu-bar.md:T31`
- goal: opening a notification's GitHub URL must not leave an unwanted Dock icon behind.
- scope:
  - route notification responses through the existing AppController URL-opening path.
  - declare the app's default Launch Services agent behavior.
  - preserve visible Settings and the user's explicit Dock preference.
- verification:
  - 2026-10-07: the real UserNotifications delegate/AppKit regression failed on the original routing with `Timed out waiting for notification URL and restored Dock policy`; the URL assertion passed while the policy stayed regular.
  - 2026-10-07: all 17 focused AppController, notification monitor, and native Settings-window visibility tests passed after the fix, including hidden Dock, visible Settings, and explicit visible-Dock preference scenarios. The existing unused-variable warning in PopoverPerformanceTests remains.
  - 2026-10-07: `tuist generate --no-open`, `./script/build_and_run.sh --verify`, and `git diff --check` passed. Generated and running bundles contain `LSUIElement=true`; the running binary hash matches the rebuilt app and Launch Services reports `ApplicationType=UIElement`.
- notes:
  - Reported by the user with workflow notifications on 2026-10-07; opening and closing Settings currently clears the unwanted icon.
  - Live Notification Center click acceptance remains pending: both native computer-use attempts timed out. Delegate/AppKit regression evidence does not substitute for that live check.
  - The installed 0.5.4 copy was restored after initial debug verification, then the fixed debug build was launched again at the user's request. The user accepted the fix and authorized commit, push, and release; publication is tracked in PLAN.md:T69.

### N08: Debug Notification Preview Panel
- status: `done`
- owner: `codex-main`
- depends_on: `N01`, `N03`, `N05`, `N07`
- goal: add a settings-hosted debug panel that can send synthetic local notifications for every supported trigger with custom input.
- scope:
  - add app and settings-model seams for synthetic notification preview delivery.
  - add a Debug-only notifications section in Settings with editable sample fields per trigger.
  - reuse the real app notification formatter and delivery path for previews.
  - add focused app/model tests for preview request routing and sample-event construction.
- deliverables:
  - debug notification preview state and actions
  - Debug-only notifications preview UI
  - focused app and settings tests
- verification:
  - 2026-04-17: `tuist generate --no-open` succeeded after wiring the Debug-only notification preview section and preview-delivery seam.
  - 2026-04-17: `xcodebuild test -quiet -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-debug-notification-previews -only-testing:GHOrchestratorTests/AppControllerTests -only-testing:GHOrchestratorTests/Settings/SettingsModelTests -only-testing:GHOrchestratorTests/Notifications/LocalNotificationContentFormatterTests` succeeded with the preview routing, preview validation, and notification-copy assertions.
  - 2026-04-17: `./script/build_and_run.sh --verify` succeeded after rebuilding and launching the app with the debug preview panel.
  - 2026-04-17: `tuist generate --no-open` succeeded again before the default-value follow-up test after regenerating the workspace to include current app sources.
  - 2026-04-17: `xcodebuild test -quiet -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-debug-notification-defaults -only-testing:GHOrchestratorTests/Settings/SettingsModelTests` succeeded after updating the preview defaults to `ipavlidakis/gh-orchestrator` and `ipavlidakis`.
  - 2026-04-17: `swift test --package-path Packages/GHOrchestratorCore` succeeded during staged-change verification.
  - 2026-04-17: `xcodebuild test -quiet -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-full-staged-check` succeeded after reconciling `LocalNotificationContentFormatter` with the workflow-job copy contract and the PR-created preview assertion.
  - 2026-04-17: `./script/build_and_run.sh --verify` succeeded again after the notification formatter fix.
  - 2026-04-17: exported the staged index to `/tmp/gh-orchestrator-staged-check.oEoVtx` with `git checkout-index` and reran `tuist generate --no-open`, `swift test --package-path Packages/GHOrchestratorCore`, `xcodebuild test -quiet -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-staged-index-check`, and `./script/build_and_run.sh --verify`; all passed against the staged snapshot.
- notes:
  - Preview delivery should stay out of Release builds and should not depend on live GitHub polling state.
  - The preview panel exposes one trigger picker with shared PR fields plus trigger-specific inputs, then sends the synthetic event through the real local notification formatter and delivery adapter.
  - 2026-04-17 follow-up: align the default preview repository and author values with `ipavlidakis/gh-orchestrator` and `ipavlidakis`.
  - 2026-04-17 follow-up: the full app test suite caught stale notification-copy expectations after the preview wiring landed; `LocalNotificationContentFormatter` now preserves the existing workflow-job copy contract while matching the new PR-created preview assertion.

### N01: Per-Repository Notification Triggers
- status: `done`
- owner: `codex-main`
- depends_on: `PLAN.md:T16`, `PLAN.md:T18`, `PLAN.md:T33`, `PLAN.md:T39`
- goal: notify users about selected PR and workflow events for configured repositories.
- scope:
  - add backward-compatible persisted per-repository notification settings.
  - add pure core event-baseline and diff evaluation for review approval, changes requested, new unresolved review comments, and PR-attached workflow-run completion.
  - add app-owned local macOS notification permission, delivery, click routing, and polling monitor.
  - add Settings controls for notification permission, per-repository enablement, trigger toggles, and workflow-name filters.
  - evaluate all open PRs in enabled repositories independent of dashboard filters.
- deliverables:
  - core notification settings and evaluator types
  - app notification monitor and UserNotifications delivery adapter
  - Settings notifications pane
  - focused core and app tests
- verification:
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded after adding notification settings normalization, backward-compatible settings decoding coverage, and pure event-diffing tests.
  - 2026-04-15: `tuist generate --no-open` succeeded after adding the app notification monitor, delivery adapter, and Settings pane.
  - 2026-04-15: `xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-notifications` succeeded with core settings/evaluator tests plus app Settings model, monitor, and notification click-routing coverage.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after rebuilding and launching the app with the notification feature wired in.
- notes:
  - First successful notification poll establishes baseline and does not notify existing data.
  - v1 workflow completion scope is PR-attached GitHub Actions workflow runs surfaced through PR check rollups.
  - Manual inspection of the real macOS notification permission prompt was not exercised in this session; permission state, event delivery gating, and click URL routing are covered with injected app tests.

### N02: Workflow Filter Picker
- status: `done`
- owner: `codex-main`
- depends_on: `N01`
- goal: replace free-form workflow-name filter entry with repository workflow lists fetched from GitHub.
- scope:
  - add a core REST service for listing GitHub Actions workflows in an observed repository.
  - expose workflow names to the Settings model through an injected app seam.
  - render workflow filters as selectable rows per repository instead of a text field.
  - retain empty selection as “all workflows” and keep selected names persisted in existing notification settings.
- deliverables:
  - workflow-listing core service and tests
  - Settings model load/select behavior
  - Settings notifications pane checklist UI
- verification:
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded after adding the Actions workflow list service, fixture, and error formatting coverage.
  - 2026-04-15: `tuist generate --no-open` succeeded after wiring the Settings workflow picker UI.
  - 2026-04-15: `xcodebuild test -quiet -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-workflow-picker` succeeded after adding Settings model workflow loading and selection tests.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after rebuilding and launching the app with workflow picker support.
- notes:
  - GitHub workflow names come from the repository Actions workflow list endpoint, not from the current PR check rollup.
  - Empty workflow selection still means all PR-attached workflow completions match.

### N03: Workflow Job Completion Notifications
- status: `done`
- owner: `codex-main`
- depends_on: `N01`, `N02`
- goal: notify users when jobs inside PR-attached GitHub Actions workflow runs complete.
- scope:
  - add a separate repository notification trigger for workflow job completion.
  - extend notification baselines to track Actions job status and conclusion by workflow run.
  - emit job completion events when a job transitions to completed or first appears completed on an already observed PR.
  - reuse repository workflow-name filters to scope job completion notifications to selected workflows.
  - update Settings trigger labels and notification delivery copy.
- deliverables:
  - core trigger/event/baseline support for job completions
  - Settings trigger row for workflow job completion
  - focused evaluator tests
- verification:
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded after adding the `workflowJobCompleted` trigger, job baseline state, job event payload fields, and focused evaluator coverage.
  - 2026-04-15: `tuist generate --no-open` succeeded after updating Settings trigger labels and notification delivery copy.
  - 2026-04-15: `xcodebuild test -quiet -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-job-notifications` succeeded after the new trigger case was wired through app switches.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after rebuilding and launching the app with workflow job notification support.
- notes:
  - This does not add separate job-name filters; job notifications are scoped by the selected workflow names.

### N04: Workflow Job Filter Picker
- status: `done`
- owner: `codex-main`
- depends_on: `N03`
- goal: let users choose specific job names inside each workflow for job-completion notifications.
- scope:
  - add persisted per-workflow job-name filters under repository notification settings.
  - add a core service that derives selectable job names from recent workflow runs.
  - update notification evaluation to apply job-name filters for workflow job completion events.
  - add Settings UI for selecting all jobs or specific jobs per workflow.
- deliverables:
  - workflow-job listing core service and tests
  - per-workflow job filter persistence and evaluator filtering
  - Settings job filter picker
- verification:
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded after adding workflow-run/job REST fixtures, job-list service tests, settings normalization coverage, and evaluator job-filter coverage.
  - 2026-04-15: `tuist generate --no-open` succeeded after wiring the Settings job filter picker.
  - 2026-04-15: `xcodebuild test -quiet -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-job-filter-picker` succeeded after adding Settings model job-loading and selection coverage.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after rebuilding and launching the app with job filter picker support.
- notes:
  - GitHub does not expose static job definitions from a workflow metadata endpoint, so selectable job names are derived from recent runs of each workflow.
  - Empty job selection means all jobs match for that workflow.

### N05: Pull Request Created Notifications
- status: `done`
- owner: `codex-main`
- depends_on: `N01`
- goal: notify users when a new open pull request appears after notification baseline establishment.
- scope:
  - add a separate repository notification trigger for PR creation.
  - emit PR-created events for newly observed PRs only after the first successful notification baseline.
  - keep first-load behavior quiet so existing open PRs do not notify.
  - update Settings trigger labels and notification delivery copy.
- deliverables:
  - core trigger/evaluator support for PR-created events
  - Settings trigger row for PR created
  - focused evaluator tests
- verification:
  - 2026-04-15: `swift test --package-path Packages/GHOrchestratorCore` succeeded after adding the `pullRequestCreated` trigger and evaluator coverage for newly observed PRs after baseline.
  - 2026-04-15: `tuist generate --no-open` succeeded after wiring Settings labels and notification delivery copy.
  - 2026-04-15: `xcodebuild test -quiet -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-pr-created` succeeded after the new trigger case was wired through app switches.
  - 2026-04-15: `./script/build_and_run.sh --verify` succeeded after rebuilding and launching the app with PR-created notification support.
- notes:
  - Detection is polling-based: “created” means a PR first appears in the monitored open-PR snapshot after baseline, not a webhook-backed GitHub creation event.

### N06: Workflow Job Notification Copy
- status: `done`
- owner: `codex-main`
- depends_on: `N03`
- goal: update workflow job completion notification copy to show the repository name first, then the job result with a success or failure icon.
- scope:
  - change app-owned local notification formatting for workflow job completion events.
  - keep notification routing and core event evaluation unchanged.
  - add focused app coverage for the formatted title and body.
- deliverables:
  - workflow job notification title/body formatting update
  - focused notification delivery formatting test
- verification:
  - 2026-04-15: `tuist generate --no-open` succeeded after adding focused notification formatting coverage.
  - 2026-04-15: `xcodebuild test -quiet -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-notification-copy -only-testing:GHOrchestratorTests/LocalNotificationContentFormatterTests` succeeded after updating workflow job notification copy.
- notes:
  - Requested format is title `Repo name`, body `✅/❌ {job name} succeed/fail`.

### N07: Workflow Job Notification PR Title Copy
- status: `done`
- owner: `codex-main`
- depends_on: `N06`
- goal: include the pull request title in the workflow job completion notification description.
- scope:
  - update app-owned local notification body formatting for workflow job completion events to append the PR title.
  - keep notification title, routing, and core event evaluation unchanged.
  - add focused app coverage for success and failure notification copy with the PR title present.
- deliverables:
  - workflow job notification body copy that includes the PR title
  - focused notification formatting tests
- verification:
  - 2026-04-17: `tuist generate --no-open` succeeded after updating workflow job notification body copy.
  - 2026-04-17: `xcodebuild test -quiet -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/GHOrchestrator-DerivedData-notification-pr-title -only-testing:GHOrchestratorTests/LocalNotificationContentFormatterTests` succeeded with the PR-title formatter assertions.
  - 2026-04-17: `./script/build_and_run.sh --verify` succeeded after rebuilding and launching the app with the updated notification body.
- notes:
  - Requested format keeps title `Repo name` and updates the body to `✅/❌ {job name} succeed/fail - {PR title}`.
