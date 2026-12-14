import Foundation

/// A pull request comment with its author, review reference, and viewer permissions.
public struct PRComment: Decodable, Identifiable, Equatable, Sendable {
    public let id: String
    public let body: String
    public let bodyHTML: String?
    public let url: URL
    public let createdAt: Date
    public let author: PRActor?
    public let pullRequestReview: ReviewReference?
    public let viewerDidAuthor: Bool?
    public let viewerCanDelete: Bool?
    /// Whether GitHub identifies the viewer as both the author and permitted to delete the comment.
    public var canDelete: Bool { viewerDidAuthor == true && viewerCanDelete == true }
    public var viewerCanReact: Bool?
    public var reactionGroups: [PRReactionGroup]?

    /// The GitHub node ID of the review associated with a comment.
    public struct ReviewReference: Decodable, Equatable, Sendable {
        public let id: String
    }
}
