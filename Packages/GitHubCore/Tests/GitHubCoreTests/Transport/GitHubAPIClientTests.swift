import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import XCTest
@testable import GitHubCore

@MainActor
final class GitHubAPIClientTests: XCTestCase {
    func testAuthenticatedUserUsesSuppliedRESTBaseAndBearerToken() async throws {
        let transport = StubTransport(replies: [.init(data: try fixture("authenticated_user"))])
        let client = makeClient(transport: transport)

        let user = try await client.authenticatedUser()
        let requests = await transport.requests
        let request = try XCTUnwrap(requests.first)

        XCTAssertEqual(user.login, "octocat")
        XCTAssertEqual(requests.count, 1)
        XCTAssertEqual(request.url?.absoluteString, "https://enterprise.example/api/v3/user")
        XCTAssertEqual(request.httpMethod, "GET")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Authorization"), "Bearer stored-token")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Accept"), "application/json")
    }

    func testRESTPreservesEncodedQueryAndRecordsRateLimitWithoutQuery() async throws {
        let metrics = RecordingMetrics()
        let transport = StubTransport(replies: [
            .init(
                data: try fixture("authenticated_user"),
                headers: [
                    "x-ratelimit-limit": "5000",
                    "x-ratelimit-remaining": "4991",
                    "x-ratelimit-used": "9",
                    "x-ratelimit-reset": "1735689600",
                    "x-ratelimit-resource": "core",
                ]
            ),
        ])
        let client = makeClient(transport: transport, metricsRecorder: metrics)

        let _: GitHubAuthenticatedUser = try await client.get("/user?query=name%3Aoctocat&page=2")
        let requests = await transport.requests
        let records = await metrics.records
        let record = try XCTUnwrap(records.first)

        XCTAssertEqual(requests.first?.url?.absoluteString, "https://enterprise.example/api/v3/user?query=name%3Aoctocat&page=2")
        XCTAssertEqual(records.count, 1)
        XCTAssertEqual(record.method, "GET")
        XCTAssertEqual(record.endpoint, "enterprise.example/api/v3/user")
        XCTAssertEqual(record.statusCode, 200)
        XCTAssertEqual(
            record.rateLimit,
            GitHubRateLimitStatus(
                limit: 5000,
                remaining: 4991,
                used: 9,
                resetDate: Date(timeIntervalSince1970: 1_735_689_600),
                resource: "core"
            )
        )
    }

    func testPublicGetUsesReleaseHeadersWithoutLoadingCredentials() async throws {
        let transport = StubTransport(replies: [
            .init(data: Data(#"{"tag_name":"v1.2.3"}"#.utf8)),
        ])
        let client = makeClient(
            transport: transport,
            credentials: StubCredentials(result: .failure(.credentialSourceAccessed))
        )

        let release: ReleaseResponse = try await client.getPublic("/repos/owner/repo/releases/latest")
        let requests = await transport.requests
        let request = try XCTUnwrap(requests.first)

        XCTAssertEqual(release.tagName, "v1.2.3")
        XCTAssertEqual(request.url?.absoluteString, "https://enterprise.example/api/v3/repos/owner/repo/releases/latest")
        XCTAssertEqual(request.httpMethod, "GET")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Accept"), "application/vnd.github+json")
        XCTAssertEqual(request.value(forHTTPHeaderField: "X-GitHub-Api-Version"), "2022-11-28")
        XCTAssertNil(request.value(forHTTPHeaderField: "Authorization"))
    }

    func testGraphQLPostsQueryAndVariablesToSuppliedEndpoint() async throws {
        let transport = StubTransport(replies: [.init(data: try fixture("graphql_viewer"))])
        let client = makeClient(transport: transport)
        let query = "query($owner: String!) { viewer { login } }"

        let response: ViewerResponse = try await client.graphQL(query: query, variables: ["owner": "example"])
        let requests = await transport.requests
        let request = try XCTUnwrap(requests.first)
        let payload = try JSONDecoder().decode(GraphQLPayload.self, from: XCTUnwrap(request.httpBody))

        XCTAssertEqual(response.viewer.login, "octocat")
        XCTAssertEqual(requests.count, 1)
        XCTAssertEqual(request.url?.absoluteString, "https://graphql.enterprise.example/custom/query")
        XCTAssertEqual(request.httpMethod, "POST")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Authorization"), "Bearer stored-token")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Content-Type"), "application/json")
        XCTAssertEqual(payload.query, query)
        XCTAssertEqual(payload.variables, ["owner": "example"])
    }

    func testGraphQLPropagatesMessagesFromErrorsField() async throws {
        let transport = StubTransport(replies: [.init(data: try fixture("graphql_error"))])
        let client = makeClient(transport: transport)

        do {
            let _: ViewerResponse = try await client.graphQL(
                query: "query { viewer { login } }",
                variables: nil as [String: String]?
            )
            XCTFail("Expected GraphQL request to fail")
        } catch let error as GitHubAPIClientError {
            XCTAssertEqual(error, .graphQLRequestFailed(messages: ["Viewer unavailable"]))
        }
    }

    func testRerunWorkflowJobPostsToJobRerunEndpoint() async throws {
        let transport = StubTransport(replies: [.init(statusCode: 201)])
        let client = makeClient(transport: transport)
        let repository = try XCTUnwrap(GitHubRepository(rawValue: "owner/repo"))

        try await client.rerunWorkflowJob(repository: repository, jobID: 42)
        let requests = await transport.requests
        let request = try XCTUnwrap(requests.first)

        XCTAssertEqual(requests.count, 1)
        XCTAssertEqual(request.url?.absoluteString, "https://enterprise.example/api/v3/repos/owner/repo/actions/jobs/42/rerun")
        XCTAssertEqual(request.httpMethod, "POST")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Authorization"), "Bearer stored-token")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Accept"), "application/vnd.github+json")
    }

    func testAuthenticatedUserFailsBeforeTransportWhenSessionIsMissing() async throws {
        let transport = StubTransport(replies: [])
        let client = makeClient(transport: transport, credentials: StubCredentials(result: .success(nil)))

        do {
            _ = try await client.authenticatedUser()
            XCTFail("Expected missing-session failure")
        } catch let error as GitHubAPIClientError {
            XCTAssertEqual(error, .missingSession)
        }

        let requests = await transport.requests
        XCTAssertTrue(requests.isEmpty)
    }

    func testRequestFailureUsesNormalizedGitHubMessage() async throws {
        let transport = StubTransport(replies: [
            .init(data: try fixture("bad_credentials"), statusCode: 401),
        ])
        let client = makeClient(transport: transport)

        do {
            _ = try await client.authenticatedUser()
            XCTFail("Expected request failure")
        } catch let error as GitHubAPIClientError {
            XCTAssertEqual(error, .requestFailed(statusCode: 401, message: "Bad credentials"))
        }
    }

    func testStartDeviceAuthorizationPostsSuppliedClientIDAndScopesWithoutCredentials() async throws {
        let transport = StubTransport(replies: [
            .init(data: try fixture("device_authorization")),
        ])
        let client = makeClient(
            transport: transport,
            credentials: StubCredentials(result: .failure(.credentialSourceAccessed))
        )
        let configuration = oauthConfiguration(scopes: [" repo ", "workflow", "repo", ""])

        let authorization = try await client.startDeviceAuthorization(configuration: configuration)
        let requests = await transport.requests
        let request = try XCTUnwrap(requests.first)

        XCTAssertEqual(authorization.deviceCode, "device-code")
        XCTAssertEqual(authorization.userCode, "WDJB-MJHT")
        XCTAssertEqual(authorization.verificationURI.absoluteString, "https://login.enterprise.example/verify")
        XCTAssertEqual(authorization.expiresIn, 900)
        XCTAssertEqual(authorization.interval, 5)
        XCTAssertEqual(requests.count, 1)
        XCTAssertEqual(request.url, configuration.deviceCodeURL)
        XCTAssertEqual(request.httpMethod, "POST")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Accept"), "application/json")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Content-Type"), "application/x-www-form-urlencoded; charset=utf-8")
        XCTAssertNil(request.value(forHTTPHeaderField: "Authorization"))
        XCTAssertEqual(try body(of: request), "client_id=client%2Bid&scope=repo%20workflow")
    }

    func testStartDeviceAuthorizationOmitsUnrequestedScopes() async throws {
        let transport = StubTransport(replies: [.init(data: try fixture("device_authorization"))])
        let client = makeClient(transport: transport)

        _ = try await client.startDeviceAuthorization(configuration: oauthConfiguration(scopes: []))
        let requests = await transport.requests
        let request = try XCTUnwrap(requests.first)

        XCTAssertEqual(try body(of: request), "client_id=client%2Bid")
    }

    func testPollReturnsSessionWithUserResolvedUsingTheNewToken() async throws {
        let transport = StubTransport(replies: [
            .init(data: try fixture("token_exchange_success")),
            .init(data: try fixture("authenticated_user")),
        ])
        let client = makeClient(
            transport: transport,
            credentials: StubCredentials(result: .failure(.credentialSourceAccessed))
        )
        let configuration = oauthConfiguration()

        let result = try await client.pollDeviceAuthorization(
            configuration: configuration,
            deviceCode: "device-code",
            interval: 5
        )
        let requests = await transport.requests

        guard case .success(let session) = result else {
            return XCTFail("Expected a successful device authorization poll result")
        }

        XCTAssertEqual(session.accessToken, "access-token")
        XCTAssertEqual(session.scopes, ["repo"])
        XCTAssertEqual(session.username, "octocat")

        XCTAssertEqual(requests.count, 2)
        let tokenRequest = try XCTUnwrap(requests.first)
        let userRequest = try XCTUnwrap(requests.dropFirst().first)

        XCTAssertEqual(tokenRequest.url, configuration.accessTokenURL)
        XCTAssertEqual(tokenRequest.httpMethod, "POST")
        XCTAssertNil(tokenRequest.value(forHTTPHeaderField: "Authorization"))
        XCTAssertEqual(
            try body(of: tokenRequest),
            "client_id=client%2Bid&device_code=device-code&grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code"
        )
        XCTAssertEqual(userRequest.url?.absoluteString, "https://enterprise.example/api/v3/user")
        XCTAssertEqual(userRequest.value(forHTTPHeaderField: "Authorization"), "Bearer access-token")
    }

    func testPollPreservesPendingAndSlowDownIntervals() async throws {
        let transport = StubTransport(replies: [
            .init(data: Data(#"{"error":"authorization_pending"}"#.utf8)),
            .init(data: Data(#"{"error":"slow_down","interval":9}"#.utf8)),
            .init(data: Data(#"{"error":"slow_down","interval":20}"#.utf8)),
        ])
        let client = makeClient(transport: transport)
        let configuration = oauthConfiguration()

        for expectedInterval in [5, 10, 20] {
            let result = try await client.pollDeviceAuthorization(
                configuration: configuration,
                deviceCode: "device-code",
                interval: 5
            )
            XCTAssertEqual(result, .pending(nextInterval: expectedInterval))
        }

        let requests = await transport.requests
        XCTAssertEqual(requests.map(\.url), Array(repeating: configuration.accessTokenURL, count: 3))
    }

    func testPollMapsDeniedDeviceAuthorizationToTypedError() async throws {
        let error = #"{"error":"access_denied","error_description":"Request declined","error_uri":"https://login.enterprise.example/help"}"#
        let transport = StubTransport(replies: [.init(data: Data(error.utf8))])
        let client = makeClient(transport: transport)

        do {
            _ = try await client.pollDeviceAuthorization(
                configuration: oauthConfiguration(),
                deviceCode: "device-code",
                interval: 5
            )
            XCTFail("Expected device authorization to fail")
        } catch let error as GitHubDeviceAuthorizationError {
            XCTAssertEqual(
                error,
                .accessDenied(
                    description: "Request declined",
                    documentationURL: URL(string: "https://login.enterprise.example/help")
                )
            )
        }
    }

    private func makeClient(
        transport: StubTransport,
        credentials: StubCredentials = StubCredentials(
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

    private func oauthConfiguration(scopes: [String] = ["repo"]) -> OAuthAppConfiguration {
        OAuthAppConfiguration(
            clientID: " client+id ",
            scopes: scopes,
            deviceCodeURL: URL(string: "https://login.enterprise.example/authorize/device")!,
            accessTokenURL: URL(string: "https://login.enterprise.example/exchange")!
        )
    }

    private func fixture(_ name: String) throws -> Data {
        let url = Bundle.module.url(forResource: name, withExtension: "json", subdirectory: "Fixtures/Transport")
            ?? Bundle.module.url(forResource: name, withExtension: "json")
        return try Data(contentsOf: XCTUnwrap(url, "Missing transport fixture \(name).json"))
    }

    private func body(of request: URLRequest) throws -> String {
        String(decoding: try XCTUnwrap(request.httpBody), as: UTF8.self)
    }
}

private struct ViewerResponse: Decodable {
    let viewer: GitHubAuthenticatedUser
}

private struct GraphQLPayload: Decodable {
    let query: String
    let variables: [String: String]
}

private struct ReleaseResponse: Decodable {
    let tagName: String

    enum CodingKeys: String, CodingKey {
        case tagName = "tag_name"
    }
}

private enum StubError: Error {
    case credentialSourceAccessed
    case noQueuedResponse
}

private struct StubCredentials: GitHubCredentialSource {
    let result: Result<GitHubSession?, StubError>

    func loadSession() throws -> GitHubSession? {
        try result.get()
    }
}

private actor StubTransport: GitHubHTTPTransport {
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

private actor RecordingMetrics: GitHubRequestMetricsRecording {
    private(set) var records: [GitHubRequestRecord] = []

    func record(_ request: GitHubRequestRecord) async {
        records.append(request)
    }
}
