# macOS checks

Run the commands from the repo root. Use the active Xcode toolchain and host-assigned output roots. On a host that uses AI Butler, initialize the run and source its `env.sh` before running these commands. On other hosts, set the three output-root variables to task-owned locations outside the checkout. Choose a fresh result bundle path for each run.

## Swift packages

Use `Packages/GHOrchestratorCore` for the current app's core, and `Packages/GitHubCore` for the standalone package. Choose the relevant package and check any integrated consumers when its public contract changes.

```bash
set -o pipefail
swift test --package-path Packages/GHOrchestratorCore \
  --scratch-path "$AGENT_SWIFTPM_DIR/gh-orchestrator-core" 2>&1 | xcsift
swift test --package-path Packages/GitHubCore \
  --scratch-path "$AGENT_SWIFTPM_DIR/github-core" 2>&1 | xcsift
```

Add `--filter` with the test or suite name for a focused run. Use the full affected suite where the plan or change calls for it.

## macOS app

Generate after a fresh checkout or when manifests, target wiring, or source membership change. If Tuist is managed by mise, activate it in the shell or run `mise exec tuist -- tuist generate --no-open`. Use the native macOS destination for this app.

```bash
set -o pipefail
tuist generate --no-open
xcodebuild test -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator \
  -destination 'platform=macOS' \
  -derivedDataPath "$AGENT_XCODE_DIR/gh-orchestrator" \
  -resultBundlePath "$AGENT_RESULTS_DIR/gh-orchestrator-tests.xcresult" 2>&1 | xcsift
```

Add `-only-testing:GHOrchestratorTests/<TestClass>` for a focused app run. Inspect the result with `xcrun xcresulttool get test-results summary --path <bundle>`.

Run native focus and capture fixtures serially with `-parallel-testing-enabled NO` so they share the desktop one host at a time. Use AppKit accessory activation when a fixture needs a key window. Inject a recording Dock controller in AppController tests so they can check Dock visibility requests without creating Dock items.

The repo launch check is `./script/build_and_run.sh --verify`. The helper stops matching app processes and removes stale workspace builds before launch. Check ownership before using it. It honors `DERIVED_DATA_PATH` and has no result-bundle option. On a host that requires a result bundle for every build, run `xcodebuild build` using the same workspace, scheme, destination, and output flags above. Use a fresh build result path. Launch the resulting Debug app in a session where it can be exercised without interrupting an existing instance. Verify the particular behavior separately from launch.

## UI evidence

- Run `DesignParityRenderingTests` for the popover and Settings surfaces. It writes fixture renders to `/tmp/gho-shots/`. Copy the relevant captures into the task's screenshot directory and distinguish them from stale output.
- Use `DashboardRenderingTests`, `SettingsRenderingTests`, `PRViewerTests`, or `PRDiffTests` for the relevant behavior. Use `PRViewerMarketingRenderingTests` when the requested surface is a PR viewer render.
- Check the affected window in the requested appearance and size. Include the flat Settings presentation where the change affects macOS 15 or Reduce Transparency. Observe keyboard, focus, and accessibility behavior as applicable.
- For a source build, the signed-out and OAuth-not-configured states can be exercised without a real token. Use an ignored `Config/GitHubOAuth.local.json` or `GH_ORCHESTRATOR_GITHUB_CLIENT_ID` if an authorized scenario needs device-flow login. Keep session credentials in Keychain.
