#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import GitHubCore
import Testing
@testable import GHOrchestrator

struct BundledRustDashboardActionsFixtureTests {
    private let job = "/repos/fixture/project/actions/jobs/"
    private let run = "/repos/fixture/project/actions/runs/99"
    private let accessHash = "ccd74b7c1d3abac9147e9da8e5b04281055cc4f5744d25eb0c28fe73ce6346ec"

    @Test(.timeLimit(.minutes(1)))
    func signedDashboardDiagnosticsKeepTheOriginalOccurrenceAndLease() async throws {
        let endpoint = try #require(ProcessInfo.processInfo.environment["GH_RUST_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:)))
        try #require(XPCSessionMaterial.rustFixturePort(endpoint) != nil)
        let identity = try #require(XPCPeerIdentity())
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await Connection.connect(identity, fixtures: [.rustDashboardFixture, .rustDashboardActionsFixture])
        }
        let first = try await Connection.connect(identity)
        #expect(first.peer.capabilities == [.rustDashboardActionsFixture, .scopedState, .actions])
        let pid = first.channel.physicalConnection.processIdentifier
        try #require(pid > 0 && pid != ProcessInfo.processInfo.processIdentifier)
        let account = UUID()
        await #expect(throws: BackendXPCFailure.signedOut) { try await first.audit(account) }
        try await first.install(account, endpoint: endpoint)

        let listing = BackendXPCRustDashboardListing(category: .authored, pageSize: 2, repositories: [])
        let response = try await first.client.send(.rustDashboard(.list(account: account, listing)), on: first.peer)
        guard case .rustDashboard(.listing(let snapshot)) = response else { throw BackendXPCFailure.invalidMessage }
        let reference = try #require(snapshot.rows.first { $0.address.owner == "fixture" }?.reference)
        #expect(reference.address == .init(owner: "fixture", repository: "project", number: 1))
        #expect(reference.generation.account == account && reference.incarnation == first.peer.incarnation)
        #expect(reference.scope == .dashboard(.authored) && reference.base == nil)
        let initialListing = try await listingTrace(endpoint)
        #expect(initialListing.count == 1)
        #expect(try await trace(endpoint).isEmpty)
        let initialAudit = try await first.audit(account)
        #expect(initialAudit == .init(entered: 1, attempts: 1, terminal: 1, swiftEntries: 0))

        let original = try await first.details(.job(id: 50, runID: 99), reference)
        #expect(original.selection.address == reference.address)
        #expect(original.presentation == .init(
            runID: 99, runAttempt: 3, runStatus: "completed", runConclusion: "failure",
            runURL: URL(string: "https://github.com/fixture/project/actions/runs/99"),
            jobID: 50, jobAttempt: 2, jobStatus: "completed", jobConclusion: "failure",
            jobURL: URL(string: "https://github.com/fixture/project/actions/runs/99/job/50"),
            viewerCanRetry: false, retryLimitReached: true
        ))

        try await control("write", endpoint)
        let advanced = try await first.details(.run(id: 99), reference)
        #expect(advanced.selection.id != original.selection.id)
        #expect(advanced.presentation == .init(
            runID: 99, runAttempt: 4, runStatus: "completed", runConclusion: "failure",
            runURL: original.presentation.runURL, jobID: nil, jobAttempt: nil, jobStatus: nil,
            jobConclusion: nil, jobURL: nil, viewerCanRetry: true, retryLimitReached: true
        ))
        let positive = try await trace(endpoint)
        #expect(positive.map(\.operation) == [
            "actionsCheckJob", "actionsCheckRun", "actionsCheckAccess", "actionsCheckRun", "actionsCheckAccess"
        ])
        #expect(positive.map(\.method) == ["GET", "GET", "POST", "GET", "POST"])
        #expect(positive.map(\.target) == [job + "50", run, "/graphql", run, "/graphql"])
        #expect(positive.allSatisfy { $0.status == 200 && $0.bytes > 0 })
        #expect(positive.filter { $0.method == "POST" }.map(\.requestSHA256) == [accessHash, accessHash])
        #expect(try await first.audit(account) == .init(entered: 3, attempts: 6, terminal: 3, swiftEntries: 0))

        let forged = BackendXPCReference(
            incarnation: reference.incarnation, generation: reference.generation, scope: reference.scope,
            id: UUID(), address: reference.address, head: reference.head, base: nil
        )
        await #expect(throws: BackendXPCFailure.staleReference) { try await first.details(.run(id: 99), forged) }
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await first.read(.jobLog(original.selection), generation: reference.generation)
        }
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await first.read(.details(.viewer(reference), target: .run(id: 99)), generation: reference.generation)
        }
        #expect(try await trace(endpoint) == positive)
        await #expect(throws: BackendXPCFailure.denied) { try await first.details(.job(id: 51, runID: nil), reference) }
        await #expect(throws: BackendXPCFailure.actions(.requestStatus(410))) {
            try await first.details(.job(id: 52, runID: nil), reference)
        }
        try await control("changed-head", endpoint)
        await #expect(throws: BackendXPCFailure.dashboard(.detail(.changedHead))) {
            try await first.details(.run(id: 99), reference)
        }
        let beforeRetirement = try await trace(endpoint)
        #expect(Array(beforeRetirement.dropFirst(positive.count)).map(\.status) == [403, 410, 200, 200])

        try await control("hold", endpoint)
        let held = Task { try await first.details(.run(id: 99), reference) }
        try await control("arrived", endpoint)
        let replacement = try await Connection.connect(identity)
        #expect(replacement.peer.incarnation == first.peer.incarnation)
        let replacementAccount = UUID()
        try await replacement.install(replacementAccount, endpoint: endpoint)
        await #expect(throws: (any Error).self) { try await held.value }
        try await control("release", endpoint)
        await #expect(throws: BackendXPCFailure.staleGeneration) { try await replacement.details(.run(id: 99), reference) }
        let final = try await trace(endpoint)
        #expect(final.dropLast() == beforeRetirement[...])
        #expect(final.last?.target == run)
        #expect(try await listingTrace(endpoint) == initialListing)
        let audit = try await replacement.audit(replacementAccount)
        #expect(audit == .init(entered: 8, attempts: 11, terminal: 8, swiftEntries: 0))
        print("RUST_DASHBOARD_ACTIONS_SIGNED appPID=\(ProcessInfo.processInfo.processIdentifier) helperPID=\(pid) audit=\(audit)")
        await first.client.shutdown()
        await replacement.client.shutdown()
    }

    private struct Call: Decodable, Equatable {
        let operation: String
        let method: String
        let target: String
        let status: Int
        let requestSHA256: String
        let bytes: Int
    }

    private func control(_ action: String, _ endpoint: URL) async throws {
        let (_, response) = try await URLSession.shared.data(from: endpoint.appending(path: "actions-fixture/\(action)"))
        try #require((response as? HTTPURLResponse)?.statusCode == 204)
    }

    private func trace(_ endpoint: URL) async throws -> [Call] {
        let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: "actions-fixture/trace"))
        try #require((response as? HTTPURLResponse)?.statusCode == 200)
        return try JSONDecoder().decode([Call].self, from: data)
    }

    private func listingTrace(_ endpoint: URL) async throws -> [String] {
        struct ListingCall: Decodable { let requestSHA256: String }
        let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: "dashboard/trace"))
        try #require((response as? HTTPURLResponse)?.statusCode == 200)
        return try JSONDecoder().decode([ListingCall].self, from: data).map(\.requestSHA256)
    }

    private struct Connection {
        let client: BackendXPCClient
        let peer: BackendXPCPeer
        let channel: BackendXPCMachConnection

        static func connect(
            _ identity: XPCPeerIdentity, fixtures: Set<BackendXPCCapability> = [.rustDashboardActionsFixture]
        ) async throws -> Self {
            let client = BackendXPCClient(capabilities: [.scopedState, .actions], requiredCapabilities: fixtures) { _, onLoss in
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

        func read(_ operation: BackendXPCActionsRead, generation: BackendXPCGeneration) async throws -> BackendXPCActionsReadResult {
            guard case .read(.actionsFeature(let result), _) = try await client.send(
                .read(.actionsFeature(operation), generation: generation), on: peer
            ) else { throw BackendXPCFailure.invalidMessage }
            return result
        }

        func details(
            _ target: ActionsCheckTarget, _ reference: BackendXPCReference
        ) async throws -> (selection: BackendXPCActionsSelection, presentation: ActionsCheckDetails.Presentation) {
            guard case .details(let selection, let presentation) = try await read(
                .details(.dashboard(reference), target: target), generation: reference.generation
            ) else { throw BackendXPCFailure.invalidMessage }
            return (selection, presentation)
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
