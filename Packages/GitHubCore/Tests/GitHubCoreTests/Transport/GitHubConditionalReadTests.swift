import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import XCTest
@testable import GitHubCore

@MainActor
final class GitHubConditionalReadTests: XCTestCase {
    private let fixture = GitHubReadFixture()

    func testConditionalRevalidationUsesBodyAndRecordsWireStatus() async throws {
        let metrics = GitHubAPIFixture.RecordingMetrics()
        let lastModified = "Wed, 21 Oct 2015 07:28:00 GMT"
        let transport = GitHubAPIFixture.Transport(replies: [
            reply("first", headers: ["Last-Modified": lastModified]),
            .init(statusCode: 304, headers: ["ETag": "W/\"first\""]),
            reply("second", headers: ["ETag": "\"second\""]),
            .init(statusCode: 304),
        ])
        let client = fixture.client(transport, metrics: metrics)
        var users: [String] = []
        for _ in 0..<4 { users.append(try await user(client).login) }
        let requests = await transport.requests
        let records = await metrics.records

        XCTAssertEqual(users, ["first", "first", "second", "second"])
        XCTAssertEqual(requests.map { $0.value(forHTTPHeaderField: "If-Modified-Since") }, [nil, lastModified, nil, nil])
        XCTAssertEqual(requests.map { $0.value(forHTTPHeaderField: "If-None-Match") }, [nil, nil, "W/\"first\"", "\"second\""])
        XCTAssertEqual(records.map(\.statusCode), [200, 304, 200, 304])
        XCTAssertEqual(records[1].decodedResponseBytes, 0)
    }

    func testMissingValidatorBytesOrPermissionNeverYieldsUnmatchedBodyOn304() async throws {
        let transport = GitHubAPIFixture.Transport(replies: [
            reply("unvalidated"), .init(statusCode: 304),
            .init(headers: ["ETag": "\"empty\""]), .init(statusCode: 304),
            reply("private", headers: ["ETag": "\"private\""]),
            .init(data: Data(#"{"message":"Resource not accessible by integration"}"#.utf8), statusCode: 403),
            .init(statusCode: 304),
        ])
        let client = fixture.client(transport)
        _ = try await user(client)
        for _ in 0..<3 {
            do {
                _ = try await user(client)
                XCTFail("Expected an invalid response")
            } catch let error as GitHubAPIClientError {
                guard case .invalidResponse = error else { return XCTFail("Unexpected error: \(error)") }
            }
        }
        _ = try await user(client)
        do {
            _ = try await user(client)
            XCTFail("Expected a permission failure")
        } catch let error as GitHubAPIClientError {
            XCTAssertEqual(error, .requestFailed(statusCode: 403, message: "Resource not accessible by integration"))
        }
        do {
            _ = try await user(client)
            XCTFail("Expected the denied representation to be discarded")
        } catch let error as GitHubAPIClientError {
            guard case .invalidResponse = error else { return XCTFail("Unexpected error: \(error)") }
        }
        let requests = await transport.requests
        XCTAssertEqual(requests.map { $0.value(forHTTPHeaderField: "If-None-Match") }, [
            nil, nil, nil, nil, nil, "\"private\"", nil,
        ])
    }

    func testPublicAndAuthenticatedReadsWithMatchingURLStayIsolated() async throws {
        let transport = GitHubAPIFixture.Transport(replies: [
            reply("authenticated", headers: ["ETag": "\"private\""]),
            reply("public", headers: ["ETag": "\"public\""]),
            .init(statusCode: 304), .init(statusCode: 304),
            reply("fresh", headers: ["ETag": "\"fresh\""]), .init(statusCode: 304),
        ])
        let client = fixture.client(transport)
        _ = try await user(client)
        _ = try await publicUser(client)
        let authenticated = try await user(client)
        let anonymous = try await publicUser(client)
        await client.invalidateReads()
        let fresh = try await user(client)
        let stillAnonymous = try await publicUser(client)
        let requests = await transport.requests

        XCTAssertEqual([authenticated.login, anonymous.login, fresh.login, stillAnonymous.login], [
            "authenticated", "public", "fresh", "public",
        ])
        XCTAssertEqual(Set(requests.compactMap(\.url)).count, 1)
        XCTAssertEqual(requests.map { $0.value(forHTTPHeaderField: "If-None-Match") }, [
            nil, nil, "\"private\"", "\"public\"", nil, "\"public\"",
        ])
        XCTAssertNil(requests[1].value(forHTTPHeaderField: "Authorization"))
        XCTAssertFalse(requests[1].httpShouldHandleCookies)
    }

    func testRetentionIsBoundedByCountBytesAndLifetime() async throws {
        let short = reply("first", headers: ["ETag": "\"first\""])
        let oversized = reply(String(repeating: "a", count: 40), headers: ["ETag": "\"large\""])
        let transport = GitHubAPIFixture.Transport(replies: [
            short, short, short, .init(statusCode: 304), short, oversized, short,
        ])
        let client = fixture.client(transport, policy: GitHubReadPolicy(
            maximumCachedResponses: 1, maximumCachedBytes: 32, cacheLifetime: 10, maximumRetryDelay: nil
        ))

        _ = try await user(client, path: "/user?page=1")
        _ = try await user(client, path: "/user?page=2")
        _ = try await user(client, path: "/user?page=1")
        _ = try await user(client, path: "/user?page=1")
        fixture.clock.advance(by: 10)
        _ = try await user(client, path: "/user?page=1")
        _ = try await user(client, path: "/user?page=1")
        _ = try await user(client, path: "/user?page=1")

        let requests = await transport.requests
        XCTAssertEqual(requests.map { $0.value(forHTTPHeaderField: "If-None-Match") }, [
            nil, nil, nil, "\"first\"", nil, "\"first\"", nil,
        ])
    }

    func testWireKeyIncludesOriginOperationRepresentationAndRequestInputs() throws {
        let baseURL = try XCTUnwrap(URL(string: "https://api.example.test/user?page=1"))
        let scope = GitHubReadCoordinator.Scope(partition: .authenticated, generation: 1)
        var request = URLRequest(url: baseURL)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.httpBody = Data(#"{"variables":{"page":1}}"#.utf8)

        func key(_ request: URLRequest, operation: String = "user") -> GitHubReadCoordinator.Key {
            .init(request: request, operation: operation, kind: .graphQL, scope: scope)
        }

        let original = key(request)
        XCTAssertNotEqual(original, key(request, operation: "anotherOperation"))
        for url in [
            "http://api.example.test/user?page=1", "https://api.example.test:8443/user?page=1",
            "https://other.example.test/user?page=1", "https://api.example.test/user?page=2",
        ] {
            var other = request
            other.url = URL(string: url)
            XCTAssertNotEqual(original, key(other))
        }
        var other = request
        other.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        XCTAssertNotEqual(original, key(other))
        other = request
        other.setValue("2022-11-28", forHTTPHeaderField: "X-GitHub-Api-Version")
        XCTAssertNotEqual(original, key(other))
        other = request
        other.httpBody = Data(#"{"variables":{"page":2}}"#.utf8)
        XCTAssertNotEqual(original, key(other))
    }

    private func user(_ client: GitHubClient, path: String = "/user") async throws -> GitHubReadFixture.User {
        try await client.api.get(path, operation: "user")
    }

    private func publicUser(_ client: GitHubClient) async throws -> GitHubReadFixture.User {
        try await client.api.getPublic("/user", operation: "user")
    }

    private func reply(_ login: String, headers: [String: String]? = nil) -> GitHubAPIFixture.Transport.Reply {
        .init(data: Data(#"{"login":"\#(login)"}"#.utf8), headers: headers)
    }
}
