---
name: development
description: Implement or fix GHOrchestrator behavior in the macOS app, Swift packages, or bundled PR diff renderer.
---

# Development

Read the [shared workflow](../common.md).

1. Identify the expected behavior and find its entry point, state owner, callers, and tests. Check persisted settings, asynchronous refreshes, and failure states when they affect the change.
2. Keep SwiftUI views, settings binding, lifecycle, and operating system integration in `App/`. Keep OAuth request construction and token polling, credentials, GitHub transport, and mapping in the active core package. Check `Project.swift` and the GitHub integration plan before assuming which package the app imports.
3. Keep `Packages/GitHubCore` standalone. Inject credentials, endpoints, transport, and time. Expose typed operations on `GitHubClient`, add DocC for public contracts, and keep services internal.
4. Reuse existing state owners, types, and fixtures. Preserve cancellation and partial-failure semantics. Use existing dependency wiring and the locally bundled Pierre renderer for PR diffs.
5. Run the relevant [verification](../test/SKILL.md) and review the diff against the original scope. Update the claimed task with results.

## Native UI changes

Read [DESIGN.md](../../DESIGN.md) before editing a view. Identify the affected surface, existing component or token, and a reference screen. Use the existing `StatusChip`, `SettingsGroup`, `SettingsRow`, or header icon helper where it fits. Check icon labels and help, keyboard focus, native window behavior, light and dark appearance, and the flat Settings fallback where affected. Compare captures at the same size, appearance, and data state. Use [UI evidence](../test/references/macos-checks.md#ui-evidence) for the existing rendering fixtures.

For `script/pr-diff/` changes, check the [renderer workflow](../../script/pr-diff/README.md). Keep generated renderer resources in sync with their source when the change affects the bundle. Verify the native WebKit bridge behavior with the relevant tests.
