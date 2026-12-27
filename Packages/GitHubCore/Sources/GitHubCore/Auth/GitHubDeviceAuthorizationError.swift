import Foundation

/// A device sign-in failure reported by GitHub.
public enum GitHubDeviceAuthorizationError: Equatable, LocalizedError, Sendable {
    /// The user declined the authorization request.
    case accessDenied(description: String?, documentationURL: URL?)
    /// The device code expired before sign-in completed.
    case expiredToken
    /// The OAuth application has device flow disabled.
    case deviceFlowDisabled
    /// GitHub rejected the OAuth client credentials.
    case incorrectClientCredentials
    /// GitHub rejected the supplied device code.
    case incorrectDeviceCode
    /// GitHub rejected the device authorization grant type.
    case unsupportedGrantType
    /// GitHub returned an authorization failure with an unrecognized error code.
    case authorizationFailed(error: String, description: String?, documentationURL: URL?)

    /// A description suitable for display during sign-in.
    public var errorDescription: String? {
        switch self {
        case .accessDenied(let description, let documentationURL):
            return message(
                prefix: "GitHub sign-in was cancelled.",
                description: description,
                documentationURL: documentationURL
            )
        case .expiredToken:
            return "The GitHub device sign-in code expired. Start sign-in again."
        case .deviceFlowDisabled:
            return "GitHub device flow is not enabled for this OAuth app."
        case .incorrectClientCredentials:
            return "The configured GitHub OAuth client ID is invalid for device flow."
        case .incorrectDeviceCode:
            return "GitHub rejected the device authorization code. Start sign-in again."
        case .unsupportedGrantType:
            return "GitHub rejected the device-flow grant type."
        case .authorizationFailed(let error, let description, let documentationURL):
            return message(
                prefix: "GitHub device authorization failed with \(error).",
                description: description,
                documentationURL: documentationURL
            )
        }
    }

    private func message(
        prefix: String,
        description: String?,
        documentationURL: URL?
    ) -> String {
        let details = [description, documentationURL?.absoluteString]
            .compactMap { $0 }
            .filter { !$0.isEmpty }
            .joined(separator: " ")

        guard !details.isEmpty else {
            return prefix
        }

        return "\(prefix) \(details)"
    }
}
