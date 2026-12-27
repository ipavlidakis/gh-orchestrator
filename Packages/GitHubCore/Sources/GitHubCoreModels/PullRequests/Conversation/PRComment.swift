import Foundation

/// A pull request comment with its author, review reference, and viewer permissions.
public struct PRComment: Codable, Identifiable, Equatable, Sendable {
    public let id: String
    public let body: String
    public let bodyHTML: String?
    public let url: URL
    public let createdAt: Date
    public let author: PRActor?
    /// The author's relationship to the repository, such as `MEMBER` or `CONTRIBUTOR`.
    public let authorAssociation: String?
    public let pullRequestReview: ReviewReference?
    public let viewerDidAuthor: Bool?
    public let viewerCanDelete: Bool?
    public let viewerCanUpdate: Bool?
    public let lastEditedAt: Date?
    package let pullRequest: PullRequestReference?
    package struct PullRequestReference: Codable, Equatable, Sendable { package let id: String }

    /// The Markdown and edit time to bind to a draft.
    public var editVersion: PRCommentVersion { PRCommentVersion(body: body, lastEditedAt: lastEditedAt) }
    /// Whether GitHub identifies the viewer as both the author and permitted to delete the comment.
    public var canDelete: Bool { viewerDidAuthor == true && viewerCanDelete == true }
    public var viewerCanReact: Bool?
    public var reactionGroups: [PRReactionGroup]?

    /// The GitHub node ID of the review associated with a comment.
    public struct ReviewReference: Codable, Equatable, Sendable {
        public let id: String
    }
}
