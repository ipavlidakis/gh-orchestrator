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
  - The runners of #368 passed the crate tests on Linux and Windows and ran the Windows capture script.
  - Not run: VoiceOver.
- follow-on for P1b:
  - On Linux and Windows `native_view` returns `None`. The field that GPUI draws must prove that the picker's Up, Down, Return, Command-Return and Escape arrive through GPUI key dispatch.
  - The architecture check fails when a crate outside the platform folders is gated to macOS and is not in `MACOS_ONLY`.
- follow-on for the app work (P4):
  - The first `-linux` or `-windows` crate must also be built and tested on its own OS in the portable workflow. The architecture check leaves platform crates out of the portable list, so nothing enforces this.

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

### P3a: Monospace Family and GPUI Text Field
- status: `in_progress` (first part of P3a; menu, sidebar and icons are separate)
- owner: `ipavlidakis`
- depends_on: `P1a`
- goal: code is monospace on Linux and Windows, and a text field that GPUI draws implements `TextFieldPort` there. macOS keeps its AppKit field and its fonts.
- scope:
  - `family::monospace` in the design system. A Linux shell calls `family::choose` at startup.
  - `GpuiControls` and `bind_text_field_keys` in the design system.
  - The window proof holds the field and takes real input on X11 and Windows.
- gate: before an app uses the field, it needs correct grapheme and word boundaries. `text_field/boundaries.rs` steps by `char` and splits words at white space, so the caret can stand inside an emoji or a composed letter. A segmentation dependency needs the owner's approval. No app uses the field yet.
- follow-on:
  - Files changed uses the fixed SF Mono advance (`native_diff/columns.rs`). Measure the advance before that view ships on Linux or Windows.
  - The app must call `family::choose` at start. Only the window proof calls it.
  - A pending `set_value` shows only after the parent redraws.
  - Production key bindings, a real input method and a screen reader run are open.
  - The Octicons step adds the search icon of a search field on all systems.
  - Primary-selection paste (middle click) on Linux.
  - Caret blink. The caret is solid.
- verification:
  - On macOS: formatting, Clippy with all features, the architecture check and the workspace tests (246 passed, 1 ignored) pass.
  - `cargo check --all-targets` from macOS passes for the design system and the Pull Request UI on Linux and Windows.
  - In a test window the reviewer picker's Up, Down, Return, Ctrl-Return and Escape arrive through GPUI key dispatch while the field has the focus. The test focuses the field itself, because a test window draws no next frame.
  - An off-screen render on macOS showed the field, its focus ring, caret and selection, and equal widths for `i` and `W`.
  - [Runner results at `3ec4a94`](https://github.com/ipavlidakis/gh-orchestrator/actions/runs/52656119559): the window proof passed on X11, Wayland and Windows. X11 and Windows took the injected input and reported `1 threeone three`. The monospace faces were DejaVu Sans Mono and Consolas.
  - Not run: a real input method, a screen reader, injected input on Wayland.

### P3a: GPUI Menu
- status: `in_progress` (second part of P3a; local branch on top of the text field)
- owner: `ipavlidakis`
- depends_on: `P3a: Monospace Family and GPUI Text Field`
- goal: a menu that GPUI draws implements `MenuPort` for Linux and Windows. macOS keeps its AppKit menu.
- decisions:
  - `MenuPort::show_menu` and the viewer's `ShowMenu` take `&mut Window` and `&mut App`, because a drawn menu changes both.
  - A window draws its menu with `menu_layer`. `focus::root` and the viewer window include it.
  - `gh_presentation::menu::Menu` has no submenus and no icons, and no current caller sets a shortcut. The menu shows shortcut hints with Ctrl for the Command key.
  - A menu cannot extend past its window. It moves inside and scrolls. In the small tray window a long menu (repository filter, Sort) covers much of the popover and scrolls, where the macOS menu extends past it.
- scope:
  - `GpuiMenus`, `bind_menu_keys` and `menu_layer` in the design system.
  - The window proof opens a context menu and a control menu, and X11 and Windows drive both with real input.
- gaps:
  - GPUI has no disabled state for accessibility. A disabled item adds "unavailable" to its label.
  - A checked item is a checked menu item. The model cannot tell that an unchecked item can be checked.
  - While a menu is open, keys with Ctrl, Alt or the platform key do nothing, except Alt-F4.
- gate (P3c): a Linux or Windows composition must bind the menu keys last and test the menu with the production bindings. A binding for the whole window that comes later takes the key: Escape then goes to the app and the menu stays open.
- verification:
  - On macOS: formatting, Clippy with all features, the architecture check and the workspace tests (255 passed, 1 ignored) pass.
  - `cargo check --all-targets` from macOS passes for the design system and the feature UI crates on Linux and Windows.
  - Tests cover the keyboard, type-ahead, focus return, one completion for each dismissal, and a long menu at a corner.
  - An off-screen render on macOS showed both menus inside the window.
  - macOS render fixture, with the menu replaced by a 3 s event-tracking loop that redraws GPUI: six choose and dismiss rounds through `ShowMenu` and `MenuPort` without a borrow panic.
  - Not run: the window proof and its injected input on Linux and Windows, a screen reader.
- before the next macOS release:
  - A person opens one real macOS menu, chooses an item and dismisses it once. The check above did not use real mouse or keyboard tracking.
