/// The GitHub account associated with authenticated requests.
public struct GitHubAuthenticatedUser: Codable, Equatable, Sendable {
    /// The GitHub account login.
    public let login: String

    /// Creates an authenticated user value with the given login.
    public init(login: String) {
        self.login = login
    }
}
