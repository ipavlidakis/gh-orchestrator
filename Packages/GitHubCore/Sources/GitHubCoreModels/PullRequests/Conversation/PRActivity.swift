import Foundation

/// A pull request timeline entry representing a comment, review, commit, or event.
public struct PRActivity: Codable, Identifiable, Equatable, Sendable {
    public let id: String
    public let kind: String
    public let body: String
    public let bodyHTML: String?
    public let url: URL?
    public let createdAt: Date
    public let author: PRActor?
    public let state: String?
    public var reviewCommentCount: Int?
    public let viewerDidAuthor: Bool?
    public let viewerCanDelete: Bool?
    public let viewerCanUpdate: Bool?
    public let lastEditedAt: Date?
    /// The Markdown and edit time to bind to a top-level comment draft.
    public var editVersion: PRCommentVersion { PRCommentVersion(body: body, lastEditedAt: lastEditedAt) }
    /// Whether this timeline entry is an issue comment the viewer may edit.
    public var canEdit: Bool { kind == "IssueComment" && viewerCanUpdate == true }
    /// Whether the viewer can delete this timeline entry as its author.
    public var canDelete: Bool { kind == "IssueComment" && viewerDidAuthor == true && viewerCanDelete == true }
    public var viewerCanReact: Bool?
    public var reactionGroups: [PRReactionGroup]?
    /// The old branch of a base change, or the old commit of a force push when GitHub still has it.
    public let before: String?
    /// The new branch of a base change, or the new commit of a force push when GitHub still has it.
    public let after: String?

    private enum CodingKeys: String, CodingKey { case id, __typename, body, bodyHTML, url, createdAt, submittedAt, author, actor, state, commit, comments, viewerCanReact, reactionGroups, viewerDidAuthor, viewerCanDelete, viewerCanUpdate, lastEditedAt, before, after, beforeCommit, afterCommit }
    private struct ReviewComments: Codable { let totalCount: Int }
    private struct RefCommit: Decodable { let oid: String }
    private struct Commit: Decodable {
        let oid: String
        let messageHeadline: String
        let committedDate: Date
        let url: URL
        let author: GitActor?
    }
    private struct GitActor: Decodable {
        let name: String?
        let avatarUrl: URL?
        let user: PRActor?
    }

    /// Decodes a GraphQL timeline item into a common representation for comments, reviews, commits, and events.
    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        kind = try c.decode(String.self, forKey: .__typename)
        bodyHTML = try c.decodeIfPresent(String.self, forKey: .bodyHTML)
        if let commit = try c.decodeIfPresent(Commit.self, forKey: .commit) {
            id = commit.oid
            body = commit.messageHeadline
            createdAt = commit.committedDate
            url = commit.url
            author = commit.author?.user ?? commit.author?.name.map { PRActor(login: $0, avatarUrl: commit.author?.avatarUrl, url: nil) }
        } else {
            id = try c.decode(String.self, forKey: .id)
            body = try c.decodeIfPresent(String.self, forKey: .body) ?? ""
            createdAt = try c.decodeIfPresent(Date.self, forKey: .submittedAt) ?? c.decode(Date.self, forKey: .createdAt)
            url = try c.decodeIfPresent(URL.self, forKey: .url)
            author = try c.decodeIfPresent(PRActor.self, forKey: .author) ?? c.decodeIfPresent(PRActor.self, forKey: .actor)
        }
        state = try c.decodeIfPresent(String.self, forKey: .state)
        reviewCommentCount = try c.decodeIfPresent(ReviewComments.self, forKey: .comments)?.totalCount
        viewerDidAuthor = try c.decodeIfPresent(Bool.self, forKey: .viewerDidAuthor)
        viewerCanDelete = try c.decodeIfPresent(Bool.self, forKey: .viewerCanDelete)
        viewerCanUpdate = try c.decodeIfPresent(Bool.self, forKey: .viewerCanUpdate)
        lastEditedAt = try c.decodeIfPresent(Date.self, forKey: .lastEditedAt)
        viewerCanReact = try c.decodeIfPresent(Bool.self, forKey: .viewerCanReact)
        reactionGroups = try c.decodeIfPresent([PRReactionGroup].self, forKey: .reactionGroups)
        before = try c.decodeIfPresent(RefCommit.self, forKey: .beforeCommit)?.oid ?? c.decodeIfPresent(String.self, forKey: .before)
        after = try c.decodeIfPresent(RefCommit.self, forKey: .afterCommit)?.oid ?? c.decodeIfPresent(String.self, forKey: .after)
    }

    /// Encodes the normalized timeline entry, including review counts and viewer permissions.
    public func encode(to encoder: any Encoder) throws {
        var values = encoder.container(keyedBy: CodingKeys.self)
        try values.encode(id, forKey: .id)
        try values.encode(kind, forKey: .__typename)
        try values.encode(body, forKey: .body)
        try values.encodeIfPresent(bodyHTML, forKey: .bodyHTML)
        try values.encodeIfPresent(url, forKey: .url)
        try values.encode(createdAt, forKey: .createdAt)
        try values.encodeIfPresent(author, forKey: .author)
        try values.encodeIfPresent(state, forKey: .state)
        try values.encodeIfPresent(reviewCommentCount.map { ReviewComments(totalCount: $0) }, forKey: .comments)
        try values.encodeIfPresent(viewerDidAuthor, forKey: .viewerDidAuthor)
        try values.encodeIfPresent(viewerCanDelete, forKey: .viewerCanDelete)
        try values.encodeIfPresent(viewerCanUpdate, forKey: .viewerCanUpdate)
        try values.encodeIfPresent(lastEditedAt, forKey: .lastEditedAt)
        try values.encodeIfPresent(viewerCanReact, forKey: .viewerCanReact)
        try values.encodeIfPresent(reactionGroups, forKey: .reactionGroups)
        try values.encodeIfPresent(before, forKey: .before)
        try values.encodeIfPresent(after, forKey: .after)
    }

    /// Creates a top-level timeline entry from a newly posted issue comment.
    public init(comment: PRComment) {
        id = comment.id; kind = "IssueComment"; body = comment.body; bodyHTML = comment.bodyHTML
        url = comment.url; createdAt = comment.createdAt; author = comment.author; state = nil; reviewCommentCount = nil
        viewerCanReact = comment.viewerCanReact; reactionGroups = comment.reactionGroups
        viewerDidAuthor = comment.viewerDidAuthor; viewerCanDelete = comment.viewerCanDelete
        viewerCanUpdate = comment.viewerCanUpdate; lastEditedAt = comment.lastEditedAt
        before = nil; after = nil
    }
}
