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
- 2026-12-30: The owner approved `unicode-segmentation`, for the caret and word boundaries of the drawn text field.
- 2026-12-30: Windows signing goes through SignPath Foundation, and "SignPath Foundation" as the publisher is accepted. If approval takes too long, the first Windows release ships unsigned. SignPath's [terms](https://signpath.org/terms) require the project to be already released in the form to be signed, so the first Windows release is unsigned and the application follows it.
- 2026-12-30: A black window on Ubuntu 22.04 and Debian 12 without a GPU is a named limit, with no correction in the app. Cause: Mesa's software Vulkan driver (lavapipe 22.3.6 and 23.2.1) sends 24-bit pixels to the 32-bit X11 window, and the X server rejects each frame with `BadMatch`. Mesa 25.2.8 draws; the limit lies between them. `VK_ICD_FILENAMES=/nonexistent` makes the app draw with OpenGL. If a person reports it, the possible correction is to prefer OpenGL when the only Vulkan adapter is software. Neither system is named as supported until a person has seen the app draw on a real GPU there.
- 2026-12-30: The owner approved `embed-resource` as a build dependency of the Windows app, `icu_normalizer` as a direct dependency, and `accesskit` as a direct dependency. The Linux release also has a Debian package, `gh-orchestrator_<tag>_amd64.deb`, which installs no autostart entry.
- 2026-12-30: The owner approved `image` as a direct dependency of `gh_backend_host`, for the profile pictures that the drawn viewer shows. It decodes them and limits their size. It was already in the lock file.
- 2026-12-30: The owner approved `resvg` as a direct dependency of `gh_backend_host`, to draw the SVG badges of bodies without access to other files. It was already in the lock file.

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

### P3b: Conversation View Proof
- status: `done` (proof only)
- owner: `ipavlidakis`
- depends_on: `P3b: Conversation HTML Parser`
- goal: show that GPUI can draw the parsed tree with selectable rich text and inline links, without a webview.
- scope:
  - [Native view](Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/view/conversation_native.rs) in `pull_request_feature_ui`, without OS gates. The render fixture shows it (`proof-open`). The shipping Conversation does not use it.
- verification:
  - Result: yes, with limits. On macOS 27, posted mouse and key events in the render fixture selected across blocks, selected a word, copied, and opened a link. A drag from a link did not open it. An accessibility press on a link opened it.
  - Release build, draw of a scrolled frame without GPU presentation: 100 comments, median 0.7 ms; one comment of 4,096 short blocks, median 0.7 ms; one paragraph of about 65,000 characters, median 4 ms.
  - A content update keeps the selection, the Tab position and open `details` of unchanged comments. Tests cover a refresh, an inserted comment and a shorter body during a selection.
  - The workspace tests, formatting, Clippy, the architecture check and `cargo check` of the crate for Linux and Windows passed.
  - Unproven: Linux and Windows windows, a person at the mouse or with VoiceOver, drag autoscroll in a real window, the Linux primary selection and input methods.
- notes:
  - Accepted limit, right-to-left: text draws and copies correctly. The pinned GPUI draws no highlight for part of a right-to-left run, and the ends of such a selection are approximate.
  - Not possible with the pinned `TextRun`: a baseline shift and a smaller inline code font. The view shows `x^2` and `x_2` for superscript and subscript.
  - macOS keeps the webview until a person has tested the native view with VoiceOver. Text runs for reading by character and word are possible with GPUI synthetic children and are not implemented.
  - Not done: images, row actions, reading by character or word for assistive technology, and keyboard text selection.
  - macOS assistive technology gets no table rows or column headers, and no list item role.
  - Link and note alert colours are the brand accent, and other colours follow the design tokens, where the page uses its own.
- images, an optional later feature that needs the owner's approval:
  - The app loads no body images today, so the placeholder matches it.
  - GitHub's `bodyHTML` holds signed image URLs, which by third-party reports work for a few minutes without a token. A later client fetches them over HTTPS from an allowlist of GitHub's image hosts, never sends an `Authorization` header, limits bytes and pixels, skips SVG and re-reads the body when a URL expires.
- gates before this view ships:
  - A person tests it with a screen reader: VoiceOver on macOS, and also one on Linux and on Windows.
  - The shared link opener for Linux and Windows refuses a URL with user-info. The view checks only the scheme.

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
  - The architecture check fails when a crate outside the platform folders is gated to macOS.
- P1b slice S1 (shell port), ready for review:
  - `platform_composition_ui` compiles on Linux and Windows. It reaches the window system through `ShellHost`; `shell_macos` is the macOS host. The pull request window, notifications and the updater stay macOS-only, with stand-ins in `src/absent/`.
  - Verification: `cargo check` and Clippy for both targets, workspace tests (255 passed, 1 ignored), workspace Clippy, the architecture check and the render-fixture build pass. Render fixture, light, before and after: the dashboard and Settings (General, GitHub, Notifications, Diagnostics) frames are byte-identical.
  - Follow-on: without a native sidebar, Settings on Linux and Windows cannot change panes. The `render-fixture` feature builds on macOS only.
  - Reviewed and approved. Follow-ons from the review:
    - S7 or S9: a `ShellHost` method that edits the dashboard `WindowOptions`, and a flag for a system that keeps a hidden dashboard window (default true). When it is false, the composition removes the window on hide and opens a new one on show. Linux needs both.
    - S8 gate: hide the Notifications pane, or make it say that notifications are not available on this system. The stand-in does nothing and says nothing.
    - S7: the application passes its real version. The updater stand-in shows 0.1.0.
    - Each file in `src/absent/` gets one line that says what the user gets instead.
- P1b slice S4 (shared rules), ready for review:
  - `gh_platform::WebUrl` is the only input of `Platform::open_url`: `http` or `https`, a host, no user information. macOS gets the text unchanged and keeps its own check. Linux and Windows get only RFC 3986 characters and a plain ASCII or IPv6 host, so that an address cannot add browser switches. An address with a non-ASCII host opens on macOS only; its punycode form opens everywhere. `mailto` is refused, as before.
  - `keys::bind` is the one place for the keys of the app, with Command on macOS and Control elsewhere and the menu keys last. The fields that GPUI draws get their keys only outside macOS.
  - The app chooses the Linux monospace face at start.
- follow-on for the app work (P4):
  - The first `-linux` or `-windows` crate must also be built and tested on its own OS in the portable workflow. The architecture check leaves platform crates out of the portable list, so nothing enforces this.

### S9, S10 proof: A Tray Icon Opens the Window
- status: `done` (runner proof; no real desktop yet)
- owner: `ipavlidakis` (worker: tray proof)
- depends_on: `P0`
- goal: prove how a tray icon opens the dashboard window on Linux and Windows before the real feature.
- scope:
  - Tray proof, outside the app, with runner checks in the portable workflow. Removed after the app had both trays.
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
  - Windows: `gpui_platform` turns on GPUI's `windows-manifest` feature for every Windows build, so the apps are PerMonitorV2 aware without a line of their own. GPUI applies the bounds of a hidden window only when GPUI shows it, so size the window before `ShowWindow`. The proof finds the window by title; the feature should use `raw-window-handle`.

### P4b: First App for Linux and Windows
- status: `in_progress`
- owner: `ipavlidakis` (worker, slice S7)
- depends_on: `P1b`, `P4a`, `P3a`
- goal: the dashboard runs on Linux and Windows as a normal window, on the in-process backend host.
- scope:
  - [`gh_desktop_app`](Applications/desktop): the normal-window shell and the host pump that both apps share. Thin binaries in [`Applications/linux`](Applications/linux/GHOrchestrator) and [`Applications/windows`](Applications/windows/GHOrchestrator).
  - The window opens at 440 by 620 and its content fills it (`ShellHost::fills_window`). It does not size itself to the content, because a system that tiles or maximizes keeps its own size.
  - Closing the window quits. Without a tray, nothing dismisses the dashboard (`ShellHost::can_dismiss_dashboard`).
  - The `loopback-fixture` feature selects a loopback GitHub and a fake `gh`. It does not compile in a release build, and it sends only the fixture token.
- gaps:
  - Windows: [`build.rs`](Applications/windows/GHOrchestrator/build.rs) gives the program file its icon and version.
  - On Windows the app check replaces the opener, so `ShellExecuteW` does not run there.
  - Settings cannot change panes (S8). No tray (P3c).
  - The tray slice must open a new dashboard window when the stored handle is dead.
  - Before a release, a person signs in with a real `gh` in a production build on each system.
  - No check shows the Windows start-failure message, because it waits for a person.
  - No title bar on a Wayland desktop without server decorations, such as GNOME: no close button and no way to move the window. S7b draws one. It is a gate before any Linux release.

### P4c: Title Bar Where the System Draws None
- status: `in_progress`
- owner: `ipavlidakis` (worker, slice S7b)
- depends_on: `P4b`
- goal: every window has a title, a close button and a way to move it on GNOME. It is a gate before any Linux release.
- scope: [`title_bar.rs`](Applications/desktop/src/title_bar.rs), behind `platform::frame`, which each root view calls. Title, drag, Minimize and Close, Ctrl+W, a double-click to maximize and resize edges only for a window that can. [`capture_mutter.sh`](Applications/desktop/check/capture_mutter.sh) proves it on a headless Mutter, in light and dark.
- gaps:
  - The bar takes its height from the content of the window.
  - The check drives the dashboard only. Settings cannot open there before S8.

### S9, S10: Tray
- status: `in_progress`
- owner: `ipavlidakis` (worker: tray)
- depends_on: `P4b`
- goal: a tray icon opens the dashboard on Linux and Windows.
- decisions:
  - A normal window on every Wayland desktop, no layer-shell. On X11 the window manager chooses the place.
  - Autostart on Linux passes `--background`: the app waits for a tray host and opens no window. A second launch always opens the dashboard. Without the flag and without a host, the window opens at once.
  - If the host goes away while the window is hidden, nothing opens.
  - The bus name is `com.ipavlidakis.GHOrchestrator`.
- slice 1 scope: the shell holds the tray state ([`tray.rs`](Applications/desktop/src/tray.rs)). With a tray, close puts the dashboard away and Escape works. A click on a dead window handle opens a new window. No tray code, so the apps behave as before.
- slice 1 notes:
  - The shell tests need the composition without its Swift half, so they build on Linux and Windows only.
  - Windows cannot hide the window yet: slice 5 adds it.
  - The apps still run GPUI with `QuitMode::LastWindowClosed`. The slice that adds a tray sets `Explicit`.
- slice 2 scope: one app for each session. Linux owns the bus name and serves `Show`. Windows holds a named mutex and posts a message to a hidden window, which later also owns the icon. The app checks start a second launch on both systems, and one launch on Linux without a session bus.
- slice 3 scope: the StatusNotifierItem in [`Platform-linux`](Packages/Cores/Platform-linux/src/tray.rs). The app does not use it yet. Its icon pixels come from the app icon through [`generate.py`](Packages/Cores/Platform-linux/icons/generate.py). A test with a fake watcher runs on a private session bus.
- slice 4 scope: the dashboard on Linux with the tray. The app runs with `QuitMode::Explicit`, opens at start only without a panel and without `--background` (which the autostart entry now passes), and puts the dashboard away when it loses the focus. Checks: [`tray_linux.sh`](Applications/desktop/check/tray_linux.sh) on Openbox and Sway, and a record of Escape on Mutter.
- slice 4 notes:
  - No pull request viewer opens for users on Linux or Windows yet, so a composition test uses Settings as the other window. The fixture build opens one, and `tray_linux.sh` checks on X11 that it stays when the dashboard hides.
- slice 5 scope: the tray icon on Windows ([`tray.rs`](Packages/Cores/Platform-windows/src/tray.rs), `raw-window-handle` approved by the owner). One dashboard window opens hidden; the icon, a second launch and the composition show, place and hide it through messages to the hidden window of the instance. Autostart passes `--background`. [`capture_windows.ps1`](Applications/desktop/check/capture_windows.ps1) checks the cases of the Windows proof on the app. These passed, so the proof is gone. On Windows a start without `--background` also shows the dashboard, as Windows 11 puts a new icon in the overflow area.
  - for a person, without a runner result: a taskbar at another edge, an auto-hidden taskbar, the icon in the overflow area, two monitors with mixed scale, a double click on the icon, a screen reader.
- slice 6 scope: the Linux half of the tray proof and its runner job are removed. The Windows half went with slice 5. `tray_linux.sh` takes over its Linux cases: a panel that restarts or comes late, a watcher without a panel and, on X11 only, a click on the empty desktop and a window that was open before the dashboard. The position under the click and the override-redirect popup are not built.

### P2: Shared Rust Backend Host
- status: `in_progress`
- owner: `ipavlidakis` (worker, slice 1: session commands; slices 2a and 2b: dashboard read path)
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
- slice 2a scope: the session epoch on every scoped request, then `configure`, `synchronize`, `refresh`, cancel and the session end on a rejected token.
- slice 2a verification:
  - On macOS arm64: 29 host tests, the workspace tests and Clippy on 1.100.0, formatting and the architecture check passed. No runner has built it.
  - Dashboard golden replies from the signed loopback app equal the host's replies.
  - Verified in the Swift host: it ends the session when a `gh` read fails during a reconnect. The Rust host does the same.
- slice 2b scope: `dashboardChecks`, the `HostPlatform` conversion trait of the bridge facade and Foundation-equivalent date and URL conversions.
- slice 2b verification:
  - On macOS arm64, rebased on `d53c3b4`: 38 host tests, the workspace tests (253) and Clippy on 1.100.0, the bridge's 49 tests on 1.91.1, formatting and the architecture check passed. The host tests passed 120 serial and 240 parallel repeats. No runner has built it.
  - Check detail golden replies from the signed loopback app equal the host's replies.
- slice 2b gaps:
  - A URL with a host name outside ASCII is refused, because the host has no punycode. Foundation accepts it. The check is returned without its link.
  - `url_parts` reports no host for a URL with user info, an address, punycode or other characters than a plain name. Foundation reports one. The bridge then matches no external job.
  - Dates match `ISO8601DateFormatter` for seconds, day and hour ranges. The host is stricter than Foundation for inputs such as a lowercase `z`, text after `Z`, offsets without a colon or past 23:59, years before 1583, and fields of one digit. GitHub sends none of these.
  - The conversions are tested on a list of inputs, not on all inputs.
  - No golden reply for a cancelled check read, two concurrent reads, `changedSession` or `missingHead`. Host tests cover the first two.
- slice 2a gaps:
  - `configure` with an enabled notification rule returns `unavailable`. NFC normalization is needed in three places:
    - the workflow and job filters in `configure` (`RustBackendSchedulerCodec.swift`);
    - the bridge's conversion of names from GitHub and of the viewer identity (`RustBackendSettingsCodec.swift`);
    - the settings name key (same file).
  - The smallest correct option is `icu_normalizer` as a direct dependency. `idna` already compiles it in. The owner must approve it.
  - Plan for the settings slice, in place of the Foundation name comparisons:
    - Repository order uses a small natural-order comparison in std, checked against a golden list from Foundation.
    - Job-name equality uses lowercase plus NFC with `icu_normalizer`, after the owner approves it.
    - Display names use the same key and then code-point order.
    - No `icu_collator`.
- slice 3 scope: the settings reads of the Rust UI (repositories, repository check, workflows, job names) on a repositories scope, and the name comparisons of the bridge facade.
- slice 3 verification:
  - The replies equal those of the signed Swift host. Repository order equals a list of 520 names that Foundation sorted.
  - On macOS arm64: the workspace tests and Clippy on 1.100.0, formatting and the architecture check passed. No runner has built it.
- slice 3 gaps:
  - Names compare as NFC with `icu_normalizer`, as in Swift. The workflow and job filters of `configure` are not converted: the host has no notifications yet.
  - A number of 20 or more digits in a repository name sorts by value here, but not in Foundation.
  - Display names sort by lowercase and code point, so an accented letter sorts after `z`, unlike Foundation.
  - Insights are not ported, because the Rust UI does not ask for them. So there is no day start or time zone, and no new dependency.
  - `synchronize` on a repositories scope returns `unavailable`. Swift returns an invalidation feed. The Rust UI does not send it.
- viewer reads scope: binding by address, `files`, `patchPage`, `summary`, `activity`, `threads`, `replies`, `checks`, `reviewRequests`, `projectItems` and the Actions details of a check from a viewer or a dashboard scope (a dashboard reference must be one that its listing shows). Primary and secondary rate limits have tests. The log of a job loads from those details; the storage download carries no token and cannot sign the user out. The request history holds the API request of a log only, because the download address is a storage secret. `rerunJob`, `rerunFailedJobs` and `confirmRetry` use the bridge's Actions writes; the POST is marked directly before its send. One user action sends at most one POST: tests cover a timeout, a lost connection, a rejected token, a cancel, an account change and a configuration change over the real HTTP transport. A cancel of a write waits for the bridge's answer, so a sent retry ends as uncertain. The same holds when the account changes, the token is rejected or the scope closes. Gate for the slice that adds the retry buttons: `confirmRetry` false means "not confirmed", also for a retry that GitHub did run after a lost answer, so its text must not invite a new retry. Gate for the viewer writes: `Viewing::writes()` is true for them, and each engine path of a `write` answers it, because `close` no longer retires a `write`.
- viewer writes slice 1 (comments): `addComment`, `reply`, `updateComment`, `deleteComment` and `confirmComment`. The UI has no buttons for them yet. All the viewer writes are in the host.
  - One user action sends at most one mutation. The POST is marked directly before its send. A sent write ends as success, as uncertain, or with what GitHub answered. It never ends as cancelled, signed out, stale or expired.
  - The answer of the mutation, as the shared core classifies it. Uncertain: 408, 5xx, no answer, an unreadable or too large answer, a GraphQL error below the mutation or with an unknown type, and any error or rate limit beside `data` that is not null (#397). Rejected: any other non-2xx status, and without data a rate limit or a named GraphQL error on the whole mutation. An edit looks at the comment once after an uncertain answer, and succeeds if GitHub holds the new text.
  - A 401 on the mutation answers with `httpStatus` 401 and ends the session. A 401 on a read before it ends the write as cancelled, with nothing sent.
  - The draft stays with the UI: it owns the attempt (text and command ID) and drops it only on success or a found confirmation. The host puts no comment text into a failure.
  - `host.rs` now answers the canonical name of ASCII text, which `deleteComment` and `confirmComment` need for node IDs.
  - Verification: `tests/viewer_writes.rs` has one table row per write over the real HTTP transport. Each row meets each answer class, a timeout, a lost connection, a cancel, an account change, a 401, a scope close and a configuration change. On macOS arm64: workspace tests, Clippy, formatting and the architecture check passed. No runner has built it.
- viewer writes slice 2 (reviews): `addLineComment`, `addFileComment`, `submitReview`, `confirmLineComment`, `confirmFileComment` and `confirmReview`. The rules of slice 1 apply. The UI has no buttons for them yet.
  - `confirmReview` takes the command ID of the write. A line or file confirmation finds nothing if this binding did not send that draft.
  - The file comment uses REST. Only a 201 answer with the same path and commit is success; another success status is uncertain.
  - Verification: three more rows in `tests/viewer_writes.rs`, a confirmation of each kind that finds the item after a 502, one rejected review with nothing sent, and a unit test of the review input. On macOS arm64: workspace tests, Clippy, formatting and the architecture check passed. No runner has built it.
- viewer writes slice 3 (page state): `setFileViewed`, `updateText`, `setDescriptionTask`, `setResolved` and `setReaction`. The rules of slice 1 apply. The UI has no buttons for them yet.
  - A refused Viewed change keeps GitHub's reason, its code, the stage and the request ID. No other write does.
  - A text or task that GitHub already holds is success with no mutation.
  - Verification: five more rows in `tests/viewer_writes.rs`, the stored values and a refused Viewed preflight. On macOS arm64: workspace tests, Clippy, formatting and the architecture check passed. No runner has built it.
- viewer writes slice 4 (lifecycle and merge): `updateLifecycle`, `merge` and the `lifecycleStatus` read. The rules of slice 1 apply. The UI has no buttons for them yet.
  - A merge carries the method, the head commit and the base branch that the user saw, and `bypassRules`. None has a default. A changed head or base is `refusedMerge` with no mutation.
  - After an answer that does not say what happened, the bridge reads once. The wanted state (for a merge, on the same head and base) is success. Anything else is uncertain.
  - A state that GitHub already has is success with no mutation. Gate for the merge buttons: after a success the text says "merged", never who merged or how.
  - Verification: two more rows in `tests/viewer_writes.rs`, and `tests/viewer_merge.rs` for head and base, bypass, the readback, the status read, and the exact mutation and reply of each method, merge action and lifecycle action. On macOS arm64: workspace tests, Clippy, formatting and the architecture check passed. No runner has built it.
- viewer writes slice 5 (metadata): `requestReviewers`, `updateReviewers`, `setAssignees`, `setLabels`, `setMilestone`, `addProjectItem`, `removeProjectItem` and `setProjectStatus`. The rules of slice 1 apply. The UI has no buttons for them yet.
  - A change carries the values that the user saw, where the operation has them. A changed baseline is `staleMetadata` with no mutation.
  - A value that GitHub already has is success with no mutation.
  - Verification: four more rows in `tests/viewer_writes.rs`, `tests/viewer_metadata.rs` for the exact mutation input and the reply types, and a unit test of the bridge input. On macOS arm64: workspace tests, Clippy, formatting and the architecture check passed. No runner has built it.
- viewer lookups: the reads `reviewers`, `labels`, `milestones`, `projects` and `teams` for the pickers, and `comment` and `fileViewed` for the check after an uncertain write. A repository that a user owns answers an empty page of teams and of owner projects. `fileViewed` needs the diff of that file first.
  - Verification: `tests/viewer_lookups.rs`. On macOS arm64: workspace tests, Clippy, formatting and the architecture check passed. No runner has built it.
  - Gate for the slice that adds the buttons: after an uncertain write, the UI runs `confirmComment` or reloads before it offers a new send. `alreadySubmitted` does not protect after a configuration change or a reconnect.
  - A refused delete answers `invalidResponse`, as on macOS.
- viewer reads verification: host tests with a scripted transport in GitHub mode. The UI types decode each reply. Not found, no access, secondary rate limit, offline, a rejected token and a new head between `files` and `patchPage` each have a test.
- viewer reads differences from the Swift host, read from its models and codecs. No golden reply confirms them:
  - Fields that no Swift model declares stay in the reply. The UI ignores them.
  - A null stays where Swift leaves the key out.
  - Swift refuses a reply that lacks a required field or holds a bad URL or an unknown enumeration value. The host passes it on, and the UI reports its own decode error or shows the value. Activity and check rows do require the fields that Swift requires.
  - `commits.nodes` of a summary is not set to an empty list. The UI does not read it.
  - A loopback endpoint cannot bind, so the loopback app cannot show a pull request from this host.
- for the wiring slice:
  - Gate before any link opens on Linux or Windows: `url()` accepts `javascript:`, `data:`, `file:` and scheme-less URLs, as Foundation does. One shared Rust rule (`http` or `https`, a host, no user info) must stand in front of every `open_url`.
  - The UI must not apply a reply of the old account to a new scope. Such a reply can arrive just after the host counts the session change.
  - A `status` with no session expires every open scope. The UI must open its scopes again after it.
  - The UI also synchronizes a diagnostics scope. The host returns `unavailable`.
  - No golden reply for the `unavailable` wire reply or for two `status` calls that race at launch. A host test covers the race.
  - At the pending-request limit, the host returns no request, as the Swift ABI does. `capacityExceeded` is not a wire reply there.
- follow-on notes:
  - The bridge asks its host for collation, day boundaries and name forms for Settings. The facade fails each one (`ponytail:` in `host.rs`). Collation can need a new dependency, so ask the owner.
  - TLS trusts the `webpki-roots` set, not the system store. A network with a private certificate authority needs `ureq`'s `platform-verifier`, a new dependency.
  - `ureq` 3.6 uses `aws-lc-rs` for `rustls`. On Windows it assembles with NASM, and silently uses prebuilt objects when NASM is missing. The runner has NASM 2.16.01, so the workflow reports which one it found.
  - `gh` install locations on Linux and Windows are not yet checked on a real desktop.
  - The C entry points and the facade each hold the body bound, the attempt counter and `wake_ms`. Share them later.
  - A request that is blocked in `ureq` keeps its thread and token until the transport timeout (12 s), also after cancel and shutdown.
- required later:
  - Before release (P5a) and macOS adoption: the system trust store and proxy support. The trust store needs a new dependency, so it is an owner decision.
  - Before release: a production build cannot use `Endpoint::Loopback` with `GitHubCli` credentials.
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
- gate: closed. `text_field/boundaries.rs` follows UAX #29 through `unicode-segmentation` (slice A1). No app uses the field for more than Settings yet.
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

### P4d: Text Editor of More Than One Line (slice A1)
- status: `in_progress`
- owner: `ipavlidakis` (worker)
- depends_on: `P3a`
- goal: the write controls have an editor for comments on Linux and Windows. It is the editor of `TextField`, with line breaks. A field of one line does not change.
- scope:
  - `TextField::area`: wrapped lines, vertical movement, Home and End per drawn row, selection and drag over lines, scroll to the caret, input method positions per row, Enter for a new line, Ctrl+Enter to submit, Tab and Shift+Tab to move the focus.
  - `GHO_EDITOR_PAGE` in the fixture build opens a page that the X11, Mutter and Windows checks drive. No screen uses the editor yet.
- follow-on:
  - Gate: a real input method by hand, and a screen reader.
  - The caret and words follow UAX #29 through `unicode-segmentation`. This closes the boundary gate of P3a.
  - Features have no port for this field yet. The write controls add one.
  - A line without a break is shaped whole. See the `ponytail:` comment in `area_element.rs`.
- verification:
  - [Runner results](https://github.com/ipavlidakis/gh-orchestrator/actions/runs/52724623587) at `00f91524`: the editor checks passed on X11, Mutter and Windows, light and dark. A paste of 256 KB with many lines took 96 ms on Linux and 42 ms on Windows.

### P4e: Comment and Reply in the Drawn Viewer (slice A2)
- status: `done`
- owner: `ipavlidakis` (worker)
- depends_on: `P4`, `P4d`
- goal: a person on Linux or Windows can add a comment to the pull request and reply to a review thread.
- scope:
  - "Add a comment…" in the row under the Conversation, and Reply on a thread in Comments. Both open one drawn sheet. The host switch `Writes::discuss` offers them.
  - Ctrl+Enter submits (Command+Return on a local macOS build). Escape and Cancel close the sheet and keep the draft. Closing the window or quitting with a draft asks first.
  - The macOS app does not change: it has its native sheet and no new entry.
- follow-on:
  - C1 adds Reply inside the Conversation: `state.writes.open(Target::Reply(id))` is enough.
  - A drawn viewer with a draft outlives a sign-out or an account change, with no scope and every change blocked.
  - Gate: a screen reader by hand.
- verification: #429 passed all CI checks on 61b0704e, with fixture captures on X11 and Windows in light and dark. No screen reader or input method run by hand.

### P4f: Answers in the Drawn Conversation (slice A2b)
- status: `in_progress`
- owner: `ipavlidakis` (worker)
- depends_on: `P4e`, C1 slots
- goal: a person on Linux or Windows answers a thread and reacts to a comment where they read it.
- scope:
  - Reply and Resolve or Unresolve at the end of a thread; reactions below a comment, with a picker of eight. GitHub's `viewerCan…` fields decide what is offered.
  - The host switch `Writes::react` offers reactions.
- follow-on (second PR): the "…" menu with "Copy link" and "Delete" after a question, reactions on the cards of Files changed, and a reaction no longer loses a read on its way. Reactions on the description remain: its read lacks `viewerCanReact` and `reactionGroups`.
- known limit: on Linux the heart, and some faces, draw as black text glyphs. GPUI takes no emoji face by name, so this is accepted for version 1.
- verification:
  - On macOS: workspace tests, Clippy, architecture check. A test names the controls with and without the rights.
  - Unproven: a Linux or Windows window.

### P4i: Review Sheet of the Drawn Viewer (slice A3a)
- status: `in_progress`
- owner: `ipavlidakis` (worker)
- depends_on: `P4e`
- goal: a person on Linux or Windows finishes a review from Files changed.
- scope:
  - "Review…" opens the drawn sheet: text, outcome, "Refresh revision" and "Use current revision", "Check on GitHub…", "Discard review" after a question. The words and rules are those of core `sheet.rs`.
  - The host switch `Writes::review` offers it. Comments on lines, and the list of pending comments, are slice A3b.
- verification:
  - On macOS: workspace tests, Clippy, architecture check. Tests: one submit for two keys, a changed head, failures, discard, own pull request.
  - Unproven: a Linux or Windows window, and a submit to the fixture server.

### P4j: Lifecycle Changes of the Drawn Viewer (milestone M1, part A)
- status: `in_progress`
- owner: `ipavlidakis` (worker)
- depends_on: `P4e`
- goal: a person on Linux or Windows marks a pull request ready or draft, closes, reopens, locks, unlocks, archives and unarchives it.
- scope:
  - The host switch `Writes::lifecycle` offers the changes. Core decides which ones are permitted and which ones ask first.
  - The questions of the drawn viewer (delete, discard review, discard draft, close, archive) share one card, `view/question.rs`. Return and Escape on it say no.
  - Merge and auto-merge are part B.
  - Follow-up: the question card sets its detail in the body size, and a change made outside Conversation keeps the tab's count until Conversation reads the timeline again. Captures of the card wait for a Portable run.
- verification:
  - On macOS: workspace tests, Clippy, architecture check. Tests: which changes ask, one send for two Returns, a question whose change went away, no change while one is uncertain.
  - Unproven until the Portable run: the close capture on Linux and Windows against the fixture server.

### P4k: Merge and Auto-merge of the Drawn Viewer (milestone M1, part B)
- status: `in_progress`
- owner: `ipavlidakis` (worker)
- depends_on: `P4j`, `P4i`
- goal: a person on Linux or Windows merges a pull request, or turns auto-merge on or off.
- scope:
  - The host switch `Writes::merge` offers what the Merge status section of macOS offers.
  - The confirmation is the sheet with the question card. Return and Escape on it say no, and the submit key does nothing.
  - The merge names the head commit that the question showed. A changed head holds it.
  - A merge without an answer is checked, and never sent again.
  - The empty radio circle of the design system takes the secondary text colour.
- verification:
  - On macOS: workspace tests, Clippy, architecture check. Tests: no key merges without going to the button, one merge for two Returns, a moved head, a check after a lost answer.
  - Unproven until the Portable run: the merge captures on Linux and Windows against the fixture server.

### P4l: Files Changed Polish of the Viewer and Icon Sizes
- status: `in_progress`
- owner: `ipavlidakis` (worker)
- depends_on: `P4k`
- goal: the four points that the owner raised after a preview.
- scope:
  - The wheel scrolls Files changed with the pointer over a file header.
  - Files changed opens at the first open file. A link wins, and a person who acted keeps the place.
  - Octicons draw in a square of 16. The SF Symbols of the Mac app take about the same visible size.
  - The sidebar toggle stays, unavailable, in the sections without a sidebar.
- verification:
  - On macOS: workspace tests, Clippy, architecture check. Tests for each rule of the start file, the wheel over a header, and the toggle.
  - Mac render fixture, 1x, light and dark: dashboard header and pull request toolbar before and after, with no focus or pointer change.
  - Linux x11 captures of da0534d9: icons clear, nothing clipped.
  - Unproven: a real wheel event and the start file in the running Mac fixture (its first file is open), the solid toolbar below macOS 26, 2x.

### P3a S5: Octicons Icon Source
- status: `done` (ready for review)
- owner: `ipavlidakis`
- goal: give Linux and Windows an `IconSource` for the SF Symbol names that the portable UI uses.
- scope: [`octicons`](Packages/SharedUI/DesignSystemUI/src/octicons.rs) draws [Octicons 19.44.0](Packages/SharedUI/DesignSystemUI/octicons/README.md) with GPUI's SVG renderer, without a new dependency. The window proof shows every icon. macOS keeps SF Symbols.
- verification:
  - On macOS: a test fails when a symbol name in a portable UI or core crate has no icon. Each icon draws at 14, 18, 21 and 28 px in its tint. The window proof drew them in light and dark.
  - Unproven: a Linux or Windows window.
- follow-on notes:
  - Draw `magnifyingglass` in the drawn text field (#370 is merged).
  - The Linux and Windows applications call `set_icon_source(&Octicons)` when they exist.
  - `ellipsis.circle`, `eye.fill` and both filter names have no exact Octicon. An active filter draws our `filter-badge`, the `filter` Octicon with a dot.

### P4: Read-Only Pull Request Viewer on Linux and Windows
- status: `in_progress` (PR A; the backend reads and PR B follow)
- owner: `ipavlidakis`
- goal: open a pull request in a GPUI window on Linux and Windows, to read it.
- scope: `viewer/` compiles on each system. [`drawn_host`](Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/host.rs) replaces the macOS services, and [`drawn.rs`](Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/view/drawn.rs) draws the Conversation and the thread comments. Thread comments use the Markdown view of the Conversation, in Comments and in the cards of Files changed, which [`cards/drawn.rs`](Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/view/native_diff/cards/drawn.rs) draws at the line of the thread with the Resolved or Outdated state. The Merge status section is the macOS one without its merge, auto-merge, bypass and lifecycle controls. Its write controls are Viewed on each file and Resolve or Unresolve on each thread in Comments. A change without an answer is not sent again: the viewer checks or reloads first. There is no other write control, and one "Open in GitHub" button. The app check clicks Viewed and Resolve against the loopback server, once with answers and once with none, and fails when either is not sent exactly one time.
- The drawn Conversation has the header of the macOS page as its first row: title and number, state, branches with copy buttons, and the status card without its write controls. Checks and Comments of the card open their tab. Card headers have the page's band.
- The drawn viewer draws profile pictures in cards, timeline lines, thread comments and the sidebar. [`pictures.rs`](Packages/Cores/Backend-host/src/pictures.rs) reads them without a credential from `avatars.githubusercontent.com` only, follows no redirect, limits bytes and pixels, and decodes off the UI thread. At most four load at one time. The initial stands in until then and after a failure, which is not kept: a viewer that opens later asks again.
- The drawn viewer shows the pictures of descriptions and comments from `camo`, `private-user-images`, `user-images`, `raw`, `gist` and `avatars` under `githubusercontent.com` only, with no credential and no redirect, when a row first draws them, keeps at most 256 MB for a window, frees them when they leave it or it closes, and keeps what is in view. A picture of another host is its alt text as a link. SVG draws without external files. A refused signed address makes the viewer read the pull request once again. Video stays a link.
- A link keeps opening the browser until the backend host has the reads, in this order: the pull request scope, `summary`, `activity`, `threads`, `replies`, `files`, `patchPage`, `checks`, Actions details, `reviewRequests`, `projectItems`.
- "In App" is a choice in Settings in every build, so that a person can try the viewer. The default stays the browser. Without a session and for a host that is not github.com, a link opens the browser. Without a network, a viewer of a connected account shows the error. A link that arrives while the app reconnects waits for the connection, as on macOS.
- gates before "In App" becomes the default:
  - Conversation has no review threads. Its timeline has one line for each commit and change, without "Copy commit SHA".
  - The file list of Files changed has no search or extension filter.
  - No avatars. A link to a line of a diff opens the browser.
  - The excerpt of a thread in Comments is raw Markdown. macOS shows plain text there. The cards of Files changed have no result for reach, fold and load replies by keyboard.
  - Thread cards have no avatar, comment menu or "Copy link". The fold of a card has no result from a real window.
  - No screen reader or real Linux or Windows window test.
- follow-on notes: The measured code advance is only used on Linux and Windows; macOS keeps the SF Mono value.
- required in PR B: a runner must be able to open the drawn viewer window on Linux and Windows. Smallest way: a fixture switch in the desktop app, as #378 has, that opens one viewer with synthetic data.
- accessibility: the error and progress lines of the dashboard, the viewer and Settings are live regions, polite for progress and assertive for a failure (`live_status` and `live_alert` in `gh_design_system`, over a direct `accesskit` dependency). Unit tests read the nodes. No runner reads the AT-SPI event or the UI Automation property, and the update check lines are not live. A real VoiceOver, Orca and Narrator run is for a person.
- check in PR B, with that window: the portable host sends times in seconds from 2001, as `relative_time` expects; and long comment text wraps in the thread comments.
- coverage: a green run on a Mac does not prove the desktop app crates. `cargo check` for Linux and Windows fails there in `aws-lc-sys`, which needs a C cross toolchain; only the runners build `gh_desktop_app`, `gh_linux_app` and `gh_windows_app`. The libraries below them are checked for both targets after a merge.
- Wayland: `mutter.py` opens one viewer on Mutter and checks its title bar, title, header, move, minimize and close, in light and dark. Keys in the viewer have no result on Wayland. The owner accepted a test of "In App" on real computers, not yet its look. A release waits for the result of that person.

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

### P4a: Platform Services for Linux and Windows
- status: `in_progress`
- owner: `ipavlidakis` (worker, slice S6)
- depends_on: `P1a`
- goal: the `Platform` and `Storage` ports work on Linux and Windows. No app uses the adapters yet.
- scope:
  - [`gh_platform_linux`](Packages/Cores/Platform-linux): settings below `XDG_CONFIG_HOME` or `~/.config` with mode 0600, `xdg-open`, and an XDG autostart entry.
  - [`gh_platform_windows`](Packages/Cores/Platform-windows): settings below `%APPDATA%`, `ShellExecuteW`, the current user's `Run` key.
  - Portable workflow steps that build and test each crate on its own system.
  - The tray and single instance are not part of this entry.
- follow-on notes:
  - Both adapters open `gh_platform::WebUrl::argument()` (slice S4). The rule is only there.
  - `login_enabled` reads the real state. The `Platform` port has no read, so the app does not call it yet.
  - Name order is `gh_platform::compare_repository_names` on both systems and in `gh_backend_host`: digits by value, then code points, not the locale. ICU is not approved.
  - Linux `appearance().dark` is always false. No view reads it.
  - A real desktop has not opened a URL or started the app at login.
  - Autostart uses `current_exe()`. In an AppImage that is a temporary mount path, so packaging (P5) must use `$APPIMAGE` if we ship one.

### P4c: Settings Window on Linux and Windows
- status: `in_progress`
- owner: `ipavlidakis` (worker, slice S8)
- depends_on: `P4a`, `P4b`
- goal: every working Settings pane can be used on Linux and Windows. macOS keeps its native sidebar and search field.
- scope:
  - A sidebar that GPUI draws, with Tab, Up and Down, roles and names.
  - General without the Dock row. Start at login shows the state that the system reports.
  - GitHub and Diagnostics as on macOS.
  - Notifications shows the repository list with a drawn search field, then says that notifications are not available. The updater says the same.
- follow-on notes:
  - There is no editor for workflow filters, job filters or rules. Saved rules are kept. Since `P4g` the host gets them and the app shows their notices.
  - The drawn field steps by grapheme cluster since slice A1.
  - Request history is the newest 100 requests of the session, in memory. As the Swift host, it holds host and path (with repository and login names), no query, header, body or variable, and the saved report keeps only categories. The account check and cancelled requests are not listed, and a reconnect or account change clears it.
  - The Settings flow is not checked on Sway. Keys from `wtype` did not reach the app there, also with a keyboard that stays and a focused window, and the headless compositor has no pointer. The cause is not known. Sway only checks that the app starts (`capture_linux.sh`). The Wayland Settings flow is left to the Mutter check of #382, where keys and pointer arrive.
  - A screen reader has not read the window.
  - The test of the drawn view runs on Linux and Windows only. A macOS test cannot link the view, because the app has the Swift symbols.
- verification:
  - macOS render fixture, `0d80d1e` against this change, light and dark: the captures of General, GitHub, Notifications and Diagnostics are byte-identical (820x620). The captures do not include the native sidebar.

### P4g: Notifications of the Saved Rules on Linux and Windows
- status: `done`
- owner: `ipavlidakis` (worker)
- depends_on: `P2`, `P4c`
- goal: the saved rules show system notifications, as on macOS. The card that edits them is the next entry.
- scope: the host sends the subscriptions and delivers the events of the bridge; `gh_desktop_app` shows them through GPUI and opens the page on a click.
- follow-on notes:
  - The rules are read every polling interval. The first complete read of a rule tells nothing. The baseline is in memory, so a restart tells nothing of the time in which the app did not run.
  - Linux: the clock of the host does not count a suspend, so the first read after a resume can be one interval late.
  - A click works only while the app runs. The last 100 notices can be opened.
  - Windows without a package registers its name in `HKCU\Software\Classes\AppUserModelId\com.ipavlidakis.GHOrchestrator`. The Scoop uninstaller removes it.
  - A reconnect of `gh` made the portable host refuse `configure`, because the bridge keeps the last epochs. A later session now starts at higher epochs.
  - For a person, without a runner result: a toast on real Windows from the `.zip` shows with the name GHOrchestrator and a click opens the pull request; a notification on a real Linux desktop (GNOME, KDE) shows `<` as written and a click opens the page.
- verification: merged in #451 with a green Portable run and the macOS arm64 job.

### P4h: Notifications Card on Linux and Windows
- status: `in_progress`
- owner: `ipavlidakis` (worker)
- depends_on: `P4g`
- goal: the Notifications pane edits the saved rules as on macOS.
- scope: the drawn pane shows the macOS rule editor with its workflow and job filters. In place of "Permission", it says what stops the notices: on Windows that toasts are off, with a button to `ms-settings:notifications`; on Linux that no notification service answers on the bus. It also says when more than 16 repositories are watched, because the runtime then takes no rule.
- follow-on notes:
  - The system is asked when the pane is selected and when the window becomes active.
  - Windows can give no answer before the first toast of the app. The card then says nothing.
  - For a person: on real Windows, turn the notifications of GHOrchestrator off and see the card and its button.

### Quit Keeps a Draft From Its Own Window
- status: `in_progress`
- owner: `ipavlidakis` (worker)
- goal: Ctrl+Q in a viewer window with an unsent comment asks, as the other ways to quit do.
- follow-on notes:
  - The key runs while its window updates, so that window could not be read and counted as one without a draft. The check now runs after the update, and an open window that cannot be read stops the quit.
  - macOS keeps comment drafts in its native sheet. This check does not read them. Its app menu has no Quit item.

### Names of the Comments for a Screen Reader
- status: `in_progress`
- owner: `ipavlidakis` (worker)
- goal: a screen reader on Linux or Windows hears where each comment begins, who wrote it and when.
- scope:
  - Each header of the drawn Conversation is an article with its kind, author and time. It stands before its body.
  - A comment inside another view, as in Files changed, is one article that holds its body, reactions and buttons. The reactions are a group, "Comment reactions".
- limit: in the Conversation list no node wraps a whole comment. GPUI takes the parent of a node from the nesting of elements, and the list has one row for each top-level block.
- follow-up, only after a person has tried a real screen reader: option A draws one row for each comment while `window.is_a11y_active()`, so that one article holds it. It is a second layout path that no check covers, and a very long comment is then laid out whole.
- verification:
  - On macOS: tests of the accessibility tree for the names, their order and the article of a comment.
  - Not run: VoiceOver, Orca and Narrator.

### Field Menu and View All Activity
- status: `in_progress`
- owner: `ipavlidakis` (worker)
- goal: two points of the parity check of the drawn viewer.
- scope: a right click, Shift+F10 and the menu key open a menu in the drawn text fields; "View all activity" returns to the earlier reading place.
- follow-on notes:
  - The menu is the drawn menu. An entry is on only when it can do something, so a locked field offers Copy and Select all.
  - The commit SHA and comment time links were already there.
  - In Xvfb, xdotool sends Shift+F10 with Alt, so the Linux capture uses the menu key. A test covers both keys.
