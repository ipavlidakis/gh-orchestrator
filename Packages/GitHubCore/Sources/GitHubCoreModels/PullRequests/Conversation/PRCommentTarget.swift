/// Identifies an editable comment and the pull request it belongs to.
public struct PRCommentTarget: Codable, Equatable, Sendable {
    /// GitHub uses distinct node types for conversation comments and inline review comments.
    public enum Kind: String, Codable, Sendable {
        case issue = "IssueComment"
        case review = "PullRequestReviewComment"
        /// The body of a review. Only the Rust runtime edits it.
        case reviewBody = "PullRequestReview"
    }

    public let id: String
    public let pullRequestID: String
    public let kind: Kind

    /// Supply the node IDs of the loaded comment and its pull request.
    public init(id: String, pullRequestID: String, kind: Kind) {
        self.id = id
        self.pullRequestID = pullRequestID
        self.kind = kind
    }
}
