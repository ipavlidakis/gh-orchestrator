#if RUST_BACKEND_RELEASE
import Foundation
import struct GHOrchestratorCore.GitHubSession
import Testing
@testable import GHOrchestrator

struct BundledRustReleaseTests {
    @Test
    func releaseDefaultsToRustAndPreservesSwiftOverrides() throws {
        let suite = UUID().uuidString
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }

        #expect(BackendLaunchSelection.forLaunch(defaults: defaults, environment: [:]) == .rustXPC)
        #expect(BackendLaunchSelection.forLaunch(defaults: defaults, environment: [
            "GH_ORCHESTRATOR_BACKEND": "in-process"
        ]) == .inProcess)
        defaults.set("xpc", forKey: "GitHubBackend")
        #expect(BackendLaunchSelection.forLaunch(defaults: defaults, environment: [:]) == .xpc)
        #expect(BackendLaunchSelection.forLaunch(defaults: defaults, environment: [
            "GH_ORCHESTRATOR_BACKEND": "rust-xpc"
        ]) == .rustXPC)
    }

    @Test(.timeLimit(.minutes(1)))
    func signedReleaseAdmitsGitHubAndRejectsFixturePeers() async throws {
        let identity = try #require(XPCPeerIdentity())
        for capability in BackendXPCCapability.rustFixtures {
            let fixture = makeClient(identity, requiring: capability)
            await #expect(throws: BackendXPCFailure.unavailable) { try await fixture.ready() }
            await fixture.shutdown()
        }

        let accountCheck = makeClient(identity, requiring: .accountCheck, offering: [])
        let checkPeer = try await accountCheck.ready()
        #expect(checkPeer.capabilities == [.accountCheck])
        await #expect(throws: BackendXPCFailure.denied) {
            try await accountCheck.send(.accountCheck(.init(accessToken: "synthetic", port: 1)), on: checkPeer)
        }
        await accountCheck.shutdown()

        let saved = GitHubSession(accessToken: UUID().uuidString, tokenType: "Bearer", username: "release-test")
        let store = AppGitHubFixtureCredentialStore(session: saved)
        let broker = XPCSessionBroker(credentials: AppGitHubCredentials(store: store), usesRustGitHub: true)
        let rust = XPCBackendConnection(peer: identity, broker: broker, requiring: [.rustGitHub])
        let context = try await rust.requestContext()
        #expect(context.peer.capabilities == BackendXPCCapability.ordinary.union([.rustGitHub]))
        #expect(context.generation.account == (await broker.accountGeneration))
        let retirement = makeClient(identity, requiring: .rustGitHub)
        let retirementPeer = try await retirement.ready()
        #expect(try await retirement.send(.retireAccount(context.generation.account), on: retirementPeer) == .acknowledged)
        await rust.disconnect()
        await broker.shutdown()

        let rollbackBroker = XPCSessionBroker(credentials: AppGitHubCredentials(store: store))
        let swift = XPCBackendConnection(peer: identity, broker: rollbackBroker)
        let rollback = try await swift.requestContext()
        #expect(rollback.peer.capabilities == BackendXPCCapability.ordinary)
        #expect(rollback.generation.account != context.generation.account)
        #expect(try store.loadSession() == saved)
        await swift.disconnect()
        await rollbackBroker.shutdown()
        await retirement.shutdown()
    }

    private func makeClient(
        _ identity: XPCPeerIdentity, requiring: BackendXPCCapability,
        offering: Set<BackendXPCCapability> = BackendXPCCapability.ordinary
    ) -> BackendXPCClient {
        BackendXPCClient(capabilities: offering, requiredCapabilities: [requiring]) { _, onLoss in
            BackendXPCMachConnection(
                connection: NSXPCConnection(serviceName: identity.identifier),
                requirement: identity.requirement,
                interface: NSXPCInterface(with: BackendXPCServiceWire.self),
                onLoss: onLoss
            )
        }
    }
}
#endif
