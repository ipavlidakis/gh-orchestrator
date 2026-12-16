import GitHubCoreModels
import XCTest
@testable import GHOrchestrator
import struct GHOrchestratorCore.ObservedRepository
import GitHubCore

@MainActor
final class GitHubCoreSettingsServiceTests: XCTestCase {
    func testSettingsLoadsRepositoryCatalogWorkflowJobsAndInsights() async throws {
        let service = makeService()
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        addTeardownBlock { try? FileManager.default.removeItem(at: directory) }
        let store = SettingsStore(storageURL: directory.appendingPathComponent("settings.json"))
        let model = SettingsModel(
            store: store,
            authenticationState: .authenticated(username: "octocat"),
            workflowListService: service,
            workflowJobListService: service,
            actionsInsightsService: service,
            repositoryListService: service
        )

        model.loadRepositoryCatalogIfNeeded()
        try await waitUntil { model.repositoryListState != .loading }
        XCTAssertEqual(model.repositoryListState, .loaded)
        XCTAssertEqual(model.discoveredRepositories.count, 101)
        let repository = try XCTUnwrap(model.repositories(matching: " ORBIT/APP ").first)
        XCTAssertEqual(repository, ObservedRepository(owner: "Orbit", name: "App"))
        model.configureRepository(repository)

        model.loadWorkflowNamesIfNeeded(repositoryID: repository.id)
        try await waitUntil { model.workflowListState(repositoryID: repository.id) != .loading }
        XCTAssertEqual(model.availableWorkflowNames(repositoryID: repository.id), ["CI"])
        let workflow = try XCTUnwrap(model.actionsInsightsSelectedWorkflow)
        XCTAssertEqual(workflow.id, 42)
        XCTAssertEqual(workflow.path, ".github/workflows/ci.yml")
        XCTAssertEqual(workflow.state, "active")
        XCTAssertEqual(workflow.htmlURL?.absoluteString, "https://github.com/Orbit/App/actions/workflows/ci.yml")
        XCTAssertEqual(workflow.badgeURL?.absoluteString, "https://github.com/Orbit/App/actions/workflows/ci.yml/badge.svg")

        model.loadWorkflowJobNamesIfNeeded(repositoryID: repository.id, workflow: workflow)
        try await waitUntil {
            model.workflowJobListState(repositoryID: repository.id, workflowName: workflow.name) != .loading
        }
        XCTAssertEqual(
            model.workflowJobListState(repositoryID: repository.id, workflowName: workflow.name),
            .loaded(["Build", "Test"])
        )
        XCTAssertEqual(model.actionsInsightsResolvedJobChoice, .job("Build"))

        let now = Date(timeIntervalSince1970: 1_798_718_400) // 2026-12-31 12:00 UTC
        let expectedInterval = model.actionsInsightsPeriod.dateInterval(containing: now)
        model.refreshActionsInsights(now: now)
        try await waitUntil { model.actionsInsightsState != .loading }
        guard case .loaded(let dashboard) = model.actionsInsightsState else {
            XCTFail("Expected Insights results, received \(model.actionsInsightsState)")
            return
        }
        XCTAssertEqual(dashboard.dateInterval, expectedInterval)
        XCTAssertEqual(dashboard.summary.totalCount, 1)
        XCTAssertEqual(dashboard.summary.successCount, 1)
        XCTAssertEqual(dashboard.summary.failureCount, 0)
        XCTAssertEqual(dashboard.summary.averageDurationSeconds, 60)
        XCTAssertEqual(dashboard.dataPoints.count, 1)
        XCTAssertEqual(dashboard.dataPoints.first?.successCount, 1)
        XCTAssertEqual(dashboard.dataPoints.first?.averageDurationSeconds, 60)
        XCTAssertFalse(dashboard.isWorkflowRunResultCapped)
        XCTAssertTrue(dashboard.isJobResultCapped)
    }

    func testWorkflowRequestFailureRetainsGitHubStatus() async throws {
        let service = makeService()
        let repository = ObservedRepository(owner: "Orbit", name: "Forbidden")
        do {
            _ = try await service.listWorkflows(repository: repository)
            XCTFail("Expected a workflow request failure")
        } catch GitHubCoreModels.ActionsWorkflowListError.requestFailed(let address, let message, let underlying) {
            XCTAssertEqual(address.fullName, repository.fullName)
            XCTAssertEqual(message, "Actions access denied")
            XCTAssertEqual(underlying, .requestFailed(statusCode: 403, message: message))
        }
    }

    private func makeService() -> GitHubCoreSettingsService {
        GitHubCoreSettingsService(client: GitHubClient(
            transport: SettingsFixtureTransport(),
            credentialSource: SettingsFixtureCredentials(),
            apiBaseURL: URL(string: "https://api.example.test")!,
            graphQLURL: URL(string: "https://api.example.test/graphql")!,
            now: { .distantPast }
        ))
    }

    private func waitUntil(_ condition: () -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(2)
        while !condition() {
            guard ContinuousClock.now < deadline else { throw URLError(.timedOut) }
            try await Task.sleep(for: .milliseconds(5))
        }
    }
}

struct SettingsFixtureCredentials: GitHubCredentialSource {
    func loadSession() throws -> GitHubCoreModels.GitHubSession? {
        GitHubCoreModels.GitHubSession(accessToken: "fixture-token", tokenType: "Bearer")
    }
}

struct SettingsFixtureTransport: GitHubHTTPTransport {
    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        guard let url = request.url,
              request.value(forHTTPHeaderField: "Authorization") == "Bearer fixture-token"
        else {
            throw URLError(.userAuthenticationRequired)
        }

        let query = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
        let page = query.first(where: { $0.name == "page" })?.value
        let statusCode = url.path == "/repos/Orbit/Forbidden/actions/workflows" ? 403 : 200
        let body: Data
        switch (url.path, page) {
        case ("/user/repos", "1"):
            let repositories = (1...100).map { ["full_name": "Orbit/Fixture\($0)"] }
            body = try JSONSerialization.data(withJSONObject: repositories)
        case ("/user/repos", "2"):
            body = Data(#"[{"full_name":"Orbit/App"},{"full_name":"orbit/fixture1"}]"#.utf8)
        case ("/repos/Orbit/App/actions/workflows", nil):
            body = Data("""
                {"workflows":[{
                    "id":42,"name":" CI ","path":".github/workflows/ci.yml","state":"active",
                    "html_url":"https://github.com/Orbit/App/actions/workflows/ci.yml",
                    "badge_url":"https://github.com/Orbit/App/actions/workflows/ci.yml/badge.svg"
                }]}
                """.utf8)
        case ("/repos/Orbit/App/actions/workflows/42/runs", nil):
            body = Data(#"{"workflow_runs":[{"id":7,"status":"completed"}]}"#.utf8)
        case ("/repos/Orbit/App/actions/runs/7/jobs", nil):
            body = Data(#"{"total_count":2,"jobs":[{"id":1,"name":"Build","status":"completed"}]}"#.utf8)
        case ("/repos/Orbit/App/actions/runs/7/jobs", "2"):
            body = Data(#"{"total_count":2,"jobs":[{"id":2,"name":"Test","status":"completed"}]}"#.utf8)
        case ("/repos/Orbit/App/actions/workflows/42/runs", "1"):
            body = Data("""
                {"total_count":1,"workflow_runs":[{
                    "id":7,"status":"completed","conclusion":"failure",
                    "run_started_at":"2026-12-28T12:00:00Z","updated_at":"2026-12-28T12:03:00Z"
                }]}
                """.utf8)
        case ("/repos/Orbit/App/actions/runs/7/jobs", "1"):
            body = Data("""
                {"total_count":3,"jobs":[
                    {"id":1,"name":"Build","status":"completed","conclusion":"success",
                     "started_at":"2026-12-28T12:00:00Z","completed_at":"2026-12-28T12:01:00Z"},
                    {"id":2,"name":"Test","status":"completed","conclusion":"failure",
                     "started_at":"2026-12-28T12:01:00Z","completed_at":"2026-12-28T12:03:00Z"}
                ]}
                """.utf8)
        case ("/repos/Orbit/Forbidden/actions/workflows", nil):
            body = Data(#"{"message":"Actions access denied"}"#.utf8)
        default:
            throw URLError(.resourceUnavailable)
        }

        let response = HTTPURLResponse(url: url, statusCode: statusCode, httpVersion: nil, headerFields: nil)!
        return (body, response)
    }
}
