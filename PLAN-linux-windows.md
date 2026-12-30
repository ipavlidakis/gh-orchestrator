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

### P3b: Conversation HTML Parser
- status: `done` (parser only)
- owner: `ipavlidakis`
- depends_on: `P0`
- goal: turn GitHub's `bodyHTML` into a typed tree that a GPUI view can draw, without a webview or a new dependency.
- scope:
  - [Parser](Packages/Features/PullRequestFeature/PullRequestFeatureCore/src/html.rs) in `pull_request_feature_core`. It is not wired into the app.
  - The view that draws the tree is not part of this entry.
- verification:
  - On macOS the root workspace tests (215 passed, 1 ignored), with 134 in `pull_request_feature_core`, formatting, Clippy and the architecture check passed before the rebase onto `a18479e`.
  - 585 public descriptions, comments, reviews and review comments from this repository, `rust-lang/rust` and `vercel/next.js` parsed with no reported loss. Their text and code blocks matched an independent extraction. The bodies are not stored in the repository.
  - Unproven: the text comparison ignores whitespace and does not check structure. Nothing is drawn. The bodies held no math, diagrams, footnotes or video, which only synthetic input covers.
- notes:
  - A view shows the raw Markdown when `unsupported` is not empty, and says that math and diagrams are on GitHub when `needs_github` is set.
  - A view gives `Block::Anchor` no height. A list item can then look empty.
  - A list nested deeper than the parser's limit can also report `li in li`.
  - A link with an empty `href` is plain text.
  - Open risk: GPUI must draw selectable rich text with inline links at acceptable quality. This decides whether the native view works.

### P1a: Portable Feature UI and Design-System Ports
- status: `done`
- owner: `ipavlidakis`
- depends_on: `P0`
- goal: the Settings, Notifications and Updater UI crates and the design-system ports compile and test on macOS, Linux and Windows. The macOS app looks and behaves as before.
- scope:
  - `TextFieldHandle::view` returns a GPUI element. A field that hosts an OS view also returns it from `native_view`.
  - No macOS gate on the three feature UI crates, and the portable workflow tests them.
  - The architecture checker treats `-macOS`, `-linux` and `-windows` crates and applications as platform crates, and fails when the workflow omits a portable workspace crate.
  - The Windows proof captures the visible window only.
- verification:
  - On macOS 27 arm64: formatting, Clippy with all features, the architecture check, `actionlint` and the root workspace tests (191 passed, 1 ignored) pass.
  - `cargo check --all-targets` from macOS passes for `gh_design_system` and the Settings, Notifications, Updater and Pull Request UI crates on Linux and Windows. `check` does not link or run.
  - Render fixture, light, before (`a18479e`) and after: Settings (General, GitHub, Notifications, Diagnostics) and the reviewer picker differ by at most 96 bytes a capture.
  - With the picker search field focused, posted Up, Down, Return, Command-Return and Escape events work. Space does not toggle, before or after. The same keys also work with the reservation removed, so this check cannot detect a missed reservation.
  - Not run: tests on Linux and Windows, the Windows capture script, VoiceOver.
- follow-on for P1b:
  - On Linux and Windows `native_view` returns `None`. The field that GPUI draws must prove that the picker's Up, Down, Return, Command-Return and Escape arrive through GPUI key dispatch.
  - The architecture check fails when a crate outside the platform folders is gated to macOS and is not in `MACOS_ONLY`.
- follow-on for the app work (P4):
  - The first `-linux` or `-windows` crate must also be built and tested on its own OS in the portable workflow. The architecture check leaves platform crates out of the portable list, so nothing enforces this.

### S9, S10 proof: A Tray Icon Opens the Window
- status: `done` (runner proof; no real desktop yet)
- owner: `ipavlidakis` (worker: tray proof)
- depends_on: `P0`
- goal: prove how a tray icon opens the dashboard window on Linux and Windows before the real feature.
- scope:
  - [Tray proof](Proofs/Tray/README.md), outside the app, with runner checks in the portable workflow.
- verification:
  - [Runner results at `d5936b6`](https://github.com/ipavlidakis/gh-orchestrator/actions/runs/52674316109): every job passed. A fake tray watcher and posted tray messages stand in for clicks.
  - X11 with Openbox, Sway with a normal window, and Windows: the window takes the focus, gets Escape and closes when another window takes the focus. The click that follows at once does not reopen it.
  - Sway with layer-shell: with an app window already open, the dashboard takes the focus and loses it at once. A click on the empty desktop does not close it.
  - Mutter has no layer-shell and gets the normal window. The headless run gives no focus result.
  - Windows: the icon registers, the window is in the work area above the taskbar, the icon returns after an Explorer restart, and a second launch shows the first.
  - Unproven: real clicks on an icon, KDE, GNOME with the tray extension, scale above 100 percent, more than one monitor, and other taskbar edges.
- findings for the feature:
  - Use a normal window on every Wayland desktop. Do not use layer-shell at the pinned GPUI.
  - The pinned GPUI cannot place a managed X11 window: it sends no position hint, so Openbox chooses the position. An override-redirect window can be placed, but gets no keyboard. Placement needs `x11rb` or a GPUI change.
  - GPUI cannot use the activation token that a tray host provides, so a real Wayland desktop can refuse to focus the window.
  - GPUI panics when a compositor has no seat, or sends key modifiers before a keymap.
  - Windows: enable GPUI's `windows-manifest` feature for PerMonitorV2. The P0 proof does not, so it is not DPI aware. GPUI applies the bounds of a hidden window only when GPUI shows it, so size the window before `ShowWindow`. The proof finds the window by title; the feature should use `raw-window-handle`.

### P2: Shared Rust Backend Host
- status: `in_progress`
- owner: `ipavlidakis` (worker, slice 1: session commands)
- depends_on: `P0`
- goal: replace the Swift layer between the UI and the Rust GitHub logic (HTTP, JSON messages, sessions, `gh` credentials) with one in-process Rust host. Linux and Windows use it first. macOS moves to it after parity.
- design:
  - [`gh_backend_host`](Packages/Cores/Backend-host) implements `gh_backend::Backend`. The caller thread keeps the completions. An engine thread owns the bridge and the session. `gh` and HTTP run on at most 16 short-lived threads.
  - The host calls the bridge through the safe [`host` module](XPC/RustBackendBridge/src/host.rs) of its `rlib`. The C ABI of the `staticlib` does not change.
  - Ports: `Transport` (`ureq` with `rustls`) and `Credentials` (GitHub CLI).
- slice 1 scope: install, account check, `status` and `connectGitHubCLI`. No app uses the host yet.
- slice 1 verification:
  - On macOS arm64: 17 host tests, the bridge's 49 tests on 1.91.1, Clippy, formatting and the architecture check passed. The staticlib exports the same `gh_` symbols.
  - [Golden replies](Packages/Cores/Backend-host/tests/fixtures/README.md) from the signed loopback app equal the host's replies.
  - [Runner results at `227a8b1`](https://github.com/ipavlidakis/gh-orchestrator/actions/runs/52650272304): `ubuntu-latest` and `windows-latest` passed the portable workflow, with the host tests.
- follow-on notes:
  - The bridge asks its host for date, URL and collation conversions. The facade fails each one (`ponytail:` in `host.rs`). Dashboard or Settings needs a Rust conversion trait first. Collation can need a new dependency, so ask the owner.
  - TLS trusts the `webpki-roots` set, not the system store. A network with a private certificate authority needs `ureq`'s `platform-verifier`, a new dependency.
  - `ureq` 3.6 uses `aws-lc-rs` for `rustls`. On Windows it assembles with NASM, and silently uses prebuilt objects when NASM is missing. The runner has NASM 2.16.01, so the workflow reports which one it found.
  - `gh` install locations on Linux and Windows are not yet checked on a real desktop.
  - A rejected token in a later read must make `status` read `gh` again. The first read command adds this.
  - The C entry points and the facade each hold the body bound, the attempt counter and `wake_ms`. Share them later.
  - A request that is blocked in `ureq` keeps its thread and token until the transport timeout (12 s), also after cancel and shutdown.
- required later:
  - Before the first scoped command: each submit carries the scope id and a session epoch, and the engine rejects a mismatch.
  - Before release (P5a) and macOS adoption: the system trust store and proxy support. The trust store needs a new dependency, so it is an owner decision.
  - Before release: a production build cannot use `Endpoint::Loopback` with `GitHubCli` credentials.
- golden gaps:
  - No golden reply for `cancelled`, `staleGeneration`, `capacityExceeded`, `unavailable`, `invalidMessage`, a `status` on a scope other than the root, a `status` with a stale authority, or two `status` calls that race at launch.
  - Not verified against the Swift host: that it ends the session when a `gh` read fails during a reconnect.
- Swift to rewrite for later slices (lines at `a18479e`, to split the assignments):

| Slice | Swift codecs in `XPC/Service` | Lines | Also |
| --- | --- | ---: | --- |
| Dashboard | `Dashboard` (200), `DashboardDetails` (204), `Scheduler` (247) | 651 | Configure, feed, references, conversions |
| Settings and repositories | `Settings` (294) | 294 | Collation and day boundaries |
| Viewer reads | `ViewerFiles` (136), `ViewerConversation` (209) | 345 | Viewer binding, patch pages |
| Viewer writes | `ViewerWrite` (470) | 470 | Command receipts and confirmation |
| Actions | `Actions` (110), `ActionsLog` (102), `ActionsWrite` (217) | 429 | Log tickets and retries |

  Each slice also needs its part of `RustBackendRuntime.swift` (1350), `RustFrontendBackendScope.swift` (187) and the wire types in `XPC/Shared/BackendProtocol`.
