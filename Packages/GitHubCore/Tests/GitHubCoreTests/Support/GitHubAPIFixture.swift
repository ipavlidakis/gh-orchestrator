import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import XCTest
@testable import GitHubCore

@MainActor
struct GitHubAPIFixture {
    func makeClient(
        transport: any GitHubHTTPTransport,
        credentials: Credentials = Credentials(
            result: .success(GitHubSession(accessToken: "stored-token", tokenType: " bearer "))
        ),
        metricsRecorder: RecordingMetrics? = nil
    ) -> URLSessionGitHubAPIClient {
        URLSessionGitHubAPIClient(
            transport: transport,
            credentialSource: credentials,
            apiBaseURL: URL(string: "https://enterprise.example/api/v3")!,
            graphQLURL: URL(string: "https://graphql.enterprise.example/custom/query")!,
            now: { Date(timeIntervalSince1970: 0) },
            metricsRecorder: metricsRecorder
        )
    }

    func data(_ name: String) throws -> Data {
        let url = Bundle.module.url(forResource: name, withExtension: "json", subdirectory: "Fixtures/Transport")
            ?? Bundle.module.url(forResource: name, withExtension: "json")
        return try Data(contentsOf: XCTUnwrap(url, "Missing transport fixture \(name).json"))
    }

    func body(of request: URLRequest) throws -> String {
        String(decoding: try XCTUnwrap(request.httpBody), as: UTF8.self)
    }

    enum StubError: Error {
        case credentialSourceAccessed
        case noQueuedResponse
    }

    struct Credentials: GitHubCredentialSource {
        let result: Result<GitHubSession?, StubError>

        func loadSession() throws -> GitHubSession? {
            try result.get()
        }
    }

    actor Transport: GitHubHTTPTransport {
        struct Reply {
            var data = Data()
            var statusCode = 200
            var headers: [String: String]? = nil
        }

        private var replies: [Reply]
        private(set) var requests: [URLRequest] = []

        init(replies: [Reply]) {
            self.replies = replies
        }

        func data(for request: URLRequest) async throws -> (Data, URLResponse) {
            requests.append(request)
            guard !replies.isEmpty else {
                throw StubError.noQueuedResponse
            }

            let reply = replies.removeFirst()
            let response = try XCTUnwrap(
                HTTPURLResponse(
                    url: XCTUnwrap(request.url),
                    statusCode: reply.statusCode,
                    httpVersion: nil,
                    headerFields: reply.headers
                )
            )
            return (reply.data, response)
        }
    }

    actor RecordingMetrics: GitHubRequestMetricsRecording {
        private(set) var records: [GitHubRequestRecord] = []

        func record(_ request: GitHubRequestRecord) async {
            records.append(request)
        }
    }
}
