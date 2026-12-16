import Foundation
import protocol GHOrchestratorCore.ActionsInsightsLoading
import protocol GHOrchestratorCore.ActionsWorkflowJobListing
import protocol GHOrchestratorCore.ActionsWorkflowListing
import protocol GHOrchestratorCore.GitHubCredentialStore
import protocol GHOrchestratorCore.RepositoryListing
import enum GHOrchestratorCore.GitHubAuthenticationState
import struct GHOrchestratorCore.AppSettings
import struct GHOrchestratorCore.OAuthAppConfiguration
import GitHubCore
import Observation

/// Composes the in-process session, authenticated schedules, and typed feature adapters.
@MainActor
@Observable
final class SwiftGitHubBackend {
    enum Authentication {
        case notConfigured
        case signedOut
        case authorizing(userCode: String? = nil, verificationURI: URL? = nil)
        case authenticated(username: String)
        case failed(any Error)
    }

    let client: GitHubClient
    private(set) var authentication: Authentication

    private let configuration: GitHubCore.OAuthAppConfiguration?
    private let credentials: AppGitHubCredentials
    private let now: @Sendable () -> Date
    private let sleep: @Sendable (Duration) async throws -> Void
    private let onSessionChanged: @MainActor () -> Void
    private let xpcSession: (broker: XPCSessionBroker, connection: XPCBackendConnection)?
    private let rustAuthorization: Bool
    var isSessionAvailable: Bool { sessionUpdateTask == nil }

    @ObservationIgnored private var authorizationTask: Task<Void, Never>?
    @ObservationIgnored private var sessionUpdateTask: Task<Void, Never>?
    @ObservationIgnored private var sessionUpdateID: UUID?

    init(
        configuration: OAuthAppConfiguration.Resolution,
        credentialStore: any GitHubCredentialStore,
        transport: any GitHubHTTPTransport,
        apiBaseURL: URL = URL(string: "https://api.github.com")!,
        graphQLURL: URL = URL(string: "https://api.github.com/graphql")!,
        now: @escaping @Sendable () -> Date = { Date() },
        sleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) },
        metricsRecorder: (any GitHubRequestMetricsRecording)? = nil,
        xpcSession: (broker: XPCSessionBroker, connection: XPCBackendConnection)? = nil,
        rustAuthorization: Bool = false,
        onSessionChanged: @escaping @MainActor () -> Void = {}
    ) {
        let credentials = AppGitHubCredentials(store: credentialStore)
        self.credentials = credentials
        self.now = now
        self.sleep = sleep
        self.onSessionChanged = onSessionChanged
        self.xpcSession = xpcSession
        self.rustAuthorization = rustAuthorization
        let credentialSource: any GitHubCredentialSource = xpcSession == nil ? credentials : AnonymousCredentials()
        client = GitHubClient(
            transport: transport, credentialSource: credentialSource, apiBaseURL: apiBaseURL, graphQLURL: graphQLURL,
            now: now, metricsRecorder: metricsRecorder, readPolicy: .standard, sleep: sleep
        )
        switch configuration {
        case .configured(let configuration):
            self.configuration = GitHubCore.OAuthAppConfiguration(
                clientID: configuration.clientID, scopes: configuration.scopes,
                deviceCodeURL: configuration.deviceCodeURL, accessTokenURL: configuration.accessTokenURL
            )
            authentication = Self.restoreAuthentication(from: credentials, expiration: xpcSession == nil ? nil : now())
        case .notConfigured:
            self.configuration = nil
            authentication = .notConfigured
        }
    }

    deinit {
        authorizationTask?.cancel()
    }

    func makePullRequestService() -> any PullRequestDetailLoading {
        PullRequestBackend(client: client)
    }

    func makeDashboardDataSource() -> LiveDashboardDataSource {
        LiveDashboardDataSource(listing: client, details: client)
    }

    func makeDashboardRefreshScheduler(
        dataSource: (any DashboardDataSource)? = nil, sleeper: any DashboardSleepProviding
    ) -> DashboardRefreshScheduler {
        DashboardRefreshScheduler(dataSource: dataSource ?? makeDashboardDataSource(), sleeper: sleeper) { [weak self] in
            guard let self else { return false }
            return self.isSessionAvailable
        }
    }

    func makeNotificationPoller(
        settings: AppSettings, sleeper: any DashboardSleepProviding, authenticationState: GitHubAuthenticationState,
        onEvents: @escaping RepositoryNotificationPoller.EventHandler
    ) -> RepositoryNotificationPoller {
        RepositoryNotificationPoller(
            settings: settings, dataSource: LiveRepositoryNotificationDataSource(client: client), sleeper: sleeper,
            authenticationState: authenticationState, isSessionAvailable: { [weak self] in
                guard let self else { return false }
                return self.isSessionAvailable
            }, onEvents: onEvents
        )
    }

    func makePublicReleaseChecker(repository: GitHubRepository) -> ReleaseUpdateChecker {
        ReleaseUpdateChecker(client: client, repository: repository)
    }

    func makeSettingsService() -> any (RepositoryListing & ActionsWorkflowListing & ActionsWorkflowJobListing & ActionsInsightsLoading) {
        GitHubCoreSettingsService(client: client)
    }

    func startSignIn(onVerificationRequired: @escaping @MainActor (URL) -> Void) {
        guard let configuration, sessionUpdateTask == nil else { return }
        let priorAuthorization = authorizationTask
        priorAuthorization?.cancel()
        authentication = .authorizing()

        if rustAuthorization {
#if RUST_BACKEND_RUNTIME
            guard let xpcSession else {
                authentication = .failed(BackendXPCFailure.unavailable)
                return
            }
            authorizationTask = Task { [weak self] in
                do {
                    await priorAuthorization?.value
                    try Task.checkCancellation()
                    let channel = await xpcSession.connection.rustAuthorizationClient()
                    try Task.checkCancellation()
                    let session = try await RustOAuthFixtureAuthorization(client: channel, broker: xpcSession.broker)
                        .authorizeGitHub(configuration: configuration) { code, uri in
                            self?.authentication = .authorizing(userCode: code, verificationURI: uri)
                            onVerificationRequired(uri)
                        }
                    guard !Task.isCancelled, let self else { return }
                    guard let username = Self.username(in: session) else { throw UnresolvedAccount() }
                    self.authorizationTask = nil
                    self.onSessionChanged()
                    self.authentication = .authenticated(username: username)
                } catch {
                    guard !Task.isCancelled, let self else { return }
                    self.authorizationTask = nil
                    self.authentication = error is CancellationError
                        ? Self.restoreAuthentication(from: credentials, expiration: now()) : .failed(error)
                }
            }
#else
            authentication = .failed(BackendXPCFailure.unavailable)
#endif
            return
        }
        authorizationTask = Task { [weak self, client, now, sleep, xpcSession] in
            var authorization: UUID?
            do {
                authorization = try await xpcSession?.broker.beginAuthorization()
                let device = try await client.startDeviceAuthorization(configuration: configuration)
                try Task.checkCancellation()
                let expiration = device.expirationDate(from: now())
                self?.authentication = .authorizing(userCode: device.userCode, verificationURI: device.verificationURI)
                onVerificationRequired(device.verificationURI)

                var interval = device.interval
                while true {
                    try Task.checkCancellation()
                    let remaining = expiration.timeIntervalSince(now())
                    guard remaining > 0 else { throw GitHubDeviceAuthorizationError.expiredToken }
                    try await sleep(.seconds(min(Double(interval), remaining)))
                    try Task.checkCancellation()
                    guard now() < expiration else { throw GitHubDeviceAuthorizationError.expiredToken }

                    let result = try await client.pollDeviceAuthorization(
                        configuration: configuration, deviceCode: device.deviceCode, interval: interval
                    )
                    try Task.checkCancellation()
                    switch result {
                    case .pending(let nextInterval):
                        interval = nextInterval
                    case .success(let session):
                        guard let username = Self.username(in: session) else { throw UnresolvedAccount() }
                        self?.authorizationTask = nil
                        self?.updateSession(session, then: .authenticated(username: username), authorization: authorization)
                        return
                    }
                }
            } catch {
                if let authorization { await xpcSession?.broker.cancelAuthorization(authorization) }
                guard !Task.isCancelled, let self else { return }
                self.authorizationTask = nil
                if error is CancellationError {
                    self.authentication = Self.restoreAuthentication(from: credentials, expiration: xpcSession == nil ? nil : now())
                } else {
                    self.authentication = .failed(error)
                }
            }
        }
    }

    func cancelSignIn() {
        guard let authorizationTask else { return }
        authorizationTask.cancel()
        self.authorizationTask = nil
        authentication = Self.restoreAuthentication(from: credentials, expiration: xpcSession == nil ? nil : now())
    }

    func signOut() {
        authorizationTask?.cancel()
        authorizationTask = nil
        updateSession(nil, then: configuration == nil ? .notConfigured : .signedOut)
    }

    func sessionWasRejected() {
        guard case .authenticated = authentication else { return }
        authentication = .failed(BackendXPCFailure.signedOut)
    }

    private func updateSession(
        _ session: GitHubCore.GitHubSession?, then next: Authentication, authorization: UUID? = nil
    ) {
        let previousUpdate = sessionUpdateTask
        let updateID = UUID()
        sessionUpdateID = updateID
        sessionUpdateTask = Task { [weak self, client, credentials, xpcSession] in
            // A sign-out received during a save must delete the saved session before publishing.
            await previousUpdate?.value
            let result: Authentication
            do {
                if let xpcSession {
                    if let session, let authorization {
                        try await xpcSession.broker.commitAuthorization(session, using: authorization)
                    } else if session == nil {
                        try await xpcSession.connection.signOut()
                    } else {
                        throw CancellationError()
                    }
                } else {
                    try await client.replaceAuthenticatedSession(with: session) {
                        try credentials.replaceSession($0)
                    }
                }
                self?.onSessionChanged()
                result = next
            } catch {
                result = .failed(error)
            }
            guard let self, self.sessionUpdateID == updateID else { return }
            self.sessionUpdateTask = nil
            self.sessionUpdateID = nil
            self.authentication = result
        }
    }

    private static func restoreAuthentication(from credentials: AppGitHubCredentials, expiration: Date? = nil) -> Authentication {
        do {
            guard let session = try credentials.loadSession(), let username = username(in: session) else {
                return .signedOut
            }
            if let expiration, let deadline = session.accessTokenExpirationDate, deadline <= expiration {
                return .failed(XPCSessionControlError.expired)
            }
            return .authenticated(username: username)
        } catch {
            return .failed(error)
        }
    }

    private static func username(in session: GitHubCore.GitHubSession) -> String? {
        let username = session.username?.trimmingCharacters(in: .whitespacesAndNewlines)
        return username?.isEmpty == false ? username : nil
    }

    private struct UnresolvedAccount: LocalizedError {
        var errorDescription: String? {
            "GitHub login succeeded, but the connected account name could not be resolved."
        }
    }

    private struct AnonymousCredentials: GitHubCredentialSource {
        func loadSession() throws -> GitHubCore.GitHubSession? { nil }
    }
}
