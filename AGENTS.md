# GH Orchestrator Repo Contract

## Purpose
- This repo builds `GHOrchestrator`, a Tuist-managed macOS 15+ menu-bar app.
- Keep the app target thin. It owns UI, settings binding, lifecycle signals, browser launch, native notifications, and session persistence policy. Local Swift packages handle GitHub requests and shared app logic.
- Use Swift, Tuist, SwiftPM, Apple frameworks, and direct GitHub HTTP APIs. The user-authorized @pierre/diffs renderer may be bundled locally with its required dependencies and build tooling; do not add other third-party dependencies.

## Architecture Boundaries
- App target:
  - SwiftUI scenes, views, and observable UI state.
  - Settings UX and launch-time wiring.
  - Menu-bar presentation and user interaction.
  - Browser login launch, device-code presentation, and release installation.
  - OAuth configuration, launch-time backend selection, and the legacy Keychain session for both backends.
- `App/Sources/Backend`:
  - In-process backend composition and the typed app-facing XPC adapters.
  - OAuth device-flow lifecycle, private session provisioning, and the adapter for the persisted Keychain session.
  - In-process dashboard refresh and repository notification scheduling for the launch-time rollback.
- `XPC/Service`:
  - Signing-gated bundled listener, typed GitHub feature dispatch, and the authenticated GitHub client.
  - Service-mode dashboard refresh, repository notification scheduling and baselines, scoped revisions, and diagnostics.
- `Packages/GitHubCore`:
  - OAuth device-code request and token polling helpers.
  - GitHub GraphQL and REST transport, typed operations, domain models, fixtures, and tests.
- `Packages/GHOrchestratorCore`:
  - App models, aggregation, Keychain storage, and notification rules.
- Cross-boundary rules:
  - Do not perform OAuth token exchange or GitHub HTTP calls directly from SwiftUI views.
  - Prefer value types, `Codable`, and explicit mappers over ad hoc dictionaries.
  - Keep failures visible and actionable, especially for missing OAuth configuration, unauthenticated sessions, and API or auth failures.

One `GitHubClient` owns authenticated feature requests for the selected backend per launch. Public release reads use an independent anonymous partition. Keep `GitHubCore` independent of app targets, platform services, and sibling packages. Supply credentials, endpoints, transport, and time through its interface. See [the GitHub integration plan](PLAN-github-integration.md).

## GitHubCore style

- Expose GitHub operations directly on `GitHubClient`. Keep implementation services and caches inside the package.
- Use DocC comments on public types and operations. Explain caller obligations, returned values, and meaningful errors.
- Group source files by feature. Give each top-level definition a file named for the type or extension. Keep implementation details within their owning type when practical.
- Give each component one responsibility. Compose small concrete types before adding subclassing or another protocol.
- Prefer instance methods to static and free functions. Keep static Swift requirements and immutable constants where appropriate.

## UI Design
- `DESIGN.md` is the implementation contract for UI: tokens, shared components, popover and Settings layout, icon generation, and how to verify visuals. Read it before adding or changing any view, and keep it aligned with the design canvas and the code.

## Project skills

- Use the matching [project skill](skills/README.md) for development, testing, review, release, or profiling. Read its linked guidance as needed.
- Use the team and role skills when the user requests coordinated agent work. Follow the active host's delegation rules.
- Edit skill sources in `skills/`. Tracked links in `.agents/skills/` and `.claude/skills/` expose the same files to both agents.

## Task Workflow
- `PLAN.md` is the shared program plan and registry for repo-wide history, cross-feature decisions, and active feature-plan pointers.
- Feature-specific work may live in dedicated `PLAN-*.md` files.
- Claim exactly one task at a time in the relevant plan file by setting its `owner` and moving `status` to `in_progress`.
- If you need to change product decisions, update the `Decision Log` in the relevant plan file first; if the change is cross-feature or repo-wide, reflect it in `PLAN.md` as well.
- When you finish a task, update the task entry in the same plan file before handing off:
  - set `status` to the finished state used by the plan,
  - add or update `verification`,
  - add any follow-on notes needed for the next agent.
- If you are blocked, mark the task accordingly and explain the blocker in that plan’s task notes instead of leaving partial work unexplained.

## Validation Expectations
- Follow the task-specific verification called out in the touched plan file.
- Baseline checks for this repo are:
  - `tuist generate`
  - `./script/build_and_run.sh --verify` once the app target exists
  - the relevant `swift test` / Xcode test commands for the touched package or target
- Treat verification as part of the task, not an optional cleanup step.

## Repo Rules
- Keep `AGENTS.md` aligned with `PLAN.md`, any active `PLAN-*.md` files, and the repo’s actual layout.
- Do not touch `PLAN.md`, any `PLAN-*.md`, or source/build/config files when you are only updating the collaboration contract.
- Do not commit live OAuth credentials to the repo; source builds should surface a not-configured state instead.
- Keep changes small and local. Prefer one focused task per agent over broad cross-cutting edits.
- Preserve unrelated work in the tree; do not revert or overwrite changes you did not make.
