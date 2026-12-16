#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import GHOrchestratorCore
import struct GHOrchestratorCore.GitHubSession
import Testing
@testable import GHOrchestrator

/// Uses the scheduler-only signed helper and the dedicated replay HTTP fixture.
@MainActor
struct BundledRustSchedulerReplayFixtureTests {
    private static let capabilities: Set<BackendXPCCapability> = [.rustSchedulerFixture, .scopedState, .lifecycle, .dashboard]
    private static let roster = ObservedRepository(owner: "Example", name: "Project")

    @Test(.timeLimit(.minutes(1)))
    func replaysRetainedListingsAndIndependentNotificationCheckpoints() async throws {
        let endpoint = try #require(
            ProcessInfo.processInfo.environment["GH_RUST_SCHEDULER_REPLAY_URL"].flatMap(URL.init(string:))
        )
        let identity = try #require(XPCPeerIdentity())
        // Keep a verified channel without installing credentials on it. A quiet
        // physical reconnect must return to the same helper and account.
        let anchor = try await Connection.connect(identity, requiring: Self.capabilities, requesting: [])
        do {
            for (index, scenario) in Scenario.allCases.enumerated() {
                let fixture = Fixture(identity: identity, endpoint: endpoint, offset: UInt64(index) * 1_000_000)
                do {
                    try await fixture.control("reset/\(scenario.rawValue)")
                    switch scenario {
                    case .authored, .observed: try await dashboardReconnect(scenario, fixture)
                    case .overflow: try await notificationOverflow(fixture)
                    case .epoch: try await notificationEpoch(fixture)
                    case .isolation: try await notificationIsolation(fixture)
                    case .restart: try await notificationRestart(fixture)
                    case .signals: try await allNotificationSignals(fixture)
                    }
                    try await fixture.control("finish")
                } catch {
                    print("RUST_SCHEDULER_REPLAY_FAILURE \(scenario.rawValue): \(error)")
                    await fixture.close()
                    throw error
                }
                await fixture.close()
                print("RUST_SCHEDULER_REPLAY_MATCHED \(scenario.rawValue)")
            }
        } catch {
            await anchor.client.shutdown()
            throw error
        }
        await anchor.client.shutdown()
    }

    private func dashboardReconnect(_ scenario: Scenario, _ fixture: Fixture) async throws {
        let first = try await fixture.install()
        let openingAudit = try await first.clock(at: fixture.offset)
        let authored = scenario == .authored
        let repositories = authored ? [] : [
            ObservedRepository(owner: "fixture", name: "project"),
            ObservedRepository(owner: "fixture", name: "another"),
        ]
        let settings = AppSettings(
            observedRepositories: repositories, dashboardPullRequestScope: authored ? .mine : .all,
            pollingIntervalSeconds: 60, graphQLSearchResultLimit: authored ? 2 : 3
        )
        let change = try change(BackendXPCSettingsChanges(), settings)
        let scope = BackendXPCScope.dashboard(authored ? .authored : .observed)
        try await first.configure(change)
        let settled = try await fixture.settle(first, phase: 0, requests: authored ? 1 : 2)
        let initial = try await first.subscribe(scope)
        let snapshot = try snapshot(initial.delivery, at: initial.checkpoint)
        guard case .dashboard(let listing) = snapshot else { throw BackendXPCFailure.invalidMessage }
        #expect(listing.rows.map(\.address.number) == (authored ? [1, 1] : [2, 1, 10]))
        #expect(listing.rows.compactMap(\.reference).allSatisfy {
            $0.generation == initial.checkpoint.generation && $0.scope == scope
        })
        try #require(listing.rows.contains { $0.reference != nil })
        #expect(settled.attempts - openingAudit.attempts == (authored ? 1 : 2))

        try await fixture.phase(1)
        await first.connection.client.disconnect()
        let replacement = try await fixture.install(account: first.account)
        #expect(replacement.peer.incarnation == first.peer.incarnation)
        #expect(replacement.peer.connectionID != first.peer.connectionID)
        #expect(replacement.helperPID == first.helperPID)
        try await replacement.configure(change)
        let rejoined = try await replacement.subscribe(scope, after: initial.checkpoint)
        #expect(rejoined.checkpoint == initial.checkpoint)
        #expect(rejoined.delivery == .events([]))
        #expect(try await replacement.next(rejoined.id, after: nil) == initial.delivery)
        #expect(try await replacement.clock().attempts == settled.attempts)
        #expect(try await fixture.trace()[1].isEmpty)
    }

    private func notificationOverflow(_ fixture: Fixture) async throws {
        let account = try await fixture.install()
        let settings = settings([.approval])
        _ = try await account.clock(at: fixture.offset)
        try await account.configure(change(BackendXPCSettingsChanges(), settings))
        _ = try await fixture.settle(account, phase: 0, requests: 2)
        let slow = try await account.subscribe(.notifications)
        let edge = try await account.subscribe(.notifications)
        #expect(slow.checkpoint.revision == 0)
        #expect(edge.checkpoint == slow.checkpoint)
        try await fixture.phase(1)
        _ = try await account.clock(at: fixture.offset + 60_000)
        _ = try await fixture.settle(account, phase: 1, requests: 2)
        let edgeBatch = try notifications(try await account.next(edge.id, after: edge.checkpoint))
        try #require(edgeBatch.count == 1)
        let retainedCursor = try #require(edgeBatch.first?.cursor)
        #expect(retainedCursor.revision == 1)

        try await fixture.phase(2)
        _ = try await account.clock(at: fixture.offset + 120_000)
        let full = try await fixture.settle(account, phase: 2, requests: 2)
        try await fixture.phase(3)
        let current = try await account.subscribe(.notifications)
        #expect(current.checkpoint.revision == 65)
        #expect(try snapshot(current.delivery, at: current.checkpoint) == .notifications)
        #expect(try snapshot(
            try await account.next(slow.id, after: slow.checkpoint), at: current.checkpoint
        ) == .notifications)
        let suffix = try notifications(try await account.next(edge.id, after: retainedCursor))
        #expect(suffix.map(\.cursor.revision) == [2, 3, 4])
        #expect(try await account.clock().attempts == full.attempts)
    }

    private func allNotificationSignals(_ fixture: Fixture) async throws {
        let account = try await fixture.install()
        var configuration = settings(Set(RepositoryNotificationTrigger.allCases))
        configuration.repositoryNotificationSettings = [.init(
            repository: Self.roster, enabled: true, workflowNameFilters: [" Build "],
            workflowJobNameFiltersByWorkflowName: ["Build": ["Te\u{301}sts"]]
        )]
        let initialAudit = try await account.clock(at: fixture.offset)
        try await account.configure(change(BackendXPCSettingsChanges(), configuration))
        _ = try await fixture.settle(account, phase: 0, requests: 4)
        let subscriber = try await account.subscribe(.notifications)
        #expect(subscriber.checkpoint.revision == 0)
        #expect(try snapshot(subscriber.delivery, at: subscriber.checkpoint) == .notifications)

        try await fixture.phase(1)
        _ = try await account.clock(at: fixture.offset + 60_000)
        let audit = try await fixture.settle(account, phase: 1, requests: 4)
        let first = try notifications(try await account.next(subscriber.id, after: subscriber.checkpoint))
        let next = try #require(first.last?.cursor)
        let second = try notifications(try await account.next(subscriber.id, after: next))
        #expect((first + second).map(\.cursor.revision) == [1, 2, 3, 4, 5, 6])
        let events = try (first + second).map { occurrence in
            guard case .notification(let value) = occurrence.update else { throw BackendXPCFailure.invalidMessage }
            return try #require(value.event)
        }
        #expect(events.map(\.trigger) == [
            .approval, .newUnresolvedReviewComment, .workflowRunCompleted, .workflowJobCompleted,
            .changesRequested, .pullRequestCreated,
        ])
        #expect(events.map(\.pullRequestNumber) == [1, 1, 1, 1, 2, 3])
        let comment = try #require(events.first { $0.trigger == .newUnresolvedReviewComment })
        #expect(comment.commentAuthorLogin == "reviewer")
        #expect(comment.commentBodyText == "Check the guard")
        #expect(comment.commentFilePath == "Sources/Fixture.swift")
        #expect(comment.targetURL.fragment == "discussion_r11")
        let workflow = try #require(events.first { $0.trigger == .workflowRunCompleted })
        #expect(workflow.workflowRunID == 10 && workflow.workflowRunAttempt == 2)
        #expect(workflow.workflowName == "Build" && workflow.workflowConclusion == "success")
        let job = try #require(events.first { $0.trigger == .workflowJobCompleted })
        #expect(job.workflowJobID == 55 && job.workflowJobName == "Tésts")
        #expect(job.workflowJobConclusion == "success" && job.workflowRunAttempt == 2)
        #expect(audit.attempts - initialAudit.attempts == 8 && audit.swiftEntries == 0)
    }

    private func notificationEpoch(_ fixture: Fixture) async throws {
        let account = try await fixture.install()
        let changes = BackendXPCSettingsChanges()
        let review = settings([.approval])
        let combined = settings([.approval, .changesRequested])
        let withoutApproval = settings([.changesRequested])
        _ = try await account.clock(at: fixture.offset)
        try await apply(changes, review, account: account)
        _ = try await fixture.settle(account, phase: 0, requests: 2)
        let subscriber = try await account.subscribe(.notifications)
        try await fixture.phase(1)
        _ = try await account.clock(at: fixture.offset + 60_000)
        _ = try await fixture.settle(account, phase: 1, requests: 2)
        let previous = try onlyNotification(try await account.next(subscriber.id, after: subscriber.checkpoint), number: 1)

        try await fixture.phase(2)
        changes.record(from: review, to: combined)
        try await apply(changes, combined, account: account)
        _ = try await fixture.settle(account, phase: 2, requests: 1)
        let delivery = try await account.next(subscriber.id, after: previous.cursor)
        guard case .snapshot(let reset) = delivery else { throw BackendXPCFailure.invalidMessage }
        #expect(reset.update == .snapshot(.notifications) && reset.cursor.revision == 0)
        #expect(reset.cursor.generation.account == previous.cursor.generation.account)
        #expect(reset.cursor.generation.epoch > previous.cursor.generation.epoch)
        let current = try onlyNotification(try await account.next(subscriber.id, after: reset.cursor), number: 2)
        #expect(current.cursor.revision == 1 && current.cursor.generation == reset.cursor.generation)

        try await fixture.phase(3)
        changes.record(from: combined, to: withoutApproval)
        changes.record(from: withoutApproval, to: combined)
        let restored = try change(changes, combined)
        #expect(restored.retiredNotificationScopes.contains {
            $0.repositoryID == Self.roster.normalizedLookupKey && $0.trigger == .approval
        })
        try await account.configure(restored)
        changes.acknowledge(restored.id)
        _ = try await fixture.settle(account, phase: 3, requests: 1)
        let quiet = try await account.subscribe(.notifications)
        #expect(quiet.checkpoint.generation.epoch > current.cursor.generation.epoch)
        #expect(quiet.checkpoint.revision == 0)
        #expect(try await account.next(subscriber.id, after: current.cursor) == quiet.delivery)

        try await fixture.phase(4)
        _ = try await account.clock(at: fixture.offset + 120_000)
        let settled = try await fixture.settle(account, phase: 4, requests: 2)
        try await fixture.phase(5)
        _ = try onlyNotification(try await account.next(subscriber.id, after: quiet.checkpoint), number: 4)
        #expect(try await account.clock().attempts == settled.attempts)
    }

    private func notificationIsolation(_ fixture: Fixture) async throws {
        let first = try await fixture.install()
        let configuration = try change(BackendXPCSettingsChanges(), settings([.approval]))
        _ = try await first.clock(at: fixture.offset)
        try await first.configure(configuration)
        _ = try await fixture.settle(first, phase: 0, requests: 2)
        let previous = try await first.subscribe(.notifications)
        try await fixture.phase(1)
        _ = try await first.clock(at: fixture.offset + 60_000)
        let beforeReplacement = try await fixture.settle(first, phase: 1, requests: 2)
        let original = try onlyNotification(try await first.next(previous.id, after: previous.checkpoint), number: 1)

        try await fixture.phase(2)
        // Leave the outgoing verified channel open so it can attempt its old
        // subscription after the replacement has installed the same account.
        let replacement = try await fixture.install(account: first.account)
        #expect(replacement.peer.incarnation == first.peer.incarnation)
        #expect(replacement.peer.connectionID != first.peer.connectionID)
        try await replacement.configure(configuration)
        await #expect(throws: BackendXPCFailure.disconnected) {
            try await first.next(previous.id, after: previous.checkpoint)
        }
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await replacement.next(previous.id, after: previous.checkpoint)
        }
        let rejoined = try await replacement.subscribe(.notifications, after: previous.checkpoint)
        #expect(rejoined.checkpoint == original.cursor)
        #expect(rejoined.delivery == .events([original]))
        #expect(try await replacement.clock().attempts == beforeReplacement.attempts)

        try await fixture.phase(3)
        let other = try await fixture.install()
        #expect(other.account != first.account && other.peer.incarnation == first.peer.incarnation)
        try await other.configure(configuration)
        _ = try await fixture.settle(other, phase: 3, requests: 2)
        let quiet = try await other.subscribe(.notifications, after: previous.checkpoint)
        #expect(quiet.checkpoint.generation.account == other.account && quiet.checkpoint.revision == 0)
        #expect(try snapshot(quiet.delivery, at: quiet.checkpoint) == .notifications)

        try await fixture.phase(4)
        _ = try await other.clock(at: fixture.offset + 120_000)
        let settled = try await fixture.settle(other, phase: 4, requests: 2)
        try await fixture.phase(5)
        let replacementEvent = try onlyNotification(try await other.next(quiet.id, after: quiet.checkpoint), number: 2)
        let latest = replacementEvent.cursor
        #expect(try snapshot(try await other.next(quiet.id, after: previous.checkpoint), at: latest) == .notifications)
        let foreignIncarnation = BackendXPCCursor(
            incarnation: UUID(), generation: quiet.checkpoint.generation, scope: .notifications, revision: 0
        )
        #expect(try snapshot(try await other.next(quiet.id, after: foreignIncarnation), at: latest) == .notifications)
        #expect(try await other.clock().attempts == settled.attempts)
    }

    private func notificationRestart(_ fixture: Fixture) async throws {
        let saved = GitHubSession(
            accessToken: XPCSessionMaterial.rustFixtureToken, tokenType: "Bearer", username: "scheduler-restart-fixture"
        )
        let store = AppGitHubFixtureCredentialStore(session: saved)
        let broker = try XPCSessionBroker(
            credentials: AppGitHubCredentials(store: store), dashboardFixtureEndpoint: fixture.endpoint
        )
        let identity = fixture.identity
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
        let client = BackendXPCClient(capabilities: [], requiredCapabilities: Self.capabilities, factory: factory)
        let app = XPCBackendConnection(broker: broker, dashboardFixtureClient: client, makeChannel: factory)
        let result: Result<Void, any Error>
        do {
            try await exerciseRestart(fixture, app: app, client: client)
            #expect(try store.loadSession()?.username == saved.username)
            result = .success(())
        } catch {
            result = .failure(error)
        }
        await app.disconnect()
        await broker.shutdown()
        await client.shutdown()
        try result.get()
    }

    private func exerciseRestart(_ fixture: Fixture, app: XPCBackendConnection, client: BackendXPCClient) async throws {
        let opening = try await app.oauthFixtureStatus()
        let first = try await installedLease(client, status: opening.status, channel: opening.channel)
        _ = try await first.clock(at: fixture.offset)
        let changes = BackendXPCSettingsChanges()
        let configuration = try change(changes, settings([.approval]))
        try await app.configure(configuration)
        changes.acknowledge(configuration.id)
        _ = try await fixture.settle(first, phase: 0, requests: 2)
        let oldSubscriber = try await first.subscribe(.notifications)
        #expect(oldSubscriber.checkpoint.revision == 0)
        let originalListing = try await first.subscribe(.dashboard(.reviewRequested))
        _ = try snapshot(originalListing.delivery, at: originalListing.checkpoint)

        try await fixture.phase(1)
        _ = try await first.clock(at: fixture.offset + 60_000)
        _ = try await fixture.settle(first, phase: 1, requests: 2)
        _ = try onlyNotification(try await first.next(oldSubscriber.id, after: oldSubscriber.checkpoint), number: 1)

        let sink = SchedulerFixtureNotificationDelivery()
        let driver = BackendXPCNotificationDriver(
            connection: app, settingsChanges: changes, authenticationState: .authenticated(username: "fixture")
        ) { events, isCurrent in
            await sink.deliver(events, while: isCurrent)
        }
        defer {
            sink.releaseAuthorization()
            driver.setAuthenticationState(.signedOut)
        }

        // The real app subscriber has taken its baseline from the old helper
        // and is waiting with a live checkpoint when the process loses its history.
        try await eventually { try await first.clock().notificationWaiting }
        #expect(sink.posted.isEmpty && sink.authorizationReturns == 0)
        try await fixture.phase(2)
        let retiredPID = first.helperPID
        try #require(opening.channel.isCurrent && opening.channel.physicalConnection.processIdentifier == retiredPID)
        try BundledRustBackendFixtureTests.stopFixtureHelper(retiredPID)
        try await eventually { !opening.channel.isCurrent }

        // The same app connection uses its saved synthetic credentials to
        // provision the replacement and reapply the desired configuration.
        _ = try await app.requestContext()
        let restored = try await app.oauthFixtureStatus()
        let fresh = try await installedLease(client, status: restored.status, channel: restored.channel)
        try #require(fresh.peer.incarnation != first.peer.incarnation && fresh.helperPID != retiredPID)
        #expect(restored.receipt.accountGeneration == opening.receipt.accountGeneration)
        #expect(fresh.account == first.account)
        let seeded = try await fixture.settle(fresh, phase: 2, requests: 2)
        #expect(seeded.attempts == 2)

        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await fresh.next(oldSubscriber.id, after: oldSubscriber.checkpoint)
        }
        let quiet = try await fresh.subscribe(.notifications, after: oldSubscriber.checkpoint)
        #expect(quiet.checkpoint.incarnation == fresh.peer.incarnation && quiet.checkpoint.revision == 0)
        #expect(try snapshot(quiet.delivery, at: quiet.checkpoint) == .notifications)
        let reloaded = try await fresh.subscribe(.dashboard(.reviewRequested), after: originalListing.checkpoint)
        #expect(reloaded.checkpoint.incarnation == fresh.peer.incarnation)
        guard case .dashboard(let listing) = try snapshot(reloaded.delivery, at: reloaded.checkpoint) else {
            throw BackendXPCFailure.invalidMessage
        }
        #expect(listing.rows.count == 8)
        try await eventually { try await fresh.clock().notificationWaiting }
        #expect(sink.posted.isEmpty && sink.authorizationReturns == 0)

        // A current event verifies that the app subscriber and fake delivery
        // survived the restart. The two approvals in the new seed stay quiet.
        try await fixture.phase(3)
        _ = try await fresh.clock(at: 60_000)
        let current = try await fixture.settle(fresh, phase: 3, requests: 2)
        try await eventually { sink.posted.count >= 1 }
        try await fixture.phase(4)
        #expect(sink.posted.map(\.pullRequestNumber) == [3])
        #expect(try await fresh.clock().attempts == current.attempts)
    }

    private func installedLease(
        _ client: BackendXPCClient, status: BackendXPCSubscription, channel: BackendXPCMachConnection
    ) async throws -> Lease {
        let peer = try await client.ready()
        let actualChannel = try await client.channel(for: peer) as? BackendXPCMachConnection
        try #require(actualChannel === channel && channel.isCurrent && peer.incarnation == status.checkpoint.incarnation)
        try #require(peer.capabilities == Self.capabilities)
        let connection = Connection(client: client, peer: peer, channel: channel)
        return Lease(connection: connection, account: status.checkpoint.generation.account)
    }

    private func eventually(_ condition: () async throws -> Bool) async throws {
        let deadline = ContinuousClock.now.advanced(by: .seconds(5))
        while try await !condition() {
            guard ContinuousClock.now < deadline else { throw BackendXPCFailure.unavailable }
            try await Task.sleep(for: .milliseconds(10))
        }
    }

    private func snapshot(_ delivery: BackendXPCDelivery, at checkpoint: BackendXPCCursor) throws -> BackendXPCSnapshot {
        guard case .snapshot(let event) = delivery, event.cursor == checkpoint,
              case .snapshot(let snapshot) = event.update else { throw BackendXPCFailure.invalidMessage }
        return snapshot
    }

    private func notifications(_ delivery: BackendXPCDelivery) throws -> [BackendXPCEvent] {
        guard case .events(let events) = delivery, events.allSatisfy({ event in
            if case .notification = event.update { return true }
            return false
        }) else { throw BackendXPCFailure.invalidMessage }
        return events
    }

    private func onlyNotification(_ delivery: BackendXPCDelivery, number: Int) throws -> BackendXPCEvent {
        let batch = try notifications(delivery)
        guard batch.count == 1, let event = batch.first,
              case .notification(let value) = event.update,
              value.kind == .approved, value.address.number == number else { throw BackendXPCFailure.invalidMessage }
        return event
    }

    private func settings(_ triggers: Set<RepositoryNotificationTrigger>) -> AppSettings {
        .init(
            observedRepositories: [Self.roster], dashboardPullRequestScope: .reviewRequested,
            pollingIntervalSeconds: 60, graphQLSearchResultLimit: 8,
            repositoryNotificationSettings: [.init(repository: Self.roster, enabled: true, enabledTriggers: triggers)]
        )
    }

    private func change(_ changes: BackendXPCSettingsChanges, _ settings: AppSettings) throws -> BackendXPCConfigurationChange {
        try #require(changes.next(.init(settings), force: true))
    }

    private func apply(_ changes: BackendXPCSettingsChanges, _ settings: AppSettings, account: Lease) async throws {
        let configuration = try change(changes, settings)
        try await account.configure(configuration)
        changes.acknowledge(configuration.id)
    }

    private enum Scenario: String, CaseIterable { case authored, observed, overflow, epoch, isolation, restart, signals }
    private typealias Connection = BundledRustViewerFilesFixtureTests.Connection

    @MainActor
    private struct Lease {
        let connection: Connection
        let account: UUID

        var peer: BackendXPCPeer { connection.peer }
        var helperPID: pid_t { connection.channel.physicalConnection.processIdentifier }

        func configure(_ change: BackendXPCConfigurationChange) async throws {
            let status = try await subscribe(.status)
            _ = try await connection.client.send(.unsubscribe(status.id), on: peer)
            guard status.checkpoint.generation.account == account,
                  case .configured = try await connection.client.send(
                    .configure(change, generation: status.checkpoint.generation), on: peer
                  ) else { throw BackendXPCFailure.invalidMessage }
        }

        func clock(at milliseconds: UInt64? = nil) async throws -> BackendXPCRustSchedulerAudit {
            guard case .rustSchedulerAudit(let audit) = try await connection.client.send(
                .rustSchedulerClock(account: account, milliseconds: milliseconds), on: peer
            ) else { throw BackendXPCFailure.invalidMessage }
            #expect(audit.swiftEntries == 0 && audit.swiftTimers == 0)
            return audit
        }

        func subscribe(_ scope: BackendXPCScope, after: BackendXPCCursor? = nil) async throws -> BackendXPCSubscription {
            guard case .subscribed(let value) = try await connection.client.send(.subscribe(scope: scope, after: after), on: peer)
            else { throw BackendXPCFailure.invalidMessage }
            return value
        }

        func next(_ id: UUID, after: BackendXPCCursor?) async throws -> BackendXPCDelivery {
            guard case .delivery(let value) = try await connection.client.send(
                .next(subscription: id, after: after, wait: false), on: peer
            ) else { throw BackendXPCFailure.invalidMessage }
            return value
        }
    }

    @MainActor
    private final class Fixture {
        let identity: XPCPeerIdentity
        let endpoint: URL
        let offset: UInt64
        private var connections: [Connection] = []
        private var active: Lease?

        init(identity: XPCPeerIdentity, endpoint: URL, offset: UInt64) {
            self.identity = identity
            self.endpoint = endpoint
            self.offset = offset
        }

        func install(account: UUID = UUID()) async throws -> Lease {
            let connection = try await Connection.connect(
                identity, requiring: BundledRustSchedulerReplayFixtureTests.capabilities, requesting: []
            )
            connections.append(connection)
            let lease = Lease(connection: connection, account: account)
            try #require(lease.helperPID > 0 && lease.helperPID != ProcessInfo.processInfo.processIdentifier)
            try await connection.install(account, endpoint: endpoint)
            active = lease
            return lease
        }

        func close() async {
            if let active {
                _ = try? await active.connection.client.send(.retireAccount(active.account), on: active.peer)
            }
            for connection in connections { await connection.client.shutdown() }
        }

        func settle(_ lease: Lease, phase: Int, requests: Int) async throws -> BackendXPCRustSchedulerAudit {
            let deadline = ContinuousClock.now.advanced(by: .seconds(5))
            repeat {
                let audit = try await lease.clock()
                let calls = try await trace()[phase]
                if audit.pendingHTTP == 0 && calls.count >= requests {
                    try #require(calls.count == requests && calls.allSatisfy { $0.status == 200 })
                    return audit
                }
                try await Task.sleep(for: .milliseconds(10))
            } while ContinuousClock.now < deadline
            throw BackendXPCFailure.unavailable
        }

        func phase(_ index: Int) async throws { try await control("phase/\(index)") }

        func control(_ path: String) async throws {
            let (body, response) = try await URLSession.shared.data(from: endpoint.appending(path: "replay/\(path)"))
            try #require((response as? HTTPURLResponse)?.statusCode == 204, "\(path) \(String(decoding: body, as: UTF8.self))")
        }

        struct Call: Decodable { let status: Int }

        func trace() async throws -> [[Call]] {
            let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: "replay/trace"))
            try #require((response as? HTTPURLResponse)?.statusCode == 200)
            return try JSONDecoder().decode([[Call]].self, from: data)
        }
    }
}
#endif
