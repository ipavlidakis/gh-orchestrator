/// Retains only the cache for the most recently observed credentials.
actor CredentialCache<Value: Sendable> {
    private var current: (session: GitHubSession, cache: Value)?

    func value(for session: GitHubSession, create: @Sendable () -> Value) -> Value {
        if let current, current.session == session {
            return current.cache
        }
        let cache = create()
        current = (session, cache)
        return cache
    }
}
