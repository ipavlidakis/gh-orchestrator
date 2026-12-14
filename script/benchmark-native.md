# Native backend benchmark

## Hosted model and traffic control

Source the checkout's artifact environment. Generate with no local OAuth file or client ID. Build once per revision on the measurement host. For the Release model lane, `ENABLE_TESTABILITY=YES` enables hosted `@testable` imports. The source exclusions omit a Debug-only Settings rendering suite and the design rendering suite that depends on its fixtures. Both arms use the same build configuration.

```bash
set -euo pipefail
derived="$AGENT_XCODE_DIR/control-release"
GH_ORCHESTRATOR_GITHUB_CLIENT_ID= mise exec tuist -- tuist generate --no-open
xcodebuild build-for-testing -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator \
    -configuration Release -destination "platform=macOS,arch=$(uname -m)" \
    -derivedDataPath "$derived" -resultBundlePath "$AGENT_RESULTS_DIR/control-build.xcresult" \
    -parallel-testing-enabled NO -only-testing:GHOrchestratorTests/GitHubRequestBaselineTests \
    ENABLE_TESTABILITY=YES 'EXCLUDED_SOURCE_FILE_NAMES=SettingsRenderingTests.swift DesignParityRenderingTests.swift' \
    CODE_SIGN_STYLE=Manual DEVELOPMENT_TEAM=UBW6JB7T2F 'CODE_SIGN_IDENTITY=Developer ID Application' \
    2>&1 | tee "$AGENT_LOG_DIR/control-build.log" | xcsift
codesign --verify --deep --strict --verbose=2 "$derived/Build/Products/Release/GHOrchestrator.app"

# Set reference to a retained 11-phase #41 JSONL trace from PLAN-backend.md.
set -- "$derived"/Build/Products/*.xctestrun
test "$#" -eq 1
arm="bash script/benchmark_native_arm.sh \"$1\" \"$derived\""
python3 script/benchmark_backends.py --lane control --format native --pairs 30 \
    --a "$arm" --b "$arm" --native-reference "$reference" \
    --output "$AGENT_RESULTS_DIR/hosted-model-control" --context "$measurement_conditions"
```

Record the exact build source, manifest and fixture digests, signing, toolchain, architecture, and host activity in the measurement context. Reserve a quiet run window before collecting controls. The wrapper requires an app with no configured OAuth client ID and seeds fresh settings with automatic updates and login registration disabled. The fixture injects its own transport and credentials. Each arm retains its Xcode result, full log, filtered output and summary, and exports fixture observations only after one test passes. The runner validates HTTP counts, operation, status, decoded bytes and ending synthetic quota per resource. Intermediate quota readings stay in the raw samples.

On timeout, the wrapper interrupts its Xcode job, gives it up to two seconds to exit and reaps it after escalation if needed. The arm log points to the partial Xcode output. Run `python3 script/test_benchmark_native_arm.py` on macOS to check cleanup with a stubborn mock and an unrelated process.

Use the larger arm p95 and the maximum absolute difference across pairs when proposing a repeatability envelope. The maximum is the worst difference observed in this run. Compare only the model and transport timings actually measured here.

## Product and distribution measurements

| Metric | Measurement boundary and retained evidence |
| --- | --- |
| Useful content | App monotonic markers from the action to the first presented 100-row dashboard, populated Conversation or rendered selected patch. Keep the completion time and the associated fixture assertion. |
| Cold and warm startup | Monotonic time spanning process launch and the first useful presented state. Start new app and service processes in both cases. Record which settings and persisted caches were seeded and which caches stayed in memory. |
| Recovery | Mark loss of the owned helper and the valid replacement state. Record executable identity and both service PIDs, zero extra requests for quiet reconnect with a valid snapshot, and no replay of a pending mutation. Recovery after helper death applies to XPC. |
| IPC | Count encoded inputs and outputs once at the app boundary. Keep directional bytes for hello, initial snapshot, steady operations and recovery. Document what the instrumentation excludes, including Foundation and Mach framing. |
| Physical footprint, CPU and wakeups | For equal idle, poll and expansion windows, retain `proc_pid_rusage` physical footprint samples and cumulative CPU and wakeup counters per owned process identity. Sum simultaneous footprint samples, take the peak of that sum, and difference the counters at window boundaries. Track the bundled service explicitly because launchd can launch it separately. Record any WebKit workers involved in rendering and the sampling interval. |
| Build and distribution | Use a separate clean Release archive, the same version, build, team, hardened Developer ID identity, arm64/x86_64 slices, and fixture-only OAuth plist input. Verify the input in the signed app. Use release packaging with a signed UDZO DMG before notarization for size comparisons. Record archive wall time, logical app and helper bytes, exact DMG file bytes, and signature and slice checks. |

Use the same fixture endpoints, delays, settings, and markers on both product arms. The hosted model results do not set budgets for presentation, startup, recovery, IPC, or process resources.

For the #49 local package specimens, use version `0.7.0` and build `67`. After Tuist generation and before archiving, set the same synthetic value in both generated app plists with `plutil -replace GitHubOAuthClientID -string fixture-size-only Derived/InfoPlists/GHOrchestrator-Info.plist`. Verify it again in the signed archive. The packaged app includes the embedded proof helper on the baseline revision, so report its size as part of the baseline total.

## Loopback fixture for the signed product probe

From the checkout's artifact environment, `bash script/backend-fixture/build.sh` builds the external fixture once and prints its executable path. The artifact includes the exact #41 transport source and DashboardParity response input used by the executable. Keep the executable at that path. `python3 script/backend-fixture/test_server.py "$fixture_server"` checks the HTTP behavior without launching the app.

```bash
fixture_server="$(bash script/backend-fixture/build.sh)"
python3 script/backend-fixture/run_arm.py --server "$fixture_server" \
    --app "$signed_probe_app" --mode in-process --output "$AGENT_RESULTS_DIR/product-arm-a"
```

The launcher verifies the signed `BackendNativeProbe` marker before spawning either process. It starts a fresh fixture at `http://127.0.0.1:<port>`, preserves app stdin for the command driver, and precreates the private event file. The app receives `CFFIXED_USER_HOME` pointing to the arm's fresh private `home` with `Library/Preferences`. `GH_BACKEND_PROBE_LAUNCH` reports the app and fixture PIDs, fixture URL, event path, and monotonic launch timestamp. The app writes readiness events independently. The launch record and both logs remain in the output directory.

Send the same HTTP method, path, query, body and conditional headers as the normal GitHub request, using `Authorization: Bearer fixture-token`. The fixture reuses #41's request routing, bodies, ETags, synthetic counters and 4 ms delay. Call `POST /__fixture/approve-first-pr` with that authorization and an empty body to advance the fixture before the changed poll. Its `204` response leaves the quota counters alone. Start a new server for each benchmark arm to reset the fixture state.
