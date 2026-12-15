#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import GHOrchestratorCore
import struct GHOrchestratorCore.GitHubSession
import Testing
@testable import GHOrchestrator

struct BundledRustConfiguredDashboardFixtureTests {
    @MainActor
    @Test(.timeLimit(.minutes(1)))
    func appConnectionConfiguresRustReviewAndReplaysAcrossScopeAndPeerChanges() async throws {
        let endpoint = try #require(ProcessInfo.processInfo.environment["GH_RUST_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:)))
        let identity = try #require(XPCPeerIdentity())
        let store = AppGitHubFixtureCredentialStore(session: GitHubSession(
            accessToken: XPCSessionMaterial.rustFixtureToken, tokenType: "Bearer", username: "fixture"
        ))
        let broker = try XPCSessionBroker(credentials: AppGitHubCredentials(store: store), dashboardFixtureEndpoint: endpoint)
        let factory: BackendXPCClient.Factory = { id, onLoss in
            BackendXPCMachConnection(
                connection: NSXPCConnection(serviceName: identity.identifier),
                requirement: identity.requirement,
                interface: NSXPCInterface(with: BackendXPCServiceWire.self)
            ) {
                onLoss()
                Task { await broker.connectionEnded(id) }
            }
        }
        let required: Set<BackendXPCCapability> = [.rustDashboardFixture, .lifecycle, .dashboard, .scopedState]
        let client = BackendXPCClient(requiredCapabilities: required, factory: factory)
        let connection = XPCBackendConnection(broker: broker, dashboardFixtureClient: client, makeChannel: factory)
        let status = try await connection.status()
        let account = status.checkpoint.generation.account
        let first = try await client.ready()
        #expect(first.capabilities == required)
        #expect(first.version == BackendXPCVersionRange.current.maximum)
        let channel = try #require(try await client.channel(for: first) as? BackendXPCMachConnection)
        let pid = channel.physicalConnection.processIdentifier
        try #require(pid > 0 && pid != ProcessInfo.processInfo.processIdentifier)
        #expect(status.checkpoint.scope == .status)
        for scope: BackendXPCScope in [.notifications, .diagnostics, .repositories] {
            await #expect(throws: BackendXPCFailure.unavailable) {
                try await client.send(.subscribe(scope: scope, after: nil), on: first)
            }
        }
        let baseline = try await trace(endpoint)
        let reviewSettings = AppSettings(dashboardPullRequestScope: .reviewRequested, graphQLSearchResultLimit: 8)
        try await connection.configure(change(reviewSettings))
        let review = await connection.makeSubscription(for: .dashboard(.reviewRequested))
        let ready = try await settledSnapshot(review)
        guard case .partial(let rows, let warnings) = ready else { throw BackendXPCFailure.invalidMessage }
        try #require(rows.map(\.address.number) == Array(2...9))
        #expect(rows.allSatisfy { $0.address.owner == "elsewhere" && $0.address.repository == "library" })
        #expect(rows.map(\.checks) == [.failed, .missing, .withheld, .withheld, .withheld, .withheld, .withheld, .withheld])
        #expect(warnings == [.init(page: 0, index: 5, address: rows[5].address, field: .checks, message: "Checks restricted")])
        let reference = try #require(rows.first?.reference)
        let checkpoint = try #require(await review.checkpoint)
        #expect(reference.generation == checkpoint.generation)
        #expect(checkpoint.generation != status.checkpoint.generation)
        #expect(reference.scope == .dashboard(.reviewRequested))
        #expect(try await client.send(.rustDashboard(.resolve(reference)), on: first) == .rustDashboard(.resolved))
        let rawList = BackendXPCRustDashboardListing(category: .reviewRequested, pageSize: 8, repositories: [])
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await client.send(.rustDashboard(.list(account: account, rawList)), on: first)
        }
        let detail = BackendXPCRead.dashboard(.confirmRetry(reference, runID: 1, jobID: 1, command: UUID()))
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await client.send(.read(detail, generation: checkpoint.generation), on: first)
        }
        let listed = try await trace(endpoint)
        try #require(listed.count == baseline.count + 1)
        let call = try #require(listed.last)
        #expect(call == .init(
            method: "POST", target: "/graphql", status: 200, bytes: 3936,
            requestSHA256: "298858badde28d49ad6ed33e43b7c4ba67766dba118bf3e143da90aea7078f3c",
            responseSHA256: "a22c796f732cf4704ffa766be86e9f6b1e952af0ee42eb173785d11d288c4ba3",
            quota: .init(resource: "graphql", used: 2, remaining: 4998, limit: 5000, reset: 1_791_594_000)
        ))

        try await control("graphql-permission", endpoint)
        try await connection.refreshDashboard(.reviewRequested, afterMutation: false)
        #expect(try await settledSnapshot(review) == .stale(lastGood: rows, reason: .invalidMessage))
        #expect(try await trace(endpoint).count == listed.count + 1)
        try await control("normal", endpoint)
        try await connection.refreshDashboard(.reviewRequested, afterMutation: false)
        #expect(try await settledSnapshot(review) == ready)
        let recovered = try #require(await review.checkpoint)
        let beforeReconnect = try await trace(endpoint)
        #expect(beforeReconnect.count == listed.count + 2)

        await connection.disconnect()
        #expect(try await review.synchronize() == .kept)
        let replacement = try await client.ready()
        #expect(replacement.incarnation == first.incarnation && replacement.connectionID != first.connectionID)
        #expect(await review.checkpoint == recovered)
        #expect(try await trace(endpoint) == beforeReconnect)

        try await control("hold", endpoint)
        let held = Task { try await connection.refreshDashboard(.reviewRequested, afterMutation: false) }
        try await control("arrived", endpoint)
        _ = try await review.synchronize()
        #expect(await review.snapshot == .dashboard(.loading(lastGood: rows)))
        let emptySettings = AppSettings(dashboardPullRequestScope: .all, graphQLSearchResultLimit: 8)
        try await connection.configure(change(emptySettings))
        let empty = await connection.makeSubscription(for: .dashboard(.observed))
        #expect(try await settledSnapshot(empty) == .empty)
        let emptyCheckpoint = try #require(await empty.checkpoint)
        #expect(emptyCheckpoint.generation != recovered.generation)
        try await control("release", endpoint)
        await #expect(throws: BackendXPCFailure.staleGeneration) { try await held.value }
        _ = try await review.synchronize()
        #expect(await review.snapshot == .dashboard(.loading(lastGood: [])))
        #expect(await review.checkpoint?.generation == emptyCheckpoint.generation)
        #expect(await review.checkpoint?.revision == 0)
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await client.send(.rustDashboard(.resolve(reference)), on: replacement)
        }
        #expect(try await trace(endpoint).count == beforeReconnect.count + 1)
        let audit = try await client.send(.rustDashboard(.audit(account: account)), on: replacement)
        #expect(audit == .rustDashboard(.audit(.init(entered: 7, attempts: 4, terminal: 7, swiftEntries: 0))))
        print("RUST_CONFIGURED_DASHBOARD appPID=\(ProcessInfo.processInfo.processIdentifier) helperPID=\(pid) audit=\(audit)")
        await review.close()
        await empty.close()
        await connection.disconnect()
        await broker.shutdown()
        await client.shutdown()
    }

    private func change(_ settings: AppSettings) -> BackendXPCConfigurationChange {
        .init(
            id: UUID(), dashboardScope: UUID(), notificationScope: UUID(),
            configuration: .init(settings), retiredNotificationScopes: []
        )
    }

    private func settledSnapshot(_ feed: BackendXPCSubscriptionClient) async throws -> BackendXPCDashboardSnapshot {
        for _ in 0..<3 {
            _ = try await feed.synchronize(wait: true)
            if case .dashboard(let snapshot) = await feed.snapshot {
                if case .loading = snapshot { continue }
                return snapshot
            }
        }
        throw BackendXPCFailure.invalidMessage
    }

    private struct Call: Decodable, Equatable {
        struct Quota: Decodable, Equatable {
            let resource: String
            let used: Int
            let remaining: Int
            let limit: Int
            let reset: Int
        }
        let method: String
        let target: String
        let status: Int
        let bytes: Int
        let requestSHA256: String
        let responseSHA256: String
        let quota: Quota?
    }

    private func control(_ action: String, _ endpoint: URL) async throws {
        let (_, response) = try await URLSession.shared.data(from: endpoint.appending(path: "dashboard/\(action)"))
        try #require((response as? HTTPURLResponse)?.statusCode == 204)
    }

    private func trace(_ endpoint: URL) async throws -> [Call] {
        let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: "dashboard/trace"))
        try #require((response as? HTTPURLResponse)?.statusCode == 200)
        return try JSONDecoder().decode([Call].self, from: data)
    }
}
#endif
