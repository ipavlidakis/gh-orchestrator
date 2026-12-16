import GitHubCoreModels
extension GitHubClient {
    /// Reads the current lifecycle state directly from GitHub for confirmation.
    public func pullRequestLifecycleStatus(_ address: PullRequestAddress) async throws -> PRLifecycleStatus {
        try await withAuthenticatedReads { try await $0.freshLifecycleStatus(address) }
    }

    /// Applies a lifecycle action after comparing the displayed state with a fresh, credential-pinned read.
    ///
    /// - Returns: The requested state confirmed by GitHub, including when it was already applied.
    /// - Throws: ``PRActionRejection`` for a stale baseline or unavailable transition, or
    ///   ``PRWriteUnconfirmed`` if a write may have applied and a read cannot confirm it.
    public func updatePullRequestLifecycle(
        _ address: PullRequestAddress, action: PRLifecycleAction, expected: PRLifecycleStatus
    ) async throws -> PRLifecycleStatus {
        let pinned = try await pinnedForPullRequestWrite()
        let current = try await pinned.freshLifecycleStatus(address)
        guard current.id == expected.id else { throw PRActionRejection.staleLifecycle }
        if action.isApplied(to: current) { return current }
        guard current.hasSameState(as: expected) else { throw PRActionRejection.staleLifecycle }
        guard current.permits(action) else { throw PRActionRejection.unavailableLifecycle }

        struct Input: Encodable { let pullRequestId: String }
        struct Variables: Encodable { let input: Input }
        struct Result: Decodable { let action: Payload? }
        struct Payload: Decodable { let pullRequest: PRLifecycleStatus? }
        let mutation = action.mutation
        let inputType = mutation.prefix(1).uppercased() + mutation.dropFirst() + "Input"
        do {
            let result: Result = try await pinned.mutatePullRequest(operation: mutation, query: """
            mutation PRLifecycle($input: \(inputType)!) {
              action: \(mutation)(input: $input) { pullRequest { \(PRLifecycleStatus.fields) } }
            }
            """, variables: Variables(input: Input(pullRequestId: current.id)))
            guard let updated = result.action?.pullRequest, updated.id == current.id,
                  action.isApplied(to: updated) else { throw missingPullRequestMutation() }
            return updated
        } catch let error as PRWriteUnconfirmed {
            if let updated = try? await pinned.freshLifecycleStatus(address),
               updated.id == current.id, action.isApplied(to: updated) { return updated }
            throw error
        }
    }

    private func freshLifecycleStatus(_ address: PullRequestAddress) async throws -> PRLifecycleStatus {
        let operation = "pullRequestLifecycleStatus"
        await invalidatePullRequestPreflight(address, operation: operation)
        return try await fetchPullRequest(address, after: nil, operation: operation, fields: PRLifecycleStatus.fields)
    }
}
