import Foundation

/// The pull request information used for notification evaluation and delivery.
public struct RepositoryNotificationPullRequest: Sendable {
    let number: Int
    let title: String
    let url: URL
    let authorLogin: String?
    let reviewStatus: ReviewStatus
    let comments: [UnresolvedReviewCommentItem]
    let workflowRuns: [WorkflowRunItem]
    let workflowAttempts: [Int: Int]

    public init(
        number: Int,
        title: String,
        url: URL,
        authorLogin: String? = nil,
        reviewStatus: ReviewStatus = .none,
        comments: [UnresolvedReviewCommentItem] = [],
        workflowRuns: [WorkflowRunItem] = [],
        workflowAttempts: [Int: Int] = [:]
    ) {
        self.number = number
        self.title = title
        self.url = url
        self.authorLogin = authorLogin
        self.reviewStatus = reviewStatus
        self.comments = comments
        self.workflowRuns = workflowRuns
        self.workflowAttempts = workflowAttempts
    }
}
