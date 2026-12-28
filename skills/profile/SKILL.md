---
name: profile
description: Measure GHOrchestrator startup, menu-bar responsiveness, PR diff rendering, CPU, memory, or release size.
---

# Profile

Read the [shared workflow](../common.md).

1. Define the user action and metric before recording. Record the candidate SHA, configuration, architecture, macOS version, hardware, fixture size, and relevant app state.
2. Use the [render fixture](../test/references/macos-checks.md#render-fixture) for dashboard and viewer workloads, and the signed `large-reads` journey for large diffs. Use Instruments or `xcrun xctrace list templates` for CPU, allocations, or launch measurements when the symptom warrants a trace.
3. Measure a baseline and candidate under matching conditions. Repeat measurements and keep cold and warm runs distinct. For package size, compare matching Release configurations and architectures. Report the DMG and app contents separately.
4. Report values with units, variation, and the measured interval. Distinguish JavaScript or layout timing from end-to-end AppKit/WebKit interaction latency. Save traces outside Git and keep private repository data out of them.

Use deterministic fixtures where possible. If a live request hits a rate limit, stop the repeats and report the gap. A passing performance test supports only its named workload and bound.
