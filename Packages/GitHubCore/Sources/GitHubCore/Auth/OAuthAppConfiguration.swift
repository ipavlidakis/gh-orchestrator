import Foundation

/// The caller's GitHub OAuth configuration for device authorization.
public struct OAuthAppConfiguration: Equatable, Sendable {
    /// The registered OAuth application identifier.
    public let clientID: String
    /// The scope names to request during sign-in.
    public let scopes: [String]
    /// The endpoint that issues device and user codes.
    public let deviceCodeURL: URL
    /// The endpoint to poll for the access token.
    public let accessTokenURL: URL

    /// Creates an OAuth configuration from explicit application values and endpoints.
    public init(
        clientID: String,
        scopes: [String],
        deviceCodeURL: URL,
        accessTokenURL: URL
    ) {
        self.clientID = clientID.trimmingCharacters(in: .whitespacesAndNewlines)
        var seenScopes = Set<String>()
        self.scopes = scopes
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty && seenScopes.insert($0).inserted }
        self.deviceCodeURL = deviceCodeURL
        self.accessTokenURL = accessTokenURL
    }
}
