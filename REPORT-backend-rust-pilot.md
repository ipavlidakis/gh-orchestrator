# Rust dashboard pilot decision and benchmark

Retain the Rust collapsed-dashboard adapter as a restart-only development opt-in. Swift remains the default dashboard engine and the in-process Swift backend remains the app default. Defer a broader rewrite. Synthetic workload parity, a bounded interop surface and tested restart rollback support retaining the pilot. Common-fresh and quiet reconnect exceeded frozen runtime caps. Warmed startup has no formal comparison. [Issue #32](https://github.com/ipavlidakis/gh-orchestrator/issues/32)

## Runtime and workload

The comparison used one hardened Developer ID native probe from #77 head `168789d31aaa194a41d24c436acd23fe61dbffd6`. Its tree `d96a78eeb80b7d07d8319132a55b3f826646f2d5` is identical to merged main `a6ff232176a2f4cdb1a1297cd32b7fc8507be9cb`. Both arms used the bundled Swift XPC service on the same Mac17,16, arm64, macOS 27.2.1 (26B131) and Xcode 27.2 (27B52). The fixture, collector, app settings and profile were matched. The app supplied the launch engine through its sealed session installation, and the loopback fixture observed the adapter that actually issued each listing. The resident app and its settings survived the runtime and package slots. [#77](https://github.com/ipavlidakis/gh-orchestrator/pull/77)

Fresh Swift-XPC A/A collected four profiles of 30 alternating pairs each to freeze the absolute and paired-delta caps. Eight signed two-engine smoke arms passed the four profiles before comparison. Formal A/B retained 30 alternating pairs each for common-fresh, quiet reconnect and early helper replacement. #49's Swift in-process and Swift-XPC measurements are historical context. The #32 budgets come from the new Swift-XPC controls. [Benchmark controls](PLAN-backend.md#baseline-and-benchmark-gates)

**All 180 retained arms passed the synthetic workload gates.** Both tagged engines returned 100 rows with matching page-by-page serialized request body SHA-256, canonical request shapes and counts, status, decoded bytes and ending REST and GraphQL fixture quota. The two listing requests returned 49,863 decoded bytes and used four GraphQL points. Startup, scheduled poll and the early replacement profile measured a separate notification query at the specified anchor. Idle and quiet reconnect sent zero HTTP. Quiet reconnect retained the verified helper. The forced-loss profile verified a new signed helper incarnation before measuring useful content. [Historical #28/#30 parity](PLAN-backend.md#30-implement-the-dashboard-read-contract-in-rust)

### Useful-content latency

The paired Rust-minus-Swift p95 comes from the 30 signed differences. The table gives milliseconds and uses the frozen candidate and paired caps.

| Useful state | Swift p50 / p95 | Rust p50 / p95 | Paired p95 | Candidate p95 cap | Paired p95 cap |
| --- | ---: | ---: | ---: | ---: | ---: |
| Fresh startup | 508.720 / 633.140 | 509.201 / 618.767 | 94.652 | 618.923 | 87.851 |
| Dashboard refresh | 163.893 / 173.997 | 154.391 / 176.065 | 19.770 | 195.197 | 23.474 |
| Conversation | 420.635 / 502.197 | 415.644 / 461.642 | 29.219 | 467.737 | 46.565 |
| First selected patch | 298.418 / 450.728 | 296.812 / 433.393 | 99.087 | 346.499 | 48.396 |
| Quiet reconnect | 316.372 / 370.077 | 327.515 / 435.706 | 120.169 | 420.914 | 101.290 |
| Early verified helper replacement | 10,418.003 / 10,440.329 | 10,419.965 / 10,456.206 | 41.703 | 10,519.460 | 59.476 |

- **Common-fresh crossed 14 of 96 budgeted metrics.** Rust fresh startup passed the 618.923 ms primary absolute cap by 0.156 ms, exceeded the 576.843 ms alternate reference from A/A whole-pair omission and exceeded the 87.851 ms paired cap. Omitting flagged whole A/B pairs gives 542.171 ms Rust p95 and 23.774 ms paired p95, which pass both absolute references and the paired cap. Twenty metrics change at least one check on omission. Both engines exceeded the first-patch absolute cap, and the Rust first-patch paired difference exceeded its cap. Omitting flagged pairs still leaves Rust first patch at 409.439 ms with 139.900 ms paired p95. The marker includes the shared Swift viewer and rendering path.
- **Quiet reconnect crossed six timing metrics.** Both reconnect useful and completion times and all four startup timing metrics exceeded their frozen caps. One-minute load moved from the control median of 3.532 to 4.760 with a 6.212 peak during formal sampling. No competing build was sampled in this block. Omitting the two flagged whole pairs leaves all check verdicts intact. Interpret the timing in the observed shifted host regime.
- **Early helper replacement passed every frozen check.** All sampled one-minute loads were inside the A/A range. This repeatability profile measures loss to useful content with a deliberately young verified helper. Production recovery acceptance remains a separate gate.
- **Warmed startup remains unmeasured in formal A/B.** Both signed smoke arms passed. An above-range admission diagnostic of three Swift-XPC A/A pairs passed exact fixture checks and the first-useful timing anchor (506.002 ms against 507.638 ms). The maximum paired startup app-to-helper encoded-byte difference was 814 bytes against the frozen repeatability limit of 812. Standard admission later elapsed outside the warmed control range. The six diagnostic arms stay outside A/B and cap calculation.

The original common-fresh Rust arm of pair 23 timed out ending the scheduled-poll window after correct synthetic traffic and a populated dashboard marker. The missing window end failed the arm. Independent observations recorded overlapping host work. The timeout's cause remains undetermined. The full original pair was excluded and retained for review. The collection resumed under comparable admission conditions from pair 23 in its original Swift-then-Rust order. Primary results retain all 90 valid pairs. The retained sensitivity also shows early/late, arm order and largest-difference omissions with fixed thresholds.

### Resources and serialized XPC

The resource boundary is the task app and its verified launchd helper at aligned samples. CPU and package-idle/interrupt wakeups are deltas for that boundary. WebKit worker resources, native fixture and runner are outside the totals. Useful-content timing includes the visible renderer. Encoded byte counts cover application payloads in each direction and exclude Foundation/Mach framing.

Common-fresh idle peak footprint p95 was 267,224,816 bytes Swift and 267,142,848 bytes Rust, against a 265,864,920-byte candidate cap. The paired p95 was +6,553,552 bytes against +3,112,960. Scheduled-poll first footprint and three small helper-to-app encoded-byte metrics also crossed caps.

For the scheduled poll, converting the retained 24 MHz Mach ticks gives user CPU p95 of 306.58 ms for Swift and 298.04 ms for Rust, and system CPU p95 of 21.84 ms for Swift and 22.18 ms for Rust. The original collector treated ticks as nanoseconds. Both engines passed the historical CPU checks against caps on that same tick scale. Interrupt wakeup p95 was 235 and 240, and package-idle wakeup p95 was zero for both. Both wakeup checks passed. [CPU unit correction and frozen caps](PLAN-backend.md#89-calibrate-native-benchmark-cpu-time-units)

The selector adds exactly 25 app-to-helper encoded bytes per session installation, from 217 to 242. Each installation still sends one message with a one-byte acknowledgment. That is the only protocol allowance. Common-fresh dashboard refresh directional p95 was 1,928 encoded bytes app-to-helper and 137,082 encoded bytes helper-to-app in both arms, with five messages per direction.

## Live read-only coverage

**Unmeasured.** #32 used synthetic loopback without live account access. Real GitHub latency, REST and GraphQL quota, throttling and permissions remain open evidence gaps. The fixture results support retaining the development opt-in. Expanding its scope would require a separately authorized read-only comparison with matched repositories, visibility and revisions. The #32 decision requires no account access. Mutation evidence stays synthetic. [Benchmark plan](PLAN-backend.md#baseline-and-benchmark-gates)

## Signed package and maintenance costs

The separate package slot exported the same merged #77 tree into two isolated builds. Each produced a Developer ID hardened universal Release 0.7.0 build 67 app, bundled helper and signed local UDZO DMG with matching Release settings and synthetic OAuth metadata. Both app and helper slices passed strict signature and macOS 15.0 deployment inspection. The Rust static archive linked only into the Rust-enabled variant's helper, verified on both slices. Runtime ran on the current Mini's arm64 macOS. macOS 15 and Intel scope is binary inspection. The DMGs were local size specimens before notarization.

| Bytes | Swift-only | Rust-enabled | Delta |
| --- | ---: | ---: | ---: |
| App bundle, logical regular files | 36,519,973 | 37,206,693 | +686,720 |
| Helper bundle, included in app total | 12,189,951 | 12,876,671 | +686,720 |
| App executable | 18,176,112 | 18,176,112 | 0 |
| Helper executable | 12,186,096 | 12,872,816 | +686,720 |
| Signed DMG | 15,641,952 | 16,000,059 | +358,107 |
| Rust universal archive outside the bundle | 0 | 33,126,112 | +33,126,112 |

| Measured stage, seconds | Swift-only | Rust-enabled |
| --- | ---: | ---: |
| Pinned Rust cross-build and lipo | — | 0.82 |
| Tuist generation | 2.16 | 1.94 |
| Clean Xcode build | 51.69 | 55.48 |
| Archive after build | 49.55 | 50.66 |
| Staging, DMG creation and signing | 4.52 | 5.41 |
| Sum of stages | 107.92 | 114.31 |

The one ordered package pair gives contextual build costs. The signed Swift archive was reused after inspection wrapper failures. The aggregate timing was omitted after the interruption and an inconsistent Rust aggregate timer. The table uses retained per-stage wall times. Both mode logs retain their warnings.

Swift owns XPC and the authenticated GitHub client, wire decoding, credentials and persistence, request scheduling and rate limits, generation and revision policy, and writes. Rust owns request-local listing projection and bounded state. Its dependency-free static archive and three C ABI operations add a second pinned toolchain, two target builds, ABI layout and ownership review, panic containment, paired parity and regression cases, and nested signing/linkage verification. The ordinary Swift-only build remains independent of Rust tooling. Conversation, Actions, Files and patch rendering in #32 are shared application workflow controls. They exercise Swift follow-up work on a Rust-sourced dashboard row. Any future claim about those features needs a benchmark that actually changes the implementation under test. [Adapter ownership and build procedure](XPC/RustDashboardFixture/README.md)

#31 verified the same signed bundle across Swift, Rust and Swift again after restart. Each setting issued a single selected listing flow and retained the shared Swift write path. The historical signed fixtures also covered scope and account retirement, stale revisions, a lost write reply reconciled with a targeted read and no replay, and the existing cadence and policy. Restart with `GH_ORCHESTRATOR_BACKEND=xpc GH_ORCHESTRATOR_DASHBOARD_ENGINE=swift` to switch an opted-in development bundle back to Swift. The existing restart choice of in-process Swift covers rollback out of XPC. [#31 regression and rollback record](PLAN-backend.md#31-add-a-development-opt-in-for-rust-dashboard-reads)

## Independent acceptance gates for any future scope change

The viewer, Actions, notifications, session and write reconciliation stay in Swift. The checked-in fixtures below define acceptance references for those surfaces. Any future change to one would need its own parity, signed cutover and signed rollback evidence for all affected behavior.

| Surface | Parity gate and fixture | Cutover gate | Rollback gate |
| --- | --- | --- | --- |
| PR viewer | Match independent Conversation and Checks reads, bounded patch chunks, the jump to old line 5,500 and typed stale-base errors. [Viewer parity](Tests/GHOrchestratorTests/Backend/BackendXPCViewerParityTests.swift) | Demonstrate a signed open, refresh and file jump on the intended account and PR revision. Keep patch loads lazy and preserve active drafts and selection across refresh. | On restart into Swift, reopen the same PR, resolve fresh revision references and recover the same useful viewer content without redundant reads or stale state from the retired runtime. |
| Actions | Match lazy jobs and logs, pagination, attempt selection, permission errors and one permitted rerun. [Feature parity](Tests/GHOrchestratorTests/Backend/BackendXPCFeatureParityTests.swift) · [Actions diagnostics](Tests/GHOrchestratorTests/ActionsCheckDiagnosticsTests.swift) | Demonstrate dashboard and viewer checks and logs through one authenticated runtime. Revalidate job, attempt, head and permission before rerun and refresh only affected checks. | Restart into Swift and restore Actions reads and permission behavior. Read back an uncertain rerun for its original attempt without another POST. |
| Notifications | Match quiet baseline seeding, same-head changes, partial failure, re-add and authorization after scope change. [Notification monitor](Tests/GHOrchestratorTests/Notifications/RepositoryNotificationMonitorTests.swift) · [Settings lifecycle](Tests/GHOrchestratorTests/Backend/BackendXPCSettingsLifecycleTests.swift) | Demonstrate one poller per active runtime, independent settings deadlines and suppression of stale delivery when account or scope is retired. | Quiesce the retiring poller. Verify Swift restart seeds quiet baselines, preserves trigger behavior and resumes without duplicate or stale notifications. |
| Session | Match verified-peer installation, expiry, generation fencing, cancellation, account change and sign-out. [Session control](Tests/GHOrchestratorTests/XPCSessionControlTests.swift) · [Bundled signing and reconnect](Tests/GHOrchestratorTests/Backend/BundledBackendXPCTests.swift) | Verify signed upgrade restores the existing app-owned Keychain session without prompting, provisions once per verified connection and recovers after helper replacement. [Installed session proof](Tests/XPCSessionProof/README.md#installed-upgrade-and-downgrade) | Verify signed Swift restart and downgrade read the same Keychain item and preserve sign-out and deletion. Retired sessions cannot resume. [Installed session proof](Tests/XPCSessionProof/README.md#installed-upgrade-and-downgrade) |
| Write reconciliation | Match lost comment, review, viewed-state and rerun replies, targeted readback and retained uncertainty. [Viewer parity](Tests/GHOrchestratorTests/Backend/BackendXPCViewerParityTests.swift) · [Feature parity](Tests/GHOrchestratorTests/Backend/BackendXPCFeatureParityTests.swift) | In a signed fault fixture, lose a reply after dispatch. Require one write under the original account and revision, preserve the draft or uncertain outcome, and reconcile with a targeted read where supported. | Across helper replacement or restart into Swift, preserve uncertainty when the receipt or scope is unavailable. Reconcile only within the original scope and never replay the write. |

Any scope change would also require a demonstrated user benefit under comparable matched controls, including warmed runtime where relevant. The comparison would use preapproved candidate and paired caps, at least 30 alternating pairs per evaluated profile, exact traffic gates and whole-pair sensitivity. Signed delivery and package costs would require their own checks on the intended platforms.

## Additional cap crossings

The useful-content table includes the fresh startup, first-patch and quiet reconnect useful metrics. The remaining frozen exceptions appear here. Values are p95.

| Profile and phase | Metric | Rust / cap | Paired delta / cap | Crossed caps |
| --- | --- | ---: | ---: | --- |
| common-fresh / Actions expanded | Helper-to-app encoded bytes | 15,934 / 16,679 | 747 / 745 | paired |
| common-fresh / Actions re-expanded | Helper-to-app encoded bytes | 15,931 / 20,802 | 4,873 / 4,871 | paired |
| common-fresh / Conversation | Helper-to-app encoded bytes | 6,241 / 6,240 | 3 / 2 | candidate, paired |
| common-fresh / Conversation refresh | Complete (ms) | 180.382 / 191.564 | 26.049 / 20.625 | paired |
| common-fresh / Conversation refresh | Useful from action (ms) | 180.331 / 191.515 | 26.046 / 20.623 | paired |
| common-fresh / First selected patch | Complete (ms) | 433.480 / 346.776 | 98.947 / 48.485 | candidate, paired |
| common-fresh / Idle | First footprint (bytes) | 267,142,848 / 265,832,152 | 6,569,936 / 3,096,576 | candidate, paired |
| common-fresh / Idle | Peak footprint (bytes) | 267,142,848 / 265,864,920 | 6,553,552 / 3,112,960 | candidate, paired |
| common-fresh / Scheduled poll | First footprint (bytes) | 231,016,368 / 230,590,360 | 3,538,944 / 2,015,208 | candidate, paired |
| common-fresh / Startup | Complete (ms) | 613.455 / 613.073 | 96.371 / 86.600 | candidate, paired |
| common-fresh / Startup | Launch to complete (ms) | 624.240 / 627.690 | 97.637 / 90.168 | paired |
| common-fresh / Startup | Useful from action (ms) | 607.982 / 604.305 | 93.386 / 84.283 | candidate, paired |
| quiet-reconnect / Reconnect | Complete (ms) | 435.769 / 420.949 | 120.169 / 101.284 | candidate, paired |
| quiet-reconnect / Startup | Complete (ms) | 574.655 / 544.844 | 41.704 / 40.246 | candidate, paired |
| quiet-reconnect / Startup | Launch to complete (ms) | 586.622 / 554.426 | 43.434 / 40.289 | candidate, paired |
| quiet-reconnect / Startup | Launch to useful (ms) | 581.192 / 546.014 | 46.233 / 41.802 | candidate, paired |
| quiet-reconnect / Startup | Useful from action (ms) | 569.226 / 536.622 | 44.502 / 41.709 | candidate, paired |

## Retained evidence

All #32 entries below are relative to `results/` in AI Butler run `other-872de56f0f08899b`. The table identifies the retained local records without disclosing account or host filesystem details. The #31 source bundle, runner pin and rollback evidence are in run `other-27748fc0c85d1d1e`, `results/signed-probe-pin.json` and `results/verification.md`.

| Record | Artifact | SHA-256 |
| --- | --- | --- |
| Signed measurement pin | `32-native-comparison/signed-pin.json` | `3b4baf52ec4b4d1e0afd1d21df9f862b9b6c44780d06db830cb840a1d04ac752` |
| Approved A/A budget | `32-native-comparison/approved-budget.json` | `b64d404bc3f9315a8d544a0f6d97319f31163ecfebd23f4199a6629d9b975d24` |
| 90-pair full evaluation | `32-native-comparison/matched-evaluation.json` | `11ee05ca479fa32b36e413ea43a62da6d266b049f380a45d44cb4e7b5f2c8100` |
| Whole-pair sensitivity | `32-native-comparison/whole-pair-sensitivity.json` | `5736685dfb3a2c5a567be941029d95ce3be4426d9a09cfc4bf59293219ea29a7` |
| Signed package evaluation | `32-signed-package-comparison-matched/package-comparison.json` | `19cb2895a5b3ed249fc7056302d23607c97d1e29f6ba769f0593effc3718b775` |

The run also retains the [native harness](script/backend-product/run_product.py) observations under `32-native-comparison/arms/`, matched order and rejected trace under `32-native-comparison/matched/`, and host/admission captures under `32-native-comparison/host/`. The retained `32-native-controls/32-control-report.md` and `32-native-comparison/32-matched-runtime-report.md` cover all measured checks. The Swift-only and Rust-enabled package specimens, strict inspection, raw stage logs and both XCResult bundles are under `32-signed-package-comparison-matched/`.
