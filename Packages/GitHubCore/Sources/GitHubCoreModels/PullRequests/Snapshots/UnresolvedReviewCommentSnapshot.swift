import Foundation

/// A comment from a current unresolved review thread.
public struct UnresolvedReviewCommentSnapshot: Codable, Equatable, Identifiable, Sendable {
    public let url: URL
    public let authorLogin: String
    public let bodyText: String
    public let filePath: String
    public let authorAvatarURL: URL?
    public let createdAt: Date?

    public var id: String {
        url.absoluteString
    }

    /// Creates a snapshot of a review comment and its location in the changed files.
    public init(
        url: URL,
        authorLogin: String,
        bodyText: String,
        filePath: String,
        authorAvatarURL: URL? = nil,
        createdAt: Date? = nil
    ) {
        self.url = url
        self.authorLogin = authorLogin
        self.bodyText = bodyText
        self.filePath = filePath
        self.authorAvatarURL = authorAvatarURL
        self.createdAt = createdAt
    }
}
