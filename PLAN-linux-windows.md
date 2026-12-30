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
- status: `done`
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
  - [Runner results at `90fcc8b`](https://github.com/ipavlidakis/gh-orchestrator/actions/runs/52640641327): `ubuntu-latest` and `windows-latest` each passed the 20 crates (189 tests, 1 ignored), RustGitHubCore (328) and RustBackendBridge (49).
  - The same run opened, rendered and captured the window on X11 and Wayland with software rendering, and on the Windows runner's desktop. The three captures were also inspected by eye.
  - Unproven: input (button and scrolling), real GPUs, display scaling, dark appearance and any real desktop session.
- notes:
  - Cross-checking `gpui_platform` from macOS stops in native build scripts (fontconfig, freetype, Wayland, `llvm-rc`), so only the runners check its Linux and Windows backends.
  - Windows `SystemTime` counts in 100 ns steps. One bridge codec test used a finer input and now uses a value that every OS can hold.
  - The Windows capture uses the window rectangle, which includes a thin strip of the runner's desktop around the window.
