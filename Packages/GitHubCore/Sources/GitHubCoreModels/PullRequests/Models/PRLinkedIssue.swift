import Foundation

/// An issue that merging the pull request closes.
public struct PRLinkedIssue: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    public let number: Int
    public let title: String
    public let url: URL
    /// `OPEN` or `CLOSED`.
    public let state: String
}
