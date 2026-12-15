#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import GitHubCore
import Synchronization
import Testing
@testable import GHOrchestrator

struct BundledRustOAuthTerminalTests {
    @MainActor
    @Test(.timeLimit(.minutes(1)))
    func missingConfigDenialAndExpiryNeverPublishOrInstall() async throws {
        let endpoint = try #require(
            ProcessInfo.processInfo.environment["GH_RUST_OAUTH_TERMINAL_FIXTURE_URL"].flatMap(URL.init(string:))
        )
        try #require(XPCSessionMaterial.rustFixturePort(endpoint) != nil)
        let identity = try #require(XPCPeerIdentity())
        let image = try SyntheticOAuthCredentialImage()
        let storage = SyntheticOAuthCredentialStorage(image: image)
        let store = ProvisionalOAuthCredentialStore(storage: storage)
        let broker = XPCSessionBroker(credentials: AppGitHubCredentials(store: store))
        let generation = await broker.accountGeneration

        let channelCount = Mutex(0)
        let unconfigured = BackendXPCClient(requiredCapabilities: [.rustOAuthFixture]) { _, onLoss in
            channelCount.withLock { $0 += 1 }
            return makeChannel(identity, onLoss: onLoss)
        }
        await #expect(throws: RustOAuthFixtureAuthorization.ConfigurationError.missing) {
            try await RustOAuthFixtureAuthorization(client: unconfigured, broker: broker).authorize(at: nil) { _, _ in
                Issue.record("Missing config presented a device code")
            }
        }
        await unconfigured.shutdown()
        #expect(channelCount.withLock { $0 } == 0)
        #expect(storage.readCount == 0)
        #expect(storage.durableReplacementCount == 0)
        #expect(await broker.accountGeneration == generation)
        try await expectTrace([], endpoint: endpoint)

        for (terminal, failure) in [
            ("denied", GitHubDeviceAuthorizationError.accessDenied(description: nil, documentationURL: nil)),
            ("expired", .expiredToken),
        ] {
            let (_, response) = try await URLSession.shared.data(from: endpoint.appending(path: "oauth/terminal/\(terminal)"))
            try #require((response as? HTTPURLResponse)?.statusCode == 204)
            let client = BackendXPCClient(requiredCapabilities: [.rustOAuthFixture]) { _, onLoss in
                makeChannel(identity, onLoss: onLoss)
            }
            var promptCount = 0
            await #expect(throws: failure) {
                try await RustOAuthFixtureAuthorization(client: client, broker: broker).authorize(
                    at: endpoint, onVerifiedPeer: { channel in
                        try #require(channel.isCurrent && channel.physicalConnection.processIdentifier > 0)
                    }
                ) { code, url in
                    promptCount += 1
                    #expect(code == "TEST-OAUTH")
                    #expect(url == endpoint.appending(path: "activate"))
                }
            }
            #expect(promptCount == 1)
            #expect(await broker.accountGeneration == generation)
            #expect(storage.durableReplacementCount == 0)
            #expect(try image.read() == OAuthCredentialImage(session: nil))
            try await expectNoInstallation(identity, broker: broker)
            try await expectTrace([
                .init(method: "POST", phase: "device-code", status: 200),
                .init(method: "POST", phase: terminal, status: 200),
            ], endpoint: endpoint)
        }
        await broker.shutdown()
    }

    private func expectNoInstallation(_ identity: XPCPeerIdentity, broker: XPCSessionBroker) async throws {
        let attempt = try await broker.beginConnection()
        let ordinary = BackendXPCClient { _, onLoss in makeChannel(identity, onLoss: onLoss) }
        do {
            let peer = try await ordinary.ready()
            let channel = try #require(try await ordinary.channel(for: peer) as? BackendXPCMachConnection)
            let control = XPCVerifiedSessionConnection(
                id: peer.connectionID, verifiedConnection: channel.physicalConnection, isCurrent: { channel.isCurrent }
            )
            #expect(try await broker.provision(on: control, for: attempt) == nil)
            await #expect(throws: BackendXPCFailure.signedOut) {
                try await ordinary.send(.subscribe(scope: .status, after: nil), on: peer)
            }
        } catch {
            await ordinary.shutdown()
            throw error
        }
        await ordinary.shutdown()
    }

    private struct Call: Decodable, Equatable {
        let method: String
        let phase: String
        let status: Int
    }

    private func expectTrace(_ expected: [Call], endpoint: URL) async throws {
        let (oauthBody, oauthResponse) = try await URLSession.shared.data(from: endpoint.appending(path: "oauth/trace"))
        try #require((oauthResponse as? HTTPURLResponse)?.statusCode == 200)
        #expect(try JSONDecoder().decode([Call].self, from: oauthBody) == expected)
        let (ordinaryBody, ordinaryResponse) = try await URLSession.shared.data(from: endpoint.appending(path: "trace"))
        try #require((ordinaryResponse as? HTTPURLResponse)?.statusCode == 200)
        #expect(ordinaryBody == Data("[]".utf8))
    }
}

private func makeChannel(_ identity: XPCPeerIdentity, onLoss: @escaping @Sendable () -> Void) -> BackendXPCMachConnection {
    BackendXPCMachConnection(
        connection: NSXPCConnection(serviceName: identity.identifier),
        requirement: identity.requirement,
        interface: NSXPCInterface(with: BackendXPCServiceWire.self),
        onLoss: onLoss
    )
}
#endif
