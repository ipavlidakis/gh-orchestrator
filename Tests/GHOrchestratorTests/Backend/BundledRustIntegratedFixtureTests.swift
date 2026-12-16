#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import Testing
@testable import GHOrchestrator

struct BundledRustIntegratedFixtureTests {
    @MainActor
    @Test(.timeLimit(.minutes(1)))
    func authorizedSessionOwnsDashboardSettingsAndViewerOnOneSignedLease() async throws {
        let endpoint = try #require(ProcessInfo.processInfo.environment["GH_RUST_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:)))
        let identity = try #require(XPCPeerIdentity())
        let required = BackendXPCCapability.ordinary.union([.rustIntegratedFixture])
        let signedOut = try await BundledRustViewerFilesFixtureTests.Connection.connect(identity, requiring: required)
        let image = try SyntheticOAuthCredentialImage()
        let store = ProvisionalOAuthCredentialStore(storage: SyntheticOAuthCredentialStorage(image: image))
        let broker = try XPCSessionBroker(credentials: AppGitHubCredentials(store: store), dashboardFixtureEndpoint: endpoint)
        let beforeAuthorization = await broker.accountGeneration
        #expect(signedOut.peer.capabilities == required)
        await #expect(throws: BackendXPCFailure.signedOut) {
            try await signedOut.client.send(.rustFixtureRead(account: beforeAuthorization), on: signedOut.peer)
        }
        await signedOut.client.shutdown()
        let preAuthentication = BackendXPCClient(requiredCapabilities: [.rustOAuthFixture]) { _, onLoss in
            BackendXPCMachConnection(
                connection: NSXPCConnection(serviceName: identity.identifier), requirement: identity.requirement,
                interface: NSXPCInterface(with: BackendXPCServiceWire.self), onLoss: onLoss
            )
        }
        var preAuthenticationChannel: BackendXPCMachConnection?
        try await RustOAuthFixtureAuthorization(client: preAuthentication, broker: broker).authorize(
            at: endpoint, onVerifiedPeer: { preAuthenticationChannel = $0 }
        ) { code, url in
            #expect(code == "TEST-OAUTH")
            #expect(url == endpoint.appending(path: "activate"))
        }
        let persisted = try image.legacySession()
        let saved = try #require(persisted)
        #expect(saved.username == "signed-rust-fixture")
        #expect(saved.accessToken == XPCSessionMaterial.rustFixtureToken)
        #expect(saved.tokenType == "bearer")
        let account = await broker.accountGeneration
        #expect(account != beforeAuthorization)
        let retired = try #require(preAuthenticationChannel)
        let connection = try await BundledRustViewerFilesFixtureTests.Connection.connect(identity, requiring: required)
        let peer = connection.peer
        let client = connection.client
        let channel = connection.channel
        #expect(!retired.isCurrent && retired !== channel && signedOut.channel !== channel)
        let attempt = try await broker.beginConnection()
        let control = XPCVerifiedSessionConnection(
            id: peer.connectionID, verifiedConnection: channel.physicalConnection, isCurrent: { channel.isCurrent }
        )
        let receipt = try #require(try await broker.provision(on: control, for: attempt))
        #expect(receipt.accountGeneration == account)
        let dashboard = try await connection.configureAndSubscribe(refresh: false)
        let generation = dashboard.checkpoint.generation
        async let discovery = client.send(.read(.settings(.repositories), generation: generation), on: peer)
        async let user = client.send(.rustFixtureRead(account: account), on: peer)
        let reference = try await connection.reference(dashboard)
        #expect(reference.address == .init(owner: "fixture", repository: "project", number: 1))
        #expect(reference.generation == generation)
        #expect(try await client.send(.rustDashboard(.resolve(reference)), on: peer) == .rustDashboard(.resolved))
        try await connection.bind(reference, subscription: dashboard.id)
        guard case .summary(let summary) = try await connection.read(.summary, reference: reference),
              case .read(.settings(.repositories(let repositories)), let servedGeneration) = try await discovery
        else { throw BackendXPCFailure.invalidMessage }
        #expect(summary.id == "PR_fixture")
        #expect(repositories.count == 101 && servedGeneration == generation)
        let currentUser = try await user
        #expect(currentUser == .rustFixtureRead(Data(#"{"login":"signed-rust-fixture"}"#.utf8)))
        let files = try await connection.files(reference)
        #expect(files.changedFiles == 101 && files.files.nodes.count == 100)
        let before = try await connection.audit(account)
        #expect(before.swiftEntries == 0)
        #expect(before.attempts == 7)
        let diagnostics = try await connection.subscribe(.diagnostics)
        guard case .snapshot(let event) = diagnostics.delivery,
              case .snapshot(.diagnostics(let records)) = event.update else { throw BackendXPCFailure.invalidMessage }
        #expect(records.count == 7)
        #expect(records.allSatisfy { $0.status == 200 && ($0.responseBytes ?? 0) > 0 && !$0.endpoint.contains("?") })
        #expect(records.contains { $0.operation == "PRViewer" })
        #expect(try await client.send(.unsubscribe(diagnostics.id), on: peer) == .acknowledged)
        #expect(try await client.send(.unsubscribe(dashboard.id), on: peer) == .acknowledged)
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await connection.read(.summary, reference: reference)
        }
        let after = try await connection.audit(account)
        #expect(after.attempts == before.attempts && after.swiftEntries == 0)
        let (oauthBody, _) = try await URLSession.shared.data(from: endpoint.appending(path: "oauth/trace"))
        #expect(try JSONDecoder().decode([OAuthCall].self, from: oauthBody) == [
            .init(method: "POST", phase: "device-code", status: 200),
            .init(method: "POST", phase: "pending", status: 200),
            .init(method: "POST", phase: "token", status: 200),
            .init(method: "GET", phase: "account", status: 200),
        ])
        print("RUST_INTEGRATED_FIXTURE helperPID=\(connection.channel.physicalConnection.processIdentifier) audit=\(after)")
        _ = try await client.send(.retireAccount(account), on: peer)
        await client.shutdown()
        try await broker.signOut()
        #expect(try image.legacySession() == nil)
        await broker.shutdown()
    }

    private struct OAuthCall: Decodable, Equatable {
        let method: String
        let phase: String
        let status: Int
    }
}
#endif
