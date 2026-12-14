import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import XCTest
import GitHubCore

extension XCTestCase {
    func makePullRequestTestClient(
        transport: any GitHubHTTPTransport,
        credentialSource: PullRequestTestCredentialSource = PullRequestTestCredentialSource()
    ) -> GitHubClient {
        GitHubClient(
            transport: transport,
            credentialSource: credentialSource,
            apiBaseURL: URL(string: "https://api.github.example")!,
            graphQLURL: URL(string: "https://api.github.example/graphql")!,
            now: { Date(timeIntervalSince1970: 0) }
        )
    }

    func makePullRequestTestHTTPResponse(
        url: String,
        statusCode: Int
    ) -> HTTPURLResponse {
        HTTPURLResponse(
            url: URL(string: url)!,
            statusCode: statusCode,
            httpVersion: nil,
            headerFields: nil
        )!
    }

    func pullRequestFixture(named name: String) throws -> Data {
        let url = Bundle.module.url(forResource: name, withExtension: "json", subdirectory: "Fixtures/PullRequests")
        return try Data(contentsOf: XCTUnwrap(url, "Missing pull request fixture \(name).json"))
    }
}
