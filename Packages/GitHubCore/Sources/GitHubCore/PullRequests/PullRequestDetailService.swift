/// Reads and updates pull request details and diffs through the GitHub API.
public struct PullRequestDetailService: PullRequestDetailLoading, PullRequestDiffLoading {
    let client: any GitHubAPIClient

    init(client: any GitHubAPIClient) {
        self.client = client
    }

    /// Loads pull request details and a page of head-commit checks. Pass `nil` for the first page.
    public func summary(_ address: PullRequestAddress, checksAfter: String? = nil) async throws -> PRSummary {
        let result: PRSummary = try await pullRequest(address, after: checksAfter, fields: """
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

    static let reviewerFields = "id login name avatarUrl(size: 56) url"
    static let reviewRequestsFields = """
    reviewRequests(first: 100) {
      pageInfo { hasNextPage endCursor }
      nodes { id requestedReviewer {
        __typename
        ... on User { \(reviewerFields) }
        ... on Bot { id login avatarUrl(size: 56) url }
      } }
    }
    """

    static let reactionFields = "viewerCanReact reactionGroups { content viewerHasReacted reactors { totalCount } }"
    static let commentFields = "id body bodyHTML url createdAt author { login avatarUrl(size: 56) url } \(reactionFields)"
    static let deletableCommentFields = "\(commentFields) viewerDidAuthor viewerCanDelete"
    static let reviewCommentFields = "\(deletableCommentFields) pullRequestReview { id }"
    func missingMutation() -> GitHubAPIClientError {
        .invalidResponse(message: "GitHub did not confirm this action. Refresh the conversation before trying again.")
    }

    func pullRequest<T: Decodable>(_ address: PullRequestAddress, after: String?, fields: String) async throws -> T {
        let query = PullRequestDetailQuery(address: address, after: after, fields: fields)
        guard let pullRequest: T = try await query.fetch(using: client) else { throw missingPullRequest() }
        return pullRequest
    }

    func missingPullRequest() -> GitHubAPIClientError {
        .invalidResponse(message: "This pull request could not be loaded. Check repository access and sign in again if needed.")
    }
}
