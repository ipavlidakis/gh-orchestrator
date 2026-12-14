import Foundation
import GHOrchestratorCore
import struct GHOrchestratorCore.PullRequestItem
import GitHubCore
import XCTest
@testable import GHOrchestrator

@MainActor
final class GitHubRequestBaselineTests: XCTestCase {
    func testFixtureWorkload() async throws {
        let transport = try GitHubRequestBaselineTransport()
        let recorder = Recorder()
        let client = GitHubClient(
            transport: transport,
            credentialSource: FixtureCredentials(),
            apiBaseURL: URL(string: "https://api.example.test")!,
            graphQLURL: URL(string: "https://api.example.test/graphql")!,
            now: { Date(timeIntervalSince1970: 1_791_590_400) },
            metricsRecorder: recorder,
            readPolicy: .standard
        )
        let repository = ObservedRepository(owner: "fixture", name: "project")
        let settings = AppSettings(
            observedRepositories: [repository],
            graphQLSearchResultLimit: 50,
            repositoryNotificationSettings: [
                RepositoryNotificationSettings(repository: repository, enabled: true, enabledTriggers: [.approval])
            ]
        )
        let source = LiveDashboardDataSource(client: client)
        try await measureDashboard(source: source, settings: settings, recorder: recorder)
        try await measureNotifications(
            source: LiveRepositoryNotificationDataSource(client: client), settings: settings,
            transport: transport, recorder: recorder
        )
        try await measureViewer(client: client, recorder: recorder)
    }

    private func measureDashboard(
        source: LiveDashboardDataSource,
        settings: AppSettings,
        recorder: Recorder
    ) async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let store = SettingsStore(storageURL: directory.appendingPathComponent("settings.json"))
        store.settings = settings

        let coldStart = ContinuousClock.now
        let model = MenuBarDashboardModel(
            settingsStore: store, dataSource: source, sleeper: NoPolling(),
            authenticationState: .authenticated(username: "fixture")
        )
        try await waitUntil { !model.isRefreshing }
        let coldRows = try dashboardRows(in: model)
        XCTAssertTrue(coldRows.allSatisfy { $0.workflowRuns.isEmpty && $0.unresolvedReviewComments.isEmpty })
        let coldReady = ContinuousClock.now
        try await recorder.emit("dashboardCold", start: coldStart, end: coldReady, contentReady: coldReady)

        let warmStart = ContinuousClock.now
        model.refresh()
        try await waitUntil { !model.isRefreshing }
        let rows = try dashboardRows(in: model)
        let warmReady = ContinuousClock.now
        try await recorder.emit("dashboardWarm", start: warmStart, end: warmReady, contentReady: warmReady)

        let row = try XCTUnwrap(rows.first { $0.number == 1 })
        let expansionStart = ContinuousClock.now
        model.toggleChecksExpansion(for: row.id)
        XCTAssertTrue(model.expandedChecksPullRequestIDs.contains(row.id))
        try await waitUntil { model.checkDetails(for: row.id).value != nil }
        XCTAssertEqual(model.checkDetails(for: row.id).value?.workflowRuns.first { $0.id == 10 }?.jobs.count, 31)
        let expansionReady = ContinuousClock.now
        try await recorder.emit("actionsExpanded", start: expansionStart, end: expansionReady, contentReady: expansionReady)

        model.toggleChecksExpansion(for: row.id)
        let reexpandStart = ContinuousClock.now
        model.toggleChecksExpansion(for: row.id)
        try await waitUntil { model.checkDetails(for: row.id).value != nil }
        let reexpandReady = ContinuousClock.now
        try await recorder.emit("actionsReexpanded", start: reexpandStart, end: reexpandReady, contentReady: reexpandReady)

        let commentsStart = ContinuousClock.now
        model.toggleCommentsExpansion(for: row.id)
        try await waitUntil { model.commentDetails(for: row.id).value != nil }
        XCTAssertEqual(model.commentDetails(for: row.id).value?.comments.count, 1)
        let commentsReady = ContinuousClock.now
        try await recorder.emit("dashboardCommentsExpanded", start: commentsStart, end: commentsReady, contentReady: commentsReady)
    }

    private func dashboardRows(in model: MenuBarDashboardModel) throws -> [PullRequestItem] {
        guard case .loaded(let sections) = model.contentState else {
            XCTFail("Expected loaded fixture dashboard rows.")
            throw URLError(.badServerResponse)
        }
        XCTAssertNil(model.refreshWarningMessage)
        XCTAssertNil(model.accessWarningMessage)
        let rows = sections.flatMap(\.pullRequests)
        XCTAssertEqual(rows.count, 100)
        return rows
    }

    private func measureNotifications(
        source: LiveRepositoryNotificationDataSource,
        settings: AppSettings,
        transport: GitHubRequestBaselineTransport,
        recorder: Recorder
    ) async throws {
        let subscriptions = RepositoryNotificationSubscription.enabled(in: settings)
        let evaluator = RepositoryNotificationEventEvaluator()
        let seed = try await source.load(subscriptions)
        XCTAssertEqual(seed.first?.pullRequests.count, 100)
        XCTAssertEqual(seed.first?.completeTriggers, [.approval])
        let baseline = evaluator.evaluate(
            previousBaseline: nil, snapshots: seed, settings: settings.repositoryNotificationSettings
        ).baseline
        await recorder.discardRequests()

        let quietStart = ContinuousClock.now
        let quietSnapshots = try await source.load(subscriptions)
        let quiet = evaluator.evaluate(
            previousBaseline: baseline, snapshots: quietSnapshots, settings: settings.repositoryNotificationSettings
        )
        let quietEnd = ContinuousClock.now
        XCTAssertEqual(quietSnapshots.first?.completeTriggers, [.approval])
        XCTAssertTrue(quiet.events.isEmpty)
        try await recorder.emit("notificationsQuiet", start: quietStart, end: quietEnd)

        await transport.approveFirstPullRequest()
        let changedStart = ContinuousClock.now
        let changedSnapshots = try await source.load(subscriptions)
        let changed = evaluator.evaluate(
            previousBaseline: quiet.baseline, snapshots: changedSnapshots, settings: settings.repositoryNotificationSettings
        )
        let changedEnd = ContinuousClock.now
        XCTAssertEqual(changed.events.map(\.trigger), [.approval])
        XCTAssertEqual(changed.events.map(\.pullRequestNumber), [1])
        try await recorder.emit("notificationsChanged", start: changedStart, end: changedEnd)
    }

    private func measureViewer(client: GitHubClient, recorder: Recorder) async throws {
        let address = try XCTUnwrap(PullRequestAddress(
            url: URL(string: "https://github.com/fixture/project/pull/1")!, host: "github.com"
        ))
        let model = PRViewerModel(address: address, service: GitHubCorePullRequestDetailService(client: client))
        let diff = try XCTUnwrap(model.diffs)
        defer { model.cancel() }

        let conversationStart = ContinuousClock.now
        model.refresh()
        try await waitUntil { model.loading.isEmpty }
        let conversationReady = ContinuousClock.now
        XCTAssertNotNil(model.summary)
        XCTAssertEqual(model.activity.count, 1)
        XCTAssertEqual(model.threads.count, 1)
        XCTAssertTrue(model.errors.isEmpty)
        XCTAssertFalse(diff.started)
        try await recorder.emit(
            "conversationOpen", start: conversationStart, end: conversationReady, contentReady: conversationReady
        )

        let checksStart = ContinuousClock.now
        model.loadChecks()
        try await waitUntil { model.loading.isEmpty }
        let checksReady = ContinuousClock.now
        XCTAssertEqual(model.checks.count, 2)
        XCTAssertTrue(model.errors.isEmpty)
        try await recorder.emit("viewerChecksNext", start: checksStart, end: checksReady)

        let filesStart = ContinuousClock.now
        model.showsDiffs = true
        try await waitUntil { diff.selectedPatch != nil || !diff.loading }
        let filesReady = ContinuousClock.now
        XCTAssertNotNil(diff.selectedPatch)
        try await waitUntil { !diff.loading }
        XCTAssertEqual(diff.files.count, 101)
        XCTAssertEqual(diff.patches.count, 101)
        XCTAssertTrue(diff.errors.isEmpty)
        let filesLoadEnd = ContinuousClock.now
        try await recorder.emit("filesAfterConversation", start: filesStart, end: filesLoadEnd, contentReady: filesReady)

        model.showsDiffs = false
        let refreshStart = ContinuousClock.now
        model.refreshCurrentSection()
        XCTAssertEqual(model.activity.count, 1)
        XCTAssertEqual(model.checks.count, 2)
        try await waitUntil { model.loading.isEmpty }
        let refreshReady = ContinuousClock.now
        XCTAssertFalse(diff.loading)
        XCTAssertTrue(model.errors.isEmpty)
        try await recorder.emit("conversationRefreshAfterFiles", start: refreshStart, end: refreshReady)
    }

    private func waitUntil(_ condition: () -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(5)
        while !condition() {
            guard ContinuousClock.now < deadline else { throw URLError(.timedOut) }
            try await Task.sleep(for: .milliseconds(1))
        }
    }

    private struct FixtureCredentials: GitHubCredentialSource {
        func loadSession() throws -> GitHubCore.GitHubSession? {
            GitHubCore.GitHubSession(accessToken: "fixture-token", tokenType: "Bearer")
        }
    }

    private struct NoPolling: DashboardSleepProviding {
        func sleep(for _: Duration) async throws { throw CancellationError() }
    }

    private actor Recorder: GitHubCore.GitHubRequestMetricsRecording {
        private var requests: [GitHubCore.GitHubRequestRecord] = []

        func record(_ request: GitHubCore.GitHubRequestRecord) async {
            requests.append(request)
        }

        func discardRequests() {
            requests.removeAll()
        }

        func emit(
            _ scenario: String, start: ContinuousClock.Instant, end: ContinuousClock.Instant,
            contentReady: ContinuousClock.Instant? = nil
        ) throws {
            let metrics = try requests.map { try RequestMetrics($0) }
            let sample = Sample(
                scenario: scenario,
                elapsedMs: Self.milliseconds(start.duration(to: end)),
                contentReadyMs: contentReady.map { Self.milliseconds(start.duration(to: $0)) },
                httpRequestCount: metrics.count,
                decodedResponseBytes: metrics.reduce(0) { $0 + $1.decodedResponseBytes },
                summedTransportMs: metrics.reduce(0) { $0 + $1.transportMs },
                requests: metrics
            )
            let encoder = JSONEncoder()
            encoder.outputFormatting = .sortedKeys
            let json = String(decoding: try encoder.encode(sample), as: UTF8.self)
            print("GITHUB_REQUEST_BASELINE \(json)")
            discardRequests()
        }

        private struct Sample: Encodable {
            let scenario: String
            let elapsedMs: Double
            let contentReadyMs: Double?
            let httpRequestCount: Int
            let decodedResponseBytes: Int
            let summedTransportMs: Double
            let requests: [RequestMetrics]
        }

        /// Export only these fixture fields. GitHubRequestRecord also contains local log metadata.
        private struct RequestMetrics: Encodable {
            let operation: String
            let statusCode: Int
            let decodedResponseBytes: Int
            let transportMs: Double
            let quota: Quota

            init(_ record: GitHubCore.GitHubRequestRecord) throws {
                operation = try XCTUnwrap(record.operation)
                statusCode = try XCTUnwrap(record.statusCode)
                decodedResponseBytes = try XCTUnwrap(record.decodedResponseBytes)
                let duration = try XCTUnwrap(record.transportDuration)
                transportMs = Recorder.milliseconds(duration)
                quota = try Quota(XCTUnwrap(record.rateLimit))
                XCTAssertTrue([200, 304].contains(statusCode))
                if statusCode == 304 { XCTAssertEqual(decodedResponseBytes, 0) }
                XCTAssertGreaterThanOrEqual(duration, .milliseconds(4))
            }
        }

        private struct Quota: Encodable {
            let resource: String
            let unit: String
            let limit: Int
            let remaining: Int
            let used: Int
            let resetEpochSeconds: Int

            init(_ rateLimit: GitHubCore.GitHubRateLimitStatus) {
                resource = rateLimit.resource
                unit = resource == "graphql" ? "points" : "requests"
                limit = rateLimit.limit
                remaining = rateLimit.remaining
                used = rateLimit.used
                resetEpochSeconds = Int(rateLimit.resetDate.timeIntervalSince1970)
            }
        }

        private static func milliseconds(_ duration: Duration) -> Double {
            let parts = duration.components
            return Double(parts.seconds) * 1_000 + Double(parts.attoseconds) / 1e15
        }
    }
}
