import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
@testable import GitHubCore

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
        return (try handler(request), ActionsTestSupport().httpResponse(url: url, statusCode: 200))
    }

    func recordedRequests() -> [URLRequest] {
        requests
    }
}
