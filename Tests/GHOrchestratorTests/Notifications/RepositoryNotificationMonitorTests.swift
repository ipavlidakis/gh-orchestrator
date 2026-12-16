import GitHubCoreModels
import Foundation
import GHOrchestratorCore
import struct GHOrchestratorCore.GitHubSession
import enum GHOrchestratorCore.ReviewStatus
import GitHubCore
import XCTest
@testable import GHOrchestrator

@MainActor
final class RepositoryNotificationMonitorTests: XCTestCase {
    private let repository = ObservedRepository(owner: "openai", name: "codex")
    private let account = GitHubAuthenticationState.authenticated(username: "octocat")

    func testLiveMonitorPollsOnlyWatchedRepositoriesAndDeliversApproval() async throws {
        let store = configuredStore()
        let transport = AppGitHubFixtureTransport([
            .init(listing(reviewDecision: "REVIEW_REQUIRED")),
            .init(listing(reviewDecision: "APPROVED"))
        ])
        let source = LiveRepositoryNotificationDataSource(client: GitHubClient(
            transport: transport, credentialSource: FixtureNotificationCredentials(),
            apiBaseURL: URL(string: "https://api.example.test")!,
            graphQLURL: URL(string: "https://api.example.test/graphql")!,
            now: { Date(timeIntervalSince1970: 0) }
        ))
        let sleeper = NotificationPollingSleeper()
        let delivery = RecordingNotificationDelivery()
        let monitor = makeMonitor(store, source, sleeper, delivery)
        defer { monitor.setAuthenticationState(.signedOut) }

        try await waitUntil { await transport.requests.count == 1 }
        XCTAssertTrue(delivery.events.isEmpty)
        try await nextPoll(sleeper)
        try await waitUntil { delivery.events.count == 1 }

        XCTAssertEqual(delivery.events.map(\.trigger), [.approval])
        XCTAssertEqual(delivery.events.map(\.repository), [repository])
        XCTAssertEqual(delivery.events.map(\.pullRequestNumber), [42])
        let requests = await transport.requests
        XCTAssertEqual(requests.map(\.httpMethod), ["POST", "POST"])
        for request in requests {
            let body = try XCTUnwrap(request.httpBody)
            let request = try JSONDecoder().decode(PollRequest.self, from: body)
            XCTAssertEqual(request.variables.owner, "openai")
            XCTAssertEqual(request.variables.name, "codex")
            XCTAssertFalse(request.query.contains("reviewThreads"))
            XCTAssertFalse(request.query.contains("checkSuites"))
        }
        let intervals = await sleeper.intervals
        XCTAssertTrue(intervals.allSatisfy { $0 == .seconds(60) })
    }

    func testConfiguringUnwatchedRepositoryPreservesNotificationBaseline() async throws {
        let store = configuredStore()
        let dataSource = SequencedNotificationDataSource([
            [snapshot(.reviewRequired)], [snapshot(.reviewRequired)], [snapshot(.approved)]
        ])
        let sleeper = NotificationPollingSleeper()
        let delivery = RecordingNotificationDelivery()
        let monitor = makeMonitor(store, dataSource, sleeper, delivery)
        defer { monitor.setAuthenticationState(.signedOut) }

        try await waitUntil { dataSource.loadCount == 1 }
        try await nextPoll(sleeper)
        try await waitUntil { dataSource.loadCount == 2 }
        SettingsModel(store: store).configureRepository(ObservedRepository(owner: "orbit", name: "insights-only"))
        try await nextPoll(sleeper)
        try await waitUntil { delivery.events.count == 1 }

        XCTAssertEqual(delivery.events.map(\.trigger), [.approval])
    }

    func testUnauthorizedNotificationsAreSuppressed() async throws {
        let source = SequencedNotificationDataSource([[snapshot(.reviewRequired)], [snapshot(.approved)]])
        let sleeper = NotificationPollingSleeper()
        let delivery = RecordingNotificationDelivery(status: .denied)
        let monitor = makeMonitor(configuredStore(), source, sleeper, delivery)
        defer { monitor.setAuthenticationState(.signedOut) }

        try await waitUntil { source.loadCount == 1 }
        try await nextPoll(sleeper)
        try await waitUntil { delivery.authorizationReturns == 1 }
        XCTAssertTrue(delivery.events.isEmpty)
    }

    func testWakePollsSameHeadChangesAndRetainsOnlyTheIncompleteRepositorySignal() async throws {
        let store = configuredStore()
        let other = try XCTUnwrap(store.settings.observedRepositories.last)
        store.settings.updateNotificationSettings(.init(
            repository: repository, enabled: true, enabledTriggers: [.approval, .newUnresolvedReviewComment, .workflowRunCompleted],
            workflowNameFilters: ["Build"]
        ))
        store.settings.updateNotificationSettings(.init(
            repository: other, enabled: true, enabledTriggers: [.approval, .newUnresolvedReviewComment]
        ))
        let transport = NotificationTransitionTransport()
        let source = LiveRepositoryNotificationDataSource(client: GitHubClient(
            transport: transport, credentialSource: FixtureNotificationCredentials(),
            apiBaseURL: URL(string: "https://api.example.test")!,
            graphQLURL: URL(string: "https://api.example.test/graphql")!,
            now: { Date(timeIntervalSince1970: 0) }
        ))
        let sleeper = NotificationPollingSleeper()
        let delivery = RecordingNotificationDelivery()
        let poller = makeMonitor(store, source, sleeper, delivery)
        try await waitUntil { !poller.isRefreshing }
        XCTAssertTrue(delivery.events.isEmpty)

        await transport.advance(to: .changed)
        try await nextPoll(sleeper)
        try await waitUntil { delivery.events.count == 4 && !poller.isRefreshing }
        let firstRepositoryTriggers = delivery.events.filter { $0.repository == repository }.map(\.trigger)
        XCTAssertEqual(Set(firstRepositoryTriggers), [.approval, .newUnresolvedReviewComment, .workflowRunCompleted])
        XCTAssertEqual(delivery.events.filter { $0.repository == other }.map(\.trigger), [.newUnresolvedReviewComment])

        await transport.advance(to: .recovered)
        try await nextPoll(sleeper)
        try await waitUntil { delivery.events.count == 5 && !poller.isRefreshing }
        XCTAssertEqual(delivery.events.last?.repository, other)
        XCTAssertEqual(delivery.events.last?.trigger, .approval)

        try await nextPoll(sleeper)
        try await waitUntil { await transport.requestCount == 12 && !poller.isRefreshing }
        XCTAssertEqual(delivery.events.count, 5)
        let sleeping = await sleeper.pendingCount
        XCTAssertEqual(sleeping, 1)
    }

    func testPermissionRecoveryAndRelaunchKeepExistingApprovalsQuiet() async throws {
        let storageURL = makeSettingsURL()
        let store = configuredStore(storageURL: storageURL)
        let source = SequencedNotificationDataSource([
            [snapshot(.reviewRequired)], [snapshot(.approved)], [snapshot(.approved)],
            [snapshot(.reviewRequired)], [snapshot(.approved)]
        ])
        let sleeper = NotificationPollingSleeper()
        let delivery = RecordingNotificationDelivery(status: .denied)
        let poller = makeMonitor(store, source, sleeper, delivery)
        try await waitUntil { source.loadCount == 1 && !poller.isRefreshing }
        try await nextPoll(sleeper)
        try await waitUntil { delivery.authorizationReturns == 1 && !poller.isRefreshing }
        delivery.status = .authorized
        for expectedReads in 3...5 {
            try await nextPoll(sleeper)
            try await waitUntil { source.loadCount == expectedReads && !poller.isRefreshing }
        }
        XCTAssertEqual(delivery.events.map(\.trigger), [.approval])
        poller.setAuthenticationState(.signedOut)
        try await waitUntil { await sleeper.pendingCount == 0 }

        let restoredStore = SettingsStore(storageURL: storageURL)
        let relaunched = makeMonitor(restoredStore, source, sleeper, delivery)
        try await waitUntil { source.loadCount == 6 && !relaunched.isRefreshing }
        XCTAssertEqual(delivery.events.count, 1)
    }

    func testRemoveAndReAddInOneTurnSeedsAQuietBaselineAndDropsPendingDelivery() async throws {
        let store = configuredStore()
        store.settings.updateNotificationSettings(.init(
            repository: repository, enabled: true, enabledTriggers: [.approval, .changesRequested]
        ))
        let original = store.settings
        let source = SequencedNotificationDataSource([
            [snapshot(.reviewRequired)], [snapshot(.approved)], [snapshot(.changesRequested)],
            [snapshot(.approved)]
        ])
        let sleeper = NotificationPollingSleeper()
        let delivery = RecordingNotificationDelivery()
        let poller = makeMonitor(store, source, sleeper, delivery)
        try await waitUntil { source.loadCount == 1 && !poller.isRefreshing }

        delivery.blockAuthorization = true
        try await nextPoll(sleeper)
        try await waitUntil { delivery.authorizationBlocked }
        SettingsModel(store: store).removeObservedRepositories(withIDs: [repository.id])
        store.settings = original
        delivery.releaseAuthorization()
        try await waitUntil { source.loadCount == 3 && !poller.isRefreshing }
        XCTAssertTrue(delivery.events.isEmpty)

        try await nextPoll(sleeper)
        try await waitUntil { delivery.events.count == 1 && !poller.isRefreshing }
        XCTAssertEqual(delivery.events.map(\.trigger), [.approval])
        XCTAssertEqual(delivery.authorizationReturns, 2)
    }

    func testProductionSignOutInvalidatesAuthorizationBeforeTheSessionUpdateReturns() async throws {
        let store = configuredStore()
        let transport = AppGitHubFixtureTransport([
            .init(listing(reviewDecision: "REVIEW_REQUIRED")),
            .init(listing(reviewDecision: "APPROVED"))
        ])
        let sleeper = NotificationPollingSleeper()
        let delivery = RecordingNotificationDelivery()
        let credentials = DelayedSignOutCredentialStore()
        defer { credentials.finishDeletion() }
        let controller = AppController(
            settingsStore: store, dataSource: MockDashboardDataSource(sections: []), sleeper: sleeper,
            dockIconVisibilityController: RecordingDockIconVisibilityController(),
            startAtLoginController: RecordingStartAtLoginController(), notificationDelivery: delivery,
            startsAutomaticUpdateChecks: false, gitHubTransport: transport,
            credentialStore: credentials,
            gitHubConfiguration: BundleGitHubOAuthConfigurationProvider(
                environment: ["GH_ORCHESTRATOR_GITHUB_CLIENT_ID": "fixture-oauth-client"]
            )
        )
        try await waitUntil {
            let requests = await transport.requests.count
            let pending = await sleeper.pendingCount
            return requests == 1 && pending == 2 && delivery.authorizationReturns == 1
        }
        delivery.blockAuthorization = true
        await sleeper.wakeAll()
        try await waitUntil { delivery.authorizationBlocked }
        controller.authController.signOut()
        delivery.releaseAuthorization()
        try await waitUntil { delivery.authorizationReturns == 2 }
        XCTAssertEqual(controller.authController.state, account)
        XCTAssertTrue(delivery.events.isEmpty)
        credentials.finishDeletion()
        try await waitUntil {
            let pending = await sleeper.pendingCount
            return controller.dashboardModel.state == .signedOut && pending == 0
        }
        XCTAssertTrue(delivery.events.isEmpty)
        let requests = await transport.requests
        XCTAssertEqual(requests.count, 2)
        XCTAssertTrue(requests.allSatisfy { $0.value(forHTTPHeaderField: "Authorization") == "Bearer fixture-token" })
    }

    func testAccountChangeWhileAuthorizationIsPendingSuppressesStaleDelivery() async throws {
        let source = SequencedNotificationDataSource([[snapshot(.reviewRequired)], [snapshot(.approved)]])
        let sleeper = NotificationPollingSleeper()
        let delivery = RecordingNotificationDelivery()
        delivery.blockAuthorization = true
        let monitor = makeMonitor(configuredStore(), source, sleeper, delivery)
        defer { monitor.setAuthenticationState(.signedOut) }

        try await waitUntil { source.loadCount == 1 }
        try await nextPoll(sleeper)
        try await waitUntil { delivery.authorizationBlocked }
        monitor.authenticationWillChange()
        // The observation callback invalidates the response before the new account is applied on the main actor.
        delivery.releaseAuthorization()
        try await waitUntil { delivery.authorizationReturns == 1 }
        XCTAssertTrue(delivery.events.isEmpty)

        monitor.setAuthenticationState(.authenticated(username: "new-account"))
        try await waitUntil { source.loadCount == 3 }
        XCTAssertTrue(delivery.events.isEmpty)
    }

    func testSettingsChangeWhileAuthorizationIsPendingSuppressesStaleDelivery() async throws {
        let store = configuredStore()
        let source = SequencedNotificationDataSource([[snapshot(.reviewRequired)], [snapshot(.approved)]])
        let sleeper = NotificationPollingSleeper()
        let delivery = RecordingNotificationDelivery()
        delivery.blockAuthorization = true
        let monitor = makeMonitor(store, source, sleeper, delivery)
        defer { monitor.setAuthenticationState(.signedOut) }

        try await waitUntil { source.loadCount == 1 }
        try await nextPoll(sleeper)
        try await waitUntil { delivery.authorizationBlocked }
        store.settings.updateNotificationSettings(.init(repository: repository, enabled: true, enabledTriggers: [.changesRequested]))
        delivery.releaseAuthorization()
        try await waitUntil { source.loadCount == 3 && delivery.authorizationReturns == 1 }
        XCTAssertTrue(delivery.events.isEmpty)
    }

    func testRemovingWatchedRepositoriesDiscardsLateDeliveryAndStopsTheirPolls() async throws {
        let store = configuredStore()
        let remaining = try XCTUnwrap(store.settings.observedRepositories.last)
        store.settings.updateNotificationSettings(.init(repository: remaining, enabled: true, enabledTriggers: [.approval]))
        let source = SequencedNotificationDataSource([[snapshot(.reviewRequired)], [snapshot(.approved)], []])
        let sleeper = NotificationPollingSleeper()
        let delivery = RecordingNotificationDelivery()
        delivery.blockAuthorization = true
        let monitor = makeMonitor(store, source, sleeper, delivery)
        defer { monitor.setAuthenticationState(.signedOut) }
        let model = SettingsModel(store: store)

        try await waitUntil { source.loadCount == 1 }
        try await nextPoll(sleeper)
        try await waitUntil { delivery.authorizationBlocked }
        model.removeObservedRepositories(withIDs: [repository.id])
        delivery.releaseAuthorization()
        try await waitUntil { source.loadCount == 3 && delivery.authorizationReturns == 1 }
        try await nextPoll(sleeper)
        try await waitUntil { source.loadCount == 4 }
        XCTAssertEqual(source.requestedRepositories, [[repository, remaining], [repository, remaining], [remaining], [remaining]])
        XCTAssertTrue(delivery.events.isEmpty)

        try await waitUntil { await sleeper.hasPendingSleep }
        model.removeObservedRepositories(withIDs: [remaining.id])
        try await waitUntil { await !sleeper.hasPendingSleep }
        XCTAssertEqual(source.loadCount, 4)
        XCTAssertTrue(delivery.events.isEmpty)
    }

    func testGenerationIsCheckedBeforeEachSend() async throws {
        let source = SequencedNotificationDataSource([[snapshot(.reviewRequired, count: 2)], [snapshot(.approved, count: 2)]])
        let sleeper = NotificationPollingSleeper()
        let delivery = RecordingNotificationDelivery()
        delivery.blockFirstSend = true
        let monitor = makeMonitor(configuredStore(), source, sleeper, delivery)
        defer { monitor.setAuthenticationState(.signedOut) }

        try await waitUntil { source.loadCount == 1 }
        try await nextPoll(sleeper)
        try await waitUntil { delivery.sendBlocked }
        monitor.setAuthenticationState(.signedOut)
        delivery.releaseSend()
        try await waitUntil { delivery.sendReturns == 1 }
        XCTAssertEqual(delivery.events.map(\.pullRequestNumber), [1])
    }

    func testNotificationResponseRouterOpensStoredTargetURL() async throws {
        var openedURLs: [URL] = []
        let router = NotificationResponseRouter { openedURLs.append($0) }
        let targetURL = URL(string: "https://github.com/openai/codex/pull/1")!
        router.route(userInfo: [LocalNotificationUserInfo.targetURLKey: targetURL.absoluteString])
        try await waitUntil { openedURLs == [targetURL] }
    }

    private func makeMonitor(
        _ store: SettingsStore, _ source: any RepositoryNotificationDataSource,
        _ sleeper: NotificationPollingSleeper, _ delivery: RecordingNotificationDelivery
    ) -> RepositoryNotificationPoller {
        let poller = RepositoryNotificationPoller(
            settings: store.settings, dataSource: source, sleeper: sleeper, authenticationState: account
        ) { events, isCurrent in
            await delivery.deliver(events, while: isCurrent)
        }
        store.addSettingsChangeHandler { [weak poller] old, new in
            poller?.settingsDidChange(from: old, to: new)
        }
        return poller
    }

    private func makeSettingsURL() -> URL {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        addTeardownBlock { try? FileManager.default.removeItem(at: directory) }
        return directory.appendingPathComponent("settings.json")
    }

    private func configuredStore(storageURL: URL? = nil) -> SettingsStore {
        let store = SettingsStore(storageURL: storageURL ?? makeSettingsURL())
        store.settings = AppSettings(
            observedRepositories: [repository, ObservedRepository(owner: "swiftlang", name: "swift")],
            pollingIntervalSeconds: 60,
            repositoryNotificationSettings: [.init(repository: repository, enabled: true, enabledTriggers: [.approval])]
        )
        return store
    }

    private func snapshot(_ reviewStatus: ReviewStatus, count: Int = 1) -> RepositoryNotificationSnapshot {
        .init(repository: repository, pullRequests: (1...count).map { number in
            .init(number: number, title: "Add notifications", url: URL(string: "https://github.com/openai/codex/pull/\(number)")!,
                  reviewStatus: reviewStatus)
        }, completeTriggers: [.approval])
    }

    private func listing(reviewDecision: String) -> String {
        """
        {"data":{"repository":{"isArchived":false,"pullRequests":{
          "totalCount":1,"pageInfo":{"hasNextPage":false},"nodes":[{
            "number":42,"title":"Fixture review","url":"https://github.com/openai/codex/pull/42","reviewDecision":"\(reviewDecision)"
          }]
        }}}}
        """
    }

    private func nextPoll(_ sleeper: NotificationPollingSleeper) async throws {
        try await waitUntil { await sleeper.hasPendingSleep }
        await sleeper.wake()
    }

    private func waitUntil(_ condition: () async -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(5)
        while !(await condition()) {
            guard ContinuousClock.now < deadline else { throw URLError(.timedOut) }
            try await Task.sleep(for: .milliseconds(5))
        }
    }

    private struct PollRequest: Decodable {
        let query: String
        let variables: Variables

        struct Variables: Decodable {
            let owner: String
            let name: String
        }
    }
}

@MainActor
private final class RecordingNotificationDelivery: LocalNotificationDelivering {
    private(set) var events: [RepositoryNotificationEvent] = []
    private(set) var authorizationReturns = 0
    private(set) var sendReturns = 0
    var status: LocalNotificationAuthorizationStatus
    private var authorization: CheckedContinuation<Void, Never>?
    private var send: CheckedContinuation<Void, Never>?
    var blockAuthorization = false
    var blockFirstSend = false

    init(status: LocalNotificationAuthorizationStatus = .authorized) { self.status = status }

    var authorizationBlocked: Bool { authorization != nil }
    var sendBlocked: Bool { send != nil }

    func authorizationStatus() async -> LocalNotificationAuthorizationStatus {
        if blockAuthorization { await withCheckedContinuation { authorization = $0 } }
        authorizationReturns += 1
        return status
    }

    func releaseAuthorization() {
        blockAuthorization = false
        authorization?.resume()
        authorization = nil
    }

    func requestAuthorization() async throws -> LocalNotificationAuthorizationStatus { status }

    func deliver(_ event: RepositoryNotificationEvent) async throws {
        events.append(event)
        if blockFirstSend && events.count == 1 { await withCheckedContinuation { send = $0 } }
        sendReturns += 1
    }

    func releaseSend() {
        send?.resume()
        send = nil
    }

    func deliverPreview(_: RepositoryNotificationEvent) async throws {}
}

@MainActor
private final class SequencedNotificationDataSource: RepositoryNotificationDataSource {
    private let responses: [[RepositoryNotificationSnapshot]]
    private(set) var requestedRepositories: [[ObservedRepository]] = []
    var loadCount: Int { requestedRepositories.count }

    init(_ responses: [[RepositoryNotificationSnapshot]]) { self.responses = responses }

    func load(_ subscriptions: [RepositoryNotificationSubscription]) async throws -> [RepositoryNotificationSnapshot] {
        defer { requestedRepositories.append(subscriptions.map(\.repository)) }
        return responses[min(loadCount, responses.count - 1)]
    }
}

actor NotificationPollingSleeper: DashboardSleepProviding {
    private var pending: [UUID: CheckedContinuation<Void, any Error>] = [:]
    private(set) var intervals: [Duration] = []

    var hasPendingSleep: Bool { !pending.isEmpty }
    var pendingCount: Int { pending.count }

    func sleep(for duration: Duration) async throws {
        let id = UUID()
        intervals.append(duration)
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { pending[id] = $0 }
        } onCancel: {
            Task { await self.cancel(id) }
        }
    }

    func wake() {
        if let id = pending.keys.first { pending.removeValue(forKey: id)?.resume() }
    }

    func wakeAll() {
        let active = pending
        pending.removeAll()
        for continuation in active.values { continuation.resume() }
    }

    private func cancel(_ id: UUID) {
        pending.removeValue(forKey: id)?.resume(throwing: CancellationError())
    }
}

private struct FixtureNotificationCredentials: GitHubCredentialSource {
    func loadSession() throws -> GitHubCoreModels.GitHubSession? {
        .init(accessToken: "fixture-token", tokenType: "Bearer")
    }
}

private final class DelayedSignOutCredentialStore: GitHubCredentialStore {
    private let ready = DispatchSemaphore(value: 0)
    private let store = AppGitHubFixtureCredentialStore(session: GitHubSession(
        accessToken: "fixture-token", tokenType: "Bearer", username: "octocat"
    ))

    func loadSession() throws -> GitHubSession? { try store.loadSession() }
    func saveSession(_ session: GitHubSession) throws { try store.saveSession(session) }

    func deleteSession() throws {
        guard ready.wait(timeout: .now() + 5) == .success else { throw URLError(.timedOut) }
        try store.deleteSession()
    }

    func finishDeletion() { ready.signal() }
}

private actor NotificationTransitionTransport: GitHubCoreModels.GitHubHTTPTransport {
    enum Phase { case baseline, changed, recovered }

    private var phase = Phase.baseline
    private(set) var requestCount = 0

    func advance(to phase: Phase) { self.phase = phase }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        let url = try XCTUnwrap(request.url)
        requestCount += 1
        let payload: String
        switch url.path {
        case "/graphql":
            let body = try XCTUnwrap(request.httpBody)
            let query = try JSONDecoder().decode(PollQuery.self, from: body)
            payload = listing(repository: "\(query.variables.owner)/\(query.variables.name)")
        case "/repos/openai/codex/actions/runs/10":
            payload = phase == .baseline
                ? #"{"id":10,"run_attempt":1,"status":"in_progress"}"#
                : #"{"id":10,"run_attempt":1,"status":"completed","conclusion":"success"}"#
        default:
            throw URLError(.unsupportedURL)
        }
        let response = try XCTUnwrap(HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: nil))
        return (Data(payload.utf8), response)
    }

    private func listing(repository: String) -> String {
        let hasActions = repository == "openai/codex"
        let partial = !hasActions && phase == .changed
        let reviewDecision = switch phase {
        case .baseline: #""REVIEW_REQUIRED""#
        case .changed, .recovered: partial ? "null" : #""APPROVED""#
        }
        let comment = """
        {"url":"https://github.com/\(repository)/pull/42#discussion_r1","bodyText":"Review comment",
         "createdAt":"2026-12-01T10:00:00Z","author":{"login":"reviewer"}}
        """
        let thread = """
        {"id":"thread-1","path":"File.swift","isResolved":false,"isOutdated":false,"comments":\(connection([comment]))}
        """
        let threads = connection(phase == .baseline ? [] : [thread])
        let suites = connection([
            #"{"id":"suite-10","status":"COMPLETED","workflowRun":{"resourcePath":"/openai/codex/actions/runs/10","workflow":{"name":"Build"}}}"#
        ])
        let actions = hasActions ? """
        ,"commits":{"nodes":[{"commit":{"oid":"same-head","checkSuites":\(suites)}}]}
        """ : ""
        let pullRequest = """
        {"number":42,"title":"Fixture PR","url":"https://github.com/\(repository)/pull/42","headRefOid":"same-head",
         "reviewDecision":\(reviewDecision),"reviewThreads":\(threads)\(actions)}
        """
        let error = partial ? """
        ,"errors":[{"type":"FORBIDDEN","path":["repository","pullRequests","nodes",0,"reviewDecision"],"message":"Review decision unavailable"}]
        """ : ""
        return """
        {"data":{"repository":{"isArchived":false,"pullRequests":\(connection([pullRequest]))}}\(error)}
        """
    }

    private func connection(_ nodes: [String]) -> String {
        """
        {"totalCount":\(nodes.count),"pageInfo":{"hasNextPage":false},"nodes":[\(nodes.joined(separator: ","))]}
        """
    }

    private struct PollQuery: Decodable {
        let variables: Variables

        struct Variables: Decodable {
            let owner: String
            let name: String
        }
    }
}
