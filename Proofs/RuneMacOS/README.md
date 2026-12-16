# macOS toolkit fixture

This fixture tests the Rune launcher panel and WebKit view embedding for [#180](https://github.com/ipavlidakis/gh-orchestrator/issues/180). It uses one AppKit status item, one Rune main-thread event loop, a Settings window, and a PR with a Conversation document, the checked-in Pierre diff renderer, and a Rune review composer. The SwiftUI control shares the AppKit status-button anchor, document hosts, assets, synthetic data and native timing markers. Both arms use fixture-only bundle identities. All review receipts are synthetic.

The work order owns this directory. The production integration owns the portable state, signed helper transport and production target graph. [Proof handoff](../../PLAN-rust-frontend.md#proof-handoff) · [Dependency record](NOTICES.md)

## Build an isolated bundle

Use a task-owned Cargo target directory, temporary directory and fresh output directory. Set Cargo and rustup homes to task-owned locations when installing the pinned compiler. The script runs locked Release builds at macOS 15.0 and prints the binary slices and deployment load commands.

```sh
export CARGO_TARGET_DIR="$AGENT_TMP_DIR/rune-target"
export TMPDIR="$AGENT_TMP_DIR"
Proofs/RuneMacOS/build.sh rune universal "$AGENT_RESULTS_DIR/rune-proof"
Proofs/RuneMacOS/build.sh swiftui universal "$AGENT_RESULTS_DIR/swiftui-control"
```

Use `native` in place of `universal` for the current host slice. Verify the pinned toolchain and fixture unit test from this directory.

```sh
rustc -Vv
cargo fmt --check
cargo test --locked --release
cargo tree --locked --target aarch64-apple-darwin -e features
cargo tree --locked --target x86_64-apple-darwin -e features
```

For local run, sign the new bundle in its task-owned staging area. Ad hoc signing supports the fixture smoke. Record Developer ID and hardened runtime separately for the signed proof. Run the fixture with a fresh `CFFIXED_USER_HOME` and an empty credential environment.

## Interaction

1. Open from the real status button. Exercise first click, reopen, Escape, outside click, and previous app focus. Record the status button and panel frames in points, display scales and Spaces. Open Settings from More and Command-comma. Verify the Dock policy when the last regular window closes or orders out, with the preference both off and on.
2. Open **Add a fixture line**, use **Conversation** and **Files changed**, and Tab and Shift-Tab through each boundary. In Conversation, open the fixture link to exercise the navigation denial, then activate the named reply control. In Files, drag old lines 1–2 and new lines 1–3. Verify selection, copy, and a review of selected lines.
3. Enter a draft. The first submit receives a synthetic rejection and the second submit in the same composer receives a receipt. Check draft retention, focus and dismissal. Use **Change revision** or the fixture **Close** button after a WebKit completion is held, and verify rejection of its old revision.
4. Repeat with actual VoiceOver and keep those results separate from keyboard and accessibility tree observations. Repeat on native Intel, macOS 15 and mixed-scale displays, and exercise real Reduce Transparency. `GHO_PROOF_APPEARANCE=light|dark` sets this app's appearance. `GHO_PROOF_FLAT=1` exercises the fixture's flat palette without writing system settings.

The optional stdin driver is enabled with `GHO_PROOF_DRIVER=1`. Its commands exercise this app's AppKit event queue and fixture actions. Use one command per line. The driver accepts `status`, `tab`, `backtab`, `enter`, `escape`, `settings-key`, `draft-key`, `focus`, `conversation`, `files`, `replace`, `close`, `capture`, `quit`, and `click ROLE X Y` or `drag X Y END_X END_Y`. Roles 1, 2 and 3 refer to the dashboard, Settings and viewer. Coordinates are content points from the owned window's top left. `GHO_PROOF_SHOTS` points to a fresh task-owned screenshot directory. Rune frame readback covers the Rune surface. WebKit snapshots cover the mounted document. System materials, window chrome and cross-process interaction need native capture or direct observation.

The `--metal-smoke` argument opens a single fixture review and logs the live Rune GPU adapter and useful Pierre marker. It is suitable for a bounded, isolated runtime smoke on a macOS host. Interactive qualification also uses the status-button and keyboard routes.

## Measurement protocol

Use the paired SwiftUI control on the same host, OS, profile, synthetic review and appearance. Freeze the accepted limits with the project lead after same-arm controls and before formal comparison. Preserve the source SHA, code-signing identity, hashes, sample counts, build settings, display context and process attribution evidence. App-owned input measures the native key-window marker, and first useful diff requires the actual Pierre line to intersect the WebKit viewport and pass hit testing. Keep cold and warm runs separate. The script prints each arm's p50, p95 and range, paired B−A p95 and extrema, and the maximum absolute pair difference.

```sh
Proofs/RuneMacOS/measure.py --a "$CONTROL_APP" --b "$CONTROL_APP" \
  --source "$SOURCE_SHA" --workload reopen --pairs 30 --out "$AGENT_RESULTS_DIR/control-aa-reopen"
```

Use `--workload diff` for a fresh viewer in each process. Measure CPU, wakeups and physical footprint over equal windows with attributable WebKit workers. Require a defensible GPU attribution method before qualifying GPU budgets. Sample build disk from identical warmed dependency/cache states and record the clean and incremental build intervals separately. Measure the signed universal bundle and compressed DMG independently. [Product measurement guidance](../../script/benchmark-native.md#product-and-distribution-measurements)
