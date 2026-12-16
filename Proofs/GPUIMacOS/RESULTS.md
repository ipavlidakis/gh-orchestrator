# GPUI qualification progress

[#180](https://github.com/ipavlidakis/gh-orchestrator/issues/180) remains in progress. The scope is an isolated macOS fixture. The [Rune results](../RuneMacOS/RESULTS.md) record the required size failures that authorized the fallback and define the frozen comparison. Handoff base `e8d430632f5cb41ddaf78e983cfdf6b56ae3bceb` contains the merged Rune control. Its shared AppKit and WebKit host, control, document fixtures, timing driver and three Pierre resources matched Rune proof source `12b73f0def417beb35af7d3def6cb80594c9d5d4` byte for byte.

Local signed and visual specimen source is `80c97d6da4db8c792b48ba51dade9b98d5efe900`. GPUI is pinned at `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9` with Rust 1.100.0. The fixture uses the [locked macOS features](NOTICES.md), including system fonts and runtime Metal shaders. Its Release profile uses `opt-level=z`, fat LTO, one codegen unit, panic abort and stripped symbols. A Rust panic terminates the fixture. The initial textless size probe omitted GPUI's required macOS font feature and is superseded by the specimen below.

## Hardened universal packages

The Mini, Apple M5 Pro, ran macOS 27.2.1 (26B131) and Xcode 27.2 (27B52). Both bundles use arm64 and x86_64 slices targeting macOS 15.0. Both use the same Developer ID Application identity and hardening options and the same APFS UDZO image procedure as the Rune specimen. The images passed code-signature and image integrity verification. The mounted bundles passed strict verification and matched their signed staging copies. Both images detached.

| Artifact | SwiftUI bytes | GPUI bytes | GPUI overhead bytes | Gate |
| --- | ---: | ---: | ---: | --- |
| Signed universal app | 5,501,311 | 13,507,854 | 8,006,543 | Pass (24 MiB absolute, +14 MiB) |
| Signed APFS UDZO DMG | 1,663,680 | 5,927,339 | 4,263,659 | Pass (10 MiB absolute, +6 MiB) |

The signed GPUI executable SHA-256 is `ff2a4d100fcea202e8a08a231809c2b8633c721235b7df16786434c87e56a0e6`. The GPUI DMG SHA-256 is `b769ec54834ec80d520edc2b8a688bdf8ab18d58e33bc6a7d2d083041f843afe`. The signed SwiftUI executable SHA-256 is `8cdea1803ac041c9bc2bbe933030004d9d1df72542afdc056402ee436887d813`. The SwiftUI DMG SHA-256 is `a320b60161524c6686f1f4625622337e16364ae470533c8982af38e7f40ae917`.

## Focused local execution

The exact signed GPUI arm64 executable opened both GPUI windows with an Apple M5 Pro CAMetalLayer, with drawables at 440 × 152 and 960 × 640. The shared WKWebView fixture found a visible and hit-testable Pierre line. The smoke isolated its HOME and used synthetic data with no GitHub account or network service.

| Area | Observed result and evidence boundary |
| --- | --- |
| Dashboard and Settings | On the 1× desktop the app-owned click invoked the real status button. Its rectangle was (1317, 1051, 22, 28). The dashboard reached key at (1108, 895, 440, 152) on open and reopen. App-queued Escape dismissed it. App-queued Command-comma and More opened visible Settings. Physical first-click, external click dismissal, mixed-scale displays, Spaces and prior app focus restoration remain open. |
| First-open activation | A raw GPUI executable launch and an ordinary LaunchServices launch each produced a visible regular viewer after the app-owned request, while the app remained inactive and no app key window was reported. In the later matched LaunchServices comparison, both fixtures reached useful Pierre before status activation. Each first app-owned status action activated the app and made the dashboard key. A separate status-button-to-review run on each fixture exercised the dashboard review button and opened Conversation, then rendered Files. The driver recorded no regular-window key responder in either first-open route. A second LaunchServices open after the GPUI viewer existed granted activation and AppKit key events for the separate input results below. Physical first-open keyboard behavior remains open. |
| WebKit documents | Both shared nonpersistent document views rendered. The Conversation fixture link was denied by its navigation delegate. After explicit reactivation, app-queued Tab and Shift-Tab crossed the GPUI/WebKit boundary in both directions for each document. Queued drags selected old lines 1–2 and new lines 1–3. System clipboard readback and live VoiceOver remain open. |
| Review and close | After the shared Conversation Reply action, AppKit reported `AXTextArea` with label “Review comment.” A queued key entered a draft. The synthetic first attempt was rejected and preserved input/focus. Retry recorded its receipt and restored Conversation focus. Two callbacks after revision change and one after close were rejected. Closing the last viewer with saved Dock Off hid the Dock application. Saved Dock On and overlapping close/order-out cases require separate verification. |
| Appearance | The opt-in GPUI frame readback and WK snapshots captured synthetic light and dark states at original 1× size. Dashboard and Settings frames measured 440 × 152 and 820 × 620. Viewer shells measured 960 × 640 with 932 × 514 native document snapshots. The GPUI readback excludes system blur, chrome, the native editor and WebKit content. Screen capture stayed unavailable under current permissions. Actual Reduce Transparency and macOS 15 appearance remain open. |

The fixture leaves the shared navigation and credential boundaries in place. Its review state and receipts are synthetic. GPUI composes the review form and owns its draft and state, while AppKit supplies the multiline text-input view.

## Human Screen Sharing and dashboard correction

On the Mini, a human operator using Screen Sharing opened the exact signed `80c97d6da4db8c792b48ba51dade9b98d5efe900` fixture through its status item. The first regular window was Review. The same process reported the review window's key responder about 0.62 seconds after the viewer request, following one normal LaunchServices launch. The operator saw very dark labels over the black desktop because the dashboard omitted a backplate in the blurred appearance. The offscreen light preview had masked the problem.

The follow-up source `290e075a49a503057773f580fa6e2e9a7396a00d` keeps native blur with an appearance-matched tinted backplate and uses a solid surface for Reduce Transparency. Both fixtures bundle the unchanged stock `MenuBarIcon.pdf` and use native template, image-only and variable-length status item settings. The fixture retains its distinct accessibility label and tooltip. The signed GPUI smoke observed the native Dark Aqua status item at 1× with an 18 × 18 pt template image. Actual light system status item rendering requires separate observation.

Both corrected universal apps passed strict Developer ID signature verification and byte comparison of the bundled icon against the checked-in asset. The corrected GPUI app-owned LaunchServices smoke opened from its dashboard and reached useful Pierre. Its executable SHA-256 is `d50474b610def88410dd9537cc4dab8dee11bc4e2645f2c54b31252d8e5c92cf`. The signed SwiftUI control executable SHA-256 is `67416f52aef00080d661e9fab9da30feda85984b8ab1f27c656a5906a4c14bb7`. The measurements and owner acceptance in this report apply to the earlier exact signed source.

Original-size light, dark and solid dark fallback frames were captured at 440 × 152 and 1× from the correction's test-support build. Same-size deterministic composites place the raw light and dark frames over black and white. The old light frame loses contrast over black and the corrected frame retains a readable backplate. These captures cover the fixture's rendered content. The initial signed correction retest expired without a status click.

### Live follow-up on the signed correction

The operator opened the corrected popover from the stock status item and confirmed that it looked good. The first regular window was Toolkit pull request. The first sampled native key responder was the viewer's GPUI view, 0.686 seconds after the request and without another LaunchServices launch. The visible Files document reached useful Pierre. In the same window the logs recorded the named native Review comment editor, a synthetic rejection with draft retained, focus in Conversation after dismissing the review, and stale callbacks rejected after replacement and close. The first Settings window appeared later in the same process, with a native key responder at the first sample 0.154 seconds after the request. The fixture logged Dock show/hide as regular windows opened and closed. The menu-bar anchor was 34 × 22 pt at x=1313, y=1054 in AppKit global coordinates on the 1× display, and the 18 × 18 pt template reported native Dark Aqua.

The separate fresh Settings-first launch expired before a status click. Physical keyboard and clipboard results and live VoiceOver announcements require operator confirmation. Mixed-scale and Spaces placement, system Aqua and actual Reduce Transparency remain open.

## Hosted macOS 15 smoke

A [fork-only workflow](https://github.com/ipavlidakis-bot/gh-orchestrator/actions/runs/49804771474) uses source `16786d0c3fbebebae06228ac2895ba3dfe849b6b`, before the local change that restores focus after switching an already focused document. The workflow builds the same production-independent Release profile with the upstream runtime shader feature and uses ad hoc signing. The [Intel job](https://github.com/ipavlidakis-bot/gh-orchestrator/actions/runs/49804771474/job/153445866562) passed on native x86_64 macOS 15.8.3 (24H241) with Xcode 16.4 and Rust 1.100.0. It created both live Apple Paravirtual Metal layers and reached the shared hit-testable Pierre marker. The [arm64 job](https://github.com/ipavlidakis-bot/gh-orchestrator/actions/runs/49804771474/job/153445866059) was canceled while queued. The [exact-source retry](https://github.com/ipavlidakis-bot/gh-orchestrator/actions/runs/49817025910) specified `80c97d6da4db8c792b48ba51dade9b98d5efe900`. Its first attempt ended with both Intel and arm64 canceled while queued. The earlier hosted result covers Intel execution and virtualized graphics. Physical interaction, physical Intel graphics and Developer ID evidence require separate runs.

The [second attempt of the exact-source retry](https://github.com/ipavlidakis-bot/gh-orchestrator/actions/runs/49817025910/attempts/2) allocated the [Intel lane](https://github.com/ipavlidakis-bot/gh-orchestrator/actions/runs/49817025910/job/153521442398). It checked out `80c97d6da4db8c792b48ba51dade9b98d5efe900` and passed on x86_64 macOS 15.8.3 (24H241) with Xcode 16.4 and Rust 1.100.0. The ad hoc-signed proof created 440 × 152 and 960 × 640 live layers on Apple Paravirtual Metal and reached the Pierre marker. The [arm64 lane](https://github.com/ipavlidakis-bot/gh-orchestrator/actions/runs/49817025910/job/153521441630) was canceled after 15 minutes without an assigned runner. Its runtime OS, architecture and Metal availability remain unmeasured. The workflow ran only on the bot fork with empty workflow token permissions and anonymous source and toolchain fetches.

The local Mini provides native arm64 and physical Apple M5 Pro Metal on macOS 27.2.1. The linked second Mac was unavailable, the bot fork had no self-hosted runner, and no authorized native macOS 15 Apple Silicon or physical Intel lane was confirmed. A VM can add its own OS/architecture evidence if it supplies working Metal. The hosted Intel smoke covers the measured source with virtualized graphics and ad hoc signing. Native arm64 macOS 15, physical Intel graphics and physical keyboard or accessibility on either macOS 15 architecture remain open.

## Paired latency on the Mini

The staged signed executables passed hash and signature rechecks before the comparison. The Mini ran both arms on arm64 at 1× in light appearance. Each workload used 30 alternating pairs with the byte-matched Rune driver, shared fixture and synthetic settings. The warm interval measures the app-owned request to AppKit's native key-window marker. The fresh interval measures viewer request to the shared visible, hit-testable Pierre marker. Each fresh observation launches a new process and retains shared operating-system caches.

| Workload, in ms | SwiftUI p50 / p95 / range | GPUI p50 / p95 / range | Paired GPUI minus SwiftUI p95 / maximum absolute | Gate |
| --- | --- | --- | --- | --- |
| Warm reopen | 1.104 / 1.231 / 0.839–1.286 | 0.815 / 1.852 / 0.629–1.859 | +0.701 / 0.731 | Pass (120 / +40 ms) |
| Fresh useful diff | 299.542 / 323.373 / 223.477–329.073 | 285.471 / 334.709 / 231.699–339.667 | +88.098 / 90.922 | Pass (1,500 / +250 ms) |

Starting from the process launch includes dashboard startup, GPUI's runtime shader preparation and the shared driver's 200 ms pacing. The supplementary launch-to-useful medians and p95s were 575.516 and 594.131 ms for SwiftUI and 577.590 and 630.032 ms for GPUI. Launch-to-dashboard-prewarmed p95 was 74.270 ms for SwiftUI and 92.044 ms for GPUI. These supplemental intervals include any startup shader cost incurred in the fresh process with shared OS caches.

## Paired app-process resource diagnostics

The same signed specimens ran five alternating pairs with both documents exercised. The collector sampled `proc_pid_rusage` once per second during a 10-second open interval starting at useful diff, then for 60 seconds after closing the viewer and waiting 15 seconds. Each sample verified the app executable path and process start identity. These observations cover the app PID. The separate owned-worker capture uses the aggregate qualification scope.

| Metric | SwiftUI maximum | GPUI maximum | Largest paired GPUI minus SwiftUI |
| --- | ---: | ---: | ---: |
| Hidden CPU, percentage of one core | 0.00481% | 0.00663% | +0.00228 pp |
| Hidden package idle wakeups per second | 0 | 0.0167 | +0.0167 |
| Hidden interrupt wakeups per second | 0.4333 | 0.7499 | +0.3499 |
| Hidden physical footprint | 51.31 MiB | 54.70 MiB | +3.48 MiB |
| Open physical footprint | 57.31 MiB | 145.81 MiB | +88.78 MiB |

Two short unprivileged Metal System Trace recordings attached to the exact signed fixture processes during live document creation. The WebKit logs emitted by the selected PIDs provided GPU, network and content process identities. Both GPU PIDs matched the trace's GPU activity table. The trace also showed GPUI activity for its app PID and separate WindowServer activity. The open-state trace preflight established attribution for the hidden comparison below.

## Owned footprint and process lifetime

The five alternating owned-process pairs used the same specimen and workload, with 10 seconds open and 60 seconds hidden after 15 seconds of quiet. WebKit logs emitted by the exact fixture PID identified its GPU worker, network worker and two content workers. The collector verified each worker's executable path and start identity before collecting `proc_pid_rusage` counters. At each one-second tick it summed footprint across the app and its live owned workers. The logs retained each component's counters and timestamp. One attempt at pair three stopped on a worker-exit race. Its raw observations were retained and the pair was rerun in the same order and window lengths after the collector was corrected to record a lost process identity during exit.

| Metric | SwiftUI range | GPUI range | Paired GPUI minus SwiftUI | Gate |
| --- | ---: | ---: | ---: | --- |
| Hidden peak owned footprint | 59.61–60.72 MiB | 64.13–64.86 MiB | +3.78 to +5.25 MiB | Pass (80 / +35 MiB) |
| Open peak owned footprint | 238.93–249.55 MiB | 332.13–341.00 MiB | +89.52 to +100.28 MiB | Fail in all five pairs (240 / +70 MiB) |

SwiftUI exceeded 240 MiB in three of five pairs. The open-footprint gate uses the existing GPUI absolute and paired caps. The owned GPU process exited inside the hidden windows before the final cumulative counters could be read. Aggregate hidden CPU and wakeups remain unqualified. The footprint samples retain process presence and identity across the window, including confirmed worker exits.

The largest paired open difference was pair four. Both peaks occurred near the useful diff marker. The GPUI peak was sampled 2.58 ms after the marker and the SwiftUI peak 2.51 ms after its marker.

| Contributor at the aligned peaks | SwiftUI MiB | GPUI MiB |
| --- | ---: | ---: |
| App | 56.05 | 145.83 |
| WebKit GPU | 84.45 | 93.78 |
| WebKit Networking | 5.67 | 5.72 |
| WebKit content worker 1 | 11.45 | 13.69 |
| WebKit content worker 2 | 83.10 | 81.99 |
| Total | 240.72 | 341.00 |

In that pair the GPUI app was still 145.72 MiB at the one-second tick and had fallen to 71.49 MiB by the two-second tick while the viewer remained open. The total decreased to 149.33 MiB, with worker memory also falling in both fixtures. A short early preflight saw 335.47 MiB for GPUI and 237.89 MiB for SwiftUI. An earlier diagnostic that started after 2 seconds saw approximately 145 MiB and 130 MiB. The formal series preserves the opening transient and the steady open observations.

The pinned macOS backend creates a CAMetalLayer renderer and render pipelines when it creates a window. The fixture creates one viewer on first open, reuses it when switching documents, and shares the nonpersistent WebKit host with SwiftUI. The open-state trace recorded nine pairs of vertex and fragment compilations for the exact GPUI app PID during viewer creation. Its Metal resource table recorded three app texture allocations totaling 5.78 MiB. Those events identify live renderer work and cover only the recorded resources. A 960 × 640 BGRA8 drawable is about 2.34 MiB at 1×. The layer's drawable count has little room to address a 101 MiB absolute miss.

Removing the observed 74.34 MiB app-side transient from the worst paired peak would leave 266.67 MiB against the 240 MiB cap. Substituting the smaller matched SwiftUI app process at the same GPUI worker peak would leave 251.22 MiB. The pinned offline-shader mode can change the way the library is loaded. It still creates the render pipelines at window creation, and the trace does not establish a footprint reduction from that mode. The required Xcode `MetalToolchain` component was unavailable. The diagnosis found no supported change with a defensible path to both limits under the same workload. The signed specimen and collection windows were kept fixed.

## Separate build trials

After the quiet GUI slot ended, three alternating build pairs used the exact proof source and Xcode 27.2 (27B52). Cargo dependencies were warmed and network access was disabled for Cargo. Each clean build started with an empty task-owned output and compiler target, used the same two architecture slices, and used six Cargo build jobs. Each incremental build reused its clean arm's files and changed the same dashboard title from “Needs my review” to “Authored by me.” In the isolated trial copies the build scripts reused the output directory so the Swift module cache and Cargo target could survive the incremental command. Developer ID signing was measured separately from build time.

| Metric | SwiftUI range | GPUI range | Largest paired GPUI minus SwiftUI | Gate |
| --- | ---: | ---: | ---: | --- |
| Clean build | 6.491–7.827 s | 60.038–61.747 s | +53.920 s | Pass (240 / +180 s) |
| Incremental build | 2.289–2.445 s | 18.256–18.498 s | +16.135 s | Pass (30 / +20 s) |
| Peak added disk during clean build | 0.136 GiB | 1.528 GiB | +1.392 GiB | Pass (2.5 / +2 GiB) |
| Peak added disk during incremental build | 0.0007–0.0009 GiB | 0.0035–0.0161 GiB | +0.0154 GiB | Pass (2.5 / +2 GiB) |

Disk samples used occupied bytes in the build output, compiler target and task temporary directories at approximately one-second intervals. Build logs, per-pair inputs, source and script hashes, host snapshots and disk samples were retained.

## Hidden GPU

The separate quiet slot began with two unprivileged 60-second preflights. The five formal pairs alternated the exact signed SwiftUI and GPUI specimens. Each opened both WebKit documents, verified the fixture-emitted worker PIDs, closed the viewer and waited 15 seconds before capture. The collector verified executable paths, process start identities and worker exits throughout each trace. Each of the ten traces covered at least 60 seconds and recorded active M5 Pro GPU intervals.

The interval union within the first 60 seconds contained zero observed activity attributable to either fixture app or its owned workers, and zero unlabelled active intervals. Both arms measured 0% attributable activity and the paired overhead was 0 percentage points. The gate passed (1% / +0.5 pp) on the measured host. The separately identified WindowServer activity ranged from 0.0147% to 0.0757%. The distinct System Trace check ended early to release the Mini for physical testing. Cumulative CPU and wakeup counters at worker exit remain unqualified.

## Hidden CPU and wakeup exit diagnostics

The five original signed resource pairs retain a separate 60-second hidden denominator after 15 seconds of quiet. WebKit GPU exits still lack a final `proc_pid_rusage` read. The separate hidden GPU series retains all ten 60-second attributable device windows.

An unprivileged resource-coalition probe returned cumulative CPU, interrupt wakeups, platform idle wakeups and task counts, including the exit of a task-owned self-test child. On both exact `80c97d6` signed arms, a fresh normal LaunchServices launch put the fixture and its four verified WebKit workers in their own resource coalition. Each coalition reported seven live tasks during the open workload. A membership enumeration identified two additional macOS services, CascadeSets `SetStoreUpdateService` and AudioToolbox `com.apple.audio.SandboxHelper`. Both remained at the start of the hidden interval after 15 seconds of quiet. The aggregate includes those additional tasks, so neither arm met the agreed app-and-WebKit membership and live-counter reconciliation checks. We stopped before the five-pair series. [Apple XNU coalition accounting](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/doc/observability/coalitions.md)

The app-attached System Traces ran for 60.841 seconds in SwiftUI and 60.623 seconds in GPUI. The first GPUI capture reached the time limit but exceeded the collector's save allowance and left a malformed trace. The bounded retry produced the saved GPUI export. These are separate from the earlier partial GPUI and SwiftUI traces, which ran for 38.087 and 9.569 seconds respectively. The lifetime sampler in each full run also covered trace startup and save. The PID sampler observed 71.448 and 73.397 seconds including startup and save. In both full recordings the GPU worker was live at the start and was later absent, while the other three verified WebKit workers had already exited before the hidden sampling began.

The process metadata exposes the verified GPU PID, while the exported CPU and context-switch rows for owned processes name the attached fixture app. Thread termination records lack cumulative CPU and wakeup values. The last live GPU sample misses activity between that read and exit. The scoped recordings support process-lifetime diagnosis. The aggregate hidden CPU and wakeup gate remains open.

A task-owned, unprivileged `EVFILT_PROC` `NOTE_EXIT` probe read the final cached `proc_pid_rusage` record with a preverified PID and matching kernel start identity. The probe required a nonzero exit timestamp and kept the live executable check separate because the cached record can omit the live task's UUID. It recovered final CPU and both wakeup fields for 10 of 10 children when the test parent held reaping for 50 ms. With prompt reaping, all 10 exit events arrived but only one final read succeeded. Nine returned `ESRCH`. This dry check used only task-owned processes. The tentative second Mini slot was released before launch.

A further comparison needs a validated telemetry source that records final CPU, interrupt wakeups, and package-idle wakeups per verified process before reaping. It needs an owner-approved profiling host and a separate quiet slot once that observer is verified. Any new permissions would depend on the selected observer. Preserve the exact signed match, process whitelist, 15-second quiet period and five 60-second pairs. [XNU exit resource snapshot](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/kern_exit.c), [XNU rusage lookup](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/proc_info.c)

## Remaining qualification

The [owner's December 16 decision](../../PLAN-rust-frontend.md#decision-log) accepts the open-review envelope of this exact signed specimen and selects GPUI for continued qualification. The original 240 MiB absolute and +70 MiB paired test results remain misses. The acceptance covers this specimen and its isolated workload. The integrated release has its own #190 measurements.

The [frozen measurements](../RuneMacOS/RESULTS.md#frozen-performance-protocol) still require independent results for aggregate hidden CPU and wakeups. Ordinary first-open keyboard and VoiceOver, the remaining lifecycle cases, native arm64 macOS 15, physical Intel Metal and production dependency clearance also remain open.

The [dependency and notice audit](DEPENDENCY-AUDIT.md) records the active normal and build graphs, upstream notice gaps and the payload inspected in each signed slice. Production notice clearance remains pending.

Tuist generation, locked universal builds, format and whitespace checks passed. The baseline project launch helper stops matching app processes. The isolated fixture tests used task-owned processes and left the resident app running.
