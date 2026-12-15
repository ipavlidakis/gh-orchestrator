/// The unresolved, non-outdated review threads and readable comments within the requested limits.
public struct DashboardReviewComments: Codable, Equatable, Sendable {
    /// The number of unresolved threads in the bounded read.
    public let threadCount: Int
    /// The comments containing a readable body and a link to the original review.
    public let comments: [UnresolvedReviewCommentSnapshot]

    /// Creates the bounded review result for a single verified pull request revision.
    public init(threadCount: Int, comments: [UnresolvedReviewCommentSnapshot]) {
        self.threadCount = threadCount
        self.comments = comments
    }
}
