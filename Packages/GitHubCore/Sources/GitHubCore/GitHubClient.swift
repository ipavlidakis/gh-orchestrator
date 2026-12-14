import Foundation

/// A GitHub client configured by its caller. The caller owns sign-in and session persistence.
public struct GitHubClient: Sendable {
    let api: URLSessionGitHubAPIClient

    /// Creates a client with caller-supplied endpoints, credentials, transport, and time.
    public init(
        transport: any GitHubHTTPTransport,
        credentialSource: any GitHubCredentialSource,
        apiBaseURL: URL,
        graphQLURL: URL,
        now: @escaping @Sendable () -> Date,
        metricsRecorder: (any GitHubRequestMetricsRecording)? = nil
    ) {
        api = URLSessionGitHubAPIClient(
            transport: transport,
            credentialSource: credentialSource,
            apiBaseURL: apiBaseURL,
            graphQLURL: graphQLURL,
            now: now,
            metricsRecorder: metricsRecorder
        )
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
