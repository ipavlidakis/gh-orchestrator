import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
@testable import GitHubCore

actor StubActionsHTTPTransport: GitHubHTTPTransport {
    enum Result {
        case success(data: Data, response: URLResponse)
    }

    private var results: [Result]
    private var requests: [URLRequest] = []

    init(results: [Result]) {
        self.results = results
    }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        requests.append(request)

        guard !results.isEmpty else {
            throw StubActionsTransportError.noQueuedResponse
        }

        let result = results.removeFirst()

        switch result {
        case .success(let data, let response):
            return (data, response)
        }
    }

    func recordedRequests() -> [URLRequest] {
        requests
    }
}

/// Answers each request from a handler, so tests stay deterministic when requests run concurrently.
actor RoutingActionsHTTPTransport: GitHubHTTPTransport {
    private let handler: @Sendable (URLRequest) throws -> Data
    private var requests: [URLRequest] = []

    init(handler: @escaping @Sendable (URLRequest) throws -> Data) {
        self.handler = handler
    }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        requests.append(request)
        let url = request.url!.absoluteString
        return (try handler(request), actionsHTTPResponse(url: url, statusCode: 200))
    }

    func recordedRequests() -> [URLRequest] {
        requests
    }
}

enum StubActionsTransportError: Error {
    case noQueuedResponse
}

let actionsTestRepository = GitHubRepository(owner: "cli", name: "cli")!

func makeActionsTestClient(
    transport: any GitHubHTTPTransport,
    credentials: any GitHubCredentialSource = ActionsTestCredentialSource()
) -> URLSessionGitHubAPIClient {
    URLSessionGitHubAPIClient(
        transport: transport,
        credentialSource: credentials,
        apiBaseURL: URL(string: "https://actions-api.example.test")!,
        graphQLURL: URL(string: "https://actions-api.example.test/graphql")!,
        now: { Date(timeIntervalSince1970: 0) },
        metricsRecorder: nil
    )
}

struct ActionsTestCredentialSource: GitHubCredentialSource {
    func loadSession() throws -> GitHubSession? {
        GitHubSession(accessToken: "test-token", tokenType: "bearer")
    }
}

func actionsHTTPResponse(url: String, statusCode: Int) -> HTTPURLResponse {
    HTTPURLResponse(
        url: URL(string: url)!,
        statusCode: statusCode,
        httpVersion: nil,
        headerFields: nil
    )!
}

func actionsFixture(named name: String) -> Data {
    let bundle = Bundle.module
    let url = bundle.url(forResource: name, withExtension: "json", subdirectory: "Fixtures/Actions")
        ?? bundle.url(forResource: name, withExtension: "json")
    guard let url, let data = try? Data(contentsOf: url) else {
        fatalError("Missing Actions fixture \(name).json")
    }
    return data
}
