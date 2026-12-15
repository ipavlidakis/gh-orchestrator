# Rust GitHub core

This crate implements an offline read coordinator against the Swift
`GitHubReadCoordinator` policy. It runs with the Rust 1.91.1 toolchain used by
the dashboard pilot and has no Cargo dependencies.

## Driver contract

- Serialize operations through one `ReadCoordinator` per backend instance.
  Install host-admitted credentials in connection order after provisioning
  succeeds. A `CredentialScope` names that physical installation. Pin a
  `ReadScope` separately for a compound workflow.
- Detach the matching installation on disconnect to cancel its work and suspend
  authenticated admission. Reconnect with the retained session identity and a
  fresh lease to reuse validators and throttle state. Reject a credential only
  against the installation that received the failure. A current rejection,
  explicit account retirement, or account replacement clears retained state.
  Use a fresh session identity for new credentials and generate both identifiers
  independently of credential material.
- Pass credential-free feature inputs only. REST reads use GET and GraphQL
  queries use POST. The transport resolves authorization privately from the
  opaque lease and overrides the appropriate conditional header. It disables
  ambient HTTP caches and cookies.
- On a transport callback, pass the exact `AttemptId` to `complete`. On timer
  wake, call `wake_retries` and rearm for the new `next_retry_at`. Recompute the
  schedule after cancellation, invalidation, and credential changes. Deadlines
  and clock readings use the same nondecreasing timeline.
- Deliver returned completions to their subscribers. If delivery crosses a
  scheduling boundary, recheck subscriber cancellation and `is_current` before
  publishing success. The coordinator accepts a late transport callback and
  ignores it after retirement, cancellation, or a retry.
- The transport boundary exposes scope, attempt, request, and conditional
  validator on send, with wire status and decoded bytes available at completion.
  Fixtures can observe these inputs, subscriber outcomes, and retry deadlines.

The adapter supplies decoded response bytes, cache header values, and typed
throttle metadata. In full Rust mode the Rust transport layer will own raw HTTP
header and GraphQL throttle classification, quota observation, and timing
conversion. The application and dashboard pilot continue to use their existing
Swift coordinator. Shared fixture replay, transport, and native integration are
follow-on work.

## Offline verification

From this directory, run the tests using a task-owned target directory.

```sh
cargo test --frozen --offline --jobs 4 --target-dir "$AGENT_RUN_DIR/cargo-target"
```

The deterministic tests use an in-memory transport and virtual clock to control
request order, response timing, and late completion.
