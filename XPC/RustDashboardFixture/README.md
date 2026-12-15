# Rust dashboard fixture

The fixture runs in the regular signing-gated XPC helper and uses the existing loopback-only transport. Rust returns one synthetic row. Swift validates and copies its values, loads the matching offline host row under its existing authenticated read policy, and uses that row's revision stamp for publication and lazy details. The fixture's review-requested category returns a typed rejection. Its observed category panics inside Rust and returns a typed unavailable result. The policy and follow-on boundary are recorded in [the backend plan](../../PLAN-backend.md).

Use the checkout's artifact environment and an installed `rustup`. From this directory, `rustup show` selects the pinned Rust compiler and both macOS targets. From the repository root, build and test with an Apple-issued signing identity:

```bash
set -euo pipefail
fixture="$AGENT_RUN_DIR/rust-dashboard-fixture"
derived="$AGENT_XCODE_DIR/rust-dashboard-hosted"
./script/build_rust_dashboard_fixture.sh "$fixture"
TUIST_RUST_DASHBOARD_FIXTURE_DIR="$fixture" tuist generate --no-open
xcodebuild build-for-testing -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator \
    -destination "platform=macOS,arch=$(uname -m)" \
    -derivedDataPath "$derived" \
    -resultBundlePath "$AGENT_RESULTS_DIR/rust-dashboard-hosted-build.xcresult" 2>&1 | xcsift
./script/verify_rust_dashboard_fixture.sh "$derived"/Build/Products/*.xctestrun "$derived"
```

The verifier supplies a private test home, an in-memory synthetic session and loopback responses drawn from #28. It sends a normal signed Mach request, waits for Swift's loopback read to arrive after Rust returns, and then cancels or changes the dashboard generation while the response is held. The same test resolves a Rust-backed row through the existing Swift review-comment operation.

Generate again without `TUIST_RUST_DASHBOARD_FIXTURE_DIR` for the regular Swift-only project. Use a separate DerivedData directory when comparing signed fixture and Swift-only builds. Only the fixture helper links the universal archive. The archive is a build input and stays outside the app bundle.
