# Building GHOrchestrator From Source

This guide covers local source builds for the menu-bar app. For signed DMG release packaging, use [RELEASING.md](RELEASING.md).

## Prerequisites

- macOS with Xcode installed
- Xcode command line tools available on `PATH`
- Tuist installed and available on `PATH`
- A GitHub OAuth app that has device flow enabled

GHOrchestrator targets macOS 15+. The production graph uses a Rust frontend and backend, with Swift platform adapters.

## 1. Configure GitHub OAuth

GHOrchestrator uses GitHub OAuth device flow. Source builds need a GitHub OAuth client ID before the app is generated or built. Without one, you can still sign in with an installed GitHub CLI.

Start from the committed example file:

```bash
cp Config/GitHubOAuth.local.example.json Config/GitHubOAuth.local.json
```

Edit `Config/GitHubOAuth.local.json` so it looks like:

```json
{
  "clientID": "YOUR_GITHUB_OAUTH_CLIENT_ID"
}
```

Notes:

- `Config/GitHubOAuth.local.json` is gitignored.
- Only the public `clientID` is required for device flow.
- If you prefer, you can use `GH_ORCHESTRATOR_GITHUB_CLIENT_ID` as a build-time fallback, but the local JSON file is the primary repo workflow.
- If the app later reports that OAuth is not configured, regenerate the workspace after fixing the local config.

Useful GitHub links already used by the app:

- OAuth app registration: `https://github.com/settings/applications/new`
- OAuth app docs: `https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps`

## 2. Generate the Workspace

The checked-in manifests are the source of truth. The generated `.xcworkspace` and `.xcodeproj` are gitignored.

```bash
tuist generate --no-open
```

Re-run generation whenever `Project.swift`, `Workspace.swift`, or package wiring changes. The default source graph uses the same Rust-only admission as the Release graph. Without a bridge archive, the helper offers no Rust capabilities.

The GPUI frontend build uses Rust **1.100.0**, pinned in the root `rust-toolchain.toml`. The backend bridge builder selects Rust **1.91.1** from the bridge directory and needs both macOS targets, `aarch64-apple-darwin` and `x86_64-apple-darwin`.

Set the archive directory to an absolute path. This example uses the artifact environment's absolute workspace directory. Keep the variable exported in the shell that runs the build helper, since the helper can regenerate the workspace.

```bash
export TUIST_RUST_BACKEND_RELEASE_DIR="${AGENT_WORKSPACE_ARTIFACTS:?Set this to an absolute artifact directory}/build/rust-backend"
./script/build_rust_backend_bridge.sh "$TUIST_RUST_BACKEND_RELEASE_DIR"
tuist generate --no-open
```

Authenticated calls require an app and helper signed for the configured team. See the [backend verification lanes](App/Sources/Backend/RustFrontendBridge/README.md#rust-only-production-graph) for production membership, signing, and the explicit reference graph.

## 3. Build and Run

The repo includes a helper that generates the workspace when needed, kills stale workspace-scoped `xcodebuild` processes, builds the app, stops a currently running app instance, and launches the new build.

```bash
./script/build_and_run.sh
```

Other supported modes:

```bash
./script/build_and_run.sh --verify
./script/build_and_run.sh --logs
./script/build_and_run.sh --telemetry
./script/build_and_run.sh --debug
```

What they do:

- `--verify`: launch the built app and confirm the process starts
- `--logs`: launch the app and stream app process logs
- `--telemetry`: launch the app and stream unified logging for the app subsystem
- `--debug`: launch the built executable under LLDB

## 4. First Launch

After the app starts:

1. Open Settings from the menu bar.
2. In `GitHub`, choose `Sign in with GitHub`, or `Use GitHub CLI Account` if `gh` is signed in to github.com.
3. Approve the one-time device code in your browser.

Authored and review-requested pull requests appear automatically after sign-in. Search for repositories in **Settings → Notifications** to configure repository alerts.

The dashboard refreshes on the configured polling interval whether the menu is hidden or visible. Opening the menu does not force an automatic refresh.

## 5. Verification

### Production Rust graph

Build the [Rust bridge archive](#2-generate-the-workspace) and run
`./script/build_and_run.sh --verify` with `TUIST_RUST_BACKEND_RELEASE_DIR` still
exported to check startup. Use the
[production verification lanes](App/Sources/Backend/RustFrontendBridge/README.md#verification-lanes)
for signed admission and shipping link and signature checks.

### Swift reference graph

Generate the explicit Swift reference graph before running its package and app
tests. Use a separate verification run from the production graph.
`TUIST_LEGACY_BACKEND_REFERENCE=1` and `TUIST_RUST_BACKEND_RELEASE_DIR` are
mutually exclusive. Regenerate with the production archive after reference testing
to return to the production graph.

```bash
env -u TUIST_RUST_BACKEND_RELEASE_DIR TUIST_LEGACY_BACKEND_REFERENCE=1 tuist generate --no-open
swift test --package-path Packages/GHOrchestratorCore
swift test --package-path Packages/GitHubCore
xcodebuild test \
  -workspace GHOrchestrator.xcworkspace \
  -scheme GHOrchestrator \
  -destination 'platform=macOS' \
  -derivedDataPath DerivedData
```

Run the tests for each package you change. Run the app tests when app behavior or wiring changes.

## 6. Troubleshooting

### "OAuth not configured"

- Confirm `Config/GitHubOAuth.local.json` exists and contains a non-empty `clientID`.
- Regenerate the workspace after adding or changing the file:

```bash
tuist generate --no-open
```

### Device flow errors during sign-in

- Make sure the GitHub OAuth app has device flow enabled.
- Confirm the configured client ID belongs to the OAuth app you expect.

### Build or test commands appear stuck

- Re-run `./script/build_and_run.sh` or the explicit build/test command.
- The helper script already clears stale `xcodebuild` processes for this workspace before building, which fixes the common local stall this repo has seen.

### Manifest changes do not appear in Xcode

- Regenerate the workspace with `tuist generate --no-open`.

## Related Docs

- Repo overview: [README.md](README.md)
- Release packaging: [RELEASING.md](RELEASING.md)
