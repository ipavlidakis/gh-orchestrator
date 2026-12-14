import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import XCTest
import GitHubCore

final class ActionsWorkflowListTests: XCTestCase {
    private let support = ActionsTestSupport()

    func testListWorkflowsFetchesRepositoryWorkflowsAndSortsNames() async throws {
        let transport = StubActionsHTTPTransport(
            results: [
                .success(
                    data: support.fixture(named: "list_workflows"),
                    response: support.httpResponse(url: "https://actions-api.example.test/repos/cli/cli/actions/workflows", statusCode: 200)
                )
            ]
        )
        let client = support.makeClient(transport: transport)

        let workflows = try await client.listWorkflows(
            repository: support.repository
        )
        let requests = await transport.recordedRequests()

        XCTAssertEqual(requests.map { $0.url?.absoluteString }, ["https://actions-api.example.test/repos/cli/cli/actions/workflows"])
        XCTAssertEqual(workflows.map(\.name), ["CI", "Lint", "Release"])
        XCTAssertEqual(workflows.map(\.state), ["active", "disabled_manually", "active"])
        XCTAssertEqual(workflows[0].htmlURL?.absoluteString, "https://github.com/cli/cli/actions/workflows/ci.yml")
    }

    func testListWorkflowsFormatsGitHubErrors() async {
        let client = makeClient(
            results: [
                .success(
                    data: Data(#"{"message":"Actions disabled"}"#.utf8),
                    response: support.httpResponse(url: "https://actions-api.example.test/repos/cli/cli/actions/workflows", statusCode: 403)
                )
            ]
        )

        do {
            _ = try await client.listWorkflows(repository: support.repository)
            XCTFail("Expected workflow list failure")
        } catch {
            XCTAssertEqual(
                error.localizedDescription,
                "Failed to load Actions workflows for cli/cli: Actions disabled"
            )
        }
    }

    private func makeClient(
        results: [StubActionsHTTPTransport.Result]
    ) -> GitHubClient {
        support.makeClient(
            transport: StubActionsHTTPTransport(results: results)
        )
    }
}
