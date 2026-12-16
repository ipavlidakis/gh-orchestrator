import Foundation

/// The credentials returned by GitHub. The caller decides where to store them.
public struct GitHubSession: Codable, Equatable, Sendable {
    /// The token used to authenticate requests.
    public let accessToken: String
    /// The token scheme GitHub returned.
    public let tokenType: String
    /// The scope names GitHub granted.
    public let scopes: [String]
    /// The refresh token, when GitHub includes one.
    public let refreshToken: String?
    /// The access token's expiration date, if GitHub specifies a lifetime.
    public let accessTokenExpirationDate: Date?
    /// The refresh token's expiration date, if GitHub specifies a lifetime.
    public let refreshTokenExpirationDate: Date?
    /// The account login, when known.
    public let username: String?

    /// Creates a session from credentials supplied by the caller.
    public init(
        accessToken: String,
        tokenType: String,
        scopes: [String] = [],
        refreshToken: String? = nil,
        accessTokenExpirationDate: Date? = nil,
        refreshTokenExpirationDate: Date? = nil,
        username: String? = nil
    ) {
        self.accessToken = accessToken
        self.tokenType = tokenType
        self.scopes = scopes
        self.refreshToken = refreshToken
        self.accessTokenExpirationDate = accessTokenExpirationDate
        self.refreshTokenExpirationDate = refreshTokenExpirationDate
        self.username = username
    }

    package func withUsername(_ username: String) -> GitHubSession {
        GitHubSession(
            accessToken: accessToken,
            tokenType: tokenType,
            scopes: scopes,
            refreshToken: refreshToken,
            accessTokenExpirationDate: accessTokenExpirationDate,
            refreshTokenExpirationDate: refreshTokenExpirationDate,
            username: username
        )
    }
}
