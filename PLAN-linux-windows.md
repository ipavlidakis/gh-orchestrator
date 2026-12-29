# GH Orchestrator Linux and Windows Plan

## Purpose
- Track the Linux and Windows versions of GHOrchestrator.
- Follow the repo-wide rules in `PLAN.md` and `AGENTS.md`. The macOS app keeps shipping from the [Rust frontend](PLAN-rust-frontend.md) while this work proceeds.

## Decision Log
- 2026-12-30: The owner chose to support Linux and Windows.
- 2026-12-30: The Swift layer between the UI and the GitHub logic becomes a shared Rust host. macOS moves to that host after parity and gives up the separate XPC process.
- 2026-12-30: The first Linux and Windows version includes a tray and a properly rendered Conversation.
- 2026-12-30: The owner approved `ureq` with `rustls`, `windows`, `zbus`, `notify-rust` and Octicons as dependencies.
- 2026-12-30: Analytics is parked.
- 2026-12-30: Windows signing goes through SignPath Foundation, and "SignPath Foundation" as the publisher is accepted. If approval takes too long, the first Windows release ships unsigned. SignPath's [terms](https://signpath.org/terms) require the project to be already released in the form to be signed, so the first Windows release is unsigned and the application follows it.

## Task Board

### P0: Portable Crates and a GPUI Window on Real Machines
- status: `in_progress`
- owner: `ipavlidakis`
- depends_on: `none`
- goal: prove on hosted Linux and Windows machines that the portable crates build and pass their tests, and that a window drawn by the pinned GPUI with the shared design system opens and renders.
- scope:
  - [Portable crates workflow](.github/workflows/portable.yml): tests for the 20 crates that are not macOS-only, on `ubuntu-latest` and `windows-latest`, with the pinned toolchains and `--locked`.
  - [Window proof](Proofs/PortableWindow/README.md): build, open, capture and check the window on X11, Wayland and Windows, and upload each capture.
  - No behavior change in a shipping crate.
- verification:
  - At `fc9cb63`, `cargo check --locked` from macOS passed for all 20 crates on `x86_64-unknown-linux-gnu` and `x86_64-pc-windows-msvc`. `check` does not link or run.
  - `settings_feature_ui`, `notifications_feature_ui` and `updater_feature_ui` also passed for both targets with their macOS gates removed. The gates stay.
  - The window proof builds, passes Clippy and draws on macOS 27 arm64. The capture check accepts its capture and rejects blank images.
  - On macOS the root workspace tests (191 passed, 1 ignored), RustGitHubCore (328), RustBackendBridge (49), formatting, Clippy, the architecture check and `actionlint` passed.
  - Runner results: not run yet. Linking, tests, window creation, software rendering and capture on Linux and Windows are unproven until the workflow runs.
- notes:
  - Cross-checking `gpui_platform` from macOS stops in native build scripts (fontconfig, freetype, Wayland, `llvm-rc`), so the runners are the first check of its Linux and Windows backends.
  - A hosted Windows runner can start GPUI headless or lack a usable Direct3D device. Record that as a finding and do not skip the job.
