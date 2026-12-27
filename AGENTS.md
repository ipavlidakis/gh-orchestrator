# GH Orchestrator Repo Contract

## Purpose
- This repo builds `GHOrchestrator`, a Tuist-managed macOS 15+ menu-bar app.
- Use Swift and Rust, Tuist, SwiftPM, Cargo, Apple frameworks, and direct GitHub HTTP APIs. Keep platform integration thin and use the owning runtime for feature policy.
- The user-authorized @pierre/diffs renderer may be bundled locally with its required dependencies and build tooling. The [Rust frontend plan](PLAN-rust-frontend.md#toolkit-proof-and-dependency-exception) records the Rune-first proof and the owner's acceptance of pinned GPUI for feature implementation. The plan retains the integrated release and distribution requirements. Other third-party dependencies require owner approval.

## Architecture Boundaries

### Current Swift frontend and 0.7.0 runtime

- App target:
  - SwiftUI scenes, views, and observable UI state.
  - Settings UX and launch-time wiring.
  - Menu-bar presentation and user interaction.
  - Browser launch and release installation.
  - In the legacy reference graph only: the OAuth device flow, its Keychain session, and launch-time backend selection.
- `App/Sources/Backend`:
  - In-process backend composition and the typed app-facing XPC adapters.
  - The `gh auth token` reader, the in-memory credential store, private session provisioning, and the removal of the OAuth session that earlier versions saved. GitHub CLI is the only credential source. See the [credential boundary](PLAN-rust-frontend.md#github-cli-sign-in).
  - In-process dashboard refresh and repository notification scheduling for the launch-time rollback.
- `XPC/Service`:
  - Signing-gated bundled listener, typed GitHub feature dispatch, and the authenticated GitHub client.
  - Service-mode dashboard refresh, repository notification scheduling and baselines, scoped revisions, and diagnostics.
- `Packages/GitHubCore`:
  - OAuth device-code request and token polling helpers for the legacy reference graph.
  - GitHub GraphQL and REST transport, typed operations, domain models, fixtures, and tests.
- `Packages/GHOrchestratorCore`:
  - App models, aggregation, Keychain storage, and notification rules.
- Cross-boundary rules:
  - Do not read credentials or make GitHub HTTP calls directly from SwiftUI views.
  - Prefer value types, `Codable`, and explicit mappers over ad hoc dictionaries.
  - Keep failures visible and actionable, especially for a missing, signed-out or outdated GitHub CLI, unauthenticated sessions, and API or auth failures.

0.7.0 defaults to signed Rust XPC with selectable Swift in-process and Swift XPC routes at restart. Ordinary source builds default to in-process Swift. One selected runtime owns authenticated requests per launch. Public release reads use an independent anonymous partition. Keep `GitHubCore` independent of app targets, platform services, and sibling packages. Supply credentials, endpoints, transport, and time through its interface. See [the GitHub integration plan](PLAN-github-integration.md) and [the Rust backend release decision](PLAN-rust-backend.md#ship-rust-as-the-default-in-070).

### Next stable release

- Ship one Rust frontend and one signed Rust GitHub runtime on macOS 15+ for Apple Silicon and Intel. Rust owns UI composition, state, flows, settings policy and GitHub feature policy. The portable state and typed effects define the [Windows/Linux path](PLAN-rust-frontend.md#windows-and-linux-path).
- `Packages/PlatformComposition/PlatformCompositionCore` owns the root reducer and effects. `PlatformCompositionUI` in the same layer owns the GPUI shell, windows and keybindings. `Applications/macOS/GHOrchestrator` contains the Swift entry point and the Rust static-library adapter wiring.
- Require the production Rust capability through the typed signed v2 boundary. Retire both Swift authenticated runtimes, their selector paths and proof entry points from the shipping graph. The candidate ignores old selectors and preserves the saved override for signed 0.7.0 reinstall.
- Thin Swift/ObjC adapters may provide signing and XPC, private Keychain/session provisioning, bounded HTTP and C ABI transport, codecs, diagnostics transport, and macOS services such as windowing, WebKit hosting, browser launch, login registration, notifications and installation primitives. Keep credentials inside the trusted boundary, and keep public updater policy and its anonymous request context independent of the authenticated runtime. See [runtime and platform boundary](PLAN-rust-frontend.md#runtime-and-platform-boundary).

## GitHubCore style

- Expose GitHub operations directly on `GitHubClient`. Keep implementation services and caches inside the package.
- Use DocC comments on public types and operations. Explain caller obligations, returned values, and meaningful errors.
- Group source files by feature. Give each top-level definition a file named for the type or extension. Keep implementation details within their owning type when practical.
- Give each component one responsibility. Compose small concrete types before adding subclassing or another protocol.
- Prefer instance methods to static and free functions. Keep static Swift requirements and immutable constants where appropriate.

## UI Design
- `DESIGN.md` is the implementation contract for UI: tokens, shared components, popover and Settings layout, icon generation, and how to verify visuals. Read it before adding or changing any view, and keep it aligned with the design canvas and the code.
- For each UI PR, link necessary redacted, task-owned PNGs in AgentArtifacts for the lead, with the candidate SHA and fixture details. Match fixture, appearance and window size before and after where applicable. Report keyboard and VoiceOver results separately. See [UI verification](DESIGN.md#verifying-ui-changes).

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
- Do not commit live GitHub credentials to the repo. Use a fake `gh` and synthetic tokens in fixtures.
- Keep changes small and local. Prefer one focused task per agent over broad cross-cutting edits.
- Preserve unrelated work in the tree; do not revert or overwrite changes you did not make.
