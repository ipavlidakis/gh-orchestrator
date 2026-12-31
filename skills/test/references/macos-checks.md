# macOS checks

Run from the repository root with task-owned artifact paths. Source the host’s artifact environment before the build. Keep one DerivedData and SwiftPM scratch folder per toolchain and platform in this checkout. The paths below use `xcode27-macos`. Substitute the active toolchain when it differs. Reuse these folders across schemes and verification lanes. Pick a fresh result bundle for each Xcode invocation.

## Rust packages

The root workspace uses Rust 1.100.0. RustGitHubCore and RustBackendBridge use Rust 1.91.1. Use the named Cargo toolchain or its pinned executable. Keep replaceable Cargo output in task-owned storage.

```bash
export MACOSX_DEPLOYMENT_TARGET=15.0
export CARGO_TARGET_DIR="$AGENT_WORKSPACE_ARTIFACTS/build/frontend-cargo"
cargo +1.100.0 fmt -- --check
cargo +1.100.0 test --locked --workspace
cargo +1.100.0 clippy --locked --workspace --all-targets --all-features -- -D warnings
python3 script/architecture_check.py

CARGO_TARGET_DIR="$AGENT_WORKSPACE_ARTIFACTS/build/backend-tests" \
  cargo +1.91.1 test --locked --manifest-path Packages/RustGitHubCore/Cargo.toml
CARGO_TARGET_DIR="$AGENT_WORKSPACE_ARTIFACTS/build/backend-tests" \
  cargo +1.91.1 test --locked --manifest-path XPC/RustBackendBridge/Cargo.toml
```

Use the relevant focused package or filter for iteration. Run the default workspace suite and the suite for the changed boundary before handoff. Record any all-feature test failure separately.

## macOS app

Use [BUILDING.md](../../../BUILDING.md) to prepare the production Rust archives and generate the shipping graph, or select a fixture profile below. Regenerate after manifest or source membership changes. Use the native macOS destination.

```bash
set -o pipefail
export TUIST_PACKAGE_RESOLUTION_BUILD_PATH="$AGENT_SWIFTPM_DIR/xcode27-macos"
tuist generate --no-open
run_id=$(uuidgen)
xcodebuild build -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator \
  -configuration Debug -destination 'platform=macOS' \
  -derivedDataPath "$AGENT_XCODE_DIR/xcode27-macos" \
  -resultBundlePath "$AGENT_RESULTS_DIR/app-$run_id.xcresult" 2>&1 | xcsift
```

Production startup and authenticated operation need the release graph and signing configured by the source build guide. The repository helper `./script/build_and_run.sh --verify` can stop matching app and build processes. Check process ownership before using it. It honors `DERIVED_DATA_PATH`. When the host requires result bundles, use the direct Xcode invocation and launch only the task-owned app. Use a render or signed loopback profile for credential-free UI and transport verification.

## Render fixture

Build the actual Rust UI with synthetic data. Use the native Rust target for the machine. The example uses Apple Silicon.

```bash
export MACOSX_DEPLOYMENT_TARGET=15.0
export CARGO_TARGET_DIR="$AGENT_WORKSPACE_ARTIFACTS/build/frontend-cargo"
export TUIST_PACKAGE_RESOLUTION_BUILD_PATH="$AGENT_SWIFTPM_DIR/xcode27-macos"
frontend_target=aarch64-apple-darwin
cargo +1.100.0 build --locked -p gh_macos_frontend --features render-fixture \
  --target "$frontend_target"
frontend_archive="$CARGO_TARGET_DIR/$frontend_target/debug"
TUIST_RUST_FRONTEND_DIR="$frontend_archive" TUIST_RUST_FRONTEND_RENDER_FIXTURE=1 \
  tuist generate --no-open
```

Run only the Debug `xcodebuild` invocation from [macOS app](#macos-app) against that generated workspace. Use a new result bundle and the same DerivedData. Launch the built executable with `GHO_FRONTEND_FIXTURE_DIRECTORY` set to a new absolute directory and `GHO_FRONTEND_FIXTURE_APPEARANCE` set to `light` or `dark`. Feed fixture commands through standard input. See [Dashboard and Settings commands](../../../Packages/PlatformComposition/PlatformCompositionUI/src/fixture.rs) and [Viewer commands](../../../Packages/PlatformComposition/PlatformCompositionUI/src/viewer/fixture.rs).

Both fixtures start in [quiet mode](#quiet-mode).

- Use `status`, `review`, `all-open` and `loading` for the dashboard. Use `checks` to open the first pull request's checks. Use `settings-shortcut` after opening the dashboard, then `account-pane`, `notifications-pane` or `diagnostics-pane`. Use `diagnostics-history` to seed synthetic requests.
- Use `windows-menu` to print the windows menu, which AppKit also shows in the Dock menu. `windows-menu <text>` then chooses the items with that text.
- Use `viewer-preference-in-app` followed by `open-viewer`, then `viewer-conversation`, `viewer-checks` or `viewer-files`. Use `viewer-tall` to show the whole sidebar.
- Set `GHO_FRONTEND_CONTROL_GALLERY=1` for the shared controls. Send `capture components` to write the sample PNG into the fixture directory.
- Capture the running task-owned window for native glass and menus. Match synthetic data, dimensions and appearance across comparisons. Keep task-only evidence in AgentArtifacts. Run all native focus and capture checks serially.
- Record keyboard and accessibility results separately from image comparisons. Include checked focus and activation paths, and identify any unverified dismissal or live assistive-technology behaviors.

### Quiet mode

The render and loopback fixtures do not take focus. The app never activates, has no Dock icon and never moves you to another Space. Its windows open behind every other app and let clicks pass through. The code is in [FrontendQuietMode.m](../../../Packages/Cores/Platform-macOS/FrontendQuietMode.m). A production build compiles none of it.

- No launch flag is necessary. The app prints `quiet mode on` to standard error.
- Set `GHO_FRONTEND_FIXTURE_FOCUS=1` for real focus, activation, Dock and menu checks. Agree a time with the person at the Mac first.
- Windows draw while they are covered. Wait two seconds after a command, then use `screencapture -x -o -l <window id> <file>`. The app prints dashboard and Settings window IDs. Send `viewer-report` for the viewer ID.
- The app treats one window as its key window, so focus rings, shortcuts and fixture keys work. macOS keeps the keyboard with the app in use.
- Native menus are not shown. The app prints `quiet menu not shown:` and the item titles. Capture an open menu with real focus.
- Copy commands write to a private pasteboard.
- Hover states, the Dock icon, app activation, dismissal by a click in another app, and VoiceOver also need real focus.

Put the check in front of any fixture command. It records the frontmost app and the pointer before, during and after the run. If the fixture takes focus, gets a Dock icon, covers the app in use or moves the pointer, the check stops the fixture and fails.

```bash
swift Tests/RustFrontendLoopback/quiet_check.swift "$fixture_app" <command that launches it>
```

## Signed loopback

Use the render-enabled frontend archive from the previous section and the Rust backend bridge archive built with 1.91.1. Follow [production packaging prerequisites](../../../BUILDING.md#prerequisites) for signing. Generate a separate profile with these flags, using the existing checkout-specific DerivedData and SwiftPM paths.

```bash
CARGO_TARGET_DIR="$AGENT_WORKSPACE_ARTIFACTS/build/rust-backend/cargo" \
  cargo +1.91.1 build --locked --release --manifest-path XPC/RustBackendBridge/Cargo.toml \
  --target "$frontend_target"
backend_archive="$AGENT_WORKSPACE_ARTIFACTS/build/rust-backend/cargo/$frontend_target/release"
TUIST_RUST_FRONTEND_DIR="$frontend_archive" TUIST_RUST_BACKEND_FIXTURE_DIR="$backend_archive" \
  TUIST_RUST_FRONTEND_LOOPBACK_FIXTURE=1 TUIST_RUST_BACKEND_RUNTIME=1 tuist generate --no-open
```

Use the native-architecture Release build with the configured Developer ID Application identity and matching team. In the single-architecture fixture, set `ARCHS` to that architecture and `ONLY_ACTIVE_ARCH=YES`. Use a unique result bundle. The fixture driver checks the app and XPC helper signatures, designated requirements, team and peer IDs.

```bash
python3 Tests/RustFrontendLoopback/run.py --direct --mode dashboard-footer \
  --bundle "$AGENT_XCODE_DIR/xcode27-macos/Build/Products/Release/GHOrchestrator.app" \
  --artifacts "$AGENT_RESULTS_DIR/dashboard-footer-$(uuidgen)"
```

Run the journeys named by the work order. The driver also covers dashboard partial access, GitHub CLI, repository search and addition, large reads and restoration. Use fake `gh`, a synthetic token, and a fresh output directory for each journey. Inspect the console result and the stored app log and transport trace.

## Swift reference tests

Use [BUILDING.md](../../../BUILDING.md#swift-reference-graph) to generate the explicit Swift reference graph for its app tests. If the task touches standalone packages, run each named package against the same checkout-specific platform scratch path.

```bash
set -o pipefail
swift test --package-path Packages/GHOrchestratorCore \
  --scratch-path "$AGENT_SWIFTPM_DIR/xcode27-macos" 2>&1 | xcsift
swift test --package-path Packages/GitHubCore \
  --scratch-path "$AGENT_SWIFTPM_DIR/xcode27-macos" 2>&1 | xcsift
```

Use a fresh result bundle for Xcode tests and inspect it with `xcrun xcresulttool get test-results summary --path <bundle>`. Add `-parallel-testing-enabled NO` for tests that share the desktop or native menu state.
