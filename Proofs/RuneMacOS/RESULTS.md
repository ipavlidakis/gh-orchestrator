# Toolkit proof results

Issue [#180](https://github.com/ipavlidakis/gh-orchestrator/issues/180) started from upstream main `991044b8fb59f60ecd0c96eadb763f4d2a921912`, the merge of [#192](https://github.com/ipavlidakis/gh-orchestrator/pull/192). GitHub lists #179 as the only prerequisite and records it closed. The toolkit is Rune `3df660729c109cf99639c77c81ec41cd802db042` with Rust 1.99.1 and the [locked macOS features](NOTICES.md).

The publication branch was rebased onto `eeffb7cd3efbb61534f1266ee90c9d6510729cbe`, preserving the merged #181 and #182 plan rows. The rebased code commit `0709094d52470dbb43687aee3e666ae77951bfa1` contains the exact proof inputs and three shared Pierre resources from historical specimen source `5ff85365343f22deaa347ee5d4d361c5e5aeb0a1`. The lean specimen's bundled input files match that historical source. The publication commit adds this report and corrects one scope paragraph in the bundled [dependency notice](NOTICES.md). That publication text affects future bundle bytes. The recorded size, executable and signed DMG hashes refer to the unchanged historical specimens.

**Rune failed both required signed size gates.** Generic and lean profiles missed the absolute and overhead limits for both the universal app and the UDZO DMG. The fixture ran on Apple Silicon with positive app-owned keyboard and document-host results. Live VoiceOver, external keyboard and copy, physical Intel rendering, macOS 15 appearance, actual Reduce Transparency, mixed-scale display placement and Spaces remain unqualified. The Rune phase is complete and the longer Rune/SwiftUI comparison was stopped at the size gate. Issue #180 remains in progress for the pinned GPUI proof.

## Native results

Release fixture `f255ef0129ac136b180b16fbd3acaee224551512` ran with a hardened Developer ID signature as arm64 on an Apple M5 Pro, macOS 27.2.1 (26B131), Xcode 27.2 (27B52). The fixture uses one 1× 1920 × 1080 desktop, a 440 × 152 dashboard, 820 × 620 Settings window and 960 × 640 review window. The visible document viewport was 932 × 514 on each arm. The final palette check and offline signed package inspection used `5ff85365343f22deaa347ee5d4d361c5e5aeb0a1`. Its only runtime change selects the app's requested appearance in the Rune palette.

| Gate | Observed result and limit |
| --- | --- |
| Status item, anchor and lifecycle | The real NSStatusBarButton action opened a key Rune launcher panel and reopened it at the same anchor. Its AppKit button rect was (1317, 1051, 22, 28); the panel was (1108, 895, 440, 152) on that display at 1×. App-owned Escape and a queued click in the fixture viewer dismissed the panel. A task-owned app was frontmost before, during and after the launcher check. Mixed-scale displays, other Spaces and external outside click remain unverified. |
| Settings and Dock | App-owned More → Settings and Command-comma moved focus into Settings and hid the launcher. Opening and closing the last visible Settings or PR window changed the native Dock policy. Saved-On and multi-window visibility remained separate scenarios. |
| Native view keyboard | Without the document adapter and opt-in focusability, the test entered WebKit and repeated Tab stayed there. The final fixture adds bounded Tab handling within the documents and passes the edges to Rune’s `NativeView::tabbed_out`. App-owned Tab and Shift-Tab crossed both boundaries between Rune buttons and the real documents. The control reported `AXButton` for the Rune Review action and `AXTextArea` for Review comment. On one reverse Conversation entry, DOM focus reported Reply briefly before the reference received focus during the same key turn. Live VoiceOver and external input are open. |
| Documents and synthetic review | Both WebKit hosts rendered using separate nonpersistent stores and local assets. The Conversation fixture link was denied by the navigation delegate. Pierre produced a visible, hit-testable fixture line and selected old lines 1–2 and new lines 1–3 through drag. A native composer preserved its draft after rejection, recorded a synthetic receipt on retry, and returned focus to either the native Review button or the Conversation reply. Two retained callbacks after revision change and one after close were rejected. System clipboard verification is open. |
| Appearance and images | App-owned PNGs cover both light arms with matched fixture and dimensions. Rune frames and WebKit snapshots have different capture boundaries. An owned-window capture failed under the current TCC configuration. The palette fix was verified with dark native content and dark WebKit documents. The fixture's forced-flat mode exercised the flat render path. Actual macOS 15 appearance and the system Reduce Transparency setting are open. |
| Architectures and Metal | Both local bundles have arm64 and x86_64 slices, `LC_BUILD_VERSION` minimum macOS 15.0, and inspected load commands for both slices. Rune logged `driver: "rune metal"`, `backend: Metal` for the dashboard and viewer on Apple M5 Pro. Local execution was arm64 on macOS 27.2.1. |
| Limited signing and packaging | Both offline Developer ID Application bundles passed strict verification and the hardened-runtime flag inspection. Each signed UDZO DMG passed `hdiutil verify`, codesign and checksum verification. The mounted fixture verified and contained the same executable bytes. Both images detached. This is local proof packaging. Gatekeeper, notarization and installed release rollback require the relevant production work orders. |

## Hosted proof

[First fork-only macOS 15 run](https://github.com/ipavlidakis-bot/gh-orchestrator/actions/runs/49794111729) used source `d96777c09dfbd5f09bcbe0483d018f38650caebd`. The Intel VM reported native x86_64 macOS 15.8.3 (24H241), Xcode 16.4, 104 GiB free and an Apple Paravirtual Metal device. Its generic Release compilation was canceled at the 18-minute job deadline before app launch. The arm64 job never acquired a runner because of capacity. These are hosted infrastructure outcomes and leave the runtime gates open.

[Second fork-only macOS 15 run](https://github.com/ipavlidakis-bot/gh-orchestrator/actions/runs/49797907642) uses the later source `5ff85365343f22deaa347ee5d4d361c5e5aeb0a1`, with optimization disabled for the smoke after the first compile timed out. The [arm64 job](https://github.com/ipavlidakis-bot/gh-orchestrator/actions/runs/49797907642/job/153422115128) was canceled while waiting for runner capacity. The [Intel retry](https://github.com/ipavlidakis-bot/gh-orchestrator/actions/runs/49797907642/job/153422114631) was still in its build and launch step at publication. Hosted runtime evidence has its own profile and hardware limits. It cannot provide physical display interaction or Developer ID signing evidence.

## Frozen performance protocol

The lead approved these limits after reviewing the SwiftUI A/A preflight and before any Rune A/B. The comparison uses the same fixture, renderer bytes, appearance, machines, window sizes and release settings, with the control's SwiftUI build and the candidate's declared Rune profile. Capture both arms separately and report distributions and paired Rune−SwiftUI values. Retain the source SHA, build flags, signed executable hashes, runtime OS and attributable processes per run. Each budget applies to this isolated proof. The integrated comparison belongs to #190.

| Metric | Absolute cap | Paired candidate overhead cap | Method and sample count |
| --- | --- | --- | --- |
| Warm reopen | 120 ms p95 | +40 ms p95 | 30 alternating warm pairs. Driver request to native key-window notification is an interaction proxy. Record useful dashboard presentation separately if measured. |
| First useful diff | 1,500 ms p95 | +250 ms p95 | 30 alternating fresh process/viewer pairs. Viewer request through the first clipped, hit-testable Pierre fixture line. Keep warm measurements separate. |
| Hidden CPU and wakeups | 0.5% of one core | +0.25 percentage point and ≤2 added wakeups/s | Five pairs with 60 s samples after 15 s quiet. Read cumulative counters from each attributable process over matched windows. |
| Hidden GPU | 1% device activity | +0.5 percentage point | Same idle windows and attributable device activity. Report unqualified if it cannot be attributed. |
| Physical footprint | 80 MiB hidden and 240 MiB open | +35 MiB hidden and +70 MiB open | Maximum simultaneous owned footprint including attributable WebKit workers. Record process-identity proof and sample cadence. |
| Clean and incremental build | 240 s clean and 30 s incremental | +180 s clean and +20 s incremental | Three matched build trials from identical warmed dependency/cache states with comparable changes and signing boundaries. |
| Peak build disk | 2.5 GiB | +2 GiB | Peak live occupied build bytes above identical starting caches across each timed build. |
| Hardened universal bundle | 24 MiB | +14 MiB | Sum bundle file bytes for the matched signed two-slice artifacts. |
| Signed UDZO DMG | 10 MiB | +6 MiB | Exact compressed signed artifact bytes from the same package method. |

### Control preflight

Exact `f255ef0129ac136b180b16fbd3acaee224551512`, hardened Developer ID universal Release running arm64, Mini Apple M5 Pro, macOS 27.2.1 (26B131), 1× light. Thirty alternating SwiftUI-only A/A pairs per workload. The reopen measurements start after a warm-up. The diff measurements start with a fresh process and viewer, retaining shared OS caches.

| Workload, in ms | Arm A p50 / p95 / range | Arm B p50 / p95 / range | Paired B−A p95 / maximum absolute |
| --- | --- | --- | --- |
| Warm request to native key | 1.405 / 2.270 / 0.736–2.433 | 1.353 / 2.019 / 0.815–3.185 | +0.940 / 2.095 |
| Fresh viewer to hit-testable Pierre line | 255.142 / 267.062 / 234.807–327.077 | 252.679 / 267.701 / 230.633–267.753 | +16.027 / 76.696 |

Both measured timings are below the absolute bounds. The measurement did not exercise formal Rune timing, process and WebKit worker attribution, GPU attribution, clean or incremental build time, or peak build disk.

The existing `proc_pid_rusage` collector's self-test confirmed the app-process identity checks and native CPU units on this Mini. The public WebKit SDK headers expose process termination callbacks and no worker PID for this fixture. The Metal System Trace template is installed. Verification of owned WebKit worker identities and per-process GPU attribution remains open, so the aggregate idle and footprint gates remain unqualified.

### Generic Cargo Release signed size

Exact `5ff85365343f22deaa347ee5d4d361c5e5aeb0a1`, with the same proof document resources and signing policy. Sizes are logical bytes. Both metrics miss the candidate absolute and overhead caps.

| Artifact | SwiftUI bytes | Rune bytes | Rune overhead |
| --- | ---: | ---: | ---: |
| Universal signed app | 5,501,326 | 81,629,923 | 76,128,597 |
| Signed UDZO DMG | 1,663,753 | 36,593,003 | 34,929,250 |
| arm64 executable slice | 286,160 | 37,044,016 | 36,757,856 |
| x86_64 executable slice | 262,592 | 39,638,752 | 39,376,160 |

The shared Pierre bundle accounts for about 4.7 MiB per arm. The executable slices dominate the gap. The fixture inherited Cargo's default Release profile because dependency workspace profiles do not apply downstream. The pinned Rune workspace documents `release-lean` with size optimization, fat LTO, one codegen unit, stripped symbols and aborting panics.

### Lean-profile size check

The bounded check used the same `5ff85365343f22deaa347ee5d4d361c5e5aeb0a1` source, lock, features, synthetic fixture, Pierre bytes, compiler and deployment target. It used the five Rune lean profile settings below in a fresh task-owned Cargo target directory. The macOS fixture's build script invokes Clang for the same ARC/AppKit/WebKit adapter in each build.

```sh
CARGO_PROFILE_RELEASE_OPT_LEVEL=z \
CARGO_PROFILE_RELEASE_LTO=fat \
CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 \
CARGO_PROFILE_RELEASE_PANIC=abort \
CARGO_PROFILE_RELEASE_STRIP=symbols \
  Proofs/RuneMacOS/build.sh rune universal "$AGENT_RESULTS_DIR/rune-lean-size-probe"
```

| Artifact before Developer ID signing | Bytes |
| --- | ---: |
| Universal app | 32,487,861 |
| Universal executable including fat headers and alignment | 27,571,696 |
| arm64 executable slice | 12,039,664 |
| x86_64 executable slice | 15,519,032 |
| Shared Pierre JavaScript | 4,839,543 |
| Pierre license | 66,028 |

The pre-signing app was 6.98 MiB above the absolute cap and 11.74 MiB above the overhead cap using the 5,501,326-byte signed SwiftUI control. This build supplied the exact package specimen. Build performance requires the separate paired trials.

The Mach-O `__TEXT,__text` section accounts for 9,031,744 arm64 bytes and 12,726,053 x86_64 bytes in the lean build. The next largest section, `__TEXT,__const`, accounts for 1,606,416 and 1,592,880 bytes respectively. These section sizes describe the executable composition without assigning bytes to individual crates.

`panic=abort` makes panics process-fatal, including Rust panics that Rune might otherwise contain with `catch_unwind`, such as its presentation timing worker. Native callbacks already use a non-unwinding C ABI. The release executable's panic behavior needs to be considered independently of unit tests run under Cargo's test harness.

### Lean-profile signed size and smoke

The retained specimen was copied byte for byte before signing. Both slices passed strict Developer ID verification with hardened runtime and minimum macOS 15.0. The signed APFS UDZO DMG passed local code-signing and image integrity checks. Its read-only mount contained the same signed executable and resources, and the image detached successfully.

| Artifact | Signed lean Rune bytes | Signed SwiftUI bytes | Rune overhead bytes | Difference from absolute / overhead cap |
| --- | ---: | ---: | ---: | ---: |
| Universal signed app | 32,587,763 | 5,501,326 | 27,086,437 | +7.08 / +11.83 MiB |
| Signed UDZO DMG | 17,768,274 | 1,663,753 | 16,104,521 | +6.95 / +9.36 MiB |
| arm64 executable slice | 11,988,032 | 286,160 | 11,701,872 | — |
| x86_64 executable slice | 15,658,768 | 262,592 | 15,396,176 | — |

The exact signed executable SHA-256 is `5f08895436464b906d689fe0e3b36d3adcaa27cb2ac67e381e170ef737d43ae2`. The signed DMG SHA-256 is `104413d883cb25a5d4698cd85d3d0a98227976060084fcc064e647574ccae7e1`. Its focused local launch on the Mini ran arm64 on macOS 27.2.1 (26B131), reported direct Rune Metal on Apple M5 Pro for the dashboard and viewer, produced a hit-testable Pierre line and exited normally. This smoke exercised the signed lean path. The earlier interactive results used the generic Release profile.

For reproduction, build the lean and SwiftUI universal bundles on the same host. Stage a copy of each bundle by itself. Use the same Developer ID Application identity and `codesign --force --options runtime --timestamp=none` for each bundle. Create APFS UDZO images with `hdiutil create -fs APFS -format UDZO -srcfolder` and the same compression settings. Sign each DMG with the same identity and `--timestamp=none`, then use `hdiutil verify` and compare the read-only mounted executable. Measure the sum of logical bundle file lengths and the exact DMG length. Run the signed executable with `--metal-smoke`, an isolated fixture HOME and no credentials. Check both direct Metal adapter markers and `useful-diff` before exiting.

## Handoff for the pinned GPUI proof

The plan pins GPUI 0.3.0 at `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`. Reuse the [local documents and patch](Fixtures), [AppKit and WebKit fixture adapter](Mac/ProofPlatform.m), [SwiftUI control](Mac/SwiftUIControl.swift) and [timing driver](measure.py). The documents use the same checked-in Pierre resources and the control shares their bytes and viewport. Preserve the synthetic composer scenario, platform observation points and independent keyboard and VoiceOver evidence.

The package limits were frozen before candidate measurements and apply to the same isolated proof contract. The successful signed runtime smoke establishes that the lean package works on the Mini. Its size remains above the limits after stripping and LTO, with the two executable slices accounting for most of the excess. Keep the fixture and limits matched for the fallback comparison. The production integration and release retain their own qualification.

## Static and isolated build checks

Tuist project generation, the locked arm64 Cargo Release unit test, formatting, SwiftUI/Rune fixture bundle builds, plist and script syntax, relative links and Git whitespace checks passed. Clippy completed with one style warning about a nested conditional in the screenshot path. The existing app-launching repository verify script would stop the resident app, so the isolated fixture used its own build and launch path.
