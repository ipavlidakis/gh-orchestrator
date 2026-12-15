#if RUST_DASHBOARD_FIXTURE
import Foundation
import struct GHOrchestratorCore.AppSettings
import GitHubCore
import Synchronization
import Testing
@testable import GHOrchestrator

struct BundledRustDashboardFixtureTests {
    @Test(.timeLimit(.minutes(1)))
    func bothDashboardEnginesAndSwiftRevisionPathsThroughTheSignedBundledService() async throws {
        let endpoint = try #require(
            ProcessInfo.processInfo.environment["GH_RUST_DASHBOARD_FIXTURE_URL"].flatMap(URL.init(string:))
        )
        try #require(BackendNativeProbeHTTPTransport.endpoint(endpoint) != nil)
        for engine: BackendXPCDashboardEngine in [.swift, .rust] {
            try await command("reset", at: endpoint)
            try await exercise(engine, endpoint: endpoint)
        }
    }

    private func exercise(_ engine: BackendXPCDashboardEngine, endpoint: URL) async throws {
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
            try await exercise(engine, client: client, endpoint: endpoint)
        } catch {
            await client.shutdown()
            throw error
        }
        await client.shutdown()
    }

    private func exercise(
        _ engine: BackendXPCDashboardEngine, client: BackendXPCClient, endpoint: URL
    ) async throws {
        let peer = try await client.ready()
        let channel = try await client.channel(for: peer)
        let mach = try #require(channel as? BackendXPCMachConnection)
        let servicePID = mach.physicalConnection.processIdentifier
        try #require(servicePID > 0 && servicePID != ProcessInfo.processInfo.processIdentifier)
        let account = UUID()
        try await install(account, engine: engine, client: client, peer: peer, endpoint: endpoint)
        let scope = BackendXPCScope.dashboard(.authored)
        let initial = try await subscribe(scope, client: client, peer: peer)
        let generation = initial.checkpoint.generation
        #expect(generation.account == account)

        #expect(try await client.send(.refresh(.observed, generation: generation), on: peer) == .acknowledged)
        let empty = try await subscribe(.dashboard(.observed), client: client, peer: peer)
        #expect(try snapshot(empty) == .empty)
        #expect(try await trace(endpoint).isEmpty)

        #expect(try await client.send(.refresh(.reviewRequested, generation: generation), on: peer) == .acknowledged)
        let review = try await subscribe(.dashboard(.reviewRequested), client: client, peer: peer)
        guard case .partial(let reviewRows, let warnings) = try snapshot(review) else {
            Issue.record("Expected a scoped partial-access warning")
            return
        }
        #expect(reviewRows.contains { $0.checks == .withheld })
        #expect(warnings.count == 1)
        #expect(warnings.first?.field == .checks)
        #expect(warnings.first?.index == 5)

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
        let rows = try snapshot(published).rows
        #expect(rows.count == 2)
        let row = try #require(rows.first { $0.address.owner == "fixture" })
        #expect(row.title == "Fixture PR 1 — café")
        #expect(!row.isDraft)
        #expect(row.address == .init(owner: "fixture", repository: "project", number: 1))
        #expect(row.author == "fixture-author")
        #expect(row.checks == .pending)
        #expect(row.review == .required)
        #expect(row.mergeability == .mergeable)
        let reference = try #require(row.reference)
        #expect(reference.incarnation == peer.incarnation)
        #expect(reference.generation == generation)
        #expect(reference.head == String(repeating: "a", count: 40))
        let limits = BackendXPCDashboardQueryLimits(.init(
            searchResultLimit: 10, reviewThreadLimit: 1, reviewThreadCommentLimit: 1, checkContextLimit: 1
        ))
        let read = BackendXPCRead.dashboard(.reviewComments(reference, limits: limits))
        let beforeDetails = try await trace(endpoint).count
        guard case .read(.dashboard(.reviewComments(let comments)), _) =
            try await client.send(.read(read, generation: generation), on: peer) else {
            Issue.record("Swift did not resolve the selected listing's review comments")
            return
        }
        #expect(comments.threadCount == 1)
        #expect(comments.comments.count == 1)

        let commandID = UUID()
        let write = BackendXPCWrite.dashboard(.rerunJob(reference, runID: 10, jobID: 1, command: commandID))
        #expect(try await client.send(.write(write, generation: generation), id: commandID, on: peer)
            == .written(.dashboard(.rerunAccepted), generation: generation))
        let detailCalls = try await Array(trace(endpoint).dropFirst(beforeDetails))
        #expect(!detailCalls.contains { $0.query?.contains("search(") == true })
        #expect(detailCalls.filter { $0.fixture == "comments-current" }.count == 1)
        #expect(detailCalls.filter { $0.method == "POST" && $0.target.hasSuffix("/rerun") }.count == 1)

        try await command("hold-rerun", at: endpoint)
        let lostCommand = UUID()
        let sent = Task {
            try await client.send(.write(.dashboard(.rerunJob(reference, runID: 10, jobID: 1, command: lostCommand)),
                                         generation: generation), id: lostCommand, on: peer)
        }
        try await command("hold", at: endpoint)
        let interrupted = Task { try await client.send(request, on: peer) }
        try await command("arrived", at: endpoint)
        try await command("rerun-arrived", at: endpoint)
        mach.physicalConnection.invalidate()
        await #expect(throws: BackendXPCFailure.disconnected) { try await interrupted.value }
        await #expect(throws: BackendXPCFailure.uncertain(command: lostCommand)) { try await sent.value }
        try await command("release", at: endpoint)
        try await command("rerun-release", at: endpoint)
        let reconnected = try await client.ready()
        #expect(reconnected.connectionID != peer.connectionID)
        try await install(account, engine: engine, client: client, peer: reconnected, endpoint: endpoint)
        let beforeResume = try await trace(endpoint).count
        #expect(try await subscribe(scope, client: client, peer: reconnected).checkpoint == published.checkpoint)
        #expect(try await trace(endpoint).count == beforeResume)
        let confirm = BackendXPCRead.dashboard(.confirmRetry(reference, runID: 10, jobID: 1, command: lostCommand))
        #expect(try await client.send(.read(confirm, generation: generation), on: reconnected)
                == .read(.dashboard(.retryConfirmed(false)), generation: generation))
        #expect(try await trace(endpoint).filter { $0.method == "POST" && $0.target.hasSuffix("/rerun") }.count == 2)

        try await command("hold", at: endpoint)
        let superseded = Task { try await client.send(request, on: reconnected) }
        try await command("arrived", at: endpoint)
        let change = BackendXPCConfigurationChange(
            id: UUID(), dashboardScope: UUID(), notificationScope: UUID(),
            configuration: .init(AppSettings(dashboardPullRequestScope: .reviewRequested)),
            retiredNotificationScopes: []
        )
        guard case .configured(let checkpoint) = try await client.send(.configure(change, generation: generation), on: reconnected) else {
            Issue.record("Expected the dashboard configuration to replace its scope")
            return
        }
        try await command("release", at: endpoint)
        await #expect(throws: BackendXPCFailure.staleGeneration) { try await superseded.value }
        let current = try await subscribe(scope, client: client, peer: reconnected)
        #expect(current.checkpoint.generation == checkpoint.generation)
        #expect(current.checkpoint.revision == 0)
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await client.send(.read(read, generation: checkpoint.generation), on: reconnected)
        }

        try await command("hold", at: endpoint)
        let retiring = Task {
            try await client.send(.refresh(.authored, generation: checkpoint.generation), on: reconnected)
        }
        try await command("arrived", at: endpoint)
        #expect(try await client.send(.retireAccount(account), on: reconnected) == .acknowledged)
        try await command("release", at: endpoint)
        await #expect(throws: BackendXPCFailure.staleGeneration) { try await retiring.value }
        await #expect(throws: BackendXPCFailure.disconnected) {
            try await client.send(.subscribe(scope: scope, after: nil), on: reconnected)
        }

        await client.disconnect()
        let replacementPeer = try await client.ready()
        await #expect(throws: BackendXPCFailure.signedOut) {
            try await client.send(.subscribe(scope: scope, after: nil), on: replacementPeer)
        }
        let replacement = UUID()
        try await command("replacement-account", at: endpoint)
        try await install(replacement, engine: engine, client: client, peer: replacementPeer, endpoint: endpoint)
        let newGeneration = try await subscribe(scope, client: client, peer: replacementPeer).checkpoint.generation
        #expect(newGeneration.account == replacement)
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await client.send(.read(read, generation: newGeneration), on: replacementPeer)
        }
        #expect(try await client.send(.refresh(.authored, generation: newGeneration), on: replacementPeer) == .acknowledged)
        let newRows = try snapshot(await subscribe(scope, client: client, peer: replacementPeer)).rows
        #expect(newRows.map { $0.address.number } == [20])
        #expect(newRows.first?.reference?.generation == newGeneration)
        #expect(newRows.first?.reference?.head == String(repeating: "c", count: 40))

        let bulkGeneration = try await exerciseBulk(client: client, peer: replacementPeer, generation: newGeneration, endpoint: endpoint)
        guard engine == .rust else { return }
        try await command("primary-limit", at: endpoint)
        let configured = try await configureAuthored(client: client, peer: replacementPeer, generation: bulkGeneration)
        let limited = try await settledDashboard(.authored, after: 0, client: client, peer: replacementPeer)
        #expect(limited.generation == configured.generation)
        guard case .throttled(_, let throttle) = limited.snapshot else {
            Issue.record("Expected a typed GraphQL throttle on the configured Rust dashboard")
            return
        }
        #expect(throttle.bucket == .graphQL)
        #expect((throttle.retryAt ?? .distantPast) > Date())
        #expect(try await trace(endpoint).filter { $0.fixture == "primary-limit" }.count == 1)
    }

    @Test(.timeLimit(.minutes(1)))
    func configuredDashboardsRecoverOnNormalTicksAfterThrottleEligibility() async throws {
        try await exerciseThrottleCadence(typedThrottle: false) { try await $0.loadDashboard($1) }
        try await exerciseThrottleCadence(typedThrottle: true) { try await RustDashboardFixture.load($0, $1) }
    }

    private func exerciseThrottleCadence(
        typedThrottle: Bool,
        listing: @escaping @Sendable (GitHubClient, DashboardListingRequest) async throws -> DashboardListing
    ) async throws {
        let (fixture, bodies) = try DashboardParityFixture.load()
        let initial = try #require(fixture.scenarios.first { $0.id == "global-authored" }?.steps.first)
        let throttle = try #require(fixture.scenarios.first { $0.id == "primary-throttle" })
        let limited = try #require(throttle.steps.first { $0.id == "list" })
        let deferred = try #require(throttle.steps.first { $0.id == "deferred" })
        let recovered = try #require(fixture.scenarios.first { $0.id == "account-switch-in-flight" }?.steps.last)
        let deadline = Date(timeIntervalSince1970: TimeInterval(try #require(limited.replies.first?.quota.reset)))
        let time = FixtureClock(deadline.addingTimeInterval(-150))
        let sleeper = NotificationPollingSleeper()
        let transport = DashboardParityTransport(bodies: bodies)
        let incarnation = UUID()
        let baseURL = URL(string: "https://api.example.test")!
        let runtime = BackendXPCServiceRuntime(
            incarnation: incarnation, transport: transport, apiBaseURL: baseURL,
            graphQLURL: baseURL.appendingPathComponent("graphql"),
            now: { time.date }, dashboardListing: listing
        )
        let state = BackendXPCState(
            runtime: runtime, requiresSessionInstallation: true, incarnation: incarnation,
            sleep: { _, duration in try await sleeper.sleep(for: duration) }
        )
        let identifier = try #require(Bundle.main.bundleIdentifier)
        let team = try #require(Bundle.main.object(forInfoDictionaryKey: "XPCSigningTeamIdentifier") as? String)
        let requirement = "anchor apple generic and identifier \"\(identifier)\" and certificate leaf[subject.OU] = \"\(team)\""
        let listener = BackendXPCFixtureListener(state: state, requirement: requirement, installsSession: true)
        defer { listener.invalidate() }
        let client = BackendXPCClient { _, onLoss in
            BackendXPCMachConnection(
                connection: NSXPCConnection(listenerEndpoint: listener.endpoint), requirement: requirement,
                interface: NSXPCInterface(with: BackendXPCServiceWire.self), onLoss: onLoss
            )
        }
        let peer = try await client.ready()
        try await install(UUID(), engine: .swift, client: client, peer: peer, endpoint: nil)
        let original = try await subscribe(.dashboard(.authored), client: client, peer: peer)
        await transport.begin(initial)
        let configured = try await configureAuthored(client: client, peer: peer, generation: original.checkpoint.generation)
        let ready = try await settledDashboard(.authored, after: 0, client: client, peer: peer)
        #expect(ready.snapshot.rows.count == 2)
        #expect(ready.generation == configured.generation)
        #expect(await transport.finish().count == 1)

        var revision = ready.revision
        for (index, step) in [limited, deferred, recovered].enumerated() {
            await transport.begin(step)
            let sleepDeadline = ContinuousClock.now + .seconds(5)
            while await sleeper.intervals.count < index + 1 {
                try #require(ContinuousClock.now < sleepDeadline, "Expected the original timer to arm its next interval")
                try await Task.sleep(for: .milliseconds(5))
            }
            #expect(await sleeper.intervals == Array(repeating: .seconds(60), count: index + 1))
            time.advance(60)
            await sleeper.wake()
            let update = try await settledDashboard(.authored, after: revision, client: client, peer: peer)
            #expect(update.generation == configured.generation)
            #expect(await transport.finish().count == (index == 1 ? 0 : 1))
            if index < 2 {
                let expected: BackendXPCDashboardSnapshot = typedThrottle
                    ? .throttled(lastGood: ready.snapshot.rows, throttle: .init(bucket: .graphQL, retryAt: deadline))
                    : .stale(lastGood: ready.snapshot.rows, reason: .unavailable)
                #expect(update.snapshot == expected)
            } else {
                guard case .ready(let rows) = update.snapshot else { throw BackendXPCFailure.invalidMessage }
                #expect(rows.map { $0.address.number } == [20])
                #expect(rows.first?.reference?.generation == configured.generation)
            }
            revision = update.revision
        }
        await client.shutdown()
    }

    private func configureAuthored(
        client: BackendXPCClient, peer: BackendXPCPeer, generation: BackendXPCGeneration
    ) async throws -> BackendXPCCursor {
        let change = BackendXPCConfigurationChange(
            id: UUID(), dashboardScope: UUID(), notificationScope: UUID(),
            configuration: .init(AppSettings(dashboardPullRequestScope: .mine, pollingIntervalSeconds: 60)),
            retiredNotificationScopes: []
        )
        guard case .configured(let checkpoint) = try await client.send(.configure(change, generation: generation), on: peer) else {
            throw BackendXPCFailure.invalidMessage
        }
        return checkpoint
    }

    private func settledDashboard(
        _ category: BackendXPCDashboardCategory, after revision: UInt64, client: BackendXPCClient, peer: BackendXPCPeer
    ) async throws -> (snapshot: BackendXPCDashboardSnapshot, revision: UInt64, generation: BackendXPCGeneration) {
        let deadline = ContinuousClock.now + .seconds(5)
        while ContinuousClock.now < deadline {
            let update = try await subscribe(.dashboard(category), client: client, peer: peer)
            if update.checkpoint.revision > revision {
                let dashboard = try snapshot(update)
                switch dashboard {
                case .loading: break
                default:
                    return (dashboard, update.checkpoint.revision, update.checkpoint.generation)
                }
            }
            try await Task.sleep(for: .milliseconds(5))
        }
        Issue.record("The dashboard did not finish its next scheduled read")
        throw URLError(.timedOut)
    }

    private final class FixtureClock: Sendable {
        private let value: Mutex<Date>

        init(_ start: Date) { value = Mutex(start) }

        var date: Date { value.withLock { $0 } }

        func advance(_ seconds: TimeInterval) {
            value.withLock { $0 = $0.addingTimeInterval(seconds) }
        }
    }

    private func exerciseBulk(
        client: BackendXPCClient, peer: BackendXPCPeer, generation: BackendXPCGeneration, endpoint: URL
    ) async throws -> BackendXPCGeneration {
        let scope = BackendXPCScope.dashboard(.observed)
        let before = try await trace(endpoint).count
        let change = BackendXPCConfigurationChange(
            id: UUID(), dashboardScope: UUID(), notificationScope: UUID(),
            configuration: .init(AppSettings(
                observedRepositories: [.init(owner: "fixture", name: "project")],
                dashboardPullRequestScope: .all, graphQLSearchResultLimit: 50
            )),
            retiredNotificationScopes: []
        )
        guard case .configured(let checkpoint) = try await client.send(.configure(change, generation: generation), on: peer) else {
            throw BackendXPCFailure.invalidMessage
        }
        let bulk = try await settledDashboard(.observed, after: 0, client: client, peer: peer)
        #expect(bulk.snapshot.rows.count == 100)
        #expect(try await client.send(.refresh(.observed, generation: checkpoint.generation), on: peer) == .acknowledged)
        #expect(try snapshot(await subscribe(scope, client: client, peer: peer)).rows.count == 100)
        let calls = try await Array(trace(endpoint).dropFirst(before))
        #expect(calls.map(\.fixture) == ["bulk-first", "bulk-last", "bulk-first", "bulk-last"])
        #expect(calls.prefix(2).map(\.bytes).reduce(0, +) == 49_863)
        #expect(calls.suffix(2).map(\.bytes).reduce(0, +) == 49_863)
        #expect(calls.allSatisfy { $0.query?.contains("first: 50, after: $cursor") == true })
        return checkpoint.generation
    }

    private func install(
        _ account: UUID, engine: BackendXPCDashboardEngine, client: BackendXPCClient, peer: BackendXPCPeer, endpoint: URL?
    ) async throws {
        let channel = try #require(try await client.channel(for: peer) as? BackendXPCMachConnection)
        let control = XPCVerifiedSessionConnection(
            id: peer.connectionID, verifiedConnection: channel.physicalConnection, isCurrent: { channel.isCurrent }
        )
        var fixture = XPCSessionMaterial(accessToken: "fixture-token", tokenType: "Bearer", expiresAt: nil)
        fixture.fixtureEndpoint = endpoint
        fixture.dashboardEngine = engine
        let offer = try await control.prepare()
        try await control.install(fixture.seal(for: offer, generation: account))
    }

    private func snapshot(_ subscription: BackendXPCSubscription) throws -> BackendXPCDashboardSnapshot {
        guard case .snapshot(let event) = subscription.delivery,
              case .snapshot(.dashboard(let dashboard)) = event.update else {
            throw BackendXPCFailure.invalidMessage
        }
        return dashboard
    }

    private struct Call: Decodable {
        let method: String
        let target: String
        let bytes: Int
        let fixture: String?
        let query: String?
    }

    private func trace(_ endpoint: URL) async throws -> [Call] {
        let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: "trace"))
        try #require((response as? HTTPURLResponse)?.statusCode == 200)
        return try JSONDecoder().decode([Call].self, from: data)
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
