import Foundation

/// An invalid token response or a token exchange failure reported by GitHub.
public enum GitHubTokenExchangeError: Equatable, LocalizedError, Sendable {
    /// GitHub returned an OAuth error instead of a session.
    case authorizationFailed(error: String, description: String?, documentationURL: URL?)
    /// The response did not contain a usable access token.
    case missingAccessToken
    /// The response did not specify the token scheme.
    case missingTokenType

    /// A description suitable for display during sign-in.
    public var errorDescription: String? {
        switch self {
        case .authorizationFailed(let error, let description, let documentationURL):
            let details = [description, documentationURL?.absoluteString]
                .compactMap { $0 }
                .filter { !$0.isEmpty }
                .joined(separator: " ")

            if details.isEmpty {
                return "GitHub token exchange failed with \(error)."
            }

            return "GitHub token exchange failed with \(error): \(details)"
        case .missingAccessToken:
            return "GitHub token exchange response did not include an access token."
        case .missingTokenType:
            return "GitHub token exchange response did not include a token type."
        }
    }
}
