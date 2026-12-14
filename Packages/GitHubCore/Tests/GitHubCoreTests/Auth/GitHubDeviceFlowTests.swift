import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import XCTest
@testable import GitHubCore

@MainActor
final class GitHubDeviceFlowTests: XCTestCase {
    private let fixture = GitHubAPIFixture()

    func testStartDeviceAuthorizationPostsSuppliedClientIDAndScopesWithoutCredentials() async throws {
        let transport = GitHubAPIFixture.Transport(replies: [
            .init(data: try fixture.data("device_authorization")),
        ])
        let client = fixture.makeClient(
            transport: transport,
            credentials: GitHubAPIFixture.Credentials(result: .failure(.credentialSourceAccessed))
        )
        let configuration = oauthConfiguration(scopes: [" repo ", "workflow", "repo", ""])

        let authorization = try await client.deviceFlow.startDeviceAuthorization(configuration: configuration)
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
        XCTAssertEqual(try fixture.body(of: request), "client_id=client%2Bid&scope=repo%20workflow")
    }

    func testStartDeviceAuthorizationOmitsUnrequestedScopes() async throws {
        let transport = GitHubAPIFixture.Transport(replies: [.init(data: try fixture.data("device_authorization"))])
        let client = fixture.makeClient(transport: transport)

        _ = try await client.deviceFlow.startDeviceAuthorization(configuration: oauthConfiguration(scopes: []))
        let requests = await transport.requests
        let request = try XCTUnwrap(requests.first)

        XCTAssertEqual(try fixture.body(of: request), "client_id=client%2Bid")
    }

    func testPollReturnsSessionWithUserResolvedUsingTheNewToken() async throws {
        let transport = GitHubAPIFixture.Transport(replies: [
            .init(data: try fixture.data("token_exchange_success")),
            .init(data: try fixture.data("authenticated_user")),
        ])
        let client = fixture.makeClient(
            transport: transport,
            credentials: GitHubAPIFixture.Credentials(result: .failure(.credentialSourceAccessed))
        )
        let configuration = oauthConfiguration()

        let result = try await client.deviceFlow.pollDeviceAuthorization(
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
            try fixture.body(of: tokenRequest),
            "client_id=client%2Bid&device_code=device-code&grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code"
        )
        XCTAssertEqual(userRequest.url?.absoluteString, "https://enterprise.example/api/v3/user")
        XCTAssertEqual(userRequest.value(forHTTPHeaderField: "Authorization"), "Bearer access-token")
    }

    func testPollPreservesPendingAndSlowDownIntervals() async throws {
        let transport = GitHubAPIFixture.Transport(replies: [
            .init(data: Data(#"{"error":"authorization_pending"}"#.utf8)),
            .init(data: Data(#"{"error":"slow_down","interval":9}"#.utf8)),
            .init(data: Data(#"{"error":"slow_down","interval":20}"#.utf8)),
        ])
        let client = fixture.makeClient(transport: transport)
        let configuration = oauthConfiguration()

        for expectedInterval in [5, 10, 20] {
            let result = try await client.deviceFlow.pollDeviceAuthorization(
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
        let transport = GitHubAPIFixture.Transport(replies: [.init(data: Data(error.utf8))])
        let client = fixture.makeClient(transport: transport)

        do {
            _ = try await client.deviceFlow.pollDeviceAuthorization(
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

    private func oauthConfiguration(scopes: [String] = ["repo"]) -> OAuthAppConfiguration {
        OAuthAppConfiguration(
            clientID: " client+id ",
            scopes: scopes,
            deviceCodeURL: URL(string: "https://login.enterprise.example/authorize/device")!,
            accessTokenURL: URL(string: "https://login.enterprise.example/exchange")!
        )
    }

}
