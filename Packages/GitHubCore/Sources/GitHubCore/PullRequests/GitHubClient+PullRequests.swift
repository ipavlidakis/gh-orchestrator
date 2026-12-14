extension GitHubClient {
    /// Loads the pull request summary with a page of checks for its current head commit.
    ///
    /// Pass the preceding summary's check cursor as `checksAfter` to continue, or omit it
    /// for the first page.
    /// - Throws: ``GitHubAPIClientError`` if the request fails, the pull request is inaccessible,
    ///   or the returned check cursor is invalid.
    public func pullRequest(_ address: PullRequestAddress, checksAfter: String? = nil) async throws -> PRSummary {
        let result: PRSummary = try await fetchPullRequest(address, after: checksAfter, operation: "pullRequestSummary", fields: """
        id locked viewerCanUpdate title body bodyHTML state isDraft createdAt author { login avatarUrl(size: 56) url }
        headRefName baseRefName additions deletions changedFiles mergeable reviewDecision
        headRefOid mergeStateStatus isMergeQueueEnabled viewerCanMergeAsAdmin viewerCanEnableAutoMerge viewerCanDisableAutoMerge
        repository { mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed autoMergeAllowed viewerPermission }
        autoMergeRequest { mergeMethod }
        \(PullRequestGraphQLFields.reviewRequestsFields)
        commits(last: 1) { totalCount nodes { commit { statusCheckRollup {
          contexts(first: 100, after: $after) {
            pageInfo { hasNextPage endCursor }
            nodes {
              ... on CheckRun { name status conclusion detailsUrl }
              ... on StatusContext { context state targetUrl }
            }
          }
        } } } }
        """)
        _ = try result.checksPageInfo?.nextCursor(after: checksAfter)
        return result
    }

    func missingPullRequestMutation() -> GitHubAPIClientError {
        .invalidResponse(message: "GitHub did not confirm this action. Refresh the conversation before trying again.")
    }

    func fetchPullRequest<T: Decodable>(
        _ address: PullRequestAddress, after: String?, operation: String, fields: String
    ) async throws -> T {
        let query = PullRequestDetailQuery(address: address, after: after, fields: fields)
        guard let pullRequest: T = try await query.fetch(using: api, operation: operation) else { throw missingPullRequest() }
        return pullRequest
    }

    func missingPullRequest() -> GitHubAPIClientError {
        .invalidResponse(message: "This pull request could not be loaded. Check repository access and sign in again if needed.")
    }
}
