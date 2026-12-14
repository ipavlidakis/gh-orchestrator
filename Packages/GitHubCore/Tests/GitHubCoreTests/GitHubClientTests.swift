import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import GitHubCore
import Testing

struct GitHubClientTests {
    @Test func repositoriesUseInjectedEndpointAndCredentialsAcrossPages() async throws {
        let firstPage = (1...100).map { ["full_name": "example/repo-\($0)"] }
        let transport = RecordingTransport(responses: [
            try JSONEncoder().encode(firstPage),
            Data(#"[{"full_name":"EXAMPLE/REPO-1"},{"full_name":"example/repo-101"}]"#.utf8)
        ])
        let client = makeClient(transport: transport, credentials: TestCredentials())

        let repositories = try await client.listRepositories()

        #expect(repositories.count == 101)
        #expect(repositories.first?.fullName == "example/repo-1")
        let requests = await transport.requests
        #expect(requests.compactMap { $0.url?.path } == ["/api/v3/user/repos", "/api/v3/user/repos"])
        #expect(requests.first?.url?.host == "git.example.test")
        #expect(requests.last?.url?.query?.hasSuffix("page=2") == true)
        #expect(requests.last?.value(forHTTPHeaderField: "Authorization") == "Bearer fixture-token")
    }

    @Test func publicReleaseDoesNotReadCredentials() async throws {
        let releaseResponse = Data(
            """
            {
              "tag_name": "v1.2.3",
              "html_url": "https://git.example.test/example/tool/releases/tag/v1.2.3",
              "published_at": "2026-10-12T10:00:00Z",
              "assets": [{
                "name": "tool.zip",
                "browser_download_url": "https://git.example.test/download/tool.zip",
                "size": 28
              }]
            }
            """.utf8
        )
        let transport = RecordingTransport(responses: [releaseResponse])
        let client = makeClient(transport: transport, credentials: UnavailableCredentials())
        let repository = try #require(GitHubRepository(rawValue: "example/tool"))

        let release = try await client.latestPublicRelease(in: repository)

        #expect(release.tagName == "v1.2.3")
        #expect(release.assets.first?.browserDownloadURL.path == "/download/tool.zip")
        let request = try #require(await transport.requests.first)
        #expect(request.url?.absoluteString == "https://git.example.test/api/v3/repos/example/tool/releases/latest")
        #expect(request.value(forHTTPHeaderField: "Accept") == "application/vnd.github+json")
        #expect(request.value(forHTTPHeaderField: "Authorization") == nil)
    }

    @Test func repositoryRejectsInvalidRequestPathComponents() throws {
        #expect(GitHubRepository(owner: "example", name: "..") == nil)
        #expect(GitHubRepository(rawValue: "example/tool?query") == nil)
        #expect(throws: DecodingError.self) {
            try JSONDecoder().decode(GitHubRepository.self, from: Data(#"{"owner":"a/b","name":"tool"}"#.utf8))
        }

        let repository = try #require(GitHubRepository(rawValue: " Example/Tool "))
        let roundTrip = try JSONDecoder().decode(GitHubRepository.self, from: JSONEncoder().encode(repository))
        #expect(roundTrip == repository)
        #expect(roundTrip.id == "example/tool")
    }

    private func makeClient(
        transport: any GitHubHTTPTransport,
        credentials: any GitHubCredentialSource
    ) -> GitHubClient {
        GitHubClient(
            transport: transport,
            credentialSource: credentials,
            apiBaseURL: URL(string: "https://git.example.test/api/v3")!,
            graphQLURL: URL(string: "https://git.example.test/api/graphql")!,
            now: { Date(timeIntervalSince1970: 0) }
        )
    }

    private struct TestCredentials: GitHubCredentialSource {
        func loadSession() throws -> GitHubSession? {
            GitHubSession(accessToken: "fixture-token", tokenType: "Bearer")
        }
    }

    private struct UnavailableCredentials: GitHubCredentialSource {
        func loadSession() throws -> GitHubSession? {
            throw TestError.unexpectedRequest
        }
    }

    private actor RecordingTransport: GitHubHTTPTransport {
        private let responses: [Data]
        private(set) var requests: [URLRequest] = []

        init(responses: [Data]) {
            self.responses = responses
        }

        func data(for request: URLRequest) async throws -> (Data, URLResponse) {
            guard let url = request.url, requests.count < responses.count else {
                throw TestError.unexpectedRequest
            }
            let body = responses[requests.count]
            requests.append(request)
            let response = try #require(HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: nil))
            return (body, response)
        }
    }

    private enum TestError: Error {
        case unexpectedRequest
    }
}
