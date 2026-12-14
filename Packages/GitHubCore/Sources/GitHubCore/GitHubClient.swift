import Foundation

/// The entry point for GitHub operations.
///
/// Create a client with your dependencies, then call operations directly on it.
/// Reuse the client across requests to reuse its credential-scoped Actions caches.
/// Your app or CLI presents sign-in instructions and stores the returned session.
public struct GitHubClient: Sendable {
    let api: URLSessionGitHubAPIClient
    let now: @Sendable () -> Date
    let actionsInsightsService: ActionsInsightsService
    let actionsJobsEnrichmentService: ActionsJobsEnrichmentService

    /// Creates a client with caller-supplied endpoints, credentials, transport, and time.
    public init(
        transport: any GitHubHTTPTransport,
        credentialSource: any GitHubCredentialSource,
        apiBaseURL: URL,
        graphQLURL: URL,
        now: @escaping @Sendable () -> Date,
        metricsRecorder: (any GitHubRequestMetricsRecording)? = nil
    ) {
        let api = URLSessionGitHubAPIClient(
            transport: transport,
            credentialSource: credentialSource,
            apiBaseURL: apiBaseURL,
            graphQLURL: graphQLURL,
            now: now,
            metricsRecorder: metricsRecorder
        )
        self.api = api
        self.now = now
        actionsInsightsService = ActionsInsightsService(client: api)
        actionsJobsEnrichmentService = ActionsJobsEnrichmentService(client: api)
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
