import AppKit
import GHOrchestratorCore
import struct GHOrchestratorCore.GitHubSession
import os

/// Locally signed test composition. It can reach only the negotiated loopback
/// fixture transports and its credential image stays in memory.
@MainActor
enum LoopbackFrontendFixture {
    private static let identifier = "com.ipavlidakis.GHOrchestrator.FrontendLoopbackFixture"
    private static var connection: XPCBackendConnection?
    private static var keepAlive: BackendXPCClient?

    static func run(settings: URL) {
        do {
            guard Bundle.main.bundleIdentifier == identifier,
                  let identity = XPCPeerIdentity(), identity.identifier == identifier + ".Backend",
                  let supplied = ProcessInfo.processInfo.environment["GHO_FRONTEND_LOOPBACK_URL"],
                  let endpoint = URL(string: supplied), XPCSessionMaterial.rustFixturePort(endpoint) != nil
            else { throw BackendXPCFailure.invalidMessage }

            let launchesSignedOut = ProcessInfo.processInfo.environment["GHO_FRONTEND_LOOPBACK_AUTH"] == "sign-in"
            let saved = launchesSignedOut ? nil : GitHubSession(
                accessToken: XPCSessionMaterial.rustFixtureToken, tokenType: "Bearer", username: "fixture"
            )
            // Only a relaunch keeps the credential source that the previous launch selected.
            if ProcessInfo.processInfo.environment["GHO_FRONTEND_LOOPBACK_AUTH"] != "relaunch" {
                UserDefaults.standard.removeObject(forKey: GitHubCLICredentialStore.sourceKey)
            }
            let oauth = ProvisionalOAuthCredentialStore(storage: MemoryImage(saved))
            let store = GitHubCLICredentialStore(oauth: oauth)
            let broker = try XPCSessionBroker(credentials: .init(store: store), dashboardFixtureEndpoint: endpoint)
            let required = BackendXPCCapability.ordinary.union([.rustIntegratedFixture])
            let connection = XPCBackendConnection(
                peer: identity, broker: broker, requiring: required, reportNegotiationFailures: true
            )
            self.connection = connection
            let authorizationClient = {
                BackendXPCClient(capabilities: [], requiredCapabilities: [.rustOAuthFixture]) { _, onLoss in
                    BackendXPCMachConnection(peer: identity, onLoss: onLoss)
                }
            }
            // The fixture never looks for an installed gh.
            let cli = GitHubCLI(
                executables: [ProcessInfo.processInfo.environment["GHO_FRONTEND_LOOPBACK_GH"]].compactMap { $0 }, timeout: 2
            )
            let gitHubCLI = RustFrontendBackendHost.GitHubCLISource(credentials: store, cli: cli) { token in
                try await RustOAuthAuthorization(client: authorizationClient(), broker: broker).authorizeGitHubCLI(
                    token: token, port: XPCSessionMaterial.rustFixturePort(endpoint), requiring: .rustOAuthFixture
                )
            }
            let host = RustFrontendBackendHost(connection: connection, broker: broker, gitHubCLI: gitHubCLI) { showCode in
                try await RustOAuthAuthorization(client: authorizationClient(), broker: broker)
                    .authorize(at: endpoint, onVerifiedPeer: { _ = try verifiedHelper($0) }, showCode: showCode)
                return try store.loadSession()?.username
            }
            let handle = RustFrontendBackendABI.register(host)
            record("loopback started pid=\(ProcessInfo.processInfo.processIdentifier)")
            settings.path.withCString { gh_macos_frontend_run(handle, "fixture-client-id", $0) }
        } catch {
            record("loopback setup rejected")
            exit(EXIT_FAILURE)
        }
    }

    static func control(_ operation: Int32) async {
        if operation == 4 {
            NSApp.appearance = NSAppearance(named: .darkAqua)
            return
        }
        guard let connection else { return }
        do {
            // Validate this specific helper path before exposing any receipt or lifecycle command.
            let channel = try await connection.oauthFixtureStatus()
            let pid = try verifiedHelper(channel.channel)
            switch operation {
            case 1:
                let audit = try await connection.frontendFixtureAudit()
                record("loopback audit pid=\(pid) incarnation=\(channel.status.checkpoint.incarnation)"
                    + " connection=\(channel.receipt.connectionID) attempts=\(audit.attempts) swift=\(audit.swiftEntries)")
            case 2:
                guard let identity = XPCPeerIdentity() else { throw BackendXPCFailure.unavailable }
                let keepAlive = BackendXPCClient(capabilities: [], requiredCapabilities: [.rustIntegratedFixture]) { _, onLoss in
                    BackendXPCMachConnection(peer: identity, onLoss: onLoss)
                }
                let peer = try await keepAlive.ready()
                guard peer.incarnation == channel.status.checkpoint.incarnation,
                      let pinned = try await keepAlive.channel(for: peer) as? BackendXPCMachConnection,
                      try verifiedHelper(pinned) == pid else { throw BackendXPCFailure.unavailable }
                self.keepAlive = keepAlive
                await connection.disconnect()
                record("loopback disconnected pid=\(pid)")
            case 3:
                // The path check above prevents the fixture from targeting any resident helper.
                guard kill(pid, SIGKILL) == 0 else { throw BackendXPCFailure.unavailable }
                self.keepAlive = nil
                await connection.disconnect()
                record("loopback retired pid=\(pid)")
            default:
                break
            }
        } catch {
            record("loopback control rejected")
        }
    }

    private static func verifiedHelper(_ channel: BackendXPCMachConnection) throws -> Int32 {
        let pid = channel.physicalConnection.processIdentifier
        let expected = Bundle.main.bundleURL
            .appending(path: "Contents/XPCServices/GHOrchestratorXPC.xpc/Contents/MacOS/GHOrchestratorXPC")
            .resolvingSymlinksInPath()
        var path = [CChar](repeating: 0, count: 4096)
        let capacity = UInt32(path.count)
        guard pid > 0, pid != ProcessInfo.processInfo.processIdentifier,
              proc_pidpath(pid, &path, capacity) > 0 else { throw BackendXPCFailure.unavailable }
        let bytes = path.prefix(while: { $0 != 0 }).map { UInt8(bitPattern: $0) }
        let running = URL(filePath: String(decoding: bytes, as: UTF8.self)).resolvingSymlinksInPath()
        guard running == expected else { throw BackendXPCFailure.denied }
        return pid
    }

    private static func record(_ line: String) {
        FileHandle.standardError.write(Data((line + "\n").utf8))
    }

    private struct MemoryImage: OAuthCredentialImageStorage {
        let image: OSAllocatedUnfairLock<OAuthCredentialImage>

        init(_ saved: GitHubSession?) {
            image = .init(initialState: .init(session: saved))
        }

        func read() -> OAuthCredentialImage {
            image.withLock { $0 }
        }

        func replace(
            _ expected: OAuthCredentialImage, with replacement: OAuthCredentialImage,
            authorizing authorize: () throws -> Void
        ) throws {
            try image.withLock { current in
                guard current == expected else { throw CancellationError() }
                try authorize()
                current = replacement
            }
        }
    }
}

@_cdecl("gh_macos_loopback_control")
func ghMacOSLoopbackControl(_ operation: Int32) {
    Task { @MainActor in
        await LoopbackFrontendFixture.control(operation)
    }
}
