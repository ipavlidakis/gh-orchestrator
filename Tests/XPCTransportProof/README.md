# Signed XPC transport proof

The proof uses the real `GHOrchestrator` Tuist target and its native **Embed XPC Services** phase. The opt-in compiler setting selects a synthetic client entry point and marks that build in its signed Info.plist. The default archive starts SwiftUI. The proof client starts without opening settings, Keychain, or GitHub and exchanges only a nonce, service PID and build number.

Both ends install a macOS 13+ `NSXPCConnection.setCodeSigningRequirement` before resuming the connection. Each requires an Apple-issued signature from the configured build team and the other bundle's signing identifier. The application's requirement checks incoming messages from the service. A service with the wrong signature can receive the nonce, but the client rejects its reply. Future credentials and feature requests must wait for a verified response. Use `NSXPCListener.service()` for the private bundled listener. The SDK limits the listener-wide setter to anonymous and named Mach-service listeners. The app and helper deploy to macOS 15.0.

[Apple connection requirements](https://developer.apple.com/documentation/foundation/nsxpcconnection/setcodesigningrequirement(_:)) · [Bundled service layout](https://developer.apple.com/documentation/bundleresources/placing-content-in-a-bundle) · [Code-signing requirements](https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements)

## Build and run

Source the task's AI Butler environment. Use the existing Tuist toolchain, set `XPC_SIGNING_TEAM` and `XPC_DEVELOPER_ID` for the authorized local identity, and choose a new result and archive name for each run. Omit `GH_XPC_PROOF_SWIFT_FLAG` to archive the default app. Archive the two variants to distinct paths.

```bash
set -o pipefail
TUIST_LEGACY_BACKEND_REFERENCE=1 tuist generate --no-open
xcodebuild archive -workspace GHOrchestrator.xcworkspace -scheme GHOrchestrator \
  -configuration Release -destination 'generic/platform=macOS' \
  -derivedDataPath "$AGENT_XCODE_DIR/xpc-release-proof" \
  -resultBundlePath "$AGENT_RESULTS_DIR/xpc-release-proof.xcresult" \
  -archivePath "$AGENT_RUN_DIR/xpc-release-proof.xcarchive" \
  DEVELOPMENT_TEAM="$XPC_SIGNING_TEAM" CODE_SIGN_STYLE=Manual \
  CODE_SIGN_IDENTITY="$XPC_DEVELOPER_ID" \
  MARKETING_VERSION=0.7.0 CURRENT_PROJECT_VERSION=58 \
  GH_XPC_PROOF_SWIFT_FLAG=-DXPC_TRANSPORT_PROOF \
  2>&1 | tee "$AGENT_LOG_DIR/xpc-release-proof.log" | xcsift -w

archive_app="$AGENT_RUN_DIR/xpc-release-proof.xcarchive/Products/Applications/GHOrchestrator.app"
./script/verify_xpc_transport.sh "$archive_app" "$AGENT_RUN_DIR" "$XPC_DEVELOPER_ID"
```

The runner copies the bundle into a fresh evidence directory and checks the idle client, lazy launch and a same-client reconnect after terminating its own verified service. The client checks that the responding executable is the embedded helper in its running bundle, including after App Translocation. The optional signing identity produces four disposable variants. Each changes the signing identifier or uses an ad hoc signature on exactly one peer while preserving both bundle identifiers. The client must receive `4102` when it rejects the service. When the service rejects the client, the client sees interruption or invalidation. Correlate that client PID with the helper's `Backend.peer[PID]` connection in unified logs. Confirm `Received message forbidden due to code signing requirement` on that helper connection and no `Handled synthetic transport probe` for the helper PID. Keep a positive run alongside the negative cases.

On another authorized Mac, run the script with the same signed proof app and omit the signing identity. No private key is needed. To replay rejection, copy the four prepared variants and run their bundled executable with `expect-client-rejection` or `expect-service-rejection` as appropriate. Record OS, architecture, provenance of each signed fixture and relevant OS log lines. Use the signed probe's `round-trip` mode to check a mounted or installed copy.

## Local packaging

Use the [distribution procedure](../../skills/release/references/delivery.md) to stage the archive app, create and Developer ID-sign an image, notarize via the existing profile, staple, and assess the DMG and mounted app. The proof archive uses the ordinary package layout and signing settings. Keep proof images local. Verify strict nested signatures, hardened runtime, entitlements, deployment and both Mach-O slices in the default archive and the staged proof. Log the architecture actually used when running the probe.

For install checks, use a task-owned staging directory. Record the 0.6.0 release image digest before copying the old app and replacing it with the proof. Test service replacement separately with two signed probe builds. Run the first, observe its helper PID, exit the client, wait for that helper to exit, replace the app bundle, and verify that a new PID returns the replacement build. The XPC proof client bypasses app settings, OAuth and Keychain. Installed session compatibility is tested in #48.
