#if RUST_BACKEND_RUNTIME && !RUST_BACKEND_RELEASE
import Foundation
import struct GHOrchestratorCore.GitHubSession
import Testing
@testable import GHOrchestrator

struct BundledRustRuntimeTests {
    @Test(.timeLimit(.minutes(1)))
    func negotiatedRuntimeInstallsSavedSessionAndOpensIndependentViewersWithoutAListing() async throws {
        #expect(BackendLaunchSelection.forLaunch(environment: ["GH_ORCHESTRATOR_BACKEND": "rust-xpc"]).usesRustRuntime)
        let identity = try #require(XPCPeerIdentity())
        typealias Connection = BundledRustViewerFilesFixtureTests.Connection
        let oauth = try await Connection.connect(identity, requiring: [.rustGitHubOAuth], requesting: [])
        #expect(oauth.peer.capabilities == [.rustGitHubOAuth])
        await #expect(throws: BackendXPCFailure.invalidMessage) {
            try await oauth.client.send(.rustOAuth(.begin(attempt: UUID(), port: 1)), on: oauth.peer)
        }
        await oauth.client.shutdown()
        await #expect(throws: BackendXPCFailure.self) {
            _ = try await Connection.connect(identity, requiring: [.rustGitHub, .rustIntegratedFixture])
        }

        let session = GitHubSession(accessToken: "synthetic-runtime-admission-only", tokenType: "Bearer", username: "fixture")
        let image = try SyntheticOAuthCredentialImage(session: session)
        let store = ProvisionalOAuthCredentialStore(storage: SyntheticOAuthCredentialStorage(image: image))
        let broker = XPCSessionBroker(credentials: AppGitHubCredentials(store: store), usesRustGitHub: true)
        let backend = XPCBackendConnection(peer: identity, broker: broker, requiring: [.rustGitHub])
        let context = try await backend.requestContext()
        #expect(context.peer.capabilities == BackendXPCCapability.ordinary.union([.rustGitHub]))
        #expect(context.generation.account == (await broker.accountGeneration))

        let first = BackendXPCAddress(owner: "octocat", repository: "fixture", number: 41)
        let second = BackendXPCAddress(owner: "octocat", repository: "fixture", number: 42)
        let firstViewer = UUID()
        let secondViewer = UUID()
        async let openFirst: Void = backend.bindViewer(address: first, viewer: firstViewer, in: context)
        async let openSecond: Void = backend.bindViewer(address: second, viewer: secondViewer, in: context)
        _ = try await (openFirst, openSecond)
        await backend.closeViewer(address: first, viewer: UUID(), in: context)
        let firstFeed = await backend.makeSubscription(for: .pullRequest(first))
        _ = try await firstFeed.synchronize(wait: false)
        await firstFeed.close()
        await backend.closeViewer(address: first, viewer: firstViewer, in: context)
        let closedFeed = await backend.makeSubscription(for: .pullRequest(first))
        await #expect(throws: BackendXPCFailure.expiredReference) {
            _ = try await closedFeed.synchronize(wait: false)
        }
        await closedFeed.close()
        let secondFeed = await backend.makeSubscription(for: .pullRequest(second))
        _ = try await secondFeed.synchronize(wait: false)
        await secondFeed.close()
        let diagnostics = await backend.makeSubscription(for: .diagnostics)
        _ = try await diagnostics.synchronize(wait: false)
        await diagnostics.close()
        await backend.closeViewer(address: second, viewer: secondViewer, in: context)
        // Keep the same helper alive while retiring the old logical account.
        let retirement = try await Connection.connect(identity, requiring: [.rustGitHub])
        #expect(retirement.peer.incarnation == context.peer.incarnation)
        #expect(try await retirement.client.send(.retireAccount(context.generation.account), on: retirement.peer) == .acknowledged)
        await backend.disconnect()
        await broker.shutdown()

        let rollbackBroker = XPCSessionBroker(credentials: AppGitHubCredentials(store: store))
        let rollback = XPCBackendConnection(peer: identity, broker: rollbackBroker)
        let swift = try await rollback.requestContext()
        #expect(swift.peer.incarnation == context.peer.incarnation)
        #expect(swift.peer.capabilities == BackendXPCCapability.ordinary)
        #expect(swift.generation.account != context.generation.account)
        #expect(try image.legacySession() == session)
        await rollback.disconnect()
        await rollbackBroker.shutdown()
        await retirement.client.shutdown()
    }
}
#endif
