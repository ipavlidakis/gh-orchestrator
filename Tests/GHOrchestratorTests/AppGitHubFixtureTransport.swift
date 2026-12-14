import Foundation
import GitHubCore

actor AppGitHubFixtureTransport: GitHubHTTPTransport {
    struct Response: Sendable {
        let body: Data
        var status = 200
        var headers: [String: String] = [:]

        init(_ body: String, status: Int = 200, headers: [String: String] = [:]) {
            self.body = Data(body.utf8)
            self.status = status
            self.headers = headers
        }
    }

    private var responses: [Response]
    private(set) var requests: [URLRequest] = []

    init(_ responses: [Response] = []) {
        self.responses = responses
    }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        requests.append(request)
        guard let url = request.url, !responses.isEmpty else {
            throw URLError(.resourceUnavailable)
        }
        let response = responses.removeFirst()
        return (response.body, HTTPURLResponse(
            url: url,
            statusCode: response.status,
            httpVersion: nil,
            headerFields: response.headers
        )!)
    }
}
