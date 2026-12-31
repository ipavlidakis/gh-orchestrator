# GPUI redesign and package structure

[Milestone 4](https://github.com/ipavlidakis/gh-orchestrator/milestone/4) does two things. It moves the Rust frontend into reusable packages. It then redesigns each surface with native macOS patterns. The due date is 2026-12-24.

- Images: [Design/GPUIRedesign](Design/GPUIRedesign/README.md)
- Design canvas: [GHOrchestrator GPUI redesign](https://claude.ai/artifact/Veg5H26zoeisTs4rVq94mm)
- Structure reference: [vesputio-fullstack](https://github.com/ipavlidakis/vesputio-fullstack), file `ARCHITECTURE.md`
- Product behaviour: [PLAN-rust-frontend.md](PLAN-rust-frontend.md#stable-product-scope). This plan changes structure and look. It does not change behaviour.

## Decision Log

- 2026-12-17: The owner accepted all five decisions in [#208](https://github.com/ipavlidakis/gh-orchestrator/issues/208). Each row shows the accepted option first.

| # | Decision | Accepted | Rejected option | Why |
| --- | --- | --- | --- | --- |
| 1 | Menus | Native AppKit menu through a thin adapter | Menu drawn by GPUI | GPUI has no native menu. A drawn menu cannot extend past the 440 pt dashboard. |
| 2 | Text and search fields | Native field in a GPUI native view | Keep the current custom hosts | GPUI has no text field. Its native view gives focus and keyboard for free. |
| 3 | Accent colour | Keep the brand indigo `#3B2F88` | Follow the system accent colour | GPUI cannot read the system accent. The brand colour needs no adapter. |
| 4 | Group titles in Settings | Sentence case | Uppercase labels | System Settings uses sentence case. |
| 5 | Cargo workspace | One frontend workspace at the repository root | Keep the former frontend directory as the root | The layer folders need one common root. |

- 2026-12-17: The owner decided that dashboard job rows do not show failure text. Each row has one line: status, name and duration. The text would make the list too long. The failure text stays in the pull request window.
- 2026-12-17: The owner removed playground crates from the plan. Captures use the existing `render-fixture` build.
- 2026-12-17: The worker on #209 made the dependency rules exact, so that a script can check them. A crate can depend on its own layer. The Application crate counts as a `-macOS` crate. A `-macOS` crate can depend on another `-macOS` crate. The file limit is 500 lines with a list of exceptions. Rule 7 stays a review rule.
- 2026-12-17: The check script initially treated the two former frontend crates as legacy members until they moved. A layer crate does not depend on a legacy crate.
- 2026-12-17: The owner excluded VoiceOver checks from this milestone. Controls still get accessibility roles and labels, because GPUI supplies them at low cost.
- 2026-12-26: The viewer keeps the native toolbar capsule. Its symbols and complete interaction outlines share one AppKit content layer, driven by the existing GPUI controls.
- 2026-12-26: File headers use compact circular actions with the toolbar symbol styling. The header toggles disclosure, Viewed uses the confirmed GitHub state, and Comment opens a standalone file review comment composer.
- 2026-12-26: Keep the native search field's bezel and editing geometry in the Files footer. Checks shares the viewer's sidebar toggle and moves the existing check summary into a trailing sidebar while it is visible.
- 2026-12-27: The owner asked for GitHub's look for the Viewed control, inline comments and the review panel, for draft and ready actions, comment deletion and sticky file headers in the pull request window, and for a gap below an expanded repository header in the dashboard. The owner also asked to remove the Comment button from the file header. It was the only way to post a file-level comment, so the window no longer offers that. The runtime operation stays.
- 2026-12-27: Pending review comments stay local drafts that one `submitReview` sends. The window does not read or change a review that is already pending on GitHub.
- 2026-12-28: The owner asked to move partial-access warnings into a dashboard toolbar icon. Show the explanation on hover and by keyboard activation. Keep the stale-results warning and Retry in the list for a failed refresh. Place the warning at the leading edge of the trailing controls. Match the category picker to the 28 pt app mark and give it the same native glass treatment as the trailing controls, with a solid fallback.

- 2026-12-28: The owner asked for GitHub's look for dashboard rows and the Conversation page, and for a refresh spinner in the dashboard toolbar. Dashboard rows no longer expand checks. The check tally opens the pull request's checks. All open lists open pull requests in the configured repositories, up to 100 repositories. The pull request window shows participants and ends its sidebar with the permitted ready or draft, close or reopen, archive and lock actions. Task list checkboxes in the description and comments save to GitHub.
- 2026-12-28: The owner asked to drop or port the tests that drive the retired SwiftUI layout. They are dropped. The render fixture, Rust tests and signed loopback journeys cover the shipping interface. Tests of the shared Swift models, transport and XPC code stay.
- 2026-12-28: The owner asked for GitHub's pull request header and sidebar with working edits. A gear or edit control appears only for a viewer with the rights to change that item. Other viewers see the value. A spinner leads the item while a change is sent. An uncertain change is never sent twice. Every sidebar gear opens the same picker.
- 2026-12-28: The Reviewers section replaces the Reviews card. The Changes, Threads, Checks and Merge status cards stay until a view on `main` shows the same content. The reviewer write can only add people, so the picker locks the people who are already requested.
- 2026-12-28: The metadata backend can remove requests and includes teams, so requested reviewers are no longer locked. Without the `read:org` scope, the picker only adds people.
- 2026-12-28: An archived repository is read-only, as in GitHub's documentation. The sidebar gears, Merge and the state changes hide there. If team access fails while the reviewer picker is open, a change with teams or removals stays in the picker until the teams load again.
- 2026-12-28: The owner asked for fewer lines in the Checks card. Sidebar cards have no lines between their rows. `DESIGN.md` records the rule.
- 2026-12-28: The Checks card left the Conversation sidebar because the Checks section shows all of it. The Changes, Threads and Merge status cards stay. Files changed does not show the total added and deleted lines. Comments opens a thread in Files changed, not in Conversation. Merge status does not say that a blocked or draft pull request has no conflicts.
- 2026-12-28: The Changes, Threads and Merge status cards left the Conversation sidebar too. The Files changed list heading shows the total added and deleted lines. Merge status says when a blocked or draft pull request has no conflicts. Threads have no replacement, because the timeline and Comments show them.
- 2026-12-28: The owner confirmed that the Conversation sidebar has the same structure as GitHub's: Activity, Reviewers, Assignees, Labels, Projects, Milestone, Development and participants, with no cards except the project box. Close, reopen, draft and ready for review are in Merge status only. Archive and lock stay below the participants, because no other view has them.
- 2026-12-28: The owner approved one new dependency for a trial only: `rune-highlights` from https://github.com/anomalyco/rune at revision `1b03928e806150bd57155a6361e612a6f43629d9`, with its helper crates `procwatch` and `rune-unicode`. The trial draws Files changed with GPUI, so that the owner can compare speed and look with the web view. It does not replace the tab. A compile-time switch, off by default, keeps the crate out of normal builds. A shipping use needs a new decision.
- 2026-12-28: After a test of the trial, the owner decided that the native diff needs side by side, a scroll bar that can be dragged, comments, selection with copy and VoiceOver before it can replace the web view. It does not need line wrap.
- 2026-12-28: The owner decided that the native diff replaces the web view in Files changed, and that the app does not ship both. This extends the approval of `rune-highlights` and its helper crates `procwatch` and `rune-unicode`, at the same revision, to the shipped app. The web diff leaves the app after comments, drafts, selection with copy, side by side, links and VoiceOver work in the native view. Line wrap is dropped.
- 2026-12-28: The comment cards of the native diff stay AppKit views. A GPUI build can show an AppKit view one or two frames before the code around it, so GPUI draws a picture of each visible card while the document moves, and shows the view again 150 ms after the last movement. The picture is part of the frame of the code.
- 2026-12-28: The owner tested the native diff and asked for it as the only view. The menu item that changed the view, "Wrap lines" and the build switch are removed. The diff settings menu has "Unified diff", "Split diff" and "Manage viewed on GitHub".
- 2026-12-31: The owner approved for release 0.9.15 that the comment cards of Files changed show GitHub's formatted comment on macOS. GPUI draws them on every system, as on Linux and Windows. This replaces the AppKit cards and their pictures of 2026-12-28.

## Starting point before the redesign

1. **One large crate.** `gh_macos_frontend` holds views, wire code, state, native calls and fixtures. Four files have more than 700 lines.
2. **Views call the backend and AppKit directly.** A view cannot run in a test or on a second platform.
3. **Controls are not native patterns.** Toggles are "On" and "Off" buttons. Menus are stacks of wide buttons inside the list.
4. **Window chrome is not native.** The traffic lights sit in an empty white strip above the content.

## Target structure

![Package layers](Design/GPUIRedesign/architecture.png)

```text
Applications/macOS/GHOrchestrator/        thin host: Swift entry + Rust static library
Packages/
  PlatformComposition/
    PlatformCompositionCore/              root state, session, effect vocabulary
    PlatformCompositionUI/                GPUI shell, windows, key bindings, app menu
  Features/<Name>Feature/
    <Name>FeatureCore/                    state and rules. No GPUI.
    <Name>FeatureUI/                      GPUI views
    <Name>Feature-macOS/                  AppKit and WebKit adapters
  SharedUI/
    DesignSystemUI/                       tokens, controls, lists, window chrome
    DesignSystemUI-macOS/                 native menu, text field, icons
  Cores/
    Models/  Settings/  Presentation/     portable values. Internal Cores dependencies only.
    Backend/  Platform/                   ports and wire types. No GPUI.
    Backend-macOS/  Platform-macOS/       C ABI client and AppKit adapters
```

Features: Dashboard, Checks, Account, Settings, Notifications, PullRequest, Updater. A feature gets a `-macOS` crate only when it needs one.

Folder names follow vesputio-fullstack. Crate names use snake case, for example `dashboard_feature_core`.

### How the original frontend code moved

| Original responsibility | Current owner |
| --- | --- |
| Dashboard and checks domain models | `Cores/Models` |
| Saved settings | `Cores/Settings` |
| Viewer presentation values | `Cores/Presentation` |
| Backend wire messages | `Cores/Backend` |
| Backend ABI client | `Cores/Backend-macOS` |
| Platform services and storage | `Cores/Platform` and `Cores/Platform-macOS` |
| Shared rows and controls | `SharedUI/DesignSystemUI` |
| Dashboard, checks and account screens | `DashboardFeature`, `ChecksFeature`, `AccountFeature` |
| Settings, notifications and updates | `SettingsFeature`, `NotificationsFeature`, `UpdaterFeature` |
| Viewer and native document hosts | `PullRequestFeature` |
| Root reducer, app shell and entry | `PlatformComposition` and `Applications/macOS/GHOrchestrator` |

### Dependency rules

`script/architecture_check.py` enforces rules 1 to 6 and rule 8 in CI. A reviewer checks rule 7. [#209](https://github.com/ipavlidakis/gh-orchestrator/issues/209) adds the script.

1. A crate does not depend on a layer above it. The order is Application, Composition, Features, Shared UI, Cores.
2. Cores and each `<Name>FeatureCore` crate do not depend on GPUI.
3. Only a `-macOS` crate contains `extern "C"` or `unsafe`. Each other crate has `#![forbid(unsafe_code)]`. The Application crate in `Applications/macOS` counts as a `-macOS` crate.
4. Only Composition, the Application and another `-macOS` crate depend on a `-macOS` crate.
5. A feature may depend on the Core crate of another feature.
6. A feature UI crate depends on another feature UI crate only through the allow list. The list starts with `ChecksFeatureUI` and `AccountFeatureUI`.
7. The Application crate has no view and no reducer.
8. A source file has at most 500 lines. The script has a list for exceptions. Each exception needs a reason.

### Out of scope

- The Rust backend crates: `Packages/RustGitHubCore`, `XPC/RustBackendBridge`, `XPC/RustDashboardFixture`. They keep Rust 1.91.1 and their paths.
- The Swift packages and the XPC helper.
- A Windows or Linux build. The structure prepares it. This milestone does not build it.
- New product behaviour.

## What GPUI gives us

All facts are for the pinned revision `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`. The agent context of each issue has the file references.

| Need | GPUI at the pin | Plan |
| --- | --- | --- |
| Unified title bar | Transparent title bar and a traffic light position | Draw one title bar row in `DesignSystemUI` |
| Sidebar material | One blurred window background. The material is fixed. | Blur behind a tinted sidebar. Opaque content. |
| Buttons, switch, checkbox, segmented control | None built in | Draw them in `DesignSystemUI` |
| Hover, pressed, focus ring, animation, tooltip | Available | Use them in each control |
| Menus | App menu bar only. No pop-up or context menu. | Native `NSMenu` adapter |
| Text and search fields | No widget. A native view host exists. | Native field in a native view |
| Icons | SVG and image elements. No SF Symbols. | AppKit draws the SF Symbol |
| Long lists | Virtual lists exist. The app does not use them. | Use them for rows |
| Scrollbars | None painted | Draw an overlay scrollbar |
| System accent colour, element blur | Not available | Do not design for them |
| Accessibility roles | Available through AccessKit | Set a role, a label and a state on each control |
| Image capture for tests | `render_to_image` with the test feature | Keep the existing `render-fixture` build |

## Target look

Each image is an HTML drawing with synthetic data. Each surface issue replaces its image with a capture of the real view.

### Dashboard: [#221](https://github.com/ipavlidakis/gh-orchestrator/issues/221)

![Dashboard](Design/GPUIRedesign/dashboard.png)

![Dashboard menus](Design/GPUIRedesign/dashboard-menus.png)

Dark: [dashboard-dark.png](Design/GPUIRedesign/dashboard-dark.png)

### Settings: [#222](https://github.com/ipavlidakis/gh-orchestrator/issues/222) and [#223](https://github.com/ipavlidakis/gh-orchestrator/issues/223)

![Settings, General](Design/GPUIRedesign/settings-general.png)

![Settings, GitHub](Design/GPUIRedesign/settings-github.png)

![Settings, Notifications](Design/GPUIRedesign/settings-notifications.png)

![Settings, Diagnostics](Design/GPUIRedesign/settings-diagnostics.png)

Dark: [settings-general-dark.png](Design/GPUIRedesign/settings-general-dark.png)

### Pull request window: [#224](https://github.com/ipavlidakis/gh-orchestrator/issues/224) and [#225](https://github.com/ipavlidakis/gh-orchestrator/issues/225)

![Pull request window, Checks](Design/GPUIRedesign/viewer-checks.png)

![Pull request window, Files changed](Design/GPUIRedesign/viewer-files.png)

Dark: [viewer-checks-dark.png](Design/GPUIRedesign/viewer-checks-dark.png)

### Components: [#218](https://github.com/ipavlidakis/gh-orchestrator/issues/218), [#219](https://github.com/ipavlidakis/gh-orchestrator/issues/219) and [#220](https://github.com/ipavlidakis/gh-orchestrator/issues/220)

![Design system components](Design/GPUIRedesign/components.png)

Dark: [components-dark.png](Design/GPUIRedesign/components-dark.png)

## Task board

The table mirrors the native GitHub dependency links. Claim a row with an owner and a status before work starts.

### Track A: contract

| Issue | Blocked by | Size |
| --- | --- | --- |
| [#208 Record the contract](https://github.com/ipavlidakis/gh-orchestrator/issues/208) | none | 30 min of owner review |

### Track B: structure. No change in behaviour or look.

| Issue | Blocked by | Size |
| --- | --- | --- |
| [#209 Workspace, layer folders, dependency check](https://github.com/ipavlidakis/gh-orchestrator/issues/209) | #208 | 3 hours |
| [#210 Domain values, settings and routes into Cores](https://github.com/ipavlidakis/gh-orchestrator/issues/210) | #209 | half a day |
| [#211 Backend and platform ports](https://github.com/ipavlidakis/gh-orchestrator/issues/211) | #210 | 1 to 2 days |
| [#212 DesignSystemUI](https://github.com/ipavlidakis/gh-orchestrator/issues/212) | #209 | 1 day |
| [#213 Dashboard, Checks and Account features](https://github.com/ipavlidakis/gh-orchestrator/issues/213) | #211, #212 | 1 day |
| [#214 Settings, Notifications and Updater features](https://github.com/ipavlidakis/gh-orchestrator/issues/214) | #211, #212 | 1 day |
| [#215 Pull request feature](https://github.com/ipavlidakis/gh-orchestrator/issues/215) | #211, #212 | 2 days |
| [#216 Thin macOS host](https://github.com/ipavlidakis/gh-orchestrator/issues/216) | #213, #214, #215 | 1 day |

### Track C: design system

| Issue | Blocked by | Size |
| --- | --- | --- |
| [#217 Tokens, unified title bar, sidebar material](https://github.com/ipavlidakis/gh-orchestrator/issues/217) | #212 | 1 day |
| [#218 Standard controls](https://github.com/ipavlidakis/gh-orchestrator/issues/218) | #212 | 1.5 days |
| [#219 Native menus, text fields and icons](https://github.com/ipavlidakis/gh-orchestrator/issues/219) | #211, #212 | 1.5 days |
| [#220 Grouped forms, lists and scrollbars](https://github.com/ipavlidakis/gh-orchestrator/issues/220) | #212 | 1 day |

### Track D: surfaces

| Issue | Blocked by | Size |
| --- | --- | --- |
| [#221 Dashboard](https://github.com/ipavlidakis/gh-orchestrator/issues/221) | #213, #218, #219, #220 | 1 day |
| [#222 Settings window, General, GitHub](https://github.com/ipavlidakis/gh-orchestrator/issues/222) | #214, #217, #218, #220 | 1 day |
| [#223 Settings Notifications and Diagnostics](https://github.com/ipavlidakis/gh-orchestrator/issues/223) | #222, #219 | 1 day |
| [#224 Pull request toolbar and Checks](https://github.com/ipavlidakis/gh-orchestrator/issues/224) | #215, #217, #218, #219 | 1 day |
| [#225 Files changed and Conversation chrome](https://github.com/ipavlidakis/gh-orchestrator/issues/225) | #224, #220 | 1 day |
| [#226 Design contract and closure](https://github.com/ipavlidakis/gh-orchestrator/issues/226) | #216, #221, #223, #225 | half a day |

### Schedule

- The total is about 19 worker days.
- The longest chain is #208, #209, #210, #211, #215, #224, #225, #226. It takes about 7 worker days.
- The due date is 7 calendar days from 2026-12-17. The chain has no margin, even with three workers in parallel.
- Move the date, or accept that #224, #225 and #226 can land after it.
- Tracks C and D give the first visible result. #212 and then #218 unlock it.

### #208 Record the contract

- owner: `ipavlidakis`
- status: `done`
- verification: This plan, the mockups and the 19 issues exist. The owner accepted all five decisions on 2026-12-17. The Decision Log records them. `PLAN.md` lists this plan.
- notes: The plan pull request [#227](https://github.com/ipavlidakis/gh-orchestrator/pull/227) is merged.

### #209 Workspace, layer folders, dependency check

- owner: `ipavlidakis`
- status: `done`
- steps: #228, #229, #230, #231, #232 and #233 are the six steps. They are sub-issues of #209.
- verification: Rust 1.100.0 on arm64, from the repository root. `cargo fmt --all -- --check`, `cargo test --workspace --locked` (44 passed, 1 ignored) and `cargo clippy --workspace --all-targets --locked -- -D warnings` pass. `python3 script/architecture_check.py` passes on the tree. It exits with 1 when the legacy list is empty, and its self-test covers each checked rule. `Cargo.lock` moved with no content change. `cargo metadata --locked` lists the same 579 packages as before. The arm64 `libgh_macos_frontend.a` has the same 382 crates and 1,592 members as a build of `main`. `tuist generate` and an unsigned `xcodebuild build` pass. The build phase compiles both crates from the root workspace. `XPC/RustBackendBridge` and `XPC/RustDashboardFixture` build with Rust 1.91.1 from their own folders.
- notes: `./script/build_and_run.sh --verify` did not run, because it stops the app that the owner has open. No x86_64 build ran on the worker machine. The CI workflow builds x86_64. `marketing/intro` has a new `rust-toolchain.toml` with the `stable` channel. Without it, the root pin changes the toolchain of that crate. The next structure issue adds its crates to `members` in the root `Cargo.toml`.

### #210 Domain values, settings and routes in Cores

- owner: `ipavlidakis`
- status: `done`
- steps: #235, #236, #237, #238 and #239.
- verification: Rust 1.100.0 on arm64, from the repository root. `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` (44 passed, 1 ignored), `python3 script/architecture_check.py` (5 crates, 2 legacy, 0 violations) and `./Packages/Cores/Settings/tests/verify_stock_settings.sh` pass. `Cargo.lock` gains only the three local crates. `tuist generate` and an unsigned `xcodebuild build` pass. The light and dark render-fixture captures of the dashboard are byte-identical to `main`.
- notes: The crates are `gh_models`, `gh_settings` and `gh_presentation` under `Packages/Cores`. `gh_models` depends on `gh_settings`. `gh_presentation` depends on both. The three Cores crates stay in the default Cargo test selection. `gh_rust_frontend` re-exports them under the old paths. `./script/build_and_run.sh --verify` did not run, because it stops the app that the owner has open. No Settings capture was made: the fixture could not open that window in the unattended session. The captures needed a temporary local change to the fixture, because macOS reported the window as hidden.

### #212 Shared GPUI components in DesignSystemUI

- owner: `ipavlidakis`
- status: `done`
- steps: #245, #246 and #247 are the three steps. They are sub-issues of #212.
- verification: Rust 1.100.0 on arm64, from the repository root. `cargo fmt --all --check`, `cargo test --workspace --locked` (44 passed, 1 ignored), `cargo clippy --workspace --all-targets --locked -- -D warnings`, the same clippy run for `gh_macos_frontend` with `render-fixture`, and `python3 script/architecture_check.py` pass. `tuist generate` and an unsigned `xcodebuild build` pass. `Cargo.lock` adds `gh_design_system` and changes no resolved version. The `render-fixture` captures of the dashboard and Settings, light and dark, are byte-identical to `main`.
- notes: The crate is `Packages/SharedUI/DesignSystemUI` (`gh_design_system`). The application registers its symbol source with `set_icon_source`. `verdict`, `failure` and `now_ms` stay outside the crate. The capture used a temporary local fixture change to open Settings and to capture a hidden window. The pull request window has no capture. `./script/build_and_run.sh --verify` did not run, because it stops the app that the owner has open. No x86_64 build ran on the worker machine.

### #211 Backend and platform ports

- owner: `ipavlidakis`
- status: `done`
- steps: #240, #241, #242, #243 and #244.
- base: `c2b6510e640589d112cda8cd9a9340f9e4778d28` (#320).
- verification: Rust 1.100.0 on arm64 passed formatting, strict Clippy and locked workspace tests in default (44 passed) and all-feature (55 passed) configurations. Each test run skipped the stock Swift settings codec oracle. The architecture checker and its self-tests passed with zero violations. The lockfile retains the same external versions and sources. The moved Rust and Objective-C ABI sources match the base byte for byte.
- verification: Tuist generation and the Developer ID-signed arm64 fixture build passed on Xcode 27.2. Direct launches passed the isolated restore and sign-in scenarios, including refresh, checks, successful viewer catalog and patch routes, reconnect and helper replacement, hidden polling, and Settings window lifecycle. The signed loopback app binds an issued dashboard reference using the existing fixture operation. The runner requires HTTP 200 from both viewer operations. Controlled traces verified that a missing or failed patch and a missing catalog each prevent a pass.
- verification: Dashboard (440 × 620) and Settings (820 × 621) renders match the pinned base byte for byte in light and dark mode. One earlier light Dashboard pair crossed a minute boundary in its relative timestamps. The matched-time rerun passed all four pairs.
- notes: The direct fixture launch bypassed the LaunchServices failure for the artifact bundle and substituted for the process-stopping `build_and_run.sh --verify` command. The backend fixture used installed Rust 1.100.0 because Rust 1.91.1 was unavailable. Intel, universal release packaging, production viewer admission, and VoiceOver were outside the exercised lanes.

### #213 Dashboard, Checks and Account features

- owner: `ipavlidakis`
- status: `blocked` on integrated verification. Structural extraction is complete.
- steps: #248, #249, #250 and #251.
- base: `2ca9686751011c79ec20d0b2cc9d7fd71fdfef19` (#322).
- verification: Rust 1.100.0 on arm64 passed formatting, strict Clippy and locked workspace tests in default (44 passed) and all-feature (55 passed) configurations, including all 13 existing frontend journeys. Both runs skipped the stock Swift settings codec oracle. The architecture checker reports 16 crates, 2 legacy and 0 violations. All 626 external lockfile records match the base.
- verification: Under the Storage guard, the native synthetic fixture produced byte-identical light and dark captures of the collapsed Dashboard, expanded Checks, Dashboard refresh error and Settings Account panel. The fixture dispatched the exact Actions attempt URL, dismissed Dashboard with Escape and opened Settings with Command-comma. The keyboard sequence sent Tab and Shift-Tab. Individual focus stops and focus return to the prior window remain unverified.
- notes: The synthetic fixture links the real macOS platform and viewer adapters with fixture stubs. The earlier Storage-guarded Tuist/Xcode path failed in the nested SwiftPM sandbox. Required `tuist generate` and `./script/build_and_run.sh --verify` remain pending. Signed integration remains open, and live VoiceOver is deferred. The local candidate requires #322 on main. When combining with #325, wire the Pull Request viewer's injected check presenters to `checks_feature_ui`. Coordinate overlapping workspace manifests, lockfile, architecture allowlist and shared plan with the other feature extractions.

### #214 Settings, Notifications and Updater features

- owner: `ipavlidakis`
- status: `done`
- steps: #252, #253, #254 and #255.
- base: `2ca9686751011c79ec20d0b2cc9d7fd71fdfef19` (#322).
- verification: Locked default and all-feature workspace tests and Clippy, Swift settings codec oracle, formatting, architecture and direct Tuist manifest checks passed. Matched light and dark synthetic Settings frames and persisted notification rules, including after relaunch. The fixture exercised notification permission refresh, injected delivery, updater check and simulated download. Keyboard navigation matched.
- notes: Signed XPC and full Tuist generation remain pending under the Storage write guard. Live VoiceOver is deferred. Integrate after #322. For #213, connect AccountFeatureUI inside the existing Settings Account arm and keep the shared pane layout, focus and selection dispatch.

### #215 Pull request feature

- owner: `ipavlidakis`
- status: `blocked` on guarded Tuist and signed runtime verification. Structural implementation and isolated fixture verification are complete.
- steps: #256, #257, #258, #259 and #260.
- base: `4538c17c32d675dfcefdb1bc4f79ee683f7e2eaa` (unpublished #211 rehearsal atop #212).
- verification: Rust 1.100.0 on arm64 passed formatting, locked default and all-feature workspace tests (54 and 55 passed, one existing ignored test each), strict Clippy in both configurations, and the architecture checker (13 crates, 2 legacy, zero violations). The lockfile adds only local crates. Swift viewer type-check and direct fixture manifest evaluation passed.
- verification: Storage-confined synthetic Conversation, Files and Checks GPUI captures match the pinned base byte for byte in light and dark at 1180 × 821. Synthetic reply, resolve, formal review with line annotation and failed-job targets match. The direct Post comment fixture emits one matching `addLineComment` with the same draft, line and revision. Both sides reload Activity and FileThreads after simulated success and a second submit emits no write. The trace omits the raw receipt. Fixture traces cover native footer focus and Space input. Full keyboard traversal, native overlay pixels and live VoiceOver have no evidence in this lane.
- follow-on: Tuist generation hit the Storage write guard. Signed admission and loopback runtime verification await a supported guarded route past nested SwiftPM sandboxing. Integrate after #321 lands and #211 is published. Coordinate the workspace manifests, build source list, viewer host and fixture driver with later feature branches.

### Track B integration rehearsal before #216

- owner: `ipavlidakis`
- status: `done` for the local rehearsal. Guarded signed verification remains open.
- inputs: First parent `a77842758042cc3a8acf624775d68c47b905c2bb` carries #214 over #328/#213 and #322. Second parent `54ae04dec57373c79ff3ac908d663cccc32a0d90` is the prior #213/#325 rehearsal and carries reviewed #325/`917a01f47604f14b192eb70d52fbae18d2345313`.
- resolution: Keep #214's Settings pane routing and Account action dispatch. Take #325's extracted viewer core, UI and macOS adapter in place of the old viewer implementation. Keep the prior rehearsal's injected browser, status, row, incomplete and stale commands and its shared Checks presenter. Combine local workspace dependencies, lockfile entries and Swift source globs. Preserve both fixture entry routes.
- verification: Locked default and all-feature workspace tests, strict Clippy, formatting and architecture passed. The architecture checker reports 27 crates, 2 legacy components and zero violations. All 626 external lockfile records match the inputs. Direct manifest evaluation preserved production, synthetic render and signed-loopback source and dependency graphs. Synthetic native verification and its focus limits are recorded in the local task evidence. The earlier nested SwiftPM sandbox failure remains open for signed integration.
- seams for #216: At this point the former macOS root still owned the windows, launch wiring and reducer effect router. Backend code bound session authority, feature lifecycle and typed completion to the app. Feature hosts wired dashboard and Settings actions, notification catalog, viewer routing and scoped writes. The updater used an independent anonymous path. Reducing the native host and moving window composition remained separate work for #216.

### #216 Thin macOS host

- owner: `ipavlidakis`
- status: `blocked` on stock build and signed fixture verification
- base: `dca90beca8f22bdad860ecc15d2adb597182493d`
- local implementation: the composition Core owns the reducer and effects, the composition UI owns the GPUI windows and orchestration, and the macOS app owns the entry points and adapter construction. Native callbacks and backend completions have weak references to the explicitly passed composition state.
- verification: Rust 1.100.0 on macOS arm64. Locked workspace tests pass with default and all features (55 and 56 passed respectively, one ignored in each). Formatting, strict Clippy for both feature sets, and the dependency check pass. All 626 external lock records match the base. Direct manifest evaluation confirms the Swift entry glob is the sole change to production, render and signed-loopback wiring. The native static library exports `gh_macos_frontend_run`. Ten synthetic Dashboard, Settings and PR Checks frames match the exact base byte for byte in light and dark. Isolated fixture logs confirm Settings visibility, preference persistence, the scoped PR Checks read and the exact browser and Actions targets.
- portability follow-up: `d4b8cec56d6453a45c3c88442a8c516f1d7af472` limits the macOS adapter exception to PlatformCompositionUI. The architecture self-test rejects a PlatformCompositionCore dependency on the Dashboard macOS adapter and accepts the intended portable Core dependencies. The locked workspace check reports 28 crates and zero violations.
- open verification: full Tuist generation and build-and-run are blocked by the Storage-only resolver and nested SwiftPM sandbox constraints. The stock signed Dashboard, Settings and PR fixture journeys remain open. The background synthetic harness exercises native Settings routing with a fixture event. Foreground keyboard traversal and focus return remain unverified. Live VoiceOver is deferred.
- reconciliation: apply parallel Dashboard, Settings and PR redesign edits targeting the former macOS frontend crate to their moved files under `PlatformCompositionUI/src` or to the owning feature UI. Reconcile concurrent edits in `Project.swift` and the feature host interfaces with the new composition wiring.

### #217 Tokens, unified title bar and sidebar material

- owner: `ipavlidakis`
- status: `blocked`
- steps: #266–#270.
- verification: Rust 1.100.0 on arm64 passed workspace formatting, locked tests (44 passed, 1 ignored), locked Clippy with warnings denied for workspace and fixture targets, and the architecture check (6 crates, 2 legacy, 0 violations). A Storage-guarded direct native fixture compared light and dark Settings (820×621) and PR Checks and Files (1180×821) against landed main at matched content sizes. It exercised the opaque sidebar override, live window appearance, and Files at 860×600. AppKit reported a full-size content view and native close-button center 27 pt into the 52 pt row. Tab and Return selected GitHub in the earlier fixture. In the final fixture, Command-comma opened Settings, focus was intermittent, and the post-keyboard frame stayed on General. Instrumented clicks reached AppKit’s window-move API from both Settings title segments and from PR title text, the status chip, toolbar gaps, vertical padding, and the trailing inset. Adjacent interactive controls excluded drag requests. Double-clicks delegate to the native title-bar preference handler. The pinned GPUI blur uses an active visual-effect state and the shared sidebar tint stays constant across activation.
- acceptance blocker: #268 actual WindowServer movement and #269 foreground compositor material require task-owned WindowServer evidence. Verify native title-bar double-click preferences, traffic-light interaction, compositor material and native WebKit in foreground captures, the production GPUI accessibility subtree, reliable Settings keyboard traversal, and the integrated signed build. Live VoiceOver is deferred. WindowServer capture was unavailable in the fixture session. The direct fixture bypassed the previously failing nested SwiftPM sandbox and used synthetic backend responses.

### #218 Standard controls

- owner: `ipavlidakis`
- status: `done`
- steps: #271–#276.
- verification: The isolated `render-fixture` gallery captures light and dark. All 17 specimens are within 1 pt of the AppKit references. Checked normal, hover, pressed, focused and disabled buttons, the switch spring, four icon-only tooltips and selected and expanded states.
- verification: Tab and Shift-Tab traverse all 12 interactive targets in each appearance. Space and Return each activate the focused target. Left and Right change the selected segment. Disabled targets and read-only indicators stay outside the tab order. AccessKit reports roles, labels and applicable values and states. The owner deferred live VoiceOver.
- verification: Rust formatting, workspace and fixture Clippy, locked workspace tests (44 passed, 1 ignored), locked fixture tests (26 passed), architecture and the arm64 native fixture build pass. Tuist 4.158.2 drops the storage environment during Swift manifest evaluation. The write guard blocked generation, leaving the full Xcode app build unverified.
- verification: The light and dark fixture assertions passed again at `da9c400768d3111778a8f006f6153042b6091b16`. Direct Swift evaluation of both manifests under the Storage write guard emitted valid JSON with Tuist 4.158.2's ProjectDescription framework. Normal Tuist generation still failed with `permissionDenied` while evaluating `Tuist.swift`. The Xcode app build and launch check remain pending. A second hidden AppKit probe produced no enabled-state snapshot. Follow-up evidence is in AgentArtifacts run `other-6cb7a3b09efaf73a`.
- verification: Review follow-up checks all 12 individual Shift-Tab stops and wraparound in both appearances. At each stepper bound, the focused arrow retains its dispatch position, drops out of the tab order, exposes no AccessKit Click action, and ignores Space and Return. Tab and Shift-Tab move to the correct adjacent stops without a focus reset. The control still sets the AccessKit disabled flag. The GPUI debug tree does not serialize that flag. Native AppKit AXEnabled remains inconclusive, and live VoiceOver remains deferred. Rust formatting, locked workspace and fixture tests, both Clippy lanes, and architecture checks passed. The driver and traces are in AgentArtifacts run `other-6cb7a3b09efaf73a` (review files).
- verification: The second review follow-up verified upper and lower bounds in light and dark. When another control owns focus, pointer down and up on the disabled arrow leave that focus in place and dispatch no action. The GPUI debug tree reports neither Focus nor Click for that arrow. GPUI still registers focus for the already-focused arrow until traversal leaves it. Both traversal directions at both bounds and all 12 reverse stops passed again. Rust formatting, locked workspace and fixture tests, both Clippy lanes, architecture and the arm64 native fixture link passed. See the focus driver and logs in run `other-6cb7a3b09efaf73a`.
- notes: Base is #321 at `309474fa4fadcc6185dd3dbee0303a8efcdd980b`. Evidence is in AgentArtifacts run `other-21447c38ce1cb85b`. Surface adoption is scheduled in #221–#225. The pop-up control leaves menu presentation to its caller.


### #219 Native menus, text fields and icons

- owner: `ipavlidakis`
- status: `partial`
- steps: #277, #278, #279, #280, #281 and #282.
- base: `2ca9686751011c79ec20d0b2cc9d7fd71fdfef19` (#322).
- verification: Formatting, locked offline all-feature Clippy and tests (55 passed, 1 ignored), architecture check (11 crates, 2 legacy, 0 violations), unchanged external lockfile records, and Swift 6 type-checking of the AppKit adapters and both existing hosts passed.
- verification: Isolated GPUI windows passed in light and dark appearance. Native keyboard tracking selected enabled menu items, dismissed with Escape and restored the field responder. Tab and Shift-Tab traversed GPUI and AppKit boundaries. Typing and Command-A replacement delivered edits, both fields exposed their accessible names and text-field roles, and the SF Symbol rendered with appearance tint at 1× and 2×.
- follow-on: Integrate after #211 and reconcile the sibling foundation changes before signed product and surface verification. Keep #218's early service registration and #219's early symbol source registration before the first frame. The signed build, integrated window and menu visuals, and live VoiceOver remain release verification.
- review follow-up: The shared AppKit field adapter creates standalone fields and configures the search field owned by `NSSearchToolbarItem`. The toolbar item and viewer footer retain their own bindings and use AppKit focus inside their existing hosts. The GPUI mount owns its own native view and focus handle. The hidden AppKit fixture covers stale queued edits, equal echoes, selection retention, synthetic marked-text commit, detached toolbar item requests, and toolbar focus teardown.
- host delivery follow-up: A hidden fixture through the production Viewer ABI verified that authoritative query changes and footer hide invalidate queued search edits, while equal echoes preserve delivery. The actual Notifications toolbar verified final edits in the live pane, current query seeding for recreated items, detached item fencing, hide and reinsertion, and receiver replacement using a synthetic receiver.
- open acceptance: Production Dashboard menus remain inline pending #221. Menu placement relative to the invoking button, screen-edge overflow, repeated opens and closing the parent during nested tracking remain unverified. #282 uses the common native field adapter, with signed host integration and visual parity still pending. Live VoiceOver, keyboard clipboard routing and system IME testing are also pending.

### #220 Grouped forms, lists and scrollbars

- owner: `ipavlidakis`
- status: `blocked`
- steps: #283–#288 component implementation and synthetic gallery complete.
- verification: Rust 1.100.0 on arm64. Locked workspace tests (47 passed, 1 ignored), fixture tests (26 passed), workspace and fixture Clippy, formatting and architecture check pass. Matched light and dark native gallery captures exercise all six components at 720 × 560 points. Synthetic keyboard input verifies arrows, disclosure, Add and Remove. After keyboard removal of the last row, focus returns to the list, Tab moves forward and Shift-Tab returns to the list. The captured accessibility tree reports the selected visible option as the focused list's active descendant. The empty state labels Remove as unavailable and exposes no activation action. Tested close and reopen in the same fixture process. Stable row keys disambiguate duplicate labels across replacement, reorder and filtering. The native refresh regression keeps the selected key and visible rows when refreshing or filtering an item beyond the viewport. Filtering out the offscreen selection clears it and keeps the viewport near the same rows. Remove defers the owner callback until it can update the same window through its handle, including after last-row focus recovery.
- scrollbar evidence: In an overflowing 500-row list, pixel probes confirm a thumb under Always after 2.115 seconds idle, and confirm the thumb appears during movement and hides after 2.120 seconds under When Scrolling in both appearances. The thumb paints over the content and does not handle pointer input. Automatic policy across input devices and changes to preferences while running remain unverified.
- visual parity: Offscreen 720 × 560 Aqua and Dark Aqua AppKit comparisons cover sidebar, repository list and alternate table rows. Differences include row inset, inactive selection rendering and table stripe shape. Active-window selection and separate stock grouped form, disclosure, toolbar and scrollbar comparisons remain open.
- blocker: The 500-row list is virtualized and scrolled in the native fixture. The inactive debug window delivered about 30 GPUI callbacks per second in the scroll probe. The 60 fps acceptance criterion still needs a foreground presentation measurement in a session where taking focus will not disrupt the user. Live VoiceOver and integrated Tuist/Xcode checks remain outstanding.
- notes: #321 landed on main at `bcb8c9cd105a71f430992fdfaf4f51a06c620000` with the same tree as pinned head `e8895ca58226169ef60b15d20454b9630e1f1297`. Replaying the original candidate on landed main preserved its exact tree. Reconcile adjacent #218 exports and plan entries when combining the independent candidates. Fixture dispatch merged cleanly in the read-only review preview.

### #221 Dashboard

- owner: `ipavlidakis`
- status: `blocked` on remaining native and signed acceptance. Local review fixes are in `7d581b3c3bb80cd678a8901d996e0ae542a343c5`.
- steps: #289–#294.
- base: `4a383b01ff0e4f3c28e68ffd8d456b49e63ab22b`. Integrated exact #328 and #329 locally at baseline `2d09c71d500ba09aa8c9099afc1622aaf24219a1`.
- verification: Rust formatting, locked all-target/all-feature workspace check and Clippy, 49 passing Rust tests with one ignored, architecture check, scoped Tuist project manifest and standalone AppKit fixture build/link passed. Synthetic light/dark fixtures at 440 pt show the full stale warning and Retry, preserve stale rows, recover through keyboard and click, and show filtered and category-wide counts. AppKit exposes the warning and Retry. Native fixtures exercised Category, filter/clear, both sorts, More refresh, Settings, Quit, and synthetic Update → Settings General. Task-local keyboard input reopened a menu after Escape. Outside click dismissed the Dashboard and the status item reopened it. Quota fixtures show 3287 and zero. The wheel regression fix at `7b5f200415366247ff474d3a3d0f8b85cee32380` was verified with matched 440 × 620 captures. All 26 rows render during repeated task-local wheel traversal, the header and footer stay visible, and filter/clear reflows between one row and the bounded list. Stale and recovery keep the first visible fixture row and expanded Checks selection. Locked check, strict Clippy, 49 workspace tests with one ignored, architecture, and AppKit fixture link passed again. Prior route evidence covers check URL, pull request and review-comment actions.
- evidence: AgentArtifacts run `other-4ee5a84ec46c3e6f`, indexed in `Dashboard-221-evidence.md` and `Dashboard-221-review-evidence.md`. The latter links matched stale and recovery captures at 440 × 610 pt, natural-height captures, and AppKit accessibility, menu and long-list logs. `Dashboard-221-traversal-evidence.md` indexes the matched wheel captures, light/dark stale reflow, and anchor and accessibility evidence. Earlier Tuist generation left matching-time temp locks naming shared SwiftPM and DerivedData paths. The review run used manifest evaluation and did not rerun generation or modify shared caches.
- remaining: The snapshot contract lacks an authoritative Dashboard refresh time, aggregate check counts and unresolved-thread counts. The footer omits the refresh time, rows retain PR-relative ages, and compact checks retain the verdict and exact link. The Viewer retains failure context. Run/job hierarchy and disclosure styling and the mockup's More shortcut hints remain design deltas. Keep physical wheel and trackpad traversal, anchor precision and performance, native edge containment, hardware menu selection, cross-app focus restore, foreground material, live VoiceOver and the signed app open. The existing nested SwiftPM sandbox failure was not retried. #219 retains its native adapter acceptance.

### #293 Dashboard footer refresh time

- owner: `ipavlidakis-bot`
- status: `done`
- scope: Show the last completed listing refresh alongside the current counts and quota. Keep usable results and their refresh time through a failed refresh. This is the footer follow-up for #221.
- decision: Use the Rust scheduler's last successful listing publication for the active scope, including empty and partial results. Reuse the compact relative age and keep the footer's existing size and controls.
- verification: The owner approved visual source candidate `69cec73`. Matched synthetic light and dark states cover the fresh and stale dashboard, expanded checks and filtered recovery. Escape closed the fixture dashboard, and reopening preserved the filter and timestamp. The Developer ID-signed arm64 loopback `dashboard-footer` journey passed through an initial partial listing, a denied refresh that retained rows and time, successful retry, filtering and same-helper reconnect without a provider read. Tuist generation, render and signed Xcode builds, formatting, strict all-feature frontend Clippy, architecture and the default frontend workspace suite (113 passed, one ignored), Rust GitHub core (308) and bridge (44) passed.
- evidence: AgentArtifacts run `other-a981d64069bdbb33`, `results/dashboard-footer-evidence.md` and `logs/signed-dashboard-footer-review.log`.
- follow-up: The broader signed `restore` run advanced the timestamp but timed out in native category-menu automation. The all-feature workspace run failed the Viewer test `files_stamp_changes_when_a_delayed_summary_enables_line_comments`. Intel runtime and cross-app focus restore remain open. Live VoiceOver is outside this milestone's scope.

### Dashboard partial-access warning

- owner: `ipavlidakis-bot`
- status: `done`
- scope: Move the successful partial listing warning into the toolbar. Preserve accessible rows when a different repository is denied, and verify accessible rows across GraphQL pages, warning interaction and both appearances. Match the category picker to the 28 pt app mark and style it with matching glass and a solid fallback.

- verification: Signed arm64 loopback kept both accessible pull requests across a denied row and a second GraphQL page. The signed footer regression passed. Workspace tests (113 passed, one ignored), Rust GitHub core (309), bridge (44), strict Clippy and architecture check (29 crates, zero violations) passed.
- visual evidence: The synthetic light and dark captures show the leading warning, 28 pt category picker, solid fallback and stale Retry. A 440 × 138 pt empty dashboard showed the full IP-denial text on hover at the same size. Tab and Return revealed the warning, and Shift-Tab and Return opened the native category menu. The macOS accessibility tree exposed the complete warning and category selection. Evidence is indexed in `dashboard-toolbar-evidence.md` in AgentArtifacts run `other-a981d64069bdbb33`.
- visual approval: The owner approved the toolbar layout at `148966122f1f628d2420ba93d6c6d1ee445b908f` in the orchestrator thread.
- follow-up: The separate toolbar branch targets main after #355 lands. Live VoiceOver, native macOS 15, and native category-menu dismissal by automation remain unverified.

### GitHub header, activity filter and reviewers picker

- owner: feature/pr-header-sidebar
- status: done
- scope: Phase 1 of the GitHub header and sidebar. The page header shows the title, number, state, commit count and copyable branch names, with an inline title editor. The sidebar filters the timeline by activity and requests reviewers through the shared picker.
- verification: Formatting, the architecture check (29 crates, zero violations), strict all-feature Clippy and the default workspace suite (120 passed, one ignored) passed. The render fixture and the Developer ID-signed loopback built, and the `restore` and `large-reads` journeys passed. Synthetic light and dark captures at 1180x820 and 860x600 cover the editable, read-only, merged, picker, saving, uncertain, title editing and filtered states.
- follow-up: Live VoiceOver and input methods in the picker search field are not verified. A click inside the web page does not close the picker.
- notes: Phase 2 needs the metadata backend. It adds Assignees, Labels, Projects, Milestone and Development to the shared picker. It also adds reviewer removal, team names, code owners, and the base change and force push events. The filter row for those events appears when the backend sends them.

### Editable sidebar metadata

- owner: feature/pr-header-sidebar
- status: in_progress
- scope: Phase 2 of the GitHub header and sidebar. Reviewers and teams, Assignees, Labels, Projects with Status, Milestone and Development use the metadata backend. The activity filter counts base changes and force pushes.
- verification: Formatting, the architecture check (29 crates, zero violations), strict all-feature Clippy and the default workspace suite (142 passed, one ignored) passed. The render fixture and the Developer ID-signed loopback built. No window was opened, so the sidebar states and the Checks card are not checked by eye.
- follow-up: Captures of the new sidebar states, and the `restore` and `large-reads` journeys on this build, wait for a launch mode that does not take focus. Live VoiceOver is not verified.

### GitHub parity for dashboard rows and Conversation

- owner: `ipavlidakis`
- status: `in_progress` until the owner approves the visuals.
- scope: Add the toolbar refresh spinner, GitHub-style rows, All open, aligned repository headers, participants, sidebar lifecycle actions, the GitHub-style Conversation page and saved task list checkboxes. Drop the SwiftUI layout tests.
- verification: Formatting, strict all-feature Clippy, architecture check, frontend workspace, Rust GitHub core, Rust bridge and both Swift packages pass. Signed arm64 loopback journeys `dashboard-footer`, `dashboard-partial-access`, `large-reads` and `restore` pass. `restore` selects the category through a fixture command, so it no longer needs native menu automation. In the native render fixture, a checkbox click and a commit SHA copy work.
- follow-up: Two Swift reference tests in `AppControllerTests` that expect an update check also fail on main `d5d1956`. Reactions are read-only. Rows omit GitHub's task progress, association badge and assignee. Live VoiceOver remains unverified.

### Dashboard toolbar glass and table-row highlights

- owner: `ipavlidakis`
- status: `done` for the focused appearance candidate.
- base: `32c47624d63f41dcebb4b33f81ec5b245b0dc2b5`. Candidate source: `24a06008bdc04988b4b304468f22497efea275a8`.
- verification: Rust formatting, locked all-target/all-feature Clippy, locked workspace tests (82 passed, one ignored) and architecture checks (29 crates, zero violations). The synthetic AppKit fixture captured native panel and toolbar glass in light and dark at 440 × 474 pt. The PR Checks and grouped-list captures used matched before and after sizes. Dashboard natural height changed from 472 to 474 pt. AppKit reported a 106 × 30 pt toolbar group, three icons, filter tint state, pointer passthrough and decorative accessibility exclusion. The keyboard fixture reopened Filter with Return after native dismissal, then used Tab and Return to open Sort and More. Dismissal was observed for each.
- remaining: The row-edge hover probe was inconclusive. Live VoiceOver and signed-app verification remain open. Evidence is indexed in `Dashboard-appearance-evidence.md` in AgentArtifacts run `other-4ee5a84ec46c3e6f`.

### #226 Incremental Dashboard integration rehearsal

- owner: `ipavlidakis`
- status: `done` for the incremental local Dashboard baseline. #226 closure remains open.
- base: Reviewed #216 `694eea377bbd93c40194bf584538324a5bb2d74d` is the first-parent starting point and carries #213–215.
- ancestry and ports: #217 `11b2beb89756de03c1803e0474820ea40b6c5d71` entered at `8c5d14c1f369aca4484c55ebdb67233da9dc837d` (window, palette and feature chrome). #218 `233b43b90895a662da8730eba4af51d20815846a` entered at `007aa62fc1ec98b87fc6e6f53c53152c62a57741` (standard controls and gallery services). #219 `d237c60dcfd0bc133bbb68797784671b1a100638` entered at `5550c8ded66f411909f04505ab107ddbc51ef003` (native controls, Swift globs and search fences). #220 `863802cc1ffcc6c04d6143f169e4613196e21438` entered at `994d4c666ddf32f82d2fae2c36cab87818ca01ce` (grouped controls, scrollbars and fixture refresh). #221 `ffac04b52487a50be6f5856da6e267ec228d3caa` entered at `5dd78c78336e5200335fbb675c7c36b54f7cdfdc` (Dashboard, shared Checks, portable relative time and fixture commands).
- reconciliation: The moved host routes Dashboard, native controls and fixtures through PlatformCompositionUI and its existing composition instance. Dashboard uses a single list scroll owner and retains address-keyed expansions. The shared Checks presenter keeps full Viewer context and compact Dashboard rows. PlatformCompositionCore exposes the portable time helper from Models without taking a native dependency. The App entry, signed v2 and anonymous updater wiring retain the #216 boundary.
- verification: Offline locked metadata and all 626 source-bearing lock records match the pinned dependency graph. Formatting, strict all-target Clippy and tests pass in default and all-feature lanes (60 and 61 passed respectively, one ignored in each). The original architecture checker and its self-tests report 29 crates and zero violations. Direct Storage-guarded evaluation of production, render and signed-loopback manifests matches #216 except for the native design-system Swift glob. The production and render archives export the frontend entry. The standalone render fixture links AppKit adapters on arm64 with macOS 15.0 deployment.
- fixture scope: Inactive synthetic Dashboard fixtures exercised wheel traversal, filter/reflow, stale and recovery, native menu selection and reopening, updater-to-Settings, quota, and the exact Actions URL. Run `other-6b8fa245fc6f3f5f` contains captures, state traces and assertions. The stock Swift codec oracle remains blocked in guarded SwiftPM.
- remaining: The Settings rehearsal below records intake of #222/#223. Intake #224/#225 at their independently reviewed heads. Retain #331 as separate draft cache work. Full Tuist/Xcode build and signed journeys, Intel native link and execution, foreground wheel/menu/keyboard behavior, native edge containment, compositor material, cross-app focus restore and deferred live VoiceOver remain open. No release closure is recorded here.


### #226 Incremental Settings integration rehearsal

- owner: `ipavlidakis`
- status: `done` for the incremental local Settings baseline through #223. #226 closure remains open.
- base: Independently reviewed Dashboard integration `828bbc5cafc5549e0424502e2b7c2dd781511b6f` (tree `0dc127b0d74d6e687d35431005549e46a8171ba2`).
- review finding: Conversation and inline review comments use Foundation-localized relative dates through the macOS Viewer bridge again. Dashboard keeps the portable compact ages.
- ancestry and ports: Ported the reviewed first-parent range `8541c33c1641c8e81edf3306a2ef29f8edda65bd..dea55aa94a2a7e736021985a46e2590d6da47ea1`. The source range carries Settings presentation and pane selection, its fixture evidence, and the Check Now accessibility fix. The integration keeps the #216 feature extraction and puts the Settings host, fixture actions and updater routing in PlatformCompositionUI. General, GitHub and update rendering stay in their extracted feature crates. One Settings window routes sidebar selection and updater-to-General through the same transition, which removes the Notifications toolbar through the native host.
- verification: Offline locked metadata and the 626 source-bearing Cargo records matched the reviewed graph. Formatting, strict Clippy and workspace tests passed for default and all features (60 and 61 passed, with one ignored in each). Architecture and three guarded manifest lanes passed. The arm64 AppKit fixture linked the Rust entry and restored Viewer Swift ABI. Matched 820 × 621 light and dark captures cover General and GitHub, the host-zero account round trip, and the update offer. Synthetic Tab and Return exercised the Check for updates button, and native toolbar inspection confirmed that updater-to-General removed both Notifications controls. Dashboard fixtures repeated stale recovery, filter, quota and updater routing. See AgentArtifacts run `other-6b8fa245fc6f3f5f`, results `settings-222/evidence.md`. Original #222 evidence remains in run `other-fa7e1eef29e45dfc`.
- #223 ancestry and ports: Ported the reviewed first-parent range `91aae6a08e7a1ac2811a807a55a03419ce4da5d2..633518830d06f19d124b1cc0d8b00fa27be3c0c1` on top of #222 checkpoint `3a13ca4784c3d815da6dc3c91eb918a45a07a010`. The rehearsal base shares the integrated #219 changes. The port carries the feature reducers and UI, Settings Diagnostics, and the exact Swift toolbar. Native receiver, window, Remove ticket, request and edit fencing stay with the native toolbar and its Rust host in PlatformCompositionUI. Catalog completion uses the existing composition through a weak handle so an outstanding request cannot extend the shell lifetime.
- #223 verification: Workspace default and all-feature tests passed with 68 and 69 tests respectively, one ignored per lane. Offline locked metadata, all 626 pins, strict Clippy, formatting and the original architecture checker passed. Three guarded manifest graphs match the #222 checkpoint. The arm64 AppKit fixture links the Rust entry, localized Viewer bridge and native Notifications toolbar. Matched inactive light and dark captures exercise saved rows and pane return, stale native refresh rejection, fresh native refresh recovery, empty and seeded Diagnostics, keyboard update activation and Dashboard stale, recovery, filter, quota and Settings routing. See run `other-6b8fa245fc6f3f5f`, results `settings-223/evidence.md`.
- remaining: #224/#225 remain separate surface work. #331 remains separate cache work. The Settings codec oracle remains blocked by the nested SwiftPM sandbox. Foreground short-work-area geometry, material, focus and native accessibility, live VoiceOver, signed Xcode execution and Intel verification remain open.


### #226 Incremental Viewer integration rehearsal

- owner: `ipavlidakis`
- status: `done` for the incremental local Viewer rehearsal. #226 closure remains open.
- base: Reviewed Dashboard and Settings commit `c646666e6277ae24f515594d62b892f7592a7264` (tree `dd7b65650b0e1d7a7441a4863a0997e501163e60`).
- #224 provenance: Ported first-parent range `6e5ca7f521151d2639eb0cf4a2a338e28ab0be7e..2c2f7fa4324768664a7634a8697029bc227d54a2` at `b887aefb0542cf883b085a98b04664db19269636`. The UI source predecessor is `de4a5cfce55b54b0db583a5b66efe7afaaefe9ce`. Ported fixture and menu routing into PlatformCompositionUI and reused its existing composition. Shared Checks retains the compact Dashboard layout and exposes the reviewed status helpers for full Viewer rows and exact Actions details.
- #225 provenance: Ported first-parent range `be6a200c7633f6fcdeec68099dbcfbb3fb8ee961..e20b68c49ad474683cd2cb1910f0c318dfa4adcd` (source tree `408c29505e8e5778d7ecbb73a626ca5686bd7449`). The source base carries #224 and #220. The port carries the Files sidebar and native overlays, Conversation inspector, typed Actions details, and shared Checks recovery. The native Viewer keeps the Foundation date bridge, existing WebKit/Pierre resources, diff anchor and review sheet state, and the typed host boundary.
- verification: Offline locked metadata and all 626 source-bearing Cargo records matched the reviewed graph. Formatting, strict Clippy and tests passed in both workspace lanes (70 and 71 passed, one ignored per lane), with 29 crates and zero architecture violations. Production, render and signed-loopback manifest evaluations match the Settings checkpoint. Both frontend archives export the C entry, and the inactive arm64 fixture links the Viewer date and native control adapters. Matched light and dark captures cover one Viewer window across Checks, Conversation and Files, exact synthetic job detail, stale Checks and recovery in both surfaces, Files selection, and a fresh Checks request after head rotation. Dashboard and Settings fixture coverage is retained in run `other-6b8fa245fc6f3f5f`, results `viewer-225/evidence.md`.
- review follow-up: On integrated parent `07419fa2f675fe7a0f94c4a42f218dd0012361c3`, an inline Checks retry could loop against a stale cached Summary after a head change. The retry now waits for current Summary before requesting one first Checks page. Ordinary service failures still retry Checks alone. Ticket checks reject late responses and failed Summary leaves an explicit retry. The regression and inactive Checks and Conversation fixture evidence are in run `other-6b8fa245fc6f3f5f`, results `checks-recovery/evidence.md`. Toolbar overlap coverage verifies that a compatible in-flight Summary clears recovery before the first Checks page, while an older Summary keeps the scoped retry available without rereading Checks for the rejected head. Follow-up evidence is in `checks-recovery/overlap/evidence.md`. The reverse order is also covered. If Summary completes first and Checks reports the older head before any page has been accepted, an explicitly newer Summary ticket can confirm the cached head and authorize one first page. Evidence is in `checks-recovery/summary-first/evidence.md`.
- remaining: Actual WebKit/Pierre rendering, rendered anchors and review sheet focus remain open. The reviewed hidden renderer layout error remains a baseline limitation. Native keyboard/menu, short-work-area geometry, accessibility, live VoiceOver, Intel and signed production verification remain open. Authoritative workflow names, counts and duration still require typed source data. Keep #331 separate.

### Native Settings sidebar and stable window controls

- owner: `ipavlidakis`
- status: `blocked` for local native verification, with a source candidate ready for independent verification.
- base: `a8068fade120f6e56b249f22b11b767fa8a4e2fe`
- scope: AppKit Settings source list and stable native toolbar geometry across all four panes. Keep Rust pane navigation and Notifications routing.
- verification: Rust formatting, Swift syntax parsing, diff whitespace and the architecture check passed. The checkout inode differs from the AI Butler cache registration. The independent Settings review checkout will run the native fixture. Remaining gates include compilation, exact window-button rectangles across all four panes, matched light and dark captures, foreground focus and accessibility, macOS 15, and live VoiceOver.

### Pull request viewer toolbar and file actions

- owner: `ipavlidakis`
- status: `blocked` on remaining interaction and accessibility verification.
- base: `0ac415eac2e273ab3d4a13f01890d3e748f45b77`.
- scope: Make the leading sidebar toggle, trailing toolbar icons and in-content file actions easier to see and use. AppKit supplies toolbar glass on macOS 26+ with the established solid fallback. Existing viewer controls own their actions and focus.
- verification: Formatting, locked workspace check, strict Clippy for all targets and features, architecture checks, and four focused Rust tests passed. The arm64 AppKit fixture linked with a macOS 15 deployment target. Inactive light and dark Files fixtures exercised 1180 × 821 and 860 × 600, sidebar visibility, gear and Wrap, refresh, browser routing, and same-window navigation. The forced solid fixture omitted both glass groups. Native accessibility inspection confirmed file-action labels, viewed values and 32 pt targets. The renderer stopped after Refresh in both the matched baseline and candidate fixture.
- review verification: The foreground synthetic Files fixture confirmed a key and active window at both sizes after loading a long title, stable close-button geometry, window-targeted AppKit clicks that hid and restored the sidebar, handled GPUI Tab and Space, and Review summary focus at minimum size. Inactive file-action accessibility inspection confirmed native glass bezels in light and dark and rounded bezels in forced solid. Strict workspace Clippy passed after the fixes.
- SDK compatibility: GitHub's Xcode 16.4 build uses the macOS 15.5 SDK, which does not declare `NSGlassEffectView`. Swift compiles the glass view and button bezel with Xcode 26 or newer. Builds with the older toolchain retain the solid controls, and macOS 26 availability still gates the glass at runtime.
- capture verification: Foreground WindowServer PNGs in AgentArtifacts workspace `gh-orchestrator/f625f97740fb02b6`, run `other-980f9fe666a5cf3b`, `screenshots/native-ui/viewer-*.png`. The synthetic `fixture/project #1` Files window is 860 × 600 at 1×. Light baseline `0ac415eac2e273ab3d4a13f01890d3e748f45b77` is matched to light candidate `0445b81fab80dd0436fc06baa6b93d33884d5d7f`. Dark and forced-solid light captures use the same candidate and size. The light candidate shows a focus ring around the leading sidebar control. Capture logs report a key window in all four cases.
- main integration verification: With main at `c924c7bfdc3875beef7f394256a83d98b1784964`, workspace formatting, locked tests, strict Clippy for all targets, architecture checks, and the unsigned arm64 Tuist/Xcode build passed locally on Xcode 27.2. The CI Xcode 16.4 toolchain and Intel build were outside this local verification.
- follow-up: Full physical keyboard traversal, hover and pressed visuals, title-bar drag, live VoiceOver and a live system Reduce Transparency toggle remain unverified. Earlier fixture evidence is retained in run `other-ee8ccc98863e1cb9`, results `viewer-toolbar`.

### Viewer toolbar glass interaction

- owner: `ipavlidakis`
- status: `done` for the local fix and verification.
- base: `155e60f39397c0107cabed08fd121b1d37a8afe3`
- scope: Center toolbar symbols on first display and section changes. Draw complete hover, press, and keyboard focus outlines on the glass surface.
- verification: Locked workspace tests, strict Clippy for all targets and features, architecture checks, and both unsigned arm64 fixture builds passed. AppKit layout diagnostics reproduced clipped symbols in the 0.9.1 source on first layout. The fix centered all symbols and drew full outlines at first layout and after section changes.
- capture verification: Foreground `fixture/project #1` WindowServer captures on macOS 27.2.1 match the 0.9.1 baseline and light candidate at 1180 × 821 on first display and 860 × 600 for Files, Conversation, and Refresh hover and press. Dark and forced-solid candidate captures cover the same sizes. In light and dark the focus outline appeared on keyboard focus and returned after moving focus away and back. Captures are in AgentArtifacts run `other-c72aa67161c7222c`, under `screenshots/toolbar/followup-*.png`.
- verification gaps: Live VoiceOver, a system Reduce Transparency toggle, and full physical keyboard traversal remain open. Refresh reproduced the existing diff renderer error in both the baseline and candidate fixture.

### Files changed header actions

- owner: `ipavlidakis`
- status: `done` for the local fix and verification.
- base: `7a647e2ddbb1c8d1622a4abb41175a5d0ffa4bd7`
- scope: Verify full-row disclosure, independent Viewed and Comment actions, and the typed standalone file comment flow with compact synthetic fixtures.
- verification: In the foreground macOS 27.2.1 arm64 fixture at 860 × 600, the 28 pt action targets and the addition and deletion columns stayed aligned for long paths and 0, 1, and 4-digit counts. Clicking the counts and blank space toggled disclosure. Viewed waited for a fresh read, and a second check after uncertainty sent only a read. The separate file composer retained its body on rejection and checked for the original comment after a lost response. The Rust GitHub core and XPC bridge tests passed. Captures are under `screenshots/file-header/header-c-*.png` in the same AgentArtifacts run.

### Compact file-header counts

- owner: `ipavlidakis`
- status: `done` for the local fix and verification.
- base: `a982103672675f8ad9036ffa8faffc0202bbe66c`
- decision: Size both tabular counts to their displayed text, with a compact gap and a shared trailing edge beside the file actions.
- verification: Matched light captures at 860 × 600 show a 7–8 px visible gap for the four-digit and zero-count rows, with the same trailing edge and action targets in both rows. Synthetic clicks on the counts and blank space toggle disclosure. AppKit accessibility exposes the full path, counts and expanded state on the row, while Comment and Viewed remain separate actions. The arm64 fixture build, locked workspace tests and architecture checks passed. Evidence is under `results/pr339-count-spacing` in AgentArtifacts run `other-c72aa67161c7222c`. Live VoiceOver remains open.

### Pending inline review annotations

- owner: `ipavlidakis`
- status: `done` for the local fix and verification.
- scope: Show and remove the owning review draft's annotations on the current diff. Keep replacement and revision checks local to the viewer.
- verification: The foreground arm64 fixture at 860 × 600 showed Pending on old line 2 and new lines 3–4. Native Remove updated the open diff and the formal review sheet without a write. The replacement at the same range and the original draft after a head change both survived stale removal requests. Synthetic AppKit Tab reached both Remove buttons. Live VoiceOver remains open. Locked workspace tests, strict Clippy, formatting and architecture checks passed. See the `pending-review` captures and logs in AgentArtifacts run `other-c72aa67161c7222c`.

### Files Changed sidebar and review-window close

- owner: `ipavlidakis`
- status: `done`
- base: `32c47624d63f41dcebb4b33f81ec5b245b0dc2b5`
- scope: Synchronize file disclosure and sidebar indicators with confirmed Viewed changes, space the header title, resize the sidebar, update its native footer, and support Command-W in the pull-request window.
- decision: Keep the sidebar width within the viewer session and reserve space for the diff. Keep AppKit's search field and use native glass on supported systems. Route Close through AppKit on the active viewer window and leave its attached sheet in charge of modal input.
- verification: Locked workspace tests, strict Clippy, architecture and renderer reproducibility checks, Tuist generation, and the unsigned arm64 Xcode build passed. The native fixture verified a rejected Viewed change, cached diff expansion, independent comment action, search and filter keyboard behavior, and closing only the active viewer from WebKit or the search field while preserving an attached review sheet and draft. Matched captures at 1180 × 821 and 860 × 600 cover the sidebar at default and dragged widths, dark appearance, and forced solid controls. See `files-sidebar` in AgentArtifacts run `other-c72aa67161c7222c`. Live VoiceOver, macOS 15, and Intel were outside this fixture run.

### Viewer regressions in 0.9.3

- owner: `ipavlidakis`
- status: `done`
- base: `afc1877df21cb4a9c35d3cbd89e61a91399d2c92`
- scope: Fix Viewed confirmation during partial reads, native search focus and editing, and the missing Checks sidebar toggle. Compare the 0.9.3 and candidate viewers with the same synthetic data.
- verification: The signed arm64 loopback builds exercised native Viewed clicks through the bundled XPC service and typed GitHub adapters. With the Summary read failing, mark and unmark updated the sidebar count, eye and disclosure after confirmation. A pending click sent no duplicate write, and a failed confirmation recovered through a read-only retry. A changed base revision blocked the write and refreshed the catalog. At 1180 × 821 and 860 × 600, the light and dark native UI fixtures exercised search focus, typing, filtering, clearing and keyboard traversal, plus Checks sidebar visibility across tabs. Matched PNGs and logs live under `pr093` in AgentArtifacts run `other-c72aa67161c7222c`. Locked workspace, Rust GitHub core and XPC bridge tests, frontend format and Clippy, architecture checks, Tuist generation and arm64 Xcode builds passed. Live GitHub writes, VoiceOver and hands-on Intel/macOS 15 UI were outside the fixture run.

### Prefetch the Viewer file catalog

- owner: `Codex`
- status: `done`
- scope: Start the Files changed catalog once the Viewer knows the canonical pull request and revision. Reuse the result across tabs, keep patches and file review details on demand, and scope retries and cancellation to the Viewer.
- verification: The locked default Rust workspace suite, strict Clippy, formatting, architecture checks, Tuist generation and Developer ID-signed arm64 loopback builds passed. With a 101-file synthetic PR, the baseline started the catalog at Files selection. The candidate loaded the first 100 rows in Conversation, reused an in-flight read when selected early, retried a failed prefetch on selection, and started a fresh read after closing and reopening a Viewer with a pending catalog. Patches began on Files selection and repeat tab switches sent no duplicate catalog or patch requests. Tab and Right Arrow exercised the native section selector. Traces and matched light-mode PNGs are in AgentArtifacts run `other-0286962b5d7525ff`.
- follow-up: The optional all-features suite hit the existing `files_stamp_changes_when_a_delayed_summary_enables_line_comments` failure reproduced on upstream `8bda4e5`. Live VoiceOver, dark appearance, Intel and production signing and launch are outside this fixture run. The signed loopback app substituted for `build_and_run.sh --verify` to preserve the resident app.

### Apply confirmed Viewed writes immediately

- owner: `Codex`
- status: `done`
- decision: A mutation receipt that matches the current pull request and diff confirms the Viewed change. Use a fresh catalog read to recover when the receipt is uncertain.
- scope: Update the sidebar eye, viewed count, and diff disclosure from the same confirmed state.
- verification: In the signed arm64 native loopback, the previous build left the file expanded and the sidebar unchanged after a successful mark followed by a catalog 403. The candidate collapsed the file, displayed the sidebar eye, and incremented the count without requesting a catalog refresh. Unmark restored the expanded file and count. An uncertain receipt recovered through a read-only retry. The run used synthetic GitHub data and native clicks with a failing Summary read. Matched captures and traces are in AgentArtifacts run `other-980f9fe666a5cf3b`. Focused Rust tests, formatting, architecture checks, Tuist generation and the signed Xcode fixture build passed.

### Keep Viewed state consistent through file refreshes

- owner: `Codex`
- status: `done`
- scope: Preserve confirmed Viewed changes during a same-revision catalog refresh and show failed changes in Files changed.
- verification: The signed arm64 native loopback verified that mark collapses the diff and adds the sidebar eye and count, and unmark reverses all three. It also verified the error banner and read-only retry when GitHub's response could not confirm the write. Captures and network traces are in AgentArtifacts run `other-980f9fe666a5cf3b`, under `pr093/verified-partial-1798323007324827000`. A reducer regression verified that stale pages from an overlapping catalog refresh preserve the confirmed change. The native run did not reproduce that overlap. The focused core tests, UI compile check, formatting and architecture checks passed. Live GitHub and VoiceOver were outside the fixture run.

### Viewer reliability and support diagnostics

- owner: `Codex`
- status: `done`
- scope: Diagnose Viewed preflight and mutation failures, prevent Conversation rows from overlapping, make failed Files changed reads recoverable in context, and let users share a redacted diagnostic report.
- verification: The signed arm64 loopback exercised HTTP 200 GraphQL Viewed denial and rejection, confirmed Viewed collapse and sidebar state, 63-file diff retry after HTTP 503, and Conversation layout on initial display and resize. A separate native WebKit fixture reproduced the original overlap and verified row replacement. The support fixture opened and cancelled the native panel, wrote a redacted file using a simulated Save acceptance, and verified the issue composer URL with browser launch intercepted. The Rust workspace, GitHub core and bridge tests, frontend Clippy, architecture and signed Xcode build passed.
- follow-up: Live company failures, manual save acceptance, and VoiceOver remain unverified. The Developer ID fixture runs outside the App Sandbox.

### Export Viewed app events for support

- owner: `Codex`
- status: `done`
- issue: [#346](https://github.com/ipavlidakis/gh-orchestrator/issues/346)
- scope: Add a bounded current-session app timeline to the local diagnostics report, with allowlisted Viewed decisions and outcomes from the GPUI frontend and signed helper.
- verification: The signed arm64 loopback exported distinct chronological events for HTTP 200 GraphQL preflight denial and mutation rejection. It also covered mutation HTTP 403, a lost POST reply, failed confirmation and read-only recovery, a matching receipt, and a stale preflight that blocked the POST. Save cancellation and simulated acceptance exercised local export, and the fixture asserted that sensitive markers are absent. Default workspace tests (91 passed, one ignored), bridge tests (33 passed), strict all-feature Clippy, formatting and architecture checks passed. The all-feature run repeated the base failure in `files_stamp_changes_when_a_delayed_summary_enables_line_comments` and passed with that one test filtered. See the redacted report and native run under AgentArtifacts run `other-cc103c1f6b0b6d9e`.
- follow-up: Manual Save activation, live VoiceOver, and the actual whitelisted-IP repository and VPN are unverified. Keep #346 open.

### Explain why GitHub denied a Viewed change

- owner: `ipavlidakis`
- status: `done`
- issue: [#346](https://github.com/ipavlidakis/gh-orchestrator/issues/346)
- scope: Classify the Viewed GraphQL denial as an OAuth app restriction, SAML, IP allow list or other access denial. Keep GitHub's error code. Show the matching guidance in the viewer, open GitHub's page for the configured OAuth app from an OAuth restriction, and record the reason, code and validated request ID in the diagnostics timeline.
- decision: GitHub reports the OAuth app restriction only in the error message, so the helper matches one narrow phrase and falls back to the general denial. The text stays inside the helper. The viewer names the organization from the pull request address. Unknown reasons across XPC become the general denial. The request ID is recorded only for a rejected mutation, as 1 to 64 hexadecimal or colon characters.
- verification: The signed arm64 loopback marked a file Viewed against each denial and showed the four messages. The OAuth action opened the configured client's URL by click, and by Tab and Space. The banner was checked at 1180 x 820 and 860 x 600 in light and dark. The saved report held each reason, code and request ID, without organization, repository, path or message text. GitHub core (318), bridge (34), default workspace (98 passed, one ignored) and Swift viewer wire tests (8) passed, as did strict Clippy, formatting, the architecture check and the signed arm64 Debug production build. The all-feature run repeated the existing failure in `files_stamp_changes_when_a_delayed_summary_enables_line_comments`. Evidence is in AgentArtifacts run `claude-369401a1f34097be`.
- follow-up: A live restricted organization, SAML, IP allow list and VoiceOver are unverified. Keep #346 open.

### GitHub review controls in the pull request window

- owner: `ipavlidakis`
- status: `done`
- scope: Viewed checkbox, draft and ready actions, comment deletion, GitHub-style inline comments and review panel, sticky file headers, no file Comment button, and the gap below an expanded repository header.
- decision: Deletion uses `viewerDidAuthor` and `viewerCanDelete` from GitHub, never the login. Both new writes use the existing single-write flow, so an uncertain result gets a read-only check and is never sent again. Avatars load from GitHub's image hosts in a separate session without cookies or credentials.
- verification: On macOS 27.2 arm64 with synthetic data, 113 workspace tests, the GitHub core and bridge tests, both Swift packages, strict Clippy with and without the rendering fixture, formatting and the architecture check passed, as did the universal Release build. The signed Files, Conversation, fresh-read, lifecycle, metadata, comment-review and integrated lanes passed. The signed viewer-writes lane fails the same way on `f6289e3`. With the same Apple Development signing, the Swift reference app tests had 14 failures on this branch and 17 on `f6289e3`, and all 14 also fail there. The rendering fixture covered each control in light and dark: one write for two presses, the restored state after a denial, comment deletion with success and failure, both draft changes, and pending comments kept after Escape and submitted once. Evidence is in AgentArtifacts run `claude-6c88066270410d39`.
- follow-up: Owner approval of the screenshots. The controls have not run against GitHub, and VoiceOver and Intel execution are unverified. The app no longer posts file-level comments. A review that is already pending on GitHub is not modelled.

### Repository search on large accounts and adding by name

- owner: `ipavlidakis`
- status: `done`
- scope: Let the Settings and Insights reads accept large GitHub pages, let the Notifications search add a repository by its `owner/name`, and fix the Manual Recovery link.
- decision: A Settings read carries its own wire tag with a 4 MiB response bound. Every other read keeps the 256 KiB bound. Typing `owner/name` offers one row without a request. Configure sends one `GET /repos/{owner}/{name}` with the 256 KiB bound and saves GitHub's spelling only on success. A changed query, a closed pane or a new session drops a late reply. GitHub-wide search stays out of scope. The architecture check rejects a link in shipped Rust source to a file that is missing from the repository.
- verification: With the old bounds the new bridge tests reproduced the size-limit error. The GitHub core, bridge and workspace tests, strict Clippy with default and all features, formatting and the architecture check passed. The signed integrated and settings lanes passed. The signed arm64 loopback found a repository on a second page of about 340 KB after a real Retry click, and covered an offered, held, missing, SAML-denied and added repository in light and dark. Evidence is in AgentArtifacts run `claude-2972fb2d700cd416`.
- follow-up: The next entry raises the dashboard and viewer read bounds. Discovery reads its pages in sequence inside one 15-second exchange, so an account with thousands of repositories can time out. The `restore` loopback journey stops at the category menu click on `fe6e45e` as well. VoiceOver, a live restricted organization and Intel execution are unverified.

### Load large pull requests and busy commits

- owner: `ipavlidakis`
- status: `done`
- scope: Let the viewer's Files changed, Conversation and Checks pages, the dashboard check details and the notification job pages accept large GitHub responses.
- decision: Each read uses one of three response bounds, and the transport, decoder and host agree on it. Ordinary reads keep 256 KiB. Reads of up to 100 complete GitHub objects use 4 MiB, which generalizes the Settings event. Patch pages use 8 MiB with their own event, and the patch decoder drops from 32 MiB to match. The largest measured patch page is 0.8 MB and a full run page is about 1.4 MB. Writes, their confirmations, logs and the account check are unchanged.
- verification: On `f6289e3` new bridge tests failed for a 775 KB patch page and for viewer and dashboard pages of 256 KiB plus one byte. The GitHub core (308), bridge (44) and workspace (103, one ignored) tests, strict Clippy with default and all features, formatting and the architecture check passed. The tests cover each bound and one byte above it. The signed integrated and dashboard details lanes loaded pages above 256 KiB after an oversized page failed, including a 1.3 MB patch page. The signed arm64 loopback `large-reads` journey showed the size-limit message, then loaded 30 jobs, a diff on two patch pages, Checks and Conversation. The universal Release build passed strict signature verification. The viewer-writes lane fails on `f6289e3` as well. Evidence is in AgentArtifacts run `claude-b01f92ea19c2075e`.
- follow-up: The job pages that a workflow rerun checks before its write keep 256 KiB, so a run with many jobs can still refuse a rerun. Notification listings with long review comments also keep 256 KiB. A review comment above 65,535 bytes cannot cross the dashboard details encoding. Live large pull requests, VoiceOver and Intel execution are unverified.

### Merge status and Comments in the pull request window

- owner: `ipavlidakis`
- status: `in_progress`
- scope: A Merge status view with a toolbar button, a Comments view, and four counted sections that fit the 860 pt minimum width.
- decision: The views use the existing signed merge write and the existing single-write flow. A merge is confirmed in the review sheet. It binds to the head and base that the viewer saw. A later read that shows an open pull request does not settle an uncertain merge, so it is never sent again. A merge refused before it is sent has its own typed reason, so it is neither uncertain nor an unreadable response. GitHub's API names neither the conflicting files nor the unmet branch rules, so the view does not guess them.
- verification: On macOS 27 arm64 with synthetic data, the workspace tests, strict Clippy with all features, formatting, the architecture check and the fixture build passed. Fixture captures cover each merge state, the confirmation, sending, merged and uncertain steps, and Comments with and without rows, in light and dark at 1180 × 820 and 860 × 600. Tab reached the controls of both views in reading order. A bridge test covers the merge refusal code and the uncertain result after a started request. Evidence is in AgentArtifacts run `claude-7df8614db1dd4798`.
- follow-up: The signed `restore` and `large-reads` journeys, captures of the corrected focus ring on menu buttons, the refused merge message, the toolbar without a sidebar toggle and the prominent sheet button, opening a thread from Comments, VoiceOver and Intel are unverified. The signed merge request has no commit title or message and refuses merge queues, so the sheet states that GitHub uses its defaults and queues open GitHub.

### Status card in Conversation

- owner: `ipavlidakis`
- status: `in_progress`
- scope: One card below the title of Conversation with the merge state, one action, and tiles for Checks, Comments and Approvals.
- decision: The card is part of the conversation page, because that page draws the title and the description. Core builds its text, counts and action from the same functions as Merge status, so there is no second admission rule. An update of the card alone does not send or rebuild the timeline rows.
- verification: On macOS 27 arm64 with synthetic data, the workspace tests, strict Clippy with all features, formatting, the architecture check and the fixture build passed. Quiet-mode captures cover ready, pending checks, blocked, conflicts, draft, merged, read-only and empty bars in light and dark, and 860 × 600. In the page, the focus moves through the state, the action, the method menu and the two tiles in that order, and stays on the method menu after a choice. Evidence is in AgentArtifacts run `claude-7df8614db1dd4798`.
- follow-up: The open method menu, hover, VoiceOver and Intel need real focus or hardware and are unverified.

### Pull request toolbar and Command-R

- owner: `ipavlidakis`
- status: `done`
- scope: The toolbar loses its Refresh and Open on GitHub buttons. Command-R refreshes the window, the repository and number open GitHub, and Review shows only in Files changed.
- decision: The diff page keeps one file object for each collapsed header, because Pierre stops when an equal new object replaces a prepared one. `script/pr-diff/check.swift` covers this. Files changed shows no Merge status button. A refresh reloads every section that has data, because the status card in Conversation reads all of them. The native host catches Command-R, because WebKit and native fields take keys before GPUI. A View menu lists the shortcut. A failed read keeps the earlier data, and the error row, the tile and the announcement report it.
- verification: On macOS 27 arm64 with synthetic data, the workspace, bridge and RustGitHubCore tests, strict Clippy with all features, formatting, the architecture check and the fixture build passed. In quiet mode, real key events in the review sheet, in the web page and in each section gave one set of reads for three presses, kept the review draft and the page focus, and did not reload the page. A refresh before Files changed opens, and repeated refreshes inside it, no longer stop the diff renderer. Evidence is in AgentArtifacts run `claude-7df8614db1dd4798`.
- follow-up: A click on the GitHub link or the menu item, Command-R in a native text field, VoiceOver and Intel are unverified.

### Pull request metadata backend

- owner: `ipavlidakis`
- status: `done` for the reads, writes and wire contract. The sidebar UI is a separate task.
- scope: The summary carries assignees, labels, milestone, linked issues, permissions and activity counts. Separate reads return project items, review requests with teams, and paged labels, milestones, projects and teams. Writes cover reviewers, assignees, labels, milestone, project membership and project Status. The timeline shows base changes and force pushes with both ends.
- decisions: Each write reads GitHub first, refuses a value that changed since it was shown, sends one mutation, and reads once more after an ambiguous reply. A token without the `project` or `read:org` scope gives its own error on those operations only. Reviewer changes are sent as additions and removals, so a stale window keeps other people's requests. Requesting reviewers now needs the triage role, as on GitHub, instead of edit access.
- verification: Rust core, bridge and frontend tests, strict all-feature Clippy, the architecture check, formatting, GitHubCore tests, the XPC wire tests, the signed viewer fixtures and the signed `restore` and `large-reads` journeys passed on arm64. The signed metadata fixture covers each new read and write through the bundled helper. `BundledRustViewerWriteFixtureTests` still expects two error values from before #347.
- review fixes: A repeated first page cancels and replaces the pending read. A team that code review assignment replaced confirms a write reply, but stays uncertain in a later read. A hidden reviewer, assignee or label stops a change that would drop it. The summary asks for no organization or team fields.
- follow-up: Project reads and writes ran against synthetic replies and the public schema only, because no available token has the `project` scope.

### Native diff in Files changed

- owner: `ipavlidakis`
- status: `in_review`
- scope: A view of all file diffs, drawn with the pinned GPUI. It has file headers, line numbers, hunk separators, changed words, syntax colours, the Viewed control, collapse, comment cards, line comments, copy and side by side. Line wrap is removed; the app never stored that setting.
- build: Each build shows the native view, since 2026-12-28 by request of the owner. There is no switch and no web diff.
- replacement: The native view becomes the only one, in this order: comment cards (done), comments on lines and drafts (done), text selection and copy (done), side by side (done), links to a file, line or range (done), keyboard and accessibility structure (done), then removal of the web diff (done).
- removal: `PRDiff.js`, `PRDiff.html`, their licence file, `script/pr-diff`, the diff half of `ViewerDocument`, its overlays and headers, and the fixtures for them are gone. Conversation keeps its web page. The Swift reference app loaded the same files, so its Files changed shows "The bundled diff renderer is missing." The toolkit proofs read the files from the Git history.
- differences from the web view: No line wrap, by decision. No context menu with Look Up, Translate and Services, and no Look Up by a force click. A selection of text stays in one file. A press on a file in the tree always moves its header to the top. Rust, Go and other files that had no colours now have them. In both views, the keyboard cannot select lines for a comment, and Tab reaches only the files and cards on the screen.
- comment cards: Recordings of the presented frames compared each card with the code beside it, with 336 cards. With pictures, no card was out of step in 14 recordings: 300, 3,000 and 20,000 points per second, jumps, a dragged scroll bar, and cards that collapse during a scroll. Without pictures, 11% to 53% of the changed frames were out of step, 8 points at 300 points per second and 65 at 3,000. The web view had 2% to 15%, 8 and 90 points. Median frame with cards: 13.3 ms.
- line comments: A press on a line number selects a line. A drag or a shift-click selects a range. The button beside the pointer comments on the range if it contains that line, and on the line if not. In the quiet fixture, a range on the old side was sent with its commit ids, a closed sheet kept its draft, a comment went into the pending review, and reply, resolve and the question before a delete worked from the cards.
- text: A drag, a double click, a triple click, a shift-click and Command-A select text of one file, and Command-C copies it without numbers and signs. A drag outside the view scrolls. A fixture run read each copy from its private pasteboard.
- links: A link scrolls to its file. With lines, it also selects them and puts the first one below the header. The target stays until its patch is read and the document is long enough, or until the reader scrolls. The quiet fixture opened a new line, an old range, a file and a line near the end.
- keyboard and accessibility: Tab goes from the diff to the header, Viewed, each control of the visible comment cards, and out again; Shift-Tab goes back. A focused control that scrolls away gives the focus back to the diff. The accessibility tree has one group for each visible file, with the header, the lines with kind and number, and the place of each card. A disabled Viewed says so. AccessKit hid each AppKit view of the viewer window, also the Conversation page and the file filter; `ViewerAccessibility` adds them. The quiet fixture sent AppKit key events and read the AppKit accessibility tree. VoiceOver itself was not run.
- panics: The Rust lexers are a translation of a WebAssembly module, and a fault in one is a panic. The release profile unwinds, so that a fault gives plain text and the app stays open. `end_on_panic` installs a hook that ends the app on each other panic before the stack unwinds, as `panic = "abort"` did. No panic can cross into C or Swift.
- verification: On macOS 27 arm64 with synthetic data: 182 workspace tests, 122 tests of the feature packages with default features, strict Clippy with default and with all features, formatting and the architecture check passed. All seven signed loopback journeys passed, with `large-reads` also under the quiet check. The production Release build for arm64 and x86_64 succeeded with an ad hoc signature and was not opened. The Swift reference tests compile. They were not run, because they take the focus. Quiet captures show Conversation and Files changed in light and dark. The lexers read 1.4 million source parts, 8 GB, without a panic. Evidence is in AgentArtifacts run `claude-6919572bdd2bc363`.
- measurements: Release fixture builds on an M4 Max at 75 Hz, medians of 7 runs. The web view was measured before its removal, the native view after it, before the last three small fixes. First line of the 186-file diff after a cold open: 225 ms web, 66 ms native. First colours of 50,000 changed lines: 482 ms, 138 ms. Worst frame after a jump in 50,000 lines: 43 ms, 13 ms. Median frame of a scripted steady scroll: 13 ms for both, the limit of the display. Memory of the app and WebKit at the end of the 186-file diff: 490 MB web. Native had 130 MB in the earlier series and 203 MB in the last one. The difference is 64 MB of released graphics buffers from the first drawing of the window, which macOS reclaims at once or later. The executable has 30.7 MB on arm64 and 30.4 MB on x86_64, which is 3.5 MB and 3.2 MB more than before. The removed web files had 4.9 MB.
- review of `6ba61f2`: Two independent reviews found no blocker and 14 smaller points, all changed. After a new head commit, the old text of a file stays in the view until the new text is there, but it takes no line selection and no comment, and a link waits for the new text. A line comment carries the text that the person saw, and the state refuses it if the current patch is different. Command-X, C, V, A and Z go to native text that has the focus, before the diff. A frame with a new size asks for one more frame. The view has tests with GPUI `test-support`, which is only a dev-dependency and adds no crate to `Cargo.lock`.
- follow-up: Scrolling with a real trackpad, VoiceOver, a 2x display and a run on Intel.

## Verification

Each structure issue proves "no change":

1. `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked` and `cargo test --workspace --locked` pass.
2. `python3 script/architecture_check.py` passes.
3. `tuist generate` and `./script/build_and_run.sh --verify` pass.
4. The resolved versions in `Cargo.lock` do not change.
5. The `render-fixture` captures match the captures from before the move.

Each design issue proves the look:

1. The worker captures a light and a dark PNG of each changed state with the `render-fixture` build.
2. The worker compares each PNG with its mockup and, for a control, with the AppKit capture.
3. The worker records keyboard results apart from the images.
4. Evidence follows [DESIGN.md](DESIGN.md#verifying-ui-changes).

## Shipping documentation follow-up

### Quiet mode for the UI fixtures

- owner: `ipavlidakis`
- status: `done`
- scope: Keep the render and loopback fixtures from taking focus on a shared Mac. `FrontendQuietMode.m` installs AppKit overrides before `main` under `FRONTEND_RENDER_FIXTURE`. `GHO_FRONTEND_FIXTURE_FOCUS=1` restores normal focus. Production compiles none of it.
- verification: `quiet_check.swift` passed on macOS 27.3 around the dashboard, Settings, viewer, review sheet, delete alert and menu commands, and around the signed `restore` and `large-reads` journeys. The fixture was never the frontmost app and never moved the pointer. Captures of covered windows showed current content.
- limits: Native menus, hover, the Dock icon, app activation, dismissal by a click in another app and VoiceOver need real focus. The normal-focus variable, XCUITest and the Swift reference app suite were not run.

### #314 Rust design contract

- owner: `ipavlidakis-bot`
- status: `done`
- verification: Checked the semantic palette, dimensions, chrome and surface guidance against the Rust components. Updated the canvas to the milestone reference.

### #315 Interaction patterns

- owner: `ipavlidakis-bot`
- status: `done`
- verification: Mapped shared controls and feature actions to the owning Rust code, native adapters and gallery screens in `UI_PATTERNS.md`.

### #316 Package architecture

- owner: `ipavlidakis-bot`
- status: `done`
- verification: Checked the five layers, signed runtime, separate toolchains and eight dependency rules against `Project.swift`, the crate manifests and the architecture checker.

### #317 App captures

- owner: `ipavlidakis-bot`
- status: `done`
- verification: Captured 12 matched light and dark pairs from the arm64 Rust render fixture at main `049315a` on macOS 27.2.1. Dashboard, native menus, Settings, PR windows and the GPUI control gallery use synthetic records. Replaced the UI images in the reference gallery and linked them from the README. The package diagram stays with the design history.

### #318 Collaboration and verification guidance

- owner: `ipavlidakis-bot`
- status: `done`
- verification: Updated the repo contract, current plan pointers and project skills for the active Rust layer paths and verification commands. No Markdown references remain to the removed frontend directory.

### #319 Milestone verification

- owner: `ipavlidakis-bot`
- status: `done` for the verification and evidence below.
- source: The gallery and fixture builds use shipping Rust source `049315a`. The documentation candidate has the same source, tests and lock file.
- verification: Formatting, strict all-feature Clippy, architecture (29 crates, zero violations), default Rust workspace (113 passed, one ignored), Rust GitHub core (309), Rust bridge (44) and both Swift packages (115 and 164) passed. Tuist generation and both the render and Developer ID-signed arm64 builds passed. The signed footer, two-page partial listing, repository search, repository by name, large reads and GitHub CLI journeys passed. The signed restoration journey passed when an accessibility action selected the native category entry after the script’s own menu click timed out.
- keyboard and accessibility: Native accessibility reported focus on the dashboard warning and category picker. Return revealed the full warning. In Settings, Tab visited Show Dock icon, Start at login and the Browser segment. In the viewer, Tab reached the section selector and Left and Right switched between Files and Checks while retaining focus. Live VoiceOver is outside the milestone scope.
- follow-up: The unassisted restoration journey still times out at the category-menu click. The all-feature workspace suite still fails the existing Viewer test `files_stamp_changes_when_a_delayed_summary_enables_line_comments`. Intel runtime and cross-app focus restore remain open. The bot received HTTP 403 when assigning the issue, so task ownership is recorded here.
- evidence: AgentArtifacts run `other-a981d64069bdbb33`, index `rust-documentation-evidence.md`. The reference gallery contains the 24 selected PNGs.

#### Open milestone issues

GitHub listed 101 closed and nine open issues in milestone 4 at verification. The issue state stays with the owner.

| Issue | Recorded follow-up |
| --- | --- |
| [#221](https://github.com/ipavlidakis/gh-orchestrator/issues/221) | Dashboard default and expanded captures, native menus, one-line failed job, footer and stale state are verified. Cross-app dismissal and focus restore, both native Sort paths and Quit still need a full interaction pass. The restoration scenario exercised Escape and Settings after selecting the category through accessibility. |
| [#226](https://github.com/ipavlidakis/gh-orchestrator/issues/226) | Design, patterns, architecture, current captures and guidance are in the documentation PR. Track the remaining verification under #319. |
| [#293](https://github.com/ipavlidakis/gh-orchestrator/issues/293) | #355 shipped the footer. The signed fixture and gallery cover refresh time, visible counts, quota, filtered and stale states. |
| [#314](https://github.com/ipavlidakis/gh-orchestrator/issues/314), [#315](https://github.com/ipavlidakis/gh-orchestrator/issues/315), [#316](https://github.com/ipavlidakis/gh-orchestrator/issues/316), [#317](https://github.com/ipavlidakis/gh-orchestrator/issues/317), [#318](https://github.com/ipavlidakis/gh-orchestrator/issues/318) | The design contract, interaction map, package architecture, 12 light and dark capture pairs and current project instructions are ready for review in the documentation PR. |
| [#319](https://github.com/ipavlidakis/gh-orchestrator/issues/319) | Default tests and six unassisted signed journeys pass. The assisted restoration result and the two inherited test issues are recorded above. |
