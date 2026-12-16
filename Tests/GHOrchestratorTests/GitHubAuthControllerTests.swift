import GitHubCoreModels
import Foundation
import Synchronization
import XCTest
@testable import GHOrchestrator
import GHOrchestratorCore
import struct GHOrchestratorCore.GitHubSession
import struct GHOrchestratorCore.OAuthAppConfiguration
import GitHubCore

@MainActor
final class GitHubAuthControllerTests: XCTestCase {
    func testInitialStateIsNotConfiguredWhenClientIDIsMissing() async {
        let transport = AppGitHubFixtureTransport()
        let controller = controller(clientID: nil, transport: transport)

        controller.startSignIn()
        XCTAssertEqual(controller.state, .notConfigured)
        let requests = await transport.requests
        XCTAssertTrue(requests.isEmpty)
    }

    func testStartSignInRequestsDeviceCodeAndOpensVerificationPage() async throws {
        let transport = AppGitHubFixtureTransport([.init(Self.deviceAuthorization)])
        let urlOpener = RecordingURLOpener()
        let controller = controller(
            transport: transport,
            urlOpener: urlOpener,
            sleep: { try await Task.sleep(for: $0) }
        )
        defer { controller.cancelSignIn() }

        controller.startSignIn()
        await waitUntil("device authorization state") {
            controller.state == .authorizing(
                userCode: "WDJB-MJHT",
                verificationURI: URL(string: "https://github.com/login/device")!
            )
        }

        XCTAssertEqual(urlOpener.openedURLs, [URL(string: "https://github.com/login/device")!])
        let requests = await transport.requests
        XCTAssertEqual(requests.map { $0.url?.path }, ["/login/device/code"])
        let body = try XCTUnwrap(requests.first?.httpBody)
        XCTAssertEqual(
            Set(String(decoding: body, as: UTF8.self).split(separator: "&")),
            ["client_id=abc123", "scope=repo"]
        )
    }

    func testStartSignInPollsUntilAuthenticatedAndStoresResolvedAccount() async throws {
        let transport = AppGitHubFixtureTransport([
            .init(Self.deviceAuthorization),
            .init(#"{"error":"authorization_pending"}"#),
            .init(#"{"error":"slow_down"}"#),
            .init(Self.token),
            .init(#"{"login":"octocat"}"#),
        ])
        let store = AppGitHubFixtureCredentialStore()
        let sleeper = RecordingDeviceAuthorizationSleeper()
        let controller = controller(transport: transport, store: store, sleep: { try await sleeper.sleep($0) })

        controller.startSignIn()
        await waitUntil("authenticated state") {
            controller.state == .authenticated(username: "octocat")
        }

        let requests = await transport.requests
        XCTAssertEqual(requests.map { $0.url?.path }, [
            "/login/device/code", "/login/oauth/access_token", "/login/oauth/access_token",
            "/login/oauth/access_token", "/user",
        ])
        XCTAssertTrue(requests.dropLast().allSatisfy { $0.value(forHTTPHeaderField: "Authorization") == nil })
        XCTAssertEqual(requests.last?.value(forHTTPHeaderField: "Authorization"), "Bearer access-token")
        for request in requests[1...3] {
            XCTAssertEqual(request.httpMethod, "POST")
            XCTAssertEqual(
                Set(String(decoding: try XCTUnwrap(request.httpBody), as: UTF8.self).split(separator: "&")),
                ["client_id=abc123", "device_code=device-code", "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code"]
            )
        }
        let recordedDurations = await sleeper.recordedDurations
        XCTAssertEqual(recordedDurations, [.seconds(5), .seconds(5), .seconds(10)])
        let saved = try XCTUnwrap(store.loadSession())
        XCTAssertEqual(saved.username, "octocat")
        XCTAssertEqual(saved.scopes, ["repo"])
        XCTAssertEqual(saved.accessToken, "access-token")
    }

    func testSignOutDeletesStoredSessionAndReturnsToSignedOut() async throws {
        let store = AppGitHubFixtureCredentialStore(session: GitHubSession(
            accessToken: "access-token",
            tokenType: "bearer",
            username: "octocat"
        ))
        let controller = controller(transport: AppGitHubFixtureTransport(), store: store)
        XCTAssertEqual(controller.state, .authenticated(username: "octocat"))

        controller.signOut()

        await waitUntil("sign-out") { controller.state == .signedOut }
        XCTAssertNil(try store.loadSession())
    }

    func testSignOutDuringAccountLookupDiscardsLateToken() async throws {
        let transport = DelayedAccountTransport()
        let store = AppGitHubFixtureCredentialStore()
        let recorder = RecordingAuthMetrics()
        let controller = controller(transport: transport, store: store, recorder: recorder)

        controller.startSignIn()
        await waitUntil("account lookup") { await transport.accountIsPending }
        controller.signOut()
        await waitUntil("sign-out") { controller.state == .signedOut }
        await transport.finishAccountLookup()
        await waitUntil("completed account request") {
            await recorder.lastOperation == "authenticatedUser"
        }

        XCTAssertEqual(controller.state, .signedOut)
        XCTAssertNil(try store.loadSession())
    }

    func testCancelDiscardsLateTokenAndKeepsRestoredAccount() async throws {
        let transport = DelayedAccountTransport()
        let saved = GitHubSession(accessToken: "restored-token", tokenType: "Bearer", username: "restored")
        let store = AppGitHubFixtureCredentialStore(session: saved)
        let recorder = RecordingAuthMetrics()
        let controller = controller(transport: transport, store: store, recorder: recorder)

        controller.startSignIn()
        await waitUntil("account lookup") { await transport.accountIsPending }
        controller.cancelSignIn()
        await transport.finishAccountLookup()
        await waitUntil("completed account request") {
            await recorder.lastOperation == "authenticatedUser"
        }

        XCTAssertEqual(controller.state, .authenticated(username: "restored"))
        XCTAssertEqual(try store.loadSession(), saved)
    }

    func testBackendPreservesTypedDenialAndServerExpiration() async throws {
        let denial = GitHubCoreModels.GitHubDeviceAuthorizationError.accessDenied(description: nil, documentationURL: nil)
        for (errorCode, expected) in [("access_denied", denial), ("expired_token", .expiredToken)] {
            let transport = AppGitHubFixtureTransport([
                .init(Self.deviceAuthorization),
                .init("{\"error\":\"\(errorCode)\"}"),
            ])
            let store = AppGitHubFixtureCredentialStore()
            let backend = backend(transport: transport, store: store)
            backend.startSignIn { _ in }
            await waitUntil(errorCode) {
                if case .failed = backend.authentication { return true }
                return false
            }
            guard case .failed(let error) = backend.authentication else {
                return XCTFail("Expected a typed device authorization error.")
            }
            XCTAssertEqual(error as? GitHubCoreModels.GitHubDeviceAuthorizationError, expected)
            XCTAssertNil(try store.loadSession())
        }
    }

    func testDeviceExpiresDuringWaitWithoutSendingAnExpiredPoll() async throws {
        let transport = AppGitHubFixtureTransport([
            .init(Self.deviceAuthorization.replacingOccurrences(of: "\"expires_in\":900", with: "\"expires_in\":2")),
        ])
        let time = FixtureClock()
        let backend = backend(
            transport: transport,
            now: { time.now() },
            sleep: { duration in
                XCTAssertEqual(duration, .seconds(2))
                time.advance(by: 2)
            }
        )

        backend.startSignIn { _ in }
        await waitUntil("local expiry") {
            if case .failed(let error) = backend.authentication {
                return error as? GitHubCoreModels.GitHubDeviceAuthorizationError == .expiredToken
            }
            return false
        }
        let requests = await transport.requests
        XCTAssertEqual(requests.map { $0.url?.path }, ["/login/device/code"])
    }

    func testAccountSwitchAndSignOutDiscardDelayedAuthenticatedReads() async throws {
        let transport = DelayedAccountTransport(heldToken: "restored-token")
        let store = AppGitHubFixtureCredentialStore(session: GitHubSession(
            accessToken: "restored-token", tokenType: "Bearer", username: "restored"
        ))
        let backend = backend(transport: transport, store: store)
        let client = backend.client
        let oldRead = Task { try await client.withAuthenticatedReads { try await $0.authenticatedUser() } }
        await waitUntil("restored account read") { await transport.accountIsPending }

        backend.startSignIn { _ in }
        await waitUntil("replacement account") {
            if case .authenticated(username: "octocat") = backend.authentication { return true }
            return false
        }
        await transport.finishAccountLookup(login: "restored")
        await assertCancelled(oldRead)
        XCTAssertEqual(try store.loadSession()?.accessToken, "access-token")
        let newUser = try await client.authenticatedUser()
        XCTAssertEqual(newUser.login, "octocat")

        await transport.holdUserRequest(forToken: "access-token")
        let signedOutRead = Task { try await client.authenticatedUser() }
        await waitUntil("replacement account read") { await transport.accountIsPending }
        backend.signOut()
        await waitUntil("sign-out") {
            if case .signedOut = backend.authentication { return true }
            return false
        }
        await transport.finishAccountLookup()
        await assertCancelled(signedOutRead)
        XCTAssertNil(try store.loadSession())

        do {
            _ = try await client.authenticatedUser()
            XCTFail("Expected a signed-out client to reject an authenticated request.")
        } catch let error as GitHubCoreModels.GitHubAPIClientError {
            XCTAssertEqual(error, .missingSession)
        }
        let headers = await transport.accountAuthorizationHeaders
        XCTAssertEqual(headers, ["Bearer restored-token", "Bearer access-token", "Bearer access-token", "Bearer access-token"])
    }

    func testSignedHostRestoresAndDeletesAnIsolatedKeychainSession() async throws {
        let store = KeychainGitHubCredentialStore(
            service: "\(KeychainGitHubCredentialStore.defaultService).tests.\(UUID().uuidString)"
        )
        defer { try? store.deleteSession() }
        let saved = GitHubSession(
            accessToken: "keychain-fixture-token", tokenType: "Bearer", scopes: ["repo"], username: "keychain-fixture"
        )
        try store.saveSession(saved)
        let transport = AppGitHubFixtureTransport([.init(#"{"login":"keychain-fixture"}"#)])
        let backend = backend(transport: transport, store: store)
        let controller = GitHubAuthController(backend: backend)

        XCTAssertEqual(controller.state, .authenticated(username: "keychain-fixture"))
        let user = try await backend.client.authenticatedUser()
        XCTAssertEqual(user.login, "keychain-fixture")
        let requests = await transport.requests
        XCTAssertEqual(requests.first?.value(forHTTPHeaderField: "Authorization"), "Bearer keychain-fixture-token")

        controller.signOut()
        await waitUntil("Keychain sign-out") { controller.state == .signedOut }
        XCTAssertNil(try store.loadSession())
        let relaunched = GitHubAuthController(backend: self.backend(transport: transport, store: store))
        XCTAssertEqual(relaunched.state, .signedOut)
    }

    private func assertCancelled<T: Sendable>(
        _ task: Task<T, any Error>, file: StaticString = #filePath, line: UInt = #line
    ) async {
        do {
            _ = try await task.value
            XCTFail("Expected the old authenticated read to be cancelled", file: file, line: line)
        } catch is CancellationError {
        } catch {
            XCTFail("Unexpected error: \(error)", file: file, line: line)
        }
    }

    private func controller(
        clientID: String? = "abc123",
        transport: any GitHubCoreModels.GitHubHTTPTransport,
        store: AppGitHubFixtureCredentialStore = AppGitHubFixtureCredentialStore(),
        urlOpener: RecordingURLOpener = RecordingURLOpener(),
        sleep: @escaping @Sendable (Duration) async throws -> Void = { _ in },
        recorder: (any GitHubCoreModels.GitHubRequestMetricsRecording)? = nil
    ) -> GitHubAuthController {
        GitHubAuthController(
            backend: backend(clientID: clientID, transport: transport, store: store, sleep: sleep, recorder: recorder),
            urlOpener: urlOpener
        )
    }

    private func backend(
        clientID: String? = "abc123",
        transport: any GitHubCoreModels.GitHubHTTPTransport,
        store: any GitHubCredentialStore = AppGitHubFixtureCredentialStore(),
        now: @escaping @Sendable () -> Date = { Date() },
        sleep: @escaping @Sendable (Duration) async throws -> Void = { _ in },
        recorder: (any GitHubCoreModels.GitHubRequestMetricsRecording)? = nil
    ) -> SwiftGitHubBackend {
        SwiftGitHubBackend(
            configuration: OAuthAppConfiguration.resolve(clientID: clientID),
            credentialStore: store,
            transport: transport,
            apiBaseURL: URL(string: "https://api.example.test")!,
            graphQLURL: URL(string: "https://api.example.test/graphql")!,
            now: now,
            sleep: sleep,
            metricsRecorder: recorder
        )
    }

    private func waitUntil(_ description: String, condition: () async -> Bool) async {
        let deadline = ContinuousClock.now + .seconds(2)
        while ContinuousClock.now < deadline {
            if await condition() { return }
            try? await Task.sleep(for: .milliseconds(5))
        }
        XCTFail("Timed out waiting for \(description)")
    }

    nonisolated private static let deviceAuthorization = """
    {
      "device_code":"device-code","user_code":"WDJB-MJHT","verification_uri":"https://github.com/login/device",
      "expires_in":900,"interval":5
    }
    """
    nonisolated private static let token = #"{"access_token":"access-token","token_type":"bearer","scope":"repo"}"#

    private actor DelayedAccountTransport: GitHubCoreModels.GitHubHTTPTransport {
        private var heldToken: String
        private var account: CheckedContinuation<String, Never>?
        private(set) var accountAuthorizationHeaders: [String] = []
        var accountIsPending: Bool { account != nil }

        init(heldToken: String = "access-token") {
            self.heldToken = heldToken
        }

        func data(for request: URLRequest) async throws -> (Data, URLResponse) {
            let url = try XCTUnwrap(request.url)
            let body: String
            switch url.path {
            case "/login/device/code":
                body = GitHubAuthControllerTests.deviceAuthorization
            case "/login/oauth/access_token":
                body = GitHubAuthControllerTests.token
            case "/user":
                let header = try XCTUnwrap(request.value(forHTTPHeaderField: "Authorization"))
                accountAuthorizationHeaders.append(header)
                if header == "Bearer \(heldToken)" {
                    body = await withCheckedContinuation { account = $0 }
                } else {
                    body = #"{"login":"octocat"}"#
                }
            default:
                throw URLError(.resourceUnavailable)
            }
            return (Data(body.utf8), HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: nil)!)
        }

        func holdUserRequest(forToken token: String) {
            heldToken = token
        }

        func finishAccountLookup(login: String = "octocat") {
            account?.resume(returning: #"{"login":"\#(login)"}"#)
            account = nil
        }
    }

    private final class FixtureClock: Sendable {
        private let date = Mutex(Date(timeIntervalSince1970: 0))

        func now() -> Date { date.withLock { $0 } }

        func advance(by seconds: TimeInterval) {
            date.withLock { $0 = $0.addingTimeInterval(seconds) }
        }
    }

    private actor RecordingAuthMetrics: GitHubCoreModels.GitHubRequestMetricsRecording {
        private(set) var lastOperation: String?

        func record(_ request: GitHubCoreModels.GitHubRequestRecord) async {
            lastOperation = request.operation
        }
    }
}

final class AppGitHubFixtureCredentialStore: GitHubCredentialStore {
    private let session: Mutex<GitHubSession?>

    init(session: GitHubSession? = nil) {
        self.session = Mutex(session)
    }

    func loadSession() throws -> GitHubSession? {
        session.withLock { $0 }
    }

    func saveSession(_ session: GitHubSession) throws {
        self.session.withLock { $0 = session }
    }

    func deleteSession() throws {
        session.withLock { $0 = nil }
    }
}

private final class RecordingURLOpener: ExternalURLOpening, @unchecked Sendable {
    private(set) var openedURLs: [URL] = []

    func open(_ url: URL) -> Bool {
        openedURLs.append(url)
        return true
    }
}

private actor RecordingDeviceAuthorizationSleeper {
    private(set) var recordedDurations: [Duration] = []

    func sleep(_ duration: Duration) async throws {
        recordedDurations.append(duration)
    }
}
