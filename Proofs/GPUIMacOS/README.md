# GPUI macOS toolkit fixture

This isolated fixture exercises GPUI 0.3.0 at `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9` for [#180](https://github.com/ipavlidakis/gh-orchestrator/issues/180). It uses the exact [SwiftUI control, AppKit and WebKit host, and documents](../RuneMacOS/README.md) from the Rune phase. The [frozen gate criteria and comparison method](../RuneMacOS/RESULTS.md#frozen-performance-protocol) apply to this proof. See the [qualification record](RESULTS.md) for specimen identity, observations and open gates.

The crate uses GPUI's Rust 1.100.0 compiler pin. Both GPUI crates disable default features. The measured profile enables `runtime-shaders` explicitly. GPUI uses its direct macOS Metal renderer and compiles shaders through Metal on window creation. Fresh process runs retain any startup shader cost. The offline shader path requires the optional Xcode `MetalToolchain` component. On Xcode 27.2 (27B52) both slices of the offline build stopped with “cannot execute tool 'metal' due to missing Metal Toolchain.” The runtime-shader build succeeds with the installed Xcode SDK and no additional component.

Run from the repo root with a task-owned Cargo target directory, temporary directory and fresh output directory.

```sh
Proofs/RuneMacOS/build.sh swiftui universal "$AGENT_RESULTS_DIR/swiftui-control"
Proofs/GPUIMacOS/build.sh universal "$AGENT_RESULTS_DIR/gpui-proof"
```

Use the shared [timing driver](../RuneMacOS/measure.py) with these bundles. It measures the app-owned request and window-key markers and the shared visible Pierre line marker. External input, live VoiceOver, native macOS 15 and Intel execution require separate evidence.

## Exercise the signed fixture

Stage and sign both bundles using the [Rune packaging procedure](../RuneMacOS/RESULTS.md#lean-profile-signed-size-and-smoke). The signed GPUI fixture accepts `--metal-smoke` with a fresh `CFFIXED_USER_HOME` and an empty credential environment. Its log should show `gpui-metal-layer` for roles 1 and 3, each with a nonzero drawable, and `useful-diff` before normal exit.

The shared [stdin driver and interaction steps](../RuneMacOS/README.md#interaction) use `GHO_PROOF_DRIVER=1`. Command evidence is app-owned. An ordinary first-open run and any subsequent LaunchServices reactivation should use separate logs. Verify both documents, the native Review comment input, synthetic rejection and receipt, focus return and stale callback rejection.

The optional Cargo feature `visual-readback` enables GPUI's test-support frame API for screenshot runs. Use `GHO_PROOF_SHOTS` and the driver's `capture` command. It writes the GPUI buffers separately from the native WebKit snapshots. Benchmark and signed specimen builds use the `runtime-shaders` feature without `visual-readback`.
