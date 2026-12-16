#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import Testing
@testable import GHOrchestrator

struct BundledRustOAuthFixtureTests {
    @MainActor
    @Test(.timeLimit(.minutes(1)))
    func signedOutAuthorizationRetiresLateLookupAndCommitsOnlyTheReplacement() async throws {
        let endpoint = try #require(
            ProcessInfo.processInfo.environment["GH_RUST_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:))
        )
        let port = try #require(XPCSessionMaterial.rustFixturePort(endpoint))
        let identity = try #require(XPCPeerIdentity())
        let old = UUID()

        let ordinary = connect(identity: identity, required: [])
        let ordinaryPeer = try await ordinary.ready()
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await ordinary.send(.rustOAuth(.begin(attempt: old, port: port)), on: ordinaryPeer)
        }
        await ordinary.shutdown()
        #expect(try await trace(endpoint).isEmpty)

        let client = connect(identity: identity, required: [.rustOAuthFixture])
        let peer = try await client.ready()
        #expect(peer.capabilities == [.rustOAuthFixture])
        await #expect(throws: BackendXPCFailure.denied) {
            try await client.send(.rustOAuth(.beginGitHub(attempt: UUID(), clientID: "fixtureClient", scopes: ["repo"])), on: peer)
        }
        #expect(try await trace(endpoint).isEmpty)
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await client.send(.read(.repositories(after: nil), generation: .init()), on: peer)
        }
        let channel = try #require(try await client.channel(for: peer) as? BackendXPCMachConnection)
        // Inspect the service's reply directly. The ordinary private-session
        // client closes its connection on a rejected offer.
        let proxy = try #require(channel.physicalConnection.remoteObjectProxy as? XPCPrivateSessionControl)
        let deniedOffer = await withCheckedContinuation { reply in
            proxy.prepareSession { id, key in reply.resume(returning: id == nil && key == nil) }
        }
        #expect(deniedOffer)

        let image = try SyntheticOAuthCredentialImage()
        let store = ProvisionalOAuthCredentialStore(storage: SyntheticOAuthCredentialStorage(image: image))
        let broker = XPCSessionBroker(credentials: AppGitHubCredentials(store: store))
        let previousGeneration = await broker.accountGeneration
        let expectedPrompt = BackendXPCResult.rustOAuth(.prompt(
            code: "TEST-OAUTH", verificationURL: endpoint.appending(path: "activate")
        ))
        #expect(try await client.send(.rustOAuth(.begin(attempt: old, port: port)), on: peer) == expectedPrompt)
        #expect(try await advance(old, client: client, peer: peer) == .rustOAuth(.progress))
        #expect(try await advance(old, client: client, peer: peer) == .rustOAuth(.progress))
        try await command("hold", at: endpoint)
        let held = Task { try await client.send(.rustOAuth(.advance(attempt: old)), on: peer) }
        try await command("arrived", at: endpoint)

        let replacement = UUID()
        #expect(try await client.send(.rustOAuth(.begin(attempt: replacement, port: port)), on: peer) == expectedPrompt)
        try await command("release", at: endpoint)
        await #expect(throws: BackendXPCFailure.cancelled) { try await held.value }
        await #expect(throws: BackendXPCFailure.cancelled) {
            _ = try await client.send(.rustOAuth(.takeSession(attempt: old)), on: peer)
        }
        let savedBeforeCommit = try store.loadSession() == nil
        #expect(savedBeforeCommit)
        #expect(await broker.accountGeneration == previousGeneration)
        #expect(try await client.send(.rustOAuth(.retire(attempt: replacement)), on: peer) == .acknowledged)

        var presented = false
        try await RustOAuthFixtureAuthorization(client: client, broker: broker).authorize(at: endpoint) { code, url in
            presented = true
            #expect(code == "TEST-OAUTH")
            #expect(url == endpoint.appending(path: "activate"))
        }
        #expect(presented)
        let saved = try image.legacySession()
        #expect(saved?.username == "signed-oauth-fixture")
        #expect(saved?.scopes == ["repo"])
        #expect(await broker.accountGeneration != previousGeneration)
        let calls = try await trace(endpoint)
        #expect(calls.map(\.phase) == [
            "device-code", "pending", "token", "device-code", "account",
            "device-code", "pending", "token", "account",
        ])
        #expect(calls.allSatisfy { $0.status == 200 })
        #expect(calls.filter { $0.method == "GET" }.map(\.phase) == ["account", "account"])
        try await broker.signOut()
        let savedAfterSignOut = try store.loadSession() == nil
        #expect(savedAfterSignOut)
        await broker.shutdown()
    }

    private func connect(identity: XPCPeerIdentity, required: Set<BackendXPCCapability>) -> BackendXPCClient {
        BackendXPCClient(requiredCapabilities: required) { _, onLoss in
            BackendXPCMachConnection(
                connection: NSXPCConnection(serviceName: identity.identifier),
                requirement: identity.requirement,
                interface: NSXPCInterface(with: BackendXPCServiceWire.self),
                onLoss: onLoss
            )
        }
    }

    private func advance(
        _ id: UUID, client: BackendXPCClient, peer: BackendXPCPeer
    ) async throws -> BackendXPCResult {
        while true {
            let result = try await client.send(.rustOAuth(.advance(attempt: id)), on: peer)
            guard case .rustOAuth(.wait(let milliseconds)) = result else { return result }
            try await Task.sleep(for: .milliseconds(Int64(clamping: milliseconds)))
        }
    }

    private struct Call: Decodable {
        let method: String
        let phase: String
        let status: Int
    }

    private func trace(_ endpoint: URL) async throws -> [Call] {
        let (body, response) = try await URLSession.shared.data(from: endpoint.appending(path: "oauth/trace"))
        try #require((response as? HTTPURLResponse)?.statusCode == 200)
        return try JSONDecoder().decode([Call].self, from: body)
    }

    private func command(_ action: String, at endpoint: URL) async throws {
        let (_, response) = try await URLSession.shared.data(from: endpoint.appending(path: "oauth/\(action)"))
        try #require((response as? HTTPURLResponse)?.statusCode == 204)
    }
}
#endif
