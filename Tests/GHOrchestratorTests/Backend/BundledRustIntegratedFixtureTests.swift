#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import Testing
@testable import GHOrchestrator

struct BundledRustIntegratedFixtureTests {
    @Test(.timeLimit(.minutes(1)))
    func schedulerReferenceAdmitsViewerWhileSettingsSharesTheSignedLease() async throws {
        let endpoint = try #require(ProcessInfo.processInfo.environment["GH_RUST_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:)))
        let identity = try #require(XPCPeerIdentity())
        let required = BackendXPCCapability.ordinary.union([.rustIntegratedFixture])
        let connection = try await BundledRustViewerFilesFixtureTests.Connection.connect(identity, requiring: required)
        let peer = connection.peer
        let client = connection.client
        let account = UUID()
        #expect(peer.capabilities == required)
        await #expect(throws: BackendXPCFailure.signedOut) {
            try await client.send(.rustFixtureRead(account: account), on: peer)
        }
        try await connection.install(account, endpoint: endpoint)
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
        #expect(try await client.send(.unsubscribe(dashboard.id), on: peer) == .acknowledged)
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await connection.read(.summary, reference: reference)
        }
        let after = try await connection.audit(account)
        #expect(after.attempts == before.attempts && after.swiftEntries == 0)
        print("RUST_INTEGRATED_FIXTURE helperPID=\(connection.channel.physicalConnection.processIdentifier) audit=\(after)")
        _ = try await client.send(.retireAccount(account), on: peer)
        await client.shutdown()
    }
}
#endif
