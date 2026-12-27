import AppKit
import GHOrchestratorCore
import Security

/// Locally signed test composition. It can reach only the negotiated loopback
/// fixture transports. It reads a fake `gh`, and it never opens the login Keychain.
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

            let environment = ProcessInfo.processInfo.environment
            let store = GitHubCLICredentialStore()
            let retired = try RetiredSessionKeychain(environment: environment)
            let broker = try XPCSessionBroker(credentials: .init(store: store), dashboardFixtureEndpoint: endpoint)
            let required = BackendXPCCapability.ordinary.union([.rustIntegratedFixture])
            let connection = XPCBackendConnection(
                peer: identity, broker: broker, requiring: required, reportNegotiationFailures: true
            )
            self.connection = connection
            // The fixture never looks for an installed gh.
            let cli = GitHubCLI(executables: [environment["GHO_FRONTEND_LOOPBACK_GH"]].compactMap { $0 }, timeout: 2)
            let gitHubCLI = RustFrontendBackendHost.GitHubCLISource(
                credentials: store, cli: cli, retiredSession: RetiredOAuthSession { try retired?.deleteSession() }
            ) { token in
                let client = BackendXPCClient(capabilities: [], requiredCapabilities: [.accountCheckFixture]) { _, onLoss in
                    BackendXPCMachConnection(peer: identity, onLoss: onLoss)
                }
                return try await GitHubCLIAuthorization(client: client, broker: broker).authorize(
                    token: token, port: XPCSessionMaterial.rustFixturePort(endpoint), requiring: .accountCheckFixture
                )
            }
            let host = RustFrontendBackendHost(connection: connection, broker: broker, gitHubCLI: gitHubCLI)
            let handle = RustFrontendBackendABI.register(host)
            record("loopback started pid=\(ProcessInfo.processInfo.processIdentifier)")
            settings.path.withCString { gh_macos_frontend_run(handle, $0) }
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
            let channel = try await connection.fixtureStatus()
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

    /// A Keychain file in the run's own folder. `create` saves the session of an earlier version in it, beside an
    /// item that belongs to `gh`. The query matches production, limited to this file.
    private struct RetiredSessionKeychain: @unchecked Sendable {
        private static let password = "loopback-fixture"
        private let keychain: SecKeychain
        private let fails: Bool

        init?(environment: [String: String]) throws {
            guard let path = environment["GHO_FRONTEND_LOOPBACK_KEYCHAIN"] else { return nil }
            guard path.hasPrefix("/"), !path.contains("/Library/Keychains/") else { throw BackendXPCFailure.denied }
            fails = environment["GHO_FRONTEND_LOOPBACK_KEYCHAIN_FAILS"] == "1"
            try Self.check(SecKeychainSetUserInteractionAllowed(false))
            let length = UInt32(Self.password.utf8.count)
            let create = environment["GHO_FRONTEND_LOOPBACK_KEYCHAIN_CREATE"] == "1"
            var opened: SecKeychain?
            try Self.check(create
                ? SecKeychainCreate(path, length, Self.password, false, nil, &opened) : SecKeychainOpen(path, &opened))
            guard let opened else { throw BackendXPCFailure.unavailable }
            try Self.check(SecKeychainUnlock(opened, length, Self.password, true))
            keychain = opened
            guard create else { return }
            let session = GitHubSession(accessToken: "retired-oauth-token", tokenType: "bearer", username: "retired")
            try add(JSONEncoder().encode(session), service: KeychainGitHubCredentialStore.defaultService,
                    account: KeychainGitHubCredentialStore.defaultAccount)
            try add(Data("gh-owned".utf8), service: "gh:github.com", account: "fixture")
        }

        func deleteSession() throws {
            if fails { throw BackendXPCFailure.unavailable }
            try Self.check(SecItemDelete([
                kSecClass: kSecClassGenericPassword, kSecAttrService: KeychainGitHubCredentialStore.defaultService,
                kSecAttrAccount: KeychainGitHubCredentialStore.defaultAccount, kSecMatchSearchList: [keychain]
            ] as CFDictionary))
        }

        private func add(_ data: Data, service: String, account: String) throws {
            try Self.check(SecItemAdd([
                kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrAccount: account,
                kSecValueData: data, kSecUseKeychain: keychain
            ] as CFDictionary, nil))
        }

        private static func check(_ status: OSStatus) throws {
            guard status == errSecSuccess || status == errSecItemNotFound else { throw BackendXPCFailure.unavailable }
        }
    }
}

@_cdecl("gh_macos_loopback_control")
func ghMacOSLoopbackControl(_ operation: Int32) {
    Task { @MainActor in
        await LoopbackFrontendFixture.control(operation)
    }
}
