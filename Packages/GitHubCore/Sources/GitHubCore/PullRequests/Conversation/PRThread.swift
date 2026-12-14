/// An inline review conversation and its location in the pull request diff.
public struct PRThread: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    public let path: String
    public let line: Int?
    public let diffSide: String?
    public let startLine: Int?
    public let startDiffSide: String?
    public let originalLine: Int?
    public var isResolved: Bool
    public let isOutdated: Bool
    public let viewerCanReply: Bool?
    public var viewerCanResolve: Bool?
    public var viewerCanUnresolve: Bool?
    public var comments: PRConnection<PRComment>
}
