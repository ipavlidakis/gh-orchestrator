# GH Orchestrator Repo Contract

## Purpose
- This repo builds `GHOrchestrator`, a Tuist-managed macOS 15+ menu-bar app.
- Use Swift and Rust, Tuist, SwiftPM, Cargo, Apple frameworks, and direct GitHub HTTP APIs. Keep platform integration thin and use the owning runtime for feature policy.
- The owner approved `rune-highlights`, at the revision that `Cargo.toml` pins, with its helper crates `procwatch` and `rune-unicode`, for the syntax colours of Files changed. The [Rust frontend plan](PLAN-rust-frontend.md#toolkit-proof-and-dependency-exception) records the Rune-first proof and the owner's acceptance of pinned GPUI for feature implementation. The plan retains the integrated release and distribution requirements. The owner approved `unicode-segmentation` for the caret and words of the drawn text field. Other third-party dependencies require owner approval.

## Architecture Boundaries

### Shipping Rust application

- [ARCHITECTURE.md](ARCHITECTURE.md) defines the active five-layer workspace and the signed runtime boundary.
- The Application in `Applications/macOS/GHOrchestrator` is a thin Swift entry and Rust static library adapter. `PlatformCompositionCore` owns the root reducer and effects. `PlatformCompositionUI` owns the GPUI shell, windows and keybindings.
- Put feature state and policy in `FeatureCore`, GPUI views in `FeatureUI`, and native integrations in the owning `-macOS`, `-linux` or `-windows` adapter. Use the existing ports for menus, fields, credentials and platform services.
- The bundled, signed Rust runtime uses the typed XPC v2 boundary. `XPC/RustBackendBridge` owns runtime dispatch, scheduling and replay. `Packages/RustGitHubCore` owns typed GitHub requests and response mapping. Inject credentials, transport, endpoints and time when testing.
- GitHub CLI is the only credential source. Keep access tokens inside the private session in memory. Keep the public updater policy and its anonymous request context independent of the authenticated runtime.
- Swift and Objective-C adapters provide signing checks, XPC, private session provisioning, bounded HTTP, codecs and host services such as AppKit, WebKit, notifications and installation. Read `Project.swift` for current source membership.

### Swift reference graph

The earlier SwiftUI app and Swift authenticated runtimes are selected explicitly for reference and parity work. The bundled web diff was removed, so Files changed in the Swift app shows an error. `Packages/GitHubCore` and `Packages/GHOrchestratorCore` support those lanes. Keep GitHubCore standalone and use DocC on its public operations. Shared Swift platform services in the production graph follow the active [runtime boundary](PLAN-rust-frontend.md#runtime-and-platform-boundary).

## UI Design
- `DESIGN.md` is the implementation contract for UI: tokens, shared components, popover and Settings layout, icon generation, and how to verify visuals. Read it before adding or changing any view, and keep it aligned with the design canvas and the code. [UI_PATTERNS.md](UI_PATTERNS.md) maps controls to implementation and captured screens.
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
- Use the [macOS checks](skills/test/references/macos-checks.md) for locked Rust tests, formatting, Clippy, the architecture check and the relevant native build or signed fixture. Generate the workspace after manifest or source membership changes. Use SwiftPM or Xcode tests for touched Swift adapters and the reference graph.
- Use the ownership-safe build and launch lane for the app. Reuse checkout-specific DerivedData and SwiftPM folders by toolchain and platform, and use a unique result bundle for each Xcode run.
- Treat verification as part of the task, not an optional cleanup step.

## Repo Rules
- Keep `AGENTS.md` aligned with `PLAN.md`, any active `PLAN-*.md` files, and the repo’s actual layout.
- Do not touch `PLAN.md`, any `PLAN-*.md`, or source/build/config files when you are only updating the collaboration contract.
- Do not commit live GitHub credentials to the repo. Use a fake `gh` and synthetic tokens in fixtures.
- Keep changes small and local. Prefer one focused task per agent over broad cross-cutting edits.
- Preserve unrelated work in the tree; do not revert or overwrite changes you did not make.
