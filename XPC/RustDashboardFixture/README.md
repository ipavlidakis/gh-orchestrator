# Rust dashboard development builds and fixture

The signing-gated XPC helper can use the Rust dashboard adapter in an explicitly generated development build. Swift is the default dashboard engine. The hosted parity test links the same archive and Swift adapter and replays all of #28 with its injected transport.

Swift owns the shared GraphQL search document, variables, authenticated request and response policy, and page I/O. It decodes the existing GraphQL envelope and DTOs, validates repository addresses, classifies accepted error paths, and passes raw status strings and row presence to Rust. Rust decides whether to follow the cursor, rejects invalid paging and access rows, retains the first occurrence of each address, and interprets review, mergeability, head availability and check rollup. Swift attaches the decoded metadata and scoped warnings to selected rows, sorts repository groups, and issues each revision from the pinned credential lease and read coordinator. Existing Swift details and writes use those revisions directly.

Rust owns a request-local listing state. Swift defers its destruction on every exit. Each synchronous call borrows input rows, UTF-8 views into a caller-owned arena, and an output slot for each row. Neither side retains these buffers. Rust stores its own copies of deduplication keys and cursors. The bridge bounds a page to 100 rows and 1 MiB of text inputs, keys and cursors to 4 KiB each, and a listing to 1,000 unique matches and 1,000 pages. Rust returns explicit statuses and catches unwinding panics. Swift checks task cancellation around projection, revalidates the lease before publication, and uses the existing XPC generation and reference fences.

## Enable the local development build

Source the checkout's artifact environment and make the pinned Rust 1.91.1 toolchain and both Darwin targets available through `rustup`. From the repository root, build with an Apple-issued signing identity for the app and its bundled helper.

```bash
archive="$AGENT_RUN_DIR/rust-dashboard"
./script/build_rust_dashboard_fixture.sh "$archive"
TUIST_RUST_DASHBOARD_DEV_DIR="$archive" tuist generate --no-open
xcodebuild build -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator \
    -destination "platform=macOS,arch=$(uname -m)" \
    -derivedDataPath "$AGENT_XCODE_DIR/rust-dashboard-dev" \
    -resultBundlePath "$AGENT_RESULTS_DIR/rust-dashboard-dev.xcresult" 2>&1 | xcsift
```

Quit the development instance before changing the selector. Launch that signed app executable with:

```bash
app="$AGENT_XCODE_DIR/rust-dashboard-dev/Build/Products/Debug/GHOrchestrator.app"
GH_ORCHESTRATOR_BACKEND=xpc GH_ORCHESTRATOR_DASHBOARD_ENGINE=rust \
    "$app/Contents/MacOS/GHOrchestrator"
```

The app samples its environment at launch and carries the choice in the encrypted session installation on each new signed XPC connection. Both engines use the existing authenticated Swift service and the same session, scheduler and GitHub read policy. Previously saved sessions and the backend setting continue to work. A lost helper is reconnected through the existing recovery path. Wait for the dashboard to recover before retrying an action. If an interrupted write has an uncertain outcome, check its result before submitting another write.

To roll back inside XPC, quit the development instance and relaunch with `GH_ORCHESTRATOR_BACKEND=xpc GH_ORCHESTRATOR_DASHBOARD_ENGINE=swift`. Omitting the engine also selects Swift. Use `GH_ORCHESTRATOR_BACKEND=in-process` on restart for the existing in-process rollback. Generate with `TUIST_LEGACY_BACKEND_REFERENCE=1` for the standalone Swift reference graph. The release packaging script clears these generation inputs.

## Signed offline verification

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
    -resultBundlePath "$AGENT_RESULTS_DIR/rust-dashboard-hosted-build.xcresult" \
    'LD_RUNPATH_SEARCH_PATHS=$(inherited) @executable_path/../Frameworks' 2>&1 | xcsift
./script/verify_rust_dashboard_fixture.sh "$derived"/Build/Products/*.xctestrun "$derived"
```

The verifier creates a private test home, runs the signed bundled Mach fixture, and submits the Rust hosted parity output to the #28 comparator. The Mach fixture checks both engines in a separate helper process. It covers partial access, cancellation, interruption, scope replacement, account retirement, Swift details and uncertain write reconciliation. Rust also exercises the configured typed throttle. The hosted cadence test verifies last-good rows on throttle, zero HTTP before eligibility, and fresh rows on the next eligible tick. The signed cold and warm 100-row reads each use two listing-only requests.

For the native UI, generate with `TUIST_RUST_DASHBOARD_DEV_DIR` and `TUIST_BACKEND_NATIVE_PROBE=1` and use the [existing signed product launcher](../../script/benchmark-native.md#loopback-fixture-for-the-signed-product-probe). The probe uses an in-memory synthetic session and private settings and accepts only the configured loopback fixture. Run both arms from the same signed bundle with `--mode xpc`, setting `GH_ORCHESTRATOR_DASHBOARD_ENGINE=swift` or `rust` before invoking the launcher. Each selected listing request's fixture start record includes `dashboardEngine` and `requestSHA256`. These identify the executed adapter and exact request body digest. The existing peer, dashboard, window, and traffic markers remain available.

Keep the native probe, hosted fixture, and Swift-only builds in separate DerivedData directories. The archive stays outside the bundle. Inspect the signed app and nested helper architectures and minimum macOS versions separately from recording the machine, OS and architecture on which they executed.

## Replay the decoded 100-row fixture

Use the pinned toolchain and source the checkout's artifact environment before running these commands from the repository root.

```bash
set -euo pipefail
export DASHBOARD_PARITY_FIXTURE_PATH="$PWD/Packages/GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity"
replay="$AGENT_RESULTS_DIR/dashboard-replay"
XPC/RustDashboardFixture/Replay/build.sh "$replay" 2>&1 | tee "${replay}-build.log"
"$replay/dashboard-replay" > "$replay/timing.csv"
"$replay/dashboard-replay" decode > "$replay/decode-timing.csv"
"$replay/dashboard-replay" heap > "$replay/live-heap.csv"
DASHBOARD_PARITY_REPORT=1 "$replay/dashboard-replay" | tee "$replay/parity.log"
sed -n 's/^DASHBOARD_PARITY //p' "$replay/parity.log" > "$replay/parity.jsonl"
./script/verify_dashboard_parity.sh "$replay/parity.jsonl"
```

The command-line replay builds with Swift `-O` and Cargo `--release` on the host architecture. Both arms process the same two decoded 50-row pages. Each iteration creates fresh request-local projection state and checks or consumes the selections from both pages. The Swift reference uses the production snapshot mapper, including its intermediate snapshot values. The shared decode sample covers JSON, DTO and replay input construction. It excludes transport and authentication. The benchmark excludes XPC, host-side listing assembly, revision publication and UI. The signed verifier above covers the bundled path.

The `decode` mode records wall, user CPU and system CPU time for the shared interval, the production typed decode and page assembly from predecoded DTOs. The typed JSON control reads the same date strings and returns a constant `Date`. Subtract its time from production typed decode to estimate ISO-8601 parsing cost. The companion date array and its JSON control exercise the exact strings requested by the DTOs with minimal JSON and DTO work. The date array changes formatter amortization because it decodes all values in one response. Each sample repeats the two-page workload or the corresponding date array 16 times. An optional count after `decode` selects the number of samples.

The CSV records batch totals in nanoseconds. Divide by the iteration count to compare 100-row listings. The unsplit Swift and Rust samples include a shared result checksum and request cleanup, with paired batch order alternating after warmup. The instrumented Rust pass times state creation and destruction, packing including output allocation, the C call including pointer setup, and selection conversion. The unsplit total also accounts for deallocation and harness costs outside the split intervals. `consume_only` and `clock_pair` bound measurement overhead. CPU totals come from process user and system time. The separate heap pass measures net live blocks and bytes. Short-lived allocations and allocator overhead outside that occupancy are outside its scope.
