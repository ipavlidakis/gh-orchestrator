/// The GraphQL connection sizes used by the pull request search.
public struct PullRequestSnapshotQueryLimits: Equatable, Sendable {
    /// The maximum number of search matches fetched per page.
    public let searchResultLimit: Int
    /// The maximum number of review threads fetched per pull request.
    public let reviewThreadLimit: Int
    /// The maximum number of recent comments fetched per review thread.
    public let reviewThreadCommentLimit: Int
    /// The maximum number of check runs and status contexts fetched per pull request.
    public let checkContextLimit: Int

    /// Creates query limits, clamping each connection size to GitHub's 1–100 range.
    public init(
        searchResultLimit: Int,
        reviewThreadLimit: Int,
        reviewThreadCommentLimit: Int,
        checkContextLimit: Int
    ) {
        func clampConnectionLimit(_ limit: Int) -> Int {
            min(max(limit, 1), 100)
        }

        self.searchResultLimit = clampConnectionLimit(searchResultLimit)
        self.reviewThreadLimit = clampConnectionLimit(reviewThreadLimit)
        self.reviewThreadCommentLimit = clampConnectionLimit(reviewThreadCommentLimit)
        self.checkContextLimit = clampConnectionLimit(checkContextLimit)
    }
}
