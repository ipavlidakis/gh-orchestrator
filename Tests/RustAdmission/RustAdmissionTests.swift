import Foundation
import GHOrchestratorCore
import os
import Testing
@testable import GHOrchestrator

@MainActor
@Suite(.serialized)
struct RustAdmissionTests {
    private let required = BackendXPCCapability.ordinary.union([.rustGitHub])

    @Test(.timeLimit(.minutes(1)))
    func retiredSelectionsPreserveSettingsAndSignedRustDispatch() async throws {
        let name = "GHOrchestrator.admission.\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: name))
        let standard = UserDefaults.standard
        standard.addSuite(named: name)
        defer {
            standard.removeSuite(named: name)
            defaults.removePersistentDomain(forName: name)
        }
        let environmentNames = ["GH_ORCHESTRATOR_BACKEND", "GH_ORCHESTRATOR_DASHBOARD_ENGINE"]
        let original = environmentNames.map { ProcessInfo.processInfo.environment[$0] }
        defer {
            for (key, value) in zip(environmentNames, original) { setEnvironment(key, value) }
        }
        let identity = try #require(XPCPeerIdentity())
        let peerClient = client(identity, offering: required)
        let peer = try await peerClient.ready()
        let pid = try await verifiedPID(peerClient, peer: peer)
        let savedSelections: [String?] = ["in-process", "xpc", "invalid", nil]
        let environmentSelections: [String?] = ["in-process", "xpc", "rust-xpc", "invalid", nil]
        let dashboardSelections: [String?] = ["swift", "rust", nil]
        for saved in savedSelections {
            for override in environmentSelections {
                for dashboard in dashboardSelections {
                    defaults.set(saved, forKey: "GitHubBackend")
                    defaults.set("authored", forKey: "DashboardCategory")
                    setEnvironment(environmentNames[0], override)
                    setEnvironment(environmentNames[1], dashboard)

                    let store = CredentialStore()
                    let host = RustFrontendBackendHost.forLaunch(credentials: .init(store: store), configuration: nil)
                    let ready = try await host.connection.requestContext()
                    #expect(ready.peer.version == 2)
                    #expect(ready.peer.capabilities == required)
                    #expect(ready.peer.incarnation == peer.incarnation)
                    #expect(ready.username == "fixture")
                    let address = BackendXPCAddress(owner: "fixture", repository: "repo", number: 1)
                    let binding = UUID()
                    try await host.connection.bindViewer(address: address, viewer: binding, in: ready)
                    await host.connection.closeViewer(address: address, viewer: binding, in: ready)
                    await host.connection.disconnect()
                    #expect(defaults.string(forKey: "GitHubBackend") == saved)
                    #expect(defaults.string(forKey: "DashboardCategory") == "authored")
                    #expect(try store.loadSession()?.tokenType == "bEaReR")
                }
            }
        }
        await peerClient.shutdown()
        print("Signed v2 Rust dispatch on helper PID \(pid) for all 60 retired selection combinations.")
    }

    @Test(.timeLimit(.minutes(1)))
    func deniedOffersCannotProvisionOrDispatch() async throws {
        let identity = try #require(XPCPeerIdentity())
        let offers: [Set<BackendXPCCapability>] = [
            BackendXPCCapability.ordinary, [.rustGitHub], [.rustGitHub, .rustGitHubOAuth],
            [.rustIntegratedFixture], [.rustOAuthFixture], [.rustActionsWritesFixture],
            required.union([.rustIntegratedFixture]), required.union([.rustActionsWritesFixture])
        ]
        for offer in offers {
            let client = client(identity, offering: offer)
            let peer = try await client.ready()
            #expect(peer.capabilities.isEmpty)
            let channel = try #require(try await client.channel(for: peer) as? BackendXPCMachConnection)
            let privateSession = XPCVerifiedSessionConnection(
                id: peer.connectionID, verifiedConnection: channel.physicalConnection, isCurrent: { channel.isCurrent }
            )
            await #expect(throws: BackendXPCFailure.unavailable) { try await client.send(.cancel(UUID()), on: peer) }
            // The private client deliberately invalidates this channel on a failed offer.
            await #expect(throws: XPCSessionControlError.rejected) { try await privateSession.prepare() }
            await client.shutdown()
        }
        let obsolete = client(identity, offering: required, versions: .init(minimum: 1, maximum: 1))
        await #expect(throws: BackendXPCFailure.incompatibleVersion) { try await obsolete.ready() }
        await obsolete.shutdown()

        let oauth = client(identity, offering: [.rustGitHubOAuth])
        let peer = try await oauth.ready()
        #expect(peer.capabilities == [.rustGitHubOAuth])
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await oauth.send(.rustOAuth(.begin(attempt: UUID(), port: 43210)), on: peer)
        }
        await oauth.shutdown()
    }

    @Test(.timeLimit(.minutes(1)))
    func missingHelperWrongPeerAndMissingCapabilityDoNotLoadTheCredential() async throws {
        let missing = RustFrontendBackendHost.forLaunch(
            bundle: Bundle(for: BundleMarker.self), credentials: .init(store: RefuseCredential()), configuration: nil
        )
        await #expect(throws: RustFrontendBackendFailure.helperUnavailable) { try await missing.connection.requestContext() }

        let identity = try #require(XPCPeerIdentity())
        for wrongPeer in [false, true] {
            let requirement = wrongPeer ? identity.requirement + " and identifier \"invalid.helper.fixture\"" : identity.requirement
            let capabilities = wrongPeer ? required : required.union([.rustIntegratedFixture])
            let broker = XPCSessionBroker(credentials: .init(store: RefuseCredential()))
            let connection = XPCBackendConnection(
                broker: broker, requirement: requirement, requiring: capabilities, reportNegotiationFailures: true
            ) { NSXPCConnection(serviceName: identity.identifier) }
            if wrongPeer {
                do {
                    _ = try await connection.requestContext()
                    Issue.record("Unexpected verified peer")
                } catch {
                    let failure = RustFrontendBackendFailure(error)
                    #expect(failure == .connectionRejected || failure == .backend(.disconnected))
                }
            } else {
                await #expect(throws: BackendXPCClient.MissingRequiredCapabilities.self) { try await connection.requestContext() }
            }
            await connection.disconnect()
        }
    }

    @Test(.timeLimit(.minutes(1)))
    func verifiedHelperReplacementAndSignOut() async throws {
        let identity = try #require(XPCPeerIdentity())
        let store = CredentialStore()
        let host = RustFrontendBackendHost.forLaunch(credentials: .init(store: store), configuration: nil)
        let first = try await host.connection.requestContext()
        let probe = client(identity, offering: required)
        let originalPeer = try await probe.ready()
        #expect(first.peer.incarnation == originalPeer.incarnation)
        let retiredPID = try await verifiedPID(probe, peer: originalPeer)
        try #require(kill(retiredPID, SIGKILL) == 0)
        let channel = try await probe.channel(for: originalPeer)
        await #expect(throws: (any Error).self) { try await channel.hello(Data()) }
        await probe.shutdown()
        await host.connection.disconnect()

        let next = try await host.connection.requestContext()
        #expect(next.peer.incarnation != first.peer.incarnation)
        #expect(next.peer.capabilities == required)
        #expect(next.username == first.username)
        let replacement = client(identity, offering: required)
        let newPeer = try await replacement.ready()
        #expect(newPeer.incarnation == next.peer.incarnation)
        let replacementPID = try await verifiedPID(replacement, peer: newPeer)
        #expect(replacementPID != retiredPID)
        try await host.connection.signOut()
        #expect(try store.loadSession() == nil)
        await #expect(throws: BackendXPCFailure.signedOut) { try await host.connection.requestContext() }
        await replacement.shutdown()
        await host.connection.disconnect()
        print("Signed Rust helper replacement \(retiredPID) → \(replacementPID) restored the synthetic account.")
    }

    @Test(.timeLimit(.minutes(1)))
    func expiredStockRecordRemainsStoredAndFailsBeforeInstallation() async throws {
        let store = CredentialStore(expiresAt: Date(timeIntervalSince1970: 1))
        let host = RustFrontendBackendHost.forLaunch(credentials: .init(store: store), configuration: nil)
        await #expect(throws: XPCSessionControlError.expired) { try await host.connection.requestContext() }
        #expect(try store.loadSession()?.accessTokenExpirationDate == Date(timeIntervalSince1970: 1))
        await host.connection.disconnect()
    }

    private func client(
        _ identity: XPCPeerIdentity, offering capabilities: Set<BackendXPCCapability>,
        versions: BackendXPCVersionRange = .current
    ) -> BackendXPCClient {
        BackendXPCClient(versions: versions, capabilities: capabilities) { _, onLoss in
            BackendXPCMachConnection(
                connection: NSXPCConnection(serviceName: identity.identifier), requirement: identity.requirement,
                interface: NSXPCInterface(with: BackendXPCServiceWire.self), onLoss: onLoss
            )
        }
    }

    private func verifiedPID(_ client: BackendXPCClient, peer: BackendXPCPeer) async throws -> Int32 {
        let channel = try #require(try await client.channel(for: peer) as? BackendXPCMachConnection)
        let pid = channel.physicalConnection.processIdentifier
        try #require(pid > 0 && pid != ProcessInfo.processInfo.processIdentifier)
        let expected = Bundle.main.bundleURL
            .appending(path: "Contents/XPCServices/GHOrchestratorXPC.xpc/Contents/MacOS/GHOrchestratorXPC")
            .resolvingSymlinksInPath()
        var path = [CChar](repeating: 0, count: 4096)
        let capacity = UInt32(path.count)
        try #require(proc_pidpath(pid, &path, capacity) > 0)
        let bytes = path.prefix(while: { $0 != 0 }).map { UInt8(bitPattern: $0) }
        try #require(URL(fileURLWithPath: String(decoding: bytes, as: UTF8.self)).resolvingSymlinksInPath() == expected)
        return pid
    }

    private func setEnvironment(_ name: String, _ value: String?) {
        if let value { setenv(name, value, 1) } else { unsetenv(name) }
    }

    private final class BundleMarker {}

    private struct RefuseCredential: GitHubCredentialStore {
        func loadSession() throws -> GitHubSession? {
            Issue.record("A denied peer reached credential loading.")
            throw BackendXPCFailure.denied
        }

        func saveSession(_ session: GitHubSession) throws { Issue.record("Unexpected credential write.") }
        func deleteSession() throws { Issue.record("Unexpected credential deletion.") }
    }

    private final class CredentialStore: GitHubCredentialStore {
        private let storage: OSAllocatedUnfairLock<GitHubSession?>

        init(expiresAt: Date? = nil) {
            storage = .init(initialState: GitHubSession(
                accessToken: "synthetic-admission-only", tokenType: "bEaReR",
                accessTokenExpirationDate: expiresAt, username: "fixture"
            ))
        }

        func loadSession() throws -> GitHubSession? { storage.withLock { $0 } }
        func saveSession(_ session: GitHubSession) throws { storage.withLock { $0 = session } }
        func deleteSession() throws { storage.withLock { $0 = nil } }
    }
}
