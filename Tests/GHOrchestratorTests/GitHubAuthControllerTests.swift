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
    func testInitialStateIsNotConfiguredWhenClientIDIsMissing() {
        let controller = controller(clientID: nil, transport: AppGitHubFixtureTransport())

        XCTAssertEqual(controller.state, .notConfigured)
    }

    func testStartSignInRequestsDeviceCodeAndOpensVerificationPage() async throws {
        let transport = AppGitHubFixtureTransport([.init(Self.deviceAuthorization)])
        let urlOpener = RecordingURLOpener()
        let controller = controller(
            transport: transport,
            urlOpener: urlOpener,
            sleeper: CancellingDeviceAuthorizationSleeper()
        )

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
        let controller = controller(transport: transport, store: store, sleeper: sleeper)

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
        let recordedDurations = await sleeper.recordedDurations
        XCTAssertEqual(recordedDurations, [.seconds(5), .seconds(5), .seconds(10)])
        let saved = try XCTUnwrap(store.loadSession())
        XCTAssertEqual(saved.username, "octocat")
        XCTAssertEqual(saved.scopes, ["repo"])
        XCTAssertEqual(saved.accessToken, "access-token")
    }

    func testSignOutDeletesStoredSessionAndReturnsToSignedOut() throws {
        let store = AppGitHubFixtureCredentialStore(session: GitHubSession(
            accessToken: "access-token",
            tokenType: "bearer",
            username: "octocat"
        ))
        let controller = controller(transport: AppGitHubFixtureTransport(), store: store)
        XCTAssertEqual(controller.state, .authenticated(username: "octocat"))

        controller.signOut()

        XCTAssertEqual(controller.state, .signedOut)
        XCTAssertNil(try store.loadSession())
    }

    func testSignOutDuringAccountLookupDiscardsLateToken() async throws {
        let transport = DelayedAccountTransport()
        let store = AppGitHubFixtureCredentialStore()
        let recorder = GitHubRequestLogModel()
        let controller = controller(transport: transport, store: store, recorder: recorder)

        controller.startSignIn()
        await waitUntil("account lookup") { await transport.accountIsPending }
        controller.signOut()
        await transport.finishAccountLookup()
        await waitUntil("completed account request") {
            recorder.records.first?.endpoint == "api.example.test/user"
        }

        XCTAssertEqual(controller.state, .signedOut)
        XCTAssertNil(try store.loadSession())
    }

    private func controller(
        clientID: String? = "abc123",
        transport: any GitHubCore.GitHubHTTPTransport,
        store: AppGitHubFixtureCredentialStore = AppGitHubFixtureCredentialStore(),
        urlOpener: RecordingURLOpener = RecordingURLOpener(),
        sleeper: any DeviceAuthorizationSleepProviding = RecordingDeviceAuthorizationSleeper(),
        recorder: GitHubRequestLogModel? = nil
    ) -> GitHubAuthController {
        let credentials = AppGitHubCredentials(store: store)
        let client = GitHubClient(
            transport: transport,
            credentialSource: credentials,
            apiBaseURL: URL(string: "https://api.example.test")!,
            graphQLURL: URL(string: "https://api.example.test/graphql")!,
            now: { Date() },
            metricsRecorder: recorder
        )
        return GitHubAuthController(
            configurationProvider: StubGitHubOAuthConfigurationProvider(clientID: clientID),
            client: client,
            credentials: credentials,
            urlOpener: urlOpener,
            sleeper: sleeper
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

    private actor DelayedAccountTransport: GitHubCore.GitHubHTTPTransport {
        private var account: CheckedContinuation<String, Never>?
        var accountIsPending: Bool { account != nil }

        func data(for request: URLRequest) async throws -> (Data, URLResponse) {
            let url = try XCTUnwrap(request.url)
            let body: String
            switch url.path {
            case "/login/device/code":
                body = GitHubAuthControllerTests.deviceAuthorization
            case "/login/oauth/access_token":
                body = GitHubAuthControllerTests.token
            case "/user":
                body = await withCheckedContinuation { account = $0 }
            default:
                throw URLError(.resourceUnavailable)
            }
            return (Data(body.utf8), HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: nil)!)
        }

        func finishAccountLookup() {
            account?.resume(returning: #"{"login":"octocat"}"#)
            account = nil
        }
    }
}

private struct StubGitHubOAuthConfigurationProvider: GitHubOAuthConfigurationProviding {
    let clientID: String?

    func configurationResolution() -> OAuthAppConfiguration.Resolution {
        OAuthAppConfiguration.resolve(clientID: clientID)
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

private actor RecordingDeviceAuthorizationSleeper: DeviceAuthorizationSleepProviding {
    private(set) var recordedDurations: [Duration] = []

    func sleep(for duration: Duration) async throws {
        recordedDurations.append(duration)
    }
}

private struct CancellingDeviceAuthorizationSleeper: DeviceAuthorizationSleepProviding {
    func sleep(for duration: Duration) async throws {
        throw CancellationError()
    }
}
