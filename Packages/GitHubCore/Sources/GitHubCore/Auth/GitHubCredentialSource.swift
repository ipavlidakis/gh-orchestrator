/// Supplies the current session when an authenticated request starts.
public protocol GitHubCredentialSource: Sendable {
    /// Returns the current session, or nil when the caller has signed out.
    func loadSession() throws -> GitHubSession?

    /// Returns the session and its cache identity and lease from the same observation.
    ///
    /// The default implementation uses the existing session as the cache identity.
    func loadCredentialSnapshot() throws -> GitHubCredentialSnapshot?
}

public extension GitHubCredentialSource {
    func loadCredentialSnapshot() throws -> GitHubCredentialSnapshot? {
        try loadSession().map(GitHubCredentialSnapshot.init(session:))
    }
}
