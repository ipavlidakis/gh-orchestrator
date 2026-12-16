import Foundation

/// A review comment in an unresolved pull request thread.
public struct UnresolvedReviewCommentItem: Codable, Equatable, Hashable, Identifiable, Sendable {
    public let url: URL
    public let authorLogin: String
    public let bodyText: String
    /// The repository-relative path of the file under review.
    public let filePath: String
    public let authorAvatarURL: URL?
    public let createdAt: Date?

    /// The absolute comment URL, which identifies this review comment.
    public var id: String {
        url.absoluteString
    }

    /// Creates a review comment with the link, author, text, and affected file.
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
