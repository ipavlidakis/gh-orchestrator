import Foundation

public struct OAuthAppConfiguration: Equatable, Sendable {
    public let clientID: String
    public let scopes: [String]
    public let deviceCodeURL: URL
    public let accessTokenURL: URL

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
