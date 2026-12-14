import Foundation
import struct GHOrchestratorCore.GitHubSession
import Testing
@testable import GHOrchestrator

struct BundledBackendXPCTests {
    @Test(.timeLimit(.minutes(1)))
    func provisionOnVerifiedMachConnectionAndResumeTheSameServiceCheckpoint() async throws {
        let identity = try #require(XPCPeerIdentity())
        let older = makeClient(identity: identity)
        let oldPeer = try await older.ready()
        #expect(oldPeer.capabilities == Set(BackendXPCCapability.allCases))
        await #expect(throws: BackendXPCFailure.signedOut) {
            try await older.send(.subscribe(scope: .status, after: nil), on: oldPeer)
        }

        let store = AppGitHubFixtureCredentialStore(session: GitHubSession(
            accessToken: UUID().uuidString, tokenType: "Bearer", username: "bundled-xpc-fixture"
        ))
        let broker = XPCSessionBroker(credentials: AppGitHubCredentials(store: store))
        let connection = XPCBackendConnection(peer: identity, broker: broker)
        async let first = connection.status()
        async let second = connection.status()
        let initial = try await first
        let concurrent = try await second
        #expect(initial.checkpoint == concurrent.checkpoint)
        #expect(initial.checkpoint.incarnation == oldPeer.incarnation)
        #expect(initial.checkpoint.generation.account == (await broker.accountGeneration))
        #expect(initial.delivery == .snapshot(.init(cursor: initial.checkpoint, update: .snapshot(.status(.idle)))))

        // The helper may be kept alive by another verified connection without sharing the session.
        let anchor = makeClient(identity: identity)
        let anchorPeer = try await anchor.ready()
        await connection.disconnect()
        let resumed = try await connection.status(after: initial.checkpoint)
        #expect(resumed.checkpoint == initial.checkpoint)
        #expect(resumed.delivery == .events([]))
        await #expect(throws: BackendXPCFailure.signedOut) {
            try await anchor.send(.subscribe(scope: .status, after: initial.checkpoint), on: anchorPeer)
        }

        // A delayed installation from a previously verified connection cannot take ownership back.
        let raw = try await older.channel(for: oldPeer)
        let oldChannel = try #require(raw as? BackendXPCMachConnection)
        let delayed = XPCVerifiedSessionConnection(
            id: oldPeer.connectionID, verifiedConnection: oldChannel.physicalConnection,
            isCurrent: { oldChannel.isCurrent }
        )
        let offer = try await delayed.prepare()
        let material = XPCSessionMaterial(accessToken: UUID().uuidString, tokenType: "Bearer", expiresAt: nil)
        let installation = try material.seal(for: offer, generation: UUID())
        await #expect(throws: XPCSessionControlError.rejected) {
            try await delayed.install(installation)
        }
        let afterDelayedInstall = try await connection.status(after: resumed.checkpoint)
        #expect(afterDelayedInstall.checkpoint == resumed.checkpoint)

        try await broker.signOut()
        await #expect(throws: BackendXPCFailure.signedOut) {
            try await connection.status(after: resumed.checkpoint)
        }
        #expect(try store.loadSession() == nil)

        let authorization = try await broker.beginAuthorization()
        try await broker.commitAuthorization(.init(
            accessToken: UUID().uuidString, tokenType: "Bearer", username: "bundled-xpc-replacement"
        ), using: authorization)
        let replacement = try await connection.status(after: resumed.checkpoint)
        #expect(replacement.checkpoint.incarnation == initial.checkpoint.incarnation)
        #expect(replacement.checkpoint.generation.account != initial.checkpoint.generation.account)
        #expect(replacement.delivery == .snapshot(.init(
            cursor: replacement.checkpoint, update: .snapshot(.status(.idle))
        )))
        await connection.disconnect()
        await older.shutdown()
        await anchor.shutdown()
    }

    @Test(.timeLimit(.minutes(1)))
    func privatePreparationRequiresAnOrdinaryHelloAndRejectsAnIncompatibleVersion() async throws {
        let identity = try #require(XPCPeerIdentity())
        let channel = makeChannel(identity: identity, onLoss: {})
        defer { channel.invalidate() }
        let control = XPCVerifiedSessionConnection(
            id: UUID(), verifiedConnection: channel.physicalConnection, isCurrent: { channel.isCurrent }
        )
        await #expect(throws: XPCSessionControlError.rejected) { try await control.prepare() }

        let incompatible = makeClient(identity: identity, versions: .init(minimum: 2, maximum: 2))
        await #expect(throws: BackendXPCFailure.incompatibleVersion) { try await incompatible.ready() }
        await incompatible.shutdown()
    }

    @Test(.timeLimit(.minutes(1)))
    func claimedServiceThatFailsTheSigningRequirementCannotNegotiate() async throws {
        let identity = try #require(XPCPeerIdentity())
        let client = BackendXPCClient { _, onLoss in
            BackendXPCMachConnection(
                connection: NSXPCConnection(serviceName: identity.identifier),
                requirement: identity.requirement + #" and identifier "com.example.nonmatching-service""#,
                interface: NSXPCInterface(with: BackendXPCServiceWire.self),
                onLoss: onLoss
            )
        }
        await #expect(throws: (any Error).self) { try await client.ready() }
        await client.shutdown()
    }

    private func makeClient(
        identity: XPCPeerIdentity, versions: BackendXPCVersionRange = .current
    ) -> BackendXPCClient {
        BackendXPCClient(versions: versions) { _, onLoss in makeChannel(identity: identity, onLoss: onLoss) }
    }

    private func makeChannel(identity: XPCPeerIdentity, onLoss: @escaping @Sendable () -> Void) -> BackendXPCMachConnection {
        BackendXPCMachConnection(
            connection: NSXPCConnection(serviceName: identity.identifier),
            requirement: identity.requirement,
            interface: NSXPCInterface(with: BackendXPCServiceWire.self),
            onLoss: onLoss
        )
    }
}
