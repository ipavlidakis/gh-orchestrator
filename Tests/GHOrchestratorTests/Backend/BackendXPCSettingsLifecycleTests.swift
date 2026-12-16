import GitHubCoreModels
import Foundation
import GHOrchestratorCore
import GitHubCore
import Synchronization
import XCTest
@testable import GHOrchestrator

@MainActor
final class BackendXPCSettingsLifecycleTests: XCTestCase {
    private let project = ObservedRepository(owner: "fixture", name: "project")
    private let tools = ObservedRepository(owner: "fixture", name: "tools")

    private struct Fixture {
        let controller: AppController
        let store: SettingsStore
        let connection: XPCBackendConnection
        let service: BackendXPCState
        let transport: ScopedHTTP
        let delivery: PendingDelivery
        let clocks: PollClocks
        let listener: BackendXPCFixtureListener
        let directory: URL

        @MainActor
        func close() {
            delivery.releaseAuthorization()
            listener.invalidate()
            Task {
                await transport.releaseListing()
                await transport.releaseNotification()
            }
            try? FileManager.default.removeItem(at: directory)
        }
    }

    private func makeFixture(
        helloGate: HelloGate? = nil, authController: (any GitHubAuthControlling)? = nil, serviceIdentityAvailable: Bool = true
    ) throws -> Fixture {
        let transport = ScopedHTTP()
        let diagnostics = BackendXPCDiagnosticRecorder()
        let incarnation = UUID()
        let runtime = BackendXPCServiceRuntime(incarnation: incarnation, transport: transport, metricsRecorder: diagnostics)
        let clocks = PollClocks()
        let service = BackendXPCState(
            runtime: runtime, requiresSessionInstallation: true, incarnation: incarnation,
            sleep: { schedule, duration in try await clocks.sleep(schedule, duration: duration) }
        )
        diagnostics.bind(service)
        let requirement = try fixtureRequirement()
        let listener = BackendXPCFixtureListener(state: service, requirement: requirement, installsSession: true, accept: { connection in
            if let helloGate { return helloGate.accept(connection) }
            connection()
            return true
        })
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let store = SettingsStore(storageURL: directory.appendingPathComponent("settings.json"))
        store.settings = AppSettings(
            observedRepositories: [project, tools], dashboardPullRequestScope: .all,
            repositoryNotificationSettings: [project, tools].map {
                .init(repository: $0, enabled: true, enabledTriggers: [.approval, .changesRequested])
            }
        )
        let delivery = PendingDelivery()
        let credentials = AppGitHubFixtureCredentialStore(session: .init(
            accessToken: "fixture-token", tokenType: "Bearer", username: "fixture"
        ))
        var client: XPCBackendConnection?
        let controller = AppController(
            settingsStore: store, backendSelection: .xpc,
            xpcConnectionFactory: { broker in
                let connection: XPCBackendConnection
                if serviceIdentityAvailable {
                    connection = XPCBackendConnection(broker: broker, requirement: requirement) {
                        NSXPCConnection(listenerEndpoint: listener.endpoint)
                    }
                } else {
                    connection = XPCBackendConnection(peer: nil, broker: broker)
                }
                client = connection
                return connection
            },
            authController: authController,
            dockIconVisibilityController: RecordingDockIconVisibilityController(),
            startAtLoginController: RecordingStartAtLoginController(), notificationDelivery: delivery,
            startsAutomaticUpdateChecks: false, gitHubTransport: transport, credentialStore: credentials,
            gitHubConfiguration: BundleGitHubOAuthConfigurationProvider(
                environment: ["GH_ORCHESTRATOR_GITHUB_CLIENT_ID": "fixture-oauth-client"]
            )
        )
        return Fixture(
            controller: controller, store: store, connection: try XCTUnwrap(client), service: service, transport: transport,
            delivery: delivery, clocks: clocks, listener: listener, directory: directory
        )
    }

    func testRestoredSettingsReplaceTheInFlightDashboardAndReseedOnlyRemovedNotificationScopes() async throws {
        let fixture = try makeFixture()
        defer { fixture.close() }
        let (controller, store, service, transport, delivery) =
            (fixture.controller, fixture.store, fixture.service, fixture.transport, fixture.delivery)
        let original = store.settings
        try await waitUntil {
            let reads = await transport.notificationReads
            return self.title(in: controller) == "Initial listing" && reads == 2
        }
        let previous = await service.generation

        await transport.holdListing()
        controller.dashboardModel.refresh()
        try await waitUntil { await transport.listingIsHeld }
        delivery.holdNextAuthorization = true
        await transport.setReview("CHANGES_REQUESTED", for: project.name)
        await fixture.clocks.notifications.wake()
        try await waitUntil { delivery.authorizationIsHeld }

        await transport.setReview("APPROVED", for: project.name)
        await transport.setReview("APPROVED", for: tools.name)
        store.settings.observedRepositories = [tools]
        store.settings = original
        delivery.releaseAuthorization()
        try await waitUntil {
            let generation = await service.generation
            return generation != previous && self.title(in: controller) == "Current listing" && delivery.events.count == 1
        }
        XCTAssertEqual(delivery.events.map(\.repository), [tools])
        XCTAssertEqual(delivery.events.map(\.trigger), [.approval])
        await transport.releaseListing()

        await transport.setReview("REVIEW_REQUIRED", for: project.name)
        await fixture.clocks.notifications.wake()
        try await waitUntil { await transport.notificationReads >= 8 }
        await transport.setReview("APPROVED", for: project.name)
        await fixture.clocks.notifications.wake()
        try await waitUntil { delivery.events.count == 2 }
        XCTAssertEqual(delivery.events.map(\.repository), [tools, project])
        XCTAssertTrue(delivery.events.allSatisfy { $0.trigger == .approval })
        XCTAssertEqual(title(in: controller), "Current listing")
    }

    func testSettingsRestartOnlyTheAffectedScheduleAndPreserveUnrelatedInFlightWork() async throws {
        let fixture = try makeFixture()
        defer { fixture.close() }
        let (controller, store, service, transport, delivery, clocks) =
            (fixture.controller, fixture.store, fixture.service, fixture.transport, fixture.delivery, fixture.clocks)
        try await waitUntil {
            let reads = await transport.notificationReads
            return self.title(in: controller) == "Initial listing" && reads == 2
        }
        let initialGeneration = await service.generation

        await transport.holdListing()
        controller.dashboardModel.refresh()
        try await waitUntil { await transport.listingIsHeld }
        let feed = await fixture.connection.makeSubscription(for: .dashboard(.observed))
        _ = try await feed.synchronize()
        let heldCheckpoint = await feed.checkpoint
        let heldSnapshot = await feed.snapshot
        store.settings.updateNotificationSettings(.init(repository: tools, enabled: true, enabledTriggers: [.approval]))
        try await waitUntil { await transport.notificationReads == 4 }
        let unchangedSnapshot = try await feed.synchronize()
        let unchangedCheckpoint = await feed.checkpoint
        let currentSnapshot = await feed.snapshot
        await feed.close()
        XCTAssertEqual(unchangedSnapshot, .kept)
        XCTAssertEqual(unchangedCheckpoint, heldCheckpoint)
        XCTAssertEqual(currentSnapshot, heldSnapshot)
        XCTAssertEqual(title(in: controller), "Initial listing")
        let unchangedDashboard = await service.generation
        let unaffectedDashboardIntervals = await clocks.dashboard.intervals
        let changedNotificationIntervals = await clocks.notifications.intervals
        XCTAssertEqual(unchangedDashboard, initialGeneration)
        XCTAssertEqual(unaffectedDashboardIntervals, [.seconds(60)])
        XCTAssertEqual(changedNotificationIntervals, [.seconds(60), .seconds(60)])
        await transport.releaseListing()
        try await waitUntil { self.title(in: controller) == "Retired listing" }
        let unchangedListingCount = await transport.listings
        XCTAssertEqual(unchangedListingCount, 2)

        await transport.setReview("APPROVED", for: project.name)
        await transport.holdNotification(for: project.name)
        await clocks.notifications.wake()
        try await waitUntil { await transport.notificationIsHeld }
        store.settings.dashboardPullRequestScope = .reviewRequested
        try await waitUntil { self.title(in: controller) == "Current listing" }
        let changedDashboard = await service.generation
        let unaffectedNotificationIntervals = await clocks.notifications.intervals
        XCTAssertNotEqual(changedDashboard, initialGeneration)
        XCTAssertEqual(unaffectedNotificationIntervals, [.seconds(60), .seconds(60), .seconds(60)])

        delivery.holdNextAuthorization = true
        await transport.releaseNotification()
        try await waitUntil { delivery.authorizationIsHeld }
        let readsBeforePageChange = await transport.notificationReads
        store.settings.graphQLSearchResultLimit = 12
        try await waitUntil {
            let reads = await transport.listings
            return reads == 4 && !controller.dashboardModel.isRefreshing
        }
        let readsAfterPageChange = await transport.notificationReads
        XCTAssertEqual(readsAfterPageChange, readsBeforePageChange)
        delivery.releaseAuthorization()
        try await waitUntil { delivery.events.count == 1 }
        XCTAssertEqual(delivery.events.map(\.repository), [project])

        store.settings.pollingIntervalSeconds = 30
        store.settings.observedRepositories = [project]
        try await waitUntil {
            let listings = await transport.listings
            let notifications = await transport.notificationReads
            return listings == 5 && notifications == readsAfterPageChange + 1
        }
        let sharedDashboardIntervals = await clocks.dashboard.intervals
        let sharedNotificationIntervals = await clocks.notifications.intervals
        XCTAssertEqual(sharedDashboardIntervals, [.seconds(60), .seconds(60), .seconds(60), .seconds(30)])
        XCTAssertEqual(sharedNotificationIntervals, [.seconds(60), .seconds(60), .seconds(60), .seconds(30)])
        XCTAssertEqual(delivery.events.map(\.trigger), [.approval])

        let checkpoint = try await fixture.connection.status().checkpoint
        await fixture.connection.disconnect()
        let resumed = try await fixture.connection.status(after: checkpoint)
        XCTAssertEqual(resumed.checkpoint, checkpoint)
        XCTAssertEqual(resumed.delivery, .events([]))
        let reconnectListings = await transport.listings
        let reconnectNotifications = await transport.notificationReads
        XCTAssertEqual(reconnectListings, 5)
        XCTAssertEqual(reconnectNotifications, readsAfterPageChange + 1)
    }

    func testIntervalChangePreservesAHeldListingAndRefreshesAnIdleDashboard() async throws {
        let fixture = try makeFixture()
        defer { fixture.close() }
        let (controller, store, service, transport, clocks) =
            (fixture.controller, fixture.store, fixture.service, fixture.transport, fixture.clocks)
        try await waitUntil {
            let reads = await transport.notificationReads
            return self.title(in: controller) == "Initial listing" && reads == 2
        }
        let generation = await service.generation

        await transport.holdListing()
        controller.dashboardModel.refresh()
        try await waitUntil { await transport.listingIsHeld }
        store.settings.pollingIntervalSeconds = 30
        try await waitUntil {
            let intervals = await clocks.dashboard.intervals
            let pending = await clocks.dashboard.pendingCount
            let notificationReads = await transport.notificationReads
            return intervals == [.seconds(60), .seconds(30)] && pending == 1 && notificationReads == 4
        }

        await transport.releaseListing()
        try await waitUntil { self.title(in: controller) == "Retired listing" && !controller.dashboardModel.isRefreshing }
        let heldListingCount = await transport.listings
        let heldGeneration = await service.generation
        XCTAssertEqual(heldListingCount, 2)
        XCTAssertEqual(heldGeneration, generation)

        await clocks.dashboard.wake()
        try await waitUntil {
            let listings = await transport.listings
            return listings == 3 && self.title(in: controller) == "Current listing" && !controller.dashboardModel.isRefreshing
        }

        store.settings.pollingIntervalSeconds = 45
        try await waitUntil {
            let listings = await transport.listings
            let dashboardIntervals = await clocks.dashboard.intervals
            let pending = await clocks.dashboard.pendingCount
            let notificationIntervals = await clocks.notifications.intervals
            return listings == 4 && !controller.dashboardModel.isRefreshing
                && dashboardIntervals == [.seconds(60), .seconds(30), .seconds(30), .seconds(45)]
                && pending == 1 && notificationIntervals == [.seconds(60), .seconds(30), .seconds(45)]
        }
        let idleGeneration = await service.generation
        XCTAssertEqual(idleGeneration, generation)

        await clocks.dashboard.wake()
        try await waitUntil { await transport.listings == 5 }
    }

    private func makeProvisioningFixture(
        hello: HelloGate, transport: ScopedHTTP = ScopedHTTP(), clocks: PollClocks = PollClocks(),
        runtime: (any BackendXPCFeatureRuntime)? = nil
    ) throws -> (
        connection: XPCBackendConnection, broker: XPCSessionBroker, listener: BackendXPCFixtureListener, service: BackendXPCState
    ) {
        let incarnation = UUID()
        let diagnostics = BackendXPCDiagnosticRecorder()
        let service = BackendXPCState(
            runtime: runtime ?? BackendXPCServiceRuntime(incarnation: incarnation, transport: transport, metricsRecorder: diagnostics),
            requiresSessionInstallation: true, incarnation: incarnation,
            sleep: { schedule, duration in try await clocks.sleep(schedule, duration: duration) }
        )
        diagnostics.bind(service)
        let requirement = try fixtureRequirement()
        let listener = BackendXPCFixtureListener(
            state: service, requirement: requirement, installsSession: true, accept: hello.accept
        )
        let credentials = AppGitHubFixtureCredentialStore(session: .init(
            accessToken: "fixture-token", tokenType: "Bearer", username: "fixture"
        ))
        let broker = XPCSessionBroker(credentials: AppGitHubCredentials(store: credentials))
        let connection = XPCBackendConnection(broker: broker, requirement: requirement) {
            NSXPCConnection(listenerEndpoint: listener.endpoint)
        }
        return (connection, broker, listener, service)
    }

    private func fixtureRequirement() throws -> String {
        let identifier = try XCTUnwrap(Bundle.main.bundleIdentifier)
        let team = try XCTUnwrap(Bundle.main.object(forInfoDictionaryKey: "XPCSigningTeamIdentifier") as? String)
        return "anchor apple generic and identifier \"\(identifier)\" and certificate leaf[subject.OU] = \"\(team)\""
    }

    func testCancellingTheCallerHoldingHelloKeepsTheProvisionedPeerForOtherWaiters() async throws {
        let hello = HelloGate()
        let (connection, _, listener, _) = try makeProvisioningFixture(hello: hello)
        defer {
            hello.release()
            listener.invalidate()
        }

        hello.holdNext()
        let creator = Task { try await connection.status() }
        try await waitUntil { hello.isHeld }
        var started = 0
        let first = Task {
            started += 1
            return try await connection.status()
        }
        let second = Task {
            started += 1
            return try await connection.status()
        }
        try await waitUntil { started == 2 }
        creator.cancel()
        hello.release()

        do {
            _ = try await creator.value
            XCTFail("The cancelled caller received a status")
        } catch is CancellationError {}
        let firstStatus = try await first.value
        let secondStatus = try await second.value
        let subsequent = try await connection.status()
        XCTAssertEqual(firstStatus.checkpoint, secondStatus.checkpoint)
        XCTAssertEqual(firstStatus.checkpoint, subsequent.checkpoint)
        XCTAssertEqual(hello.acceptedConnections, 1, "All callers should reuse the verified installed peer.")
    }

    func testDisconnectRetiresAHeldSetupWithoutInvalidatingTheReplacement() async throws {
        let hello = HelloGate()
        let (connection, _, listener, _) = try makeProvisioningFixture(hello: hello)
        defer {
            hello.release()
            listener.invalidate()
        }

        hello.holdNext()
        let retired = Task { try await connection.status() }
        try await waitUntil { hello.isHeld }
        await connection.disconnect()
        do {
            _ = try await retired.value
            XCTFail("The disconnected setup returned a status")
        } catch is CancellationError {
        } catch BackendXPCFailure.disconnected {}
        let replacement = try await connection.status()
        hello.release()
        let verified = try await connection.status()
        XCTAssertEqual(verified.checkpoint, replacement.checkpoint)
        XCTAssertEqual(hello.acceptedConnections, 2)
    }

    func testReplacingTheAccountDuringHeldHelloRetiresTheOldProvisioningAttempt() async throws {
        let hello = HelloGate()
        let (connection, broker, listener, _) = try makeProvisioningFixture(hello: hello)
        defer {
            hello.release()
            listener.invalidate()
        }

        hello.holdNext()
        let retired = Task { try await connection.status() }
        try await waitUntil { hello.isHeld }
        let oldAccount = await broker.accountGeneration
        let authorization = try await broker.beginAuthorization()
        try await broker.commitAuthorization(.init(
            accessToken: "replacement-fixture-token", tokenType: "Bearer", username: "replacement"
        ), using: authorization)
        let activeAccount = await broker.accountGeneration
        hello.release()
        do {
            _ = try await retired.value
            XCTFail("A setup from the old account returned a status")
        } catch is CancellationError {
        } catch BackendXPCFailure.disconnected {}
        let replacement = try await connection.status()
        XCTAssertNotEqual(activeAccount, oldAccount)
        XCTAssertEqual(replacement.checkpoint.generation.account, activeAccount)
        XCTAssertEqual(hello.acceptedConnections, 2)
    }

    func testCategoryRefreshSurvivesHeldReconnect() async throws {
        let hello = HelloGate()
        hello.holdNext()
        let fixture = try makeFixture(helloGate: hello)
        defer {
            hello.release()
            fixture.close()
        }
        let model = fixture.controller.dashboardModel
        try await waitUntil { hello.isHeld }
        hello.release()
        try await waitUntil {
            let notifications = await fixture.transport.notificationReads
            return self.title(in: fixture.controller) == "Initial listing" && notifications == 2
        }
        model.refresh()
        try await waitUntil { self.title(in: fixture.controller) == "Current listing" && !model.isRefreshing }
        let initialContext = try await fixture.connection.requestContext()

        let quietBase = hello.acceptedConnections
        hello.holdNext(afterRejecting: 2)
        await fixture.connection.disconnect()
        try await waitUntil { hello.isHeld }
        hello.release()
        let quietFeed = await fixture.connection.makeSubscription(for: .dashboard(.observed))
        _ = try await quietFeed.synchronize()
        await quietFeed.close()
        let quietListingReads = await fixture.transport.listings
        let quietNotificationReads = await fixture.transport.notificationReads
        XCTAssertEqual(hello.acceptedConnections, quietBase + 1)
        XCTAssertEqual(quietListingReads, 2)
        XCTAssertEqual(quietNotificationReads, 2)

        hello.holdNext()
        await fixture.connection.disconnect()
        try await waitUntil { hello.isHeld }
        fixture.store.settings.dashboardPullRequestScope = .reviewRequested
        try await waitUntil { model.state == .idle }
        let acceptedBeforeRelease = hello.acceptedConnections
        let lastGood = model.lastRefreshedAt
        hello.release()
        do {
            try await waitUntil { model.contentState != .idle && model.lastRefreshedAt != lastGood }
        } catch {
            let listings = await fixture.transport.listings
            let feed = await fixture.connection.makeSubscription(for: .dashboard(.reviewRequested))
            _ = try? await feed.synchronize()
            let snapshot = await feed.snapshot
            await feed.close()
            return XCTFail("""
                The service did not publish the replacement category.
                Extra connections: \(hello.acceptedConnections - acceptedBeforeRelease); listing reads: \(listings).
                App state: \(model.state); service state: \(String(describing: snapshot)).
                """)
        }
        XCTAssertEqual(self.title(in: fixture.controller), "Current listing")
        XCTAssertEqual(hello.acceptedConnections, acceptedBeforeRelease)
        let replacementContext = try await fixture.connection.requestContext()
        let replacementListingReads = await fixture.transport.listings
        let replacementNotificationReads = await fixture.transport.notificationReads
        XCTAssertEqual(replacementListingReads, 3)
        XCTAssertEqual(replacementNotificationReads, 2)
        XCTAssertEqual(replacementContext.generation.account, initialContext.generation.account)
        XCTAssertNotEqual(replacementContext.configurationID, initialContext.configurationID)
    }

    func testSignedServiceRecoveryKeepsTheLatestDashboardUntilItsScopeRetires() async throws {
        let hello = HelloGate()
        hello.holdNext()
        let fixture = try makeFixture(helloGate: hello)
        defer {
            hello.release()
            fixture.close()
        }
        let model = fixture.controller.dashboardModel

        try await waitUntil { hello.isHeld }
        XCTAssertEqual(model.serviceConnection, .connecting)
        XCTAssertEqual(model.contentState, .idle)
        XCTAssertNil(model.lastRefreshedAt)
        hello.release()
        try await waitUntil { self.title(in: fixture.controller) == "Initial listing" && model.serviceConnection == nil }
        model.refresh()
        try await waitUntil { self.title(in: fixture.controller) == "Current listing" && !model.isRefreshing }
        let latest = try XCTUnwrap(model.lastRefreshedAt)

        hello.holdNext(afterRejecting: 2)
        await fixture.connection.disconnect()
        try await waitUntil { hello.isHeld && model.serviceConnection == .reconnecting }
        XCTAssertEqual(self.title(in: fixture.controller), "Current listing")
        XCTAssertEqual(model.lastRefreshedAt, latest)
        XCTAssertNil(model.refreshWarningMessage)
        let quietAccepts = hello.acceptedConnections
        hello.release()
        try await waitUntil { model.serviceConnection == nil }
        XCTAssertEqual(hello.acceptedConnections, quietAccepts)
        let quietReadCount = await fixture.transport.listings
        XCTAssertEqual(quietReadCount, 2)
        XCTAssertEqual(model.lastRefreshedAt, latest)

        hello.holdNext()
        await fixture.connection.disconnect()
        try await waitUntil { hello.isHeld }
        fixture.store.settings.dashboardPullRequestScope = .reviewRequested
        try await waitUntil { model.serviceConnection == .connecting }
        XCTAssertEqual(model.contentState, .idle)
        XCTAssertNil(model.lastRefreshedAt)
        let categoryAccepts = hello.acceptedConnections
        hello.release()
        try await waitUntil {
            let listings = await fixture.transport.listings
            return listings == 3 && model.lastRefreshedAt != nil && model.serviceConnection == nil
        }
        XCTAssertEqual(self.title(in: fixture.controller), "Current listing")
        XCTAssertEqual(hello.acceptedConnections, categoryAccepts)

        hello.holdNext()
        await fixture.connection.disconnect()
        try await waitUntil { hello.isHeld && model.serviceConnection == .reconnecting }
        fixture.controller.authController.signOut()
        try await waitUntil { model.contentState == .signedOut }
        hello.release()
        XCTAssertNil(model.serviceConnection)
        XCTAssertNil(model.lastRefreshedAt)
    }

    func testUnavailableServiceShowsItsFailureBeforeTheFirstSubscription() async throws {
        let fixture = try makeFixture(serviceIdentityAvailable: false)
        defer { fixture.close() }
        let model = fixture.controller.dashboardModel
        let failure = BackendXPCFailure.unavailable.localizedDescription
        XCTAssertEqual(model.serviceConnection, .connecting)
        try await waitUntil { model.contentState == .commandFailure(failure) }
        XCTAssertNil(model.serviceConnection)
        XCTAssertNil(model.lastRefreshedAt)
        let listingCount = await fixture.transport.listings
        XCTAssertEqual(listingCount, 0)
    }

    func testCoalescedAuthenticationChangeRetiresDashboardEvenWithTheSameVisibleAccount() async throws {
        let hello = HelloGate()
        let authentication = MutableAuthController(state: .authenticated(username: "fixture"))
        let fixture = try makeFixture(helloGate: hello, authController: authentication)
        defer {
            hello.release()
            fixture.close()
        }
        let model = fixture.controller.dashboardModel
        try await waitUntil { self.title(in: fixture.controller) == "Initial listing" }
        hello.holdNext()
        await fixture.connection.disconnect()
        try await waitUntil { hello.isHeld && model.serviceConnection == .reconnecting }

        authentication.state = .authenticated(username: "other")
        authentication.state = .authenticated(username: "fixture")
        try await waitUntil { model.serviceConnection == .connecting }
        XCTAssertEqual(model.authenticationState, .authenticated(username: "fixture"))
        XCTAssertEqual(model.contentState, .idle)
        XCTAssertNil(model.lastRefreshedAt)

        hello.release()
        try await waitUntil { self.title(in: fixture.controller) == "Initial listing" && model.serviceConnection == nil }
    }

    private final class HelloGate: Sendable {
        private struct State {
            var reject = 0
            var accepted = 0
            var hold = false
            var resume: (@Sendable () -> Void)?
        }

        private enum Admission { case reject, hold, resume }
        private let state = Mutex(State())

        var acceptedConnections: Int { state.withLock { $0.accepted } }
        var isHeld: Bool { state.withLock { $0.resume != nil } }

        func holdNext(afterRejecting reject: Int = 0) {
            state.withLock {
                $0.reject = reject
                $0.hold = true
            }
        }

        func accept(_ resume: @escaping @Sendable () -> Void) -> Bool {
            let admission = state.withLock { state -> Admission in
                if state.reject > 0 {
                    state.reject -= 1
                    return .reject
                }
                state.accepted += 1
                if state.hold {
                    state.hold = false
                    state.resume = resume
                    return .hold
                }
                return .resume
            }
            switch admission {
            case .reject: return false
            case .hold: return true
            case .resume:
                resume()
                return true
            }
        }

        func release() {
            let resume = state.withLock {
                let resume = $0.resume
                $0.resume = nil
                return resume
            }
            resume?()
        }
    }

    func testInterruptedListingWaitsForConfigureAndResumesWithTheLastGoodRows() async throws {
        try await verifyInterruptedListing()
    }

    func testNotificationEditDoesNotRetireTheInterruptedListing() async throws {
        try await verifyInterruptedListing { settings in
            settings.updateNotificationSettings(.init(repository: self.project, enabled: true, enabledTriggers: [.changesRequested]))
        }
    }

    func testIntervalRetimingDoesNotRetireTheInterruptedListing() async throws {
        try await verifyInterruptedListing { $0.pollingIntervalSeconds = 120 }
    }

    func testQuietReconnectDoesNotTreatAnInitialLoadingBaselineAsInterruptedWork() async throws {
        let hello = HelloGate()
        let transport = ScopedHTTP()
        let (connection, _, listener, _) = try makeProvisioningFixture(hello: hello, transport: transport)
        defer { listener.invalidate() }
        let feed = await connection.makeSubscription(for: .dashboard(.observed))
        _ = try await feed.synchronize()
        let initialSnapshot = await feed.snapshot
        let initialCheckpoint = await feed.checkpoint
        XCTAssertEqual(initialSnapshot, .dashboard(.loading(lastGood: [])))

        await connection.disconnect()
        _ = try await feed.synchronize()
        let resumedSnapshot = await feed.snapshot
        let resumedCheckpoint = await feed.checkpoint
        let listingReads = await transport.listings
        XCTAssertEqual(resumedSnapshot, initialSnapshot)
        XCTAssertEqual(resumedCheckpoint, initialCheckpoint)
        XCTAssertEqual(listingReads, 0)
        XCTAssertEqual(hello.acceptedConnections, 2)
        await feed.close()
    }

    private func verifyInterruptedListing(edit: ((inout AppSettings) -> Void)? = nil) async throws {
        let hello = HelloGate()
        let transport = ScopedHTTP()
        let clocks = PollClocks()
        let (connection, _, listener, _) = try makeProvisioningFixture(hello: hello, transport: transport, clocks: clocks)
        defer {
            listener.invalidate()
            Task { await transport.releaseListing() }
        }
        let settings = AppSettings(
            observedRepositories: [project], dashboardPullRequestScope: .all, pollingIntervalSeconds: 60,
            repositoryNotificationSettings: [.init(repository: project, enabled: true, enabledTriggers: [.approval])]
        )
        let changes = BackendXPCSettingsChanges()
        let first = try XCTUnwrap(changes.next(BackendXPCConfiguration(settings), force: true))
        try await connection.configure(first)
        changes.acknowledge(first.id)
        let feed = await connection.makeSubscription(for: .dashboard(.observed))
        try await waitForReadyDashboard(feed, title: "Initial listing")
        try await waitUntil { await transport.notificationReads == 1 }
        let initialGeneration = try await connection.requestContext().generation

        await transport.holdListing()
        let old = Task { try await connection.refreshDashboard(.observed, afterMutation: false) }
        try await waitUntil { await transport.listingIsHeld }
        _ = try await feed.synchronize()
        let loading = await feed.snapshot
        let loadingCheckpoint = await feed.checkpoint
        guard case .dashboard(.loading(let rows)) = loading else { return XCTFail("Expected an active listing") }
        XCTAssertEqual(rows.map(\.title), ["Initial listing"])
        await connection.disconnect()
        _ = await old.result

        // Provisioning and a scheduled tick do not authorize a retry before the settings acknowledgement.
        _ = try await connection.status()
        await clocks.dashboard.wake()
        try await waitUntil { await clocks.dashboard.intervals.count == 2 }
        let readsBeforeConfigure = await transport.listings
        XCTAssertEqual(readsBeforeConfigure, 2)

        var current = settings
        edit?(&current)
        changes.record(from: settings, to: current)
        let resumed = changes.next(BackendXPCConfiguration(current), force: false) ?? first
        await transport.holdListing(title: "Resumed listing")
        try await connection.configure(resumed)
        try await waitUntil { await transport.listings == 3 }
        _ = try await feed.synchronize()
        let retained = await feed.snapshot
        let retainedCheckpoint = await feed.checkpoint
        XCTAssertEqual(retained, loading)
        XCTAssertEqual(retainedCheckpoint, loadingCheckpoint)
        let resumedGeneration = try await connection.requestContext().generation
        XCTAssertEqual(resumedGeneration, initialGeneration)
        XCTAssertEqual(hello.acceptedConnections, 2)

        try await connection.refreshDashboard(.observed, afterMutation: false)
        await transport.releaseListing()
        try await waitForReadyDashboard(feed, title: "Resumed listing")
        let listingReads = await transport.listings
        let expectedNotifications = edit == nil ? 1 : 2
        try await waitUntil { await transport.notificationReads == expectedNotifications }
        let expectedDeadlines: [Duration] = current.pollingIntervalSeconds == 60
            ? [.seconds(60), .seconds(60)] : [.seconds(60), .seconds(60), .seconds(120)]
        try await waitUntil { await clocks.dashboard.intervals.count == expectedDeadlines.count }
        let deadlines = await clocks.dashboard.intervals
        XCTAssertEqual(listingReads, 3)
        XCTAssertEqual(deadlines, expectedDeadlines)
        await feed.close()
    }

    private func waitForReadyDashboard(
        _ feed: BackendXPCSubscriptionClient, title: String, file: StaticString = #filePath, line: UInt = #line
    ) async throws {
        try await waitUntil(file: file, line: line) {
            _ = try? await feed.synchronize()
            guard case .dashboard(.ready(let rows)) = await feed.snapshot else { return false }
            return rows.map(\.title) == [title]
        }
    }

    func testChangedCategoryDoesNotResumeTheInterruptedListing() async throws {
        try await verifyInterruptedListingRetirement(replaceAccount: false)
    }

    func testReplacedAccountDoesNotResumeTheInterruptedListing() async throws {
        try await verifyInterruptedListingRetirement(replaceAccount: true)
    }

    private func verifyInterruptedListingRetirement(replaceAccount: Bool) async throws {
        let hello = HelloGate()
        let transport = ScopedHTTP()
        let (connection, broker, listener, _) = try makeProvisioningFixture(hello: hello, transport: transport)
        defer {
            listener.invalidate()
            Task { await transport.releaseListing() }
        }
        let settings = AppSettings(observedRepositories: [project], dashboardPullRequestScope: .all)
        let changes = BackendXPCSettingsChanges()
        let first = try XCTUnwrap(changes.next(BackendXPCConfiguration(settings), force: true))
        try await connection.configure(first)
        changes.acknowledge(first.id)
        let oldFeed = await connection.makeSubscription(for: .dashboard(.observed))
        try await waitForReadyDashboard(oldFeed, title: "Initial listing")
        let oldGeneration = try await connection.requestContext().generation
        await transport.holdListing()
        let old = Task { try await connection.refreshDashboard(.observed, afterMutation: false) }
        try await waitUntil { await transport.listingIsHeld }
        await connection.disconnect()
        _ = await old.result

        var current = settings
        if replaceAccount {
            let authorization = try await broker.beginAuthorization()
            try await broker.commitAuthorization(.init(
                accessToken: "fixture-token", tokenType: "Bearer", username: "replacement-fixture"
            ), using: authorization)
        } else {
            current.dashboardPullRequestScope = .reviewRequested
        }
        changes.record(from: settings, to: current)
        let replacement = changes.next(BackendXPCConfiguration(current), force: false) ?? first
        try await connection.configure(replacement)
        let feed = await connection.makeSubscription(for: .dashboard(replacement.configuration.category))
        try await waitForReadyDashboard(feed, title: "Current listing")
        await transport.releaseListing()
        let newGeneration = try await connection.requestContext().generation
        if replaceAccount {
            XCTAssertNotEqual(newGeneration.account, oldGeneration.account)
        } else {
            XCTAssertEqual(newGeneration.account, oldGeneration.account)
            XCTAssertNotEqual(newGeneration.configuration, oldGeneration.configuration)
        }
        let latestReads = await transport.listings
        XCTAssertEqual(latestReads, 3)
        XCTAssertEqual(hello.acceptedConnections, 2)
        await oldFeed.close()
        await feed.close()
    }

    func testPostMutationAndScheduledRefreshCoalesceWithTheInterruptedSlot() async throws {
        let hello = HelloGate()
        let runtime = HeldDashboardRuntime()
        let clocks = PollClocks()
        let (connection, _, listener, _) = try makeProvisioningFixture(hello: hello, clocks: clocks, runtime: runtime)
        defer {
            listener.invalidate()
            Task { await runtime.release() }
        }
        let settings = AppSettings(observedRepositories: [project], dashboardPullRequestScope: .all)
        let change = try XCTUnwrap(BackendXPCSettingsChanges().next(BackendXPCConfiguration(settings), force: true))
        try await connection.configure(change)
        try await waitUntil { await runtime.started == 1 }
        await connection.disconnect()
        try await connection.configure(change)
        try await connection.refreshDashboard(.observed, afterMutation: true)
        await clocks.dashboard.wake()
        try await waitUntil { await clocks.dashboard.intervals.count == 2 }
        let busyStarts = await runtime.started
        XCTAssertEqual(busyStarts, 1)

        await runtime.release()
        let feed = await connection.makeSubscription(for: .dashboard(.observed))
        try await waitUntil {
            _ = try? await feed.synchronize()
            return await feed.snapshot == .dashboard(.empty)
        }
        let finalStarts = await runtime.started
        XCTAssertEqual(finalStarts, 2)
        XCTAssertEqual(hello.acceptedConnections, 2)
        await feed.close()
    }

#if DEBUG
    func testSecondPhysicalLossBeforeTheResumedReadPreservesItsCheckpoint() async throws {
        let hello = HelloGate()
        let transport = ScopedHTTP()
        let gate = DashboardReadGate()
        let (connection, _, listener, service) = try makeProvisioningFixture(hello: hello, transport: transport)
        defer {
            listener.invalidate()
            Task {
                await gate.release()
                await transport.releaseListing()
            }
        }
        let settings = AppSettings(observedRepositories: [project], dashboardPullRequestScope: .all)
        let change = try XCTUnwrap(BackendXPCSettingsChanges().next(BackendXPCConfiguration(settings), force: true))
        try await connection.configure(change)
        let feed = await connection.makeSubscription(for: .dashboard(.observed))
        try await waitForReadyDashboard(feed, title: "Initial listing")
        await transport.holdListing()
        let old = Task { try await connection.refreshDashboard(.observed, afterMutation: false) }
        try await waitUntil { await transport.listingIsHeld }
        _ = try await feed.synchronize()
        let loading = await feed.snapshot
        let loadingCheckpoint = await feed.checkpoint
        await connection.disconnect()
        _ = await old.result

        await service.setDashboardReadGate { await gate.wait() }
        try await connection.configure(change)
        try await waitUntil { await gate.isHeld }
        _ = try await feed.synchronize()
        let secondSnapshot = await feed.snapshot
        let secondCheckpoint = await feed.checkpoint
        let readsWithSecondPeer = await transport.listings
        XCTAssertEqual(secondSnapshot, loading)
        XCTAssertEqual(secondCheckpoint, loadingCheckpoint)
        XCTAssertEqual(hello.acceptedConnections, 2)
        XCTAssertEqual(readsWithSecondPeer, 2)

        await connection.disconnect()
        await service.setDashboardReadGate(nil)
        try await connection.configure(change)
        await gate.release()
        try await waitForReadyDashboard(feed, title: "Current listing")
        await transport.releaseListing()
        let finalReads = await transport.listings
        let finalCheckpoint = await feed.checkpoint
        XCTAssertEqual(hello.acceptedConnections, 3)
        XCTAssertEqual(finalReads, 3)
        XCTAssertEqual(finalCheckpoint?.generation, loadingCheckpoint?.generation)
        await feed.close()
    }

    private actor DashboardReadGate {
        private var blocked: CheckedContinuation<Void, Never>?
        var isHeld: Bool { blocked != nil }

        func wait() async { await withCheckedContinuation { blocked = $0 } }

        func release() {
            blocked?.resume()
            blocked = nil
        }
    }
#endif

    private actor HeldDashboardRuntime: BackendXPCFeatureRuntime {
        private(set) var started = 0
        private var blocked: CheckedContinuation<Void, Never>?

        func read(_ operation: BackendXPCRead, generation: BackendXPCGeneration) async throws -> BackendXPCReadResult {
            throw BackendXPCFailure.unavailable
        }

        func write(_ operation: BackendXPCWrite, generation: BackendXPCGeneration) async throws -> BackendXPCWriteResult {
            throw BackendXPCFailure.unavailable
        }

        func refresh(
            _ category: BackendXPCDashboardCategory, generation: BackendXPCGeneration
        ) async throws -> BackendXPCDashboardSnapshot {
            started += 1
            if started == 1 { await withCheckedContinuation { blocked = $0 } }
            return .empty
        }

        func release() {
            blocked?.resume()
            blocked = nil
        }
    }

    private struct PollClocks: Sendable {
        let dashboard = NotificationPollingSleeper()
        let notifications = NotificationPollingSleeper()

        func sleep(_ schedule: BackendXPCState.Schedule, duration: Duration) async throws {
            let clock = schedule == .dashboard ? dashboard : notifications
            try await clock.sleep(for: duration)
        }
    }

    private func title(in controller: AppController) -> String? {
        guard case .loaded(let sections) = controller.dashboardModel.contentState else { return nil }
        return sections.flatMap(\.pullRequests).first?.title
    }

    private func waitUntil(file: StaticString = #filePath, line: UInt = #line, _ condition: () async -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(5)
        while await !condition() {
            guard ContinuousClock.now < deadline else {
                XCTFail("The scoped XPC state did not reach the expected checkpoint", file: file, line: line)
                throw URLError(.timedOut)
            }
            try await Task.sleep(for: .milliseconds(5))
        }
    }

    private actor ScopedHTTP: GitHubCoreModels.GitHubHTTPTransport {
        private struct GraphQL: Decodable {
            struct Variables: Decodable { let name: String? }
            let query: String
            let variables: Variables?
        }

        private var blockedListings: [CheckedContinuation<Void, Never>] = []
        private var blockedNotification: CheckedContinuation<Void, Never>?
        private var holdNotificationFor: String?
        private var nextHeldListingTitle: String?
        private(set) var listings = 0
        private var reviews: [String: String] = [:]
        private(set) var notificationReads = 0
        var listingIsHeld: Bool { !blockedListings.isEmpty }
        var notificationIsHeld: Bool { blockedNotification != nil }

        func holdListing(title: String = "Retired listing") { nextHeldListingTitle = title }
        func releaseListing() {
            let suspended = blockedListings
            blockedListings.removeAll()
            for listing in suspended { listing.resume() }
        }
        func holdNotification(for repository: String) { holdNotificationFor = repository }
        func releaseNotification() {
            blockedNotification?.resume()
            blockedNotification = nil
        }
        func setReview(_ review: String, for repository: String) { reviews[repository] = review }

        func data(for request: URLRequest) async throws -> (Data, URLResponse) {
            guard let url = request.url, url.host == "api.github.com", url.path == "/graphql",
                  request.value(forHTTPHeaderField: "Authorization") == "Bearer fixture-token",
                  let body = request.httpBody else { throw URLError(.unsupportedURL) }
            let query = try JSONDecoder().decode(GraphQL.self, from: body)
            let payload: Data
            if query.query.contains("NotificationPullRequests"), let name = query.variables?.name, ["project", "tools"].contains(name) {
                notificationReads += 1
                let review = reviews[name, default: "REVIEW_REQUIRED"]
                if holdNotificationFor == name {
                    holdNotificationFor = nil
                    await withCheckedContinuation { blockedNotification = $0 }
                }
                payload = Data("""
                {"data":{"repository":{"isArchived":false,"pullRequests":{"totalCount":1,"pageInfo":{"hasNextPage":false},"nodes":[
                {"number":1,"title":"Fixture PR","url":"https://github.com/fixture/\(name)/pull/1","reviewDecision":"\(review)"}
                ]}}}}
                """.utf8)
            } else if query.query.contains("search(query:") {
                listings += 1
                let title: String
                if let heldTitle = nextHeldListingTitle {
                    nextHeldListingTitle = nil
                    title = heldTitle
                    await withCheckedContinuation { blockedListings.append($0) }
                } else {
                    title = listings == 1 ? "Initial listing" : "Current listing"
                }
                payload = Data("""
                {"data":{"search":{"issueCount":1,"pageInfo":{"hasNextPage":false},"nodes":[
                {"__typename":"PullRequest","repository":{"nameWithOwner":"fixture/project"},"number":1,
                "title":"\(title)","url":"https://github.com/fixture/project/pull/1","isDraft":false,
                "updatedAt":"2026-10-10T00:00:00Z","headRefOid":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}
                ]}}}
                """.utf8)
            } else {
                throw URLError(.unsupportedURL)
            }
            return (payload, HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: nil)!)
        }
    }

    private final class PendingDelivery: LocalNotificationDelivering {
        var holdNextAuthorization = false
        private var authorization: CheckedContinuation<Void, Never>?
        private(set) var events: [RepositoryNotificationEvent] = []
        var authorizationIsHeld: Bool { authorization != nil }

        func releaseAuthorization() {
            authorization?.resume()
            authorization = nil
        }

        func authorizationStatus() async -> LocalNotificationAuthorizationStatus {
            if holdNextAuthorization {
                holdNextAuthorization = false
                await withCheckedContinuation { authorization = $0 }
            }
            return .authorized
        }

        func requestAuthorization() async throws -> LocalNotificationAuthorizationStatus { .authorized }
        func deliver(_ event: RepositoryNotificationEvent) async throws { events.append(event) }
        func deliverPreview(_ event: RepositoryNotificationEvent) async throws {}
    }
}
