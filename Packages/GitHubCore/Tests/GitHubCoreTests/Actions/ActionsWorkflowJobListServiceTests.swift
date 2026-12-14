import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import XCTest
@testable import GitHubCore

final class ActionsWorkflowJobListServiceTests: XCTestCase {
    private let support = ActionsTestSupport()

    func testListJobNamesAggregatesRecentWorkflowRunJobs() async throws {
        let transport = RoutingActionsHTTPTransport { [support] request in
            switch request.url?.path {
            case "/repos/cli/cli/actions/workflows/10/runs":
                return support.fixture(named: "workflow_runs")
            case "/repos/cli/cli/actions/runs/321/jobs":
                return support.fixture(named: "completed_jobs")
            case "/repos/cli/cli/actions/runs/555/jobs":
                return support.fixture(named: "queued_jobs")
            default:
                throw StubActionsTransportError.noQueuedResponse
            }
        }
        let client = support.makeClient(
            transport: transport
        )
        let service = ActionsWorkflowJobListService(client: client, runSampleLimit: 5)

        let jobNames = try await service.listJobNames(
            repository: support.repository,
            workflow: ActionsWorkflowItem(id: 10, name: "CI", path: ".github/workflows/ci.yml", state: "active")
        )
        let requests = await transport.recordedRequests()

        XCTAssertEqual(
            requests.compactMap { $0.url?.absoluteString }.sorted(),
            [
                "https://actions-api.example.test/repos/cli/cli/actions/runs/321/jobs",
                "https://actions-api.example.test/repos/cli/cli/actions/runs/555/jobs",
                "https://actions-api.example.test/repos/cli/cli/actions/workflows/10/runs"
            ]
        )
        XCTAssertEqual(jobNames, ["lint", "unit-tests"])
    }

    func testListJobNamesReturnsEmptyWhenWorkflowHasNoRuns() async throws {
        let service = makeWorkflowJobListService(
            results: [
                .success(
                    data: Data(#"{"workflow_runs":[]}"#.utf8),
                    response: support.httpResponse(url: "https://actions-api.example.test/repos/cli/cli/actions/workflows/10/runs", statusCode: 200)
                )
            ]
        )

        let jobNames = try await service.listJobNames(
            repository: support.repository,
            workflow: ActionsWorkflowItem(id: 10, name: "CI", path: ".github/workflows/ci.yml", state: "active")
        )

        XCTAssertTrue(jobNames.isEmpty)
    }

    func testListJobNamesFormatsGitHubErrors() async {
        let service = makeWorkflowJobListService(
            results: [
                .success(
                    data: Data(#"{"message":"Actions disabled"}"#.utf8),
                    response: support.httpResponse(url: "https://actions-api.example.test/repos/cli/cli/actions/workflows/10/runs", statusCode: 403)
                )
            ]
        )

        do {
            _ = try await service.listJobNames(
                repository: support.repository,
                workflow: ActionsWorkflowItem(id: 10, name: "CI", path: ".github/workflows/ci.yml", state: "active")
            )
            XCTFail("Expected workflow job list failure")
        } catch {
            XCTAssertEqual(
                error.localizedDescription,
                "Failed to load Actions jobs for CI in cli/cli: Actions disabled"
            )
        }
    }

    private func makeWorkflowJobListService(
        results: [StubActionsHTTPTransport.Result]
    ) -> ActionsWorkflowJobListService {
        let client = support.makeClient(
            transport: StubActionsHTTPTransport(results: results)
        )

        return ActionsWorkflowJobListService(client: client, runSampleLimit: 5)
    }
}
