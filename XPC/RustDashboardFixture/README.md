# Rust dashboard listing fixture

The signing-gated XPC helper uses the Rust dashboard adapter only in the compile-gated fixture build. It accepts a sealed synthetic session and loopback HTTP. The hosted parity test links the same archive and Swift adapter and replays all of #28 with its injected transport.

Swift owns the shared GraphQL search document, variables, authenticated request and response policy, and page I/O. It decodes the existing GraphQL envelope and DTOs, validates repository addresses, classifies accepted error paths, and passes raw status strings and row presence to Rust. Rust decides whether to follow the cursor, rejects invalid paging and access rows, retains the first occurrence of each address, and interprets review, mergeability, head availability and check rollup. Swift attaches the decoded metadata and scoped warnings to selected rows, sorts repository groups, and issues each revision from the pinned credential lease and read coordinator. Existing Swift details and writes use those revisions directly.

Rust owns a request-local listing state. Swift defers its destruction on every exit. Each synchronous call borrows input rows, UTF-8 views into a caller-owned arena, and an output slot for each row. Neither side retains these buffers. Rust stores its own copies of deduplication keys and cursors. The bridge bounds a page to 100 rows and 1 MiB of text inputs, keys and cursors to 4 KiB each, and a listing to 1,000 unique matches and 1,000 pages. Rust returns explicit statuses and catches unwinding panics. Swift checks task cancellation around projection, revalidates the lease before publication, and uses the existing XPC generation and reference fences.

Source the checkout's artifact environment and make the pinned Rust 1.91.1 toolchain and both Darwin targets available through `rustup`. From the repository root, build and test with an Apple-issued signing identity.

```bash
set -euo pipefail
fixture="$AGENT_RUN_DIR/rust-dashboard-fixture"
derived="$AGENT_XCODE_DIR/rust-dashboard-hosted"
(cd XPC/RustDashboardFixture && cargo test --frozen --target-dir "$AGENT_RUN_DIR/rust-tests")
./script/build_rust_dashboard_fixture.sh "$fixture"
TUIST_RUST_DASHBOARD_FIXTURE_DIR="$fixture" tuist generate --no-open
xcodebuild build-for-testing -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator \
    -destination "platform=macOS,arch=$(uname -m)" \
    -derivedDataPath "$derived" \
    -resultBundlePath "$AGENT_RESULTS_DIR/rust-dashboard-hosted-build.xcresult" 2>&1 | xcsift
./script/verify_rust_dashboard_fixture.sh "$derived"/Build/Products/*.xctestrun "$derived"
```

The verifier creates a private test home, runs the signed bundled Mach fixture, and submits the Rust hosted parity output to the #28 comparator. The Mach fixture checks a separate helper process, partial access, explicit cancellation, interruption, scope replacement and account retirement while HTTP is held. It verifies lazy Swift comments, one fixture job rerun and a configured typed throttle. The hosted signed cadence test runs both adapters through the shared runtime. It verifies last-good rows on throttle, zero HTTP on a tick before eligibility, and fresh rows on the normal tick after eligibility. The signed cold and warm 100-row reads each use two listing-only requests.

Generate again without `TUIST_RUST_DASHBOARD_FIXTURE_DIR` for the regular Swift-only project. Use a separate DerivedData directory when comparing signed fixture and Swift-only builds. The Rust archive stays outside the app bundle. The fixture links it into the helper and the hosted test bundle. Deployment and selection are part of #31.
