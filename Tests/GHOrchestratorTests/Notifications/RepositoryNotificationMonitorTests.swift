import Foundation
import GHOrchestratorCore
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
    ) -> RepositoryNotificationMonitor {
        RepositoryNotificationMonitor(
            settingsStore: store, dataSource: source, sleeper: sleeper, delivery: delivery, authenticationState: account
        )
    }

    private func configuredStore() -> SettingsStore {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        addTeardownBlock { try? FileManager.default.removeItem(at: directory) }
        let store = SettingsStore(storageURL: directory.appendingPathComponent("settings.json"))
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
    private let status: LocalNotificationAuthorizationStatus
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

private actor NotificationPollingSleeper: DashboardSleepProviding {
    private var pending: [UUID: CheckedContinuation<Void, any Error>] = [:]
    private(set) var intervals: [Duration] = []

    var hasPendingSleep: Bool { !pending.isEmpty }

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

    private func cancel(_ id: UUID) {
        pending.removeValue(forKey: id)?.resume(throwing: CancellationError())
    }
}

private struct FixtureNotificationCredentials: GitHubCredentialSource {
    func loadSession() throws -> GitHubCore.GitHubSession? {
        .init(accessToken: "fixture-token", tokenType: "Bearer")
    }
}
