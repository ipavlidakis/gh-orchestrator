import Foundation

struct GitHubTokenExchangeResponse: Decodable, Sendable {
    let accessToken: String?
    let tokenType: String?
    let scope: String?
    let refreshToken: String?
    let expiresIn: Int?
    let refreshTokenExpiresIn: Int?
    let interval: Int?
    let error: String?
    let errorDescription: String?
    let errorURI: URL?

    func session(
        username: String? = nil,
        now: Date
    ) throws -> GitHubSession {
        if let error {
            throw GitHubTokenExchangeError.authorizationFailed(
                error: error,
                description: errorDescription,
                documentationURL: errorURI
            )
        }

        guard let accessToken, !accessToken.isEmpty else {
            throw GitHubTokenExchangeError.missingAccessToken
        }

        guard let tokenType, !tokenType.isEmpty else {
            throw GitHubTokenExchangeError.missingTokenType
        }

        return GitHubSession(
            accessToken: accessToken,
            tokenType: tokenType,
            scopes: Self.normalizedScopes(scope),
            refreshToken: refreshToken,
            accessTokenExpirationDate: expirationDate(after: expiresIn, from: now),
            refreshTokenExpirationDate: expirationDate(after: refreshTokenExpiresIn, from: now),
            username: username?.trimmingCharacters(in: .whitespacesAndNewlines)
        )
    }

    private static func normalizedScopes(_ scope: String?) -> [String] {
        guard let scope else {
            return []
        }

        return scope
            .split(whereSeparator: { $0 == "," || $0.isWhitespace })
            .map(String.init)
            .filter { !$0.isEmpty }
    }

    private func expirationDate(after duration: Int?, from now: Date) -> Date? {
        guard let duration, duration > 0 else {
            return nil
        }

        return now.addingTimeInterval(TimeInterval(duration))
    }

    enum CodingKeys: String, CodingKey {
        case accessToken = "access_token"
        case tokenType = "token_type"
        case scope
        case refreshToken = "refresh_token"
        case expiresIn = "expires_in"
        case refreshTokenExpiresIn = "refresh_token_expires_in"
        case interval
        case error
        case errorDescription = "error_description"
        case errorURI = "error_uri"
    }
}

public enum GitHubTokenExchangeError: Equatable, LocalizedError, Sendable {
    case authorizationFailed(error: String, description: String?, documentationURL: URL?)
    case missingAccessToken
    case missingTokenType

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
