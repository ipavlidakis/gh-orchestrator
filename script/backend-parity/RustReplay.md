# Rust read-policy replay

The shared read-policy corpus drives the standalone
[`read_policy_replay` Cargo example](../../Packages/RustGitHubCore/examples/read_policy_replay.rs).
The example invokes the Rust coordinator directly. It emits operation entry
and completion, and its injected transport reports the actual request
representation, conditional header, and clock reading at each send.

From the repository root, source the task artifact environment and use the
crate's pinned Rust 1.91.1 toolchain:

```sh
replay_target="$AGENT_RUN_DIR/cargo-target"
replay_results="$AGENT_RESULTS_DIR/rust-parity"
(
  cd Packages/RustGitHubCore
  cargo build --release --example read_policy_replay --frozen --offline \
    --jobs 4 --target-dir "$replay_target"
)
python3 -B script/backend-parity/replay_rust.py \
  "$replay_target/release/examples/read_policy_replay" "$replay_results"
python3 -B script/backend-parity/verify.py read-policy \
  "$replay_results/rust-read-policy.jsonl" --rust-ownership "$replay_results/ownership.json"
```

The Python driver supplies synthetic responses, translates their raw headers and
error envelopes to typed fixture metadata, and formats the operations and attempts
observed at the Rust boundary. It advances the clock using the Rust retry deadline.
Only the verifier consults the fixture's independent expected results, validators,
and timing. The driver also writes `rust-events.jsonl` with the raw Rust events.
The ownership audit hashes the exact report bytes and uses the standalone
Rust executable as the Swift fallback guard.

Keep the executable or its hash and linkage inspection, the engine and fixture
revisions, the report and audit, and the verifier output. The example uses an
in-memory transport. Raw GitHub response classification, native routing, and
quota observation in the production Rust transport are separate integration work.
