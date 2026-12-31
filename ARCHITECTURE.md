# Architecture

GHOrchestrator 0.9 ships one Rust frontend and one signed Rust GitHub runtime on macOS 15+ for Apple Silicon and Intel. [Project.swift](Project.swift) defines the shipping app and its bundled XPC service. The [cutover plan](PLAN-rust-frontend.md#runtime-and-platform-boundary) records release and fallback decisions.

## Frontend layers

Read the table from top to bottom. A workspace dependency can stay in its layer or point down, subject to the feature and platform rules below.

| Layer | Location | Owns |
| --- | --- | --- |
| Application | [`Applications/macOS/GHOrchestrator`](Applications/macOS/GHOrchestrator) | The Swift entry point, Rust static library entry, app launch credential and native host wiring. |
| Application (Linux, Windows) | [`Applications/desktop`](Applications/desktop), [`Applications/linux`](Applications/linux/GHOrchestrator), [`Applications/windows`](Applications/windows/GHOrchestrator) | The shared normal-window shell and backend host wiring, and one thin entry for each system. |
| Composition | [`Packages/PlatformComposition`](Packages/PlatformComposition) | `PlatformCompositionCore` combines feature reducers and describes typed effects. `PlatformCompositionUI` dispatches effects, hosts macOS adapters and owns GPUI windows, navigation and key bindings. |
| Features | [`Packages/Features`](Packages/Features) | Dashboard, Checks, Account, Settings, Notifications, Pull Request and Updater. `FeatureCore` holds rules and state. `FeatureUI` holds GPUI views. A feature uses a `-macOS` crate for its AppKit, WebKit or system-service adapter when needed. In the pull request window, GPUI draws the Conversation and Files changed with its comment cards. AppKit supplies the sheets, the delete alert, menus and the file list footer. |
| Shared UI | [`Packages/SharedUI`](Packages/SharedUI) | `DesignSystemUI` provides palette, tokens, controls, lists and window chrome. `DesignSystemUI-macOS` hosts native menus, fields, sidebar and icon rendering. |
| Cores | [`Packages/Cores`](Packages/Cores) | `Models`, `Settings` and `Presentation` hold portable values, serialization and presentation models. `Backend` and `Platform` define typed ports and wire values. Their `-macOS` counterparts implement the bridge and system integration. |

A GPUI control emits a typed intention. An owning feature or the composition reducer updates its state and describes effects, which the composition host dispatches. Native callbacks and backend completions return through typed events. Feature views read the resulting model. The same separation keeps domain rules portable and leaves the macOS and backend boundaries testable with fixtures.

## Signed GitHub runtime

- [FrontendMain.swift](Applications/macOS/GHOrchestrator/Swift/FrontendMain.swift) wires the app host and calls the Rust frontend entry point. The [Swift frontend bridge](App/Sources/Backend/RustFrontendBridge) and [Rust Backend-macOS adapter](Packages/Cores/Backend-macOS) carry typed operations between the Rust UI side and the app’s XPC client.
- The [signed XPC listener](XPC/Service/BackendXPCListener.swift) and [session broker](App/Sources/Backend/SessionControl/XPCSessionBroker.swift) establish the typed v2 boundary. Swift owns the signing and session checks, bounded HTTP transport and codecs inside the service. [`RustBackendRuntime`](XPC/Service/RustBackendRuntime.swift) bridges into the linked Rust library.
- [`XPC/RustBackendBridge`](XPC/RustBackendBridge) hosts authenticated feature work, scheduling, revisions and replay. [`Packages/RustGitHubCore`](Packages/RustGitHubCore) owns GitHub request and response policy. Use injected endpoints, transport, credentials and time for core fixtures.
- The installed GitHub CLI is the credential source. The token stays in the private session in memory. Public release reads use the independent anonymous updater path, with installation primitives in the macOS adapter.
- The SwiftUI app and earlier Swift authenticated runtimes are retained for explicitly selected reference and parity graphs. Some Swift files under `App/Sources` supply active system services and XPC plumbing. Check the source globs in [Project.swift](Project.swift) when changing either graph.

## Dependency and source rules

[architecture_check.py](script/architecture_check.py) checks the root Cargo workspace in CI. It verifies its own rule cases, repository paths linked from Rust source, and that the [portable workflow](.github/workflows/portable.yml) tests each portable crate. A platform crate is a `-macOS`, `-linux` or `-windows` crate, or an application crate under `Applications/macOS`, `Applications/linux` or `Applications/windows`.

1. No workspace dependency points into a higher layer.
2. Cores, FeatureCore and PlatformCompositionCore have no direct or transitive GPUI dependency.
3. Put native FFI and unsafe Rust in a platform crate. Start the remaining crate roots with `#![forbid(unsafe_code)]`.
4. Only platform crates of the same operating system and the explicit PlatformCompositionUI adapter host can depend on a platform crate.
5. A feature may depend on crates in the same feature and on another feature’s Core.
6. A FeatureUI crate may also use the shared `ChecksFeatureUI` and `AccountFeatureUI` allowlist. Check the rule before adding another FeatureUI dependency.
7. Reviewers enforce the thin Application boundary. Keep feature reducers and views in the lower layers.
8. Keep workspace Rust source files at or below 500 lines. The checker has an exceptions table and the shipping workspace currently uses none.

The root [frontend toolchain](rust-toolchain.toml) pins Rust 1.100.0. The backend [bridge](XPC/RustBackendBridge/rust-toolchain.toml) and [core](Packages/RustGitHubCore/rust-toolchain.toml) are separately pinned to Rust 1.91.1. Use the [macOS checks](skills/test/references/macos-checks.md) for generation, test and signed fixture commands. The [redesign plan](PLAN-gpui-redesign.md#dependency-rules) records how the package rules were adopted.
