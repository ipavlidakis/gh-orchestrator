/// Supplies the current session when an authenticated request starts.
public protocol GitHubCredentialSource: Sendable {
    /// Returns the current session, or nil when the caller has signed out.
    func loadSession() throws -> GitHubSession?
}
