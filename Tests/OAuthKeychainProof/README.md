# Isolated OAuth Keychain publication proof

This standalone worker is compiled only with `OAUTH_KEYCHAIN_PROOF`. It links the repository's `KeychainGitHubCredentialStore` and `GitHubSession` sources. Its legacy phases use the existing session decoder, encoder and deletion entry point over an explicitly scoped adapter. The absent and prior publication phases exercise the production Security queries, including reference enumeration, a password-data read for the unique reference and one add or update. The older app binary has no fixture Keychain selection interface and is outside this proof. The app, service and production launch paths do not include this worker.

The worker holds its candidate in memory. An admitted publication makes one update of a known present item or adds one known absent item. The new value contains the compatible root session JSON and an opaque receipt. The worker checks both fields after a lost acknowledgement and never issues a second write. An old save removes the receipt and an old sign-out deletes the item. On restart a fresh worker reads the current item and has no stage to resume. The worker accepts a simulated cancellation at final admission and a simulated acknowledgement loss after the synchronous write. It exercises no real OAuth peer, network or credentials.

## Build and run the offline phases

Use the AI Butler artifact environment from the worktree and coordinate shared compiler time. From the repository root:

```bash
set -e
proof_dir="$AGENT_SWIFTPM_DIR/97-isolated-keychain-proof"
auth=Packages/GHOrchestratorCore/Sources/GHOrchestratorCore/Auth
mkdir -p "$proof_dir"
xcrun swiftc -swift-version 6 -j 4 -module-cache-path "$proof_dir/module-cache" \
  -target "$(uname -m)-apple-macosx15.0" -D OAUTH_KEYCHAIN_PROOF \
  -o "$proof_dir/oauth-keychain-proof" Tests/OAuthKeychainProof/*.swift \
  App/Sources/Backend/SessionControl/OAuthFixture{Publication,ScopedKeychain}.swift \
  "$auth"/{GitHubCredentialStore,GitHubTokenExchangeModels,OAuthAppConfiguration,OAuthPKCE}.swift
/usr/bin/codesign --force --sign - --options runtime \
  --identifier local.ghorchestrator.oauth-keychain-proof "$proof_dir/oauth-keychain-proof"
/usr/bin/codesign --verify --strict "$proof_dir/oauth-keychain-proof"
python3 Tests/OAuthKeychainProof/run.py "$proof_dir/oauth-keychain-proof"
```

The compiler emits expected deprecation warnings for the file-based Keychain APIs. Ad-hoc signing gives each process the same fixture executable identity without accessing a signing Keychain. The default driver run uses an injected in-memory byte store, exercises the lock using independent processes, and confirms that the physical setup entry rejects without explicit activation.

## Physical fixture preflight and run

Obtain the native Mini slot and verify the host and fixture binary before physical activation. Verify the signed candidate and its digest, that the AI Butler scratch is task-owned, and that no prior worker for this run remains. The worker checks that its canonical fixture directory is a private child of that scratch inside the artifact root and outside `Library/Keychains`. Its stable lock is acquired before any Security call. The worker checks that the opened Keychain path matches the expected private file, and it disables Keychain UI in its own process. It will create only two fixed paths inside the freshly generated task directory and will refuse preexisting paths during creation.

After admission, run the already verified binary:

```bash
GH_OAUTH_KEYCHAIN_PROOF_PHYSICAL=approved \
  python3 Tests/OAuthKeychainProof/run.py "$AGENT_SWIFTPM_DIR/97-isolated-keychain-proof/oauth-keychain-proof" --physical
```

The runner restricts read, update and delete to the explicit Keychain using `kSecMatchSearchList` and adds into the explicit Keychain using `kSecUseKeychain`. Both files use the same synthetic service/account. It verifies that the decoy stays intact, including when the primary is empty. A held owner checks that another process rejects before Keychain access. The driver terminates the held empty-stage worker and separately exits the prior-stage worker cleanly. In both cases the next worker waits for exit, obtains the lock and reads the committed value. Legacy resave and delete phases run after the publishing worker exits. The driver checks the user default and search list preferences read-only before setup, after setup, and after the last phase. It prints no preference paths and has no settings setter. It removes its fresh directory after its workers stop. [Apple TN3137](https://developer.apple.com/documentation/technotes/tn3137-on-mac-keychains) · [Apple's private Keychain creation behavior](https://github.com/apple-oss-distributions/Security/blob/main/OSX/libsecurity_keychain/lib/StorageManager.cpp)

A successful run proves observed behavior for the tested file-based API and cooperating fixture processes. It cannot establish an external-writer fence, power-loss durability, or old-binary ACL compatibility. An uncoordinated old process would bypass the lock. Production routing and rollout remain open under [#97](https://github.com/ipavlidakis/gh-orchestrator/issues/97).

## Signed app acceptance

The opted-in signed app also compiles the scoped byte store and singles out the explicit `--oauth-keychain-fixture` entry before regular startup. Its broker uses the scope-aware adapter and the same promotion transaction as the in-memory fixture. The app closes the verified Rust pre-auth connection after publication. It then uses a new ordinary signed connection for the real private HPKE installation. The app checks that authenticated service status matched the broker's new account generation and uses the exact verified task helper. The prior arm first invalidates the old connection, checks that its receipt is retired, and takes a verified retirement acknowledgement from the helper before negotiating OAuth.

After physical admission, use the signed opt-in bundle in a task-only artifact path. The launcher checks its deep signature and compile-gated entry before executing it:

```bash
GH_OAUTH_KEYCHAIN_PROOF_PHYSICAL=approved \
  python3 -B Tests/OAuthKeychainProof/run_app.py "$AGENT_RESULTS_DIR/<task-bundle>/GHOrchestrator.app"
```

The driver gives each scenario its own profile, lock, Keychain and same-label decoy. It waits for the task helper to exit between processes. It checks normalized loopback traffic for successful authorization with absent and prior state, peer loss before admission, provisional write rejection and a successful write with unreadable outcome. The prior success arm suppresses the successful publication acknowledgement and checks exact receipt and session before install. Both successful arms reconnect on an ordinary verified connection without additional OAuth or feature HTTP. A fresh app process starts the normal in-process Swift backend over the same store. It restores the actual authentication state, verifies the exact saved token with one loopback GET, awaits sign-out and checks durable deletion before the final signed-out reopen. The rollback transport accepts only the configured loopback user endpoint, disables proxies, pins the expected authorization value and rejects redirects.

The signed status checkpoint proves authenticated session installation. The loopback GET uses the Swift rollback transport. The existing authenticated Rust fixture keeps its fixed-token gate.

## Signed terminal pre-authentication

`BundledRustOAuthTerminalTests` uses the real signed helper and an injected in-memory credential image. Start `python3 -B Tests/OAuthKeychainProof/oauth_terminal_server.py` and pass its printed loopback address as `TEST_RUNNER_GH_RUST_OAUTH_TERMINAL_FIXTURE_URL` to the signed hosted test. Select only `GHOrchestratorTests/BundledRustOAuthTerminalTests`. The responder uses the shared OAuth handler to validate forms and replaces the first valid poll reply with device denial or token expiry.

Missing configuration fails before constructing a channel or accessing the injected store and emits no fixture requests. Both terminal replies must preserve the initial generation and image, produce no account lookup or authenticated feature HTTP, and leave the ordinary verified service connection signed out. The hosted terminal suite uses neither the physical fixture runner nor the default-location hosted Keychain test.
