# GPUI macOS toolkit fixture

This isolated fixture exercises GPUI 0.3.0 at `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9` for [#180](https://github.com/ipavlidakis/gh-orchestrator/issues/180). It uses the exact [SwiftUI control, AppKit and WebKit host, and documents](../RuneMacOS/README.md) from the Rune phase. The [frozen gate criteria and comparison method](../RuneMacOS/RESULTS.md#frozen-performance-protocol) apply to this proof.

The crate uses GPUI's Rust 1.100.0 compiler pin. Both GPUI crates disable default features. The initial local profile enables `runtime-shaders` explicitly. GPUI still uses its direct macOS Metal renderer and compiles shaders through Metal on window creation. Cold runs retain that cost. The offline shader path needs Xcode's optional Metal Toolchain, which was absent on the Mini.

Run from the repo root with a task-owned Cargo target directory, temporary directory and fresh output directory.

```sh
Proofs/RuneMacOS/build.sh swiftui universal "$AGENT_RESULTS_DIR/swiftui-control"
Proofs/GPUIMacOS/build.sh universal "$AGENT_RESULTS_DIR/gpui-proof"
```

Use the shared [timing driver](../RuneMacOS/measure.py) with these bundles. It measures the app-owned request and window-key markers and the shared visible Pierre line marker. External input, live VoiceOver, native macOS 15 and Intel execution require separate evidence.
