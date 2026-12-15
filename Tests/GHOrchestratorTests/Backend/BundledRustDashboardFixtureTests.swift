#if RUST_DASHBOARD_FIXTURE
import Foundation
import struct GHOrchestratorCore.AppSettings
import struct GitHubCore.PullRequestSnapshotQueryLimits
import Testing
@testable import GHOrchestrator

struct BundledRustDashboardFixtureTests {
    @Test(.timeLimit(.minutes(1)))
    func rustValuesAndFailuresThroughTheSignedBundledService() async throws {
        let endpoint = try #require(
            ProcessInfo.processInfo.environment["GH_RUST_DASHBOARD_FIXTURE_URL"].flatMap(URL.init(string:))
        )
        try #require(BackendNativeProbeHTTPTransport.endpoint(endpoint) != nil)
        let identity = try #require(XPCPeerIdentity())
        let client = BackendXPCClient { _, onLoss in
            BackendXPCMachConnection(
                connection: NSXPCConnection(serviceName: identity.identifier),
                requirement: identity.requirement,
                interface: NSXPCInterface(with: BackendXPCServiceWire.self),
                onLoss: onLoss
            )
        }
        do {
            try await exercise(client: client, endpoint: endpoint)
        } catch {
            await client.shutdown()
            throw error
        }
        await client.shutdown()
    }

    private func exercise(client: BackendXPCClient, endpoint: URL) async throws {
        let peer = try await client.ready()
        let channel = try await client.channel(for: peer)
        let mach = try #require(channel as? BackendXPCMachConnection)
        let servicePID = mach.physicalConnection.processIdentifier
        try #require(servicePID > 0 && servicePID != ProcessInfo.processInfo.processIdentifier)
        let control = XPCVerifiedSessionConnection(
            id: peer.connectionID, verifiedConnection: mach.physicalConnection, isCurrent: { mach.isCurrent }
        )
        var fixture = XPCSessionMaterial(accessToken: "fixture-token", tokenType: "Bearer", expiresAt: nil)
        fixture.fixtureEndpoint = endpoint
        let account = UUID()
        let offer = try await control.prepare()
        try await control.install(fixture.seal(for: offer, generation: account))
        let scope = BackendXPCScope.dashboard(.authored)
        let initial = try await subscribe(scope, client: client, peer: peer)
        let generation = initial.checkpoint.generation
        #expect(generation.account == account)

        await #expect(throws: BackendXPCFailure.invalidMessage) {
            try await client.send(.refresh(.reviewRequested, generation: generation), on: peer)
        }
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await client.send(.refresh(.observed, generation: generation), on: peer)
        }
        #expect(try await client.ready() == peer)

        let request = BackendXPCOperation.refresh(.authored, generation: generation)
        try await command("hold", at: endpoint)
        let id = UUID()
        let cancelled = Task { try await client.send(request, id: id, on: peer) }
        try await command("arrived", at: endpoint)
        #expect(try await client.send(.cancel(id), on: peer) == .acknowledged)
        await #expect(throws: BackendXPCFailure.cancelled) { try await cancelled.value }
        try await command("release", at: endpoint)
        #expect(try await subscribe(scope, client: client, peer: peer).checkpoint == initial.checkpoint)

        #expect(try await client.send(request, on: peer) == .acknowledged)
        let published = try await subscribe(scope, client: client, peer: peer)
        guard case .snapshot(let event) = published.delivery,
              case .snapshot(.dashboard(.ready(let rows))) = event.update else {
            Issue.record("Expected a published Rust fixture row")
            return
        }
        #expect(rows.count == 1)
        let row = try #require(rows.first)
        #expect(row.title == "Rust fixture — café")
        #expect(row.isDraft)
        #expect(row.address == .init(owner: "fixture", repository: "project", number: 1))
        #expect(row.author == "fixture-author")
        #expect(row.checks == .pending)
        let reference = try #require(row.reference)
        #expect(reference.incarnation == peer.incarnation)
        #expect(reference.generation == generation)
        #expect(reference.head == String(repeating: "a", count: 40))
        let limits = BackendXPCDashboardQueryLimits(.init(
            searchResultLimit: 10, reviewThreadLimit: 1, reviewThreadCommentLimit: 1, checkContextLimit: 1
        ))
        let read = BackendXPCRead.dashboard(.reviewComments(reference, limits: limits))
        guard case .read(.dashboard(.reviewComments(let comments)), _) =
            try await client.send(.read(read, generation: generation), on: peer) else {
            Issue.record("Swift did not resolve the Rust-backed row's review comments")
            return
        }
        #expect(comments.threadCount == 1)
        #expect(comments.comments.count == 1)

        try await command("hold", at: endpoint)
        let superseded = Task { try await client.send(request, on: peer) }
        try await command("arrived", at: endpoint)
        let change = BackendXPCConfigurationChange(
            id: UUID(), dashboardScope: UUID(), notificationScope: UUID(),
            configuration: .init(AppSettings(dashboardPullRequestScope: .reviewRequested)),
            retiredNotificationScopes: []
        )
        guard case .configured(let checkpoint) = try await client.send(.configure(change, generation: generation), on: peer) else {
            Issue.record("Expected the dashboard configuration to replace its scope")
            return
        }
        try await command("release", at: endpoint)
        await #expect(throws: BackendXPCFailure.staleGeneration) { try await superseded.value }
        let current = try await subscribe(scope, client: client, peer: peer)
        #expect(current.checkpoint.generation == checkpoint.generation)
        #expect(current.checkpoint.revision == 0)
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await client.send(.read(read, generation: checkpoint.generation), on: peer)
        }
        #expect(try await client.ready() == peer)
    }

    private func subscribe(
        _ scope: BackendXPCScope, client: BackendXPCClient, peer: BackendXPCPeer
    ) async throws -> BackendXPCSubscription {
        let result = try await client.send(.subscribe(scope: scope, after: nil), on: peer)
        guard case .subscribed(let subscription) = result else { throw BackendXPCFailure.invalidMessage }
        _ = try await client.send(.unsubscribe(subscription.id), on: peer)
        return subscription
    }

    private func command(_ path: String, at endpoint: URL) async throws {
        let request = URLRequest(url: endpoint.appending(path: path), timeoutInterval: 12)
        let (_, response) = try await URLSession.shared.data(for: request)
        try #require((response as? HTTPURLResponse)?.statusCode == 204)
    }
}
#endif
