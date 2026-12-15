#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import GHOrchestratorCore
import Testing
@testable import GHOrchestrator

struct BundledRustSettingsBridgeFixtureTests {
    private let repository = ObservedRepository(owner: "fixture", name: "project")
    private let workflowsPath = "/repos/fixture/project/actions/workflows"
    private let discovery = "/user/repos?affiliation=owner,collaborator,organization_member&sort=full_name&per_page=100&page="

    @Test(.timeLimit(.minutes(1)))
    func signedSettingsUsesOneScopedReadOwner() async throws {
        let endpoint = try #require(ProcessInfo.processInfo.environment["GH_RUST_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:)))
        try #require(XPCSessionMaterial.rustFixturePort(endpoint) != nil)
        let identity = try #require(XPCPeerIdentity())
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await Connection.connect(identity, required: [.rustSettingsFixture, .rustDashboardFixture])
        }
        let first = try await Connection.connect(identity)
        #expect(first.peer.capabilities == [.rustSettingsFixture, .scopedState, .repositories])
        let pid = first.channel.physicalConnection.processIdentifier
        try #require(pid > 0 && pid != ProcessInfo.processInfo.processIdentifier)
        await #expect(throws: BackendXPCFailure.signedOut) {
            try await first.read(.settings(.repositories), generation: .init())
        }
        let generation = try await first.install(endpoint: endpoint)
        let workflow = try await verifyCatalogs(first, generation: generation)
        try await verifyInsights(first, generation: generation, workflow: workflow, endpoint: endpoint)
        try await verifyNoOps(first, generation: generation, endpoint: endpoint)
        try await verifyFailures(first, generation: generation, endpoint: endpoint)
        let (second, replacement) = try await verifyCancellationAndReplacement(
            first, generation: generation, workflow: workflow, endpoint: endpoint, identity: identity
        )
        try await verifyThrottle(second, generation: replacement, endpoint: endpoint)
        let calls = try await trace(endpoint)
        let audit = try await second.audit(replacement.account)
        #expect(audit == .init(entered: 17, attempts: 22, terminal: 17, swiftEntries: 0))
        #expect(calls.count == Int(audit.attempts))
        print("RUST_SETTINGS_SIGNED appPID=\(ProcessInfo.processInfo.processIdentifier) helperPID=\(pid) audit=\(audit)")
        await first.client.shutdown()
        await second.client.shutdown()
    }

    private func verifyCatalogs(_ connection: Connection, generation: BackendXPCGeneration) async throws -> ActionsWorkflowItem {
        guard case .settings(.repositories(let repositories)) = try await connection.read(.settings(.repositories), generation: generation),
              case .repositories(let page) = try await connection.read(.repositories(after: nil), generation: generation),
              case .settings(.workflows(let workflows)) = try await connection.read(.settings(.workflows(repository)), generation: generation)
        else { throw BackendXPCFailure.invalidMessage }
        #expect(repositories.count == 101)
        #expect(Set(repositories.map(\.normalizedLookupKey)).count == 101)
        let names = repositories.map(\.fullName)
        #expect(names == names.sorted { $0.localizedStandardCompare($1) == .orderedAscending })
        let two = try #require(names.firstIndex(of: "fixture/repo2"))
        let ten = try #require(names.firstIndex(of: "fixture/Repo10"))
        #expect(two < ten)
        #expect(page.next == nil)
        #expect(page.items.map { "\($0.owner)/\($0.name)" } == names)
        #expect(page.items.contains(.init(owner: "fixture", name: "project", url: URL(string: "https://github.com/fixture/project")!)))
        #expect(workflows.map(\.name) == ["Build", "Café"])
        let workflow = try #require(workflows.first)
        #expect(workflow == .init(id: 42, name: "Build", path: ".github/build.yml", state: "active", htmlURL: URL(string: "actions/workflow%20a.yml")))
        #expect(try await connection.read(.settings(.jobNames(repository, workflow: workflow)), generation: generation) == .settings(.jobNames(["Build", "Test"])))
        return workflow
    }

    private func verifyInsights(
        _ connection: Connection, generation: BackendXPCGeneration, workflow: ActionsWorkflowItem, endpoint: URL
    ) async throws {
        let now = Date(timeIntervalSince1970: 1_776_254_400.75)
        var targets = [discovery + "1", discovery + "2", discovery + "1", discovery + "2", workflowsPath,
                       workflowsPath + "/42/runs", "/repos/fixture/project/actions/runs/121/jobs", "/repos/fixture/project/actions/runs/121/jobs?page=2"]
        let formatter = ISO8601DateFormatter()
        let calendar = Calendar.current
        for period in [ActionsInsightsPeriod.last7Days, .last30Days] {
            let interval = period.dateInterval(containing: now, calendar: calendar)
            let query = "\(formatter.string(from: interval.start))..\(formatter.string(from: interval.end))"
            targets.append(workflowsPath + "/42/runs?per_page=100&page=1&created=" + query)
            if period == .last7Days { targets += ["/graphql", "/repos/fixture/project/actions/runs/3/jobs?per_page=100&page=1"] }
            let request = BackendXPCSettingsRead.insights(repository, workflow: workflow, jobName: " build ", period: period, now: now)
            guard case .settings(.insights(let report)) = try await connection.read(.settings(request), generation: generation) else {
                throw BackendXPCFailure.invalidMessage
            }
            #expect(report.dateInterval == interval)
            #expect(report.summary == .init(totalCount: 2, successCount: 1, failureCount: 1, averageDurationSeconds: 3))
            #expect(!report.isWorkflowRunResultCapped && report.isJobResultCapped)
            #expect(report.dataPoints == [.init(date: calendar.startOfDay(for: now), successCount: 1, failureCount: 1, averageDurationSeconds: 3)])
        }
        let calls = try await trace(endpoint)
        #expect(calls.map(\.target) == targets)
        #expect(calls.map(\.method) == targets.map { $0 == "/graphql" ? "POST" : "GET" })
        #expect(calls.allSatisfy { $0.status == 200 && $0.bytes > 0 })
        let checkRuns = try #require(calls.first { $0.method == "POST" })
        #expect(checkRuns.requestSHA256 == "8280d81d24cd6c80c54f79877bbbd401a120b17e4c82c8ccc62bed7f11675310")
        #expect(checkRuns.quota.resource == "graphql" && checkRuns.quota.used == 1 && checkRuns.quota.remaining == 4_999)
        let rest = calls.filter { $0.method == "GET" }
        #expect(rest.map(\.quota.used) == Array(1...11))
        #expect(rest.map(\.quota.remaining) == rest.map { 5_000 - $0.quota.used })
        #expect(rest.allSatisfy { $0.quota.resource == "core" && $0.quota.limit == 5_000 })
    }

    private func verifyNoOps(_ connection: Connection, generation: BackendXPCGeneration, endpoint: URL) async throws {
        let before = try await trace(endpoint)
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await connection.read(.repositories(after: "obsolete"), generation: generation)
        }
        await #expect(throws: BackendXPCFailure.settings(.init(feature: .workflows, reason: .invalidRepository))) {
            try await connection.read(.settings(.workflows(.init(owner: "..", name: "bad"))), generation: generation)
        }
        var stale = generation
        stale.configuration = UUID()
        await #expect(throws: BackendXPCFailure.staleGeneration) {
            try await connection.read(.settings(.repositories), generation: stale)
        }
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await connection.client.send(.rustFixtureRead(account: generation.account), on: connection.peer)
        }
        #expect(try await trace(endpoint) == before)
        #expect(try await connection.audit(generation.account) == .init(entered: 8, attempts: 12, terminal: 8, swiftEntries: 0))
    }

    private func verifyFailures(_ connection: Connection, generation: BackendXPCGeneration, endpoint: URL) async throws {
        let operation = BackendXPCRead.settings(.workflows(repository))
        try await control("permission", endpoint)
        await #expect(throws: BackendXPCFailure.settings(.init(feature: .workflows, reason: .requestStatus(403)))) {
            try await connection.read(operation, generation: generation)
        }
        try await control("normal", endpoint)
        _ = try await connection.read(operation, generation: generation)
        let (userTrace, _) = try await URLSession.shared.data(from: endpoint.appending(path: "trace"))
        try await control("redirect", endpoint)
        await #expect(throws: BackendXPCFailure.settings(.init(feature: .workflows, reason: .requestStatus(302)))) {
            try await connection.read(operation, generation: generation)
        }
        let (afterRedirect, _) = try await URLSession.shared.data(from: endpoint.appending(path: "trace"))
        #expect(userTrace == afterRedirect)
        let tail = Array(try await trace(endpoint).suffix(3))
        #expect(tail.map(\.target) == Array(repeating: workflowsPath, count: 3))
        #expect(tail.map(\.status) == [403, 200, 302])
        #expect(tail.first?.quota.remaining == 0)
        try await control("normal", endpoint)
    }

    private func verifyCancellationAndReplacement(
        _ connection: Connection, generation: BackendXPCGeneration, workflow: ActionsWorkflowItem,
        endpoint: URL, identity: XPCPeerIdentity
    ) async throws -> (Connection, BackendXPCGeneration) {
        let operation = BackendXPCRead.settings(.workflows(repository))
        try await control("hold", endpoint)
        let id = UUID()
        let held = Task { try await connection.read(operation, generation: generation, id: id) }
        try await control("arrived", endpoint)
        #expect(try await connection.read(.settings(.jobNames(repository, workflow: workflow)), generation: generation) == .settings(.jobNames(["Build", "Test"])))
        #expect(try await connection.client.send(.cancel(id), on: connection.peer) == .acknowledged)
        await #expect(throws: BackendXPCFailure.cancelled) { try await held.value }
        try await control("release", endpoint)

        try await control("hold", endpoint)
        let stale = Task { try await connection.read(operation, generation: generation) }
        try await control("arrived", endpoint)
        let second = try await Connection.connect(identity)
        #expect(second.peer.incarnation == connection.peer.incarnation)
        let replacement = try await second.install(endpoint: endpoint)
        #expect(replacement.account != generation.account)
        do {
            _ = try await stale.value
            Issue.record("Retired account published a held workflow result")
        } catch BackendXPCFailure.cancelled {
        } catch BackendXPCFailure.disconnected {
        } catch BackendXPCFailure.signedOut {
        }
        try await control("release", endpoint)
        guard case .settings(.workflows(let current)) = try await second.read(operation, generation: replacement) else {
            throw BackendXPCFailure.invalidMessage
        }
        #expect(current.first == workflow)
        let tail = Array(try await trace(endpoint).suffix(6))
        #expect(tail.map(\.target) == [workflowsPath, workflowsPath + "/42/runs",
            "/repos/fixture/project/actions/runs/121/jobs", "/repos/fixture/project/actions/runs/121/jobs?page=2", workflowsPath, workflowsPath])
        return (second, replacement)
    }

    private func verifyThrottle(_ connection: Connection, generation: BackendXPCGeneration, endpoint: URL) async throws {
        try await control("throttle", endpoint)
        let first = try await rateLimit(connection, generation: generation)
        let limited = try await trace(endpoint)
        let last = try #require(limited.last)
        #expect(last.target == workflowsPath && last.status == 403 && last.quota.remaining == 0)
        #expect(first.bucket == .rest)
        let deadline = try #require(first.retryAt)
        #expect(abs(deadline.timeIntervalSince1970 - Double(last.quota.reset)) < 0.1)
        try await control("normal", endpoint)
        let deferred = try await rateLimit(connection, generation: generation)
        #expect(deferred.bucket == .rest)
        #expect(abs(try #require(deferred.retryAt).timeIntervalSince(deadline)) < 0.1)
        #expect(try await trace(endpoint) == limited)
    }

    private func rateLimit(_ connection: Connection, generation: BackendXPCGeneration) async throws -> BackendXPCThrottle {
        do {
            _ = try await connection.read(.settings(.workflows(repository)), generation: generation)
            throw BackendXPCFailure.invalidMessage
        } catch BackendXPCFailure.throttled(let limit) {
            return limit
        }
    }

    private func control(_ action: String, _ endpoint: URL) async throws {
        let (_, response) = try await URLSession.shared.data(from: endpoint.appending(path: "settings/\(action)"))
        try #require((response as? HTTPURLResponse)?.statusCode == 204)
    }

    private func trace(_ endpoint: URL) async throws -> [Call] {
        let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: "settings/trace"))
        try #require((response as? HTTPURLResponse)?.statusCode == 200)
        return try JSONDecoder().decode([Call].self, from: data)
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
        let quota: Quota
    }

    private struct Connection {
        let client: BackendXPCClient
        let peer: BackendXPCPeer
        let channel: BackendXPCMachConnection

        static func connect(_ identity: XPCPeerIdentity, required: Set<BackendXPCCapability> = [.rustSettingsFixture]) async throws -> Self {
            let client = BackendXPCClient(requiredCapabilities: required) { _, onLoss in
                BackendXPCMachConnection(connection: NSXPCConnection(serviceName: identity.identifier),
                                         requirement: identity.requirement, interface: NSXPCInterface(with: BackendXPCServiceWire.self),
                                         onLoss: onLoss)
            }
            let peer = try await client.ready()
            let channel = try #require(try await client.channel(for: peer) as? BackendXPCMachConnection)
            return Self(client: client, peer: peer, channel: channel)
        }

        func install(endpoint: URL) async throws -> BackendXPCGeneration {
            let control = XPCVerifiedSessionConnection(
                id: peer.connectionID, verifiedConnection: channel.physicalConnection, isCurrent: { channel.isCurrent }
            )
            let account = UUID()
            var material = XPCSessionMaterial(accessToken: XPCSessionMaterial.rustFixtureToken, tokenType: "Bearer", expiresAt: nil)
            material.rustFixtureEndpoint = endpoint
            let offer = try await control.prepare()
            try await control.install(material.seal(for: offer, generation: account))
            guard case .subscribed(let subscription) = try await client.send(.subscribe(scope: .repositories, after: nil), on: peer) else {
                throw BackendXPCFailure.invalidMessage
            }
            #expect(subscription.checkpoint.generation.account == account)
            _ = try await client.send(.unsubscribe(subscription.id), on: peer)
            return subscription.checkpoint.generation
        }

        func read(_ operation: BackendXPCRead, generation: BackendXPCGeneration, id: UUID = UUID()) async throws -> BackendXPCReadResult {
            guard case .read(let result, _) = try await client.send(.read(operation, generation: generation), id: id, on: peer) else {
                throw BackendXPCFailure.invalidMessage
            }
            return result
        }

        func audit(_ account: UUID) async throws -> BackendXPCRustFixtureAudit {
            guard case .rustFixtureAudit(let audit) = try await client.send(.rustSettingsAudit(account: account), on: peer) else {
                throw BackendXPCFailure.invalidMessage
            }
            return audit
        }
    }
}
#endif
