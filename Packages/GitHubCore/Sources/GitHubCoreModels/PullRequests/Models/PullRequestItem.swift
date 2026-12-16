import Foundation

/// A pull request with review state, checks, and any associated Actions workflow runs.
public struct PullRequestItem: Codable, Equatable, Hashable, Identifiable, Sendable {
    public let repository: GitHubRepository
    /// The repository-scoped GitHub pull request number.
    public let number: Int
    public let title: String
    public let url: URL
    public let authorLogin: String?
    public let isDraft: Bool
    public let createdAt: Date?
    public let updatedAt: Date
    public let reviewStatus: ReviewStatus
    /// GitHub's reported mergeability, when available.
    public let mergeable: MergeableState?
    /// The number of review threads that remain unresolved.
    public let unresolvedReviewThreadCount: Int
    /// The unresolved review comments included in the supplied snapshot.
    public let unresolvedReviewComments: [UnresolvedReviewCommentItem]
    /// The combined status of the pull request's checks.
    public let checkRollupState: CheckRollupState
    /// Checks and status contexts shown outside the Actions workflow runs.
    public let externalChecks: [ExternalCheckItem]
    /// The Actions workflow runs referenced by the pull request's checks.
    public let workflowRuns: [WorkflowRunItem]

    /// The normalized repository identity followed by the pull request number.
    public var id: String {
        "\(repository.normalizedLookupKey)#\(number)"
    }

    /// Creates an enriched pull request from its identity, review state, and checks.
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
        mergeable: MergeableState? = nil,
        unresolvedReviewThreadCount: Int,
        unresolvedReviewComments: [UnresolvedReviewCommentItem] = [],
        checkRollupState: CheckRollupState,
        externalChecks: [ExternalCheckItem] = [],
        workflowRuns: [WorkflowRunItem] = []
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
        self.externalChecks = externalChecks
        self.workflowRuns = workflowRuns
    }
}
