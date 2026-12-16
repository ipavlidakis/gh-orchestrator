import GitHubCoreModels
actor ActionsRetryCoordinator {
    struct Key: Hashable, Sendable {
        let generation: UInt64
        let repository: String
        let runID: Int
        // GitHub assigns a new job ID for each attempt of a job.
        let jobID: Int?
        let runAttempt: Int?
    }

    private var active: Set<Key> = []

    func perform(_ key: Key, operation: @Sendable () async throws -> Void) async throws {
        guard active.count < 32, !active.contains(where: { current in
            guard current.generation == key.generation, current.repository == key.repository,
                  current.runID == key.runID else { return false }
            if let jobID = current.jobID, let requested = key.jobID { return jobID == requested }
            if let attempt = current.runAttempt, let requested = key.runAttempt { return attempt == requested }
            return true
        }) else { throw ActionsCheckError.retryInProgress }

        active.insert(key)
        defer { active.remove(key) }
        try await operation()
    }
}
