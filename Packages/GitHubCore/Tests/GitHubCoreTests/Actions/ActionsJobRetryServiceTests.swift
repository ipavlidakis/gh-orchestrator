import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import XCTest
@testable import GitHubCore

final class ActionsJobRetryServiceTests: XCTestCase {
    private let support = ActionsTestSupport()

    func testRerunJobSendsOnePostForTheRequestedJob() async throws {
        let url = "https://actions-api.example.test/repos/cli/cli/actions/jobs/42/rerun"
        let transport = StubActionsHTTPTransport(results: [
            .success(data: Data(), response: support.httpResponse(url: url, statusCode: 201))
        ])
        let service = ActionsJobRetryService(client: support.makeClient(transport: transport))

        try await service.rerunJob(repository: support.repository, jobID: 42)

        let requests = await transport.recordedRequests()
        XCTAssertEqual(requests.map(\.httpMethod), ["POST"])
        XCTAssertEqual(requests.map { $0.url?.absoluteString }, [url])
    }

    func testRerunJobExplainsForbiddenResponseWithoutRepeatingTheWrite() async throws {
        let url = "https://actions-api.example.test/repos/cli/cli/actions/jobs/42/rerun"
        let transport = StubActionsHTTPTransport(results: [
            .success(
                data: Data(#"{"message":"Resource not accessible"}"#.utf8),
                response: support.httpResponse(url: url, statusCode: 403)
            )
        ])
        let service = ActionsJobRetryService(client: support.makeClient(transport: transport))

        do {
            try await service.rerunJob(repository: support.repository, jobID: 42)
            XCTFail("Expected rerun to fail")
        } catch ActionsJobRetryError.rerunFailed(let repository, let jobID, let message, let underlying) {
            XCTAssertEqual(underlying, .requestFailed(statusCode: 403, message: "Resource not accessible"))
            XCTAssertEqual(repository, support.repository)
            XCTAssertEqual(jobID, 42)
            XCTAssertTrue(message.contains("Resource not accessible"))
            XCTAssertTrue(message.contains("after the whole workflow run finishes"))
        } catch {
            XCTFail("Unexpected error: \(error)")
        }

        let requests = await transport.recordedRequests()
        XCTAssertEqual(requests.count, 1)
    }
}
