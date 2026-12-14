public protocol GitHubCredentialSource: Sendable {
    func loadSession() throws -> GitHubSession?
}
