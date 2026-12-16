import Foundation

/// The body of a comment at the time the viewer began editing it.
public struct PRCommentVersion: Codable, Equatable, Sendable {
    public let body: String
    public let lastEditedAt: Date?

    /// Binds an edit to the loaded Markdown and the time GitHub reports for its last edit.
    public init(body: String, lastEditedAt: Date?) {
        self.body = body
        self.lastEditedAt = lastEditedAt
    }

    /// Compares the exact Markdown bytes and the edit timestamp.
    public static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.lastEditedAt == rhs.lastEditedAt && lhs.body.utf8.elementsEqual(rhs.body.utf8)
    }
}
