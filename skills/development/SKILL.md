---
name: development
description: Implement or fix GHOrchestrator behavior in the Rust workspace, macOS adapters, or bundled PR diff renderer.
---

# Development

Read the [shared workflow](../common.md).

1. Identify the expected behavior and find its entry point, state owner, callers, and tests. Check persisted settings, asynchronous refreshes, and failure states when they affect the change.
2. Find the owning layer in [ARCHITECTURE.md](../../ARCHITECTURE.md). Put feature state and policy in FeatureCore, GPUI views in FeatureUI, and native integrations behind the existing ports. Check `Project.swift` for Swift and ObjC source membership.
3. Put authenticated GitHub operations and provider response policy in `Packages/RustGitHubCore`. Keep scheduling, scoped replay and the runtime ABI in `XPC/RustBackendBridge`. For Swift reference work, keep `Packages/GitHubCore` standalone and use DocC on public contracts.
4. Reuse existing state owners, types, and fixtures. Preserve cancellation and partial-failure semantics. Use existing dependency wiring and the locally bundled Pierre renderer for PR diffs.
5. Run the relevant [verification](../test/SKILL.md) and review the diff against the original scope. Update the claimed task with results.

## Native UI changes

Read [DESIGN.md](../../DESIGN.md) before editing a view. Identify the affected surface, existing component or token, and a reference screen. Map the interaction in [UI_PATTERNS.md](../../UI_PATTERNS.md). Reuse `status_chip`, `form_group`, `setting_row`, or `toolbar_icon_button` from DesignSystemUI where they fit. Check icon labels and help, keyboard focus, native window behavior, light and dark appearance, and the flat Settings fallback where affected. Compare captures at the same size, appearance, and data state. Use [UI evidence](../test/references/macos-checks.md#render-fixture) for the existing rendering fixtures.

For `script/pr-diff/` changes, check the [renderer workflow](../../script/pr-diff/README.md). Keep generated renderer resources in sync with their source when the change affects the bundle. Verify the native WebKit bridge behavior with the relevant tests.
