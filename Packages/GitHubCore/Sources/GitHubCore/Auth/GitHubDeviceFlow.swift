import GitHubCoreHTTP
import GitHubCoreModels
import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

struct GitHubDeviceFlow: Sendable {
    let executor: GitHubRequestExecutor
    let authenticatedUser: @Sendable (GitHubSession) async throws -> GitHubAuthenticatedUser

    func startDeviceAuthorization(
        configuration: OAuthAppConfiguration
    ) async throws -> GitHubDeviceAuthorization {
        let deviceRequest = GitHubDeviceAuthorizationRequest(
            clientID: configuration.clientID,
            scopes: configuration.scopes
        )
        return try await postOAuthForm(
            deviceRequest.encodedForm(), to: configuration.deviceCodeURL, operation: "startDeviceAuthorization"
        )
    }

    func pollDeviceAuthorization(
        configuration: OAuthAppConfiguration,
        deviceCode: String,
        interval: Int
    ) async throws -> GitHubDeviceAuthorizationPollResult {
        let pollRequest = GitHubDeviceAccessTokenPollRequest(
            clientID: configuration.clientID,
            deviceCode: deviceCode
        )
        let tokenResponse: GitHubTokenExchangeResponse = try await postOAuthForm(
            pollRequest.encodedForm(),
            to: configuration.accessTokenURL,
            operation: "pollDeviceAuthorization"
        )

        if let errorCode = tokenResponse.error?.trimmingCharacters(in: .whitespacesAndNewlines), !errorCode.isEmpty {
            return try pollResult(for: errorCode, response: tokenResponse, fallbackInterval: interval)
        }

        let session = try tokenResponse.session(now: executor.now())
        let user = try await authenticatedUser(session)
        return .success(session.withUsername(user.login))
    }

    private func postOAuthForm<Response: Decodable>(
        _ form: Data, to url: URL, operation: String
    ) async throws -> Response {
        var request = URLRequest(url: url)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.setValue("application/x-www-form-urlencoded; charset=utf-8", forHTTPHeaderField: "Content-Type")
        request.httpBody = form

        return try await executor.response(for: request, operation: operation, failureContext: "GitHub OAuth token exchange")
    }

    private func pollResult(
        for errorCode: String,
        response: GitHubTokenExchangeResponse,
        fallbackInterval: Int
    ) throws -> GitHubDeviceAuthorizationPollResult {
        switch errorCode {
        case "authorization_pending":
            return .pending(nextInterval: max(fallbackInterval, 1))
        case "slow_down":
            let nextInterval = response.interval ?? (fallbackInterval + 5)
            return .pending(nextInterval: max(nextInterval, fallbackInterval + 5))
        case "expired_token", "token_expired":
            throw GitHubDeviceAuthorizationError.expiredToken
        case "access_denied":
            throw GitHubDeviceAuthorizationError.accessDenied(
                description: response.errorDescription,
                documentationURL: response.errorURI
            )
        case "device_flow_disabled":
            throw GitHubDeviceAuthorizationError.deviceFlowDisabled
        case "incorrect_client_credentials":
            throw GitHubDeviceAuthorizationError.incorrectClientCredentials
        case "incorrect_device_code":
            throw GitHubDeviceAuthorizationError.incorrectDeviceCode
        case "unsupported_grant_type":
            throw GitHubDeviceAuthorizationError.unsupportedGrantType
        default:
            throw GitHubDeviceAuthorizationError.authorizationFailed(
                error: errorCode,
                description: response.errorDescription,
                documentationURL: response.errorURI
            )
        }
    }
}
