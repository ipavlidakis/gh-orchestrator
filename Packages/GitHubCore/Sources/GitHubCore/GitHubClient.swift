import Foundation

/// A GitHub client configured by its caller. The caller owns sign-in and session persistence.
public struct GitHubClient: Sendable {
    let api: URLSessionGitHubAPIClient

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

    public func authenticatedUser() async throws -> GitHubAuthenticatedUser {
        try await api.authenticatedUser()
    }

    public func startDeviceAuthorization(
        configuration: OAuthAppConfiguration
    ) async throws -> GitHubDeviceAuthorization {
        try await api.startDeviceAuthorization(configuration: configuration)
    }

    public func pollDeviceAuthorization(
        configuration: OAuthAppConfiguration,
        deviceCode: String,
        interval: Int
    ) async throws -> GitHubDeviceAuthorizationPollResult {
        try await api.pollDeviceAuthorization(
            configuration: configuration,
            deviceCode: deviceCode,
            interval: interval
        )
    }
}
