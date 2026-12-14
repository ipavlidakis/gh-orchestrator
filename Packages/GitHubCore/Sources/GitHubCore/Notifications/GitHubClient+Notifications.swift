extension GitHubClient {
    /// Reads the configured signals for all open pull requests in each repository.
    ///
    /// The compound read pins credentials for every repository and page. Inspect each signal's
    /// coverage before replacing saved state. An inaccessible or incomplete repository does
    /// not invalidate complete results for other repositories.
    /// - Throws: If the client is signed out, credentials change, or the task is cancelled.
    public func notificationSnapshots(
        for requests: [NotificationRepositoryRequest]
    ) async throws -> [NotificationRepositorySnapshot] {
        guard !requests.isEmpty else { return [] }
        return try await withAuthenticatedReads { client in
            try await BoundedConcurrency().map(requests, limit: 4) { request in
                try await NotificationRepositoryReader(client: client, request: request).load()
            }
        }
    }
}
