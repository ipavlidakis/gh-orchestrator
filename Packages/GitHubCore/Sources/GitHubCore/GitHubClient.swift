import GitHubCoreModels
import Foundation

/// The entry point for GitHub operations.
///
/// Create a client with your dependencies, then call operations directly on it.
/// Reuse the client across requests to share equivalent reads and credential-scoped caches.
/// Your app or CLI presents sign-in instructions and stores the returned session.
public struct GitHubClient: Sendable {
    private(set) var api: URLSessionGitHubAPIClient
    let now: @Sendable () -> Date
    let dashboardServiceID = UUID()
    let actionsRetries = ActionsRetryCoordinator()
    let actionsInsightsService: ActionsInsightsService
    let actionsJobsEnrichmentService: ActionsJobsEnrichmentService

    /// Creates a client that shares equivalent in-flight reads.
    public init(
        transport: any GitHubHTTPTransport,
        credentialSource: any GitHubCredentialSource,
        apiBaseURL: URL,
        graphQLURL: URL,
        now: @escaping @Sendable () -> Date,
        metricsRecorder: (any GitHubRequestMetricsRecording)? = nil
    ) {
        self.init(
            transport: transport, credentialSource: credentialSource, apiBaseURL: apiBaseURL,
            graphQLURL: graphQLURL, now: now, metricsRecorder: metricsRecorder, readPolicy: .sharingOnly
        )
    }

    /// Creates a client with caller-supplied endpoints, credentials, transport, and read policy.
    ///
    /// Supply `readPolicy` to enable conditional REST requests or bounded throttle recovery.
    /// An injected `sleep` must observe cancellation and use the same time base as `now`.
    public init(
        transport: any GitHubHTTPTransport,
        credentialSource: any GitHubCredentialSource,
        apiBaseURL: URL,
        graphQLURL: URL,
        now: @escaping @Sendable () -> Date,
        metricsRecorder: (any GitHubRequestMetricsRecording)? = nil,
        readPolicy: GitHubReadPolicy,
        sleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) }
    ) {
        let api = URLSessionGitHubAPIClient(
            transport: transport,
            credentialSource: credentialSource,
            apiBaseURL: apiBaseURL,
            graphQLURL: graphQLURL,
            now: now,
            metricsRecorder: metricsRecorder,
            readPolicy: readPolicy,
            sleep: sleep
        )
        self.api = api
        self.now = now
        actionsInsightsService = ActionsInsightsService()
        actionsJobsEnrichmentService = ActionsJobsEnrichmentService()
    }

    /// Cancels pending reads and discards retained responses in the selected credential partition.
    ///
    /// Invalidate authenticated reads after sign-out, or invalidate the relevant partition before
    /// forcing a refresh. Reads started after this call share fresh work. Active throttle deadlines
    /// still apply to the same credentials, and pending operations throw `CancellationError`.
    public func invalidateReads(in scope: GitHubReadPolicy.Scope = .authenticated) async {
        let generation = await api.invalidateReads(in: scope)
        if scope == .authenticated {
            await discardAuthenticatedReads(before: generation)
        }
    }

    /// Commits a new authenticated session, or signs out when `session` is nil.
    ///
    /// The caller must persist the supplied value to this client's credential source or throw
    /// without changing it. The client serializes persistence with read credential pinning,
    /// cancels old authenticated reads and resets authenticated throttle state on success.
    /// Public reads, cached responses and throttle state stay in their own partition.
    public func replaceAuthenticatedSession(
        with session: GitHubSession?,
        persist: @Sendable (GitHubSession?) throws -> Void
    ) async throws {
        let generation = try await api.reads.replaceSession(with: session, persist: persist)
        await discardAuthenticatedReads(before: generation)
    }

    /// Retires cached work and diagnostics for the supplied credential cache identity.
    ///
    /// Pass the identity supplied by the credential source when its account signs out or
    /// changes. A delayed retirement has no effect on a newer cache identity.
    public func retireAuthenticatedSession(cacheIdentity: UUID) async {
        guard let generation = await api.reads.retireSession(cacheIdentity: cacheIdentity) else { return }
        await discardAuthenticatedReads(before: generation)
    }

    private func discardAuthenticatedReads(before generation: UInt64) async {
        await actionsInsightsService.discardReads(before: generation)
        await actionsJobsEnrichmentService.discardReads(before: generation)
    }

    /// Pins the current credentials for this client's reads inside a compound operation.
    ///
    /// Use the supplied client for reads in the closure and its child tasks. Independent
    /// consumers still share equivalent requests for that session. A new session observed by
    /// the original client or explicit invalidation cancels the scoped reads. Throws if signed out.
    public func withAuthenticatedReads<Result: Sendable>(
        _ operation: @Sendable (GitHubClient) async throws -> Result
    ) async throws -> Result {
        var scoped = self
        scoped.api = try await api.pinCredentials().client
        try await scoped.api.checkPinnedRead()
        let result = try await operation(scoped)
        try await scoped.api.checkPinnedRead()
        return result
    }

    /// Returns a client bound to the current authenticated generation, with the same transport and read policy.
    ///
    /// Use it for a consumer whose displayed data and later commands belong to one session.
    /// After sign-out or session replacement, reads and writes through it cannot use the new credentials.
    /// A mutation already sent to GitHub can still return its outcome. Obtain a fresh client from
    /// the original runtime for a new consumer. Throws if signed out or the binding was superseded.
    public func authenticatedSessionClient() async throws -> Self {
        let scoped = try await pinnedForPullRequestWrite()
        try await scoped.api.checkCurrentCredentialSession()
        return scoped
    }

    func pinnedForPullRequestWrite() async throws -> Self {
        var scoped = self
        scoped.api = try await api.pinCredentials().client
        return scoped
    }

    /// Returns the GitHub account for the credentials currently supplied by the caller.
    public func authenticatedUser() async throws -> GitHubAuthenticatedUser {
        try await api.authenticatedUser()
    }

    /// Requests device and user codes. The caller opens the verification URL and presents the user code.
    public func startDeviceAuthorization(
        configuration: OAuthAppConfiguration
    ) async throws -> GitHubDeviceAuthorization {
        try await api.deviceFlow.startDeviceAuthorization(configuration: configuration)
    }

    /// Checks the result of a device authorization request.
    ///
    /// Use the interval from the preceding response, in seconds. On success, the caller owns persistence of the returned session.
    public func pollDeviceAuthorization(
        configuration: OAuthAppConfiguration,
        deviceCode: String,
        interval: Int
    ) async throws -> GitHubDeviceAuthorizationPollResult {
        try await api.deviceFlow.pollDeviceAuthorization(
            configuration: configuration,
            deviceCode: deviceCode,
            interval: interval
        )
    }
}
