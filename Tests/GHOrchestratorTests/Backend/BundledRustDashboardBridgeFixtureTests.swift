#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import Testing
@testable import GHOrchestrator

struct BundledRustDashboardBridgeFixtureTests {
    private let bulk = BackendXPCRustDashboardListing(category: .observed, pageSize: 50, repositories: ["fixture/project"])

    @Test(.timeLimit(.minutes(1)))
    func signedListingWithLocalRevisionsAndScopedGraphQLThrottle() async throws {
        let endpoint = try #require(ProcessInfo.processInfo.environment["GH_RUST_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:)))
        try #require(XPCSessionMaterial.rustFixturePort(endpoint) != nil)
        let identity = try #require(XPCPeerIdentity())
        let account = UUID()
        let first = try await Connection.connect(identity)
        #expect(first.peer.capabilities == [.rustDashboardFixture, .scopedState])
        let pid = first.channel.physicalConnection.processIdentifier
        try #require(pid > 0 && pid != ProcessInfo.processInfo.processIdentifier)
        await #expect(throws: BackendXPCFailure.signedOut) { try await first.list(bulk, account: account) }
        try await first.install(account, endpoint: endpoint)

        let original = try await first.list(bulk, account: account)
        let initial = try await trace(endpoint)
        verifyPinnedPages(initial, startingUsed: 0)
        #expect(try await first.audit(account) == .init(entered: 1, attempts: 2, terminal: 1, swiftEntries: 0))
        #expect(original.rows.map(\.address.number) == Array(1...100))
        let row = try #require(original.rows.first)
        let reference = try #require(row.reference)
        let neighbor = try #require(original.rows.dropFirst().first?.reference)
        #expect(reference.incarnation == first.peer.incarnation)
        #expect(reference.generation.account == account)
        #expect(reference.scope == .dashboard(.observed))
        #expect(reference.address == row.address)
        #expect(reference.head == String(repeating: "a", count: 40))
        #expect(reference.base == nil)
        let timestamp = try #require(ISO8601DateFormatter().date(from: "2026-10-10T00:00:00Z"))
        #expect(row == .init(
            address: .init(owner: "fixture", repository: "project", number: 1), title: "Fixture PR 1", author: nil,
            url: try #require(URL(string: "https://github.com/fixture/project/pull/1")), isDraft: false,
            createdAt: timestamp, updatedAt: timestamp, review: .required, mergeability: .mergeable,
            checks: .pending, reference: reference
        ))
        #expect(original.rows.last?.checks == .successful)

        try await first.resolve(reference)
        let mismatched = BackendXPCReference(
            incarnation: reference.incarnation, generation: reference.generation, scope: reference.scope,
            id: neighbor.id, address: reference.address, head: reference.head, base: nil
        )
        await #expect(throws: BackendXPCFailure.staleReference) { try await first.resolve(mismatched) }
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await first.client.send(.rustFixtureRead(account: account), on: first.peer)
        }
        let oversized = BackendXPCRustDashboardListing(
            category: .observed, pageSize: 50, repositories: Array(repeating: "fixture/project", count: 17)
        )
        await #expect(throws: BackendXPCFailure.capacityExceeded) { try await first.list(oversized, account: account) }
        #expect(try await trace(endpoint) == initial)

        // The outstanding page could produce an empty listing. Its physical
        // lease is lost while the next peer retains the last committed result.
        try await control("hold", endpoint)
        let held = Task { try await first.list(bulk, account: account) }
        try await control("arrived", endpoint)
        await #expect(throws: BackendXPCFailure.capacityExceeded) { try await first.list(bulk, account: account) }
        try await first.resolve(reference)
        let second = try await Connection.connect(identity)
        #expect(second.peer.incarnation == first.peer.incarnation)
        await first.client.disconnect()
        await #expect(throws: (any Error).self) { try await held.value }
        try await second.install(account, endpoint: endpoint)
        try await control("release", endpoint)
        try await second.resolve(reference)
        #expect(try await trace(endpoint).count == 3)

        try await control("limit", endpoint)
        let limit = try await throttle { try await second.list(bulk, account: account) }
        let limited = try await trace(endpoint)
        try #require(limited.count == 4)
        let deadline = try #require(limit.retryAt)
        let reset = try #require(limited.last?.reset)
        let retryAt = try #require(limited.last?.retryAt)
        #expect(retryAt > reset)
        #expect(abs(deadline.timeIntervalSince1970 - Double(retryAt)) < 0.1)
        try await control("normal", endpoint)
        let deferred = try await throttle { try await second.list(bulk, account: account) }
        let deferredDeadline = try #require(deferred.retryAt)
        #expect(abs(deferredDeadline.timeIntervalSince(deadline)) < 0.1)
        try await second.resolve(reference)
        #expect(try await trace(endpoint) == limited)
        try await Task.sleep(for: .seconds(max(0, deadline.timeIntervalSinceNow) + 0.15))
        #expect(try await second.list(bulk, account: account) == original)
        let resumed = try await trace(endpoint)
        try #require(resumed.count == 6)
        verifyPinnedPages(Array(resumed.suffix(2)), startingUsed: 4)

        let partial = BackendXPCRustDashboardListing(
            category: .observed, pageSize: 3, repositories: ["fixture/project", "fixture/another"]
        )
        let result = try await second.list(partial, account: account)
        try #require(result.rows.map(\.address.number) == [2, 1, 10])
        guard case .partial(let rows, let warnings) = result else { throw BackendXPCFailure.invalidMessage }
        #expect(rows.map(\.checks) == [.successful, .pending, .withheld])
        #expect(rows[1].reference == reference)
        #expect(rows[2].reference == nil)
        #expect(warnings == [
            .init(page: 0, index: 1, address: nil, field: nil, message: "Row restricted"),
            .init(page: 1, index: 1, address: rows[2].address, field: .head, message: "Head restricted"),
        ])
        await #expect(throws: BackendXPCFailure.staleReference) { try await second.resolve(neighbor) }
        try #require(try await trace(endpoint).count == 8)
        let afterRecovery = try await verifyPermission(second, account: account, endpoint: endpoint)

        let empty = BackendXPCRustDashboardListing(category: .observed, pageSize: 50, repositories: [])
        #expect(try await second.list(empty, account: account) == .empty)
        await #expect(throws: BackendXPCFailure.staleReference) { try await second.resolve(reference) }
        #expect(try await trace(endpoint) == afterRecovery)
        let audit = try await second.audit(account)
        #expect(audit == .init(entered: 16, attempts: 10, terminal: 16, swiftEntries: 0))
        print("RUST_DASHBOARD_SIGNED appPID=\(ProcessInfo.processInfo.processIdentifier) helperPID=\(pid) audit=\(audit)")

        #expect(try await second.client.send(.retireAccount(account), on: second.peer) == .acknowledged)
        let replacement = try await Connection.connect(identity)
        try await replacement.install(UUID(), endpoint: endpoint)
        await #expect(throws: BackendXPCFailure.expiredReference) { try await replacement.resolve(reference) }
        #expect(try await trace(endpoint) == afterRecovery)
        await second.client.shutdown()
        await replacement.client.shutdown()
    }

    private func verifyPermission(_ connection: Connection, account: UUID, endpoint: URL) async throws -> [Call] {
        let authored = BackendXPCRustDashboardListing(category: .authored, pageSize: 2, repositories: [])
        try await control("permission", endpoint)
        await #expect(throws: BackendXPCFailure.denied) { try await connection.list(authored, account: account) }
        let denied = try await trace(endpoint)
        try #require(denied.count == 9)
        let call = try #require(denied.last)
        #expect(call.status == 403)
        #expect(call.method == "POST" && call.target == "/graphql")
        #expect(call.bytes == 52)
        #expect(call.responseSHA256 == "dbd2648a8b38caac0472f43bcced1701e42f7203978df2b4d17740e551ca3f4a")
        let reset = try #require(call.reset)
        #expect(Double(reset) > Date().timeIntervalSince1970)
        #expect(call.quota == .init(resource: "graphql", used: 5_000, remaining: 0, limit: 5_000, reset: reset))

        try await control("normal", endpoint)
        let recovery = try await connection.list(authored, account: account)
        guard case .ready(let rows) = recovery else { throw BackendXPCFailure.invalidMessage }
        #expect(rows.map(\.address.repository) == ["library", "project"])
        let trace = try await trace(endpoint)
        try #require(trace.count == 10)
        #expect(Array(trace.dropLast()) == denied)
        let recovered = try #require(trace.last)
        #expect(recovered.status == 200 && recovered.method == "POST" && recovered.target == "/graphql")
        #expect(recovered.requestSHA256 == call.requestSHA256)
        #expect(recovered.responseSHA256 == "f5b298f51749cef9ef48e1515ed035e4cc6004ba7a1d6004d5eed05e4d714ede")
        #expect(Double(reset) > Date().timeIntervalSince1970)
        return trace
    }

    private func throttle(_ work: () async throws -> BackendXPCDashboardSnapshot) async throws -> BackendXPCThrottle {
        do {
            _ = try await work()
            throw BackendXPCFailure.invalidMessage
        } catch BackendXPCFailure.throttled(let limit) {
            #expect(limit.bucket == .graphQL)
            #expect(limit.retryAt.map { $0 > Date() } == true)
            return limit
        }
    }

    private struct Call: Decodable, Equatable {
        let method: String
        let target: String
        let status: Int
        let bytes: Int
        let requestSHA256: String
        let responseSHA256: String
        let reset: Int?
        let retryAt: Int?
        let quota: Quota?
    }

    private struct Quota: Decodable, Equatable {
        let resource: String
        let used: Int
        let remaining: Int
        let limit: Int
        let reset: Int
    }

    private func verifyPinnedPages(_ calls: [Call], startingUsed: Int) {
        #expect(calls.allSatisfy { $0.method == "POST" && $0.target == "/graphql" && $0.status == 200 })
        #expect(calls.map(\.requestSHA256) == [
            "1142032708cdb98e67333470f551c21d4225ce798f10b4abe6137a8599caf40f",
            "fc371058327f3925fc600059ad37c0f5628f5441b7919438bcc95aba4633fd53",
        ])
        #expect(calls.map(\.responseSHA256) == [
            "ba8ee0a9f8ad30ed490c54b7661a475dc0e6017d7d166d45e7cc74592add4ac7",
            "a70f38224dd86cd585b86602e784245ad47972a9528af000992923630d227663",
        ])
        #expect(calls.map(\.bytes).reduce(0, +) == 49_863)
        let expectedQuota: [Quota] = [startingUsed + 2, startingUsed + 4].map { used in
            .init(resource: "graphql", used: used, remaining: 5_000 - used, limit: 5_000, reset: 1_791_594_000)
        }
        #expect(calls.map(\.quota) == expectedQuota.map(Optional.some))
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

    private struct Connection {
        let client: BackendXPCClient
        let peer: BackendXPCPeer
        let channel: BackendXPCMachConnection

        static func connect(_ identity: XPCPeerIdentity) async throws -> Self {
            let client = BackendXPCClient(capabilities: [.scopedState], requiredCapabilities: [.rustDashboardFixture]) { _, onLoss in
                BackendXPCMachConnection(
                    connection: NSXPCConnection(serviceName: identity.identifier),
                    requirement: identity.requirement,
                    interface: NSXPCInterface(with: BackendXPCServiceWire.self),
                    onLoss: onLoss
                )
            }
            let peer = try await client.ready()
            let channel = try #require(try await client.channel(for: peer) as? BackendXPCMachConnection)
            return Self(client: client, peer: peer, channel: channel)
        }

        func install(_ account: UUID, endpoint: URL) async throws {
            let control = XPCVerifiedSessionConnection(
                id: peer.connectionID, verifiedConnection: channel.physicalConnection, isCurrent: { channel.isCurrent }
            )
            var material = XPCSessionMaterial(accessToken: XPCSessionMaterial.rustFixtureToken, tokenType: "Bearer", expiresAt: nil)
            material.rustFixtureEndpoint = endpoint
            let offer = try await control.prepare()
            try await control.install(material.seal(for: offer, generation: account))
        }

        func list(_ request: BackendXPCRustDashboardListing, account: UUID) async throws -> BackendXPCDashboardSnapshot {
            guard case .rustDashboard(.listing(let snapshot)) = try await client.send(
                .rustDashboard(.list(account: account, request)), on: peer
            ) else { throw BackendXPCFailure.invalidMessage }
            return snapshot
        }

        func resolve(_ reference: BackendXPCReference) async throws {
            #expect(try await client.send(.rustDashboard(.resolve(reference)), on: peer) == .rustDashboard(.resolved))
        }

        func audit(_ account: UUID) async throws -> BackendXPCRustFixtureAudit {
            guard case .rustDashboard(.audit(let audit)) = try await client.send(
                .rustDashboard(.audit(account: account)), on: peer
            ) else { throw BackendXPCFailure.invalidMessage }
            return audit
        }
    }
}
#endif
