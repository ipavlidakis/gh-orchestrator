import GitHubCoreModels
extension GitHubClient {
    /// Merges the pull request or enables or disables auto-merge as specified by the request.
    ///
    /// Supply the last reviewed head commit and base branch with the request. The client
    /// rechecks both and verifies that the merge method and viewer permissions allow the action.
    /// - Returns: The resulting merge or auto-merge state confirmed by GitHub.
    /// - Throws: ``GitHubAPIClientError`` if the pull request changed, the action is unavailable,
    ///   or GitHub rejects it. Throws ``PRWriteUnconfirmed`` if a fresh read cannot confirm
    ///   the outcome after GitHub may have applied the action.
    public func mergePullRequest(_ address: PullRequestAddress, request: PRMergeRequest) async throws -> PRMergeUpdate {
        let pinned = try await pinnedForPullRequestWrite()
        let current = try await pinned.pullRequestWritePreflight(address)
        guard let id = current.id, !id.isEmpty, !request.expectedHeadOID.isEmpty, current.headRefOid == request.expectedHeadOID, current.baseRefName == request.expectedBaseRefName else {
            throw GitHubAPIClientError.invalidResponse(message: "The pull request head or base branch changed. Refresh and review it before confirming again.")
        }
        if isConfirmed(current.state, autoMerge: current.autoMergeRequest, for: request) {
            return PRMergeUpdate(id: id, state: current.state, autoMergeRequest: current.autoMergeRequest)
        }
        let mutation: String, inputType: String, permitted: Bool
        switch request.action {
        case .merge:
            (mutation, inputType, permitted) = ("mergePullRequest", "MergePullRequestInput", current.canMerge(method: request.method, bypassRules: request.bypassRules))
        case .enableAutoMerge:
            (mutation, inputType, permitted) = ("enablePullRequestAutoMerge", "EnablePullRequestAutoMergeInput", !request.bypassRules && current.canEnableAutoMerge(method: request.method))
        case .disableAutoMerge:
            (mutation, inputType, permitted) = ("disablePullRequestAutoMerge", "DisablePullRequestAutoMergeInput", !request.bypassRules && current.state == "OPEN" && current.viewerCanDisableAutoMerge == true && current.autoMergeRequest?.mergeMethod == request.method)
        }
        guard permitted else {
            throw GitHubAPIClientError.invalidResponse(message: "This action is no longer available. Refresh merge status to check permissions, repository methods and requirements.")
        }
        try Task.checkCancellation()
        struct Input: Encodable { let pullRequestId: String; let mergeMethod: PRMergeMethod?; let expectedHeadOid: String? }
        struct Variables: Encodable { let input: Input }
        struct Result: Decodable { let action: Payload? }
        struct Payload: Decodable { let pullRequest: PRMergeUpdate? }
        let disabling = request.action == .disableAutoMerge
        do {
            let result: Result = try await pinned.mutatePullRequest(operation: mutation, query: """
            mutation PRMerge($input: \(inputType)!) {
              action: \(mutation)(input: $input) { pullRequest { id state autoMergeRequest { mergeMethod } } }
            }
            """, variables: Variables(input: Input(pullRequestId: id, mergeMethod: disabling ? nil : request.method, expectedHeadOid: disabling ? nil : request.expectedHeadOID)))
            guard let updated = result.action?.pullRequest, updated.id == id,
                  isConfirmed(updated.state, autoMerge: updated.autoMergeRequest, for: request) else {
                throw missingPullRequestMutation()
            }
            return updated
        } catch let error as PRWriteUnconfirmed {
            guard let latest = try? await pinned.pullRequestWritePreflight(address), latest.id == id,
                  latest.headRefOid == request.expectedHeadOID, latest.baseRefName == request.expectedBaseRefName,
                  isConfirmed(latest.state, autoMerge: latest.autoMergeRequest, for: request) else { throw error }
            return PRMergeUpdate(id: id, state: latest.state, autoMergeRequest: latest.autoMergeRequest)
        }
    }

    private func isConfirmed(_ state: String, autoMerge: PRAutoMergeRequest?, for request: PRMergeRequest) -> Bool {
        switch request.action {
        case .merge: state == "MERGED"
        case .enableAutoMerge: state == "MERGED" || (state == "OPEN" && autoMerge?.mergeMethod == request.method)
        case .disableAutoMerge: state == "OPEN" && autoMerge == nil
        }
    }
}
