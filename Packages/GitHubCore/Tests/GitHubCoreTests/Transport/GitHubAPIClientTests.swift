import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import XCTest
@testable import GitHubCore

@MainActor
final class GitHubAPIClientTests: XCTestCase {
    private let fixture = GitHubAPIFixture()

    func testAuthenticatedUserUsesSuppliedRESTBaseAndBearerToken() async throws {
        let transport = GitHubAPIFixture.Transport(replies: [.init(data: try fixture.data("authenticated_user"))])
        let client = fixture.makeClient(transport: transport)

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
        let metrics = GitHubAPIFixture.RecordingMetrics()
        let transport = GitHubAPIFixture.Transport(replies: [
            .init(
                data: try fixture.data("authenticated_user"),
                headers: [
                    "x-ratelimit-limit": "5000",
                    "x-ratelimit-remaining": "4991",
                    "x-ratelimit-used": "9",
                    "x-ratelimit-reset": "1735689600",
                    "x-ratelimit-resource": "core",
                ]
            ),
        ])
        let client = fixture.makeClient(transport: transport, metricsRecorder: metrics)

        let _: GitHubAuthenticatedUser = try await client.get("/user?query=name%3Aoctocat&page=2")
        let requests = await transport.requests
        let records = await metrics.records
        let record = try XCTUnwrap(records.first)

        XCTAssertEqual(requests.first?.url?.absoluteString, "https://enterprise.example/api/v3/user?query=name%3Aoctocat&page=2")
        XCTAssertEqual(records.count, 1)
        XCTAssertEqual(record.method, "GET")
        XCTAssertEqual(record.endpoint, "enterprise.example/api/v3/user")
        XCTAssertEqual(record.statusCode, 200)
        XCTAssertTrue(record.isAuthenticated)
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
        let metrics = GitHubAPIFixture.RecordingMetrics()
        let transport = GitHubAPIFixture.Transport(replies: [
            .init(data: Data(#"{"tag_name":"v1.2.3"}"#.utf8)),
        ])
        let client = fixture.makeClient(
            transport: transport,
            credentials: GitHubAPIFixture.Credentials(result: .failure(.credentialSourceAccessed)),
            metricsRecorder: metrics
        )

        let release: ReleaseResponse = try await client.getPublic("/repos/owner/repo/releases/latest")
        let requests = await transport.requests
        let request = try XCTUnwrap(requests.first)
        let records = await metrics.records

        XCTAssertEqual(release.tagName, "v1.2.3")
        XCTAssertEqual(request.url?.absoluteString, "https://enterprise.example/api/v3/repos/owner/repo/releases/latest")
        XCTAssertEqual(request.httpMethod, "GET")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Accept"), "application/vnd.github+json")
        XCTAssertEqual(request.value(forHTTPHeaderField: "X-GitHub-Api-Version"), "2022-11-28")
        XCTAssertNil(request.value(forHTTPHeaderField: "Authorization"))
        XCTAssertFalse(try XCTUnwrap(records.first).isAuthenticated)
    }

    func testGraphQLPostsQueryAndVariablesToSuppliedEndpoint() async throws {
        let transport = GitHubAPIFixture.Transport(replies: [.init(data: try fixture.data("graphql_viewer"))])
        let client = fixture.makeClient(transport: transport)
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
        let transport = GitHubAPIFixture.Transport(replies: [.init(data: try fixture.data("graphql_error"))])
        let client = fixture.makeClient(transport: transport)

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
        let transport = GitHubAPIFixture.Transport(replies: [.init(statusCode: 201)])
        let client = fixture.makeClient(transport: transport)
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
        let transport = GitHubAPIFixture.Transport(replies: [])
        let client = fixture.makeClient(transport: transport, credentials: GitHubAPIFixture.Credentials(result: .success(nil)))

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
        let transport = GitHubAPIFixture.Transport(replies: [
            .init(data: try fixture.data("bad_credentials"), statusCode: 401),
        ])
        let client = fixture.makeClient(transport: transport)

        do {
            _ = try await client.authenticatedUser()
            XCTFail("Expected request failure")
        } catch let error as GitHubAPIClientError {
            XCTAssertEqual(error, .requestFailed(statusCode: 401, message: "Bad credentials"))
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
}
