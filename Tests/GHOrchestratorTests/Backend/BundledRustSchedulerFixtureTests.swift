#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import GHOrchestratorCore
import Testing
@testable import GHOrchestrator

@MainActor
struct BundledRustSchedulerFixtureTests {
    private static let required: Set<BackendXPCCapability> = [.rustSchedulerFixture, .scopedState, .lifecycle, .dashboard]
    private static let category = BackendXPCDashboardCategory.reviewRequested

    @Test(.timeLimit(.minutes(1)))
    func sameSyntheticScriptMatchesSwiftSchedulingAcrossSignedPeers() async throws {
        let endpoint = try #require(ProcessInfo.processInfo.environment["GH_RUST_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:)))
        try await checkExclusiveCapability()
        for (index, scenario) in Scenario.allCases.enumerated() {
            for arm in [Arm.swift, .rust] {
                try await control("reset/\(arm.rawValue)/\(scenario.rawValue)", endpoint)
                let lane = try Lane(arm: arm, endpoint: endpoint, offset: UInt64(index) * 1_000_000)
                do {
                    try await exercise(scenario, lane: lane, endpoint: endpoint)
                } catch {
                    print("RUST_SCHEDULER_FAILURE \(scenario.rawValue)/\(arm.rawValue): \(error)")
                    try? await control("stop", endpoint)
                    await lane.close()
                    throw error
                }
                try await control("stop", endpoint)
                await lane.close()
            }
            try await control("compare/\(scenario.rawValue)", endpoint)
            print("RUST_SCHEDULER_MATCHED \(scenario.rawValue)")
        }
    }

    private func checkExclusiveCapability() async throws {
        let identity = try #require(XPCPeerIdentity())
        let client = BackendXPCClient(requiredCapabilities: [.rustSchedulerFixture, .rustDashboardFixture]) { _, onLoss in
            BackendXPCMachConnection(
                connection: NSXPCConnection(serviceName: identity.identifier), requirement: identity.requirement,
                interface: NSXPCInterface(with: BackendXPCServiceWire.self), onLoss: onLoss
            )
        }
        await #expect(throws: BackendXPCFailure.unavailable) { try await client.ready() }
        await client.shutdown()
    }

    private func exercise(_ scenario: Scenario, lane: Lane, endpoint: URL) async throws {
        let settings = self.settings(.approval)
        let changes = BackendXPCSettingsChanges()
        let change = try #require(changes.next(.init(settings), force: true))
        let status = try await lane.connection.status()
        let account = status.checkpoint.generation.account
        let first = try await lane.client.ready()
        let initialAudit = try await lane.begin(peer: first, account: account)
        if scenario == .steady, lane.arm == .rust {
            try await checkInvalidPageSizes(change, status: status.checkpoint.generation, lane: lane, peer: first)
            #expect(try await trace(endpoint)[0].isEmpty)
        }
        try await lane.connection.configure(change)
        changes.acknowledge(change.id)
        let dashboard = await lane.connection.makeSubscription(for: .dashboard(Self.category))
        let ready = try await settledDashboard(dashboard)
        try #require(ready.rows.count == 8)
        try await settle(lane, endpoint: endpoint, phase: 0, requests: 2)
        if let clock = lane.clock {
            try await eventually {
                await clock.bothDeadlinesAre(.seconds(60))
            }
        }
        switch scenario {
        case .steady:
            try await phase(1, endpoint)
            let equivalent = try #require(changes.next(.init(settings), force: true))
            try await lane.connection.configure(equivalent)
            try await phase(2, endpoint)
            await lane.connection.disconnect()
            let status = try await lane.connection.status()
            let replacement = try await lane.client.ready()
            #expect(status.checkpoint.generation.account == account)
            #expect(replacement.incarnation == first.incarnation && replacement.connectionID != first.connectionID)
            #expect(try await dashboard.synchronize() == .kept)
            #expect(await dashboard.snapshot == .dashboard(ready))
            try await phase(3, endpoint)
            try await lane.advance(to: 59_999)
            try await phase(4, endpoint)
            try await lane.advance(to: 60_000)
            try await settle(lane, endpoint: endpoint, phase: 4, requests: 2)
            if let clock = lane.clock {
                try await eventually {
                    await clock.bothDeadlinesAre(.seconds(120))
                }
            }
            try await phase(5, endpoint)
            try await lane.advance(to: 60_000)
            try await phase(6, endpoint)
            try await lane.advance(to: 360_000)
            try await settle(lane, endpoint: endpoint, phase: 6, requests: 2)
        case .interruption:
            try await phase(1, endpoint)
            let old = Task { try await lane.connection.refreshDashboard(Self.category, afterMutation: false) }
            try await arrived("arrived", endpoint: endpoint, phase: 1)
            _ = try await dashboard.synchronize()
            #expect(await dashboard.snapshot == .dashboard(.loading(lastGood: ready.rows)))
            try await phase(2, endpoint)
            await lane.connection.disconnect()
            _ = try await lane.connection.status()
            let replacement = try await lane.client.ready()
            #expect(replacement.incarnation == first.incarnation && replacement.connectionID != first.connectionID)
            try await phase(3, endpoint)
            // Neither the physical replacement nor the old task's cancellation reissues the listing.
            _ = await old.result
            try await eventually { try await lane.idle() }
            #expect(try await trace(endpoint)[3].isEmpty)
            try await phase(4, endpoint)
            try await lane.connection.configure(change)
            try await arrived("recovered-arrived", endpoint: endpoint, phase: 4)
            let current = await lane.connection.makeSubscription(for: .dashboard(Self.category))
            _ = try await current.synchronize()
            #expect(await current.snapshot == .dashboard(.loading(lastGood: ready.rows)))
            try await phase(5, endpoint)
            try await control("release", endpoint)
            try await lane.connection.refreshDashboard(Self.category, afterMutation: false)
            try await control("recovered-release", endpoint)
            let recovered = try await settledDashboard(current)
            #expect(recovered.rows.first?.title == "Recovered scheduler listing")
            await current.close()
        case .postMutation:
            try await phase(1, endpoint)
            let old = Task { try await lane.connection.refreshDashboard(Self.category, afterMutation: false) }
            try await arrived("arrived", endpoint: endpoint, phase: 1)
            _ = try await dashboard.synchronize()
            #expect(await dashboard.snapshot == .dashboard(.loading(lastGood: ready.rows)))
            try await phase(2, endpoint)
            try await lane.connection.refreshDashboard(Self.category, afterMutation: false)
            for _ in 0..<2 { try await lane.connection.refreshDashboard(Self.category, afterMutation: true) }
            try await phase(3, endpoint)
            try await control("release", endpoint)
            try await old.value
            let current = try await settledDashboard(dashboard)
            #expect(current.rows.first?.title == "Current scheduler listing")
            try await settle(lane, endpoint: endpoint, phase: 3, requests: 1)
            let checkpoint = await dashboard.checkpoint
            try await phase(4, endpoint)
            try await lane.advance(to: 59_999)
            #expect(try await dashboard.synchronize() == .kept)
            #expect(await dashboard.checkpoint == checkpoint)
        case .authorization:
            let sink = SchedulerFixtureNotificationDelivery()
            let driver = BackendXPCNotificationDriver(
                connection: lane.connection, settingsChanges: changes, authenticationState: .authenticated(username: "fixture")
            ) { events, isCurrent in
                await sink.deliver(events, while: isCurrent)
            }
            defer {
                sink.releaseAuthorization()
                driver.setAuthenticationState(.signedOut)
            }
            // The test waits for the real app subscriber to block in its first v2 next.
            try await eventually { try await lane.notificationWaiterIsReady() }
            #expect(sink.posted.isEmpty)
            sink.holdNextAuthorization()
            try await phase(1, endpoint)
            try await lane.advance(to: 60_000)
            try await eventually { sink.authorizationIsHeld }
            try await settle(lane, endpoint: endpoint, phase: 1, requests: 2)
            let next = self.settings(.changesRequested)
            changes.record(from: settings, to: next)
            let nextChange = try #require(changes.next(.init(next), force: false))
            try await phase(2, endpoint)
            try await lane.connection.configure(nextChange)
            changes.acknowledge(nextChange.id)
            try await settle(lane, endpoint: endpoint, phase: 2, requests: 1)
            try await phase(3, endpoint)
            sink.releaseAuthorization()
            try await eventually { sink.authorizationReturns == 1 }
            #expect(sink.posted.isEmpty)
            try await eventually { try await lane.notificationWaiterIsReady() }
            if let clock = lane.clock {
                try await eventually {
                    await clock.bothDeadlinesAre(.seconds(120))
                }
            }
            try await phase(4, endpoint)
            try await lane.advance(to: 120_000)
            try await eventually { sink.posted.count == 1 }
            try await settle(lane, endpoint: endpoint, phase: 4, requests: 2)
            #expect(sink.posted.map(\.trigger) == [.changesRequested])
            #expect(sink.posted.map(\.pullRequestNumber) == [2])
        case .notificationReplay:
            let subscription = try await lane.subscribeNotifications(on: first)
            try await phase(1, endpoint)
            try await lane.advance(to: 60_000)
            try await settle(lane, endpoint: endpoint, phase: 1, requests: 2)
            try await phase(2, endpoint)
            let batch = try await lane.events(subscription.id, after: subscription.checkpoint, on: first)
            try #require(batch.count == 3)
            let cursor = try #require(batch.last?.cursor)
            let tail = try await lane.events(subscription.id, after: cursor, on: first)
            try #require(tail.count == 1)
            #expect(try await lane.events(subscription.id, after: subscription.checkpoint, on: first) == batch)
            let all = batch + tail
            #expect(all.map(\.cursor.revision) == [1, 2, 3, 4])
            let notices = all.compactMap { event -> BackendXPCNotification? in
                if case .notification(let notification) = event.update { return notification }
                return nil
            }
            #expect(Set(notices.map(\.address.number)) == [1, 2, 3, 4])
            #expect(Set(notices.map(\.id)).count == 4)
            let fresh = try await lane.subscribeNotifications(on: first)
            #expect(fresh.delivery == .snapshot(.init(cursor: fresh.checkpoint, update: .snapshot(.notifications))))
            #expect(fresh.checkpoint == tail.last?.cursor)
        }
        if let initialAudit, let audit = try await lane.audit() {
            let count = try await trace(endpoint).reduce(0) { $0 + $1.count }
            #expect(audit.attempts - initialAudit.attempts == UInt64(count))
            #expect(audit.swiftTimers == 0 && audit.swiftEntries == 0)
        }
        await dashboard.close()
    }

    private func checkInvalidPageSizes(
        _ change: BackendXPCConfigurationChange, status: BackendXPCGeneration, lane: Lane, peer: BackendXPCPeer
    ) async throws {
        let configData = try JSONEncoder().encode(change.configuration)
        var object = try #require(JSONSerialization.jsonObject(with: configData) as? [String: Any])
        for pageSize in [-1, 0, 101, 256, Int.max] {
            object["pageSize"] = pageSize
            let raw = try JSONSerialization.data(withJSONObject: object)
            let config = try JSONDecoder().decode(BackendXPCConfiguration.self, from: raw)
            let invalid = BackendXPCConfigurationChange(
                id: UUID(), dashboardScope: change.dashboardScope, notificationScope: change.notificationScope,
                configuration: config, retiredNotificationScopes: []
            )
            await #expect(throws: BackendXPCFailure.invalidMessage) {
                try await lane.client.send(.configure(invalid, generation: status), on: peer)
            }
        }
    }

    private func settings(_ trigger: RepositoryNotificationTrigger) -> AppSettings {
        let repository = ObservedRepository(owner: "Example", name: "Project")
        return .init(
            observedRepositories: [repository], dashboardPullRequestScope: .reviewRequested, pollingIntervalSeconds: 60,
            graphQLSearchResultLimit: 8,
            repositoryNotificationSettings: [.init(repository: repository, enabled: true, enabledTriggers: [trigger])]
        )
    }

    private func settledDashboard(_ feed: BackendXPCSubscriptionClient) async throws -> BackendXPCDashboardSnapshot {
        for _ in 0..<4 {
            _ = try await feed.synchronize(wait: true)
            if case .dashboard(let snapshot) = await feed.snapshot {
                if case .loading = snapshot { continue }
                return snapshot
            }
        }
        throw BackendXPCFailure.unavailable
    }

    private func settle(_ lane: Lane, endpoint: URL, phase: Int, requests: Int) async throws {
        try await eventually { try await trace(endpoint)[phase].count >= requests }
        try await eventually { try await lane.idle() }
        #expect(try await trace(endpoint)[phase].count == requests)
    }

    private func eventually(_ condition: () async throws -> Bool) async throws {
        let deadline = ContinuousClock.now.advanced(by: .seconds(5))
        while try await !condition() {
            guard ContinuousClock.now < deadline else { throw BackendXPCFailure.unavailable }
            try await Task.sleep(for: .milliseconds(10))
        }
    }

    private func arrived(_ event: String, endpoint: URL, phase: Int) async throws {
        try await eventually { try await !trace(endpoint)[phase].isEmpty }
        try await control(event, endpoint)
    }

    private func phase(_ index: Int, _ endpoint: URL) async throws {
        try await control("phase/\(index)", endpoint)
    }

    private func control(_ path: String, _ endpoint: URL) async throws {
        let (body, response) = try await URLSession.shared.data(from: endpoint.appending(path: "scheduler/\(path)"))
        try #require((response as? HTTPURLResponse)?.statusCode == 204, "\(path) \(String(decoding: body, as: UTF8.self))")
    }

    private struct Call: Decodable { let requestSHA256: String }

    private func trace(_ endpoint: URL) async throws -> [[Call]] {
        let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: "scheduler/trace"))
        try #require((response as? HTTPURLResponse)?.statusCode == 200)
        return try JSONDecoder().decode([[Call]].self, from: data)
    }

    private enum Arm: String { case swift, rust }
    private enum Scenario: String, CaseIterable { case steady, interruption, postMutation, authorization, notificationReplay }

    @MainActor
    private struct Lane {
        let arm: Arm
        let offset: UInt64
        let client: BackendXPCClient
        let connection: XPCBackendConnection
        let broker: XPCSessionBroker
        let clock: SchedulerFixtureClock?
        let state: BackendXPCState?
        let listener: BackendXPCFixtureListener?

        init(arm: Arm, endpoint: URL, offset: UInt64) throws {
            self.arm = arm
            self.offset = offset
            let store = AppGitHubFixtureCredentialStore(session: GitHubSession(
                accessToken: XPCSessionMaterial.rustFixtureToken, tokenType: "Bearer", username: "fixture"
            ))
            let credentials = AppGitHubCredentials(store: store)
            let factory: BackendXPCClient.Factory
            switch arm {
            case .swift:
                let identifier = try #require(Bundle.main.bundleIdentifier)
                let team = try #require(Bundle.main.object(forInfoDictionaryKey: "XPCSigningTeamIdentifier") as? String)
                let requirement = "anchor apple generic and identifier \"\(identifier)\" and certificate leaf[subject.OU] = \"\(team)\""
                let incarnation = UUID()
                let clock = SchedulerFixtureClock()
                let runtime = BackendXPCServiceRuntime(
                    incarnation: incarnation, apiBaseURL: endpoint, graphQLURL: endpoint.appending(path: "graphql")
                )
                let state = BackendXPCState(runtime: runtime, requiresSessionInstallation: true, incarnation: incarnation) { schedule, delay in
                    try await clock.sleep(schedule, for: delay)
                }
                let listener = BackendXPCFixtureListener(state: state, requirement: requirement, installsSession: true)
                let listenerEndpoint = listener.endpoint
                let broker = XPCSessionBroker(credentials: credentials)
                self.clock = clock
                self.state = state
                self.listener = listener
                self.broker = broker
                factory = { id, onLoss in
                    BackendXPCMachConnection(
                        connection: NSXPCConnection(listenerEndpoint: listenerEndpoint), requirement: requirement,
                        interface: NSXPCInterface(with: BackendXPCServiceWire.self)
                    ) {
                        onLoss()
                        Task { await broker.connectionEnded(id) }
                    }
                }
            case .rust:
                let identity = try #require(XPCPeerIdentity())
                let broker = try XPCSessionBroker(credentials: credentials, dashboardFixtureEndpoint: endpoint)
                clock = nil
                state = nil
                listener = nil
                self.broker = broker
                factory = { id, onLoss in
                    BackendXPCMachConnection(
                        connection: NSXPCConnection(serviceName: identity.identifier), requirement: identity.requirement,
                        interface: NSXPCInterface(with: BackendXPCServiceWire.self)
                    ) {
                        onLoss()
                        Task { await broker.connectionEnded(id) }
                    }
                }
            }
            let required = arm == .rust ? BundledRustSchedulerFixtureTests.required
                : Set([BackendXPCCapability.scopedState, .dashboard, .lifecycle])
            let client = BackendXPCClient(capabilities: [], requiredCapabilities: required, factory: factory)
            self.client = client
            connection = XPCBackendConnection(broker: broker, dashboardFixtureClient: client, makeChannel: factory)
        }

        func begin(peer: BackendXPCPeer, account: UUID) async throws -> BackendXPCRustSchedulerAudit? {
            guard arm == .rust else { return nil }
            #expect(peer.capabilities == BundledRustSchedulerFixtureTests.required)
            let channel = try #require(try await client.channel(for: peer) as? BackendXPCMachConnection)
            let pid = channel.physicalConnection.processIdentifier
            try #require(pid > 0 && pid != ProcessInfo.processInfo.processIdentifier)
            print("RUST_SCHEDULER_SIGNED helperPID=\(pid) offset=\(offset)")
            return try await rustClock(offset, on: peer, account: account)
        }

        func advance(to milliseconds: UInt64) async throws {
            if let clock {
                await clock.advance(to: .milliseconds(Int64(milliseconds)))
            } else {
                _ = try await rustClock(offset + milliseconds, on: client.ready(), account: broker.accountGeneration)
            }
        }

        func audit() async throws -> BackendXPCRustSchedulerAudit? {
            guard arm == .rust else { return nil }
            return try await rustClock(nil, on: client.ready(), account: broker.accountGeneration)
        }

        private func rustClock(_ milliseconds: UInt64?, on peer: BackendXPCPeer, account: UUID) async throws -> BackendXPCRustSchedulerAudit {
            let result = try await client.send(.rustSchedulerClock(account: account, milliseconds: milliseconds), on: peer)
            guard case .rustSchedulerAudit(let audit) = result else { throw BackendXPCFailure.invalidMessage }
            return audit
        }

        func idle() async throws -> Bool {
            if let state { return await state.schedulerReferenceIdle }
            return try await audit()?.pendingHTTP == 0
        }

        func notificationWaiterIsReady() async throws -> Bool {
            if let state { return await state.schedulerReferenceNotificationWaiting }
            return try await audit()?.notificationWaiting == true
        }

        func subscribeNotifications(on peer: BackendXPCPeer) async throws -> BackendXPCSubscription {
            let result = try await client.send(.subscribe(scope: .notifications, after: nil), on: peer)
            guard case .subscribed(let subscription) = result else { throw BackendXPCFailure.invalidMessage }
            return subscription
        }

        func events(_ id: UUID, after: BackendXPCCursor, on peer: BackendXPCPeer) async throws -> [BackendXPCEvent] {
            let result = try await client.send(.next(subscription: id, after: after, wait: false), on: peer)
            guard case .delivery(.events(let events)) = result else { throw BackendXPCFailure.invalidMessage }
            return events
        }

        func close() async {
            if let peer = try? await client.ready() {
                _ = try? await client.send(.retireAccount(broker.accountGeneration), on: peer)
            }
            await connection.disconnect()
            await broker.shutdown()
            await client.shutdown()
            listener?.invalidate()
        }
    }
}
#endif
