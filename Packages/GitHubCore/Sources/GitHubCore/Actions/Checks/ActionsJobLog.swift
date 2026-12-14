/// A transient plain-text preview of a GitHub Actions job log.
public struct ActionsJobLog: Sendable {
    /// The part of the log shown when the full log exceeds a preview limit.
    public enum Truncation: Equatable, Sendable {
        case beginning
        case end
    }

    public let text: String
    public let truncation: Truncation?
    public var isTruncated: Bool { truncation != nil }
}
