import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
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
            throw TransportError.noQueuedResponse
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

    private enum TransportError: Error {
        case noQueuedResponse
    }
}
