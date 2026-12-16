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
| First-open activation | A raw executable launch and an ordinary LaunchServices launch each produced a visible regular viewer after the app-owned request, while the app remained inactive and no app key window was reported. A second LaunchServices open after the regular window existed granted activation and AppKit key events. That separate run is the scope of the regular-window input results below. Physical first-open keyboard behavior remains open. |
| WebKit documents | Both shared nonpersistent document views rendered. The Conversation fixture link was denied by its navigation delegate. After explicit reactivation, app-queued Tab and Shift-Tab crossed the GPUI/WebKit boundary in both directions for each document. Queued drags selected old lines 1–2 and new lines 1–3. System clipboard readback and live VoiceOver remain open. |
| Review and close | After the shared Conversation Reply action, AppKit reported `AXTextArea` with label “Review comment.” A queued key entered a draft. The synthetic first attempt was rejected and preserved input/focus. Retry recorded its receipt and restored Conversation focus. Two callbacks after revision change and one after close were rejected. Closing the last viewer with saved Dock Off hid the Dock application. Saved Dock On and overlapping close/order-out cases require separate verification. |
| Appearance | The opt-in GPUI frame readback and WK snapshots captured synthetic light and dark states at original 1× size. Dashboard and Settings frames measured 440 × 152 and 820 × 620. Viewer shells measured 960 × 640 with 932 × 514 native document snapshots. The GPUI readback excludes system blur, chrome, the native editor and WebKit content. Screen capture stayed unavailable under current permissions. Actual Reduce Transparency and macOS 15 appearance remain open. |

The fixture leaves the shared navigation and credential boundaries in place. Its review state and receipts are synthetic. GPUI composes the review form and owns its draft and state, while AppKit supplies the multiline text-input view.

## Hosted macOS 15 smoke

A [fork-only workflow](https://github.com/ipavlidakis-bot/gh-orchestrator/actions/runs/49804771474) uses source `16786d0c3fbebebae06228ac2895ba3dfe849b6b`, before the local change that restores focus after switching an already focused document. The workflow builds the same production-independent Release profile with the upstream runtime shader feature and uses ad hoc signing. The [Intel job](https://github.com/ipavlidakis-bot/gh-orchestrator/actions/runs/49804771474/job/153445866562) passed on native x86_64 macOS 15.8.3 (24H241) with Xcode 16.4 and Rust 1.100.0. It created both live Apple Paravirtual Metal layers and reached the shared hit-testable Pierre marker. The [arm64 job](https://github.com/ipavlidakis-bot/gh-orchestrator/actions/runs/49804771474/job/153445866059) was queued at the time of this record. The hosted result covers Intel execution and virtualized graphics. Physical interaction, physical Intel graphics and Developer ID evidence require separate runs.

## Remaining qualification

Use the [frozen measurements](../RuneMacOS/RESULTS.md#frozen-performance-protocol) and keep the result of each required gate independent. The first Mini slot established package size and focused interaction. Formal A/B measurements are pending for 30 warm pairs, 30 fresh-diff pairs, five paired 60-second idle windows, owned footprint and GPU attribution, and three matched build trials. The checked shared fresh-diff proxy starts at viewer request, after dashboard prewarm. Retain the additional process-launch-to-useful interval so the initial runtime shader compile is visible. The hidden and open app-only measurements can be retained as diagnostic values if worker identity is unresolved.

Tuist generation, locked universal builds, format and whitespace checks passed. The baseline project launch helper stops matching app processes. The isolated fixture tests used task-owned processes and left the resident app running.
