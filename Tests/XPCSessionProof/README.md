# Signed app-owned Keychain and private XPC session proof

The app remains the owner of the file-based generic-password item `GHOrchestrator.github.com` / `oauth-session`. The item lookup, ACL, encoded session, and deletion use the existing store. The service receives the access token, authorization scheme and expiration for the lifetime of a verified connection. OAuth polling and display stay in the app.

## Composition for #49

1. Use one app-owned `XPCSessionBroker` with the deployed `AppGitHubCredentials` adapter. Reserve an attempt with `beginConnection()` before starting the generic handshake on a fresh physical connection. The app builds the private channel on that same connection only after the signing-gated reply passes the generic handshake checks. Its `isCurrent` callback observes the physical connection's lifetime, fenced synchronously on loss. Forward both loss events to `connectionEnded` with the connection ID.
2. Extend the exported interface with `XPCPrivateSessionControl`. Give each accepted physical connection one `XPCServiceSession`. Call `authorizeHandshake()` only from the verified generic handshake handler. Map the two private selectors to `prepare()` and `install(_:)`, as in the signed fixture. Invalidate this service session on interruption, invalidation and service shutdown.
3. Use the broker's account generation for the state and authenticated request fence. Provisioning returns an optional receipt, with `nil` for signed-out state. Only use an authenticated receipt after `checkCurrent`. Run authenticated service work with `withSession` and check the connection and account generation at publication. The device-flow caller reserves an authorization ticket, cancels it when polling is abandoned, and commits the resolved session with the same ticket. Account changes, sign-out and shutdown retire the old physical connection. Recovery begins with a fresh verified connection.

NSXPC code signing checks incoming messages. The private control requests a one-use HPKE public key **after** the app verifies the generic handshake, and the next selector carries only ciphertext with the offer ID and account generation bound to it. This keeps the token private if NSXPC reaches a replacement before the interruption callback. The signed listener rejects unauthorized callers before dispatch.

[Apple's Keychain technote](https://developer.apple.com/documentation/technotes/tn3137-on-mac-keychains) · [NSXPC signing requirement](https://developer.apple.com/documentation/foundation/nsxpcconnection/setcodesigningrequirement(_:)) · [CryptoKit HPKE](https://developer.apple.com/documentation/cryptokit/hpke)

## Host proof

Use the [#46 archive procedure](../XPCTransportProof/README.md) with a fresh result and archive name and both Swift flags on the command line. The proof compiles into the signed app and embedded helper. Generate the explicit Swift reference graph as instructed in the #46 procedure.

```bash
GH_XPC_PROOF_SWIFT_FLAG=-DXPC_TRANSPORT_PROOF \
'OTHER_SWIFT_FLAGS=-DXPC_TRANSPORT_PROOF -DXPC_SESSION_PROOF'
```

Verify the archive app with `codesign --verify --deep --strict`. Run its bundled executable with `host` in a network-denied sandbox. This mode creates a unique synthetic Keychain item and covers private provisioning, helper recovery with a new verified connection, cancellation, account switching, expiry, sign-out and generation rejection. Reuse #46's signing mutations on copies of the archive and run `reject-client` and `reject-service` on the corresponding copies. The proof reports the Cocoa rejection code before private control.

## Installed upgrade and downgrade

Use a dedicated virtual Mac with an empty file-based Keychain selected as the default and unlocked in the same graphical login session as the apps. Deny external network access and keep the install path inside the guest. Pin and verify the public release image, including the original app signature and version 0.6.0 build 57. [Public 0.6.0 DMG](https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.6.0)

Compile [LegacyKeychainFixture.swift](LegacyKeychainFixture.swift) alongside `GitHubCredentialStore.swift`, `GitHubTokenExchangeModels.swift`, `OAuthAppConfiguration.swift` and `OAuthPKCE.swift` from `c17f067411ca22b766464d84afebc8c89342b93b` under `Packages/GHOrchestratorCore/Sources/GHOrchestratorCore/Auth`. Compile with macOS 15 as the minimum. Put the fixture binary at `Contents/MacOS/GHOrchestrator` in a temporary **copy** of the original 0.6.0 bundle, then sign the bundle with the same Developer ID and the original app's designated requirement. Verify the requirement and run the fixture at the staged install path. This exercises the released queries and default ACL under the deployed app identity with Keychain UI disabled. A differently named standalone fixture can allow reads while failing the file-based Keychain's owner check on deletion.

1. Run the signed legacy fixture with `seed` and then `read`. It generates synthetic session material at runtime and refuses to replace an existing item. Replace the fixture bundle with the original 0.6.0 app. Open the installed release and check the account shown in Settings before quitting the task-owned process.
2. Replace the bundle at that install path with the signed candidate and run its executable with `guest-upgrade`. Expect private provisioning and new-helper recovery through the existing item with Keychain UI disabled. The candidate compares the full restored legacy session before and after the helper restart.
3. Replace the bundle at the same install path with the original 0.6.0 release and verify that the downgraded installed app still shows the synthetic account.
4. Reinstall the candidate and run `guest-lifecycle`. It verifies account replacement, expiry, cancelled device authorization, sign-out deletion and suppression of the retired session. Preserve sanitized logs and remove the task-owned guest and image after checking for references.
