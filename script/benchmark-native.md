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

Send the same HTTP method, path, query, body and conditional headers as the normal GitHub request, using `Authorization: Bearer fixture-token`. The fixture reuses #41's request routing, bodies, ETags, synthetic counters and 4 ms delay. Successful fixture responses preserve the reference cache headers so GitHubCore can reuse validators while the signed probe disables URLSession caching. Call `POST /__fixture/approve-first-pr` with that authorization and an empty body to advance the fixture before the changed poll. Its `204` response leaves the quota counters alone. Control and error responses use `Cache-Control: no-store`. Start a new server for each benchmark arm to reset the fixture state.

## Native product runner and replay

`script/backend-product/run_product.py` drives the signed product probe through the #66 launcher and also replays its raw artifacts. Build the collector and the diagnostic fixture once, outside measurement time. Use the same signed bundle, fixture binary, collector and profile for the two matched modes. The original #66 binary predates the required request diagnostics.

```bash
xcrun clang -std=c17 -D_DARWIN_C_SOURCE -Wall -Wextra -Werror -O2 -dynamiclib \
    script/backend-product/proc_rusage.c -o "$AGENT_RESULTS_DIR/proc_rusage.dylib"
xcrun clang -std=c17 -D_DARWIN_C_SOURCE -Wall -Wextra -Werror -O2 \
    script/backend-product/test_proc_rusage.c -o "$AGENT_RESULTS_DIR/test_proc_rusage"
"$AGENT_RESULTS_DIR/test_proc_rusage"
fixture_server="$(bash script/backend-fixture/build.sh)"
PYTHONDONTWRITEBYTECODE=1 python3 script/backend-fixture/test_server.py "$fixture_server"
PYTHONDONTWRITEBYTECODE=1 python3 script/backend-product/test_product.py \
    --collector "$AGENT_RESULTS_DIR/proc_rusage.dylib" --server "$fixture_server" \
    --output "$AGENT_RESULTS_DIR/product-mock"
```

Prepare a pin JSON from the verified signed probe handoff. Set `probeSource` and `probeTree` to the build source commit and tree, and set `appSHA256`, `serviceSHA256` and `serverSHA256` to the SHA-256 digests of the app executable, bundled helper executable and prebuilt fixture server. Use the signed probe from a task-owned path. Both app/helper carry `BACKEND_NATIVE_PROBE` and the app plist carries the signed Boolean `BackendNativeProbe` marker. The launcher checks the signature and creates a fresh `CFFIXED_USER_HOME`. The runner checks the signed probe's `fixtureGuard` endpoint, redirects policy, profile path, and 15-second poll interval. Its fixture peer/diagnostic assertions also apply to replay.

Example smoke profile, where `idle` follows the first useful dashboard and ends well before the first scheduled poll. Save it as a JSON artifact.

```json
{
  "startupCondition": "fresh",
  "cadenceMs": 100,
  "actionTimeoutMs": 15000,
  "steps": [
    {"scenario": "startup"},
    {"name": "idle", "durationMs": 1000, "httpRequests": 0},
    {"name": "expansion", "durationMs": 2500, "actions": [
      {"scenario": "conversation", "command": "conversation"}
    ]}
  ]
}
```

```bash
PYTHONDONTWRITEBYTECODE=1 python3 script/backend-product/run_product.py run \
    --app "$signed_probe_app" --server "$fixture_server" --mode in-process \
    --collector "$AGENT_RESULTS_DIR/proc_rusage.dylib" --pin "$pin_json" --profile "$profile_json" \
    --output "$AGENT_RESULTS_DIR/product-smoke"
PYTHONDONTWRITEBYTECODE=1 python3 script/backend-product/run_product.py replay \
    --input "$AGENT_RESULTS_DIR/product-smoke" --profile "$profile_json" \
    --output "$AGENT_RESULTS_DIR/product-smoke-replay"
```

Use separate profiles for startup, steady-state work and XPC recovery. The `startup` action is automatic. `fresh` means no deliberate warm-up and empty app/helper runtime caches. Record the OS cache conditions. `fresh-after-warmup` runs the same signed startup in a separate app, helper and server before the measured launch. The measured app and helper still start with empty runtime caches and the same synthetic settings. There is no persisted GitHub cache in the probe. Same-process `refresh` measures the warm dashboard workload. A scheduled poll window uses passive markers and the probe's production 15-second minimum interval. Pin its placement and expected natural requests after smoke. Keep idle windows clear of scheduled polls and use a long enough expansion window to contain the action.

For matched Swift and integrated Rust XPC smoke arms, generate the probe with `TUIST_BACKEND_NATIVE_PROBE=1`, `TUIST_RUST_BACKEND_NATIVE_PROBE=1`, and `TUIST_RUST_BACKEND_FIXTURE_DIR` pointing at the pinned two-slice archive. Use `--mode xpc --runtime swift` and `--mode xpc --runtime rust` with the same signed app. The runner records the selected runtime in the launch receipt and checks it against the app's fixture guard. Use `--traffic-reference` with the Swift summary to compare request shapes, decoded bytes and quota in the Rust arm.

For the 101-file viewer diagnostic, use `firstPatchProfile` for both the scenario and command after `conversation` and `checks`. The app records catalog fetch and publication, patch page fetch, app-side XPC decode and model publication, and WebKit creation, navigation and bridge submission. The useful event identifies line 1 of the selected file. The probe checks the fixture text, clips its layout bounds to the diff viewport, and checks the WebKit hit target. Its WebKit durations measure bridge JavaScript through renderer configuration and configuration through line verification in an animation frame. Use the fixture HTTP log for server timing and the existing app IPC events for the request/reply envelope. Keep JavaScript durations and the shared native uptime clock separate. The original `firstPatch` scenario retains the #32 marker. Use the same command in every arm of a latency comparison.

To compare a fresh and cached Files view in each process, add `cachedPatchProfile` as a separate scenario and command after the expansion window and before `conversationRefresh`. It switches to Conversation, waits for the previous diff view to detach, and reopens Files with all 101 patches cached in the model. Expect zero HTTP requests for this action. Time both views from `patchRendererOpen` to the same visible numbered line. `patchWebSourceBegin`, `patchWebSourceRead`, and `patchWebSourcePrepared` bracket the resource read and HTML assembly before navigation. The commit, DOM-ready message, and navigation-finished events use native receipt times. DOM ready confirms that the renderer bridge exists. The independent JavaScript line check measures visible layout after bridge application.

For XPC controls, `disconnect` checks a new signed connection to the same PID and incarnation with zero HTTP. `recover` sends `SIGKILL` (9) to the signing-gated peer only after checking its exact bundle path and kernel process start identity. It waits for the old identity to exit and then asks the app to recover. The artifacts link signal time, old and new processes, useful state and recovery HTTP. Use separate XPC profiles for these controls. `pairIPC: true` exports directional IPC metrics for XPC-only pairing. The matched in-process and XPC profiles use the default common metric coverage. For the matched lane, both commands can pass `--traffic-reference` pointing to an already accepted arm summary to compare exact request shape, status, bytes and quota per action/window. Fixture approval POSTs are tracked separately and consume zero fixture quota.

### Evidence and numeric budgets

- `arm/launch.json`, `arm/events.jsonl`, `arm/app.log`, `arm/fixture.log`, `launcher.log`, `profile.json` and `provenance.json` retain original inputs, commands, binary digests and clocks. Fixture diagnostics carry paired request-start and response-prepared markers, a route/operation and shape digest, decoded body bytes, and counters from the shared #41 fixture. Authorization, GraphQL bodies and response bodies stay outside the trace. Unpaired, denied, unmatched, unclassified, overlapping, and unplanned HTTP surfaces in validation.
- `samples.jsonl` retains cadence schedule, tick start/end, verified PID/executable/start and the individual sample start/end timestamps. `peer-samples.jsonl` retains signing-gated service identity observations and `fixture-identity.jsonl` records the server before and after the workload. `commands.jsonl` and `signals.jsonl` retain the action trace and helper lifecycle. The benchmark and fixture processes are excluded from product resources. WebKit-rendered action latency includes the renderer. WebKit worker PIDs and resources are outside the verified app/service set.
- `summary.json` retains per-process footprint and cumulative user CPU, system CPU, package-idle wakeup and interrupt-wakeup deltas. The aligned footprint is the sum at each shared cadence tick. Peak means the largest sampled sum. Counter deltas span the first and last complete ticks inside the window, with the offsets and actual intervals retained. Missing ticks, mismatched identities and a mid-window restart can make the aligned window incomplete. Failed arms retain partial evidence and exit unsuccessfully.
- New captures record `processCpuTimeUnit: "nanoseconds"` and use `userCpuTimeNs` and `systemCpuTimeNs` in raw samples, summaries and paired metrics. Rebuild the collector before a new live run. Replay preserves the original `userCpuNs` and `systemCpuNs` fields and numbers and labels them `legacy-mach-ticks`. The pairing runner rejects a coverage mismatch between legacy and corrected CPU rows. Use corrected controls for corrected candidates. [Historical CPU figures and caps](../PLAN-backend.md#89-calibrate-native-benchmark-cpu-time-units)
- Reuse `script/benchmark_backends.py --format metrics` for AB/BA ordering, with `--output-root` on each live arm command so each invocation allocates its own directory. Keep each formal scenario's arm timeout longer than its full profile including warm-up and cleanup. Record exact source, fixture, signatures, flags, host and interruptions in `--context`. Run at least 30 alternating same-backend control pairs per formal scenario during the reserved Mini window. Capture arm p50/p95 and range, maximum observed absolute paired delta, and the proposed per-metric maximum including the evidence-based service allowance. Freeze the signed helper's initial snapshot bytes, steady encoded traffic and build 67 package allowance with the milestone lead before the matched A/B. The #41 hosted model controls establish traffic and hosted readiness context. The synthetic and signed smoke timings are execution checks.
