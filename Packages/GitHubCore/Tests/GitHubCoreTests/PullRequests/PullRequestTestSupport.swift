import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import XCTest
@testable import GitHubCore

actor PullRequestQueuedHTTPTransport: GitHubHTTPTransport {
    enum Result {
        case success(data: Data, response: URLResponse)
        case failure(Error)
    }

    private var results: [Result]
    private var requests: [URLRequest] = []

    init(results: [Result]) {
        self.results = results
    }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        requests.append(request)

        guard !results.isEmpty else {
            throw PullRequestTestTransportError.noQueuedResponse
        }

        let result = results.removeFirst()

        switch result {
        case .success(let data, let response):
            return (data, response)
        case .failure(let error):
            throw error
        }
    }

    func recordedRequests() -> [URLRequest] {
        requests
    }
}

/// Answers each request from a handler, so tests stay deterministic when requests run concurrently.
actor PullRequestRoutingHTTPTransport: GitHubHTTPTransport {
    private let handler: @Sendable (URLRequest) throws -> Data
    private var requests: [URLRequest] = []

    init(handler: @escaping @Sendable (URLRequest) throws -> Data) {
        self.handler = handler
    }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        requests.append(request)
        let url = request.url!.absoluteString
        return (try handler(request), makePullRequestTestHTTPResponse(url: url, statusCode: 200))
    }

    func recordedRequests() -> [URLRequest] {
        requests
    }
}

enum PullRequestTestTransportError: Error {
    case noQueuedResponse
}

struct PullRequestTestCredentialSource: GitHubCredentialSource {
    let session: GitHubSession

    init(session: GitHubSession = GitHubSession(accessToken: "access-token", tokenType: "bearer")) {
        self.session = session
    }

    func loadSession() throws -> GitHubSession? {
        session
    }
}

func makePullRequestTestClient(
    transport: any GitHubHTTPTransport,
    credentialSource: PullRequestTestCredentialSource = PullRequestTestCredentialSource()
) -> URLSessionGitHubAPIClient {
    URLSessionGitHubAPIClient(
        transport: transport,
        credentialSource: credentialSource,
        apiBaseURL: URL(string: "https://api.github.example")!,
        graphQLURL: URL(string: "https://api.github.example/graphql")!,
        now: { Date(timeIntervalSince1970: 0) },
        metricsRecorder: nil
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
