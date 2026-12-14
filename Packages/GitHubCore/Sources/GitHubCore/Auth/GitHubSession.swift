import Foundation

public struct GitHubSession: Codable, Equatable, Sendable {
    public let accessToken: String
    public let tokenType: String
    public let scopes: [String]
    public let refreshToken: String?
    public let accessTokenExpirationDate: Date?
    public let refreshTokenExpirationDate: Date?
    public let username: String?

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
}
