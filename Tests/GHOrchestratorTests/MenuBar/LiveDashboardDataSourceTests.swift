import Foundation
import XCTest
@testable import GHOrchestrator
import GHOrchestratorCore
import GitHubCore

@MainActor
final class LiveDashboardDataSourceTests: XCTestCase {
    func testDashboardDefersChecksJobsAndCommentsAndRerunsThroughGitHubCore() async throws {
        let transport = AppGitHubFixtureTransport([
            .init(dashboardSearchFixture(verdict: "PENDING", reviewDecision: "REVIEW_REQUIRED")),
            .init(commentsFixture),
            .init("", status: 404), .init("", status: 404),
            .init(fallbackFixture),
            .init(jobsFixture),
            .init(headFixture),
            .init(headFixture),
            .init("", status: 201),
            .init(dashboardSearchFixture(verdict: "SUCCESS", reviewDecision: "APPROVED")),
        ])
        let store = makeSettingsStore(AppSettings(
            dashboardPullRequestScope: .reviewRequested,
            graphQLSearchResultLimit: 7,
            graphQLReviewThreadLimit: 8,
            graphQLReviewThreadCommentLimit: 4,
            graphQLCheckContextLimit: 9
        ))
        let model = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: makeDataSource(transport: transport),
            sleeper: DashboardFixturePollingSleeper(delay: nil),
            authenticationState: .authenticated(username: "octocat")
        )
        try await waitUntil { model.lastRefreshedAt != nil }
        guard case .loaded(let sections) = model.contentState else {
            return XCTFail("Expected a loaded dashboard with a discovered repository")
        }

        XCTAssertEqual(sections.map(\.repository), [repository])
        let pullRequest = try XCTUnwrap(sections.first?.pullRequests.first)
        XCTAssertEqual(pullRequest.id, "openai/codex#42")
        XCTAssertEqual(pullRequest.authorLogin, "octocat")
        XCTAssertEqual(pullRequest.reviewStatus, .reviewRequired)
        XCTAssertEqual(pullRequest.mergeable, .mergeable)
        XCTAssertEqual(pullRequest.checkRollupState, .pending)
        XCTAssertFalse(pullRequest.isReadyToMerge)
        XCTAssertTrue(pullRequest.workflowRuns.isEmpty)
        XCTAssertTrue(pullRequest.unresolvedReviewComments.isEmpty)
        XCTAssertTrue(model.usesOnDemandDetails(for: pullRequest.id))
        XCTAssertEqual(model.checkDetails(for: pullRequest.id), .unloaded)
        XCTAssertEqual(model.commentDetails(for: pullRequest.id), .unloaded)

        let initialRequests = await transport.requests
        XCTAssertEqual(initialRequests.count, 1)
        let search = try searchPayload(from: XCTUnwrap(initialRequests.first))
        XCTAssertEqual(search.variables.searchQuery, "is:pr is:open review-requested:@me archived:false sort:updated-desc")
        XCTAssertTrue(search.query.contains("first: 7, after: $cursor"))
        XCTAssertTrue(search.query.contains("commits(last: 1)"))
        XCTAssertFalse(search.query.contains("contexts("))
        XCTAssertFalse(search.query.contains("reviewThreads"))

        model.toggleCommentsExpansion(for: pullRequest.id)
        try await waitUntil { model.commentDetails(for: pullRequest.id).value != nil }
        let comments = try XCTUnwrap(model.commentDetails(for: pullRequest.id).value)
        XCTAssertEqual(comments.threadCount, 1)
        XCTAssertEqual(comments.comments.first?.bodyText, "Check this path")
        XCTAssertEqual(comments.comments.first?.filePath, "Sources/File.swift")
        let withComments = await transport.requests
        let commentQuery = try detailQuery(from: XCTUnwrap(withComments.last))
        XCTAssertTrue(commentQuery.contains("reviewThreads(first: 8)"))
        XCTAssertTrue(commentQuery.contains("comments(last: 4)"))

        model.toggleChecksExpansion(for: pullRequest.id)
        try await waitUntil { model.checkDetails(for: pullRequest.id).value != nil }
        let detail = try XCTUnwrap(model.checkDetails(for: pullRequest.id).value)
        XCTAssertEqual(detail.externalChecks.first?.summary, "Preview failed")
        XCTAssertEqual(detail.externalChecks.first?.detailsURL?.host, "preview.example")
        let run = try XCTUnwrap(detail.workflowRuns.first)
        XCTAssertEqual(run.name, "CI")
        XCTAssertEqual(run.status, "completed")
        let job = try XCTUnwrap(run.jobs.first)
        XCTAssertEqual(job.id, 21)
        XCTAssertEqual(job.conclusion, "failure")
        XCTAssertEqual(job.steps.first?.detailsURL?.fragment, "step:2:1")
        let withChecks = await transport.requests
        XCTAssertTrue(try withChecks.filter { $0.url?.path == "/graphql" }.map(detailQuery).contains { $0.contains("contexts(first: 9)") })

        model.retryWorkflowJob(repository: pullRequest.repository, jobID: job.id)
        try await waitUntil {
            guard case .loaded(let sections) = model.state else { return false }
            return sections.first?.pullRequests.first?.isReadyToMerge == true
        }
        XCTAssertFalse(model.isRetryingJob(job.id))
        XCTAssertNil(model.retryErrorMessage(for: job.id))
        let requests = await transport.requests
        XCTAssertEqual(requests.filter { $0.url?.path.hasSuffix("/rerun") == true }.map { $0.url?.path }, [
            "/api/v3/repos/openai/codex/actions/jobs/21/rerun",
        ])
        XCTAssertTrue(requests.allSatisfy { $0.value(forHTTPHeaderField: "Authorization") == "Bearer fixture-token" })
    }

    func testNotificationMonitorLoadsOnlyWatchedRepositoriesAndDeliversApproval() async throws {
        let unwatched = ObservedRepository(owner: "swiftlang", name: "swift")
        let store = makeSettingsStore(AppSettings(
            observedRepositories: [repository, unwatched],
            repositoryNotificationSettings: [
                RepositoryNotificationSettings(repository: repository, enabled: true, enabledTriggers: [.approval])
            ]
        ))
        let transport = AppGitHubFixtureTransport([
            .init(searchFixture(reviewDecision: "REVIEW_REQUIRED")),
            .init(jobsFixture),
            .init(searchFixture(reviewDecision: "APPROVED"))
        ])
        let delivery = DashboardFixtureNotificationDelivery()
        let monitor = RepositoryNotificationMonitor(
            settingsStore: store,
            dataSource: makeDataSource(transport: transport),
            sleeper: DashboardFixturePollingSleeper(delay: .milliseconds(25)),
            delivery: delivery,
            authenticationState: .authenticated(username: "octocat")
        )
        defer { monitor.setAuthenticationState(.signedOut) }

        try await waitUntil { !delivery.events.isEmpty }
        XCTAssertEqual(delivery.events.map(\.trigger), [.approval])
        XCTAssertEqual(delivery.events.first?.repository, repository)
        XCTAssertEqual(delivery.events.first?.pullRequestNumber, 42)

        let requests = await transport.requests
        XCTAssertEqual(requests.first(where: { $0.httpMethod == "GET" })?.url?.path, "/api/v3/repos/openai/codex/actions/runs/99/jobs")
        let searches = try requests.filter { $0.url?.path == "/graphql" }.map(searchPayload)
        XCTAssertGreaterThanOrEqual(searches.count, 2)
        XCTAssertTrue(searches.allSatisfy {
            $0.variables.searchQuery == "is:pr is:open repo:openai/codex archived:false sort:updated-desc"
        })
    }

    func testDashboardShowsAvailablePullRequestsAndAccessWarning() async throws {
        let warning = "This organization uses an IP allowlist."
        let search = try partialSearchFixture(warning: warning)
        let transport = AppGitHubFixtureTransport([
            .init(search),
            .init(dashboardSearchFixture(verdict: "SUCCESS", reviewDecision: "APPROVED")),
        ])
        let model = MenuBarDashboardModel(
            settingsStore: makeSettingsStore(AppSettings()),
            dataSource: makeDataSource(transport: transport),
            sleeper: DashboardFixturePollingSleeper(delay: nil),
            authenticationState: .authenticated(username: "octocat")
        )

        try await waitUntil { model.lastRefreshedAt != nil }
        guard case .loaded(let sections) = model.contentState else {
            return XCTFail("Expected the accessible pull request")
        }
        XCTAssertEqual(sections.first?.pullRequests.map(\.number), [42])
        XCTAssertEqual(model.accessWarningMessage, warning)
        XCTAssertEqual(model.attentionCount, 1)
        XCTAssertEqual(sections.first?.pullRequests.first?.isReadyToMerge, false)
        XCTAssertNil(model.refreshWarningMessage)
        XCTAssertFalse(model.areDashboardFiltersDisabled)

        model.refresh()
        try await waitUntil { model.accessWarningMessage == nil }
        XCTAssertNil(model.refreshWarningMessage)
    }

    func testRerunPreservesTypedPermissionFailureAndCancellation() async throws {
        let denied = AppGitHubFixtureTransport([
            .init(#"{"message":"Resource not accessible"}"#, status: 403)
        ])
        do {
            try await makeDataSource(transport: denied).rerunWorkflowJob(repository: repository, jobID: 21)
            XCTFail("Expected a typed rerun failure")
        } catch let error as GitHubCore.ActionsJobRetryError {
            let address = try XCTUnwrap(repository.gitHubRepository)
            guard case .rerunFailed(let rejectedRepository, 21, let message, let underlying) = error else {
                return XCTFail("Unexpected rerun failure: \(error)")
            }
            XCTAssertEqual(rejectedRepository, address)
            XCTAssertTrue(message.contains("GitHub denied the retry request"))
            XCTAssertEqual(underlying, .requestFailed(statusCode: 403, message: "Resource not accessible"))
        }

        do {
            try await makeDataSource(transport: DashboardCancelledTransport()).rerunWorkflowJob(repository: repository, jobID: 21)
            XCTFail("Expected cancellation to propagate")
        } catch is CancellationError {}
    }

    private let repository = ObservedRepository(owner: "openai", name: "codex")

    private func makeDataSource(transport: any GitHubCore.GitHubHTTPTransport) -> LiveDashboardDataSource {
        LiveDashboardDataSource(client: GitHubClient(
            transport: transport,
            credentialSource: DashboardFixtureCredentials(),
            apiBaseURL: URL(string: "https://enterprise.example/api/v3")!,
            graphQLURL: URL(string: "https://enterprise.example/graphql")!,
            now: { Date(timeIntervalSince1970: 0) }
        ))
    }

    private func makeSettingsStore(_ settings: AppSettings) -> SettingsStore {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        addTeardownBlock { try? FileManager.default.removeItem(at: directory) }
        let store = SettingsStore(storageURL: directory.appendingPathComponent("settings.json"))
        store.settings = settings
        return store
    }

    private func waitUntil(_ condition: () -> Bool) async throws {
        let clock = ContinuousClock()
        let deadline = clock.now + .seconds(5)
        while !condition() && clock.now < deadline {
            try await Task.sleep(for: .milliseconds(5))
        }
        XCTAssertTrue(condition(), "The fixture request did not complete")
    }

    private func searchPayload(from request: URLRequest) throws -> SearchPayload {
        try JSONDecoder().decode(SearchPayload.self, from: XCTUnwrap(request.httpBody))
    }

    private struct SearchPayload: Decodable {
        let query: String
        let variables: Variables

        struct Variables: Decodable {
            let searchQuery: String
        }
    }

    private func searchFixture(reviewDecision: String) -> String {
        """
        {"data":{"search":{"issueCount":1,"pageInfo":{"hasNextPage":false},"nodes":[{
          "__typename":"PullRequest","repository":{"nameWithOwner":"openai/codex"},
          "number":42,"title":"Keep rich dashboard results","url":"https://github.com/openai/codex/pull/42",
          "author":{"login":"octocat"},"isDraft":false,"createdAt":"2026-12-01T10:00:00Z",
          "updatedAt":"2026-12-02T10:00:00Z","reviewDecision":"\(reviewDecision)","mergeable":"MERGEABLE",
          "reviewThreads":{"nodes":[{
            "isResolved":false,"isOutdated":false,"path":"Sources/File.swift","comments":{"nodes":[{
              "url":"https://github.com/openai/codex/pull/42#discussion_r123",
              "bodyText":"Check this path","author":{"login":"reviewer"}
            }]}
          }]},
          "statusCheckRollup":{"state":"FAILURE","contexts":{"nodes":[
            {"__typename":"StatusContext","context":"Preview","state":"SUCCESS","description":"Preview deployed"},
            {"__typename":"CheckRun","name":"Tests","status":"COMPLETED","conclusion":"FAILURE",
              "completedAt":"2026-12-02T09:00:00Z","checkSuite":{"app":{"name":"GitHub Actions","slug":"github-actions"},
              "workflowRun":{"databaseId":99,"workflow":{"name":"CI"}}}}
          ]}}
        }]}}}
        """
    }

    private func partialSearchFixture(warning: String) throws -> String {
        let fixture = Data(dashboardSearchFixture(verdict: "FAILURE", reviewDecision: "APPROVED").utf8)
        var envelope = try XCTUnwrap(JSONSerialization.jsonObject(with: fixture) as? [String: Any])
        var data = try XCTUnwrap(envelope["data"] as? [String: Any])
        var search = try XCTUnwrap(data["search"] as? [String: Any])
        let nodes = try XCTUnwrap(search["nodes"] as? [Any])
        search["nodes"] = [NSNull()] + nodes
        search["issueCount"] = 2
        data["search"] = search
        envelope["data"] = data
        envelope["errors"] = [["type": "FORBIDDEN", "path": ["search", "nodes", 0], "message": warning]]
        return String(decoding: try JSONSerialization.data(withJSONObject: envelope), as: UTF8.self)
    }

    private var head: String { String(repeating: "a", count: 40) }

    private func detailQuery(from request: URLRequest) throws -> String {
        struct Payload: Decodable { let query: String }
        return try JSONDecoder().decode(Payload.self, from: XCTUnwrap(request.httpBody)).query
    }

    private func dashboardSearchFixture(verdict: String, reviewDecision: String) -> String {
        """
        {"data":{"search":{"issueCount":1,"pageInfo":{"hasNextPage":false},"nodes":[{
          "__typename":"PullRequest","repository":{"nameWithOwner":"openai/codex"},
          "number":42,"title":"Dashboard row","url":"https://github.com/openai/codex/pull/42",
          "author":{"login":"octocat"},"isDraft":false,"createdAt":"2026-12-01T10:00:00Z",
          "updatedAt":"2026-12-02T10:00:00Z","reviewDecision":"\(reviewDecision)","mergeable":"MERGEABLE",
          "headRefOid":"\(head)","commits":{"nodes":[{"commit":{"oid":"\(head)","statusCheckRollup":{"state":"\(verdict)"}}}]}
        }]}}}
        """
    }

    private var headFixture: String {
        #"{"data":{"repository":{"pullRequest":{"headRefOid":"\#(head)"}}}}"#
    }

    private var commentsFixture: String {
        """
        {"data":{"repository":{"pullRequest":{"headRefOid":"\(head)",
          "reviewThreads":{"nodes":[{
            "isResolved":false,"isOutdated":false,"path":"Sources/File.swift","comments":{"nodes":[{
              "url":"https://github.com/openai/codex/pull/42#discussion_r123",
              "bodyText":"Check this path","author":{"login":"reviewer"}
            }]}
          }]}
        }}}}
        """
    }

    private var fallbackFixture: String {
        """
        {"data":{"repository":{"pullRequest":{"headRefOid":"\(head)","statusCheckRollup":{"contexts":{"nodes":[
            {"__typename":"StatusContext","context":"Preview","state":"FAILURE","description":"Preview failed",
             "targetUrl":"https://preview.example"},
            {"__typename":"CheckRun","name":"Tests","status":"COMPLETED","conclusion":"FAILURE",
              "checkSuite":{"app":{"name":"GitHub Actions","slug":"github-actions"},
              "workflowRun":{"databaseId":99,"workflow":{"name":"CI"}}}}
          ]}}}}}}
        """
    }

    private let jobsFixture = """
        {"total_count":1,"jobs":[{
          "id":21,"name":"Tests","status":"completed","conclusion":"failure",
          "html_url":"https://github.com/openai/codex/actions/runs/99/job/21",
          "steps":[{"number":2,"name":"Run tests","status":"completed","conclusion":"failure"}]
        }]}
        """
}

private struct DashboardCancelledTransport: GitHubCore.GitHubHTTPTransport {
    func data(for _: URLRequest) async throws -> (Data, URLResponse) {
        throw CancellationError()
    }
}

private struct DashboardFixtureCredentials: GitHubCore.GitHubCredentialSource {
    func loadSession() throws -> GitHubCore.GitHubSession? {
        GitHubCore.GitHubSession(accessToken: "fixture-token", tokenType: "Bearer")
    }
}

private struct DashboardFixturePollingSleeper: DashboardSleepProviding {
    let delay: Duration?

    func sleep(for _: Duration) async throws {
        guard let delay else { throw CancellationError() }
        try await Task.sleep(for: delay)
    }
}

@MainActor
private final class DashboardFixtureNotificationDelivery: LocalNotificationDelivering {
    private(set) var events: [RepositoryNotificationEvent] = []

    func authorizationStatus() async -> LocalNotificationAuthorizationStatus { .authorized }
    func requestAuthorization() async throws -> LocalNotificationAuthorizationStatus { .authorized }
    func deliver(_ event: RepositoryNotificationEvent) async throws { events.append(event) }
    func deliverPreview(_: RepositoryNotificationEvent) async throws {}
}
