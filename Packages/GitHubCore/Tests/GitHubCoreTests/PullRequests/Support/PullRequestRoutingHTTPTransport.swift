import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
@testable import GitHubCore

/// Answers each request from a handler, so tests stay deterministic when requests run concurrently.
actor PullRequestRoutingHTTPTransport: GitHubHTTPTransport {
    private let handler: @Sendable (URLRequest) throws -> Data
    private var requests: [URLRequest] = []

    init(handler: @escaping @Sendable (URLRequest) throws -> Data) {
        self.handler = handler
    }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        requests.append(request)
        let response = HTTPURLResponse(url: request.url!, statusCode: 200, httpVersion: nil, headerFields: nil)!
        return (try handler(request), response)
    }

    func recordedRequests() -> [URLRequest] {
        requests
    }
}
