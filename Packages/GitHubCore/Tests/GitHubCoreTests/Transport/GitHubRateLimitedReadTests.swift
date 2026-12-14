import Foundation
import XCTest
@testable import GitHubCore

@MainActor
final class GitHubRateLimitedReadTests: XCTestCase {
    private let fixture = GitHubReadFixture()

    func testReadRecoveryWaitsForBothResetAndRetryAfter() async throws {
        let transport = GitHubAPIFixture.Transport(replies: [
            .init(statusCode: 403, headers: [
                "X-RateLimit-Remaining": "0", "X-RateLimit-Reset": "1002", "Retry-After": "1",
            ]),
            .init(data: try GitHubAPIFixture().data("authenticated_user")),
        ])
        let user = try await fixture.client(transport).authenticatedUser()
        let requests = await transport.requests
        XCTAssertEqual(user.login, "octocat")
        XCTAssertEqual(requests.count, 2)
        XCTAssertEqual(fixture.clock.recordedDelays(), [.seconds(2)])
    }

    func testSecondaryThrottleUsesHTTPDateAndStopsAfterOneRetry() async throws {
        let body = Data(#"{"message":"You have exceeded a secondary rate limit."}"#.utf8)
        let transport = GitHubAPIFixture.Transport(replies: [
            .init(data: body, statusCode: 403, headers: ["Retry-After": "Thu, 01 Jan 1970 00:16:41 GMT"]),
            .init(data: body, statusCode: 429, headers: ["Retry-After": "1", "X-RateLimit-Resource": "core"]),
        ])
        let client = fixture.client(transport)
        do {
            _ = try await client.authenticatedUser()
            XCTFail("Expected bounded recovery to fail after the second throttle")
        } catch GitHubAPIClientError.rateLimited(let rate) {
            XCTAssertEqual(rate.kind, .secondary)
            XCTAssertEqual(rate.statusCode, 429)
            XCTAssertEqual(rate.resource, "core")
            XCTAssertEqual(rate.retryAt, Date(timeIntervalSince1970: 1_002))
        }
        let requests = await transport.requests
        XCTAssertEqual(requests.count, 2)
        XCTAssertEqual(fixture.clock.recordedDelays(), [.seconds(1)])
    }

    func testLongSecondaryThrottleFastFailsOtherReadsInThePartitionUntilDeadline() async throws {
        let body = Data(#"{"message":"You have exceeded a secondary rate limit."}"#.utf8)
        let transport = GitHubAPIFixture.Transport(replies: [
            .init(data: body, statusCode: 403),
            .init(data: try GitHubAPIFixture().data("authenticated_user")),
            .init(data: try GitHubAPIFixture().data("authenticated_user")),
        ])
        let client = fixture.client(transport)
        let deadline = Date(timeIntervalSince1970: 1_060)

        for path in ["/user", "/another-request"] {
            do {
                let _: GitHubReadFixture.User = try await client.api.get(path, operation: "user")
                XCTFail("Expected a secondary throttle too long for automatic recovery")
            } catch GitHubAPIClientError.rateLimited(let rate) {
                XCTAssertEqual(rate.kind, .secondary)
                XCTAssertEqual(rate.retryAt, deadline)
            }
        }
        let independent: GitHubReadFixture.User = try await client.api.getPublic("/user", operation: "user")
        XCTAssertEqual(independent.login, "octocat")
        fixture.clock.advance(by: 60)
        _ = try await client.authenticatedUser()
        let requests = await transport.requests
        XCTAssertEqual(requests.count, 3)
        XCTAssertEqual(fixture.clock.recordedDelays(), [])
    }

    func testPermission403WithExhaustedCountersIsStillAPermissionError() async throws {
        let message = "Resource not accessible by integration"
        let transport = GitHubAPIFixture.Transport(replies: [
            .init(data: Data(#"{"message":"\#(message)"}"#.utf8), statusCode: 403, headers: [
                "X-RateLimit-Remaining": "0", "X-RateLimit-Reset": "1001",
            ]),
        ])
        do {
            _ = try await fixture.client(transport).authenticatedUser()
            XCTFail("Expected a permission failure")
        } catch let error as GitHubAPIClientError {
            XCTAssertEqual(error, .requestFailed(statusCode: 403, message: message))
        }
        let requests = await transport.requests
        XCTAssertEqual(requests.count, 1)
        XCTAssertEqual(fixture.clock.recordedDelays(), [])
    }

    func testHTTP200GraphQLThrottleRecoversButMutationsSendOnce() async throws {
        let throttle = Data(#"{"data":null,"errors":[{"extensions":{"code":"RATE_LIMITED"},"message":"Try again"}]}"#.utf8)
        let transport = GitHubAPIFixture.Transport(replies: [
            .init(data: throttle, headers: ["X-RateLimit-Remaining": "0", "X-RateLimit-Reset": "1001"]),
            .init(data: Data(#"{"data":{"login":"fixture"}}"#.utf8)),
            .init(data: throttle, headers: ["X-RateLimit-Remaining": "0", "X-RateLimit-Reset": "1002"]),
            .init(statusCode: 429, headers: ["Retry-After": "1"]),
        ])
        let client = fixture.client(transport)
        let result: GitHubReadFixture.User = try await client.api.graphQL(
            operation: "query", query: "query { login }", variables: ["b": "second", "a": "first"]
        )
        XCTAssertEqual(result.login, "fixture")

        do {
            let _: GitHubReadFixture.User = try await client.api.graphQLMutation(
                operation: "mutate", query: "mutation { setLogin }", variables: ["login": "fixture"]
            )
            XCTFail("Expected the mutation to surface the throttle")
        } catch GitHubAPIClientError.rateLimited(let rate) {
            XCTAssertEqual(rate.kind, .primary)
            XCTAssertEqual(rate.statusCode, 200)
            XCTAssertEqual(rate.retryAt, Date(timeIntervalSince1970: 1_002))
        }
        do {
            try await client.api.rerunWorkflowJob(repository: XCTUnwrap(GitHubRepository(rawValue: "example/project")), jobID: 1)
            XCTFail("Expected the REST write to surface the throttle")
        } catch GitHubAPIClientError.rateLimited(let rate) {
            XCTAssertEqual(rate.kind, .secondary)
            XCTAssertEqual(rate.statusCode, 429)
        }
        let requests = await transport.requests
        XCTAssertEqual(requests.count, 4)
        XCTAssertEqual(requests[0].httpBody, requests[1].httpBody)
        XCTAssertEqual(fixture.clock.recordedDelays(), [.seconds(1)])
    }

    func testLastSubscriberCancellationCancelsRecoverySleep() async throws {
        let transport = GitHubAPIFixture.Transport(replies: [
            .init(statusCode: 429, headers: ["Retry-After": "1"]),
        ])
        let sleeper = BlockingSleeper()
        let client = fixture.client(transport, sleep: sleeper.sleep)
        let read = Task { try await client.authenticatedUser() }
        try await fixture.eventually { await sleeper.started }
        read.cancel()
        do {
            _ = try await read.value
            XCTFail("Expected cancellation during recovery")
        } catch is CancellationError {}
        try await fixture.eventually { await sleeper.cancelled }
        let requests = await transport.requests
        XCTAssertEqual(requests.count, 1)
    }

    private actor BlockingSleeper {
        private(set) var started = false
        private(set) var cancelled = false

        func sleep(_ duration: Duration) async throws {
            started = true
            do {
                try await Task.sleep(for: .seconds(30))
            } catch is CancellationError {
                cancelled = true
                throw CancellationError()
            }
        }
    }
}
