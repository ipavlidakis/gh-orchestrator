import Foundation

/// A pull request's list metadata, unresolved review comments, and check status.
public struct PullRequestSnapshotItem: Equatable, Identifiable, Sendable {
    public let repository: GitHubRepository
    public let number: Int
    public let title: String
    public let url: URL
    public let authorLogin: String?
    public let isDraft: Bool
    public let createdAt: Date?
    public let updatedAt: Date
    public let reviewStatus: ReviewStatus
    public let mergeable: MergeableState
    public let unresolvedReviewThreadCount: Int
    public let unresolvedReviewComments: [UnresolvedReviewCommentSnapshot]
    public let checkRollupState: CheckRollupState
    public let checkRuns: [CheckRunSnapshot]
    public let statusContexts: [StatusContextSnapshot]

    /// The head and credential scope for a dashboard listing row.
    public let dashboardRevision: DashboardPullRequestRevision?

    /// The stable identity formed from the normalized repository name and pull request number.
    public var id: String {
        "\(repository.normalizedLookupKey)#\(number)"
    }

    /// Creates a snapshot item from pull request metadata, review status, and the loaded check results.
    public init(
        repository: GitHubRepository,
        number: Int,
        title: String,
        url: URL,
        authorLogin: String? = nil,
        isDraft: Bool,
        createdAt: Date? = nil,
        updatedAt: Date,
        reviewStatus: ReviewStatus,
        mergeable: MergeableState = .unknown,
        unresolvedReviewThreadCount: Int,
        unresolvedReviewComments: [UnresolvedReviewCommentSnapshot],
        checkRollupState: CheckRollupState,
        checkRuns: [CheckRunSnapshot],
        statusContexts: [StatusContextSnapshot],
        dashboardRevision: DashboardPullRequestRevision? = nil
    ) {
        self.repository = repository
        self.number = number
        self.title = title
        self.url = url
        self.authorLogin = authorLogin
        self.isDraft = isDraft
        self.createdAt = createdAt
        self.updatedAt = updatedAt
        self.reviewStatus = reviewStatus
        self.mergeable = mergeable
        self.unresolvedReviewThreadCount = unresolvedReviewThreadCount
        self.unresolvedReviewComments = unresolvedReviewComments
        self.checkRollupState = checkRollupState
        self.checkRuns = checkRuns
        self.statusContexts = statusContexts
        self.dashboardRevision = dashboardRevision
    }
}
