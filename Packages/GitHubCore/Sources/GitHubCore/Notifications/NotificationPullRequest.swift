import GitHubCoreModels
import Foundation

/// Pull request identity and the requested review, comment, and Actions data.
public struct NotificationPullRequest: Sendable {
    public let number: Int
    public let title: String
    public let url: URL
    public let authorLogin: String?
    public let reviewStatus: ReviewStatus
    public internal(set) var unresolvedComments: [UnresolvedReviewCommentSnapshot] = []
    public internal(set) var workflowRuns: [WorkflowRunItem] = []
    /// The current attempt for each returned run, keyed by Actions run ID.
    public internal(set) var workflowAttempts: [Int: Int] = [:]
}
