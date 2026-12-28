import GitHubCoreModels
extension GitHubClient {
    /// Loads the pull request summary with a page of checks for its current head commit.
    ///
    /// Pass the preceding summary's check cursor as `checksAfter` to continue, or omit it
    /// for the first page.
    /// - Throws: ``GitHubAPIClientError`` if the request fails, the pull request is inaccessible,
    ///   or the returned check cursor is invalid.
    public func pullRequest(_ address: PullRequestAddress, checksAfter: String? = nil) async throws -> PRSummary {
        let result: PRSummary = try await fetchPullRequest(address, after: checksAfter, operation: "pullRequestSummary", fields: """
        \(pullRequestSummaryFields)
        \(pullRequestCheckFields)
        """)
        _ = try result.checksPageInfo?.nextCursor(after: checksAfter)
        return result
    }

    /// Loads pull request metadata and review requests without fetching check contexts.
    /// - Throws: ``GitHubAPIClientError`` if the request fails or the pull request is inaccessible.
    public func pullRequestSummary(_ address: PullRequestAddress) async throws -> PRSummary {
        try await fetchPullRequestSummary(address, operation: "pullRequestSummary")
    }

    func pullRequestWritePreflight(_ address: PullRequestAddress) async throws -> PRSummary {
        let operation = "pullRequestWritePreflight"
        await invalidatePullRequestPreflight(address, operation: operation)
        return try await fetchPullRequestSummary(address, operation: operation)
    }

    private func fetchPullRequestSummary(_ address: PullRequestAddress, operation: String) async throws -> PRSummary {
        try await fetchPullRequest(address, after: nil, operation: operation, fields: """
        \(pullRequestSummaryFields)
        participants(first: 100) { totalCount nodes { login avatarUrl(size: 56) url } }
        commits(first: 1) { totalCount }
        """)
    }

    /// Loads one page of check runs and legacy status contexts and identifies their head commit.
    ///
    /// Omit `after` for the first page. Discard a continuation page if its head differs from the
    /// head of the preceding page. Throws if GitHub rejects the request or returns an invalid cursor.
    public func pullRequestChecks(_ address: PullRequestAddress, after: String? = nil) async throws -> PRCheckPage {
        let pinned = try await api.pinCredentials()
        let query = PullRequestDetailQuery(
            address: address, after: after, fields: "headRefOid \(pullRequestCheckFields)"
        )
        guard let result: PRCheckPage = try await query.fetch(using: pinned.client, operation: "pullRequestChecks") else {
            throw missingPullRequest()
        }
        try await pinned.client.checkPinnedRead()
        _ = try result.checks.pageInfo.nextCursor(after: after)
        return result.stamping(DashboardPullRequestRevision(
            address: address, headOID: result.headRefOid,
            readCoordinator: ObjectIdentifier(pinned.client.reads), generation: pinned.generation
        ))
    }

    private var pullRequestSummaryFields: String {
        """
        id locked isArchived viewerCanUpdate viewerDidAuthor viewerCanClose viewerCanReopen title body bodyHTML state isDraft createdAt author { login avatarUrl(size: 56) url }
        headRefName baseRefName additions deletions changedFiles mergeable reviewDecision
        baseRefOid headRefOid mergeStateStatus isMergeQueueEnabled viewerCanMergeAsAdmin viewerCanEnableAutoMerge viewerCanDisableAutoMerge
        repository { mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed autoMergeAllowed viewerPermission }
        autoMergeRequest { mergeMethod }
        \(PullRequestGraphQLFields.reviewRequestsFields)
        """
    }

    private var pullRequestCheckFields: String {
        """
        commits(last: 1) { totalCount nodes { commit { statusCheckRollup {
          contexts(first: 100, after: $after) {
            pageInfo { hasNextPage endCursor }
            nodes {
              ... on CheckRun { id name status conclusion detailsUrl checkSuite { app { slug } } }
              ... on StatusContext { context state targetUrl }
            }
          }
        } } } }
        """
    }

    func missingPullRequestMutation() -> PRWriteUnconfirmed {
        PRWriteUnconfirmed(reason: nil)
    }

    func mutatePullRequest<Response: Decodable, Variables: Encodable>(
        operation: String, query: String, variables: Variables
    ) async throws -> Response {
        try Task.checkCancellation()
        do {
            return try await api.graphQLMutation(operation: operation, query: query, variables: variables, confirmingWrite: true)
        } catch is CancellationError {
            throw missingPullRequestMutation()
        } catch let error as URLSessionGitHubAPIClient.GraphQLWriteUnconfirmed {
            throw PRWriteUnconfirmed(reason: error.localizedDescription)
        } catch let error as GitHubAPIClientError {
            switch error {
            case .transportFailed, .invalidResponse:
                throw PRWriteUnconfirmed(reason: error.localizedDescription)
            case .requestFailed(let status, _) where status == 408 || status >= 500:
                throw PRWriteUnconfirmed(reason: error.localizedDescription)
            default:
                throw error
            }
        } catch is DecodingError {
            throw missingPullRequestMutation()
        }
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
